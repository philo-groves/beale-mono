//! Operator task creation and atomic admission. Dispatch remains host-owned.
use super::*;

pub const SUBMIT_PATH: &str = "/v1/swarm/tasks/create";
// Allows both current plan and attempt snapshot with worst-case JSON escaping.
pub const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rejected {
    pub version: u32,
    pub operation_id: String,
    /// True only after the host verified that no creation receipt exists.
    pub uncommitted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submit {
    pub version: u32,
    pub workspace_id: String,
    pub operation_id: String,
    pub spec: TaskSpec,
    pub queue: bool,
    /// None selects Local Only. Saved independently of any execution attempt.
    pub cluster_id: Option<uuid::Uuid>,
}
impl Submit {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || !identifier(&self.workspace_id)
            || !identifier(&self.operation_id)
        {
            return Err("invalid operator task request");
        }
        self.spec.validate()
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submitted {
    pub version: u32,
    pub task: Task,
    pub attempt: Option<Attempt>,
    pub cluster_id: Option<uuid::Uuid>,
}
impl Submitted {
    pub fn validate(&self, request: &Submit) -> Result<(), &'static str> {
        request.validate()?;
        if self.version != VERSION
            || self.task.schema_version != SCHEMA_VERSION
            || self.task.workspace_id != request.workspace_id
            || !identifier(&self.task.id)
            || self.task.origin != Origin::Operator
            || self.cluster_id != request.cluster_id
        {
            return Err("invalid operator task response");
        }
        self.task.spec.validate()?;
        match (request.queue, &self.attempt) {
            (_, None) => Ok(()),
            (true, Some(attempt))
                if attempt.schema_version == SCHEMA_VERSION
                    && attempt.task_id == self.task.id
                    && identifier(&attempt.run_id)
                    && attempt.spec == request.spec
                    && identifier(&attempt.id)
                    && identifier(&attempt.agent_id)
                    && identifier(&attempt.assignment_id) =>
            {
                Ok(())
            }
            _ => Err("invalid operator task admission"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn operator_contract_rejects_unknown_authority_fields_and_foreign_responses() {
        let request = Submit {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            operation_id: "operation-example".into(),
            spec: TaskSpec {
                description: "Inspect example fixture".into(),
                instructions: "Inspect synthetic input.".into(),
                invalidation_condition: "Fixture removed.".into(),
                completion_criteria: "Record evidence.".into(),
                priority: Priority::Normal,
                purpose: Purpose::Discovery,
                depends_on: vec![],
            },
            queue: false,
            cluster_id: None,
        };
        request.validate().unwrap();
        let mut value = serde_json::to_value(&request).unwrap();
        value["origin"] = serde_json::json!({"kind":"operator"});
        assert!(serde_json::from_value::<Submit>(value).is_err());
        let mut response = Submitted {
            version: VERSION,
            task: Task {
                schema_version: SCHEMA_VERSION,
                id: "task-example".into(),
                workspace_id: request.workspace_id.clone(),
                revision: 0,
                spec: request.spec.clone(),
                origin: Origin::Operator,
                status: TaskStatus::Planned,
                status_reason: None,
                created_at_ms: 1,
                updated_at_ms: 1,
            },
            attempt: None,
            cluster_id: None,
        };
        response.validate(&request).unwrap();
        response.task.workspace_id = "workspace-foreign".into();
        assert!(response.validate(&request).is_err());
        response.task.workspace_id = request.workspace_id.clone();
        let mut queued = request.clone();
        queued.queue = true;
        response.validate(&queued).unwrap();
        queued.cluster_id = Some(uuid::Uuid::from_u128(1));
        assert!(response.validate(&queued).is_err());
        response.cluster_id = queued.cluster_id;
        response.validate(&queued).unwrap();
        let mut malformed = serde_json::to_value(&queued).unwrap();
        malformed["cluster_id"] = serde_json::json!("invalid-cluster-id");
        assert!(serde_json::from_value::<Submit>(malformed).is_err());
        queued.version += 1;
        assert!(queued.validate().is_err());
    }
}
