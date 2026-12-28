//! Host-to-host Swarm allocation protocol. Never exposed as model tools.
use crate::{
    compute::Container,
    runner::{Bootstrap, Purpose},
};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 7;
pub const PATH: &str = "/v1/swarm/compute";
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Resource {
    Vm { id: String },
    Container { definition: Container },
}
impl Resource {
    pub fn key(&self) -> String {
        match self {
            Self::Vm { id } => format!("vm:{id}"),
            Self::Container { definition } => format!("container:{}", definition.id),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    pub id: String,
    pub max_concurrent_agents: u32,
    pub discovery: bool,
    pub validation: bool,
    pub all_workspaces: bool,
    pub workspace_ids: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub memory_available: u64,
    pub disk_available: u64,
    pub machines: Vec<Machine>,
    pub warm_resources: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub id: String,
    pub resource_key: String,
    pub max_concurrent_agents: u32,
    pub prepared: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reservation {
    pub assignment_id: String,
    pub workspace_id: String,
    pub purpose: Purpose,
    pub resource: Resource,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Snapshot,
    Topology,
    Reserve {
        reservation: Reservation,
    },
    Prepare {
        runtime_id: String,
    },
    Stopped {
        runtime_id: String,
    },
    RecoverStopped {
        runtime_id: String,
    },
    Launch {
        runtime_id: String,
        bootstrap: Bootstrap,
    },
    Dispatched {
        assignment_id: String,
    },
    Release {
        assignment_id: String,
    },
    ShoutPost {
        #[serde(default)]
        priority: crate::swarm::MessagePriority,
        assignment_id: String,
        operation_id: String,
        agent_id: String,
        role: String,
        message: String,
    },
    ShoutRead {
        #[serde(default)]
        priority: Option<crate::swarm::MessagePriority>,
        assignment_id: String,
        after_sequence: u64,
        limit: usize,
    },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub version: u32,
    pub request: Request,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    Snapshot(Snapshot),
    Topology { instances: Vec<Instance> },
    Reserved { runtime_id: String },
    Full,
    MemoryPressure,
    Recorded,
    Prepared { attempted: bool },
    Stopped { stopped: bool },
    Recovered,
    Launched,
    Released,
    ShoutPosted { message: crate::swarm::BoardMessage },
    Shouts { page: crate::swarm::BoardPage },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{ContainerEngine, dockerfile_image};

    #[test]
    fn peer_reservation_carries_dockerfile_source() {
        let id = uuid::Uuid::nil();
        let source = "FROM example.test/research:1";
        let request = Envelope {
            version: VERSION,
            request: Request::Reserve {
                reservation: Reservation {
                    assignment_id: "assignment-example".into(),
                    workspace_id: uuid::Uuid::new_v4().to_string(),
                    purpose: Purpose::Discovery,
                    resource: Resource::Container {
                        definition: Container {
                            id,
                            name: "Example container".into(),
                            engine: ContainerEngine::Docker,
                            host: "local".into(),
                            hosts: Vec::new(),
                            image: dockerfile_image(id, source),
                            dockerfile: Some(source.into()),
                            allow_auto_scaling: false,
                            max_concurrent_agents: 1,
                        },
                    },
                },
            },
        };
        let encoded = serde_json::to_vec(&request).unwrap();
        let decoded: Envelope = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.version, VERSION);
        let Request::Reserve { reservation } = decoded.request else {
            panic!("expected reservation")
        };
        let Resource::Container { definition } = reservation.resource else {
            panic!("expected container")
        };
        assert_eq!(definition.dockerfile.as_deref(), Some(source));
    }
}
