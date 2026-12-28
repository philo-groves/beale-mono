//! Read-only, lineage-scoped inspection of committed tool actions and results.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const TOOL: &str = "swarm_tool_read";
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Arguments,
    #[default]
    Output,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub agent_id: String,
    pub operation_id: Option<String>,
    pub before_operation_id: Option<String>,
    #[serde(default)]
    pub field: Field,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
}
fn default_limit() -> usize {
    2048
}
impl Request {
    pub fn valid(&self) -> bool {
        let id = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        id(&self.agent_id)
            && self.operation_id.as_deref().is_none_or(id)
            && self.before_operation_id.as_deref().is_none_or(id)
            && (1..=4096).contains(&self.limit)
            && self.offset <= 8 * 1024 * 1024
            && if self.operation_id.is_some() {
                self.before_operation_id.is_none()
            } else {
                self.offset == 0 && self.field == Field::Output
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub operation_id: String,
    pub tool: String,
    pub is_error: bool,
    pub review_unavailable: bool,
    pub finished_at_ms: Option<u64>,
    #[serde(default)]
    pub timings: Option<crate::timing::Timings>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    List {
        agent_id: String,
        receipts: Vec<Receipt>,
        next_before_operation_id: Option<String>,
    },
    Read {
        agent_id: String,
        receipt: Receipt,
        field: Field,
        text: String,
        offset: usize,
        next_offset: Option<usize>,
        total_bytes: usize,
    },
}
pub fn definition() -> Value {
    json!({"type":"function","name":TOOL,
        "description":"Read existing committed tool receipts for yourself or a descendant. With only agent_id, list the newest five receipts; page older ones with before_operation_id. Supply an exact operation_id to read redacted arguments or output by byte offset/limit. Inspect original action and denial/error text instead of relying on summaries. This read does not execute or re-review the action, clear a denial or branch hold, or create fresh validation evidence.",
        "parameters":{"type":"object","properties":{
            "agent_id":{"type":"string","minLength":1,"maxLength":128},
            "operation_id":{"type":"string","minLength":1,"maxLength":128},
            "before_operation_id":{"type":"string","minLength":1,"maxLength":128},
            "field":{"type":"string","enum":["arguments","output"],"default":"output"},
            "offset":{"type":"integer","minimum":0,"maximum":8388608,"default":0},
            "limit":{"type":"integer","minimum":1,"maximum":4096,"default":2048}
        },"required":["agent_id"],"additionalProperties":false}})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipt_selection_and_pagination_have_distinct_bounded_modes() {
        let mut request: Request =
            serde_json::from_value(json!({"agent_id":"agent-example"})).unwrap();
        assert!(request.valid());
        request.offset = 1;
        assert!(!request.valid());
        request.operation_id = Some("operation-example".into());
        assert!(request.valid());
        request.before_operation_id = Some("older-example".into());
        assert!(!request.valid());
    }
}
