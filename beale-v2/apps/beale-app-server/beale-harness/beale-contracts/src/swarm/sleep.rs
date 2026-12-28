//! Bounded coordination waits. Commands use the coordinator's normal review policy.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const TOOL: &str = "swarm_sleep";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MessageDelivery {
    pub channel: super::MessageChannel,
    pub note: super::BoardMessage,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub command: String,
    pub shell: Option<String>,
    pub machine: Option<String>,
    #[serde(default = "command_timeout")]
    pub timeout_seconds: u64,
}
fn command_timeout() -> u64 {
    30
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Polling {
    pub command: Command,
    #[serde(default = "poll_interval")]
    pub interval_seconds: u64,
}
fn poll_interval() -> u64 {
    5
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub reason: String,
    pub duration_seconds: u64,
    pub polling: Option<Polling>,
    #[serde(default)]
    pub pending_commands: Vec<Command>,
}
impl Request {
    pub fn is_plain(&self) -> bool {
        self.polling.is_none() && self.pending_commands.is_empty()
    }
    pub fn valid(&self) -> bool {
        !self.reason.trim().is_empty()
            && self.reason.len() <= 512
            && !self.reason.chars().any(char::is_control)
            && (1..=3600).contains(&self.duration_seconds)
            && self.pending_commands.len() <= 4
            && self
                .polling
                .as_ref()
                .is_none_or(|p| (1..=300).contains(&p.interval_seconds))
            && self
                .pending_commands
                .iter()
                .chain(self.polling.iter().map(|p| &p.command))
                .all(|c| {
                    !c.command.trim().is_empty()
                        && c.command.len() <= 16_384
                        && (1..=600).contains(&c.timeout_seconds)
                        && c.shell.as_ref().is_none_or(|s| {
                            ["powershell", "pwsh", "cmd", "sh", "bash", "zsh", "fish"]
                                .contains(&s.as_str())
                        })
                        && c.machine.as_ref().is_none_or(|m| {
                            !m.is_empty() && m.len() <= 128 && !m.chars().any(char::is_control)
                        })
                        && !(c.shell.is_some() && c.machine.is_some())
                })
            && self
                .pending_commands
                .iter()
                .chain(self.polling.iter().map(|p| &p.command))
                .map(|c| c.command.len())
                .sum::<usize>()
                <= 16_384
    }
}

pub fn definition() -> Value {
    let command = json!({"type":"object","properties":{
        "command":{"type":"string","minLength":1,"maxLength":16384,"description":"Shell script or command. Exit zero means success; a polling command exits nonzero while still waiting."},
        "shell":{"type":"string","enum":["powershell","pwsh","cmd","sh","bash","zsh","fish"],"description":"Optional installed shell on the coordinating app server. Omit to use its default shell."},
        "machine":{"type":"string","minLength":1,"maxLength":128,"description":"Optional registered Hive VM ID, using its normal command transport. Cannot be combined with shell."},
        "timeout_seconds":{"type":"integer","minimum":1,"maximum":600,"default":30}
    },"required":["command"],"additionalProperties":false});
    json!({"type":"function","name":TOOL,
        "description":"Main agent and orchestrator only: wait with a visible countdown and reason instead of shell sleeps. Optionally poll a command after each interval; exit zero ends the wait early, nonzero continues. Then run pending_commands in order, stopping on failure. Polling and pending commands are reviewed individually at execution time and run on the coordinating app server unless machine selects a Hive VM. Stop cancels the wait and skips remaining commands. Urgent messages interrupt sleep or polling and skip pending commands so you can respond first. A plain sleep needs no command review.",
        "parameters":{"type":"object","properties":{
            "reason":{"type":"string","minLength":1,"maxLength":512},
            "duration_seconds":{"type":"integer","minimum":1,"maximum":3600},
            "polling":{"type":"object","properties":{"command":command.clone(),"interval_seconds":{"type":"integer","minimum":1,"maximum":300,"default":5}},"required":["command"],"additionalProperties":false},
            "pending_commands":{"type":"array","maxItems":4,"items":command}
        },"required":["reason","duration_seconds"],"additionalProperties":false}})
}

/// Delegated agents can wait for coordination without acquiring host execution.
pub fn plain_definition() -> Value {
    let mut tool = definition();
    tool["description"] = json!(
        "Wait for coordination with a visible countdown and reason instead of repeated immediate polling or shell sleeps. Urgent messages wake you early. Stop cancels the wait. This assignment supports plain waits only; polling scripts and pending commands are unavailable."
    );
    if let Some(properties) = tool["parameters"]["properties"].as_object_mut() {
        properties.remove("polling");
        properties.remove("pending_commands");
    }
    tool
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_progress_round_trips_with_its_tool_identity_and_deadline() {
        use prost::Message;
        let event = crate::v1::SessionStreamEvent {
            kind: crate::v1::SessionStreamKind::SleepUpdated as i32,
            sleep: Some(crate::v1::SessionSleepState {
                tool_id: "sleep-example".into(),
                deadline_ms: 123_000,
                phase: "waiting".into(),
            }),
            ..Default::default()
        };
        assert_eq!(
            crate::v1::SessionStreamEvent::decode(event.encode_to_vec().as_slice()).unwrap(),
            event
        );
    }
    #[test]
    fn requests_have_bounded_waits_commands_and_explicit_machine_selection() {
        let mut request: Request = serde_json::from_value(
            json!({"reason":"Waiting for example results","duration_seconds":30}),
        )
        .unwrap();
        assert!(request.valid());
        request.duration_seconds = 0;
        assert!(!request.valid());
        request.duration_seconds = 3601;
        assert!(!request.valid());
        request.duration_seconds = 30;
        request.pending_commands.push(
            serde_json::from_value(
                json!({"command":"echo example","shell":"sh","machine":"vm-example"}),
            )
            .unwrap(),
        );
        assert!(!request.valid());
        request.pending_commands[0].machine = None;
        assert!(request.valid());
        assert!(
            serde_json::from_value::<Request>(
                json!({"reason":"example","duration_seconds":2,"unknown":true})
            )
            .is_err()
        );
    }
}
