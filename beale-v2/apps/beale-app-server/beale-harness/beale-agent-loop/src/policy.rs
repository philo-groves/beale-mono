//! Pure decisions shared by every agent loop.
use beale_contracts::swarm_worker::{InferenceCall, MessageFormat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

pub const MAX_CALL_ID_BYTES: usize = 256;
pub const MAX_CALL_NAME_BYTES: usize = 128;
pub const MAX_CALL_ARGUMENT_BYTES: usize = 65_536;

/// Whether a provider tool call fits the host's identity and argument bounds.
pub fn call_within_bounds(call: &InferenceCall) -> bool {
    !call.id.is_empty()
        && call.id.len() <= MAX_CALL_ID_BYTES
        && call.name.len() <= MAX_CALL_NAME_BYTES
        && call.arguments.len() <= MAX_CALL_ARGUMENT_BYTES
}

/// Parsed arguments and the canonical text used to compare repeated calls:
/// compact JSON when the arguments parse, otherwise the raw text.
pub fn canonical_arguments(raw: &str) -> (Option<Value>, String) {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) => {
            let canonical = value.to_string();
            (Some(value), canonical)
        }
        Err(_) => (None, raw.to_owned()),
    }
}

/// The recorded result of a call identity within one execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletedCall {
    pub name: String,
    pub arguments: String,
    pub output: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Replay<'a> {
    /// A new identity: run the tool.
    Execute,
    /// The same call was already completed: reuse its result.
    Reuse(&'a str),
    /// The identity was reused with a different tool or arguments.
    Conflict,
}

/// Provider call IDs identify results within one execution. A repeated call
/// replays its result instead of performing the tool operation again.
pub fn replay<'a>(
    completed: &'a BTreeMap<String, CompletedCall>,
    call: &InferenceCall,
    canonical: &str,
) -> Replay<'a> {
    match completed.get(&call.id) {
        None => Replay::Execute,
        Some(saved) if saved.name == call.name && saved.arguments == canonical => {
            Replay::Reuse(&saved.output)
        }
        Some(_) => Replay::Conflict,
    }
}

/// Bounded retry of a provider step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total attempts for a step before tools have run.
    pub attempts: u32,
    /// Total attempts once tools have run, when recovery applies.
    pub recovering_attempts: u32,
    /// While recovering, retry errors the provider marked as not retryable.
    pub retry_any_error_while_recovering: bool,
    /// While recovering, retry a step with neither text nor tool calls.
    pub retry_empty_while_recovering: bool,
    /// Pause between attempts.
    pub delay: Duration,
}

impl RetryPolicy {
    fn allowed(&self, recovering: bool) -> u32 {
        if recovering {
            self.recovering_attempts
        } else {
            self.attempts
        }
    }

    /// Whether to retry after `failures` failed attempts of this step.
    pub fn retry_error(&self, failures: u32, retryable: bool, recovering: bool) -> bool {
        (retryable || (recovering && self.retry_any_error_while_recovering))
            && failures < self.allowed(recovering)
    }

    /// Whether to retry an empty step after `failures` unsuccessful attempts.
    pub fn retry_empty(&self, failures: u32, recovering: bool) -> bool {
        recovering && self.retry_empty_while_recovering && failures < self.allowed(recovering)
    }
}

/// Text kept from an elided tool output or argument.
const ELIDED_PREVIEW_BYTES: usize = 2_048;
/// Values at or below this size are never worth eliding.
const ELIDE_MIN_BYTES: usize = 4_096;
pub const ELIDED_NOTE: &str = "[Earlier tool content elided to keep this agent's context within its bounded size. Rerun the tool or read its retained artifact if the full content is needed again.]";

/// Shortens the oldest large tool outputs and string tool arguments until the
/// serialized conversation fits `budget`. The newest `keep_recent` items are
/// never changed, so the current round stays exact. Covers OpenAI Responses
/// (`function_call`/`function_call_output`), Chat (`tool_calls`, `role: tool`),
/// and Anthropic (`tool_use` inputs and `tool_result` blocks) items. Returns
/// whether anything changed.
pub fn compact_tool_content(input: &mut [Value], budget: usize, keep_recent: usize) -> bool {
    let mut size = serde_json::to_vec(&*input).map_or(0, |v| v.len());
    if size <= budget {
        return false;
    }
    let end = input.len().saturating_sub(keep_recent);
    let mut changed = false;
    for item in &mut input[..end] {
        if size <= budget {
            break;
        }
        for slot in tool_content_slots(item) {
            if size <= budget {
                break;
            }
            let saved = elide(slot);
            if saved > 0 {
                size = size.saturating_sub(saved);
                changed = true;
            }
        }
    }
    changed
}

/// Mutable references to the large text fields of one tool-related item.
fn tool_content_slots(item: &mut Value) -> Vec<&mut Value> {
    let kind = item.get("type").and_then(Value::as_str).map(str::to_owned);
    let role = item.get("role").and_then(Value::as_str).map(str::to_owned);
    let Some(object) = item.as_object_mut() else {
        return Vec::new();
    };
    let mut slots = Vec::new();
    match (kind.as_deref(), role.as_deref()) {
        (Some("function_call_output"), _) => slots.extend(object.get_mut("output")),
        (Some("function_call"), _) => slots.extend(object.get_mut("arguments")),
        (_, Some("tool")) => slots.extend(object.get_mut("content")),
        (_, Some("assistant")) => {
            for (key, value) in object.iter_mut() {
                let Some(entries) = value.as_array_mut() else {
                    continue;
                };
                match key.as_str() {
                    "tool_calls" => {
                        for call in entries {
                            if let Some(arguments) = call.pointer_mut("/function/arguments") {
                                slots.push(arguments);
                            }
                        }
                    }
                    // Anthropic tool calls carry their arguments as an `input` object.
                    "content" => {
                        for block in entries {
                            if block.get("type").and_then(Value::as_str) == Some("tool_use")
                                && let Some(input) = block.get_mut("input")
                            {
                                slots.push(input);
                            }
                        }
                    }
                    _ => (),
                }
            }
        }
        (_, Some("user")) => {
            if let Some(blocks) = object.get_mut("content").and_then(Value::as_array_mut) {
                for block in blocks {
                    if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                        continue;
                    }
                    match block.get_mut("content") {
                        Some(Value::Array(parts)) => {
                            for part in parts {
                                if let Some(text) = part.get_mut("text") {
                                    slots.push(text);
                                }
                            }
                        }
                        Some(content) => slots.push(content),
                        None => (),
                    }
                }
            }
        }
        _ => (),
    }
    slots
}

/// Replaces a long string with a preview and note; returns the bytes saved.
/// Argument strings that held JSON stay valid JSON.
fn elide(slot: &mut Value) -> usize {
    if slot.is_object() {
        // An argument object (Anthropic `tool_use.input`) must stay an object.
        let before = slot.to_string().len();
        if before <= ELIDE_MIN_BYTES || slot.get("elided").is_some() {
            return 0;
        }
        *slot = json!({ "elided": ELIDED_NOTE });
        return before.saturating_sub(slot.to_string().len());
    }
    let Some(text) = slot.as_str() else {
        return 0;
    };
    if text.len() <= ELIDE_MIN_BYTES || text.contains(ELIDED_NOTE) {
        return 0;
    }
    let before = Value::String(text.to_owned()).to_string().len();
    let replacement = if serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object()) {
        json!({ "elided": ELIDED_NOTE }).to_string()
    } else {
        let mut cut = ELIDED_PREVIEW_BYTES.min(text.len());
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}\n{ELIDED_NOTE}", &text[..cut])
    };
    let after = Value::String(replacement.clone()).to_string().len();
    *slot = Value::String(replacement);
    before.saturating_sub(after)
}

/// Appends a tool result in the provider's message format. With batching,
/// Anthropic `tool_result` blocks are collected and sent as one user message
/// when the round ends.
pub fn append_tool_result(
    format: MessageFormat,
    batch_results: bool,
    input: &mut Vec<Value>,
    batch: &mut Vec<Value>,
    call_id: &str,
    output: &str,
) {
    let result = format.tool_output(call_id, output);
    if batch_results && format == MessageFormat::Anthropic {
        if let Some(blocks) = result.get("content").and_then(Value::as_array) {
            batch.extend(blocks.iter().cloned());
        }
    } else {
        input.push(result);
    }
}

/// Sends collected Anthropic `tool_result` blocks as one user message.
pub fn flush_tool_results(input: &mut Vec<Value>, batch: &mut Vec<Value>) {
    if !batch.is_empty() {
        input.push(json!({"role":"user","content":std::mem::take(batch)}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, name: &str, arguments: &str) -> InferenceCall {
        InferenceCall {
            id: id.into(),
            name: name.into(),
            arguments: arguments.into(),
        }
    }

    #[test]
    fn compaction_elides_oldest_tool_content_first_and_keeps_recent_exact() {
        let big = "x".repeat(200_000);
        let arguments = json!({"path": "example.txt", "content": big}).to_string();
        let mut input = vec![
            json!({"role":"user","content":"Synthetic assignment"}),
            json!({"type":"function_call","call_id":"a","name":"write","arguments":arguments}),
            json!({"type":"function_call_output","call_id":"a","output":big}),
            json!({"role":"tool","tool_call_id":"b","content":big}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"c","content":big}]}),
            json!({"type":"function_call_output","call_id":"d","output":big}),
        ];
        assert!(compact_tool_content(&mut input, 400_000, 1));
        assert!(serde_json::to_vec(&input).unwrap().len() <= 400_000);
        assert_eq!(input[0]["content"], "Synthetic assignment");
        // Argument strings that held JSON stay parseable.
        let saved: Value = serde_json::from_str(input[1]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(saved["elided"], ELIDED_NOTE);
        assert!(input[2]["output"].as_str().unwrap().ends_with(ELIDED_NOTE));
        // The newest item is never changed.
        assert_eq!(input[5]["output"].as_str().unwrap().len(), 200_000);
        // Compaction is idempotent once under budget.
        let snapshot = input.clone();
        assert!(!compact_tool_content(&mut input, 400_000, 1));
        assert_eq!(input, snapshot);
    }

    #[test]
    fn compaction_reaches_chat_and_anthropic_tool_results() {
        let big = "y".repeat(100_000);
        let mut input = vec![
            json!({"role":"assistant","tool_calls":[{"id":"b","type":"function","function":{"name":"write","arguments":json!({"content":big}).to_string()}}]}),
            json!({"role":"tool","tool_call_id":"b","content":big}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"c","content":[{"type":"text","text":big}]}]}),
            json!({"role":"user","content":"Recent"}),
        ];
        assert!(compact_tool_content(&mut input, 10_000, 1));
        assert!(serde_json::to_vec(&input).unwrap().len() <= 10_000);
        assert!(
            input[2]["content"][0]["content"][0]["text"]
                .as_str()
                .unwrap()
                .ends_with(ELIDED_NOTE)
        );
    }

    #[test]
    fn compaction_keeps_anthropic_tool_inputs_as_objects() {
        let big = "z".repeat(100_000);
        let mut input = vec![
            json!({"role":"assistant","content":[{"type":"text","text":"Writing"},{"type":"tool_use","id":"e","name":"write","input":{"path":"example.txt","content":big}}]}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"e","content":"Written"}]}),
            json!({"role":"user","content":"Recent"}),
        ];
        assert!(compact_tool_content(&mut input, 10_000, 1));
        assert!(serde_json::to_vec(&input).unwrap().len() <= 10_000);
        let block = &input[0]["content"][1];
        assert_eq!(block["input"], json!({ "elided": ELIDED_NOTE }));
        assert_eq!(block["id"], "e");
        assert_eq!(input[0]["content"][0]["text"], "Writing");
    }

    #[test]
    fn bounds_match_the_host_limits() {
        assert!(call_within_bounds(&call("call-example", "read", "{}")));
        assert!(!call_within_bounds(&call("", "read", "{}")));
        assert!(!call_within_bounds(&call(&"i".repeat(257), "read", "{}")));
        assert!(call_within_bounds(&call(&"i".repeat(256), "read", "{}")));
        assert!(!call_within_bounds(&call("id", &"n".repeat(129), "{}")));
        assert!(!call_within_bounds(&call(
            "id",
            "read",
            &"a".repeat(65_537)
        )));
        assert!(call_within_bounds(&call("id", "read", &"a".repeat(65_536))));
    }

    #[test]
    fn canonical_arguments_ignore_formatting_but_keep_unparsed_text() {
        let (parsed, pretty) = canonical_arguments("{\n  \"path\": \"example.txt\"\n}");
        let (_, compact) = canonical_arguments("{\"path\":\"example.txt\"}");
        assert_eq!(pretty, compact);
        assert_eq!(parsed.unwrap()["path"], "example.txt");
        assert_eq!(canonical_arguments("{broken"), (None, "{broken".to_owned()));
    }

    #[test]
    fn replay_reuses_identical_calls_and_rejects_changed_content() {
        let mut completed = BTreeMap::new();
        completed.insert(
            "call-example".to_owned(),
            CompletedCall {
                name: "read".into(),
                arguments: "{\"path\":\"example.txt\"}".into(),
                output: "saved output".into(),
            },
        );
        let same = call("call-example", "read", "{\"path\":\"example.txt\"}");
        assert_eq!(
            replay(&completed, &same, "{\"path\":\"example.txt\"}"),
            Replay::Reuse("saved output")
        );
        assert_eq!(
            replay(&completed, &same, "{\"path\":\"other.txt\"}"),
            Replay::Conflict
        );
        let renamed = call("call-example", "write", "{\"path\":\"example.txt\"}");
        assert_eq!(
            replay(&completed, &renamed, "{\"path\":\"example.txt\"}"),
            Replay::Conflict
        );
        let fresh = call("call-new", "read", "{}");
        assert_eq!(replay(&completed, &fresh, "{}"), Replay::Execute);
    }

    #[test]
    fn retry_policy_reproduces_session_and_worker_limits() {
        // Sessions: one retry for a retryable error; three attempts for any
        // error or an empty step once tools ran in a Swarm turn.
        let session = RetryPolicy {
            attempts: 2,
            recovering_attempts: 3,
            retry_any_error_while_recovering: true,
            retry_empty_while_recovering: true,
            delay: Duration::from_millis(500),
        };
        assert!(session.retry_error(1, true, false));
        assert!(!session.retry_error(1, false, false));
        assert!(!session.retry_error(2, true, false));
        assert!(session.retry_error(1, false, true));
        assert!(session.retry_error(2, false, true));
        assert!(!session.retry_error(3, true, true));
        assert!(!session.retry_empty(1, false));
        assert!(session.retry_empty(2, true));
        assert!(!session.retry_empty(3, true));
        // Workers: three attempts for retryable errors only.
        let worker = RetryPolicy {
            attempts: 3,
            recovering_attempts: 3,
            retry_any_error_while_recovering: false,
            retry_empty_while_recovering: false,
            delay: Duration::ZERO,
        };
        assert!(worker.retry_error(2, true, false));
        assert!(!worker.retry_error(3, true, false));
        assert!(!worker.retry_error(1, false, true));
        assert!(!worker.retry_empty(1, true));
    }

    #[test]
    fn anthropic_results_batch_once_per_round_when_enabled() {
        let mut input = vec![];
        let mut batch = vec![];
        for (id, output) in [("call-a", "first"), ("call-b", "second")] {
            append_tool_result(
                MessageFormat::Anthropic,
                true,
                &mut input,
                &mut batch,
                id,
                output,
            );
        }
        assert!(input.is_empty());
        flush_tool_results(&mut input, &mut batch);
        assert_eq!(
            input,
            vec![json!({"role":"user","content":[
                {"type":"tool_result","tool_use_id":"call-a","content":"first"},
                {"type":"tool_result","tool_use_id":"call-b","content":"second"}
            ]})]
        );
        assert!(batch.is_empty());
        flush_tool_results(&mut input, &mut batch);
        assert_eq!(input.len(), 1);
        // Without batching each result is its own message; other formats
        // never batch.
        let mut unbatched = vec![];
        append_tool_result(
            MessageFormat::Anthropic,
            false,
            &mut unbatched,
            &mut batch,
            "call-a",
            "first",
        );
        append_tool_result(
            MessageFormat::Chat,
            true,
            &mut unbatched,
            &mut batch,
            "call-b",
            "second",
        );
        assert!(batch.is_empty());
        assert_eq!(
            unbatched,
            vec![
                json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"call-a","content":"first"}]}),
                json!({"role":"tool","tool_call_id":"call-b","content":"second"})
            ]
        );
    }
}
