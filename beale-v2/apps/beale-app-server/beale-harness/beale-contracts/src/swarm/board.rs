//! Authenticated, read-only operator view of Swarm messages by channel.
use super::{BoardMessage, MAX_BOARD_MESSAGE_BYTES, MAX_BOARD_PAGE, MessageChannel, identifier};
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/swarm/board";
pub const VERSION: u32 = 3;
pub const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
    pub session_id: String,
    pub channel: MessageChannel,
    pub before_sequence: Option<u64>,
    pub after_sequence: Option<u64>,
    pub limit: usize,
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || !identifier(&self.workspace_id)
            || !identifier(&self.session_id)
            || !(1..=MAX_BOARD_PAGE).contains(&self.limit)
            || self.before_sequence == Some(0)
            || (self.before_sequence.is_some() && self.after_sequence.is_some())
            || self
                .before_sequence
                .is_some_and(|sequence| sequence > i64::MAX as u64)
            || self
                .after_sequence
                .is_some_and(|sequence| sequence > i64::MAX as u64)
        {
            return Err("invalid Swarm board request");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub run_id: String,
    pub recipient_role: Option<String>,
    pub note: BoardMessage,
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
                .any(|pair| pair[0].note.sequence >= pair[1].note.sequence)
            || self.entries.iter().any(|entry| {
                !identifier(&entry.run_id)
                    || !identifier(&entry.note.from_agent_id)
                    || entry.note.from_role.len() > 80
                    || entry.recipient_role.is_some() != entry.note.recipient_agent_id.is_some()
                    || entry
                        .recipient_role
                        .as_deref()
                        .is_some_and(|role| role.is_empty() || role.len() > 80)
                    || entry
                        .note
                        .recipient_agent_id
                        .as_deref()
                        .is_some_and(|id| !identifier(id))
                    || entry
                        .note
                        .reply_to_sequence
                        .is_some_and(|sequence| sequence == 0 || sequence >= entry.note.sequence)
                    || entry.note.message.is_empty()
                    || entry.note.message.len() > MAX_BOARD_MESSAGE_BYTES
                    || request
                        .before_sequence
                        .is_some_and(|sequence| entry.note.sequence >= sequence)
                    || request
                        .after_sequence
                        .is_some_and(|sequence| entry.note.sequence <= sequence)
            })
        {
            return Err("invalid Swarm board response");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_pages_are_session_bound_and_ordered() {
        let request = Request {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            channel: MessageChannel::Session,
            before_sequence: None,
            after_sequence: None,
            limit: 2,
        };
        request.validate().unwrap();
        let note = BoardMessage {
            sequence: 2,
            from_agent_id: "agent-example".into(),
            from_role: "worker".into(),
            recipient_agent_id: None,
            reply_to_sequence: Some(1),
            message: "Synthetic coordination".into(),
        };
        let mut response = Response {
            version: VERSION,
            workspace_id: request.workspace_id.clone(),
            session_id: request.session_id.clone(),
            entries: vec![Entry {
                run_id: "run-example".into(),
                recipient_role: None,
                note,
            }],
            has_more: false,
        };
        response.validate(&request).unwrap();
        response.session_id = "session-other".into();
        assert!(response.validate(&request).is_err());
        response.session_id = request.session_id.clone();
        response.entries[0].note.sequence = 1;
        assert!(response.validate(&request).is_err());
        response.entries[0].note.sequence = 2;
        response.entries[0].note.recipient_agent_id = Some("recipient-example".into());
        assert!(response.validate(&request).is_err());
        response.entries[0].recipient_role = Some("orchestrator".into());
        response.validate(&request).unwrap();
    }
}
