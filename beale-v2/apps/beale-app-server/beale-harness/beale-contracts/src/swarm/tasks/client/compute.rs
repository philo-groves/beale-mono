//! Operator-only compute inspection and optimistic, replayable queued edits.
use super::*;
pub const PATH: &str = "/v1/swarm/tasks/compute";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compute {
    pub cluster_id: Option<uuid::Uuid>,
    pub label: String,
    pub inherited: bool,
    pub editable: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub version: u32,
    pub workspace_id: String,
    pub task_id: String,
    pub operation_id: String,
    pub expected_revision: u64,
    pub cluster_id: Option<uuid::Uuid>,
}
impl Change {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || [&self.workspace_id, &self.task_id, &self.operation_id]
                .iter()
                .any(|id| !identifier(id))
        {
            return Err("invalid task compute change");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changed {
    pub request: Change,
    pub revision: u64,
}
impl Changed {
    pub fn validate(&self, request: &Change) -> Result<(), &'static str> {
        request.validate()?;
        if self.request != *request
            || request.expected_revision.checked_add(1) != Some(self.revision)
        {
            return Err("invalid task compute receipt");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compute_change_contract_binds_identity_revision_and_cluster() {
        let request = Change {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            task_id: "task-example".into(),
            operation_id: "operation-example".into(),
            expected_revision: 4,
            cluster_id: Some(uuid::Uuid::from_u128(1)),
        };
        let response = Changed {
            request: request.clone(),
            revision: 5,
        };
        response.validate(&request).unwrap();
        let mut changed = request.clone();
        changed.cluster_id = None;
        assert!(response.validate(&changed).is_err());
        changed = request.clone();
        changed.workspace_id = "workspace-foreign".into();
        assert!(response.validate(&changed).is_err());
        let mut response = response;
        response.revision = 4;
        assert!(response.validate(&request).is_err());
        let mut value = serde_json::to_value(&request).unwrap();
        value["force"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Change>(value).is_err());
    }
}
