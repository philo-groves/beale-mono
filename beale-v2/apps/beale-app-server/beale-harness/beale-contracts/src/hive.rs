//! Host-only Hive membership exchange. Tokens must never enter research
//! snapshots, model context, or unauthenticated responses.
use serde::{Deserialize, Serialize};

pub const PEERS_PATH: &str = "/v1/fleet/hive/peers";
pub const PEER_PATH: &str = "/v1/fleet/hive/peers/{id}";
pub const JOIN_PATH: &str = "/v1/fleet/hive/join";
pub const GRANT_PATH: &str = "/v1/fleet/hive/grant";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub host_id: String,
    pub endpoint: String,
    /// Only populated when read with the owning host's master token.
    pub control_token: String,
    pub enabled: bool,
    pub protocol_major: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeersResponse {
    pub peers: Vec<Peer>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinRequest {
    pub peer: Peer,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinResponse {
    pub control_token: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRequest {
    pub host_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantResponse {
    pub control_token: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComputeUsage {
    pub discovery: bool,
    pub validation: bool,
}

impl Default for ComputeUsage {
    fn default() -> Self {
        Self {
            discovery: true,
            validation: true,
        }
    }
}

pub const HOST_IDENTITY_PATH: &str = "/v1/fleet/hive/identity";

pub const HOST_IDENTITY_VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostIdentityDescriptor {
    pub version: u32,
    pub host_id: String,
    #[serde(default)]
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostNameUpdate {
    pub display_name: String,
}
