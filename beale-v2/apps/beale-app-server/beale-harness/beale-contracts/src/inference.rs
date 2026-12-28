//! Provider message and usage types shared by the session loop.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A single completed tool result must not consume the next model window.
/// Hosts retain complete results separately from this model-visible preview.
pub const MAX_MODEL_TOOL_OUTPUT_BYTES: usize = 32 * 1024;

/// Bounds text results in retained conversations without touching user messages,
/// tool arguments, call identities, or opaque provider summaries.
pub fn bound_tool_outputs(input: &mut [Value]) -> bool {
    fn bound(value: &mut Value, remaining: &mut usize) -> bool {
        let Some(text) = value.as_str() else {
            return false;
        };
        let limit = (*remaining).min(MAX_MODEL_TOOL_OUTPUT_BYTES);
        if text.len() <= limit {
            *remaining -= text.len();
            return false;
        }
        let note = "\n[Tool output shortened for model context. Full output is retained in tool history. Read a bounded range of the retained output or source; do not repeat a mutating operation to recover omitted text.]\n";
        let room = limit.saturating_sub(note.len());
        let mut head = room / 2;
        while head > 0 && !text.is_char_boundary(head) {
            head -= 1;
        }
        let mut tail = text.len().saturating_sub(room - head);
        while tail < text.len() && !text.is_char_boundary(tail) {
            tail += 1;
        }
        let preview = if limit >= note.len() {
            format!("{}{}{}", &text[..head], note, &text[tail..])
        } else {
            String::new()
        };
        *remaining = remaining.saturating_sub(preview.len());
        *value = Value::String(preview);
        true
    }
    let mut changed = false;
    for item in input {
        let mut remaining = MAX_MODEL_TOOL_OUTPUT_BYTES;
        match (item["type"].as_str(), item["role"].as_str()) {
            (Some("function_call_output"), _) => {
                if let Some(output) = item.get_mut("output") {
                    changed |= bound(output, &mut remaining);
                }
            }
            (_, Some("tool")) => {
                if let Some(output) = item.get_mut("content") {
                    changed |= bound(output, &mut remaining);
                }
            }
            (_, Some("user")) => {
                if let Some(blocks) = item.get_mut("content").and_then(Value::as_array_mut) {
                    for block in blocks
                        .iter_mut()
                        .filter(|block| block["type"] == "tool_result")
                    {
                        remaining = MAX_MODEL_TOOL_OUTPUT_BYTES;
                        if let Some(content) = block.get_mut("content") {
                            if let Some(parts) = content.as_array_mut() {
                                for part in parts {
                                    if let Some(text) = part.get_mut("text") {
                                        changed |= bound(text, &mut remaining);
                                    }
                                }
                            } else {
                                changed |= bound(content, &mut remaining);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    changed
}

#[cfg(test)]
mod output_bound_tests {
    use super::*;
    #[test]
    fn legacy_results_are_bounded_without_changing_actions_or_operator_text() {
        for format in [
            MessageFormat::Responses,
            MessageFormat::Chat,
            MessageFormat::Anthropic,
        ] {
            let result = "example-界".repeat(400_000);
            let operator = serde_json::json!({"role":"user","content":result});
            let action = serde_json::json!({"type":"function_call","call_id":"call-example","arguments":"{\"content\":\"keep exact\"}"});
            let mut input = vec![
                operator.clone(),
                action.clone(),
                format.tool_output("call-example", &result),
            ];
            assert!(bound_tool_outputs(&mut input));
            assert_eq!(input[0], operator);
            assert_eq!(input[1], action);
            assert!(
                serde_json::to_vec(&input[2]).unwrap().len() < MAX_MODEL_TOOL_OUTPUT_BYTES + 512
            );
            assert!(!bound_tool_outputs(&mut input));
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageFormat {
    Responses,
    Chat,
    Anthropic,
}

impl MessageFormat {
    pub fn tool_output(self, id: &str, output: &str) -> Value {
        match self {
            Self::Responses => {
                serde_json::json!({"type":"function_call_output","call_id":id,"output":output})
            }
            Self::Chat => serde_json::json!({"role":"tool","tool_call_id":id,"content":output}),
            Self::Anthropic => {
                serde_json::json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":output}]})
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InferenceCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InferenceUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: Option<u64>,
}

/// Last measured context size plus its serialized estimate. The next request
/// adds estimated growth to this observation instead of estimating all history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextUsage {
    pub tokens: u64,
    pub estimated_tokens: u64,
}

impl ContextUsage {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tokens <= 1_000_000_000_000 && self.estimated_tokens <= 1_000_000_000_000 {
            Ok(())
        } else {
            Err("invalid context token observation")
        }
    }
}

/// Codex's four-bytes-per-token approximation, using serialized bytes as a
/// conservative fallback. Opaque provider items are counted without decoding.
pub fn estimate_context_tokens(value: &impl Serialize) -> u64 {
    struct Count(u64);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len() as u64);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    if serde_json::to_writer(&mut count, value).is_err() {
        return u64::MAX;
    }
    count.0.div_ceil(4)
}
