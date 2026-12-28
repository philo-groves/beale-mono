//! Portable Swarm views and model tool inputs. Execution configuration is host-only.
pub mod activity;
pub mod artifacts;
pub mod board;
pub mod execution;
pub mod holds;
pub mod objects;
pub mod research_progress;
pub mod sleep;
pub mod status;
pub mod tool_receipts;
pub mod worker_activity;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageChannel {
    Workspace,
    #[default]
    Session,
    Shout,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessagePriority {
    #[default]
    Standard,
    Urgent,
}
impl MessagePriority {
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Urgent => "urgent",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "standard" => Some(Self::Standard),
            "urgent" => Some(Self::Urgent),
            _ => None,
        }
    }
}

#[cfg(test)]
mod priority_tests {
    use super::*;
    #[test]
    fn message_priority_defaults_standard_and_only_accepts_standard_or_urgent() {
        let old: ChannelPost =
            serde_json::from_value(serde_json::json!({"message":"Synthetic message"})).unwrap();
        assert_eq!(old.priority, MessagePriority::Standard);
        let urgent: ChannelPost = serde_json::from_value(
            serde_json::json!({"message":"Synthetic message","priority":"urgent"}),
        )
        .unwrap();
        assert_eq!(urgent.post().priority, MessagePriority::Urgent);
        assert!(
            serde_json::from_value::<ChannelPost>(
                serde_json::json!({"message":"Synthetic message","priority":"critical"})
            )
            .is_err()
        );
        let old_message:BoardMessage=serde_json::from_value(serde_json::json!({"sequence":1,"from_agent_id":"agent-example","from_role":"worker","recipient_agent_id":null,"reply_to_sequence":null,"message":"Synthetic older message"})).unwrap();
        assert_eq!(old_message.priority, MessagePriority::Standard);
    }
}
impl MessageChannel {
    pub fn key(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Session => "session",
            Self::Shout => "shout",
        }
    }
}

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

/// Swarm coordination payload, separate from workspace findings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardPost {
    #[serde(default)]
    pub priority: MessagePriority,
    pub message: String,
    #[serde(default)]
    pub recipient_agent_id: Option<String>,
    #[serde(default)]
    pub reply_to_sequence: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelPost {
    #[serde(default)]
    pub priority: MessagePriority,
    #[serde(default)]
    pub channel: MessageChannel,
    pub message: String,
    #[serde(default)]
    pub recipient_agent_id: Option<String>,
    #[serde(default)]
    pub reply_to_sequence: Option<u64>,
}
impl ChannelPost {
    pub fn post(self) -> BoardPost {
        BoardPost {
            priority: self.priority,
            message: self.message,
            recipient_agent_id: self.recipient_agent_id,
            reply_to_sequence: self.reply_to_sequence,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRead {
    pub after_sequence: u64,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelRead {
    #[serde(default)]
    pub channel: MessageChannel,
    pub after_sequence: u64,
    pub limit: usize,
}
impl ChannelRead {
    pub fn read(self) -> BoardRead {
        BoardRead {
            after_sequence: self.after_sequence,
            limit: self.limit,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardMessage {
    #[serde(default)]
    pub priority: MessagePriority,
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
pub struct DelegateCall {
    pub role: String,
    pub task: String,
    pub purpose: Purpose,
    #[serde(default)]
    pub allow_subdelegation: bool,
    #[serde(default)]
    pub parent_agent_id: Option<String>,
}
impl DelegateCall {
    pub fn request(self) -> Delegate {
        Delegate {
            role: self.role,
            task: self.task,
            purpose: self.purpose,
            allow_subdelegation: self.allow_subdelegation,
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
    fn message_channel_defaults_to_session_and_rejects_unknown_scope() {
        let post: ChannelPost = serde_json::from_value(serde_json::json!({
            "message": "Synthetic coordination note"
        }))
        .unwrap();
        assert_eq!(post.channel, MessageChannel::Session);
        let read: ChannelRead = serde_json::from_value(serde_json::json!({
            "channel": "shout", "after_sequence": 0, "limit": 20
        }))
        .unwrap();
        assert_eq!(read.channel, MessageChannel::Shout);
        assert!(
            serde_json::from_value::<ChannelPost>(serde_json::json!({
                "channel": "global", "message": "Synthetic note"
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<ChannelRead>(serde_json::json!({
                "after_sequence": 0, "limit": 20, "workspace_id": "workspace-example"
            }))
            .is_err()
        );
    }

    #[test]
    fn tool_inputs_are_bounded_and_cannot_choose_host_configuration() {
        let approval: DelegateCall = serde_json::from_value(serde_json::json!({
            "role": "reviewer",
            "task": "Review synthetic evidence",
            "purpose": "validation",
            "parent_agent_id": "worker-example"
        }))
        .unwrap();
        assert_eq!(approval.parent_agent_id.as_deref(), Some("worker-example"));
        assert!(!approval.request().allow_subdelegation);
        assert!(
            serde_json::from_value::<DelegateCall>(serde_json::json!({
                "role": "worker",
                "task": "Example task",
                "purpose": "discovery",
                "runner_id": "other"
            }))
            .is_err()
        );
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
