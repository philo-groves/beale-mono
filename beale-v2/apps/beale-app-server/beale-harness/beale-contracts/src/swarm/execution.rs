//! Session scoped, operator visible Swarm execution topology.
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/v1/swarm/execution";
pub const VERSION: u32 = 4;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineageAgent {
    pub id: String,
    pub parent_agent_id: Option<String>,
    pub role: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub agent_a: String,
    pub agent_b: String,
    pub message_count: u64,
    pub last_sequence: u64,
}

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
            return Err("invalid execution snapshot request");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub id: String,
    pub role: String,
    pub last_message: String,
    pub cluster_id: Option<uuid::Uuid>,
    pub cluster_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletedAgent {
    pub agent: Agent,
    pub server_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub key: String,
    pub max_concurrent_agents: u32,
    pub prepared: bool,
    pub agents: Vec<Agent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub id: String,
    pub resources: Vec<Resource>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub workspace_id: String,
    pub session_id: String,
    pub servers: Vec<Server>,
    pub completed: Vec<CompletedAgent>,
    pub lineage: Vec<LineageAgent>,
    pub conversations: Vec<Conversation>,
    pub conversations_truncated: bool,
}
impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        if self.version != VERSION
            || self.workspace_id != request.workspace_id
            || self.session_id != request.session_id
            || self.servers.len() > 64
            || self.lineage.len() > 4_096
            || self.conversations.len() > 8_192
            || self.lineage.iter().any(|agent| {
                !super::identifier(&agent.id)
                    || agent
                        .parent_agent_id
                        .as_deref()
                        .is_some_and(|parent| !super::identifier(parent) || parent == agent.id)
                    || agent.role.is_empty()
                    || agent.role.len() > 256
                    || !matches!(
                        agent.status.as_str(),
                        "queued"
                            | "dispatching"
                            | "running"
                            | "joining"
                            | "uncertain"
                            | "completed"
                            | "failed"
                            | "cancelled"
                    )
            })
            || self.conversations.iter().any(|conversation| {
                !super::identifier(&conversation.agent_a)
                    || !super::identifier(&conversation.agent_b)
                    || conversation.agent_a >= conversation.agent_b
                    || conversation.message_count == 0
                    || conversation.last_sequence == 0
            })
            || self.completed.len() > 4_096
            || self.completed.iter().any(|item| {
                !super::identifier(&item.server_id)
                    || !super::identifier(&item.agent.id)
                    || item.agent.role.len() > 256
                    || item.agent.last_message.len() > 2048
                    || item.agent.cluster_name.as_ref().is_some_and(|name| {
                        item.agent.cluster_id.is_none()
                            || name.trim().is_empty()
                            || name.len() > 128
                    })
            })
            || self.servers.iter().any(|server| {
                !super::identifier(&server.id)
                    || server.resources.len() > 256
                    || server.resources.iter().any(|resource| {
                        !super::identifier(&resource.id)
                            || resource.key.len() > 256
                            || resource.max_concurrent_agents == 0
                            || resource.agents.len() > 1024
                            || resource.agents.iter().any(|agent| {
                                !super::identifier(&agent.id)
                                    || agent.role.len() > 256
                                    || agent.last_message.len() > 2048
                                    || agent.cluster_name.as_ref().is_some_and(|name| {
                                        agent.cluster_id.is_none()
                                            || name.trim().is_empty()
                                            || name.len() > 128
                                    })
                            })
                    })
            })
        {
            return Err("invalid execution snapshot response");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execution_response_is_bound_to_its_session_and_bounded() {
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
            servers: vec![Server {
                id: "local".into(),
                resources: vec![Resource {
                    id: "resource-example".into(),
                    key: "container:example".into(),
                    max_concurrent_agents: 2,
                    prepared: true,
                    agents: vec![Agent {
                        id: "agent-example".into(),
                        role: "worker".into(),
                        last_message: "Checking example evidence".into(),
                        cluster_id: Some(uuid::Uuid::from_u128(1)),
                        cluster_name: Some("Example compute".into()),
                    }],
                }],
            }],
            completed: vec![],
            ..Default::default()
        };
        response.validate(&request).unwrap();
        response.session_id = "session-other".into();
        assert!(response.validate(&request).is_err());
        response.session_id = request.session_id.clone();
        response.servers[0].resources[0].max_concurrent_agents = 0;
        assert!(response.validate(&request).is_err());
        response.servers[0].resources[0].max_concurrent_agents = 2;
        response.completed.push(CompletedAgent {
            agent: response.servers[0].resources[0].agents[0].clone(),
            server_id: "local".into(),
        });
        response.validate(&request).unwrap();
        response.completed[0].server_id = "invalid server".into();
        assert!(response.validate(&request).is_err());
    }
}
