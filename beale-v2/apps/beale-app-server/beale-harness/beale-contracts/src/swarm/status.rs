//! Live, bounded roster pages; full agent text is read separately.
use super::{
    AgentStatus, SteeringNote, research_progress::ResearchProgress, worker_activity::StatusAgent,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub const MAX_PAGE_BYTES: usize = 7_600;
pub const TOOL: &str = "swarm_status";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextField {
    Task,
    Answer,
    Steering,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub agent_id: String,
    pub after_agent_id: Option<String>,
    #[serde(default = "count_limit")]
    pub limit: usize,
    #[serde(default)]
    pub statuses: Vec<AgentStatus>,
    pub field: Option<TextField>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "text_limit")]
    pub page_bytes: usize,
}
fn count_limit() -> usize {
    8
}
fn text_limit() -> usize {
    2048
}
impl Request {
    pub fn valid(&self) -> bool {
        (self.agent_id.is_empty() || super::identifier(&self.agent_id))
            && self.after_agent_id.as_deref().is_none_or(super::identifier)
            && (1..=25).contains(&self.limit)
            && (1..=4096).contains(&self.page_bytes)
            && self.offset <= 8 * 1024 * 1024
            && self.statuses.len() <= 8
            && !self
                .statuses
                .iter()
                .enumerate()
                .any(|(i, s)| self.statuses[..i].contains(s))
            && if self.field.is_some() {
                self.after_agent_id.is_none() && self.statuses.is_empty()
            } else {
                self.offset == 0
            }
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub queued: usize,
    pub dispatching: usize,
    pub running: usize,
    pub joining: usize,
    pub uncertain: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
}
impl Counts {
    pub fn add(&mut self, status: AgentStatus) {
        *match status {
            AgentStatus::Queued => &mut self.queued,
            AgentStatus::Dispatching => &mut self.dispatching,
            AgentStatus::Running => &mut self.running,
            AgentStatus::Joining => &mut self.joining,
            AgentStatus::Uncertain => &mut self.uncertain,
            AgentStatus::Completed => &mut self.completed,
            AgentStatus::Failed => &mut self.failed,
            AgentStatus::Cancelled => &mut self.cancelled,
        } += 1;
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Page {
    pub observed_at_ms: u64,
    pub run_revision: u64,
    pub scope_agent_id: String,
    pub total_agents: usize,
    pub matched_agents: usize,
    pub counts: Counts,
    pub agents: Vec<StatusAgent>,
    pub next_after_agent_id: Option<String>,
    pub has_more: bool,
    /// Compatibility with earlier status callers; identical to has_more.
    pub truncated: bool,
    pub steering: Vec<SteeringNote>,
    pub steering_truncated: bool,
    pub orchestrator_agent_id: Option<String>,
    pub max_concurrent_agents: u32,
    pub research_progress: Option<ResearchProgress>,
    pub guidance: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct TextPage {
    pub observed_at_ms: u64,
    pub run_revision: u64,
    pub agent_id: String,
    pub field: TextField,
    pub text: String,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub total_bytes: usize,
}
pub fn definition() -> Value {
    json!({"type":"function","name":TOOL,
    "description":"Read live status for yourself or a descendant subtree. Roster pages contain bounded task/answer previews and whole-subtree counts; follow next_after_agent_id with the same agent_id and statuses. Filter statuses to focus on active or failed work. Pages are live observations, not a frozen snapshot. Use field=task or answer for exact-agent full text in byte pages; field=steering reads your own full steering. Follow next_offset. Quiet timestamps alone do not establish a stall.",
    "parameters":{"type":"object","properties":{
      "agent_id":{"type":"string","maxLength":128,"default":""},"after_agent_id":{"type":"string","minLength":1,"maxLength":128},
      "limit":{"type":"integer","minimum":1,"maximum":25,"default":8},
      "statuses":{"type":"array","maxItems":8,"items":{"type":"string","enum":["queued","dispatching","running","joining","uncertain","completed","failed","cancelled"]}},
      "field":{"type":"string","enum":["task","answer","steering"]},"offset":{"type":"integer","minimum":0,"maximum":8388608,"default":0},
      "page_bytes":{"type":"integer","minimum":1,"maximum":4096,"default":2048}},"additionalProperties":false}})
}
