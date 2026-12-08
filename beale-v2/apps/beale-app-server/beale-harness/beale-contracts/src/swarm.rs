//! Portable Swarm views and model tool inputs. Execution configuration is host-only.
pub mod activity;
pub mod artifacts;
pub mod board;
pub mod execution;
pub mod objects;
use crate::{agent_state::Ending, runner::Purpose};
use serde::{Deserialize, Serialize};

pub const FEATURE_ID: &str = "beale-swarm";

pub const SCHEMA_VERSION: u32 = 2;
pub const MAX_AGENTS: usize = 1024;
pub const MAX_TASK_BYTES: usize = 16_384;
pub const MAX_RESULT_BYTES: usize = 65_536;
pub const MAX_STEERING_BYTES: usize = 4_096;
pub const MAX_BOARD_MESSAGE_BYTES: usize = 4_096;
pub const MAX_BOARD_PAGE: usize = 50;
pub const STEER_PATH: &str = "/v1/sessions/turns/{id}/steer";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringRequest {
    pub id: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteerAgent {
    pub agent_id: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringNote {
    pub sequence: u64,
    pub from: String,
    pub message: String,
}

/// Run-scoped coordination, separate from workspace findings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardPost {
    pub message: String,
    #[serde(default)]
    pub recipient_agent_id: Option<String>,
    #[serde(default)]
    pub reply_to_sequence: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRead {
    pub after_sequence: u64,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardMessage {
    pub sequence: u64,
    pub from_agent_id: String,
    pub from_role: String,
    pub recipient_agent_id: Option<String>,
    pub reply_to_sequence: Option<u64>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardPage {
    pub messages: Vec<BoardMessage>,
    pub next_sequence: u64,
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowId {
    pub name: String,
    pub version: u32,
}
impl FlowId {
    pub fn lineage() -> Self {
        Self {
            name: "lineage".into(),
            version: 1,
        }
    }
    pub fn orchestrated() -> Self {
        Self {
            name: "orchestrated".into(),
            version: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Queued,
    Dispatching,
    Running,
    Joining,
    Uncertain,
    Completed,
    Failed,
    Cancelled,
}
impl AgentStatus {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub ending: Ending,
    pub answer: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub id: String,
    pub assignment_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub task: String,
    pub purpose: Purpose,
    #[serde(default)]
    pub allow_subdelegation: bool,
    pub status: AgentStatus,
    pub cancel_requested: bool,
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub schema_version: u32,
    pub id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub flow: FlowId,
    pub revision: u64,
    pub root_agent_id: String,
    pub agents: Vec<Agent>,
}
impl Run {
    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }
    pub fn finished(&self) -> bool {
        self.agents.iter().all(|a| a.status.terminal())
    }
    pub fn contains_descendant(&self, ancestor: &str, id: &str) -> bool {
        let mut cursor = Some(id);
        for _ in 0..=self.agents.len() {
            let Some(current) = cursor else {
                return false;
            };
            if current == ancestor {
                return true;
            }
            cursor = self.agent(current).and_then(|a| a.parent_id.as_deref());
        }
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delegate {
    pub role: String,
    pub task: String,
    pub purpose: Purpose,
    #[serde(default)]
    pub allow_subdelegation: bool,
}
impl Delegate {
    pub fn validate(&self) -> Result<(), &'static str> {
        if text(&self.role, 80) && text(&self.task, MAX_TASK_BYTES) {
            Ok(())
        } else {
            Err("role or task is empty or exceeds its limit")
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSelection {
    pub agent_id: String,
}
pub fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
pub fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_inputs_are_bounded_and_cannot_choose_host_configuration() {
        assert!(
            serde_json::from_str::<Delegate>(
                r#"{"role":"worker","task":"Example task","runner_id":"other"}"#
            )
            .is_err()
        );
        assert!(
            Delegate {
                purpose: Purpose::Discovery,
                role: "worker".into(),
                task: "x".repeat(MAX_TASK_BYTES + 1),
                allow_subdelegation: false,
            }
            .validate()
            .is_err()
        );
        assert!(!identifier("../other"));
    }

    #[test]
    fn older_agent_records_default_to_no_subdelegation() {
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "id": "agent-example",
            "assignment_id": "assignment-example",
            "parent_id": "root-example",
            "role": "reviewer",
            "task": "Review synthetic evidence",
            "purpose": "discovery",
            "status": "running",
            "cancel_requested": false,
            "outcome": null
        }))
        .unwrap();
        assert!(!agent.allow_subdelegation);
    }
}
