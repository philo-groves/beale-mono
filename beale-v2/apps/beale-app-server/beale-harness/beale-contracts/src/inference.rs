//! Provider message and usage types shared by the session loop.
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
