//! Host-to-host Swarm allocation protocol. Never exposed as model tools.
use crate::{
    compute::Container,
    runner::{Bootstrap, Purpose},
};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 2;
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
    Reserve {
        reservation: Reservation,
    },
    Prepare {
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
    Reserved { runtime_id: String },
    Full,
    MemoryPressure,
    Recorded,
    Prepared { attempted: bool },
    Launched,
    Released,
}
