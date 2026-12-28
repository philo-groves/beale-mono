//! Versioned client-to-host wire contracts. No host-only types belong here.

pub mod agent_state;
pub mod compute;
pub mod coverage;
pub mod evidence;
pub mod findings;
pub mod hive;
pub mod inference;
pub mod inference_route;
pub mod plugins;
pub mod questions;
pub mod research;
pub mod review;
pub mod runner;
pub mod runner_package;
pub mod surfaces;
pub mod swarm;
pub mod timing;
pub mod tool_arguments;
pub mod workspace_logo;
pub mod workspace_mode;

pub mod v1 {
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ComputeSelection {
        #[prost(string, tag = "1")]
        pub discovery_cluster_id: String,
        #[prost(string, tag = "2")]
        pub validation_cluster_id: String,
        #[prost(string, tag = "3")]
        pub agent_cluster_id: String,
        #[prost(string, tag = "4")]
        pub lead_cluster_id: String,
        #[prost(string, tag = "5")]
        pub swarm_configuration: String,
        #[prost(string, tag = "6")]
        pub phase: String,
    }
    /// `proto/beale/v1/host.proto` is the source wire schema. Field tags and
    /// types must change together here and in that file.
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct HealthResponse {
        #[prost(uint32, tag = "1")]
        pub protocol_major: u32,
        #[prost(uint32, tag = "2")]
        pub protocol_minor: u32,
        #[prost(string, tag = "3")]
        pub service: String,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum ProviderId {
        Unspecified = 0,
        Openai = 1,
        Xai = 2,
        Anthropic = 3,
        Zai = 4,
        Openrouter = 5,
        Custom = 6,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderAuthStatus {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(bool, tag = "2")]
        pub subscription_configured: bool,
        #[prost(bool, tag = "3")]
        pub api_key_configured: bool,
        #[prost(bool, tag = "4")]
        pub login_in_progress: bool,
        #[prost(string, tag = "5")]
        pub login_error: String,
        #[prost(enumeration = "AuthMethod", tag = "6")]
        pub source_priority: i32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderAuthStatusResponse {
        #[prost(message, repeated, tag = "1")]
        pub providers: Vec<ProviderAuthStatus>,
        #[prost(enumeration = "ProviderId", tag = "2")]
        pub lead_provider: i32,
        #[prost(enumeration = "DaybreakMode", tag = "3")]
        pub openai_daybreak_mode: i32,
        #[prost(string, tag = "4")]
        pub lead_custom_provider_id: String,
        #[prost(message, repeated, tag = "5")]
        pub openai_daybreak_modes: Vec<ResearchDaybreakMode>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ResearchDaybreakMode {
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "1")]
        pub research_mode: i32,
        #[prost(enumeration = "DaybreakMode", tag = "2")]
        pub daybreak_mode: i32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderUsageWindow {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub label: String,
        #[prost(uint32, tag = "3")]
        pub used_percent: u32,
        #[prost(uint64, tag = "4")]
        pub resets_at_unix: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderUsageSnapshot {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(uint64, tag = "2")]
        pub checked_at_unix: u64,
        #[prost(message, repeated, tag = "3")]
        pub windows: Vec<ProviderUsageWindow>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderUsageResponse {
        #[prost(message, repeated, tag = "1")]
        pub providers: Vec<ProviderUsageSnapshot>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct TrackingSubscriptionPoint {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(string, tag = "2")]
        pub window_id: String,
        #[prost(string, tag = "3")]
        pub label: String,
        #[prost(uint64, tag = "4")]
        pub observed_at_ms: u64,
        #[prost(uint32, tag = "5")]
        pub remaining_percent: u32,
        #[prost(uint64, tag = "6")]
        pub resets_at_unix: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct TrackingModelDay {
        #[prost(uint64, tag = "1")]
        pub day_start_ms: u64,
        #[prost(enumeration = "ProviderId", tag = "2")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "3")]
        pub method: i32,
        #[prost(string, tag = "4")]
        pub model: String,
        #[prost(string, tag = "5")]
        pub role: String,
        #[prost(uint64, tag = "6")]
        pub input_tokens: u64,
        #[prost(uint64, tag = "7")]
        pub output_tokens: u64,
        #[prost(uint64, tag = "8")]
        pub duration_ms: u64,
        #[prost(uint32, tag = "9")]
        pub measured_calls: u32,
        #[prost(uint32, tag = "10")]
        pub total_calls: u32,
        /// Included in input_tokens. Absent before protocol 2.14.
        #[prost(uint64, optional, tag = "11")]
        pub cache_read_tokens: Option<u64>,
        /// Input only from calls with cache telemetry; hit-rate denominator.
        #[prost(uint64, optional, tag = "12")]
        pub cache_input_tokens: Option<u64>,
        /// Zero means cache usage is unknown, rather than a zero hit rate.
        #[prost(uint32, optional, tag = "13")]
        pub cache_measured_calls: Option<u32>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct TrackingResponse {
        #[prost(message, repeated, tag = "1")]
        pub subscriptions: Vec<TrackingSubscriptionPoint>,
        #[prost(message, repeated, tag = "2")]
        pub model_days: Vec<TrackingModelDay>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum DaybreakMode {
        Unspecified = 0,
        Blue = 1,
        Red = 2,
        None = 3,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ProviderRequest {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(string, tag = "2")]
        pub custom_provider_id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CustomProvider {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub base_url: String,
        #[prost(message, repeated, tag = "4")]
        pub models: Vec<ModelEntry>,
        #[prost(string, tag = "5")]
        pub lead_model: String,
        #[prost(string, tag = "6")]
        pub small_model: String,
        #[prost(bool, tag = "7")]
        pub reasoning: bool,
        #[prost(bool, tag = "8")]
        pub api_key_configured: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListCustomProvidersResponse {
        #[prost(message, repeated, tag = "1")]
        pub providers: Vec<CustomProvider>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SaveCustomProviderRequest {
        #[prost(message, optional, tag = "1")]
        pub provider: Option<CustomProvider>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CustomProviderRequest {
        #[prost(string, tag = "1")]
        pub id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetCustomProviderApiKeyRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub api_key: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct DiscoverCustomModelsRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub base_url: String,
        #[prost(string, tag = "3")]
        pub api_key: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct DiscoverCustomModelsResponse {
        #[prost(message, repeated, tag = "1")]
        pub models: Vec<ModelEntry>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetApiKeyRequest {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(string, tag = "2")]
        pub api_key: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct StartSubscriptionResponse {
        #[prost(string, tag = "1")]
        pub verification_url: String,
        #[prost(string, tag = "2")]
        pub user_code: String,
        #[prost(bool, tag = "3")]
        pub launch_official_app: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ControlChallengeRequest {
        #[prost(bytes = "vec", tag = "1")]
        pub nonce: Vec<u8>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ControlChallengeResponse {
        #[prost(bytes = "vec", tag = "1")]
        pub proof: Vec<u8>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum AuthMethod {
        Unspecified = 0,
        Subscription = 1,
        ApiKey = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListModelsRequest {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "3")]
        pub research_mode: i32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ModelEntry {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub display_name: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ModelCatalogResponse {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
        #[prost(message, repeated, tag = "3")]
        pub models: Vec<ModelEntry>,
        #[prost(string, tag = "4")]
        pub lead_model: String,
        #[prost(string, tag = "5")]
        pub small_model: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetModelDefaultsRequest {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
        #[prost(string, tag = "3")]
        pub lead_model: String,
        #[prost(string, tag = "4")]
        pub small_model: String,
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "5")]
        pub research_mode: i32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetSourcePriorityRequest {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetDaybreakModeRequest {
        #[prost(enumeration = "DaybreakMode", tag = "1")]
        pub mode: i32,
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "2")]
        pub research_mode: i32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum SurfaceKind {
        Unspecified = 0,
        Repository = 1,
        Documentation = 2,
        Binary = 3,
        Service = 4,
        Domain = 5,
        Other = 6,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum SurfaceScope {
        Unspecified = 0,
        InScope = 1,
        OutOfScope = 2,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    // Legacy review metadata; surface authorization uses scope and workspace rules.
    pub enum SurfaceScopeState {
        Unknown = 0,
        Candidate = 1,
        Approved = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSurfaceInput {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(message, optional, tag = "2")]
        pub definition: Option<SurfaceDefinition>,
        #[prost(message, repeated, tag = "3")]
        pub relationships: Vec<SurfaceRelationship>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceRelationship {
        #[prost(string, tag = "1")]
        pub target_id: String,
        #[prost(string, tag = "2")]
        pub label: String,
        #[prost(string, tag = "3")]
        pub type_id: String,
        #[prost(message, repeated, tag = "4")]
        pub evidence_refs: Vec<SurfaceEvidence>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceEvidence {
        #[prost(string, tag = "1")]
        pub kind: String,
        #[prost(string, tag = "2")]
        pub reference: String,
        #[prost(string, tag = "3")]
        pub note: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceLocator {
        #[prost(string, tag = "1")]
        pub kind: String,
        #[prost(string, tag = "2")]
        pub value: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ResearchQuestion {
        #[prost(string, tag = "1")]
        pub question: String,
        #[prost(string, repeated, tag = "2")]
        pub assumptions: Vec<String>,
        #[prost(string, repeated, tag = "3")]
        pub alternatives: Vec<String>,
        #[prost(string, tag = "4")]
        pub validation_plan: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceDefinition {
        #[prost(message, repeated, tag = "10")]
        pub target_snapshots: Vec<crate::evidence::TargetSnapshot>,
        #[prost(message, optional, tag = "9")]
        pub research_question: Option<ResearchQuestion>,
        #[prost(string, tag = "1")]
        pub type_id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(message, optional, tag = "3")]
        pub locator: Option<SurfaceLocator>,
        #[prost(enumeration = "SurfaceScope", tag = "4")]
        pub scope: i32,
        #[prost(enumeration = "SurfaceScopeState", tag = "5")]
        /// Legacy compatibility metadata. Never an approval requirement.
        pub scope_state: i32,
        #[prost(string, tag = "6")]
        pub description: String,
        #[prost(string, tag = "7")]
        pub out_of_scope_reason: String,
        #[prost(message, repeated, tag = "8")]
        pub evidence_refs: Vec<SurfaceEvidence>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceChange {
        #[prost(string, tag = "1")]
        pub field: String,
        #[prost(string, tag = "2")]
        pub before_json: String,
        #[prost(string, tag = "3")]
        pub after_json: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceRevision {
        #[prost(uint64, tag = "1")]
        pub number: u64,
        #[prost(uint64, tag = "2")]
        pub at_ms: u64,
        #[prost(string, tag = "3")]
        pub actor: String,
        #[prost(string, tag = "4")]
        pub action: String,
        #[prost(message, repeated, tag = "5")]
        pub changes: Vec<SurfaceChange>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct RegisterWorkspaceRequest {
        #[prost(string, tag = "1")]
        pub directory: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct RemoveWorkspaceRequest {
        #[prost(string, tag = "1")]
        pub name: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CreateWorkspaceRequest {
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "10")]
        pub mode: i32,
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub directory: String,
        #[prost(string, tag = "3")]
        pub guidance: String,
        #[prost(message, repeated, tag = "4")]
        pub surfaces: Vec<WorkspaceSurfaceInput>,
        #[prost(string, repeated, tag = "5")]
        pub rules: Vec<String>,
        #[prost(string, tag = "6")]
        pub research_kit_id: String,
        #[prost(string, tag = "7")]
        pub source_identifier: String,
        #[prost(string, tag = "8")]
        pub source_policy: String,
        #[prost(bytes = "vec", tag = "9")]
        pub logo_rgba: Vec<u8>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceImportRequest {
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "7")]
        pub mode: i32,
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
        #[prost(string, tag = "3")]
        pub model: String,
        #[prost(string, tag = "4")]
        pub instructions: String,
        #[prost(string, tag = "5")]
        pub research_kit_id: String,
        #[prost(string, tag = "6")]
        pub source_identifier: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ResearchKitSummary {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub description: String,
        #[prost(bool, tag = "4")]
        pub enabled: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListResearchKitsResponse {
        #[prost(message, repeated, tag = "1")]
        pub kits: Vec<ResearchKitSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetResearchKitEnabledRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(bool, tag = "2")]
        pub enabled: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceImportResult {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub guidance: String,
        #[prost(message, repeated, tag = "3")]
        pub surfaces: Vec<WorkspaceSurfaceInput>,
        #[prost(string, repeated, tag = "4")]
        pub rules: Vec<String>,
        #[prost(string, tag = "5")]
        pub research_kit_id: String,
        #[prost(string, tag = "6")]
        pub source_identifier: String,
        #[prost(string, tag = "7")]
        pub source_policy: String,
        #[prost(bytes = "vec", tag = "8")]
        pub logo_rgba: Vec<u8>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum WorkspaceImportEventKind {
        Unspecified = 0,
        Progress = 1,
        Completed = 2,
        Failed = 3,
        ReasoningDelta = 4,
        ReasoningSummary = 5,
        Commentary = 6,
        ToolCall = 7,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceImportEvent {
        #[prost(enumeration = "WorkspaceImportEventKind", tag = "1")]
        pub kind: i32,
        #[prost(string, tag = "2")]
        pub text: String,
        #[prost(message, optional, tag = "3")]
        pub result: Option<WorkspaceImportResult>,
        #[prost(uint64, tag = "4")]
        pub reasoning_output_index: u64,
        #[prost(uint64, tag = "5")]
        pub reasoning_summary_index: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSummary {
        #[prost(enumeration = "crate::workspace_mode::WorkspaceMode", tag = "5")]
        pub mode: i32,
        #[prost(bytes = "vec", tag = "4")]
        pub logo_rgba: Vec<u8>,
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub directory: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListWorkspacesResponse {
        #[prost(message, repeated, tag = "1")]
        pub workspaces: Vec<WorkspaceSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSurface {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(message, optional, tag = "2")]
        pub definition: Option<SurfaceDefinition>,
        #[prost(message, repeated, tag = "3")]
        pub relationships: Vec<SurfaceRelationship>,
        #[prost(message, repeated, tag = "4")]
        pub lineage: Vec<SurfaceRevision>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum SurfaceThreatDisposition {
        Unspecified = 0,
        Open = 1,
        Dismissed = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceThreatScenario {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub title: String,
        #[prost(string, tag = "4")]
        pub attacker_position: String,
        #[prost(string, repeated, tag = "5")]
        pub preconditions: Vec<String>,
        #[prost(string, tag = "6")]
        pub suspected_failure: String,
        #[prost(string, tag = "7")]
        pub invariant_at_risk: String,
        #[prost(string, tag = "8")]
        pub potential_impact: String,
        #[prost(string, tag = "9")]
        pub validation_question: String,
        #[prost(message, repeated, tag = "10")]
        pub evidence_refs: Vec<SurfaceEvidence>,
        #[prost(enumeration = "SurfaceThreatDisposition", tag = "11")]
        pub disposition: i32,
        #[prost(string, tag = "12")]
        pub disposition_reason: String,
        #[prost(string, repeated, tag = "13")]
        pub related_claim_ids: Vec<String>,
        #[prost(string, repeated, tag = "14")]
        pub related_finding_ids: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSurfaceThreatModel {
        #[prost(string, tag = "1")]
        pub surface_id: String,
        #[prost(uint64, tag = "2")]
        pub revision: u64,
        #[prost(message, repeated, tag = "4")]
        pub scenarios: Vec<SurfaceThreatScenario>,
        #[prost(uint64, tag = "5")]
        pub next_scenario_number: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdateWorkspaceSurfaceThreatModelRequest {
        #[prost(uint64, tag = "1")]
        pub expected_revision: u64,
        #[prost(message, repeated, tag = "3")]
        pub scenarios: Vec<SurfaceThreatScenario>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceDetails {
        #[prost(message, optional, tag = "1")]
        pub summary: Option<WorkspaceSummary>,
        #[prost(string, tag = "2")]
        pub guidance: String,
        #[prost(message, repeated, tag = "3")]
        pub surfaces: Vec<WorkspaceSurface>,
        #[prost(string, repeated, tag = "4")]
        pub rules: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceCampaign {
        #[prost(string, repeated, tag = "1")]
        pub enabled_feature_ids: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceFoundation {
        #[prost(message, optional, tag = "1")]
        pub summary: Option<WorkspaceSummary>,
        #[prost(string, tag = "2")]
        pub guidance: String,
        #[prost(uint64, tag = "3")]
        pub revision: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdateWorkspaceFoundationRequest {
        /// None preserves the current logo; Some(empty) removes it.
        #[prost(bytes = "vec", optional, tag = "4")]
        pub logo_rgba: Option<Vec<u8>>,
        #[prost(uint64, tag = "1")]
        pub expected_revision: u64,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub guidance: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSurfaces {
        #[prost(message, repeated, tag = "1")]
        pub surfaces: Vec<WorkspaceSurface>,
        #[prost(uint64, tag = "2")]
        pub revision: u64,
    }

    /// Ephemeral harness activity; never part of a workspace manifest.
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SurfaceActivity {
        #[prost(string, tag = "1")]
        pub surface_id: String,
        #[prost(uint32, tag = "2")]
        pub active_agents: u32,
        #[prost(uint32, tag = "3")]
        pub active_subagents: u32,
    }
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceSurfaceActivity {
        #[prost(uint64, tag = "4")]
        pub revision: u64,
        #[prost(string, tag = "1")]
        pub workspace_id: String,
        #[prost(message, optional, tag = "2")]
        pub surfaces: Option<WorkspaceSurfaces>,
        #[prost(message, repeated, tag = "3")]
        pub activity: Vec<SurfaceActivity>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdateWorkspaceSurfacesRequest {
        #[prost(uint64, tag = "1")]
        pub expected_revision: u64,
        #[prost(message, repeated, tag = "2")]
        pub surfaces: Vec<WorkspaceSurfaceInput>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct WorkspaceRules {
        #[prost(string, repeated, tag = "1")]
        pub rules: Vec<String>,
        #[prost(uint64, tag = "2")]
        pub revision: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdateWorkspaceRulesRequest {
        #[prost(uint64, tag = "1")]
        pub expected_revision: u64,
        #[prost(string, repeated, tag = "2")]
        pub rules: Vec<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum SessionRole {
        Unspecified = 0,
        User = 1,
        Assistant = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionMessage {
        /// User prompt start or assistant response completion; zero when unknown.
        #[prost(uint64, tag = "8")]
        pub completed_at_ms: u64,
        #[prost(enumeration = "SessionRole", tag = "1")]
        pub role: i32,
        #[prost(string, tag = "2")]
        pub text: String,
        #[prost(message, repeated, tag = "3")]
        pub tools: Vec<SessionToolSummary>,
        #[prost(message, repeated, tag = "4")]
        pub reasoning_summaries: Vec<SessionReasoningSummary>,
        #[prost(uint64, tag = "5")]
        pub duration_ms: u64,
        #[prost(message, repeated, tag = "6")]
        pub commentary: Vec<SessionCommentary>,
        #[prost(string, tag = "7")]
        pub agent_role: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionCommentary {
        #[prost(string, tag = "1")]
        pub text: String,
        #[prost(uint32, tag = "2")]
        pub after_tool_count: u32,
        #[prost(string, tag = "3")]
        pub agent_role: String,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum SessionStreamKind {
        Unspecified = 0,
        ReasoningDelta = 1,
        MessageDelta = 2,
        ToolStarted = 3,
        ToolFinished = 4,
        Completed = 5,
        Failed = 6,
        TurnCompleted = 7,
        SubagentsSpawned = 8,
        SessionStarted = 10,
        AgentTurnCompleted = 11,
        AgentStarted = 12,
        UsageUpdated = 13,
        SubagentStarted = 14,
        SubagentCompleted = 15,
        Recovering = 17,
        FindingRatingUpdated = 18,
        SleepUpdated = 19,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionStreamEvent {
        #[prost(message, optional, tag = "14")]
        pub sleep: Option<SessionSleepState>,
        #[prost(uint32, optional, tag = "13")]
        pub finding_score: Option<u32>,
        /// Durable leader-session turn owning this live event; zero outside tagged streams.
        #[prost(uint64, tag = "12")]
        pub turn_number: u64,
        #[prost(enumeration = "SessionStreamKind", tag = "1")]
        pub kind: i32,
        #[prost(string, tag = "2")]
        pub text: String,
        #[prost(message, optional, tag = "3")]
        pub tool: Option<SessionToolSummary>,
        #[prost(message, optional, tag = "4")]
        pub detail: Option<SessionDetail>,
        #[prost(uint32, tag = "5")]
        pub segment_index: u32,

        #[prost(string, tag = "7")]
        pub agent_role: String,
        #[prost(message, optional, tag = "8")]
        pub tool_detail: Option<SessionToolDetailPage>,
        #[prost(message, optional, tag = "9")]
        pub usage_delta: Option<SessionModelUsage>,
        #[prost(string, tag = "10")]
        pub subagent_id: String,
        #[prost(message, optional, tag = "11")]
        pub subagent: Option<SessionSubagentSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionSleepState {
        #[prost(string, tag = "1")]
        pub tool_id: String,
        #[prost(uint64, tag = "2")]
        pub deadline_ms: u64,
        #[prost(string, tag = "3")]
        pub phase: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionReasoningSummary {
        #[prost(string, tag = "1")]
        pub text: String,
        #[prost(uint32, tag = "2")]
        pub after_tool_count: u32,
        #[prost(string, tag = "3")]
        pub agent_role: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionToolSummary {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub summary: String,
        #[prost(bool, tag = "4")]
        pub is_error: bool,
        #[prost(string, tag = "5")]
        pub agent_role: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionToolDetailPage {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub arguments: String,
        #[prost(string, tag = "4")]
        pub output: String,
        #[prost(uint64, tag = "5")]
        pub offset: u64,
        #[prost(uint64, tag = "6")]
        pub next_offset: u64,
        #[prost(uint64, tag = "7")]
        pub total_bytes: u64,
        #[prost(bool, tag = "8")]
        pub is_error: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionSummary {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub workspace_id: String,
        #[prost(string, tag = "3")]
        pub title: String,
        #[prost(uint64, tag = "4")]
        pub last_message_at_ms: u64,
        #[prost(string, tag = "5")]
        pub agent_name: String,
        #[prost(uint32, tag = "6")]
        pub finding_creations: u32,
        #[prost(uint32, tag = "7")]
        pub surface_creations: u32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionRecovery {
        /// Current host work turn and its durable elapsed time at observation.
        #[prost(uint64, tag = "6")]
        pub work_turn_number: u64,
        #[prost(uint64, tag = "7")]
        pub work_elapsed_ms: u64,
        #[prost(string, tag = "1")]
        pub turn_id: String,
        #[prost(message, optional, tag = "2")]
        pub request: Option<SubmitSessionTurnRequest>,
        #[prost(message, repeated, tag = "3")]
        pub unresolved_tools: Vec<SessionToolDetailPage>,
        #[prost(uint64, tag = "4")]
        pub after_event: u64,
        #[prost(bool, tag = "5")]
        pub stop_requested: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct AcknowledgeSessionRecoveryRequest {
        #[prost(string, repeated, tag = "1")]
        pub tool_ids: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListSessionsResponse {
        #[prost(message, repeated, tag = "1")]
        pub sessions: Vec<SessionSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ArchiveEntry {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub workspace_id: String,
        #[prost(string, tag = "3")]
        pub title: String,
        #[prost(string, tag = "4")]
        pub model: String,
        #[prost(uint64, tag = "5")]
        pub turn_count: u64,
        #[prost(uint64, tag = "6")]
        pub created_at_ms: u64,
        #[prost(uint64, tag = "7")]
        pub archived_at_ms: u64,
        #[prost(bool, tag = "8")]
        pub quick_chat: bool,
        #[prost(uint64, tag = "9")]
        pub last_message_at_ms: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListArchiveResponse {
        #[prost(message, repeated, tag = "1")]
        pub entries: Vec<ArchiveEntry>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionDetail {
        /// Configured wall-clock duration; zero means untimed.
        #[prost(uint64, tag = "34")]
        pub time_limit_minutes: u64,
        /// Zero means this session has no wall-clock limit.
        #[prost(uint64, tag = "33")]
        pub time_limit_soft_ms: u64,
        /// Zero means no session-wide concurrent agent ceiling.
        #[prost(uint32, tag = "32")]
        pub swarm_max_agents: u32,
        #[prost(uint32, optional, tag = "31")]
        pub finding_score: Option<u32>,
        #[prost(message, optional, tag = "30")]
        pub compute: Option<ComputeSelection>,
        /// Highest committed transcript turn included by this projection.
        #[prost(uint64, tag = "29")]
        pub committed_turn_number: u64,
        #[prost(message, repeated, tag = "26")]
        pub scoped_review_rules: Vec<PermissionRule>,
        #[prost(message, optional, tag = "1")]
        pub summary: Option<SessionSummary>,
        #[prost(message, repeated, tag = "2")]
        pub messages: Vec<SessionMessage>,
        #[prost(enumeration = "ProviderId", tag = "3")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "4")]
        pub method: i32,
        #[prost(string, tag = "5")]
        pub model: String,
        #[prost(message, optional, tag = "6")]
        pub goal: Option<SessionGoal>,
        #[prost(uint64, tag = "7")]
        pub first_turn_number: u64,
        #[prost(uint64, tag = "11")]
        pub total_duration_ms: u64,
        #[prost(bool, tag = "12")]
        pub has_campaign_activity: bool,
        #[prost(message, optional, tag = "13")]
        pub token_usage: Option<SessionTokenUsage>,
        #[prost(message, repeated, tag = "14")]
        pub usage_snapshots: Vec<SessionUsageSnapshot>,

        /// All recorded calls in this session, independent of transcript pagination.
        #[prost(message, repeated, tag = "18")]
        pub model_usage: Vec<SessionModelUsage>,
        #[prost(message, repeated, tag = "21")]
        pub agent_metrics: Vec<SessionAgentMetrics>,
        #[prost(message, repeated, tag = "22")]
        pub subagents: Vec<SessionSubagentSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdateSessionSwarmLimitRequest {
        /// Zero removes the session-wide agent ceiling.
        #[prost(uint32, tag = "1")]
        pub max_agents: u32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionMetricValue {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub unit: String,
        #[prost(uint64, tag = "3")]
        pub value: u64,
        #[prost(string, tag = "4")]
        pub scope: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionMetricEvent {
        #[prost(uint64, tag = "1")]
        pub id: u64,
        #[prost(uint64, tag = "2")]
        pub at_ms: u64,
        #[prost(string, tag = "3")]
        pub name: String,
        #[prost(string, tag = "4")]
        pub unit: String,
        #[prost(uint64, tag = "5")]
        pub value: u64,
        #[prost(string, tag = "6")]
        pub role: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SwarmMetricSample {
        #[prost(uint64, tag = "1")]
        pub id: u64,
        #[prost(string, tag = "2")]
        pub run_id: String,
        #[prost(uint64, tag = "3")]
        pub revision: u64,
        #[prost(uint64, tag = "4")]
        pub at_ms: u64,
        #[prost(uint64, tag = "5")]
        pub queued: u64,
        #[prost(uint64, tag = "6")]
        pub dispatching: u64,
        #[prost(uint64, tag = "7")]
        pub running: u64,
        #[prost(uint64, tag = "8")]
        pub joining: u64,
        #[prost(uint64, tag = "9")]
        pub uncertain: u64,
        #[prost(uint64, tag = "10")]
        pub completed: u64,
        #[prost(uint64, tag = "11")]
        pub failed: u64,
        #[prost(uint64, tag = "12")]
        pub cancelled: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionMetricsResponse {
        #[prost(string, tag = "1")]
        pub session_id: String,
        #[prost(string, tag = "2")]
        pub run_id: String,
        #[prost(uint64, tag = "3")]
        pub observed_at_ms: u64,
        #[prost(message, repeated, tag = "4")]
        pub values: Vec<SessionMetricValue>,
        #[prost(message, repeated, tag = "5")]
        pub events: Vec<SessionMetricEvent>,
        #[prost(uint64, tag = "6")]
        pub next_event_id: u64,
        #[prost(bool, tag = "7")]
        pub more_events: bool,
        #[prost(bool, tag = "8")]
        pub event_history_complete: bool,
        #[prost(message, repeated, tag = "9")]
        pub swarm_samples: Vec<SwarmMetricSample>,
        #[prost(uint64, tag = "10")]
        pub next_swarm_sample_id: u64,
        #[prost(bool, tag = "11")]
        pub more_swarm_samples: bool,
        #[prost(bool, tag = "12")]
        pub swarm_history_complete: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionSubagentSummary {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub parent_role: String,
        #[prost(string, tag = "3")]
        pub role: String,
        #[prost(string, tag = "4")]
        pub task: String,
        #[prost(string, tag = "5")]
        pub status: String,
        #[prost(uint64, tag = "6")]
        pub completed_at_ms: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionSubagentItem {
        #[prost(string, tag = "1")]
        pub kind: String,
        #[prost(string, tag = "2")]
        pub text: String,
        #[prost(message, optional, tag = "3")]
        pub tool: Option<SessionToolSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionSubagentDetail {
        #[prost(message, optional, tag = "1")]
        pub summary: Option<SessionSubagentSummary>,
        #[prost(message, repeated, tag = "2")]
        pub items: Vec<SessionSubagentItem>,
        #[prost(string, tag = "3")]
        pub result: String,
        #[prost(uint64, tag = "4")]
        pub offset: u64,
        #[prost(uint64, tag = "5")]
        pub next_offset: u64,
        #[prost(uint64, tag = "6")]
        pub total_items: u64,
        #[prost(string, tag = "7")]
        pub task: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionAgentMetrics {
        #[prost(string, tag = "1")]
        pub role: String,
        #[prost(message, optional, tag = "2")]
        pub token_usage: Option<SessionTokenUsage>,
        #[prost(message, repeated, tag = "3")]
        pub model_usage: Vec<SessionModelUsage>,
        #[prost(message, repeated, tag = "4")]
        pub usage_snapshots: Vec<SessionUsageSnapshot>,
        #[prost(uint64, tag = "5")]
        pub duration_ms: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionModelUsage {
        #[prost(enumeration = "ProviderId", tag = "1")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "2")]
        pub method: i32,
        #[prost(string, tag = "3")]
        pub model: String,
        #[prost(string, tag = "4")]
        pub role: String,
        #[prost(message, optional, tag = "5")]
        pub usage: Option<SessionTokenUsage>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionTokenUsage {
        #[prost(uint64, tag = "1")]
        pub input_tokens: u64,
        #[prost(uint64, tag = "2")]
        pub output_tokens: u64,
        #[prost(uint64, tag = "3")]
        pub measured_calls: u64,
        #[prost(uint64, tag = "4")]
        pub total_calls: u64,
        #[prost(uint64, tag = "5")]
        pub cache_read_tokens: u64,
        #[prost(uint64, tag = "6")]
        pub cache_input_tokens: u64,
        #[prost(uint64, tag = "7")]
        pub cache_measured_calls: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionUsageSnapshot {
        #[prost(uint64, tag = "1")]
        pub work_duration_ms: u64,
        #[prost(uint64, tag = "2")]
        pub input_tokens: u64,
        #[prost(uint64, tag = "3")]
        pub output_tokens: u64,
        #[prost(uint64, tag = "4")]
        pub cache_read_tokens: u64,
        #[prost(uint64, tag = "5")]
        pub cache_input_tokens: u64,
        #[prost(uint64, tag = "6")]
        pub measured_calls: u64,
        #[prost(uint64, tag = "7")]
        pub total_calls: u64,
        #[prost(uint64, tag = "8")]
        pub cache_measured_calls: u64,
        #[prost(message, optional, tag = "9")]
        pub main_usage: Option<SessionTokenUsage>,
        #[prost(message, optional, tag = "10")]
        pub subagent_usage: Option<SessionTokenUsage>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum GoalStatus {
        Unspecified = 0,
        Active = 1,
        Complete = 2,
        Waiting = 3,
        Paused = 4,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SessionGoal {
        #[prost(string, tag = "1")]
        pub objective: String,
        #[prost(enumeration = "GoalStatus", tag = "2")]
        pub status: i32,
        #[prost(uint64, tag = "3")]
        pub turns_used: u64,
        #[prost(string, tag = "4")]
        pub required_state: String,
        #[prost(uint64, tag = "5")]
        pub max_turns: u64,
        #[prost(uint64, tag = "6")]
        pub max_duration_minutes: u64,
        #[prost(uint64, tag = "7")]
        pub active_ms: u64,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum ReasoningEffort {
        Unspecified = 0,
        None = 1,
        Minimal = 2,
        Low = 3,
        Medium = 4,
        High = 5,
        Xhigh = 6,
        Max = 7,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SubmitSessionTurnRequest {
        /// Zero starts an unlimited session; subsequent turns retain the saved ceiling.
        #[prost(uint32, tag = "23")]
        pub swarm_max_agents: u32,
        #[prost(message, optional, tag = "21")]
        pub compute: Option<ComputeSelection>,
        #[prost(uint64, tag = "22")]
        pub time_limit_minutes: u64,
        #[prost(string, tag = "1")]
        pub workspace_id: String,
        #[prost(string, tag = "2")]
        pub session_id: String,
        #[prost(enumeration = "ProviderId", tag = "3")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "4")]
        pub method: i32,
        #[prost(string, tag = "5")]
        pub model: String,
        #[prost(string, tag = "6")]
        pub prompt: String,
        #[prost(enumeration = "ReasoningEffort", tag = "7")]
        pub reasoning_effort: i32,
        #[prost(bool, tag = "8")]
        pub goal_mode: bool,
        #[prost(uint64, tag = "9")]
        pub goal_max_turns: u64,
        #[prost(uint64, tag = "10")]
        pub goal_max_duration_minutes: u64,
        #[prost(string, tag = "11")]
        pub repeat_preset: String,
        #[prost(string, tag = "15")]
        pub agent_role: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct AutomationJob {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub session_id: String,
        #[prost(string, tag = "3")]
        pub workspace_id: String,
        #[prost(string, tag = "4")]
        pub title: String,
        #[prost(string, tag = "5")]
        pub repeat_preset: String,
        #[prost(uint64, tag = "6")]
        pub next_run_at_ms: u64,
        #[prost(uint64, tag = "7")]
        pub last_run_at_ms: u64,
        #[prost(bool, tag = "8")]
        pub canceled: bool,
        #[prost(string, tag = "9")]
        pub kind: String,
        #[prost(string, tag = "10")]
        pub schedule: String,
        #[prost(string, tag = "11")]
        pub last_error: String,
        #[prost(string, tag = "12")]
        pub listener_rule: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CreateAutomationRequest {
        #[prost(string, tag = "1")]
        pub workspace_id: String,
        #[prost(string, tag = "2")]
        pub prompt: String,
        #[prost(enumeration = "ProviderId", tag = "3")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "4")]
        pub method: i32,
        #[prost(string, tag = "5")]
        pub model: String,
        /// Five-field cron expression interpreted in UTC.
        #[prost(string, tag = "6")]
        pub schedule: String,
        #[prost(uint64, tag = "7")]
        pub time_limit_minutes: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct BuildEventListenerRequest {
        #[prost(string, tag = "1")]
        pub workspace_id: String,
        #[prost(string, tag = "2")]
        pub prompt: String,
        #[prost(enumeration = "ProviderId", tag = "3")]
        pub provider: i32,
        #[prost(enumeration = "AuthMethod", tag = "4")]
        pub method: i32,
        #[prost(string, tag = "5")]
        pub model: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListAutomationJobsResponse {
        #[prost(message, repeated, tag = "1")]
        pub jobs: Vec<AutomationJob>,
        #[prost(message, repeated, tag = "2")]
        pub runs: Vec<AutomationRun>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum AutomationRunStatus {
        Unspecified = 0,
        Active = 1,
        Complete = 2,
        Failed = 3,
        Interrupted = 4,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct AutomationRun {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub job_id: String,
        #[prost(string, tag = "3")]
        pub session_id: String,
        #[prost(string, tag = "4")]
        pub title: String,
        #[prost(uint64, tag = "5")]
        pub started_at_ms: u64,
        #[prost(uint64, tag = "6")]
        pub completed_at_ms: u64,
        #[prost(enumeration = "AutomationRunStatus", tag = "7")]
        pub status: i32,
        #[prost(string, tag = "8")]
        pub error: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CancelAutomationRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(bool, tag = "2")]
        pub series: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct QuickChatTurnRequest {
        #[prost(string, tag = "1")]
        pub chat_id: String,
        #[prost(string, tag = "2")]
        pub prompt: String,
        #[prost(string, tag = "3")]
        pub workspace_id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct QuickChatMessage {
        #[prost(enumeration = "SessionRole", tag = "1")]
        pub role: i32,
        #[prost(string, tag = "2")]
        pub text: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct QuickChatDetail {
        #[prost(string, tag = "1")]
        pub chat_id: String,
        #[prost(string, tag = "2")]
        pub title: String,
        #[prost(message, repeated, tag = "3")]
        pub messages: Vec<QuickChatMessage>,
        #[prost(string, tag = "4")]
        pub workspace_id: String,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum ReviewStage {
        Unspecified = 0,
        AutoReview = 1,
        Guardian = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct PermissionRule {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(enumeration = "ReviewStage", tag = "2")]
        pub stage: i32,
        #[prost(string, tag = "3")]
        pub title: String,
        #[prost(string, tag = "4")]
        pub instruction: String,
        #[prost(bool, tag = "5")]
        pub enabled: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct PermissionRulesResponse {
        #[prost(message, repeated, tag = "1")]
        pub rules: Vec<PermissionRule>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UpdatePermissionRuleRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub instruction: String,
        #[prost(bool, tag = "3")]
        pub enabled: bool,
        #[prost(string, tag = "4")]
        pub title: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct CreatePermissionRuleRequest {
        #[prost(enumeration = "ReviewStage", tag = "1")]
        pub stage: i32,
        #[prost(string, tag = "2")]
        pub title: String,
        #[prost(string, tag = "3")]
        pub instruction: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct PluginSummary {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub description: String,
        #[prost(bool, tag = "3")]
        pub installed: bool,
        #[prost(uint32, tag = "4")]
        pub skill_count: u32,
        #[prost(bool, tag = "5")]
        pub has_mcp_server: bool,
        #[prost(uint32, tag = "6")]
        pub mcp_server_count: u32,
        #[prost(uint32, tag = "7")]
        pub mcp_tool_count: u32,
        #[prost(string, repeated, tag = "8")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "9")]
        pub all_workspaces: bool,
        #[prost(uint32, tag = "10")]
        pub script_count: u32,
        #[prost(uint32, tag = "11")]
        pub reference_count: u32,
        #[prost(uint32, tag = "12")]
        pub asset_count: u32,
        #[prost(uint32, tag = "13")]
        pub mcp_prompt_count: u32,
        #[prost(uint32, tag = "14")]
        pub mcp_resource_count: u32,
        #[prost(bool, tag = "15")]
        pub browse_available: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListPluginsResponse {
        #[prost(message, repeated, tag = "1")]
        pub plugins: Vec<PluginSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FeatureSummary {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub description: String,
        #[prost(bool, tag = "4")]
        pub enabled: bool,
        #[prost(bool, tag = "5")]
        pub has_prompt_extension: bool,
        #[prost(uint32, tag = "6")]
        pub tool_count: u32,
        #[prost(string, repeated, tag = "7")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "8")]
        pub all_workspaces: bool,
        #[prost(uint32, tag = "9")]
        pub min_tool_count: u32,
        #[prost(uint32, tag = "10")]
        pub max_tool_count: u32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetExtensionWorkspaceScopeRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, repeated, tag = "2")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "3")]
        pub all_workspaces: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListFeaturesResponse {
        #[prost(message, repeated, tag = "1")]
        pub features: Vec<FeatureSummary>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct GetFeatureDetailsRequest {
        #[prost(string, tag = "1")]
        pub id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FeatureDetailsResponse {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub description: String,
        #[prost(string, tag = "4")]
        pub prompt_extension: String,
        #[prost(string, repeated, tag = "5")]
        pub tool_names: Vec<String>,
        #[prost(message, repeated, tag = "6")]
        pub modes: Vec<FeatureModeDetails>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FeatureModeDetails {
        #[prost(int32, tag = "1")]
        pub mode: i32,
        #[prost(string, tag = "2")]
        pub prompt_extension: String,
        #[prost(string, repeated, tag = "3")]
        pub tool_names: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct SetFeatureEnabledRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(bool, tag = "2")]
        pub enabled: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct InstallPluginRequest {
        #[prost(string, tag = "1")]
        pub name: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct UninstallPluginRequest {
        #[prost(string, tag = "1")]
        pub name: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct GetPluginManifestRequest {
        #[prost(string, tag = "1")]
        pub name: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct PluginManifestResponse {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub manifest_json: String,
        #[prost(string, repeated, tag = "3")]
        pub tool_names: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetAppServerDescriptor {
        #[prost(string, tag = "1")]
        pub service: String,
        #[prost(string, tag = "2")]
        pub host_name: String,
        #[prost(string, tag = "3")]
        pub os_name: String,
        #[prost(string, tag = "4")]
        pub os_vendor: String,
        #[prost(uint32, tag = "5")]
        pub protocol_major: u32,
        #[prost(uint32, tag = "6")]
        pub protocol_minor: u32,
        #[prost(message, optional, tag = "7")]
        pub resources: Option<FleetSystemResources>,
        #[prost(enumeration = "FleetCpuArchitecture", tag = "9")]
        pub cpu_architecture: i32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum FleetCpuArchitecture {
        Unknown = 0,
        Amd64 = 1,
        Arm64 = 2,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetSystemResources {
        #[prost(uint32, tag = "1")]
        pub cpu_logical_cores: u32,
        #[prost(uint64, tag = "2")]
        pub memory_total_bytes: u64,
        #[prost(uint64, tag = "3")]
        pub memory_available_bytes: u64,
        #[prost(uint64, tag = "4")]
        pub disk_total_bytes: u64,
        #[prost(uint64, tag = "5")]
        pub disk_available_bytes: u64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetTotpProvisioningResponse {
        #[prost(string, tag = "1")]
        pub otpauth_uri: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetPairingRequest {
        #[prost(string, tag = "1")]
        pub code: String,
    }

    /// The returned token is a per-peer revocable Fleet control token, not
    /// the host master token. Its format (64 hex characters) is unchanged.
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetPairingResponse {
        #[prost(string, tag = "1")]
        pub token: String,
    }

    /// Local operator pairing administration; the host master token only.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum FleetPairingAdminAction {
        Status = 0,
        Rearm = 1,
        RotateSecret = 2,
        RevokeToken = 3,
        RevokeAll = 4,
        IssueToken = 5,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetPairingAdminRequest {
        #[prost(enumeration = "FleetPairingAdminAction", tag = "1")]
        pub action: i32,
        /// Token id for `RevokeToken`; peer host id label for `IssueToken`.
        #[prost(string, tag = "2")]
        pub target: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetPairedToken {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub label: String,
        #[prost(int64, tag = "3")]
        pub created_at_ms: i64,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetPairingStatus {
        #[prost(bool, tag = "1")]
        pub locked: bool,
        #[prost(uint32, tag = "2")]
        pub consecutive_failures: u32,
        #[prost(uint32, tag = "3")]
        pub failure_limit: u32,
        #[prost(message, repeated, tag = "4")]
        pub tokens: Vec<FleetPairedToken>,
        /// Set only in reply to `IssueToken`.
        #[prost(string, tag = "5")]
        pub issued_token: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetBrowser {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(bool, tag = "3")]
        pub manual: bool,
        #[prost(bool, tag = "4")]
        pub available: bool,
        #[prost(bool, tag = "5")]
        pub enabled: bool,
        #[prost(bool, tag = "6")]
        pub all_workspaces: bool,
        #[prost(string, repeated, tag = "7")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "8")]
        pub preferred: bool,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetBrowsersResponse {
        #[prost(message, repeated, tag = "1")]
        pub browsers: Vec<FleetBrowser>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetAddBrowserRequest {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(string, tag = "2")]
        pub executable: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetRemoveBrowserRequest {
        #[prost(string, tag = "1")]
        pub id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetSetBrowserSettingsRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(bool, tag = "2")]
        pub enabled: bool,
        #[prost(bool, tag = "3")]
        pub all_workspaces: bool,
        #[prost(string, repeated, tag = "4")]
        pub workspace_ids: Vec<String>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetSetPreferredBrowserRequest {
        #[prost(string, tag = "1")]
        pub id: String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetVirtualMachine {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(string, tag = "2")]
        pub name: String,
        #[prost(string, tag = "3")]
        pub provider: String,
        #[prost(string, tag = "4")]
        pub state: String,
        #[prost(uint32, tag = "5")]
        pub generation: u32,
        #[prost(bool, tag = "6")]
        pub enabled: bool,
        #[prost(bool, tag = "7")]
        pub all_workspaces: bool,
        #[prost(string, repeated, tag = "8")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "11")]
        pub registered: bool,
        #[prost(bool, tag = "12")]
        pub used_for_discovery: bool,
        #[prost(bool, tag = "13")]
        pub used_for_validation: bool,
        #[prost(uint32, tag = "15")]
        pub max_concurrent_agents: u32,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetVirtualMachinesResponse {
        #[prost(message, repeated, tag = "1")]
        pub virtual_machines: Vec<FleetVirtualMachine>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FleetSetVirtualMachineSettingsRequest {
        #[prost(string, tag = "1")]
        pub id: String,
        #[prost(bool, tag = "2")]
        pub enabled: bool,
        #[prost(bool, tag = "3")]
        pub all_workspaces: bool,
        #[prost(string, repeated, tag = "4")]
        pub workspace_ids: Vec<String>,
        #[prost(bool, tag = "7")]
        pub used_for_discovery: bool,
        #[prost(bool, tag = "8")]
        pub used_for_validation: bool,
        #[prost(string, tag = "10")]
        pub guest_username: String,
        #[prost(string, tag = "11")]
        pub guest_password: String,
        /// Omission preserves a saved value, or defaults a new registration to 1.
        #[prost(uint32, optional, tag = "12")]
        pub max_concurrent_agents: Option<u32>,
    }
}

#[cfg(test)]
mod fleet_descriptor_tests {
    use super::v1::{FleetAppServerDescriptor, FleetCpuArchitecture};
    use prost::Message;

    #[test]
    fn cpu_architecture_round_trips_without_changing_older_descriptors() {
        let older = FleetAppServerDescriptor::decode([].as_slice()).unwrap();
        assert_eq!(older.cpu_architecture, FleetCpuArchitecture::Unknown as i32);
        let descriptor = FleetAppServerDescriptor {
            cpu_architecture: FleetCpuArchitecture::Arm64 as i32,
            ..Default::default()
        };
        let decoded =
            FleetAppServerDescriptor::decode(descriptor.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.cpu_architecture, FleetCpuArchitecture::Arm64 as i32);
    }
}

#[cfg(test)]
mod fleet_virtual_machine_tests {
    use super::v1::{FleetSetVirtualMachineSettingsRequest, FleetVirtualMachine};
    use prost::Message;

    #[test]
    fn removed_clone_tags_are_ignored_and_not_emitted() {
        let machine = FleetVirtualMachine::decode([0x50, 0x01].as_slice()).unwrap();
        assert!(machine.encode_to_vec().is_empty());
        let request =
            FleetSetVirtualMachineSettingsRequest::decode([0x30, 0x01].as_slice()).unwrap();
        assert!(request.encode_to_vec().is_empty());
    }

    #[test]
    fn registration_uses_a_new_vm_inventory_tag() {
        let machine = FleetVirtualMachine::decode([].as_slice()).unwrap();
        assert!(!machine.registered);
        let machine = FleetVirtualMachine::decode([0x58, 0x01].as_slice()).unwrap();
        assert!(machine.registered);
        assert_eq!(machine.encode_to_vec(), [0x58, 0x01]);
    }
}

#[cfg(test)]
mod fleet_pairing_admin_tests {
    use super::v1::{
        FleetPairingAdminAction, FleetPairingAdminRequest, FleetPairingResponse, FleetPairingStatus,
    };
    use prost::Message;

    #[test]
    fn admin_request_defaults_to_status_and_pairing_reply_is_unchanged() {
        let request = FleetPairingAdminRequest::decode([].as_slice()).unwrap();
        assert_eq!(request.action(), FleetPairingAdminAction::Status);
        assert!(request.target.is_empty());
        let status = FleetPairingStatus::decode([0x08, 0x01].as_slice()).unwrap();
        assert!(status.locked && status.tokens.is_empty() && status.issued_token.is_empty());
        let token = "a".repeat(64);
        let mut bytes = vec![0x0a, 64];
        bytes.extend(token.as_bytes());
        assert_eq!(
            FleetPairingResponse::decode(bytes.as_slice())
                .unwrap()
                .token,
            token
        );
    }
}

pub const PROTOCOL_MAJOR: u32 = 3;
pub const PROTOCOL_MINOR: u32 = 63;
/// Maximum active surface records in a workspace; byte limits apply independently.
pub const MAX_WORKSPACE_SURFACES: usize = 8_192;
/// Workspace request bodies, independent of the surface-count bound.
pub const MAX_WORKSPACE_REQUEST_BYTES: usize = 8_000_000;
/// Workspace manifests and client snapshots, including record history.
pub const MAX_WORKSPACE_DOCUMENT_BYTES: usize = 64_000_000;
pub const MAX_SESSION_TIME_LIMIT_MINUTES: u64 = 525_600;
/// Zero means no session-wide agent ceiling. Resource admission limits still apply.
pub const DEFAULT_SESSION_SWARM_MAX_AGENTS: u32 = 0;
pub const MAX_SESSION_SWARM_MAX_AGENTS: u32 = 1024;
pub const SERVICE_NAME: &str = "beale-app-server";
pub const HEALTH_PATH: &str = "/v1/health";
pub const AUTH_STATUS_PATH: &str = "/v1/providers/status";
pub const PROVIDER_USAGE_PATH: &str = "/v1/providers/usage";
pub const TRACKING_PATH: &str = "/v1/tracking";
pub const AUTH_PROVE_PATH: &str = "/v1/providers/prove";
pub const AUTH_API_KEY_PATH: &str = "/v1/providers/api-key";
pub const AUTH_SUBSCRIPTION_START_PATH: &str = "/v1/providers/subscription/start";
pub const AUTH_SUBSCRIPTION_FORGET_PATH: &str = "/v1/providers/subscription/forget";
pub const LEAD_PROVIDER_PATH: &str = "/v1/providers/lead";
pub const MODELS_LIST_PATH: &str = "/v1/providers/models/list";
pub const MODELS_DEFAULTS_PATH: &str = "/v1/providers/models/defaults";
pub const SOURCE_PRIORITY_PATH: &str = "/v1/providers/source-priority";
pub const DAYBREAK_MODE_PATH: &str = "/v1/providers/openai/daybreak-mode";
pub const CUSTOM_PROVIDERS_PATH: &str = "/v1/providers/custom";
pub const CUSTOM_PROVIDER_API_KEY_PATH: &str = "/v1/providers/custom/api-key";
pub const CUSTOM_PROVIDER_DISCOVER_PATH: &str = "/v1/providers/custom/discover";
pub const WORKSPACES_PATH: &str = "/v1/workspaces";
pub const WORKSPACE_REGISTER_PATH: &str = "/v1/workspaces/register";
pub const WORKSPACE_IMPORT_STREAM_PATH: &str = "/v1/workspaces/import/stream";
pub const RESEARCH_KITS_PATH: &str = "/v1/research-kits";
pub const RESEARCH_KIT_SET_ENABLED_PATH: &str = "/v1/research-kits/set-enabled";
pub const WORKSPACE_DETAILS_PATH: &str = "/v1/workspaces/{id}";
pub const WORKSPACE_CAMPAIGN_PATH: &str = "/v1/workspaces/{id}/campaign";
pub const WORKSPACE_FOUNDATION_PATH: &str = "/v1/workspaces/{id}/foundation";
pub const WORKSPACE_SURFACE_ACTIVITY_PATH: &str = "/v1/workspaces/{id}/surfaces/activity";
pub const WORKSPACE_SURFACES_PATH: &str = "/v1/workspaces/{id}/surfaces";
pub const WORKSPACE_SURFACE_THREAT_MODEL_PATH: &str =
    "/v1/workspaces/{id}/surfaces/{surface_id}/threat-model";
pub const WORKSPACE_RULES_PATH: &str = "/v1/workspaces/{id}/rules";
pub const SESSIONS_PATH: &str = "/v1/sessions";
pub const SESSION_DETAIL_PATH: &str = "/v1/sessions/{id}";
pub const SESSION_SWARM_LIMIT_PATH: &str = "/v1/sessions/{id}/swarm-limit";
pub const SESSION_METRICS_PATH: &str = "/v1/sessions/{id}/metrics";
pub const SESSION_ARCHIVE_PATH: &str = "/v1/sessions/{id}/archive";
pub const SESSION_RESTORE_PATH: &str = "/v1/sessions/{id}/restore";
pub const ARCHIVE_PATH: &str = "/v1/archive";
pub const QUICK_CHAT_DETAIL_PATH: &str = "/v1/quick-chats/{id}";
pub const SESSION_TURNS_PATH: &str = "/v1/sessions/turns";
pub const QUICK_CHAT_TURNS_PATH: &str = "/v1/quick-chats/turns";
pub const SESSION_TURN_STREAM_PATH: &str = "/v1/sessions/turns/stream";
pub const SESSION_TURN_STOP_PATH: &str = "/v1/sessions/turns/{id}/stop";
pub const SESSION_TURN_SETTLE_PATH: &str = "/v1/sessions/turns/{id}/settle-stop";
pub const SESSION_RECOVERY_PATH: &str = "/v1/sessions/{id}/recovery";
pub const SESSION_TURN_RECOVERY_PATH: &str = "/v1/sessions/turns/{id}/recovery";
pub const SESSION_RECOVERY_ACKNOWLEDGE_PATH: &str = "/v1/sessions/turns/{id}/recovery/acknowledge";
/// Last completely consumed durable stream event; zero replays from the start.
pub const SESSION_EVENT_CURSOR_HEADER: &str = "x-beale-after-event";
/// Advertises durable idempotent submission and cursor replay support.
pub const SESSION_RECOVERY_HEADER: &str = "x-beale-session-recovery";
pub const SESSION_TURN_ID_HEADER: &str = "x-beale-turn-id";
pub const SESSION_TOOL_DETAIL_PATH: &str = "/v1/sessions/{id}/tools/{tool_id}";
pub const SESSION_SUBAGENT_DETAIL_PATH: &str = "/v1/sessions/{id}/subagents/{agent_id}";
pub const AUTOMATIONS_PATH: &str = "/v1/automations";
pub const AUTOMATIONS_CREATE_PATH: &str = "/v1/automations/create";
pub const AUTOMATIONS_BUILD_LISTENER_PATH: &str = "/v1/automations/build-listener";
pub const AUTOMATIONS_CANCEL_PATH: &str = "/v1/automations/cancel";
pub const PERMISSION_RULES_PATH: &str = "/v1/permissions/rules";
pub const PLUGINS_PATH: &str = "/v1/plugins";
pub const FEATURES_PATH: &str = "/v1/features";
pub const FEATURE_DETAILS_PATH: &str = "/v1/features/details";
pub const FEATURE_SET_ENABLED_PATH: &str = "/v1/features/set-enabled";
pub const FEATURE_SCOPE_PATH: &str = "/v1/features/scope";
pub const FLEET_DESCRIPTOR_PATH: &str = "/v1/fleet/descriptor";
pub const FLEET_TOTP_PROVISION_PATH: &str = "/v1/fleet/totp-provision";
pub const FLEET_PAIR_PATH: &str = "/v1/fleet/pair";
pub const FLEET_PAIRING_ADMIN_PATH: &str = "/v1/fleet/pairing";
pub const FLEET_BROWSERS_PATH: &str = "/v1/fleet/browsers";
pub const FLEET_BROWSER_SETTINGS_PATH: &str = "/v1/fleet/browsers/settings";
pub const FLEET_BROWSER_PREFERRED_PATH: &str = "/v1/fleet/browsers/preferred";
pub const FLEET_BROWSER_REMOVE_PATH: &str = "/v1/fleet/browsers/remove";
pub const FLEET_VIRTUAL_MACHINES_PATH: &str = "/v1/fleet/virtual-machines";
pub const FLEET_VIRTUAL_MACHINE_SETTINGS_PATH: &str = "/v1/fleet/virtual-machines/settings";
pub const PLUGIN_INSTALL_PATH: &str = "/v1/plugins/install";
pub const PLUGIN_UNINSTALL_PATH: &str = "/v1/plugins/uninstall";
pub const PLUGIN_MANIFEST_PATH: &str = "/v1/plugins/manifest";
pub const PLUGIN_SCOPE_PATH: &str = "/v1/plugins/scope";
pub const PROTOBUF_CONTENT_TYPE: &str = "application/x-protobuf";
pub const PROTOBUF_STREAM_CONTENT_TYPE: &str = "application/x-beale-protobuf-stream";
pub const SESSION_STREAM_MAX_FRAME_BYTES: usize = 4_500_000;
pub const SESSION_DETAIL_MAX_TOOL_SUMMARIES: usize = 4_096;

pub fn session_stream_frame(event: &v1::SessionStreamEvent) -> Option<Vec<u8>> {
    use prost::Message;
    let size = event.encoded_len();
    if size == 0 || size > SESSION_STREAM_MAX_FRAME_BYTES {
        return None;
    }
    let mut frame = Vec::with_capacity(4 + size);
    frame.extend_from_slice(&(size as u32).to_be_bytes());
    event.encode(&mut frame).ok()?;
    Some(frame)
}
pub const DEFAULT_LOCAL_ADDR: &str = "127.0.0.1:43831";
pub const CONTROL_CHALLENGE_BYTES: usize = 32;

pub fn control_proof(token: &str, nonce: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"Beale local control proof v1\0");
    hasher.update(token.as_bytes());
    hasher.update(nonce);
    hasher.finalize().into()
}

#[cfg(test)]
mod tracking_tests {
    use super::v1::TrackingModelDay;
    use prost::Message;

    #[test]
    fn recovery_stop_flag_round_trips_and_defaults_false_for_older_replies() {
        use super::v1::SessionRecovery;
        assert!(
            !SessionRecovery::decode([].as_slice())
                .unwrap()
                .stop_requested
        );
        let recovery = SessionRecovery {
            turn_id: "turn-example".into(),
            stop_requested: true,
            work_turn_number: 3,
            work_elapsed_ms: 3_600_000,
            ..Default::default()
        };
        let restored = SessionRecovery::decode(recovery.encode_to_vec().as_slice()).unwrap();
        assert_eq!(
            (restored.work_turn_number, restored.work_elapsed_ms),
            (3, 3_600_000)
        );
        let legacy = SessionRecovery::decode(&[][..]).unwrap();
        assert_eq!((legacy.work_turn_number, legacy.work_elapsed_ms), (0, 0));
        assert!(restored.stop_requested);
    }

    #[test]
    fn session_creation_counts_round_trip_and_default_for_older_summaries() {
        use super::v1::SessionSummary;

        let legacy = SessionSummary::decode([].as_slice()).unwrap();
        assert_eq!((legacy.finding_creations, legacy.surface_creations), (0, 0));
        let summary = SessionSummary {
            id: "session-example".into(),
            finding_creations: 2,
            surface_creations: 3,
            ..Default::default()
        };
        let decoded = SessionSummary::decode(summary.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded, summary);
    }

    #[test]
    fn subagent_fields_round_trip_without_changing_legacy_frames() {
        use super::v1::{
            SessionDetail, SessionStreamEvent, SessionStreamKind, SessionSubagentSummary,
        };
        let legacy = SessionStreamEvent::decode(&[0x08, 0x02][..]).unwrap();
        assert!(legacy.subagent_id.is_empty());
        assert!(legacy.subagent.is_none());
        let summary = SessionSubagentSummary {
            id: "00000000-0000-4000-8000-000000000001".into(),
            parent_role: "discovery".into(),
            role: "scout".into(),
            task: "Inspect the example fixture".into(),
            status: "active".into(),
            completed_at_ms: 0,
        };
        let event = SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            subagent_id: summary.id.clone(),
            subagent: Some(summary.clone()),
            agent_role: "discovery".into(),
            ..Default::default()
        };
        assert_eq!(
            SessionStreamEvent::decode(event.encode_to_vec().as_slice()).unwrap(),
            event
        );
        let detail = SessionDetail {
            scoped_review_rules: Vec::new(),
            subagents: vec![summary],
            ..Default::default()
        };
        assert_eq!(
            SessionDetail::decode(detail.encode_to_vec().as_slice()).unwrap(),
            detail
        );
    }

    #[test]
    fn usage_stream_delta_appends_at_tag_nine() {
        use super::v1::{
            SessionModelUsage, SessionStreamEvent, SessionStreamKind, SessionTokenUsage,
        };
        let legacy = SessionStreamEvent::decode(&[0x08, 0x02][..]).unwrap();
        assert!(legacy.usage_delta.is_none());
        let event = SessionStreamEvent {
            kind: SessionStreamKind::UsageUpdated as i32,
            usage_delta: Some(SessionModelUsage {
                provider: 1,
                method: 1,
                model: "example-model".into(),
                role: "discovery".into(),
                usage: Some(SessionTokenUsage {
                    input_tokens: 100,
                    measured_calls: 1,
                    total_calls: 1,
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        let bytes = event.encode_to_vec();
        assert!(bytes.contains(&0x4a));
        assert_eq!(SessionStreamEvent::decode(bytes.as_slice()).unwrap(), event);
    }

    #[test]
    fn scoped_usage_samples_append_fields_and_preserve_legacy_absence() {
        use super::v1::{SessionTokenUsage, SessionUsageSnapshot};
        let legacy = SessionUsageSnapshot::decode(&[0x10, 100, 0x18, 20][..]).unwrap();
        assert_eq!(legacy.input_tokens, 100);
        assert_eq!(legacy.output_tokens, 20);
        assert!(legacy.main_usage.is_none());
        assert!(legacy.subagent_usage.is_none());
        let sample = SessionUsageSnapshot {
            main_usage: Some(SessionTokenUsage {
                input_tokens: 100,
                ..Default::default()
            }),
            subagent_usage: Some(SessionTokenUsage::default()),
            ..legacy
        };
        let bytes = sample.encode_to_vec();
        assert!(bytes.ends_with(&[0x4a, 2, 8, 100, 0x52, 0]));
        assert_eq!(
            SessionUsageSnapshot::decode(bytes.as_slice()).unwrap(),
            sample
        );
    }

    #[test]
    fn session_model_usage_appends_at_tag_eighteen_and_old_details_remain_readable() {
        use super::v1::{SessionDetail, SessionModelUsage, SessionTokenUsage};
        assert!(
            SessionDetail::decode(&[][..])
                .unwrap()
                .model_usage
                .is_empty()
        );
        let source = SessionModelUsage {
            provider: 1,
            method: 1,
            model: "example-model".into(),
            role: "main".into(),
            usage: Some(SessionTokenUsage {
                input_tokens: 100,
                total_calls: 1,
                ..Default::default()
            }),
        };
        let body = source.encode_to_vec();
        assert!(body.len() < 128);
        let mut bytes = vec![0x92, 0x01, body.len() as u8];
        bytes.extend(body);
        assert_eq!(
            SessionDetail::decode(bytes.as_slice()).unwrap().model_usage,
            [source]
        );
    }

    #[test]
    fn tracking_cache_fields_preserve_absence_and_explicit_zero() {
        // The existing wire tags must retain their meaning without new fields.
        let legacy = [0x30, 100, 0x38, 20, 0x48, 1, 0x50, 1];
        let mut day = TrackingModelDay::decode(legacy.as_slice()).unwrap();
        assert_eq!(
            (
                day.input_tokens,
                day.output_tokens,
                day.measured_calls,
                day.total_calls
            ),
            (100, 20, 1, 1)
        );
        assert_eq!(day.cache_read_tokens, None);
        assert_eq!(day.cache_input_tokens, None);
        assert_eq!(day.cache_measured_calls, None);
        day.cache_read_tokens = Some(0);
        day.cache_input_tokens = Some(100);
        day.cache_measured_calls = Some(1);
        let encoded = day.encode_to_vec();
        assert!(encoded.ends_with(&[0x58, 0, 0x60, 100, 0x68, 1]));
        assert_eq!(TrackingModelDay::decode(encoded.as_slice()).unwrap(), day);
    }
}

pub mod tool_error;

pub const MAX_ID_BYTES: usize = 128;

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_BYTES
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
}

#[cfg(test)]
mod vm_contract_tests {
    use super::v1::{FleetSetVirtualMachineSettingsRequest, FleetVirtualMachine};
    use prost::Message;

    #[test]
    fn vm_agent_limit_preserves_optional_update_presence() {
        for limit in [None, Some(0), Some(1), Some(7)] {
            let request = FleetSetVirtualMachineSettingsRequest {
                max_concurrent_agents: limit,
                ..Default::default()
            };
            assert_eq!(
                FleetSetVirtualMachineSettingsRequest::decode(request.encode_to_vec().as_slice())
                    .unwrap(),
                request
            );
        }
        let machine = FleetVirtualMachine {
            max_concurrent_agents: 7,
            ..Default::default()
        };
        assert_eq!(
            FleetVirtualMachine::decode(machine.encode_to_vec().as_slice()).unwrap(),
            machine
        );
    }

    #[test]
    fn retired_vm_run_and_scaling_tags_are_ignored_and_never_emitted() {
        let request = FleetSetVirtualMachineSettingsRequest {
            id: "tart:example-base".into(),
            enabled: true,
            all_workspaces: true,
            used_for_discovery: true,
            used_for_validation: true,
            ..Default::default()
        };
        let bytes = request.encode_to_vec();
        let mut legacy = bytes.clone();
        legacy.extend([0x28, 0x01, 0x48, 0x01]); // retired request can_run 5 and scaling 9
        let decoded = FleetSetVirtualMachineSettingsRequest::decode(legacy.as_slice()).unwrap();
        assert_eq!(decoded, request);
        assert_eq!(decoded.encode_to_vec(), bytes);
        let machine = FleetVirtualMachine {
            id: request.id,
            registered: true,
            enabled: true,
            ..Default::default()
        };
        let bytes = machine.encode_to_vec();
        let mut legacy = bytes.clone();
        legacy.extend([0x48, 0x01, 0x70, 0x01]); // retired inventory can_run 9 and scaling 14
        let decoded = FleetVirtualMachine::decode(legacy.as_slice()).unwrap();
        assert_eq!(decoded, machine);
        assert_eq!(decoded.encode_to_vec(), bytes);
    }
}
pub mod swarm_compute;

#[cfg(test)]
mod finding_rating_wire_tests {
    use super::v1::{SessionDetail, SessionStreamEvent, SessionStreamKind};
    use prost::Message;
    #[test]
    fn ratings_distinguish_no_findings_from_low_and_round_trip() {
        assert_eq!(SessionDetail::decode(&[][..]).unwrap().finding_score, None);
        for score in [None, Some(0), Some(200)] {
            let detail = SessionDetail {
                finding_score: score,
                ..Default::default()
            };
            assert_eq!(
                SessionDetail::decode(detail.encode_to_vec().as_slice()).unwrap(),
                detail
            );
            let event = SessionStreamEvent {
                kind: SessionStreamKind::FindingRatingUpdated as i32,
                finding_score: score,
                ..Default::default()
            };
            assert_eq!(
                SessionStreamEvent::decode(event.encode_to_vec().as_slice()).unwrap(),
                event
            );
        }
    }
}

#[cfg(test)]
mod browse_availability_tests {
    use super::v1::PluginSummary;
    use prost::Message;

    #[test]
    fn plugin_summary_round_trips_browse_availability() {
        let summary = PluginSummary {
            name: "opencode-browse".into(),
            browse_available: true,
            ..Default::default()
        };
        let decoded = PluginSummary::decode(summary.encode_to_vec().as_slice()).unwrap();
        assert!(decoded.browse_available);
    }
}
