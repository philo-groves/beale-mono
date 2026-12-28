//! Bounded surface operations shared by clients and the host.
use crate::v1::{SurfaceRevision, WorkspaceSurface, WorkspaceSurfaceInput};

pub const QUERY_PATH: &str = "/v1/workspaces/{id}/surface-query";
pub const GET_PATH: &str = "/v1/workspaces/{id}/surface-record";
pub const HISTORY_PATH: &str = "/v1/workspaces/{id}/surface-history";
pub const MUTATE_PATH: &str = "/v1/workspaces/{id}/surface-mutations";
pub const CHANGES_PATH: &str = "/v1/workspaces/{id}/surface-changes";
pub const EXPORT_PATH: &str = "/v1/workspaces/{id}/surface-export";
pub const IMPORT_PATH: &str = "/v1/workspaces/{id}/surface-import";
pub const MAX_PAGE: usize = 100;
pub const MAX_BATCH: usize = 50;
pub const MAX_PAGE_BYTES: usize = 1_000_000;

#[derive(Clone, PartialEq, prost::Message)]
pub struct Record {
    #[prost(message, optional, tag = "1")]
    pub surface: Option<WorkspaceSurface>,
    #[prost(uint64, tag = "2")]
    pub revision: u64,
    #[prost(bool, tag = "3")]
    pub retired: bool,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Query {
    #[prost(uint32, tag = "1")]
    pub limit: u32,
    #[prost(string, tag = "2")]
    pub after_id: String,
    #[prost(uint64, tag = "3")]
    pub map_revision: u64,
    #[prost(string, tag = "4")]
    pub text: String,
    #[prost(string, tag = "5")]
    pub type_id: String,
    #[prost(string, tag = "6")]
    pub scope: String,
    #[prost(string, tag = "7")]
    /// Retired review-state filter, accepted for compatibility and ignored.
    pub scope_state: String,
    #[prost(string, tag = "8")]
    pub parent_id: String,
    #[prost(bool, tag = "9")]
    pub roots_only: bool,
    #[prost(bool, tag = "10")]
    pub include_relationships: bool,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Page {
    #[prost(message, repeated, tag = "1")]
    pub records: Vec<Record>,
    #[prost(string, tag = "2")]
    pub next_after_id: String,
    #[prost(uint64, tag = "3")]
    pub map_revision: u64,
    #[prost(uint64, tag = "4")]
    pub total_active: u64,
    #[prost(uint64, tag = "5")]
    pub change_cursor: u64,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Get {
    #[prost(string, repeated, tag = "1")]
    pub ids: Vec<String>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct HistoryQuery {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(uint64, tag = "2")]
    pub after_revision: u64,
    #[prost(uint32, tag = "3")]
    pub limit: u32,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct HistoryPage {
    #[prost(message, repeated, tag = "1")]
    pub revisions: Vec<SurfaceRevision>,
    #[prost(uint64, tag = "2")]
    pub next_after_revision: u64,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Mutation {
    #[prost(message, optional, tag = "1")]
    pub surface: Option<WorkspaceSurfaceInput>,
    #[prost(uint64, tag = "2")]
    pub expected_surface_revision: u64,
    /// None leaves containment unchanged; empty moves the record to the root.
    #[prost(string, optional, tag = "3")]
    pub parent_id: Option<String>,
    #[prost(bool, tag = "4")]
    pub retire: bool,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Mutate {
    #[prost(string, tag = "1")]
    pub operation_id: String,
    #[prost(message, repeated, tag = "2")]
    pub mutations: Vec<Mutation>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct ChangesQuery {
    #[prost(uint64, tag = "1")]
    pub after_sequence: u64,
    #[prost(uint32, tag = "2")]
    pub limit: u32,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Changes {
    #[prost(message, repeated, tag = "1")]
    pub records: Vec<Record>,
    #[prost(uint64, tag = "2")]
    pub next_sequence: u64,
    #[prost(bool, tag = "3")]
    pub more: bool,
    #[prost(uint64, tag = "4")]
    pub map_revision: u64,
}

/// Export v1 is a sequence of big-endian u32 byte lengths followed by these
/// protobuf messages. The final digest covers all preceding framed messages.
pub const MAX_TRANSFER_FRAME: usize = 8_000_000;
#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferHeader {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(string, tag = "2")]
    pub workspace_id: String,
    #[prost(int32, tag = "3")]
    pub mode: i32,
    #[prost(uint64, tag = "4")]
    pub map_revision: u64,
    #[prost(uint64, tag = "5")]
    pub scope_revision: u64,
    #[prost(uint64, tag = "6")]
    pub next_surface_number: u64,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferRecord {
    #[prost(message, optional, tag = "1")]
    pub record: Option<Record>,
    #[prost(uint64, tag = "2")]
    pub ordinal: u64,
    #[prost(uint64, tag = "3")]
    pub created_at_ms: u64,
    #[prost(uint64, tag = "4")]
    pub updated_at_ms: u64,
    #[prost(string, tag = "5")]
    pub created_by: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferRevision {
    #[prost(string, tag = "1")]
    pub surface_id: String,
    #[prost(message, optional, tag = "2")]
    pub revision: Option<SurfaceRevision>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferReceipt {
    #[prost(string, tag = "1")]
    pub target: String,
    #[prost(string, tag = "2")]
    pub operation_id: String,
    #[prost(string, tag = "3")]
    pub request_hash: String,
    #[prost(string, tag = "4")]
    pub result: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferFrame {
    #[prost(message, optional, tag = "1")]
    pub header: Option<TransferHeader>,
    #[prost(message, optional, tag = "2")]
    pub record: Option<TransferRecord>,
    #[prost(message, optional, tag = "3")]
    pub revision: Option<TransferRevision>,
    #[prost(message, optional, tag = "4")]
    pub threat_model: Option<crate::v1::WorkspaceSurfaceThreatModel>,
    #[prost(message, optional, tag = "5")]
    pub receipt: Option<TransferReceipt>,
    #[prost(bytes = "vec", tag = "6")]
    pub final_sha256: Vec<u8>,
}

pub const JOBS_PATH: &str = "/v1/workspaces/{id}/surface-jobs";
pub const WORKSETS_PATH: &str = "/v1/workspaces/{id}/surface-worksets";
#[derive(Clone, PartialEq, prost::Message)]
pub struct JobCommand {
    #[prost(string, tag = "1")]
    pub job_id: String,
    /// create, advance, status, cancel, or latest (empty ID). Advance commits at most 50 existing records.
    #[prost(string, tag = "2")]
    pub action: String,
    #[prost(message, repeated, tag = "3")]
    pub mutations: Vec<Mutation>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Job {
    #[prost(string, tag = "1")]
    pub job_id: String,
    #[prost(string, tag = "2")]
    pub status: String,
    #[prost(uint64, tag = "3")]
    pub completed: u64,
    #[prost(uint64, tag = "4")]
    pub total: u64,
    #[prost(string, tag = "5")]
    pub error: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct WorksetCommand {
    #[prost(string, tag = "1")]
    pub workset_id: String,
    /// create freezes all active IDs and revisions; page and mark retain that membership.
    #[prost(string, tag = "2")]
    pub action: String,
    #[prost(uint64, tag = "3")]
    pub after_number: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(string, repeated, tag = "5")]
    pub completed_ids: Vec<String>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct WorksetItem {
    #[prost(string, tag = "1")]
    pub surface_id: String,
    #[prost(uint64, tag = "2")]
    pub observed_revision: u64,
    #[prost(bool, tag = "3")]
    pub completed: bool,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct WorksetPage {
    #[prost(string, tag = "1")]
    pub workset_id: String,
    #[prost(uint64, tag = "2")]
    pub map_revision: u64,
    #[prost(message, repeated, tag = "3")]
    pub items: Vec<WorksetItem>,
    #[prost(uint64, tag = "4")]
    pub next_after_number: u64,
    #[prost(uint64, tag = "5")]
    pub total: u64,
    #[prost(uint64, tag = "6")]
    pub completed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    #[test]
    fn incremental_contract_roundtrips_optional_parent_and_large_counters() {
        let request = Mutate {
            operation_id: "example-operation".into(),
            mutations: vec![Mutation {
                expected_surface_revision: 1 << 40,
                parent_id: Some(String::new()),
                ..Default::default()
            }],
        };
        assert_eq!(
            Mutate::decode(request.encode_to_vec().as_slice()).unwrap(),
            request
        );
        let frame = TransferFrame {
            header: Some(TransferHeader {
                version: 1,
                workspace_id: "example-workspace".into(),
                map_revision: 1 << 40,
                next_surface_number: 100_001,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            TransferFrame::decode(frame.encode_to_vec().as_slice()).unwrap(),
            frame
        );
        let schema = include_str!("../proto/beale/v1/surfaces.proto");
        for name in [
            "Record",
            "Query",
            "Page",
            "Get",
            "HistoryQuery",
            "HistoryPage",
            "Mutation",
            "Mutate",
            "ChangesQuery",
            "Changes",
            "TransferHeader",
            "TransferRecord",
            "TransferRevision",
            "TransferReceipt",
            "TransferFrame",
            "JobCommand",
            "Job",
            "WorksetCommand",
            "WorksetItem",
            "WorksetPage",
        ] {
            assert!(schema.contains(&format!("message {name} {{")));
        }
    }
}
