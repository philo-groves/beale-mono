//! Guest runner protocol v1: bounded UTF-8 JSON WebSocket messages.
//!
//! CONNECT_PATH is served by beale-sessions; guest launch/routing is separate.
//! The app server resolves providers, credentials, policy and durable storage.
//! See docs/guest-runner.md for ordering, recovery and publication semantics.
use crate::{agent_state, inference, plugins, runbooks};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::HashSet;

pub const CONNECT_PATH: &str = "/v1/runners/connect";
pub const SUBPROTOCOL: &str = "beale.runner.v1";
/// Returned by the authenticated WebSocket upgrade, outside JSON/model data.
pub const RECONNECT_TOKEN_HEADER: &str = "beale-runner-token";
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_BLOB_CHUNK_BYTES: usize = 64 * 1024;
pub const MAX_BLOB_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_TRANSFER_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_WORKSPACE_FILES: usize = 4096;
pub const MAX_TOOLS: usize = 512;
/// Reserved guest-local namespace; never contains host credential or DB files.
pub const GUEST_PLUGIN_DIRECTORY: &str = ".beale/plugins";
pub const LOOP_CAPABILITY: &str = "agent-loop.v1";
pub const TOOLS_CAPABILITY: &str = "guest-tools.v1";
pub const SHELL_CAPABILITY: &str = "shell-selection.v1";
pub const VERIFIER_CAPABILITY: &str = "verifier-process.v1";
pub const RUNBOOK_CAPABILITY: &str = "runbook-cells.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}
pub const VERSION: Version = Version { major: 1, minor: 9 };

/// Injected once by the owning app server, never by per-agent setup. The
/// credential is used in the upgrade Authorization header, never frame bodies.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    pub endpoint: String,
    pub enrollment_token: String,
    pub expires_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_instance: Option<String>,
}
impl std::fmt::Debug for Bootstrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bootstrap { endpoint: [redacted], enrollment_token: [redacted], .. }")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame<T> {
    pub version: Version,
    /// Unique per exchange; responses echo it. Operation IDs survive retries.
    pub message_id: String,
    pub body: T,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuestOs {
    Windows,
    Linux,
    Macos,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Architecture {
    X86_64,
    Aarch64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    VirtualMachine,
    Container,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Discovery,
    Validation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// New for every process start. Durable runner identity comes from Welcome.
    pub instance_id: String,
    pub os: GuestOs,
    pub architecture: Architecture,
    pub environment: Environment,
    /// Versioned executor capabilities, not enabled native features.
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lease {
    pub assignment_id: String,
    /// Host-issued fencing generation. Old generations cannot commit results.
    pub epoch: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationContext {
    pub lease: Lease,
    pub operation_id: String,
    pub config_revision: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation<T> {
    pub context: OperationContext,
    pub payload: T,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolLocation {
    Guest,
    AppServer,
    /// Host orchestration with typed execution steps on this guest (Runbooks).
    AppServerWithGuestExecution,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    Required,
    Exempt,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ToolOwner {
    Base,
    Feature(String),
    Plugins,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBinding {
    pub name: String,
    pub owner: ToolOwner,
    /// Exact model-facing definition already assembled by the host.
    pub definition: Value,
    pub location: ToolLocation,
    /// Descriptive only; the app server applies the existing review policy.
    pub review: Review,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureBinding {
    pub id: String,
    pub guidance: String,
    /// Legacy wire field retained for saved assignments; feature access is
    /// determined by the assignment's tools and current workspace scope.
    pub subagents: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blob {
    pub sha256: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceFile {
    /// Portable path relative to the guest workspace, never a host path.
    pub path: String,
    pub blob: Blob,
    pub executable: bool,
}

/// Immutable host snapshot; plugin files occupy a separate guest namespace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSnapshot {
    pub workspace_id: String,
    pub revision: String,
    pub files: Vec<WorkspaceFile>,
    pub plugins: Vec<plugins::ResourceManifest>,
}

/// Portable workspace paths exclude host/runtime metadata, independently of
/// the much narrower plugin resource layout.
pub fn workspace_path(path: &str) -> bool {
    path.len() <= 512
        && plugins::relative_path(path)
        && path.split('/').all(|part| {
            plugins::portable_component(part)
                && !matches!(part.to_ascii_lowercase().as_str(), ".beale" | ".git")
        })
}

pub fn validate_workspace_files(files: &[WorkspaceFile]) -> Result<(), &'static str> {
    require(
        files.len() <= MAX_WORKSPACE_FILES,
        "too many workspace files",
    )?;
    let mut paths = HashSet::new();
    let mut prefixes = std::collections::HashMap::new();
    let mut total = 0u64;
    for file in files {
        file.blob.validate()?;
        require(
            workspace_path(&file.path) && paths.insert(file.path.to_lowercase()),
            "invalid workspace path",
        )?;
        let mut prefix = String::new();
        for part in file.path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(previous) = prefixes.insert(prefix.to_lowercase(), prefix.clone()) {
                require(previous == prefix, "workspace directory alias")?;
            }
        }
        total = total
            .checked_add(file.blob.size)
            .ok_or("workspace size overflow")?;
    }
    require(
        total <= MAX_TRANSFER_BYTES,
        "workspace exceeds transfer quota",
    )?;
    for path in &paths {
        for (index, _) in path.match_indices('/') {
            require(
                !paths.contains(&path[..index]),
                "workspace file/directory collision",
            )?;
        }
    }
    Ok(())
}

pub fn validate_resources(
    files: &[WorkspaceFile],
    manifests: &[plugins::ResourceManifest],
) -> Result<(), &'static str> {
    validate_workspace_files(files)?;
    require(
        manifests.len() <= 128 && unique_ids(manifests.iter().map(|plugin| plugin.plugin.as_str())),
        "duplicate or excessive plugins",
    )?;
    let mut total = files.iter().map(|file| file.blob.size).sum::<u64>();
    let mut count = files.len();
    for plugin in manifests {
        plugin.validate()?;
        count = count.saturating_add(plugin.files.len());
        for file in &plugin.files {
            total = total.saturating_add(file.size);
        }
    }
    require(
        total <= MAX_TRANSFER_BYTES && count <= MAX_WORKSPACE_FILES,
        "resources exceed transfer quota",
    )
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub lease: Lease,
    pub runner_id: String,
    pub lease_expires_at_ms: u64,
    pub workspace_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub parent_agent_id: Option<String>,
    pub role: String,
    pub turn_number: u64,
    pub purpose: Purpose,
    pub config_revision: u64,
    /// Opaque server-side model selection, including provider and reasoning options.
    pub inference_profile_id: String,
    pub instructions: String,
    pub tools: Vec<ToolBinding>,
    pub features: Vec<FeatureBinding>,
    /// Reuses the portable, credential-free plugin resource contract.
    pub plugins: Vec<plugins::ResourceManifest>,
    pub workspace_revision: String,
    pub files: Vec<WorkspaceFile>,
    pub required_capabilities: Vec<String>,
    pub checkpoint: Checkpoint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub schema_version: u32,
    pub revision: u64,
    pub state: agent_state::LoopState,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveCheckpoint {
    pub expected_revision: u64,
    pub checkpoint: Checkpoint,
    /// Already committed host operations incorporated into this state.
    pub incorporated_operations: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Infer {
    pub input: Vec<Value>,
    /// Increment only after an explicit retryable response; reconnect reuses it.
    pub attempt: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum InferenceResult {
    /// Explicit provider safeguard; the shared loop must reassess context.
    Safeguard,
    Completed {
        text: String,
        calls: Vec<inference::InferenceCall>,
        continuation: Vec<Value>,
        reasoning_summaries: Vec<String>,
        usage: Option<inference::InferenceUsage>,
    },
    Failed {
        retryable: bool,
        message: String,
    },
    Stopped,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolResult {
    /// Host-redacted model output, never raw guest output.
    pub model_output: String,
    pub is_error: bool,
    pub review_unavailable: bool,
    pub committed_operations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GuestTask {
    VerificationBatch {
        command: String,
        timeout_seconds: u64,
    },
    RunbookDocument {
        document: runbooks::Document,
    },
    VerificationRun {
        verification_id: String,
        run_number: u32,
        command: String,
        timeout_seconds: u64,
    },
    Tool {
        call: inference::InferenceCall,
    },
    RunbookCell {
        run_id: String,
        runbook_id: String,
        revision: u64,
        cell_number: u32,
        cell: runbooks::Cell,
    },
}
impl GuestTask {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::VerificationBatch {
                command,
                timeout_seconds,
            } => require(
                !command.trim().is_empty()
                    && command.len() <= 16_384
                    && (1..=600).contains(timeout_seconds),
                "invalid verifier batch",
            ),
            Self::RunbookDocument { document } => require(
                valid_id(&document.id)
                    && valid_id(&document.workspace_id)
                    && document.revision > 0
                    && document.cells.len() <= 64
                    && document.cells.iter().all(|cell| {
                        valid_id(cell.id())
                            && match cell {
                                runbooks::Cell::Markdown { source, .. } => source.len() <= 16_000,
                                runbooks::Cell::Code {
                                    source, language, ..
                                } => {
                                    source.len() <= 16_000
                                        && !language.is_empty()
                                        && language.len() <= 40
                                }
                            }
                    }),
                "invalid Runbook document",
            ),
            Self::Tool { call } => require(
                !call.id.is_empty()
                    && call.id.len() <= 256
                    && valid_id(&call.name)
                    && call.arguments.len() <= 65_536,
                "invalid guest tool call",
            ),
            Self::RunbookCell {
                run_id,
                runbook_id,
                revision,
                cell_number,
                cell,
            } => require(
                valid_id(run_id)
                    && valid_id(runbook_id)
                    && *revision > 0
                    && *cell_number > 0
                    && valid_id(cell.id()),
                "invalid Runbook task",
            ),
            Self::VerificationRun {
                verification_id,
                run_number,
                command,
                timeout_seconds,
            } => require(
                valid_id(verification_id)
                    && (1..=u32::from(crate::findings::VERIFY_RUNS)).contains(run_number)
                    && !command.trim().is_empty()
                    && command.len() <= 16_384
                    && (1..=600).contains(timeout_seconds),
                "invalid verifier task",
            ),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Execute {
    pub execution_id: String,
    pub task: GuestTask,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionAuthorization {
    pub execution_id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExecutionOutcome {
    VerificationBatch {
        runs: Vec<ProcessResult>,
    },
    RunbookDocument {
        cells: Vec<RunbookCellOutcome>,
        output: String,
        success: bool,
    },
    Process {
        result: ProcessResult,
    },
    Completed {
        output: String,
        is_error: bool,
        exit_code: Option<i32>,
    },
    Interrupted {
        output: String,
    },
    /// An effect may have occurred. Never automatically dispatch it again.
    Indeterminate,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunbookCellOutcome {
    pub cell_id: String,
    pub cell_number: u32,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}
/// Process facts; oracle evaluation and evidence acceptance belong to the host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub termination: Termination,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Termination {
    Exited,
    Signaled,
    TimedOut,
    Cancelled,
    OutputLimit,
    FailedToStart,
}
impl ProcessResult {
    pub fn validate(&self) -> Result<(), &'static str> {
        require(
            self.stdout.len().saturating_add(self.stderr.len()) <= 8 * 1024 * 1024
                && self.duration_ms <= i64::MAX as u64
                && (self.termination != Termination::Exited || self.exit_code.is_some()),
            "invalid process result",
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionQuery {
    pub execution_ids: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionRecord {
    pub execution_id: String,
    pub operation_id: String,
    pub task: GuestTask,
    pub status: OperationStatus,
    pub outcome: Option<ExecutionOutcome>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum CompletionStatus {
    Active,
    RunnerCompleted {
        checkpoint_revision: u64,
    },
    Finalized {
        checkpoint_revision: u64,
        turn_number: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionReport {
    pub execution_id: String,
    pub outcome: ExecutionOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    pub checkpoint_revision: u64,
    pub outstanding_operations: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStatus {
    NotStarted,
    Running,
    Committed,
    Indeterminate,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationResolution {
    pub operation_id: String,
    pub status: OperationStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobRange {
    pub blob: Blob,
    pub offset: u64,
    pub length: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobChunk {
    pub blob: Blob,
    pub offset: u64,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactCandidate {
    pub blob: Blob,
    pub workspace_revision: String,
    pub path: String,
    pub media_type: String,
    pub producing_operation_id: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Continue,
    Stop,
    Yield,
    Reconfigure,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Progress {
    Commentary { text: String },
    ExecutionOutput { execution_id: String, text: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgressUpdate {
    /// Contiguous assignment-wide sequence, starting at one. Replays keep both
    /// their sequence and operation identity; acknowledgement follows commit.
    pub sequence: u64,
    pub event: Progress,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Request {
    SwarmArtifact(Operation<crate::swarm::artifacts::Rpc>),
    ReconcileExecutions(Operation<ExecutionQuery>),
    Hello(Hello),
    Resume(Operation<Resume>),
    Infer(Operation<Infer>),
    CallTool(Operation<agent_state::PendingCall>),
    /// Fresh authorization check immediately before a prepared execution starts.
    AuthorizeExecution(Operation<ExecutionAuthorization>),
    ExecutionReport(Operation<ExecutionReport>),
    Checkpoint(Operation<SaveCheckpoint>),
    ReadBlob(Operation<BlobRange>),
    WriteBlob(Operation<BlobChunk>),
    /// Abandon an incomplete upload; subsequent chunks use fresh operation IDs.
    DiscardUpload(Operation<Blob>),
    PublishArtifact(Operation<ArtifactCandidate>),
    Progress(Operation<ProgressUpdate>),
    Heartbeat(Operation<()>),
    /// Complete only after the Done checkpoint has been acknowledged.
    Complete(Operation<u64>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Response {
    ArtifactTransfer(crate::swarm::artifacts::Transfer),
    ArtifactTransferReply(crate::swarm::artifacts::Reply),
    Welcome {
        runner_id: String,
        heartbeat_interval_ms: u64,
        credential_expires_at_ms: u64,
    },
    Assignment(Box<Assignment>),
    Resumed {
        completion: CompletionStatus,
        progress_sequence: u64,
        checkpoint: Checkpoint,
        operations: Vec<OperationResolution>,
    },
    Executions {
        records: Vec<ExecutionRecord>,
    },
    Inference(InferenceResult),
    ToolResult(ToolResult),
    Execute(Operation<Execute>),
    CheckpointCommitted {
        revision: u64,
    },
    Blob(BlobChunk),
    BlobStored {
        blob: Blob,
        received_bytes: u64,
        complete: bool,
    },
    ArtifactAccepted {
        artifact_id: String,
        evidence_ref: String,
        workspace_revision: String,
    },
    Accepted,
    LeaseRenewed {
        lease: Lease,
        expires_at_ms: u64,
    },
    Control {
        lease: Lease,
        command: Control,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    UnsupportedVersion,
    UnsupportedCapability,
    StaleLease,
    ConfigChanged,
    RevisionConflict,
    OperationConflict,
    Indeterminate,
    Unavailable,
}

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}
fn unique_ids<'a>(values: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .all(|value| valid_id(value) && seen.insert(value))
}
fn require(condition: bool, message: &'static str) -> Result<(), &'static str> {
    if condition { Ok(()) } else { Err(message) }
}

impl OperationContext {
    pub fn validate(&self) -> Result<(), &'static str> {
        require(
            valid_id(&self.lease.assignment_id)
                && self.lease.epoch > 0
                && valid_id(&self.operation_id)
                && self.config_revision > 0,
            "invalid operation context",
        )
    }
    /// Structural check only. Runtime must additionally bind authenticated
    /// runner identity and current lease/config in durable host state.
    pub fn matches(&self, assignment: &Assignment) -> bool {
        self.lease == assignment.lease && self.config_revision == assignment.config_revision
    }
}
impl Blob {
    pub fn validate(&self) -> Result<(), &'static str> {
        require(
            plugins::digest(&self.sha256) && self.size <= MAX_BLOB_BYTES,
            "invalid blob digest or size",
        )
    }
}
impl Assignment {
    pub fn validate(&self, hello: &Hello) -> Result<(), &'static str> {
        self.validate_executor(hello.os, &hello.capabilities)
    }

    /// Validate an in-process host assignment without a guest descriptor.
    pub fn validate_executor(
        &self,
        os: GuestOs,
        capabilities: &[String],
    ) -> Result<(), &'static str> {
        require(
            self.lease.epoch > 0
                && self.config_revision > 0
                && self.turn_number > 0
                && [
                    &self.lease.assignment_id,
                    &self.runner_id,
                    &self.workspace_id,
                    &self.session_id,
                    &self.agent_id,
                    &self.inference_profile_id,
                    &self.workspace_revision,
                ]
                .into_iter()
                .all(|id| valid_id(id))
                && crate::swarm::text(&self.role, 80)
                && self
                    .parent_agent_id
                    .as_ref()
                    .is_none_or(|id| valid_id(id) && id != &self.agent_id),
            "invalid assignment identity",
        )?;
        require(
            unique_ids(self.required_capabilities.iter().map(String::as_str))
                && self
                    .required_capabilities
                    .iter()
                    .any(|cap| cap == LOOP_CAPABILITY)
                && self
                    .required_capabilities
                    .iter()
                    .all(|required| capabilities.contains(required)),
            "unsupported runner capability",
        )?;
        require(
            self.tools.len() <= MAX_TOOLS
                && unique_ids(self.tools.iter().map(|tool| tool.name.as_str()))
                && unique_ids(self.features.iter().map(|feature| feature.id.as_str())),
            "duplicate or invalid tool/feature",
        )?;
        for tool in &self.tools {
            require(
                tool.definition["name"].as_str() == Some(&tool.name)
                    && tool.definition["type"] == "function"
                    && tool.definition["parameters"].is_object(),
                "invalid tool definition",
            )?;
            if let ToolOwner::Feature(id) = &tool.owner {
                require(
                    self.features.iter().any(|feature| &feature.id == id),
                    "tool feature missing",
                )?;
            }
            if tool.location == ToolLocation::Guest {
                require(
                    self.required_capabilities
                        .iter()
                        .any(|cap| cap == TOOLS_CAPABILITY),
                    "guest tools capability missing",
                )?;
                require(
                    matches!(tool.owner, ToolOwner::Base)
                        && matches!(
                            tool.name.as_str(),
                            "read"
                                | "write"
                                | "edit"
                                | "bash"
                                | "sh"
                                | "zsh"
                                | "powershell"
                                | "shell"
                        ),
                    "unsupported guest tool",
                )?;
                require(
                    !matches!(
                        (os, tool.name.as_str()),
                        (GuestOs::Windows, "bash" | "sh" | "zsh")
                            | (GuestOs::Linux | GuestOs::Macos, "powershell")
                    ),
                    "guest shell mismatch",
                )?;
                if tool.name == "shell" {
                    let choices = tool.definition["parameters"]["properties"]["shell"]["enum"]
                        .as_array()
                        .ok_or("invalid shell selection")?;
                    let supported = if os == GuestOs::Windows {
                        ["powershell", "pwsh", "cmd"].as_slice()
                    } else {
                        ["sh", "bash", "zsh", "fish", "pwsh"].as_slice()
                    };
                    require(
                        self.required_capabilities
                            .iter()
                            .any(|cap| cap == SHELL_CAPABILITY)
                            && !choices.is_empty()
                            && choices.iter().all(|choice| {
                                choice
                                    .as_str()
                                    .is_some_and(|name| supported.contains(&name))
                            }),
                        "invalid shell selection",
                    )?;
                }
            }
            if tool.location == ToolLocation::AppServerWithGuestExecution {
                require(
                    self.required_capabilities.iter().any(|cap| {
                        cap == if tool.name == "findings_verify" {
                            VERIFIER_CAPABILITY
                        } else if crate::swarm::artifacts::transfer_tool(&tool.name) {
                            crate::swarm::artifacts::CAPABILITY
                        } else {
                            RUNBOOK_CAPABILITY
                        }
                    }),
                    "runbook capability missing",
                )?;
            }
        }
        validate_resources(&self.files, &self.plugins)?;
        self.checkpoint.validate()
    }
}

impl Checkpoint {
    pub fn validate(&self) -> Result<(), &'static str> {
        require(
            self.schema_version == agent_state::SCHEMA_VERSION,
            "unsupported checkpoint schema",
        )?;
        match &self.state.phase {
            agent_state::Phase::Infer { operation_id }
            | agent_state::Phase::Done { operation_id, .. } => {
                require(valid_id(operation_id), "invalid checkpoint operation")?;
            }
            agent_state::Phase::Tools { calls, .. } => {
                require(calls.len() <= MAX_TOOLS, "too many pending calls")?;
                for call in calls {
                    validate_call(call)?;
                }
            }
        }
        Ok(())
    }
}

fn validate_call(call: &agent_state::PendingCall) -> Result<(), &'static str> {
    require(
        valid_id(&call.review_id)
            && valid_id(&call.publish_id)
            && !call.call.id.is_empty()
            && call.call.id.len() <= 256
            // Provider-chosen text: bounded like the shared loop's call
            // policy. An unknown name is answered to the model, not rejected.
            && call.call.name.len() <= 128
            && call.call.arguments.len() <= 65_536,
        "invalid pending call",
    )
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        let context = match self {
            Self::Hello(hello) => {
                return require(
                    valid_id(&hello.instance_id)
                        && hello.capabilities.len() <= 128
                        && unique_ids(hello.capabilities.iter().map(String::as_str)),
                    "invalid runner hello",
                );
            }
            Self::Resume(op) => {
                require(
                    op.payload.outstanding_operations.len() <= 4096
                        && unique_ids(op.payload.outstanding_operations.iter().map(String::as_str)),
                    "invalid reconciliation request",
                )?;
                &op.context
            }
            Self::Infer(op) => &op.context,
            Self::ReconcileExecutions(op) => {
                require(
                    op.payload.execution_ids.len() <= 4096
                        && unique_ids(op.payload.execution_ids.iter().map(String::as_str)),
                    "invalid execution reconciliation request",
                )?;
                &op.context
            }
            Self::CallTool(op) => {
                validate_call(&op.payload)?;
                &op.context
            }
            Self::AuthorizeExecution(op) => {
                require(valid_id(&op.payload.execution_id), "invalid execution id")?;
                &op.context
            }
            Self::ExecutionReport(op) => {
                require(valid_id(&op.payload.execution_id), "invalid execution id")?;
                match &op.payload.outcome {
                    ExecutionOutcome::Process { result } => result.validate()?,
                    ExecutionOutcome::VerificationBatch { runs } => {
                        require(
                            runs.len() == usize::from(crate::findings::VERIFY_RUNS),
                            "invalid verifier run count",
                        )?;
                        for run in runs {
                            run.validate()?;
                        }
                    }
                    ExecutionOutcome::RunbookDocument { cells, output, .. } => {
                        require(
                            cells.len() <= 64 && output.len() <= 64_000,
                            "invalid Runbook outcome",
                        )?;
                        for cell in cells {
                            require(
                                valid_id(&cell.cell_id)
                                    && (1..=64).contains(&cell.cell_number)
                                    && cell.stdout.len().saturating_add(cell.stderr.len())
                                        <= 20_000,
                                "invalid Runbook cell outcome",
                            )?;
                        }
                    }
                    ExecutionOutcome::Completed { output, .. }
                    | ExecutionOutcome::Interrupted { output } => {
                        require(output.len() <= 8 * 1024 * 1024, "invalid execution output")?;
                    }
                    ExecutionOutcome::Indeterminate => {}
                }
                &op.context
            }
            Self::Checkpoint(op) => {
                op.payload.checkpoint.validate()?;
                require(
                    op.payload.expected_revision.checked_add(1)
                        == Some(op.payload.checkpoint.revision)
                        && unique_ids(
                            op.payload
                                .incorporated_operations
                                .iter()
                                .map(String::as_str),
                        ),
                    "invalid checkpoint revision or receipts",
                )?;
                &op.context
            }
            Self::SwarmArtifact(op) => {
                require(op.payload.valid(), "invalid artifact transfer")?;
                &op.context
            }
            Self::ReadBlob(op) => {
                op.payload.blob.validate()?;
                require(
                    (op.payload.length > 0 || op.payload.blob.size == 0)
                        && op.payload.length as usize <= MAX_BLOB_CHUNK_BYTES
                        && op
                            .payload
                            .offset
                            .checked_add(u64::from(op.payload.length))
                            .is_some_and(|end| end <= op.payload.blob.size),
                    "invalid blob range",
                )?;
                &op.context
            }
            Self::WriteBlob(op) => {
                op.payload.validate()?;
                &op.context
            }
            Self::DiscardUpload(op) => {
                op.payload.validate()?;
                &op.context
            }
            Self::PublishArtifact(op) => {
                op.payload.blob.validate()?;
                require(
                    workspace_path(&op.payload.path)
                        && valid_id(&op.payload.workspace_revision)
                        && valid_id(&op.payload.producing_operation_id)
                        && !op.payload.media_type.is_empty()
                        && op.payload.media_type.len() <= 128
                        && !op.payload.media_type.chars().any(char::is_control),
                    "invalid artifact candidate",
                )?;
                &op.context
            }
            Self::Progress(op) => {
                require(
                    op.payload.sequence > 0 && op.payload.sequence <= i64::MAX as u64,
                    "invalid progress sequence",
                )?;
                if let Progress::ExecutionOutput { execution_id, .. } = &op.payload.event {
                    require(valid_id(execution_id), "invalid execution id")?;
                }
                &op.context
            }
            Self::Heartbeat(op) => &op.context,
            Self::Complete(op) => {
                require(op.payload > 0, "invalid final checkpoint")?;
                &op.context
            }
        };
        context.validate()
    }
}

impl BlobChunk {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.blob.validate()?;
        require(
            self.bytes.len() <= MAX_BLOB_CHUNK_BYTES
                && (!self.bytes.is_empty() || self.blob.size == 0)
                && self
                    .offset
                    .checked_add(self.bytes.len() as u64)
                    .is_some_and(|end| end <= self.blob.size),
            "invalid blob chunk",
        )
    }
}

pub fn decode_request(bytes: &[u8]) -> Result<Frame<Request>, &'static str> {
    let frame: Frame<Request> = decode(bytes)?;
    frame.body.validate()?;
    Ok(frame)
}

/// Decode only bounded frames; reject unknown variants/fields and unsupported
/// versions instead of silently ignoring operations. No endpoint uses this yet.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<Frame<T>, &'static str> {
    require(
        !bytes.is_empty() && bytes.len() <= MAX_FRAME_BYTES,
        "runner frame exceeds size limit",
    )?;
    let frame: Frame<T> = serde_json::from_slice(bytes).map_err(|_| "invalid runner frame")?;
    require(frame.version == VERSION, "unsupported runner version")?;
    require(valid_id(&frame.message_id), "invalid message id")?;
    Ok(frame)
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
