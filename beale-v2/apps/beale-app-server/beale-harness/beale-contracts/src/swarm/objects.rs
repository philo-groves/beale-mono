//! Workspace totals and session-created counts for Swarm's shared feature objects.
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/swarm/objects";
pub const VERSION: u32 = 2;
pub const MAX_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
    pub session_id: String,
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || !super::identifier(&self.workspace_id)
            || !super::identifier(&self.session_id)
        {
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
    pub session_id: String,
    pub findings: Option<u64>,
    pub memories: Option<u64>,
    pub surfaces: Option<u64>,
    pub runbooks: Option<u64>,
    pub artifacts: Option<u64>,
    pub session_findings: Option<u64>,
    pub session_surfaces: Option<u64>,
    pub session_artifacts: Option<u64>,
}

impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        if self.version != VERSION
            || self.workspace_id != request.workspace_id
            || self.session_id != request.session_id
        {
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
            session_id: "session-example".into(),
        };
        request.validate().unwrap();
        let mut response = Response {
            version: VERSION,
            workspace_id: request.workspace_id.clone(),
            session_id: request.session_id.clone(),
            findings: Some(2),
            memories: Some(4),
            surfaces: Some(1),
            runbooks: Some(3),
            artifacts: Some(0),
            session_findings: Some(1),
            session_surfaces: Some(0),
            session_artifacts: Some(0),
        };
        response.validate(&request).unwrap();
        response.workspace_id = "workspace-other".into();
        assert!(response.validate(&request).is_err());
        response.workspace_id = request.workspace_id.clone();
        response.session_id = "session-other".into();
        assert!(response.validate(&request).is_err());
    }
}
