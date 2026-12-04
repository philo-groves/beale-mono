//! Workspace-scoped totals for Swarm's shared feature objects.
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/swarm/objects";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION || !super::identifier(&self.workspace_id) {
            return Err("invalid Swarm object count request");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub workspace_id: String,
    pub findings: Option<u64>,
    pub memories: Option<u64>,
    pub surfaces: Option<u64>,
    pub runbooks: Option<u64>,
    pub artifacts: Option<u64>,
}

impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        if self.version != VERSION || self.workspace_id != request.workspace_id {
            return Err("invalid Swarm object count response");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_bound_to_the_requested_workspace() {
        let request = Request {
            version: VERSION,
            workspace_id: "workspace-example".into(),
        };
        request.validate().unwrap();
        let mut response = Response {
            version: VERSION,
            workspace_id: request.workspace_id.clone(),
            findings: Some(2),
            memories: Some(4),
            surfaces: Some(1),
            runbooks: Some(3),
            artifacts: Some(0),
        };
        response.validate(&request).unwrap();
        response.workspace_id = "workspace-other".into();
        assert!(response.validate(&request).is_err());
    }
}
