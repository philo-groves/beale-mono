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
