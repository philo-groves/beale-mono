//! Describe malformed decisions without retaining reviewer text or JSON values.
use super::{ReviewDecision, ReviewResponse, review_json};
use serde_json::Value;
use std::fmt;

#[derive(Debug)]
pub(super) struct InvalidReviewResponse {
    category: &'static str,
    bytes: usize,
    fenced: bool,
    line: usize,
    column: usize,
}

impl fmt::Display for InvalidReviewResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid review response category={} output_bytes={} fenced={} line={} column={}",
            self.category, self.bytes, self.fenced, self.line, self.column
        )
    }
}
impl std::error::Error for InvalidReviewResponse {}

impl InvalidReviewResponse {
    pub(super) fn inspection(output: &str, category: &'static str) -> Self {
        Self {
            category,
            bytes: output.len(),
            fenced: output.trim_start().starts_with("```"),
            line: 0,
            column: 0,
        }
    }
}

pub(super) fn parse(output: &str) -> anyhow::Result<ReviewDecision> {
    let invalid = |category, line, column| InvalidReviewResponse {
        category,
        bytes: output.len(),
        fenced: output.trim_start().starts_with("```"),
        line,
        column,
    };
    let input = review_json(output);
    let value: Value = serde_json::from_str(input).map_err(|error| {
        let category = if input.is_empty() {
            "empty"
        } else if !matches!(input.as_bytes().first(), Some(b'{' | b'[' | b'\"')) {
            "non_json"
        } else if error.is_eof() {
            "incomplete_json"
        } else {
            "malformed_json"
        };
        invalid(category, error.line(), error.column())
    })?;
    let category = if !value.is_object() {
        Some("non_object")
    } else if value.get("decision").is_none() {
        Some("missing_decision")
    } else if !value["decision"].is_string() {
        Some("decision_type")
    } else if value.get("reason").is_none() {
        Some("missing_reason")
    } else if !value["reason"].is_string() {
        Some("reason_type")
    } else {
        None
    };
    if let Some(category) = category {
        return Err(invalid(category, 0, 0).into());
    }
    let review: ReviewResponse =
        serde_json::from_value(value).map_err(|_| invalid("question_schema", 0, 0))?;
    let category = if !matches!(
        review.decision.as_str(),
        "approved" | "denied" | "needs_user"
    ) {
        Some("unknown_decision")
    } else if review.reason.trim().is_empty() {
        Some("empty_reason")
    } else if review.reason.len() > 1_000 {
        Some("oversized_reason")
    } else if review.decision == "needs_user" {
        (!review.question.as_ref().is_some_and(|q| q.valid())).then_some("invalid_question")
    } else {
        review.question.is_some().then_some("unexpected_question")
    };
    if let Some(category) = category {
        return Err(invalid(category, 0, 0).into());
    }
    Ok(ReviewDecision {
        failure: None,
        user_question: review.question,
        approved: review.decision == "approved",
        reviewed: true,
        reason: review.reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_shapes_are_distinct_and_never_echo_values_or_fields() {
        for (input, category) in [
            ("", "empty"),
            ("Example private prose", "non_json"),
            ("{", "incomplete_json"),
            ("{bad}", "malformed_json"),
            ("[]", "non_object"),
            (
                r#"{"example_private_field":"example-secret"}"#,
                "missing_decision",
            ),
            (
                r#"{"decision":3,"reason":"example-secret"}"#,
                "decision_type",
            ),
            (r#"{"decision":"approved"}"#, "missing_reason"),
            (r#"{"decision":"approved","reason":3}"#, "reason_type"),
            (
                r#"{"decision":"example-secret","reason":"example-secret"}"#,
                "unknown_decision",
            ),
            (r#"{"decision":"approved","reason":" "}"#, "empty_reason"),
            (
                r#"{"decision":"needs_user","reason":"example-secret"}"#,
                "invalid_question",
            ),
        ] {
            let error = parse(input).unwrap_err();
            let detail = error.downcast_ref::<InvalidReviewResponse>().unwrap();
            assert_eq!(detail.category, category);
            assert_eq!(detail.bytes, input.len());
            let diagnostic = format!("{error:#}");
            assert!(!diagnostic.contains("example-secret"));
            assert!(!diagnostic.contains("example_private_field"));
            assert!(!diagnostic.contains("private prose"));
        }
        let error = parse("```json\n{\n```").unwrap_err();
        assert!(error.to_string().contains("fenced=true"));
        let output =
            serde_json::json!({"decision":"approved","reason":"é".repeat(700)}).to_string();
        assert!(
            parse(&output)
                .unwrap_err()
                .to_string()
                .contains("category=oversized_reason")
        );
        let error = parse(r#"{"decision":"approved","reason":"safe","question":{"example_private_field":"example-secret"}}"#).unwrap_err();
        assert!(error.to_string().contains("category=question_schema"));
        assert!(!format!("{error:#}").contains("example-secret"));
    }
}
