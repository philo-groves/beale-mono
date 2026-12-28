//! Observed host phase durations, in milliseconds. Missing history is unknown.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    ReviewQueue,
    AutoReview,
    Guardian,
    Inspection,
    ReviewBackoff,
    ProviderInference,
    ProviderBackoff,
    WorkspaceQueue,
    ToolExecution,
    OperatorWait,
    CoordinationWait,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timings {
    pub elapsed_ms: BTreeMap<Phase, u64>,
    pub current_phase: Option<Phase>,
    pub phase_started_at_ms: Option<u64>,
    pub observed_through_ms: Option<u64>,
    pub interrupted: bool,
}
