//! Explicit coordination pauses. They never grant authorization or clear review denials.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub const TOOL: &str = "swarm_hold";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub agent_id: String,
    pub operation_id: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Create {
        agent_id: String,
        reason: String,
        source: Option<Source>,
    },
    List {
        #[serde(default)]
        agent_id: String,
        after_hold_id: Option<String>,
        #[serde(default)]
        include_released: bool,
    },
    Read {
        hold_id: String,
    },
    Acknowledge {
        hold_id: String,
        expected_revision: u64,
        note: String,
    },
    Release {
        hold_id: String,
        expected_revision: u64,
        note: String,
    },
    Transfer {
        hold_id: String,
        expected_revision: u64,
        new_owner_agent_id: String,
        note: String,
    },
    History {
        hold_id: String,
        #[serde(default)]
        after_sequence: u64,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    pub id: String,
    pub revision: u64,
    pub target_agent_id: String,
    pub owner_agent_id: String,
    pub created_by_agent_id: String,
    pub reason: String,
    pub source: Option<Source>,
    pub active: bool,
    pub last_change_note: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub owner_agent_id: String,
    pub target_agent_id: String,
    pub revision: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Effective {
    pub count: usize,
    pub holds: Vec<Summary>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub sequence: u64,
    pub hold_id: String,
    pub revision: u64,
    pub actor_agent_id: String,
    pub owner_agent_id: String,
    pub target_agent_id: String,
    pub kind: String,
    pub note: String,
    pub at_ms: u64,
}
pub fn note_valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
}
pub fn definition() -> Value {
    json!({"type":"function","name":TOOL,"description":"Manage explicit coordination holds over a recorded agent subtree. create makes you the owner; it blocks new research tool effects and delegation in that subtree at the next boundary without undoing in-flight work. Coordination, provenance inspection and plain waits remain available. list/read show ownership and acknowledgements. acknowledge records receipt, never clearance. Only the current owner can release or transfer with the current expected_revision and a note. The main agent may explicitly adopt an inactive owner's hold by transferring it to itself; this never clears unknown effects, user restrictions or review denials. history returns an audited event page. A new assignment does not clear inherited holds. No action here approves a target operation.",
    "parameters":{"type":"object","properties":{
      "action":{"type":"string","enum":["create","list","read","acknowledge","release","transfer","history"]},
      "agent_id":{"type":"string","maxLength":128},"hold_id":{"type":"string","minLength":1,"maxLength":128},
      "reason":{"type":"string","minLength":1,"maxLength":512},"note":{"type":"string","minLength":1,"maxLength":512},
      "source":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128},"operation_id":{"type":"string","minLength":1,"maxLength":128}},"required":["agent_id","operation_id"],"additionalProperties":false},
      "expected_revision":{"type":"integer","minimum":1},"new_owner_agent_id":{"type":"string","minLength":1,"maxLength":128},
      "after_hold_id":{"type":"string","minLength":1,"maxLength":128},"include_released":{"type":"boolean","default":false},
      "after_sequence":{"type":"integer","minimum":0,"default":0}},"required":["action"],"additionalProperties":false,
    "oneOf":[
      {"properties":{"action":{"const":"create"}},"required":["agent_id","reason"]},
      {"properties":{"action":{"const":"list"}}},
      {"properties":{"action":{"const":"read"}},"required":["hold_id"]},
      {"properties":{"action":{"const":"acknowledge"}},"required":["hold_id","expected_revision","note"]},
      {"properties":{"action":{"const":"release"}},"required":["hold_id","expected_revision","note"]},
      {"properties":{"action":{"const":"transfer"}},"required":["hold_id","expected_revision","new_owner_agent_id","note"]},
      {"properties":{"action":{"const":"history"}},"required":["hold_id"]}]}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hold_mutations_require_explicit_identity_revision_and_explanation() {
        let definition = definition();
        for value in [
            json!({"action":"release","hold_id":"hold-example"}),
            json!({"action":"create","agent_id":"agent-example"}),
            json!({"action":"transfer","hold_id":"hold-example","expected_revision":1,"note":"Synthetic transfer"}),
        ] {
            assert!(crate::tool_arguments::validate(&definition, &value).is_err());
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        crate::tool_arguments::validate(&definition,&json!({"action":"release","hold_id":"hold-example","expected_revision":1,"note":"Synthetic reconciliation"})).unwrap();
        assert!(note_valid("Synthetic note"));
        assert!(!note_valid("  "));
        assert!(!note_valid("line\nline"));
        assert!(!note_valid(&"界".repeat(200)));
    }
}
