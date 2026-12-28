//! Versioned, client-neutral session questions. No host execution authority.
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const LIST_PATH: &str = "/v1/sessions/questions/list";
pub const ANSWER_PATH: &str = "/v1/sessions/questions/answer";
pub const TOOL: &str = "request_user_input";
pub const MAX_PENDING: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub question: String,
    pub options: Vec<String>,
}
impl Draft {
    pub fn valid(&self) -> bool {
        !self.question.trim().is_empty()
            && self.question.len() <= 2048
            && (2..=6).contains(&self.options.len())
            && self.options.iter().enumerate().all(|(i, option)| {
                !option.trim().is_empty()
                    && option.len() <= 240
                    && !option.trim().eq_ignore_ascii_case("other")
                    && !self.options[..i]
                        .iter()
                        .any(|old| old.trim().eq_ignore_ascii_case(option.trim()))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Option {
        index: usize,
    },
    Other {
        text: String,
    },
    /// Host-generated advice, never an operator answer or authorization.
    Delegated {
        text: String,
    },
}
impl Answer {
    pub fn valid(&self, draft: &Draft) -> bool {
        match self {
            Self::Option { index } => *index < draft.options.len(),
            Self::Other { text } => !text.trim().is_empty() && text.len() <= 4096,
            Self::Delegated { .. } => false,
        }
    }
    pub fn text<'a>(&'a self, draft: &'a Draft) -> &'a str {
        match self {
            Self::Option { index } => draft.options.get(*index).map_or("", String::as_str),
            Self::Other { text } | Self::Delegated { text } => text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Question,
    Review,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub session_id: String,
    pub agent_role: String,
    pub kind: Kind,
    pub draft: Draft,
    /// Sanitized action for review or effect reconciliation; empty for agent task questions.
    pub action: String,
}
impl Question {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 128
            && !self.session_id.is_empty()
            && self.session_id.len() <= 128
            && self.agent_role.len() <= 128
            && self.draft.valid()
            && self.action.len() <= 16_384
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListRequest {
    pub session_id: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListResponse {
    pub version: u32,
    pub session_id: String,
    pub questions: Vec<Question>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerRequest {
    pub session_id: String,
    pub question_id: String,
    pub answer: Answer,
}

pub fn definition() -> serde_json::Value {
    serde_json::json!({"type":"function","name":TOOL,"description":"Ask for information or a choice that genuinely requires the operator. First use recorded instructions and available tools; prepare missing builds or tooling on permitted compute instead of asking for a pre-existing environment. Only this agent waits; other agents continue. After five minutes, bounded Guardian advice can resume task work; it is not an operator answer, a verified fact or consent. Supply 2–6 choices; the UI adds Other. Do not use this tool for automatic tool approvals, secrets, or to bypass a denial.","parameters":{"type":"object","properties":{"question":{"type":"string","minLength":1,"maxLength":2048},"options":{"type":"array","minItems":2,"maxItems":6,"items":{"type":"string","minLength":1,"maxLength":240}}},"required":["question","options"],"additionalProperties":false}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choices_and_other_have_explicit_bounded_answers() {
        let draft = Draft {
            question: "Choose a synthetic output format.".into(),
            options: vec!["Table".into(), "Text".into()],
        };
        assert!(draft.valid());
        assert!(Answer::Option { index: 1 }.valid(&draft));
        assert!(!Answer::Option { index: 2 }.valid(&draft));
        assert!(!Answer::Other { text: " ".into() }.valid(&draft));
        let answer = Answer::Other {
            text: "Example diagram".into(),
        };
        assert!(answer.valid(&draft));
        assert_eq!(
            serde_json::from_str::<Answer>(&serde_json::to_string(&answer).unwrap()).unwrap(),
            answer
        );
        assert!(
            !Draft {
                options: vec!["A".into(), " a ".into()],
                ..draft.clone()
            }
            .valid()
        );
        assert!(
            !Draft {
                options: vec!["A".into(), "Other".into()],
                ..draft
            }
            .valid()
        );
        assert!(
            serde_json::from_str::<Answer>(r#"{"kind":"option","index":0,"text":"ambiguous"}"#)
                .is_err()
        );
    }
}
