//! Replayable operator cancellation before task execution starts.
use super::*;
pub const PATH: &str = "/v1/swarm/tasks/cancel";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
    pub task_id: String,
    pub operation_id: String,
    pub expected_revision: u64,
}
impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || [&self.workspace_id, &self.task_id, &self.operation_id]
                .iter()
                .any(|id| !identifier(id))
        {
            return Err("invalid task cancellation");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancelled {
    pub request: Request,
    pub revision: u64,
}
impl Cancelled {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        request.validate()?;
        if self.request != *request || self.revision <= request.expected_revision {
            return Err("invalid task cancellation receipt");
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_receipt_binds_request_and_revision() {
        let request = Request {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            task_id: "task-example".into(),
            operation_id: "operation-example".into(),
            expected_revision: 3,
        };
        let receipt = Cancelled {
            request: request.clone(),
            revision: 4,
        };
        receipt.validate(&request).unwrap();
        let mut changed = request.clone();
        changed.task_id = "task-other".into();
        assert!(receipt.validate(&changed).is_err());
        changed = request.clone();
        changed.expected_revision = 4;
        assert!(receipt.validate(&changed).is_err());
        let mut encoded = serde_json::to_value(&request).unwrap();
        encoded["force"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Request>(encoded).is_err());
    }
}
