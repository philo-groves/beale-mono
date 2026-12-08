//! Read-only, session-scoped Swarm coordination activity for the operator.
use super::{MAX_BOARD_PAGE, identifier};
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/swarm/activity";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
    pub session_id: String,
    pub after_sequence: Option<u64>,
    pub limit: usize,
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || !identifier(&self.workspace_id)
            || !identifier(&self.session_id)
            || !(1..=MAX_BOARD_PAGE).contains(&self.limit)
            || self
                .after_sequence
                .is_some_and(|value| value > i64::MAX as u64)
        {
            return Err("invalid Swarm activity request");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Spawned,
    CancellationRequested,
    Message,
    Steered,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub sequence: u64,
    pub run_id: String,
    pub kind: Kind,
    pub actor_id: String,
    pub target_id: Option<String>,
    pub detail: String,
    pub at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub workspace_id: String,
    pub session_id: String,
    pub entries: Vec<Entry>,
    pub has_more: bool,
}

impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        if self.version != VERSION
            || self.workspace_id != request.workspace_id
            || self.session_id != request.session_id
            || self.entries.len() > request.limit
            || self
                .entries
                .windows(2)
                .any(|pair| pair[0].sequence >= pair[1].sequence)
            || self.entries.iter().any(|entry| {
                entry.sequence == 0
                    || !identifier(&entry.run_id)
                    || !identifier(&entry.actor_id)
                    || entry.target_id.as_deref().is_some_and(|id| !identifier(id))
                    || entry.detail.len() > 512
                    || entry.at_ms == 0
                    || request
                        .after_sequence
                        .is_some_and(|cursor| entry.sequence <= cursor)
            })
        {
            return Err("invalid Swarm activity response");
        }
        Ok(())
    }
}
