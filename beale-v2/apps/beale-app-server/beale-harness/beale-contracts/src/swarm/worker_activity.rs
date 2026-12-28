//! Bounded, host-observed worker activity returned by `swarm_status`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Unknown,
    Queued,
    Dispatching,
    WaitingChildren,
    Ready,
    Inference,
    ToolExecution,
    Review,
    WaitingUser,
    ProviderBackoff,
    Recovering,
    Finalizing,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewWait {
    /// A review is pending but its reviewer stage is not yet observed.
    Pending,
    AutoReview,
    Guardian,
    Operator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderWait {
    Request,
    RetryBackoff,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub phase: Phase,
    /// Registered tool name only. Never arguments, commands or review content.
    pub active_tool: Option<String>,
    #[serde(default)]
    pub active_operation_id: Option<String>,
    /// None means phase timing was not observed for this historical assignment.
    #[serde(default)]
    pub wait_timings: Option<crate::timing::Timings>,
    /// Host time of the last accepted progress, operation or phase transition.
    /// Heartbeats and status reads do not advance this timestamp.
    pub last_progress_at_ms: Option<u64>,
    /// Admission time of the most recent inference attempt, not a heartbeat.
    pub last_inference_at_ms: Option<u64>,
    pub last_inference_completed_at_ms: Option<u64>,
    pub review_wait: Option<ReviewWait>,
    pub provider_wait: Option<ProviderWait>,
    /// The lease/operation no longer establishes live execution. Historical
    /// timestamps remain useful, but must not be interpreted as a live wait.
    pub stale: bool,
}

/// Existing lineage fields remain at their established positions. Activity is
/// an observation, never persisted as part of the Swarm agent/run record.
#[derive(Clone, Debug, Serialize)]
pub struct StatusAgent {
    #[serde(flatten)]
    pub agent: super::Agent,
    pub activity: Activity,
    pub details_truncated: bool,
    pub holds: super::holds::Effective,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_round_trips_with_explicit_unknown_times_and_bounded_metadata() {
        let activity = Activity {
            phase: Phase::Review,
            active_tool: Some("example_read".into()),
            review_wait: Some(ReviewWait::Guardian),
            ..Activity::default()
        };
        let value = serde_json::to_value(&activity).unwrap();
        assert_eq!(value["phase"], "review");
        assert_eq!(value["review_wait"], "guardian");
        assert!(value["last_inference_at_ms"].is_null());
        assert_eq!(serde_json::from_value::<Activity>(value).unwrap(), activity);
    }
}
