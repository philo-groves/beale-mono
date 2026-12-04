//! Replayable operator settlement of a dispatched execution whose outcome can
//! no longer be established. The host records the execution as interrupted; it
//! does not assert that a guest process stopped and never starts a replacement.
use super::*;
pub const PATH: &str = "/v1/swarm/tasks/abandon";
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
            return Err("invalid task abandonment");
        }
        Ok(())
    }
}
/// The settled assignment. Task and attempt state follow on the next
/// reconciliation pass, so no task revision is promised here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Abandoned {
    pub request: Request,
    pub assignment_id: String,
}
impl Abandoned {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        request.validate()?;
        if self.request != *request || !identifier(&self.assignment_id) {
            return Err("invalid task abandonment receipt");
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abandonment_receipt_binds_request_and_assignment() {
        let request = Request {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            task_id: "task-example".into(),
            operation_id: "operation-example".into(),
            expected_revision: 3,
        };
        let receipt = Abandoned {
            request: request.clone(),
            assignment_id: "assignment-example".into(),
        };
        receipt.validate(&request).unwrap();
        let mut changed = request.clone();
        changed.task_id = "task-other".into();
        assert!(receipt.validate(&changed).is_err());
        let mut encoded = serde_json::to_value(&request).unwrap();
        encoded["force"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Request>(encoded).is_err());
    }
}
