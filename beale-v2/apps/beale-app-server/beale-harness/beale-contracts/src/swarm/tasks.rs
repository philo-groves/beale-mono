//! Workspace-owned planned actions. Runs own execution attempts, not tasks.
//! The versioned read-only client envelope explicitly publishes these documents.
pub mod client;
use super::{identifier, text};
use crate::runner::Purpose;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_DEPENDENCIES: usize = 64;

/// Declaration order is dispatch order: highest priority first, FIFO within it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Urgent,
    High,
    #[default]
    Normal,
    Low,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub description: String,
    /// Detailed action/context, without provider credentials or host configuration.
    pub instructions: String,
    /// What would make the action unnecessary. Requires an explicit decision.
    pub invalidation_condition: String,
    pub completion_criteria: String,
    pub priority: Priority,
    pub purpose: Purpose,
    /// All must complete successfully; invalidation is not successful completion.
    pub depends_on: Vec<String>,
}
impl TaskSpec {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !text(&self.description, 240)
            || !text(&self.instructions, 16_384)
            || !text(&self.invalidation_condition, 4_096)
            || !text(&self.completion_criteria, 4_096)
        {
            return Err("task text is empty or exceeds its limit");
        }
        if self.depends_on.len() > MAX_DEPENDENCIES
            || self.depends_on.iter().any(|id| !identifier(id))
            || self
                .depends_on
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.depends_on.len()
        {
            return Err("invalid or duplicate task dependencies");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Planned,
    Queued,
    Running,
    Blocked,
    Completed,
    Failed,
    Cancelled,
    Invalidated,
}

/// Host-derived provenance. Model inputs do not choose workspace or actor IDs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Origin {
    Operator,
    Agent {
        run_id: String,
        agent_id: String,
    },
    /// Harness-created assessment of one completed attempt; never assessed recursively.
    Assessment {
        task_id: String,
        attempt_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub schema_version: u32,
    pub id: String,
    pub workspace_id: String,
    pub revision: u64,
    pub spec: TaskSpec,
    pub origin: Origin,
    pub status: TaskStatus,
    /// Human-readable reason for a blocked or terminal state, not a predicate.
    pub status_reason: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptStatus {
    Queued,
    Dispatching,
    Running,
    /// Outcome unknown; retains ownership and forbids a new attempt.
    Uncertain,
    Completed,
    Failed,
    Cancelled,
}
impl AttemptStatus {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Execution history is separate so tasks survive the completion of a run.
/// A later attempt may use a different run, agent, and assignment identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub schema_version: u32,
    pub id: String,
    pub task_id: String,
    pub task_revision: u64,
    /// Exact plan at admission; later task edits must not rewrite an attempt.
    pub spec: TaskSpec,
    pub run_id: String,
    pub agent_id: String,
    pub assignment_id: String,
    pub status: AttemptStatus,
    pub queued_at_ms: u64,
    pub started_at_ms: Option<u64>,
    pub finished_at_ms: Option<u64>,
    pub status_reason: Option<String>,
}

/// Host admission into a selected run. Workspace and execution identities are
/// derived from that run; retry the same operation after a lost response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueTask {
    pub task_id: String,
    pub expected_revision: u64,
    pub role: String,
}
impl QueueTask {
    pub fn validate(&self) -> Result<(), &'static str> {
        if identifier(&self.task_id) && text(&self.role, 80) {
            Ok(())
        } else {
            Err("invalid task admission")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Admission {
    pub task: Task,
    pub attempt: Attempt,
    pub agent: super::Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Complete,
    Invalidate,
}

/// An assessment, not a verifier verdict. References identify supporting records;
/// they do not independently establish a vulnerability finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecideTask {
    pub task_id: String,
    pub expected_revision: u64,
    pub decision: DecisionKind,
    pub reason: String,
    pub evidence_refs: Vec<String>,
}
impl DecideTask {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !identifier(&self.task_id)
            || !text(&self.reason, 4096)
            || self.evidence_refs.len() > 32
            || self.evidence_refs.iter().any(|value| !text(value, 512))
        {
            return Err("invalid task decision");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRecord {
    pub request: DecideTask,
    pub origin: Origin,
    pub recorded_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionResult {
    pub task: Task,
    pub decision: DecisionRecord,
}

/// Empty task_id lists the workspace's tasks; otherwise page through that task's
/// attempts. after_id is the corresponding task/attempt cursor, not a run ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskQuery {
    pub task_id: String,
    pub after_id: String,
    pub limit: u32,
}
impl TaskQuery {
    pub fn validate(&self) -> Result<(), &'static str> {
        if (self.task_id.is_empty() || identifier(&self.task_id))
            && (self.after_id.is_empty() || identifier(&self.after_id))
            && (1..=5).contains(&self.limit)
        {
            Ok(())
        } else {
            Err("invalid task query")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttemptObservation {
    pub attempt: Attempt,
    pub outcome: Option<super::Outcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskObservation {
    List {
        tasks: Vec<Task>,
        next_after_id: Option<String>,
    },
    Detail {
        task: Box<Task>,
        attempts: Vec<AttemptObservation>,
        decision: Option<DecisionRecord>,
        next_after_id: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_input_is_bounded_and_cannot_choose_execution_identity() {
        let input = serde_json::json!({
            "description":"Inspect the synthetic parser", "instructions":"Inspect the local fixture.",
            "invalidation_condition":"The fixture is removed.", "completion_criteria":"Record the inspection result.",
            "priority":"normal", "purpose":"discovery", "depends_on":[]
        });
        let mut spec: TaskSpec = serde_json::from_value(input.clone()).unwrap();
        spec.validate().unwrap();
        spec.depends_on = vec!["example-task".into(), "example-task".into()];
        assert!(spec.validate().is_err());
        spec.depends_on.clear();
        spec.description = "x".repeat(241);
        assert!(spec.validate().is_err());
        let mut exempt = input.clone();
        exempt["origin"] = serde_json::json!({"kind":"assessment","task_id":"task-example","attempt_id":"attempt-example"});
        assert!(serde_json::from_value::<TaskSpec>(exempt).is_err());
        let mut injected = input;
        injected["runner_id"] = "example-runner".into();
        assert!(serde_json::from_value::<TaskSpec>(injected).is_err());
        assert!(!AttemptStatus::Uncertain.terminal());
        assert!(Priority::High < Priority::Normal);
    }

    #[test]
    fn task_query_and_decision_contracts_reject_unbounded_or_host_selected_fields() {
        let mut query = TaskQuery {
            task_id: String::new(),
            after_id: String::new(),
            limit: 5,
        };
        assert!(query.validate().is_ok());
        query.limit = 6;
        assert!(query.validate().is_err());
        let mut decision = DecideTask {
            task_id: "task-example".into(),
            expected_revision: 0,
            decision: DecisionKind::Invalidate,
            reason: "The example input was removed.".into(),
            evidence_refs: vec![],
        };
        assert!(decision.validate().is_ok());
        let mut injected = serde_json::to_value(&decision).unwrap();
        injected["agent_id"] = "agent-other".into();
        assert!(serde_json::from_value::<DecideTask>(injected).is_err());
        decision.evidence_refs = vec!["x".repeat(513)];
        assert!(decision.validate().is_err());
        decision.evidence_refs = vec!["example-record".into(); 33];
        assert!(decision.validate().is_err());
        assert!(serde_json::from_value::<QueueTask>(serde_json::json!({"task_id":"task-example","expected_revision":0,"role":"worker","runner_id":"runner-example"})).is_err());
    }
}
