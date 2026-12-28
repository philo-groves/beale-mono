//! Parse a structured answer from its completed message, never aggregate deltas.
use super::*;

#[derive(Debug)]
pub(super) struct InvalidOutput {
    category: &'static str,
    messages: usize,
    finals: usize,
    streamed_bytes: usize,
}
impl fmt::Display for InvalidOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid structured response category={} messages={} final_messages={} streamed_bytes={}",
            self.category, self.messages, self.finals, self.streamed_bytes
        )
    }
}
impl std::error::Error for InvalidOutput {}
impl InvalidOutput {
    pub(super) fn retryable(&self) -> bool {
        matches!(
            self.category,
            "missing_final" | "incomplete_final" | "missing_content" | "missing_text"
        )
    }
}

pub(super) fn text(step: &ProviderStep) -> Result<String> {
    check_structured_response(step, true)?;
    let messages: Vec<_> = step
        .continuation
        .iter()
        .filter(|item| {
            item["type"] == "message"
                && item
                    .get("role")
                    .is_none_or(|role| role.is_null() || role == "assistant")
        })
        .collect();
    // The API and SDK accept legacy messages with absent/null phase as final.
    // Explicit commentary, partial answers and unknown phases are not final.
    let finals: Vec<_> = messages
        .iter()
        .filter(|item| {
            item.get("phase")
                .is_none_or(|phase| phase.is_null() || phase == "final_answer")
        })
        .collect();
    let invalid = |category| InvalidOutput {
        category,
        messages: messages.len(),
        finals: finals.len(),
        streamed_bytes: step.text.len(),
    };
    if finals.len() != 1 {
        return Err(invalid(if finals.is_empty() {
            "missing_final"
        } else {
            "multiple_finals"
        })
        .into());
    }
    let message = finals[0];
    if !message
        .get("status")
        .is_none_or(|status| status.is_null() || status == "completed")
    {
        return Err(invalid("incomplete_final").into());
    }
    let parts = message["content"]
        .as_array()
        .ok_or_else(|| invalid("missing_content"))?;
    if parts.len() != 1 || parts[0]["type"] != "output_text" {
        return Err(invalid("ambiguous_content").into());
    }
    let text = parts[0]["text"]
        .as_str()
        .ok_or_else(|| invalid("missing_text"))?;
    ensure!(text.len() <= MAX_OUTPUT_BYTES, invalid("oversized_final"));
    if messages.len() > 1 || serde_json::from_str::<Value>(text).is_err() {
        // Shape only. Never retain message text, refusal content, or phase values.
        beale_host_log::info!(
            "Structured response envelope messages={} final_messages={} intermediate_messages={} selected_bytes={} streamed_bytes={} selected_json={}",
            messages.len(),
            finals.len(),
            messages.len() - finals.len(),
            text.len(),
            step.text.len(),
            if serde_json::from_str::<Value>(text).is_ok() {
                "valid"
            } else {
                "invalid"
            },
        );
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(items: Vec<Value>) -> ProviderStep {
        ProviderStep {
            text: "Example progress followed by a final object".into(),
            continuation: items,
            compacted_input: None,
            calls: vec![],
            reasoning_summaries: vec![],
            usage: None,
            response_id: None,
        }
    }
    fn message(phase: Value, value: &str) -> Value {
        json!({"type":"message","role":"assistant","phase":phase,"status":"completed","content":[{"type":"output_text","text":value}]})
    }

    #[test]
    fn commentary_cannot_become_a_review_decision() {
        let denied = r#"{"decision":"denied","reason":"Excluded example directory."}"#;
        let step = response(vec![
            message(
                json!("commentary"),
                r#"{"decision":"approved","reason":"Preliminary example thought."}"#,
            ),
            message(json!("final_answer"), denied),
        ]);
        assert_eq!(text(&step).unwrap(), denied);
        assert_eq!(step.text, "Example progress followed by a final object");
        for phase in [
            json!("commentary"),
            json!("partial_answer"),
            json!("example-unknown"),
        ] {
            let step = response(vec![message(phase, r#"{"decision":"approved"}"#)]);
            assert!(
                text(&step)
                    .unwrap_err()
                    .to_string()
                    .contains("category=missing_final")
            );
        }
    }

    #[test]
    fn legacy_final_and_ambiguous_or_incomplete_answers_keep_distinct_boundaries() {
        let output = r#"{"decision":"approved","reason":"Example read is permitted."}"#;
        let mut legacy = message(Value::Null, output);
        assert_eq!(text(&response(vec![legacy.clone()])).unwrap(), output);
        legacy.as_object_mut().unwrap().remove("phase");
        assert_eq!(text(&response(vec![legacy.clone()])).unwrap(), output);
        let conflicting = response(vec![
            legacy.clone(),
            message(json!("final_answer"), r#"{"decision":"denied"}"#),
        ]);
        let error = text(&conflicting).unwrap_err();
        assert!(error.to_string().contains("category=multiple_finals"));
        assert!(!provider_error_retryable(&error));
        legacy["status"] = json!("incomplete");
        assert!(
            text(&response(vec![legacy]))
                .unwrap_err()
                .to_string()
                .contains("category=incomplete_final")
        );
    }

    #[test]
    fn explicit_refusal_is_never_skipped_for_an_approval() {
        let refused = json!({"type":"message","phase":"commentary","content":[{"type":"refusal","refusal":"example-private-refusal"}]});
        let step = response(vec![
            refused,
            message(json!("final_answer"), r#"{"decision":"approved"}"#),
        ]);
        let error = text(&step).unwrap_err();
        assert!(provider_error_safeguard(&error));
        assert!(!provider_error_retryable(&error));
        assert!(!format!("{error:#}").contains("example-private-refusal"));
    }

    #[test]
    fn malformed_final_text_is_not_repaired_or_spliced_into_an_approval() {
        let malformed = r#"Example non-JSON prefix {"decision":"approved"}"#;
        let step = response(vec![message(json!("final_answer"), malformed)]);
        assert_eq!(text(&step).unwrap(), malformed);
        assert!(serde_json::from_str::<Value>(&text(&step).unwrap()).is_err());
        let mut ambiguous = message(json!("final_answer"), r#"{"decision":"denied"}"#);
        ambiguous["content"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"output_text","text":"{\"decision\":\"approved\"}"}));
        let error = text(&response(vec![ambiguous])).unwrap_err();
        assert!(error.to_string().contains("category=ambiguous_content"));
        assert!(!provider_error_retryable(&error));
    }
}
