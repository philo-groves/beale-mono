//! Provider formatting is independent of host validation and authorization.
use beale_contracts::v1::ReviewStage;
use serde_json::{Value, json};

pub(super) fn schema(stage: ReviewStage, inspection: bool) -> Value {
    let mut decisions = vec!["approved", "denied"];
    let question = if stage == ReviewStage::Guardian {
        decisions.push("needs_user");
        json!({
            "type":["object","null"],
            "properties":{
                "question":{"type":"string"},
                "options":{"type":"array","items":{"type":"string"},"minItems":2,"maxItems":6}
            },
            "required":["question","options"],"additionalProperties":false
        })
    } else {
        json!({"type":"null"})
    };
    let files = if inspection {
        decisions.push("inspect");
        json!({
            "type":["array","null"],"minItems":1,"maxItems":4,
            "items":{
                "type":"object",
                "properties":{
                    "path":{"type":"string"},
                    "offset":{"type":"integer","minimum":0},
                    "limit":{"type":"integer","minimum":1,"maximum":16384}
                },
                "required":["path","offset","limit"],"additionalProperties":false
            }
        })
    } else {
        json!({"type":"null"})
    };
    json!({
        "type":"object",
        "properties":{
            "decision":{"type":"string","enum":decisions},
            "reason":{"type":"string"},
            "files":files,
            "question":question
        },
        "required":["decision","reason","files","question"],
        "additionalProperties":false
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contract_preserves_stage_and_inspection_capabilities() {
        for stage in [ReviewStage::AutoReview, ReviewStage::Guardian] {
            for inspection in [false, true] {
                let value = schema(stage, inspection);
                let decisions = value["properties"]["decision"]["enum"].as_array().unwrap();
                assert_eq!(
                    decisions.contains(&json!("needs_user")),
                    stage == ReviewStage::Guardian
                );
                assert_eq!(decisions.contains(&json!("inspect")), inspection);
                assert_eq!(value["additionalProperties"], false);
                assert!(super::super::parse_review(r#"{"decision":"approved","reason":"Example file read is in scope.","files":null,"question":null}"#).unwrap().approved);
                assert!(!super::super::parse_review(r#"{"decision":"denied","reason":"Example action is outside scope.","files":null,"question":null}"#).unwrap().approved);
                assert!(
                    super::super::parse_review(
                        r#"{"decision":"approved","reason":null,"files":null,"question":null}"#
                    )
                    .is_err()
                );
            }
        }
    }
}
