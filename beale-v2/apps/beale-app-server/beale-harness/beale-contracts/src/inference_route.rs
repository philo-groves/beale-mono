//! Authenticated app-server to app-server model inference.
use crate::runner::InferenceResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CHECK_PATH: &str = "/v2/inference/check";
pub const STEP_PATH: &str = "/v2/inference/step";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCheck {
    pub provider: i32,
    pub method: i32,
    pub model: String,
    #[serde(default)]
    pub research_mode: crate::workspace_mode::WorkspaceMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelAvailability {
    pub available: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepRequest {
    pub model: ModelCheck,
    pub input: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<crate::inference::ContextUsage>,
    pub tools: Vec<Value>,
    pub instructions: String,
    pub reasoning_effort: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepResponse {
    pub result: InferenceResult,
}
