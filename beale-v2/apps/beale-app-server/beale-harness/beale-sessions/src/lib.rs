mod dockerfile_draft;
mod metrics;
#[cfg(feature = "swarm")]
mod object_counts;
mod recovery;
pub mod runner;
pub mod runner_contract;
mod session_title;
#[cfg(feature = "swarm")]
pub mod swarm;
mod swarm_limit;
mod time_limit;

#[cfg(feature = "runbooks")]
use axum::Json;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as RoutePath, Query, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
#[cfg(feature = "runbooks")]
use beale_contracts::runbooks::{self, CellRunRequest, CellRunResponse};
use beale_contracts::{
    ARCHIVE_PATH, AUTOMATIONS_CANCEL_PATH, AUTOMATIONS_PATH, PROTOBUF_STREAM_CONTENT_TYPE,
    QUICK_CHAT_DETAIL_PATH, QUICK_CHAT_TURNS_PATH, SESSION_ARCHIVE_PATH,
    SESSION_DETAIL_MAX_TOOL_SUMMARIES, SESSION_DETAIL_PATH, SESSION_METRICS_PATH,
    SESSION_RESTORE_PATH, SESSION_SUBAGENT_DETAIL_PATH, SESSION_SWARM_LIMIT_PATH,
    SESSION_TOOL_DETAIL_PATH, SESSION_TURN_ID_HEADER, SESSION_TURN_STOP_PATH,
    SESSION_TURN_STREAM_PATH, SESSION_TURNS_PATH, SESSIONS_PATH, session_stream_frame,
    v1::{
        ArchiveEntry, AuthMethod, GoalStatus, ListArchiveResponse, ListSessionsResponse,
        ProviderId, ReasoningEffort, SessionCommentary, SessionDetail, SessionGoal, SessionMessage,
        SessionModelUsage, SessionReasoningSummary, SessionRole, SessionStreamEvent,
        SessionStreamKind, SessionSubagentDetail, SessionSubagentItem, SessionSubagentSummary,
        SessionSummary, SessionTokenUsage, SessionToolDetailPage, SessionToolSummary,
        SessionUsageSnapshot, SubmitSessionTurnRequest, SurfaceScopeState,
        UpdateSessionSwarmLimitRequest, WorkspaceSurface,
    },
};

use beale_extender::PluginRuntime;
use beale_goals::{GoalRow, GoalStore};

use beale_providers::{
    AuthMode, CredentialStore, OpenAiConnection, Provider, ProviderClient, ProviderProgress,
    TextMessage, TextRole, ToolStepRequest, input_messages, provider_error_message,
    provider_error_retryable,
};
#[cfg(feature = "runbooks")]
use beale_runbooks::RunbookStore;
#[cfg(feature = "runbooks")]
use beale_safety::ReviewRequest;
use beale_storage::{
    AutomationOptions, ChildTurnRow, CommentaryRow, HostDatabase, ModelUsageRow,
    ReasoningSummaryRow, SessionChildSummaryRow, SessionRow, ToolCallRow, TurnActivity,
    TurnMetadata, TurnRow,
};
use beale_tools::{
    AgentFiles, definitions, model_preview, page, plugin_call_definition,
    summary as base_tool_summary,
};
use futures_util::stream;
use prost::Message;
use serde_json::{Value, json};

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Weak},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, mpsc, watch};
use uuid::Uuid;

#[cfg(feature = "runbooks")]
struct ActiveRunbookRun {
    db: HostDatabase,
    id: String,
    finished: bool,
}

#[cfg(feature = "runbooks")]
impl ActiveRunbookRun {
    fn finish(&mut self, success: bool, output: &str) -> anyhow::Result<()> {
        self.db.runbook_run_finish(&self.id, success, output)?;
        self.finished = true;
        Ok(())
    }
}

#[cfg(feature = "runbooks")]
impl Drop for ActiveRunbookRun {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.db.runbook_run_interrupt(&self.id);
        }
    }
}

use beale_workspaces::WorkspaceStore;
mod automations;

pub mod features;
pub mod references;

#[cfg(feature = "memories")]
mod memory_worker;

/// Goal Mode state saved for a session; always empty without Goal Mode.
fn saved_goal(db: &HostDatabase, session_id: &str) -> anyhow::Result<Option<GoalRow>> {
    db.goal(session_id)
}

/// Runbook counts and summaries for session detail; empty without Runbooks.
#[cfg(feature = "runbooks")]
fn session_runbook_summary(
    db: &HostDatabase,
    session: &StoredSession,
) -> Result<(u64, u64, Vec<beale_contracts::v1::SessionRunbook>), StatusCode> {
    let (count, active) = db
        .session_runbook_counts(&session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let runbooks = db
        .session_runbooks(&session.workspace_id, &session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .map(|book| beale_contracts::v1::SessionRunbook {
            id: book.id,
            title: book.title,
            status: book.status,
            updated_at_ms: book.updated_at_ms,
            completed_at_ms: book.completed_at_ms,
            current_cell_number: book.current_cell_number,
            current_cell_name: book.current_cell_name,
        })
        .collect();
    Ok((count, active, runbooks))
}

#[cfg(not(feature = "runbooks"))]
fn session_runbook_summary(
    _db: &HostDatabase,
    _session: &StoredSession,
) -> Result<(u64, u64, Vec<beale_contracts::v1::SessionRunbook>), StatusCode> {
    Ok((0, 0, Vec::new()))
}

fn feature_applies(db: &HostDatabase, id: &str, workspace_id: &str) -> Result<bool, StatusCode> {
    features::applies(db, id, workspace_id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(feature = "surfaces")]
fn surface_feature_enabled(db: &HostDatabase, workspace_id: &str) -> Result<bool, StatusCode> {
    feature_applies(db, beale_surfaces::FEATURE_ID, workspace_id)
}

#[cfg(not(feature = "surfaces"))]
fn surface_feature_enabled(_db: &HostDatabase, _workspace_id: &str) -> Result<bool, StatusCode> {
    Ok(false)
}

#[cfg(feature = "memories")]
fn memories_feature_enabled(db: &HostDatabase, workspace_id: &str) -> Result<bool, StatusCode> {
    feature_applies(db, beale_memories::FEATURE_ID, workspace_id)
}

#[cfg(not(feature = "memories"))]
fn memories_feature_enabled(_db: &HostDatabase, _workspace_id: &str) -> Result<bool, StatusCode> {
    Ok(false)
}

#[cfg(feature = "webfetch")]
fn webfetch_feature_enabled(db: &HostDatabase, workspace_id: &str) -> Result<bool, StatusCode> {
    feature_applies(db, beale_webfetch::FEATURE_ID, workspace_id)
}

#[cfg(feature = "webfetch")]
async fn execute_webfetch(
    db: &HostDatabase,
    workspace_id: &str,
    arguments: &Value,
) -> anyhow::Result<beale_tools::ToolOutcome> {
    anyhow::ensure!(
        webfetch_feature_enabled(db, workspace_id)
            .map_err(|_| anyhow::anyhow!("could not read Webfetch availability"))?,
        "Webfetch is disabled or unavailable in this workspace"
    );
    Ok(beale_tools::ToolOutcome {
        output: beale_webfetch::execute(arguments).await?,
        is_error: false,
    })
}

fn tool_summary(
    _state: &SessionState,
    _workspace_id: &str,
    _session_id: &str,
    name: &str,
    arguments: &Value,
) -> String {
    if name == "goal_status" {
        return goal_status_summary(arguments);
    }
    #[cfg(feature = "agent-feedback")]
    if name == beale_agent_feedback::TOOL_NAME {
        return "Record agent feedback".to_owned();
    }
    #[cfg(feature = "swarm")]
    if let Some(summary) = beale_swarm::summary(name) {
        return summary.to_owned();
    }
    #[cfg(feature = "surfaces")]
    if name.starts_with("surface_") {
        return beale_surfaces::summary(&_state.workspaces, _workspace_id, name, arguments);
    }
    #[cfg(feature = "findings")]
    if name.starts_with("findings_") {
        return beale_findings::summary(&_state.db, _workspace_id, name, arguments);
    }
    #[cfg(feature = "memories")]
    if name.starts_with("memory_") {
        return beale_memories::summary(_state.workspaces.root(), _workspace_id, name, arguments);
    }
    #[cfg(feature = "runbooks")]
    if name.starts_with("runbook_") {
        return beale_runbooks::summary(&_state.db, _workspace_id, _session_id, name, arguments);
    }
    #[cfg(feature = "webfetch")]
    if beale_webfetch::is_tool(name) {
        return beale_webfetch::summary(arguments);
    }

    base_tool_summary(name, arguments)
}

fn goal_status_summary(arguments: &Value) -> String {
    match arguments.get("state").and_then(Value::as_str) {
        Some(state @ ("achieved" | "continue" | "waiting_on_external_state")) => {
            format!("Goal status: {state}")
        }
        _ => "Record Goal Mode status".to_owned(),
    }
}

#[cfg(feature = "runbooks")]
fn runbook_feature_enabled(db: &HostDatabase, workspace_id: &str) -> Result<bool, StatusCode> {
    feature_applies(db, beale_runbooks::FEATURE_ID, workspace_id)
}

fn surface_relationship_lines(surfaces: &[WorkspaceSurface]) -> Vec<String> {
    let names: HashMap<_, _> = surfaces
        .iter()
        .map(|surface| {
            (
                surface.id.as_str(),
                surface
                    .definition
                    .as_ref()
                    .and_then(|item| item.locator.as_ref())
                    .map_or("", |locator| locator.value.as_str()),
            )
        })
        .collect();
    surfaces
        .iter()
        .flat_map(|surface| {
            surface.relationships.iter().filter_map(|relationship| {
                names.get(relationship.target_id.as_str()).map(|target| {
                    format!(
                        "{} {} —{}{}→ {} {target}",
                        surface.id,
                        surface
                            .definition
                            .as_ref()
                            .and_then(|item| item.locator.as_ref())
                            .map_or("", |locator| locator.value.as_str()),
                        relationship.label,
                        if relationship.type_id.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", relationship.type_id)
                        },
                        relationship.target_id
                    )
                })
            })
        })
        .collect()
}

fn bounded_context(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let prefix: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn surface_context_line(surface: &WorkspaceSurface) -> String {
    let Some(definition) = &surface.definition else {
        return format!("{} [missing definition]", surface.id);
    };
    let scope = if definition.scope == 1 {
        "in scope"
    } else {
        "out of scope"
    };
    let scope_state = scope_state_name(definition.scope_state);
    let mut line = format!(
        "{} [{scope}; {scope_state}] {}",
        surface.id,
        bounded_context(
            definition
                .locator
                .as_ref()
                .map_or("", |locator| locator.value.as_str()),
            if definition.type_id == "repository" {
                800
            } else {
                200
            }
        )
    );
    line.push_str(&format!(
        "; type {}; name {}",
        definition.type_id,
        bounded_context(&definition.name, 100)
    ));
    if !definition.description.is_empty() {
        line.push_str(&format!(
            "; description {}",
            bounded_context(&definition.description, 500)
        ));
    }
    if !definition.out_of_scope_reason.is_empty() {
        line.push_str(&format!(
            "; exclusion {}",
            bounded_context(&definition.out_of_scope_reason, 200)
        ));
    }
    if !definition.evidence_refs.is_empty() {
        line.push_str(&format!(
            "; {} evidence references",
            definition.evidence_refs.len()
        ));
    }
    line
}

fn surface_review_line(surface: &WorkspaceSurface) -> String {
    let Some(definition) = &surface.definition else {
        return format!("{} [missing definition]", surface.id);
    };
    let locator = definition
        .locator
        .as_ref()
        .map_or("", |item| item.value.as_str());
    let limit = if definition.type_id == "repository" {
        800
    } else {
        200
    };
    format!(
        "{} [{}; {}] {} {}",
        surface.id,
        if definition.scope == 1 {
            "in scope"
        } else {
            "out of scope"
        },
        scope_state_name(definition.scope_state),
        definition.type_id,
        bounded_context(locator, limit)
    )
}

fn review_workspace_context(
    guidance: &str,
    rules: &[String],
    surfaces: &[WorkspaceSurface],
    surfaces_enabled: bool,
) -> String {
    let scope = if surfaces_enabled {
        format!(
            "\nRecorded surface scope: {}\nOut-of-scope and candidate surfaces do not authorize testing. Relationships do not grant scope.",
            surfaces
                .iter()
                .map(surface_review_line)
                .collect::<Vec<_>>()
                .join("; ")
        )
    } else {
        String::new()
    };
    format!("Guidance: {guidance}\nRules: {}{scope}", rules.join("; "))
}

fn scope_state_name(value: i32) -> &'static str {
    match SurfaceScopeState::try_from(value) {
        Ok(SurfaceScopeState::Candidate) => "candidate",
        Ok(SurfaceScopeState::Approved) => "approved",
        _ => "unknown",
    }
}

#[cfg(feature = "runbooks")]
fn runbook_review_context(
    state: &SessionState,
    workspace_id: &str,
    session_id: &str,
) -> Result<String, StatusCode> {
    let details = state.workspaces.details_for_host(workspace_id)?;
    let mut context = review_workspace_context(
        &details.guidance,
        &details.rules,
        &details.surfaces,
        surface_feature_enabled(&state.db, workspace_id)?,
    );
    tool_runtime::append_operator_prompts(state, session_id, None, &mut context)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(context)
}
mod engine;

mod http;

mod finding_heat;
mod quick_chat;
#[cfg(feature = "surfaces")]
mod surface_activity;
mod system_prompt;
mod tool_runtime;
#[cfg(test)]
use engine::goal_signal_for_answer;
use engine::{TurnError, stop_requested, until_stopped};
use http::{authorized, checked_body, response};

const RECENT_TURNS: usize = 64;
const MAX_RECENT_HISTORY_BYTES: usize = 1_048_576;
const MAX_HISTORY_BYTES: usize = 4_194_304;
const TOOL_PAGE_BYTES: usize = 8_000;
/// Entries returned by the session and archive lists: the newest ones.
const MAX_LISTED_SESSIONS: usize = 1_024;
use beale_agent_loop::answers::{INTERRUPTED_ANSWER, REVIEW_UNAVAILABLE_ANSWER, STOPPED_ANSWER};

fn compact_openai_context(input: &[Value]) -> Vec<Value> {
    let start = input
        .iter()
        .rposition(|item| item.get("type").and_then(Value::as_str) == Some("compaction"))
        .unwrap_or(0);
    input[start..].to_vec()
}

fn close_unanswered_openai_calls(input: &mut Vec<Value>) {
    let answered: HashSet<&str> = input
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("function_call_output"))
        .filter_map(|item| item.get("call_id").and_then(Value::as_str))
        .collect();
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    for item in input.iter() {
        if item.get("type").and_then(Value::as_str) != Some("function_call") {
            continue;
        }
        if let Some(id) = item.get("call_id").and_then(Value::as_str)
            && !answered.contains(id)
            && seen.insert(id)
        {
            missing.push(id.to_owned());
        }
    }
    for id in missing {
        input.push(json!({"type":"function_call_output","call_id":id,
            "output":"Tool was not run because the turn ended before this call was processed."}));
    }
}

fn model_tool_preview(
    name: &str,
    id: &str,
    output: &str,
    is_error: bool,
    files: &AgentFiles,
) -> String {
    let preview = model_preview(output, files);
    #[cfg(feature = "findings")]
    let evidence = beale_findings::EVIDENCE_TOOLS.contains(&name);
    #[cfg(not(feature = "findings"))]
    let evidence = {
        let _ = name;
        false
    };
    if !is_error && evidence {
        format!(
            "Finding evidence reference: {{\"kind\":\"tool_call\",\"reference\":\"{id}\"}}\n{preview}"
        )
    } else {
        preview
    }
}

fn usage_update(item: &ModelUsageRow, agent_role: &str) -> SessionStreamEvent {
    let input = item.input_tokens.unwrap_or(0).max(0) as u64;
    let output = item.output_tokens.unwrap_or(0).max(0) as u64;
    let cache_read = item.cache_read_tokens.unwrap_or(0).max(0) as u64;
    SessionStreamEvent {
        kind: SessionStreamKind::UsageUpdated as i32,
        agent_role: agent_role.to_owned(),
        usage_delta: Some(SessionModelUsage {
            provider: item.provider,
            method: item.method,
            model: item.model.clone(),
            role: item.role.clone(),
            usage: Some(SessionTokenUsage {
                input_tokens: input,
                output_tokens: output,
                measured_calls: u64::from(
                    item.input_tokens.is_some() && item.output_tokens.is_some(),
                ),
                total_calls: 1,
                cache_read_tokens: cache_read,
                cache_input_tokens: if item.cache_read_tokens.is_some() {
                    input
                } else {
                    0
                },
                cache_measured_calls: u64::from(item.cache_read_tokens.is_some()),
            }),
        }),
        ..Default::default()
    }
}

fn review_failed(decision: &beale_safety::ReviewDecision) -> bool {
    !decision.approved && !decision.reviewed
}

#[derive(Clone)]
struct SessionState {
    #[cfg(feature = "surfaces")]
    surface_activity: Arc<surface_activity::Activity>,
    #[cfg(feature = "swarm")]
    swarm: Arc<std::sync::OnceLock<swarm::Service>>,
    token: String,
    db: HostDatabase,
    workspaces: WorkspaceStore,
    plugins: PluginRuntime,
    credentials: Arc<CredentialStore>,
    provider: Arc<ProviderClient>,
    session_locks: Arc<Mutex<HashMap<String, Weak<Mutex<()>>>>>,
    mutation_locks: Arc<Mutex<HashMap<String, Weak<Mutex<()>>>>>,

    turn_stops: Arc<Mutex<HashMap<Uuid, watch::Sender<bool>>>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredSession {
    id: String,
    workspace_id: String,
    title: String,
    agent_name: String,
    created_at_ms: u128,
    last_message_at_ms: u64,
}

struct StoredTurn {
    number: i64,
    provider: i32,
    method: i32,
    model: String,
    prompt: String,
    answer: String,
    duration_ms: u64,
    internal_prompt: bool,
    agent_role: String,
}

pub fn router(token: String, workspaces: WorkspaceStore) -> anyhow::Result<Router> {
    let db = HostDatabase::open(workspaces.root())?;
    let plugins = PluginRuntime::new(db, workspaces.root().to_path_buf())?;
    router_with_runtime(token, workspaces, plugins)
}

pub fn router_with_runtime(
    token: String,
    workspaces: WorkspaceStore,
    plugins: PluginRuntime,
) -> anyhow::Result<Router> {
    Ok(SessionRuntime::new(token, workspaces, plugins)?.router())
}

/// One host-owned session service shared by HTTP requests and maintenance.
/// Retained execution handles must outlive individual requests and remain
/// accessible to the scheduler after the originating request has finished.
pub struct SessionRuntime {
    state: SessionState,
    runner: runner::Proxy,
    #[cfg(feature = "swarm")]
    compute_router: Router,
    #[cfg(feature = "swarm")]
    memory_host: swarm::host::Host,
}

impl SessionRuntime {
    pub fn new(
        token: String,
        workspaces: WorkspaceStore,
        plugins: PluginRuntime,
    ) -> anyhow::Result<Self> {
        let state = build_state_with_runtime(token, workspaces, plugins)?;
        Self::from_state(
            state,
            #[cfg(feature = "swarm")]
            beale_swarm::flow::Registry::default(),
        )
    }

    #[cfg(feature = "swarm")]
    pub fn with_swarm_flows(
        token: String,
        workspaces: WorkspaceStore,
        plugins: PluginRuntime,
        flows: beale_swarm::flow::Registry,
    ) -> anyhow::Result<Self> {
        Self::from_state(build_state_with_runtime(token, workspaces, plugins)?, flows)
    }

    fn from_state(
        state: SessionState,
        #[cfg(feature = "swarm")] flows: beale_swarm::flow::Registry,
    ) -> anyhow::Result<Self> {
        let runner = runner::Proxy::new(
            state.db.clone(),
            Arc::new(runner::HostBackend(state.clone())),
        )?;
        #[cfg(feature = "surfaces")]
        state.surface_activity.attach(runner.journal().clone())?;
        #[cfg(feature = "swarm")]
        let hosts = swarm::native_hosts(state.db.clone(), state.workspaces.root().to_path_buf())?;
        #[cfg(feature = "swarm")]
        let compute_router = swarm::compute_router(&hosts, state.token.clone());
        #[cfg(feature = "swarm")]
        let memory_host = hosts.local.clone();
        #[cfg(feature = "swarm")]
        state
            .swarm
            .set(swarm::Service::new(
                state.db.clone(),
                runner.journal().clone(),
                flows,
                Arc::new(hosts),
            )?)
            .map_err(|_| anyhow::anyhow!("Swarm service already initialized"))?;
        #[cfg(feature = "swarm")]
        state
            .swarm
            .get()
            .ok_or_else(|| anyhow::anyhow!("Swarm service unavailable"))?
            .attach_host_executor(runner.clone())?;
        Ok(Self {
            state,
            runner,
            #[cfg(feature = "swarm")]
            compute_router,
            #[cfg(feature = "swarm")]
            memory_host,
        })
    }

    pub fn router(&self) -> Router {
        let router = session_router(self.state.clone()).merge(self.runner.router());
        #[cfg(feature = "swarm")]
        let router = router.merge(self.compute_router.clone());
        router
    }

    pub fn runner_proxy(&self) -> &runner::Proxy {
        &self.runner
    }

    #[cfg(feature = "swarm")]
    pub fn swarm(&self) -> anyhow::Result<&swarm::Service> {
        self.state
            .swarm
            .get()
            .ok_or_else(|| anyhow::anyhow!("Swarm service unavailable"))
    }

    #[cfg(feature = "swarm")]
    pub fn start_swarm_scheduler(&self) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        let service = self.swarm()?.clone();
        let state = self.state.clone();
        let memory_host = self.memory_host.clone();
        Ok(tokio::spawn(async move {
            let scheduling = async {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
                loop {
                    tick.tick().await;
                    if let Err(error) = service.tick_manual(Some(&state)).await {
                        beale_host_log::error!("Swarm reconciliation failed: {error:#}");
                    }
                }
            };
            let polling = async {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    tick.tick().await;
                    if let Err(error) = memory_host.poll_memory().await {
                        beale_host_log::error!("Swarm memory polling failed: {error:#}");
                    }
                }
            };
            let artifact_cleanup = async {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut after = None;
                loop {
                    tick.tick().await;
                    match service.cleanup_artifacts(after.clone()).await {
                        Ok(batch) => {
                            after = batch.next;
                            if batch.failures > 0 {
                                beale_host_log::error!(
                                    "Swarm artifact cleanup deferred {} transfers; retained data will be retried.",
                                    batch.failures
                                );
                            }
                        }
                        Err(error) => {
                            beale_host_log::error!("Swarm artifact cleanup failed: {error:#}")
                        }
                    }
                }
            };
            tokio::select! {_=scheduling=>{},_=polling=>{},_=artifact_cleanup=>{}}
        }))
    }

    pub fn start_recovery_worker(&self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(recovery::maintain(self.state.clone()))
    }

    pub fn start_automation_scheduler(&self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(automations::run_worker(self.state.clone()))
    }
}

fn session_router(state: SessionState) -> Router {
    let router = Router::new()
        .route(SESSIONS_PATH, get(list))
        .route(SESSION_DETAIL_PATH, get(details))
        .route(SESSION_METRICS_PATH, get(metrics::get))
        .route(SESSION_SWARM_LIMIT_PATH, post(update_swarm_limit))
        .route(
            beale_contracts::SESSION_RECOVERY_PATH,
            get(recovery::lookup),
        )
        .route(SESSION_ARCHIVE_PATH, post(archive))
        .route(
            beale_contracts::SESSION_TURN_RECOVERY_PATH,
            get(recovery::lookup_turn),
        )
        .route(
            beale_contracts::SESSION_RECOVERY_ACKNOWLEDGE_PATH,
            post(recovery::acknowledge),
        )
        .route(SESSION_RESTORE_PATH, post(restore))
        .route(ARCHIVE_PATH, get(list_archive))
        .route(SESSION_TOOL_DETAIL_PATH, get(tool_details))
        .route(SESSION_SUBAGENT_DETAIL_PATH, get(subagent_details))
        .route(SESSION_TURNS_PATH, post(submit_turn))
        .route(AUTOMATIONS_PATH, get(automations::list))
        .route(AUTOMATIONS_CANCEL_PATH, post(automations::cancel))
        .route(SESSION_TURN_STREAM_PATH, post(stream_turn))
        .route(SESSION_TURN_STOP_PATH, post(stop_turn))
        .route(QUICK_CHAT_TURNS_PATH, post(quick_chat::turn))
        .route(
            beale_contracts::compute::DOCKERFILE_DRAFT_PATH,
            post(dockerfile_draft::draft),
        )
        .route(
            beale_contracts::compute::DOCKERFILE_DRAFT_STREAM_PATH,
            post(dockerfile_draft::stream),
        )
        .route(
            beale_contracts::compute::DOCKERFILE_REPAIR_PATH,
            post(dockerfile_draft::repair),
        )
        .route(QUICK_CHAT_DETAIL_PATH, get(quick_chat::details));
    #[cfg(feature = "surfaces")]
    let router = router.route(
        beale_contracts::WORKSPACE_SURFACE_ACTIVITY_PATH,
        get(surface_activity::snapshot),
    );
    #[cfg(feature = "runbooks")]
    let router = router.route(runbooks::CELL_RUN_PATH, post(run_runbook_cell));

    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::SESSION_TURN_SETTLE_PATH,
        post(settle_stopped_turn),
    );
    #[cfg(feature = "swarm")]
    let router = router
        .route(
            beale_contracts::swarm::objects::PATH,
            post(object_counts::get).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            beale_contracts::swarm::artifacts::client::LIST_PATH,
            post(swarm::task_artifacts::list).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            beale_contracts::swarm::artifacts::client::MANIFEST_PATH,
            post(swarm::task_artifacts::manifest).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            beale_contracts::swarm::artifacts::client::READ_PATH,
            post(swarm::task_artifacts::read).layer(DefaultBodyLimit::max(4096)),
        );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::PATH,
        post(swarm::task_http::query).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );

    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::sidebar::PATH,
        post(swarm::task_http::sidebar).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::execution::PATH,
        post(swarm::task_http::execution).layer(DefaultBodyLimit::max(4096)),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::operator::SUBMIT_PATH,
        post(swarm::task_http::submit).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::operator::MAX_BYTES,
        )),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::compute::PATH,
        post(swarm::task_http::change_compute).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::cancel::PATH,
        post(swarm::task_http::cancel).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::abandon::PATH,
        post(swarm::task_http::abandon).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );
    #[cfg(feature = "swarm")]
    let router = router.route(
        beale_contracts::swarm::tasks::client::requeue::PATH,
        post(swarm::task_http::requeue).layer(DefaultBodyLimit::max(
            beale_contracts::swarm::tasks::client::MAX_REQUEST_BYTES,
        )),
    );
    let router = router.layer(DefaultBodyLimit::max(20_000));

    router.with_state(state)
}

#[cfg(test)]
fn build_state(token: String, workspaces: WorkspaceStore) -> anyhow::Result<SessionState> {
    let db = HostDatabase::open(workspaces.root())?;
    let plugins = PluginRuntime::new(db, workspaces.root().to_path_buf())?;
    build_state_with_runtime(token, workspaces, plugins)
}

fn build_state_with_runtime(
    token: String,
    workspaces: WorkspaceStore,
    plugins: PluginRuntime,
) -> anyhow::Result<SessionState> {
    let db = HostDatabase::open(workspaces.root())?;
    features::migrate(&db)?;
    recovery::migrate(&db)?;
    time_limit::migrate(&db)?;
    swarm_limit::migrate(&db)?;
    system_prompt::ensure_file(workspaces.root())?;
    let credentials = Arc::new(CredentialStore::at(workspaces.root().to_path_buf()));
    sweep_agent_files_once();
    Ok(SessionState {
        #[cfg(feature = "surfaces")]
        surface_activity: Arc::new(surface_activity::Activity::default()),
        #[cfg(feature = "swarm")]
        swarm: Arc::new(std::sync::OnceLock::new()),
        token,
        db,
        workspaces,
        plugins,
        credentials,
        provider: Arc::new(ProviderClient::new()?),
        session_locks: Arc::new(Mutex::new(HashMap::new())),
        mutation_locks: Arc::new(Mutex::new(HashMap::new())),

        turn_stops: Arc::new(Mutex::new(HashMap::new())),
    })
}

/// Removes idle session agent-file trees once per process, off the startup
/// path. Saved contexts of recent sessions keep their files.
fn sweep_agent_files_once() {
    static SWEEP: std::sync::Once = std::sync::Once::new();
    SWEEP.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("beale-agent-files-sweep".to_owned())
            .spawn(|| {
                let removed = AgentFiles::sweep();
                if removed > 0 {
                    beale_host_log::info!("Removed {removed} idle agent file directories.");
                }
            });
        if spawned.is_err() {
            beale_host_log::error!("Agent file cleanup could not start.");
        }
    });
}

#[cfg(feature = "memories")]
pub fn start_memory_worker(
    workspaces: WorkspaceStore,
    plugins: PluginRuntime,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    let state = build_state_with_runtime(String::new(), workspaces, plugins)?;
    Ok(tokio::spawn(memory_worker::run(state)))
}

fn parse_id(value: &str) -> Result<Uuid, StatusCode> {
    let id = Uuid::parse_str(value).map_err(|_| StatusCode::BAD_REQUEST)?;
    if id.to_string() != value {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(id)
}

async fn session_lock(state: &SessionState, id: &str) -> Arc<Mutex<()>> {
    let mut locks = state.session_locks.lock().await;
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(id).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(id.to_owned(), Arc::downgrade(&lock));
    lock
}

async fn mutation_lock(state: &SessionState, id: &str) -> Arc<Mutex<()>> {
    let mut locks = state.mutation_locks.lock().await;
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(id).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(id.to_owned(), Arc::downgrade(&lock));
    lock
}

async fn register_session_lock(state: &SessionState, id: &str, lock: &Arc<Mutex<()>>) {
    state
        .session_locks
        .lock()
        .await
        .insert(id.to_owned(), Arc::downgrade(lock));
}

fn load_persisted(
    db: &HostDatabase,
    id: Uuid,
) -> Result<(StoredSession, Vec<StoredTurn>), StatusCode> {
    let item = db
        .session(&id.to_string())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let rows = item.turns;
    if rows.is_empty()
        || rows.len() > RECENT_TURNS
        || item.session.created_at_ms < 0
        || item.session.last_message_at_ms < 0
    {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let first_number = rows.first().map_or(1, |turn| turn.number);
    if first_number <= 0 {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let mut turns = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let expected = first_number
                .checked_add(i64::try_from(index).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?)
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            if row.duration_ms < 0 || row.number < expected {
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            let agent_role = db
                .session_turn_role(&id.to_string(), row.number)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .unwrap_or_else(|| "main".into());
            Ok(StoredTurn {
                number: row.number,
                provider: row.provider,
                method: row.method,
                model: row.model,
                prompt: row.prompt,
                answer: row.answer,
                duration_ms: row.duration_ms as u64,
                internal_prompt: row.internal_prompt,
                agent_role,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if item.session.workspace_id != quick_chat::WORKSPACE_ID {
        trim_recent_turns(&mut turns);
    }
    Ok((
        StoredSession {
            id: item.session.id,
            workspace_id: item.session.workspace_id,
            title: item.session.title,
            agent_name: item.session.agent_name,
            created_at_ms: item.session.created_at_ms as u128,
            last_message_at_ms: item.session.last_message_at_ms as u64,
        },
        turns,
    ))
}

fn trim_recent_turns(turns: &mut Vec<StoredTurn>) {
    let mut bytes = turns.iter().fold(0_usize, |total, turn| {
        total
            .saturating_add(turn.prompt.len())
            .saturating_add(turn.answer.len())
    });
    while turns.len() > 1 && bytes > MAX_RECENT_HISTORY_BYTES {
        let removed = turns.remove(0);
        bytes = bytes.saturating_sub(removed.prompt.len() + removed.answer.len());
    }
}

fn creation_counts(
    db: &HostDatabase,
    session_ids: &[String],
) -> Result<HashMap<String, (u32, u32)>, StatusCode> {
    if session_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids = serde_json::to_string(session_ids).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.with_connection(|connection| {
        let mut query = connection.prepare(
            "SELECT session_id,
                SUM(CASE WHEN name IN ('findings_create', 'research_findings_create') THEN 1 ELSE 0 END),
                SUM(CASE WHEN name='surface_add' THEN 1
                         WHEN name='surface_save' AND json_valid(arguments)
                         THEN CASE WHEN json_extract(arguments,'$.operation')='create' THEN 1 ELSE 0 END
                         ELSE 0 END)
             FROM session_tool_calls
             WHERE is_error=0 AND session_id IN (SELECT value FROM json_each(?1))
               AND name IN ('findings_create','research_findings_create','surface_add','surface_save')
             GROUP BY session_id",
        )?;
        let rows = query.query_map([ids], |row| {
            let findings: i64 = row.get(1)?;
            let surfaces: i64 = row.get(2)?;
            Ok((
                row.get::<_, String>(0)?,
                (
                    u32::try_from(findings).unwrap_or(u32::MAX),
                    u32::try_from(surfaces).unwrap_or(u32::MAX),
                ),
            ))
        })?;
        Ok(rows.collect::<beale_storage::rusqlite::Result<HashMap<_, _>>>()?)
    })
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn summary(db: &HostDatabase, session: &StoredSession) -> Result<SessionSummary, StatusCode> {
    let (finding_creations, surface_creations) =
        creation_counts(db, std::slice::from_ref(&session.id))?
            .remove(&session.id)
            .unwrap_or_default();
    Ok(SessionSummary {
        id: session.id.clone(),
        workspace_id: session.workspace_id.clone(),
        title: session.title.clone(),
        last_message_at_ms: session.last_message_at_ms,
        agent_name: session.agent_name.clone(),
        finding_creations,
        surface_creations,
    })
}

fn subagent_summary(row: &SessionChildSummaryRow) -> Result<SessionSubagentSummary, StatusCode> {
    Ok(SessionSubagentSummary {
        id: row.agent_id.clone(),
        parent_role: row.parent_role.clone(),
        role: row.role.clone(),
        task: row.task.chars().take(256).collect(),
        status: row.status.clone(),
        completed_at_ms: u64::try_from(row.completed_at_ms)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    })
}

fn detail(
    db: &HostDatabase,
    session: &StoredSession,
    turns: &[StoredTurn],
) -> Result<SessionDetail, StatusCode> {
    if turns.is_empty() {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let first_turn = turns[0].number;
    let mut tools = db
        .tool_summaries_since(&session.id, first_turn)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let reasoning = db
        .reasoning_summaries_since(&session.id, first_turn)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let commentary = db
        .commentary_since(&session.id, first_turn)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if tools.len() > SESSION_DETAIL_MAX_TOOL_SUMMARIES {
        let keep_from = tools.len() - SESSION_DETAIL_MAX_TOOL_SUMMARIES;
        tools.drain(..keep_from);
    }
    let mut messages = Vec::with_capacity(turns.len() * 2);
    let mut total = 0_usize;
    for turn in turns {
        total = total.saturating_add(turn.prompt.len() + turn.answer.len());
        if total > MAX_HISTORY_BYTES {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        if !turn.internal_prompt {
            messages.push(SessionMessage {
                role: SessionRole::User as i32,
                text: turn.prompt.clone(),
                tools: Vec::new(),
                reasoning_summaries: Vec::new(),
                duration_ms: 0,
                commentary: Vec::new(),
                agent_role: turn.agent_role.clone(),
            });
        }
        let turn_number = turn.number;
        let turn_tools: Vec<_> = tools
            .iter()
            .filter(|tool| tool.turn_number == turn_number)
            .collect();
        let first_visible_tool = turn_tools.first().map_or(0, |tool| tool.ordinal);
        #[allow(unused_mut)]
        let mut turn_commentary = commentary
            .iter()
            .filter(|item| item.turn_number == turn_number)
            .map(|item| {
                if item.after_tool_count < 0 {
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                Ok(SessionCommentary {
                    text: item.text.clone(),
                    after_tool_count: item
                        .after_tool_count
                        .saturating_sub(first_visible_tool)
                        .min(turn_tools.len() as i64) as u32,
                    agent_role: item.agent_role.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        messages.push(SessionMessage {
            role: SessionRole::Assistant as i32,
            text: turn.answer.clone(),
            tools: turn_tools
                .iter()
                .map(|tool| SessionToolSummary {
                    id: tool.id.clone(),
                    name: tool.name.clone(),
                    summary: tool.summary.clone(),
                    is_error: tool.is_error,
                    agent_role: tool.agent_role.clone(),
                })
                .collect(),
            reasoning_summaries: reasoning
                .iter()
                .filter(|item| item.turn_number == turn_number)
                .map(|item| {
                    if item.after_tool_count < 0 {
                        return Err(StatusCode::INTERNAL_SERVER_ERROR);
                    }
                    Ok(SessionReasoningSummary {
                        text: item.text.clone(),
                        after_tool_count: item
                            .after_tool_count
                            .saturating_sub(first_visible_tool)
                            .min(turn_tools.len() as i64)
                            as u32,
                        agent_role: item.agent_role.clone(),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            duration_ms: turn.duration_ms,
            commentary: turn_commentary,
            agent_role: turn.agent_role.clone(),
        });
    }
    let latest = turns.last().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let goal = saved_goal(db, &session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map(|goal| {
            let turns_used =
                u64::try_from(goal.turns_used).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let max_turns =
                u64::try_from(goal.max_turns).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let max_duration_minutes = u64::try_from(goal.max_duration_minutes)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let active_ms =
                u64::try_from(goal.active_ms).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if turns_used == 0
                || goal.objective.trim().is_empty()
                || goal.objective.len() > 16_384
                || !matches!(
                    GoalStatus::try_from(goal.status),
                    Ok(GoalStatus::Active
                        | GoalStatus::Complete
                        | GoalStatus::Waiting
                        | GoalStatus::Paused)
                )
                || (goal.status == GoalStatus::Waiting as i32) == goal.required_state.is_empty()
            {
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            Ok(SessionGoal {
                objective: goal.objective,
                status: goal.status,
                turns_used,
                required_state: goal.required_state,
                max_turns,
                max_duration_minutes,
                active_ms,
            })
        })
        .transpose()?;
    let usage = db
        .session_usage_totals(&session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let usage_snapshots = db
        .session_usage_snapshots(&session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let count = |value| u64::try_from(value).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    let scoped_usage =
        |totals: beale_storage::SessionUsageTotals| -> Result<SessionTokenUsage, StatusCode> {
            Ok(SessionTokenUsage {
                input_tokens: count(totals.input_tokens)?,
                output_tokens: count(totals.output_tokens)?,
                measured_calls: count(totals.measured_calls)?,
                total_calls: count(totals.total_calls)?,
                cache_read_tokens: count(totals.cache_read_tokens)?,
                cache_input_tokens: count(totals.cache_input_tokens)?,
                cache_measured_calls: count(totals.cache_measured_calls)?,
            })
        };
    let model_usage = db
        .session_model_totals(&session.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .map(|row| {
            Ok(beale_contracts::v1::SessionModelUsage {
                provider: row.provider,
                method: row.method,
                model: row.model,
                role: row.role,
                usage: Some(SessionTokenUsage {
                    input_tokens: count(row.totals.input_tokens)?,
                    output_tokens: count(row.totals.output_tokens)?,
                    measured_calls: count(row.totals.measured_calls)?,
                    total_calls: count(row.totals.total_calls)?,
                    cache_read_tokens: count(row.totals.cache_read_tokens)?,
                    cache_input_tokens: count(row.totals.cache_input_tokens)?,
                    cache_measured_calls: count(row.totals.cache_measured_calls)?,
                }),
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()?;
    let (runbook_count, active_runbook_count, runbooks) = session_runbook_summary(db, session)?;
    #[allow(unused_mut)]
    let mut result = SessionDetail {
        swarm_max_agents: swarm_limit::get(db, &session.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        finding_score: finding_heat::score(db, &session.workspace_id, &session.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        compute: Some(
            db.session_compute(&session.id)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .into(),
        ),
        committed_turn_number: u64::try_from(latest.number)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        scoped_review_rules: Vec::new(),
        agent_metrics: Vec::new(),
        subagents: db
            .session_children(&session.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .iter()
            .map(subagent_summary)
            .collect::<Result<Vec<_>, _>>()?,
        model_usage,
        summary: Some(summary(db, session)?),
        messages,
        provider: latest.provider,
        method: latest.method,
        model: latest.model.clone(),
        goal,
        first_turn_number: u64::try_from(first_turn)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        total_duration_ms: db
            .session_total_duration_ms(&session.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        has_campaign_activity: db
            .session_has_campaign_activity(&session.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        token_usage: Some(SessionTokenUsage {
            input_tokens: count(usage.input_tokens)?,
            output_tokens: count(usage.output_tokens)?,
            measured_calls: count(usage.measured_calls)?,
            total_calls: count(usage.total_calls)?,
            cache_read_tokens: count(usage.cache_read_tokens)?,
            cache_input_tokens: count(usage.cache_input_tokens)?,
            cache_measured_calls: count(usage.cache_measured_calls)?,
        }),
        usage_snapshots: usage_snapshots
            .into_iter()
            .map(|snapshot| {
                Ok(SessionUsageSnapshot {
                    main_usage: Some(scoped_usage(snapshot.main_totals)?),
                    subagent_usage: Some(scoped_usage(snapshot.subagent_totals)?),
                    work_duration_ms: snapshot.work_duration_ms,
                    input_tokens: count(snapshot.totals.input_tokens)?,
                    output_tokens: count(snapshot.totals.output_tokens)?,
                    cache_read_tokens: count(snapshot.totals.cache_read_tokens)?,
                    cache_input_tokens: count(snapshot.totals.cache_input_tokens)?,
                    measured_calls: count(snapshot.totals.measured_calls)?,
                    total_calls: count(snapshot.totals.total_calls)?,
                    cache_measured_calls: count(snapshot.totals.cache_measured_calls)?,
                })
            })
            .collect::<Result<_, StatusCode>>()?,
        runbook_count,
        active_runbook_count,
        runbooks,
    };

    Ok(result)
}

fn title(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or("").trim();
    let title: String = line.chars().take(72).collect();
    if title.is_empty() {
        "New Session".to_owned()
    } else {
        title
    }
}

async fn list(
    State(state): State<SessionState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let rows = state
        .db
        .listed_sessions(quick_chat::WORKSPACE_ID, MAX_LISTED_SESSIONS)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut counts = creation_counts(
        &state.db,
        &rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
    )?;
    let mut sessions = Vec::with_capacity(rows.len());
    for row in rows {
        let (finding_creations, surface_creations) = counts.remove(&row.id).unwrap_or_default();
        sessions.push(SessionSummary {
            id: row.id,
            workspace_id: row.workspace_id,
            title: row.title,
            last_message_at_ms: u64::try_from(row.last_message_at_ms)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_name: row.agent_name,
            finding_creations,
            surface_creations,
        });
    }
    recovery::pending_summaries(&state, &mut sessions)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sessions.sort_by_key(|s| std::cmp::Reverse(s.last_message_at_ms));
    sessions.truncate(MAX_LISTED_SESSIONS);
    Ok(response(ListSessionsResponse { sessions }))
}

async fn archive(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?.to_string();
    let lock = session_lock(&state, &id).await;
    let _guard = lock.try_lock().map_err(|_| StatusCode::CONFLICT)?;
    let session = state
        .db
        .session(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !state.workspaces.contains(&session.session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .as_millis();
    let now = i64::try_from(now).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !state
        .db
        .archive_session(&id, now)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    // Model-readable turn files leave with the session. The session lock is
    // still held, so no turn can add files while the tree is removed.
    let files_id = id.clone();
    match tokio::task::spawn_blocking(move || AgentFiles::remove_session(&files_id)).await {
        Ok(Ok(())) => {}
        _ => beale_host_log::error!("archived session agent files could not be removed"),
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_archive(
    State(state): State<SessionState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // The most recently archived entries in registered workspaces (and Quick
    // Chats), filtered in one query before the page bound.
    let rows = state
        .db
        .listed_archive_items(MAX_LISTED_SESSIONS)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        if row.turn_count <= 0 {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        entries.push(ArchiveEntry {
            id: row.id,
            workspace_id: row.workspace_id,
            title: row.title,
            model: row.model,
            turn_count: u64::try_from(row.turn_count)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            created_at_ms: u64::try_from(row.created_at_ms)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            archived_at_ms: u64::try_from(row.archived_at_ms)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            quick_chat: row.quick_chat,
            last_message_at_ms: u64::try_from(row.last_message_at_ms)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(response(ListArchiveResponse { entries }))
}

async fn restore(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?.to_string();
    let lock = session_lock(&state, &id).await;
    let _guard = lock.try_lock().map_err(|_| StatusCode::CONFLICT)?;
    let session = state
        .db
        .session(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !state.workspaces.contains(&session.session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    if !state
        .db
        .restore_session(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn details(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?;

    let snapshot = state
        .db
        .read_snapshot()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (session, turns) = load_persisted(&snapshot, id)?;
    if !state.workspaces.contains(&session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(response(detail(&snapshot, &session, &turns)?))
}

async fn update_swarm_limit(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?.to_string();
    let request: UpdateSessionSwarmLimitRequest = checked_body(&headers, &body)?;
    swarm_limit::validate(request.max_agents).map_err(|_| StatusCode::BAD_REQUEST)?;
    let session = state
        .db
        .session(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !state.workspaces.contains(&session.session.workspace_id)?
        || state
            .db
            .session_archived(&id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    swarm_limit::set(&state.db, &id, request.max_agents)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(response(request))
}

async fn subagent_details(
    State(state): State<SessionState>,
    RoutePath((id, agent_id)): RoutePath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?;
    let agent_id = parse_id(&agent_id)?;
    let (session, _) = load_persisted(&state.db, id)?;
    if !state.workspaces.contains(&session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    let child = state
        .db
        .session_child(&session.id, &agent_id.to_string())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let values: Vec<Value> = serde_json::from_str(&child.turn.messages_json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut items = Vec::new();
    let mut has_reasoning = false;
    for value in values {
        let kind = value
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "assistant" | "reasoning" => {
                has_reasoning |= kind == "reasoning";
                if let Some(text) = value.get("text").and_then(Value::as_str) {
                    items.push(SessionSubagentItem {
                        kind: if kind == "assistant" {
                            "message"
                        } else {
                            "reasoning"
                        }
                        .to_owned(),
                        text: text.to_owned(),
                        tool: None,
                    });
                }
            }
            "tool" => {
                if let Some(id) = value.get("tool_call_id").and_then(Value::as_str)
                    && let Some(tool) = state
                        .db
                        .tool_call(&session.id, id)
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                {
                    items.push(SessionSubagentItem {
                        kind: "tool".to_owned(),
                        text: String::new(),
                        tool: Some(SessionToolSummary {
                            id: tool.id,
                            name: tool.name,
                            summary: tool.summary,
                            is_error: tool.is_error,
                            agent_role: child.parent_role.clone(),
                        }),
                    });
                }
            }
            _ => {}
        }
    }
    if !has_reasoning {
        let older: Vec<String> = serde_json::from_str(&child.turn.reasoning_json)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        for text in older {
            items.push(SessionSubagentItem {
                kind: "reasoning".to_owned(),
                text,
                tool: None,
            });
        }
    }
    let total_items = items.len();
    let offset = query.get("offset").map_or(Ok(0usize), |value| {
        value.parse::<usize>().map_err(|_| StatusCode::BAD_REQUEST)
    })?;
    if offset > total_items {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut page = Vec::new();
    let mut page_bytes = 0;
    for item in items.into_iter().skip(offset) {
        let size = item.encoded_len();
        if page.len() >= 64 || (!page.is_empty() && page_bytes + size > 500_000) {
            break;
        }
        page_bytes += size;
        page.push(item);
    }
    let next_offset = offset + page.len();
    Ok(response(SessionSubagentDetail {
        summary: Some(subagent_summary(&SessionChildSummaryRow::from(&child))?),
        items: page,
        result: if next_offset == total_items {
            child.turn.result.chars().take(16_000).collect()
        } else {
            String::new()
        },
        offset: offset as u64,
        next_offset: next_offset as u64,
        total_items: total_items as u64,
        task: child.turn.task,
    }))
}

#[cfg(feature = "runbooks")]
async fn run_runbook_cell(
    State(state): State<SessionState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CellRunResponse>, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some("application/json")
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let request: CellRunRequest =
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if request.cell_id.is_empty() || request.cell_id.len() > 128 || request.expected_revision == 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let session_id = parse_id(&request.session_id)?.to_string();
    let lock = session_lock(&state, &session_id).await;
    let _guard = lock.try_lock().map_err(|_| StatusCode::CONFLICT)?;
    let (session, turns) = load_persisted(&state.db, parse_id(&session_id)?)?;
    if session.workspace_id != request.workspace_id
        || !state.workspaces.contains(&request.workspace_id)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    if !runbook_feature_enabled(&state.db, &request.workspace_id)? {
        return Err(StatusCode::FORBIDDEN);
    }
    let document = state
        .db
        .runbook_get(&request.workspace_id, &request.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if document.revision != request.expected_revision {
        return Err(StatusCode::CONFLICT);
    }
    let (index, language, source) = document
        .cells
        .iter()
        .enumerate()
        .find_map(|(index, cell)| match cell {
            beale_contracts::runbooks::Cell::Code {
                id,
                language,
                source,
                ..
            } if id == &request.cell_id => Some((index, language, source)),
            _ => None,
        })
        .ok_or(StatusCode::BAD_REQUEST)?;
    let latest = turns.last().ok_or(StatusCode::CONFLICT)?;
    let provider = match ProviderId::try_from(latest.provider) {
        Ok(ProviderId::Openai) => Provider::OpenAi,
        Ok(ProviderId::Xai) => Provider::Xai,
        Ok(ProviderId::Anthropic) => Provider::Anthropic,
        Ok(ProviderId::Zai) => Provider::Zai,
        Ok(ProviderId::Openrouter) => Provider::OpenRouter,
        Ok(ProviderId::Custom) => Provider::Custom,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let mode = match AuthMethod::try_from(latest.method) {
        Ok(AuthMethod::Subscription) => AuthMode::Subscription,
        Ok(AuthMethod::ApiKey) => AuthMode::ApiKey,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let review_context = runbook_review_context(&state, &request.workspace_id, &session_id)?;
    let review_args = serde_json::json!({"command":format!("# {language} runbook cell\n{source}")});
    let decision = beale_safety::review(
        &state.db,
        &state.provider,
        &state.credentials,
        ReviewRequest {
            provider,
            mode,
            model: &latest.model,
            name: beale_tools::COMMAND_TOOL_NAME,
            arguments: &review_args,
            workspace_context: &review_context,
        },
    )
    .await;
    if !decision.approved {
        return Err(StatusCode::FORBIDDEN);
    }
    let workspace = state.workspaces.directory(&request.workspace_id)?;
    let run = state
        .db
        .runbook_run_start(
            &request.workspace_id,
            &session_id,
            &request.id,
            document.revision,
        )
        .map_err(|_| StatusCode::CONFLICT)?;
    let mut active = ActiveRunbookRun {
        db: state.db.clone(),
        id: run.id.clone(),
        finished: false,
    };
    state
        .db
        .runbook_run_cell(
            &run.id,
            u32::try_from(index + 1).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            document.cells[index].name(),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result = beale_runbooks::run_selected_cell(&document, &request.cell_id, &workspace).await;
    let (success, output, exit_code, stdout, stderr) = match result {
        Ok(output) => (
            output.success,
            output.output,
            output.exit_code,
            output.stdout,
            output.stderr,
        ),
        Err(error) => {
            let error = format!("Runbook execution error: {error}");
            (false, error.clone(), None, String::new(), error)
        }
    };
    let redactor = tool_runtime::host_redactor(&state);
    let (output, stdout, stderr) = (
        redactor.redact(&output).into_owned(),
        redactor.redact(&stdout).into_owned(),
        redactor.redact(&stderr).into_owned(),
    );
    state
        .db
        .runbook_run_cell_result(
            &run.id,
            &request.cell_id,
            success,
            exit_code,
            &stdout,
            &stderr,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    active
        .finish(success, &output)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(CellRunResponse {
        run_id: run.id,
        status: if success { "completed" } else { "failed" }.to_owned(),
    }))
}

async fn tool_details(
    State(state): State<SessionState>,
    RoutePath((id, tool_id)): RoutePath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?;
    let tool_id = parse_id(&tool_id)?;
    let offset = query.get("offset").map_or(Ok(0usize), |value| {
        value.parse::<usize>().map_err(|_| StatusCode::BAD_REQUEST)
    })?;
    let (session, _) = load_persisted(&state.db, id)?;
    if !state.workspaces.contains(&session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    let row = state
        .db
        .tool_call(&session.id, &tool_id.to_string())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let (output, next) =
        page(&row.output, offset, TOOL_PAGE_BYTES).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(response(SessionToolDetailPage {
        id: row.id,
        name: row.name,
        arguments: row.arguments,
        output,
        offset: offset as u64,
        next_offset: next as u64,
        total_bytes: row.output.len() as u64,
        is_error: row.is_error,
    }))
}

async fn submit_turn(
    State(state): State<SessionState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: SubmitSessionTurnRequest = checked_body(&headers, &body)?;
    let id = headers
        .get(SESSION_TURN_ID_HEADER)
        .map(|v| {
            v.to_str()
                .map_err(|_| StatusCode::BAD_REQUEST)
                .and_then(parse_id)
        })
        .transpose()?
        .unwrap_or_else(Uuid::new_v4);
    let recovery = recovery::Recovery::admit(&state.db, &id.to_string(), &request)
        .map_err(recovery::admission_status)?;
    recovery::start(&state, recovery.clone())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut cursor = 0;
    loop {
        let (events, done) = recovery
            .events(cursor)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        for event in events {
            cursor += 1;
            if event.kind == SessionStreamKind::Completed as i32 {
                return Ok(response(
                    event.detail.ok_or(StatusCode::INTERNAL_SERVER_ERROR)?,
                ));
            }
            if event.kind == SessionStreamKind::Failed as i32 {
                let status: u16 = state
                    .db
                    .with_connection(|db| {
                        Ok(db.query_row(
                            "SELECT error_status FROM session_recovery WHERE id=?1",
                            [&recovery.id],
                            |r| r.get(0),
                        )?)
                    })
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                return Err(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY));
            }
        }
        if done {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

async fn stop_turn(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?;
    let saved = state
        .db
        .with_connection(|db| {
            Ok(db.execute(
                "UPDATE session_recovery SET stopped=1 WHERE id=?1",
                [id.to_string()],
            )?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let stops = state.turn_stops.lock().await;
    if let Some(stop) = stops.get(&id) {
        stop.send_replace(true);
    } else if saved == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(feature = "swarm")]
async fn settle_stopped_turn(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?;
    let service = state.swarm.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    match service.settle_stopped_turn(&id.to_string()) {
        Ok(Some(_)) => Ok(StatusCode::NO_CONTENT),
        Ok(None) => Err(StatusCode::CONFLICT),
        Err(error) => {
            beale_host_log::error!("stopped Swarm settlement failed: {error:#}");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

async fn stream_turn(
    State(state): State<SessionState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: SubmitSessionTurnRequest = checked_body(&headers, &body)?;
    let id = headers
        .get(SESSION_TURN_ID_HEADER)
        .map(|v| {
            v.to_str()
                .map_err(|_| StatusCode::BAD_REQUEST)
                .and_then(parse_id)
        })
        .transpose()?
        .unwrap_or_else(Uuid::new_v4);
    let after = headers
        .get(beale_contracts::SESSION_EVENT_CURSOR_HEADER)
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| *n <= i64::MAX as u64)
                .ok_or(StatusCode::BAD_REQUEST)
        })
        .transpose()?
        .unwrap_or(0);
    let maximum: i64 = state
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT COALESCE(MAX(sequence),0) FROM session_recovery_events WHERE job=?1",
                [id.to_string()],
                |r| r.get(0),
            )?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if after > maximum as u64 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let recovery = recovery::Recovery::admit(&state.db, &id.to_string(), &request)
        .map_err(recovery::admission_status)?;
    recovery::start(&state, recovery.clone())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let frames = stream::unfold(
        (recovery, after, false, std::collections::VecDeque::new()),
        |(recovery, mut cursor, mut finished, mut buffered)| async move {
            loop {
                if let Some(event) = buffered.pop_front() {
                    let event: SessionStreamEvent = event;
                    cursor += 1;
                    if let Some(frame) = session_stream_frame(&event) {
                        return Some((
                            Ok::<Bytes, std::io::Error>(Bytes::from(frame)),
                            (recovery, cursor, finished, buffered),
                        ));
                    }
                }
                if finished {
                    return None;
                }
                match recovery.events(cursor) {
                    Ok((events, done)) => {
                        // More than one page may remain after completion.
                        finished = done && events.len() < 64;
                        buffered.extend(events);
                    }
                    Err(_) => {
                        return Some((
                            Err(std::io::Error::other("session event storage unavailable")),
                            (recovery, cursor, true, buffered),
                        ));
                    }
                }
                if buffered.is_empty() && !finished {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        },
    );
    Ok((
        [
            (header::CONTENT_TYPE.as_str(), PROTOBUF_STREAM_CONTENT_TYPE),
            (beale_contracts::SESSION_RECOVERY_HEADER, "1"),
        ],
        Body::from_stream(frames),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::{body::Body, http::Request};

    #[cfg(any(feature = "agent-feedback", feature = "webfetch"))]
    use beale_storage::WorkspaceRow;

    use prost::Message;
    use tower::ServiceExt;

    #[test]
    fn session_creation_counts_include_successful_main_and_child_tools() {
        let root = std::env::temp_dir().join(format!("beale-activity-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO sessions(id, workspace_id, title, created_at_ms) VALUES ('session-example', 'workspace-example', 'Example session', 1)",
                [],
            )?;
            connection.execute(
                "INSERT INTO session_turns(session_id, number, provider, method, model, prompt, answer) VALUES ('session-example', 1, 1, 1, 'model-example', 'Example prompt', 'Example answer')",
                [],
            )?;
            for (ordinal, name, arguments, is_error, agent_role) in [
                (0, "findings_create", "{}", 0, "main"),
                (1, "research_findings_create", "{}", 0, "child"),
                (2, "surface_add", "{}", 0, "main"),
                (3, "surface_save", "{\"operation\":\"create\"}", 0, "child"),
                (4, "surface_save", "{\"operation\":\"revise\"}", 0, "main"),
                (5, "surface_save", "invalid-json", 0, "main"),
                (6, "findings_create", "{}", 1, "main"),
                (7, "surface_add", "{}", 1, "main"),
            ] {
                connection.execute(
                    "INSERT INTO session_tool_calls(id, session_id, turn_number, ordinal, name, summary, arguments, output, is_error, agent_role) VALUES (?1, 'session-example', 1, ?2, ?3, '', ?4, '', ?5, ?6)",
                    beale_storage::rusqlite::params![format!("tool-example-{ordinal}"), ordinal, name, arguments, is_error, agent_role],
                )?;
            }
            Ok(())
        })
        .unwrap();
        let counts = creation_counts(&db, &["session-example".into(), "missing".into()]).unwrap();
        assert_eq!(counts.get("session-example"), Some(&(2, 2)));
        assert!(!counts.contains_key("missing"));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn goal_status_summary_records_known_state_only() {
        for state in ["achieved", "continue", "waiting_on_external_state"] {
            assert_eq!(
                goal_status_summary(&serde_json::json!({"state": state})),
                format!("Goal status: {state}")
            );
        }
        assert_eq!(
            goal_status_summary(&serde_json::json!({"state": "unexpected"})),
            "Record Goal Mode status"
        );
    }

    #[test]
    fn repository_scope_context_keeps_every_named_repo() {
        let locator = format!(
            "OSS Tier 1: {}, github.com/example-org/example-framework",
            "github.com/example/project, ".repeat(10)
        );
        assert!(locator.len() > 200);
        let surface = WorkspaceSurface {
            id: "S7".to_owned(),
            definition: Some(beale_contracts::v1::SurfaceDefinition {
                research_question: None,
                type_id: "repository".to_owned(),
                name: "Authorized repository tier".to_owned(),
                locator: Some(beale_contracts::v1::SurfaceLocator {
                    kind: "freeform".to_owned(),
                    value: locator,
                }),
                scope: 1,
                ..Default::default()
            }),
            ..Default::default()
        };
        let context = surface_context_line(&surface);
        assert!(context.contains("github.com/example-org/example-framework"));
        assert!(context.contains("[in scope"));
    }

    #[test]
    fn review_context_keeps_complete_scope_without_verbose_descriptions() {
        let tier = (1..=12)
            .map(|index| format!("github.com/example-org/example-repository-{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let surfaces = (1..=40)
            .map(|number| WorkspaceSurface {
                id: format!("S{number}"),
                definition: Some(beale_contracts::v1::SurfaceDefinition {
                    research_question: None,
                    type_id: if number == 1 {
                        "repository"
                    } else {
                        "code.module"
                    }
                    .to_owned(),
                    locator: Some(beale_contracts::v1::SurfaceLocator {
                        kind: "freeform".to_owned(),
                        value: if number == 1 {
                            tier.clone()
                        } else {
                            format!("example-repository/module-{number}")
                        },
                    }),
                    scope: 1,
                    scope_state: SurfaceScopeState::Approved as i32,
                    description: "Synthetic description. ".repeat(30),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let rules = (1..=36)
            .map(|number| format!("Rule {number}: {}", "Synthetic scope guidance. ".repeat(5)))
            .collect::<Vec<_>>();
        let context =
            review_workspace_context("Synthetic workspace guidance.", &rules, &surfaces, true);
        assert!(context.contains("example-repository-12"));
        assert!(context.contains("S40 [in scope; approved]"));
        assert!(!context.contains("Synthetic description"));
        let input = json!({"tool":"findings_create","arguments":{"text":"x".repeat(4_800)},"workspace_context":context});
        assert!(input.to_string().len() < 24_000);
    }

    #[test]
    fn disabled_review_rules_do_not_stop_approved_tools() {
        assert!(!review_failed(&beale_safety::ReviewDecision {
            approved: true,
            reviewed: false,
            reason: "No active review rules".to_owned(),
        }));
        assert!(review_failed(&beale_safety::ReviewDecision {
            approved: false,
            reviewed: false,
            reason: "Review unavailable".to_owned(),
        }));
    }

    #[cfg(feature = "findings")]
    #[test]
    fn successful_workspace_reads_expose_the_exact_finding_evidence_reference() {
        let files = AgentFiles::new().unwrap();
        let id = "tool-example-001";
        let result = model_tool_preview("read", id, "Example source", false, &files);
        assert!(result.contains("\"kind\":\"tool_call\",\"reference\":\"tool-example-001\""));
        assert!(result.ends_with("Example source"));
        assert!(
            model_tool_preview("powershell", id, "Example output", false, &files)
                .contains("\"reference\":\"tool-example-001\"")
        );
        assert_eq!(
            model_tool_preview("bash", id, "Denied", true, &files),
            "Denied"
        );
        assert_eq!(
            model_tool_preview("findings_read", id, "{}", false, &files),
            "{}"
        );
        std::fs::remove_dir_all(files.root()).unwrap();
    }

    #[test]
    fn omitted_goal_status_continues_without_an_explicit_limit() {
        assert!(matches!(
            goal_signal_for_answer("More work remains.", None),
            Some(beale_goals::Signal::Continue)
        ));
        assert!(goal_signal_for_answer(INTERRUPTED_ANSWER, None).is_none());
        assert!(goal_signal_for_answer(STOPPED_ANSWER, None).is_none());
        assert!(goal_signal_for_answer(REVIEW_UNAVAILABLE_ANSWER, None).is_none());
    }

    #[tokio::test]
    async fn stop_signal_interrupts_in_flight_work() {
        let (sender, receiver) = watch::channel(false);
        let mut stop = Some(receiver);
        sender.send_replace(true);
        let result = until_stopped(std::future::pending::<()>(), &mut stop).await;
        assert!(result.is_none());
        assert!(stop_requested(&stop));
    }

    #[tokio::test]
    async fn stop_turn_requires_auth_and_signals_only_the_requested_turn() {
        let root = std::env::temp_dir().join(format!("beale-stop-example-{}", Uuid::new_v4()));
        let state = build_state(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let id = Uuid::new_v4();
        let (sender, receiver) = watch::channel(false);
        state.turn_stops.lock().await.insert(id, sender);
        let app = Router::new()
            .route(SESSION_TURN_STOP_PATH, post(stop_turn))
            .with_state(state);
        let path = SESSION_TURN_STOP_PATH.replace("{id}", &id.to_string());
        let request = Request::builder()
            .method("POST")
            .uri(&path)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .method("POST")
            .uri(&path)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        assert!(*receiver.borrow());
        let missing = SESSION_TURN_STOP_PATH.replace("{id}", &Uuid::new_v4().to_string());
        let request = Request::builder()
            .method("POST")
            .uri(missing)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "swarm")]
    #[tokio::test]
    async fn stopped_turn_settlement_requires_auth_and_a_swarm_service() {
        let root = std::env::temp_dir().join(format!("beale-settle-example-{}", Uuid::new_v4()));
        let state = build_state(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let app = Router::new()
            .route(
                beale_contracts::SESSION_TURN_SETTLE_PATH,
                post(settle_stopped_turn),
            )
            .with_state(state.clone());
        let path =
            beale_contracts::SESSION_TURN_SETTLE_PATH.replace("{id}", &Uuid::new_v4().to_string());
        let request = |authorized: bool| {
            let mut builder = Request::builder().method("POST").uri(&path);
            if authorized {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::empty()).unwrap()
        };
        assert_eq!(
            app.clone().oneshot(request(false)).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.oneshot(request(true)).await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "webfetch")]
    #[tokio::test]
    async fn webfetch_rechecks_enablement_and_scope_before_execution() {
        let root =
            std::env::temp_dir().join(format!("beale-webfetch-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let id = beale_webfetch::FEATURE_ID;
        let workspace = "workspace-example-a";
        let unavailable = "Webfetch is disabled or unavailable in this workspace";
        assert!(webfetch_feature_enabled(&db, workspace).unwrap());
        db.set_feature_enabled(id, false).unwrap();
        assert!(!webfetch_feature_enabled(&db, workspace).unwrap());
        assert_eq!(
            execute_webfetch(&db, workspace, &json!({}))
                .await
                .err()
                .unwrap()
                .to_string(),
            unavailable
        );
        db.replace_workspaces(&[WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace.to_owned(),
            name: "Example A".to_owned(),
            directory: "example-a".to_owned(),
        }])
        .unwrap();
        db.set_feature_enabled(id, true).unwrap();
        assert!(webfetch_feature_enabled(&db, workspace).unwrap());
        // Invalid arguments prove enabled calls reach the feature without making a network request.
        assert_eq!(
            execute_webfetch(&db, workspace, &json!({}))
                .await
                .err()
                .unwrap()
                .to_string(),
            "supply exactly one of query or url"
        );
        db.set_extension_scope("feature", id, false, &[workspace.to_owned()])
            .unwrap();
        assert!(webfetch_feature_enabled(&db, workspace).unwrap());
        assert!(!webfetch_feature_enabled(&db, "workspace-example-b").unwrap());
        assert_eq!(
            execute_webfetch(&db, "workspace-example-b", &json!({}))
                .await
                .err()
                .unwrap()
                .to_string(),
            unavailable
        );
        db.set_extension_scope("feature", id, false, &[]).unwrap();
        assert_eq!(
            execute_webfetch(&db, workspace, &json!({}))
                .await
                .err()
                .unwrap()
                .to_string(),
            unavailable
        );
        db.set_extension_scope("feature", id, true, &[]).unwrap();
        db.set_feature_enabled(id, false).unwrap();
        assert_eq!(
            execute_webfetch(&db, workspace, &json!({}))
                .await
                .err()
                .unwrap()
                .to_string(),
            unavailable
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "agent-feedback")]
    #[test]
    fn agent_feedback_respects_enablement_and_workspace_scope() {
        let root = std::env::temp_dir().join(format!(
            "beale-feedback-scope-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        db.set_feature_enabled(beale_agent_feedback::FEATURE_ID, false)
            .unwrap();
        assert!(
            !feature_applies(&db, beale_agent_feedback::FEATURE_ID, "workspace-example-a").unwrap()
        );
        db.replace_workspaces(&[
            WorkspaceRow {
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
                id: "workspace-example-a".to_owned(),
                name: "Example A".to_owned(),
                directory: "example-a".to_owned(),
            },
            WorkspaceRow {
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
                id: "workspace-example-b".to_owned(),
                name: "Example B".to_owned(),
                directory: "example-b".to_owned(),
            },
        ])
        .unwrap();
        db.set_feature_enabled(beale_agent_feedback::FEATURE_ID, true)
            .unwrap();
        db.set_extension_scope(
            "feature",
            beale_agent_feedback::FEATURE_ID,
            false,
            &["workspace-example-a".to_owned()],
        )
        .unwrap();
        assert!(
            feature_applies(&db, beale_agent_feedback::FEATURE_ID, "workspace-example-a").unwrap()
        );
        assert!(
            !feature_applies(&db, beale_agent_feedback::FEATURE_ID, "workspace-example-b").unwrap()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn feature_and_base_tools_share_one_review_gate() {
        for name in [
            "read",
            "write",
            "edit",
            beale_tools::COMMAND_TOOL_NAME,
            beale_tools::SHELL_TOOL_NAME,
        ] {
            assert!(tool_runtime::requires_call_review(name), "{name}");
        }
        #[cfg(feature = "webfetch")]
        assert!(tool_runtime::requires_call_review(beale_webfetch::FETCH));
        #[cfg(feature = "surfaces")]
        for tool in beale_surfaces::definitions() {
            assert!(tool_runtime::requires_call_review(
                tool["name"].as_str().unwrap()
            ));
        }
        #[cfg(feature = "findings")]
        for tool in beale_findings::definitions() {
            assert!(tool_runtime::requires_call_review(
                tool["name"].as_str().unwrap()
            ));
        }
        #[cfg(feature = "memories")]
        for tool in beale_memories::definitions() {
            assert!(tool_runtime::requires_call_review(
                tool["name"].as_str().unwrap()
            ));
        }
        #[cfg(feature = "runbooks")]
        assert!(tool_runtime::requires_call_review(beale_runbooks::RUN));
        assert!(tool_runtime::requires_call_review(beale_goals::TOOL_NAME));
        let unreviewed: Vec<&str> = vec![
            #[cfg(feature = "agent-feedback")]
            beale_agent_feedback::TOOL_NAME,
            "plugin_call",
        ];
        for name in unreviewed {
            assert!(!tool_runtime::requires_call_review(name), "{name}");
        }
    }

    #[cfg(all(
        feature = "agent-feedback",
        feature = "webfetch",
        feature = "surfaces",
        feature = "findings",
        feature = "memories",
        feature = "runbooks",
        feature = "webfetch"
    ))]
    #[test]
    fn built_in_tool_counts_include_optional_features() {
        let base = beale_tools::definitions().len();
        assert_eq!(base, 4);
        let all = base
            + beale_surfaces::definitions().len()
            + beale_findings::definitions().len()
            + beale_runbooks::definitions().len()
            + beale_memories::definitions().len()
            + beale_agent_feedback::TOOL_COUNT as usize
            + beale_webfetch::TOOL_COUNT as usize
            + beale_fleet::TOOL_COUNT as usize
            + beale_goals::TOOL_COUNT as usize;
        assert_eq!(all, 38);
    }

    #[test]
    fn keeps_latest_compaction_and_all_following_items_for_replay() {
        let context = vec![
            json!({"role":"user","content":"Old"}),
            json!({"type":"compaction","encrypted_content":"opaque-example"}),
            json!({"role":"user","content":"New"}),
            json!({"type":"reasoning","encrypted_content":"reasoning-example"}),
        ];
        assert_eq!(compact_openai_context(&context), context[1..]);
        assert_eq!(compact_openai_context(&context[0..1]), context[0..1]);
    }

    #[test]
    fn closes_unreviewed_parallel_calls_before_saving_or_replaying_context() {
        let mut context = vec![
            json!({"role":"user","content":"Inspect example.test"}),
            json!({"type":"function_call","call_id":"call-one","name":"read","arguments":"{}"}),
            json!({"type":"function_call","call_id":"call-two","name":"bash","arguments":"{}"}),
            json!({"type":"function_call","call_id":"call-three","name":"bash","arguments":"{}"}),
            json!({"type":"function_call_output","call_id":"call-one","output":"Example result"}),
        ];
        close_unanswered_openai_calls(&mut context);
        assert_eq!(context.len(), 7);
        assert_eq!(context[5]["call_id"], "call-two");
        assert_eq!(context[6]["call_id"], "call-three");
        assert!(context[5]["output"].as_str().unwrap().contains("not run"));
        close_unanswered_openai_calls(&mut context);
        assert_eq!(context.len(), 7);
        context.push(json!({"role":"user","content":"Continue"}));
        assert_eq!(context[7]["role"], "user");
    }

    #[test]
    fn anthropic_parallel_results_share_one_follow_up_message() {
        let mut input = vec![json!({"role":"assistant","content":[
            {"type":"tool_use","id":"tool-one","name":"read","input":{}},
            {"type":"tool_use","id":"tool-two","name":"read","input":{}}
        ]})];
        let mut results = Vec::new();
        // Sessions batch only for the Anthropic provider; the API key route
        // uses the Anthropic message format.
        let format = beale_providers::message_format(Provider::Anthropic, AuthMode::ApiKey);
        let config = beale_agent_loop::LoopConfig::session(true);
        for (id, output) in [("tool-one", "Example one"), ("tool-two", "Example two")] {
            beale_agent_loop::append_tool_result(
                format,
                config.batch_results,
                &mut input,
                &mut results,
                id,
                output,
            );
        }
        beale_agent_loop::flush_tool_results(&mut input, &mut results);
        assert_eq!(input.len(), 2);
        assert_eq!(input[1]["content"].as_array().unwrap().len(), 2);
        assert_eq!(input[1]["content"][0]["tool_use_id"], "tool-one");
        assert_eq!(input[1]["content"][1]["tool_use_id"], "tool-two");
    }

    #[test]
    fn goal_contract_round_trips_as_an_opt_in() {
        let request = SubmitSessionTurnRequest {
            compute: None,
            swarm_max_agents: 20,
            workspace_id: Uuid::new_v4().to_string(),
            session_id: String::new(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            prompt: "Inspect ExampleCo's test repository".to_owned(),
            reasoning_effort: ReasoningEffort::High as i32,
            goal_mode: true,
            goal_max_turns: 12,
            goal_max_duration_minutes: 45,
            repeat_preset: String::new(),
            agent_role: String::new(),
            time_limit_minutes: 30,
        };
        let decoded = SubmitSessionTurnRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        assert!(decoded.goal_mode);
        assert_eq!(decoded.goal_max_turns, 12);
        assert_eq!(decoded.goal_max_duration_minutes, 45);
        assert_eq!(decoded.time_limit_minutes, 30);
        assert_eq!(decoded.swarm_max_agents, 20);
        assert_eq!(decoded.prompt, request.prompt);
    }

    #[test]
    fn goal_continuation_keeps_model_context_and_hides_its_internal_prompt() {
        let root = std::env::temp_dir().join(format!("beale-goal-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let id = Uuid::new_v4();
        let session = SessionRow {
            agent_name: String::new(),
            id: id.to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example objective".to_owned(),
            created_at_ms: 1,
            last_message_at_ms: 2,
        };
        let first = TurnRow {
            number: 1,
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            prompt: "Example objective".to_owned(),
            answer: "First observation".to_owned(),
            duration_ms: 1,
            internal_prompt: false,
        };
        let goal = GoalRow {
            session_id: session.id.clone(),
            objective: first.prompt.clone(),
            status: GoalStatus::Active as i32,
            turns_used: 1,
            required_state: String::new(),
            max_turns: 0,
            max_duration_minutes: 0,
            active_ms: 1,
        };
        db.append_turn_with_metadata(
            &session,
            &first,
            true,
            TurnActivity {
                tools: &[],
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                extensions: &[&beale_goals::GoalCommit(&goal)],
                ..TurnMetadata::default()
            },
        )
        .unwrap();
        let second = TurnRow {
            number: 2,
            prompt: "Internal continuation".to_owned(),
            answer: "Verified result".to_owned(),
            internal_prompt: true,
            ..first
        };
        let done = GoalRow {
            status: GoalStatus::Complete as i32,
            turns_used: 2,
            ..goal
        };
        db.append_turn_with_metadata(
            &session,
            &second,
            false,
            TurnActivity {
                tools: &[],
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                extensions: &[&beale_goals::GoalCommit(&done)],
                ..TurnMetadata::default()
            },
        )
        .unwrap();
        let (loaded, turns) = load_persisted(&db, id).unwrap();
        assert_eq!(turns[1].prompt, "Internal continuation");
        assert!(turns[1].internal_prompt);
        let transcript = detail(&db, &loaded, &turns).unwrap();
        assert_eq!(transcript.swarm_max_agents, 20);
        assert_eq!(transcript.messages.len(), 3);
        assert_eq!(transcript.messages[2].role, SessionRole::Assistant as i32);
        assert_eq!(transcript.messages[2].text, "Verified result");
        assert_eq!(transcript.goal.unwrap().status, GoalStatus::Complete as i32);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn goal_history_can_advance_beyond_the_ordinary_session_limit() {
        let root =
            std::env::temp_dir().join(format!("beale-goal-history-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let id = Uuid::new_v4();
        let session = SessionRow {
            agent_name: String::new(),
            id: id.to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example objective".to_owned(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        for number in 1..=70 {
            let turn = TurnRow {
                number,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                prompt: if number == 1 {
                    "Example objective"
                } else {
                    "Internal continuation"
                }
                .to_owned(),
                answer: format!("Example observation {number}"),
                duration_ms: 1,
                internal_prompt: number != 1,
            };
            let goal = GoalRow {
                session_id: session.id.clone(),
                objective: "Example objective".to_owned(),
                status: GoalStatus::Active as i32,
                turns_used: number,
                required_state: String::new(),
                max_turns: 0,
                max_duration_minutes: 0,
                active_ms: number,
            };
            db.append_turn_with_metadata(
                &session,
                &turn,
                number == 1,
                TurnActivity {
                    tools: &[],
                    reasoning: &[],
                    commentary: &[],
                },
                None,
                TurnMetadata {
                    extensions: &[&beale_goals::GoalCommit(&goal)],
                    ..TurnMetadata::default()
                },
            )
            .unwrap();
        }
        let (loaded, turns) = load_persisted(&db, id).unwrap();
        assert_eq!(turns.first().unwrap().number, 7);
        assert_eq!(turns.last().unwrap().number, 70);
        let transcript = detail(&db, &loaded, &turns).unwrap();
        assert_eq!(transcript.first_turn_number, 7);
        assert_eq!(transcript.total_duration_ms, 70);
        assert_eq!(transcript.goal.unwrap().turns_used, 70);
        assert_eq!(
            transcript.messages.last().unwrap().text,
            "Example observation 70"
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "runbooks")]
    #[test]
    fn session_detail_includes_runbook_activity_counts() {
        let root =
            std::env::temp_dir().join(format!("beale-session-runbook-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let workspace_id = Uuid::new_v4().to_string();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example Workspace".into(),
            directory: "example-directory".into(),
        }])
        .unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: workspace_id.clone(),
            title: "Example objective".into(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        let turn = TurnRow {
            number: 1,
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".into(),
            prompt: "Example objective".into(),
            answer: "Example answer".into(),
            duration_ms: 1,
            internal_prompt: false,
        };
        db.append_turn_with_tools(&session, &turn, true, &[])
            .unwrap();
        let book = db
            .runbook_create(
                beale_contracts::runbooks::Document {
                    id: String::new(),
                    workspace_id: workspace_id.clone(),
                    title: "Example runbook".into(),
                    purpose: "Synthetic check".into(),
                    cells: vec![],
                    next_cell_number: 1,
                    created_at_ms: 0,
                    updated_at_ms: 0,
                    revision: 0,
                },
                "agent",
                &session.id,
            )
            .unwrap();
        let run = db
            .runbook_run_start(&workspace_id, &session.id, &book.id, book.revision)
            .unwrap();
        let (loaded, turns) = load_persisted(&db, Uuid::parse_str(&session.id).unwrap()).unwrap();
        let active = detail(&db, &loaded, &turns).unwrap();
        assert_eq!((active.runbook_count, active.active_runbook_count), (1, 1));
        assert_eq!(active.runbooks.len(), 1);
        assert_eq!(active.runbooks[0].title, "Example runbook");
        assert_eq!(active.runbooks[0].status, "running");
        db.runbook_run_cell(&run.id, 1, "Example check").unwrap();
        let progressing = detail(&db, &loaded, &turns).unwrap();
        assert_eq!(progressing.runbooks[0].current_cell_number, 1);
        assert_eq!(progressing.runbooks[0].current_cell_name, "Example check");
        db.runbook_run_finish(&run.id, true, "Example result")
            .unwrap();
        let done = detail(&db, &loaded, &turns).unwrap();
        assert_eq!((done.runbook_count, done.active_runbook_count), (1, 0));
        assert_eq!(done.runbooks[0].status, "done");
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn completed_turn_round_trips_as_a_transcript() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let id = Uuid::new_v4();
        let session = SessionRow {
            agent_name: String::new(),
            id: id.to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: title("Echo example\nmore details"),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        let turn = TurnRow {
            number: 1,
            provider: ProviderId::Openai as i32,
            method: AuthMethod::Subscription as i32,
            model: "model-example".to_owned(),
            prompt: "Echo example".to_owned(),
            answer: "Echo example".to_owned(),
            duration_ms: 1_234,
            internal_prompt: false,
        };
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let usage = [
            ModelUsageRow {
                agent_id: "main".to_owned(),
                role: "main".to_owned(),
                provider: turn.provider,
                method: turn.method,
                model: turn.model.clone(),
                input_tokens: Some(100),
                output_tokens: Some(20),
                cache_read_tokens: Some(25),
                work_elapsed_ms: Some(100),
                duration_ms: 100,
                observed_at_ms: 1,
            },
            ModelUsageRow {
                agent_id: "scout-example".to_owned(),
                role: "scout".to_owned(),
                provider: turn.provider,
                method: turn.method,
                model: turn.model.clone(),
                input_tokens: Some(200),
                output_tokens: Some(30),
                cache_read_tokens: None,
                work_elapsed_ms: Some(200),
                duration_ms: 100,
                observed_at_ms: 1,
            },
        ];
        db.append_turn_with_metadata(
            &session,
            &turn,
            true,
            TurnActivity {
                tools: &[],
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                model_usage: Some(&usage),
                ..TurnMetadata::default()
            },
        )
        .unwrap();
        let (loaded, turns) = load_persisted(&db, id).unwrap();
        let transcript = detail(&db, &loaded, &turns).unwrap();
        assert_eq!(loaded.title, "Echo example");
        assert_eq!(transcript.summary.as_ref().unwrap().last_message_at_ms, 1);
        assert_eq!(transcript.messages.len(), 2);
        assert_eq!(transcript.messages[0].text, "Echo example");
        assert_eq!(transcript.messages[1].role, SessionRole::Assistant as i32);
        assert_eq!(transcript.total_duration_ms, 1_234);
        assert!(!transcript.has_campaign_activity);
        let tokens = transcript.token_usage.unwrap();
        assert_eq!((tokens.input_tokens, tokens.output_tokens), (300, 50));
        assert_eq!((tokens.measured_calls, tokens.total_calls), (2, 2));
        assert_eq!(
            (tokens.cache_read_tokens, tokens.cache_input_tokens),
            (25, 100)
        );
        assert_eq!(tokens.cache_measured_calls, 1);
        assert_eq!(transcript.usage_snapshots.len(), 2);
        assert_eq!(transcript.usage_snapshots[0].work_duration_ms, 0);
        assert_eq!(transcript.usage_snapshots[1].work_duration_ms, 1_234);
        assert_eq!(transcript.usage_snapshots[1].input_tokens, 300);
        let encoded = transcript
            .model_usage
            .iter()
            .map(|source| (source.role.as_str(), source.usage.as_ref().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(encoded.len(), 2);
        assert_eq!(encoded[0].0, "main");
        assert_eq!(encoded[0].1.input_tokens, 100);
        assert_eq!(encoded[0].1.cache_read_tokens, 25);
        assert_eq!(encoded[0].1.cache_input_tokens, 100);
        assert_eq!(encoded[1].0, "scout");
        assert_eq!(encoded[1].1.input_tokens, 200);
        assert_eq!(encoded[1].1.cache_measured_calls, 0);
        let first = &transcript.usage_snapshots[0];
        assert_eq!(first.main_usage.as_ref().unwrap().total_calls, 0);
        assert_eq!(first.subagent_usage.as_ref().unwrap().total_calls, 0);
        let last = &transcript.usage_snapshots[1];
        assert_eq!(last.main_usage.as_ref(), Some(encoded[0].1));
        assert_eq!(last.subagent_usage.as_ref(), Some(encoded[1].1));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transcript_keeps_full_tool_details_on_host_until_requested() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example".to_owned(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        let turn = TurnRow {
            number: 1,
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            prompt: "Read example".to_owned(),
            answer: "Done".to_owned(),
            duration_ms: 2_345,
            internal_prompt: false,
        };
        let tool = ToolCallRow {
            id: Uuid::new_v4().to_string(),
            turn_number: 1,
            ordinal: 0,
            name: "read".to_owned(),
            summary: "Read example.txt".to_owned(),
            arguments: "{\"path\":\"example.txt\"}".to_owned(),
            output: "private example output".to_owned(),
            is_error: false,
            agent_role: "main".to_owned(),
            created_at_ms: 0,
        };
        db.append_turn_with_full_activity(
            &session,
            &turn,
            true,
            std::slice::from_ref(&tool),
            &[
                ReasoningSummaryRow {
                    turn_number: 1,
                    ordinal: 0,
                    after_tool_count: 0,
                    text: "Checking the example file.".to_owned(),
                    agent_role: "main".to_owned(),
                },
                ReasoningSummaryRow {
                    turn_number: 1,
                    ordinal: 1,
                    after_tool_count: 1,
                    text: "The check is complete.".to_owned(),
                    agent_role: "main".to_owned(),
                },
            ],
            &[CommentaryRow {
                turn_number: 1,
                ordinal: 0,
                after_tool_count: 0,
                text: "Reading the example file.".to_owned(),
                agent_role: "main".to_owned(),
            }],
        )
        .unwrap();
        let (loaded, turns) = load_persisted(&db, Uuid::parse_str(&session.id).unwrap()).unwrap();
        let detail = detail(&db, &loaded, &turns).unwrap();
        let wire = detail.encode_to_vec();
        assert_eq!(detail.messages[1].tools[0].summary, "Read example.txt");
        assert_eq!(detail.messages[1].duration_ms, 2_345);
        assert_eq!(detail.messages[1].reasoning_summaries.len(), 2);
        assert_eq!(
            detail.messages[1].commentary[0].text,
            "Reading the example file."
        );
        assert_eq!(
            detail.messages[1].reasoning_summaries[0].after_tool_count,
            0
        );
        assert_eq!(
            detail.messages[1].reasoning_summaries[1].after_tool_count,
            1
        );
        assert!(!String::from_utf8_lossy(&wire).contains("private example output"));
        assert!(!String::from_utf8_lossy(&wire).contains("{\"path\":\"example.txt\"}"));
        assert_eq!(
            db.tool_call(&session.id, &tool.id).unwrap().unwrap().output,
            tool.output
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn long_turn_detail_keeps_recent_tools_and_commentary_order() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example".to_owned(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        let tools = (0..4_100)
            .map(|ordinal| ToolCallRow {
                id: format!("tool-example-{ordinal}"),
                turn_number: 1,
                ordinal,
                name: "read".to_owned(),
                summary: "Read example.txt".to_owned(),
                arguments: "{}".to_owned(),
                output: String::new(),
                is_error: false,
                agent_role: "main".to_owned(),
                created_at_ms: 0,
            })
            .collect::<Vec<_>>();
        db.append_turn_with_full_activity(
            &session,
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "example-model".to_owned(),
                prompt: "Example prompt".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
            &tools,
            &[],
            &[CommentaryRow {
                turn_number: 1,
                ordinal: 0,
                after_tool_count: 4_099,
                text: "Checking recent results.".to_owned(),
                agent_role: "main".to_owned(),
            }],
        )
        .unwrap();
        let (loaded, turns) = load_persisted(&db, Uuid::parse_str(&session.id).unwrap()).unwrap();
        let detail = detail(&db, &loaded, &turns).unwrap();
        let assistant = &detail.messages[1];
        assert_eq!(assistant.tools.len(), SESSION_DETAIL_MAX_TOOL_SUMMARIES);
        assert_eq!(assistant.tools.first().unwrap().id, "tool-example-4");
        assert_eq!(assistant.tools.last().unwrap().id, "tool-example-4099");
        assert_eq!(assistant.commentary[0].after_tool_count, 4_095);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn routes_require_host_auth_and_a_registered_workspace() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let draft_request = |authorized: bool| {
            let mut request = Request::builder()
                .method("POST")
                .uri(beale_contracts::compute::DOCKERFILE_DRAFT_STREAM_PATH)
                .header("content-type", "application/json");
            if authorized {
                request = request.header("authorization", "Bearer example-token");
            }
            request
                .body(Body::from(r#"{"instructions":"   "}"#))
                .unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(draft_request(false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(draft_request(true))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let request = Request::builder()
            .uri(SESSIONS_PATH)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .uri(SESSIONS_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );

        #[cfg(feature = "runbooks")]
        {
            let cell_request = |token: &str, session_id: String| {
                Request::builder()
                    .method("POST")
                    .uri(runbooks::CELL_RUN_PATH)
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "workspace_id": "workspace-example",
                            "session_id": session_id,
                            "id": "R1",
                            "cell_id": "L1",
                            "expected_revision": 1,
                        })
                        .to_string(),
                    ))
                    .unwrap()
            };
            assert_eq!(
                app.clone()
                    .oneshot(cell_request("wrong", Uuid::new_v4().to_string()))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::UNAUTHORIZED,
            );
            assert_eq!(
                app.clone()
                    .oneshot(cell_request("example-token", "invalid".into()))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::BAD_REQUEST,
            );
            assert_eq!(
                app.clone()
                    .oneshot(cell_request("example-token", Uuid::new_v4().to_string()))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::NOT_FOUND,
            );
        }
        let archive_path = format!("/v1/sessions/{}/archive", Uuid::new_v4());
        let request = Request::builder()
            .method("POST")
            .uri(&archive_path)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .method("POST")
            .uri(&archive_path)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        let request = SubmitSessionTurnRequest {
            compute: None,
            swarm_max_agents: 0,
            workspace_id: Uuid::new_v4().to_string(),
            session_id: String::new(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::Subscription as i32,
            model: "model-example".to_owned(),
            prompt: "Echo example".to_owned(),
            reasoning_effort: ReasoningEffort::High as i32,
            goal_mode: false,
            goal_max_turns: 0,
            goal_max_duration_minutes: 0,
            repeat_preset: String::new(),
            agent_role: String::new(),
            time_limit_minutes: 0,
        };
        let payload = request.encode_to_vec();
        let invalid_id = Request::builder()
            .method("POST")
            .uri(SESSION_TURN_STREAM_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .header(SESSION_TURN_ID_HEADER, "invalid")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(invalid_id).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let request = Request::builder()
            .method("POST")
            .uri(SESSION_TURNS_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(payload))
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
    }

    /// Long-lived hosts accumulate sessions (each automation run creates
    /// one). The lists return the newest page instead of failing, and hidden
    /// sessions do not count toward it.
    #[tokio::test]
    async fn session_lists_return_the_newest_page_past_the_bound() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let workspace_id = Uuid::new_v4().to_string();
        let removed_workspace = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example Workspace".to_owned(),
            directory: "example-directory".to_owned(),
        }])
        .unwrap();
        let total = MAX_LISTED_SESSIONS + 6;
        db.with_connection(|connection| {
            let transaction = connection.transaction()?;
            for index in 0..total * 2 {
                let (workspace, archived) = match index {
                    // The newest rows belong to a removed workspace.
                    index if index >= total * 2 - 4 => (&removed_workspace, None),
                    index if index % 2 == 0 => (&workspace_id, None),
                    index => (&workspace_id, Some(index as i64)),
                };
                let id = format!("00000000-0000-4000-8000-{index:012}");
                transaction.execute(
                    "INSERT INTO sessions(id, workspace_id, title, created_at_ms, last_message_at_ms, archived_at_ms)
                     VALUES (?1, ?2, 'Example session', ?3, ?3, ?4)",
                    beale_storage::rusqlite::params![id, workspace, index as i64, archived],
                )?;
                transaction.execute(
                    "INSERT INTO session_turns(session_id, number, provider, method, model, prompt, answer)
                     VALUES (?1, 1, 1, 1, 'model-example', 'Example prompt', 'Example answer')",
                    [&id],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
        .unwrap();
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let get = |path: &str| {
            Request::builder()
                .uri(path)
                .header("authorization", "Bearer example-token")
                .body(Body::empty())
                .unwrap()
        };
        let reply = app.clone().oneshot(get(SESSIONS_PATH)).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 1 << 22).await.unwrap();
        let sessions = ListSessionsResponse::decode(body).unwrap().sessions;
        assert_eq!(sessions.len(), MAX_LISTED_SESSIONS);
        assert!(sessions.iter().all(|s| s.workspace_id == workspace_id));
        assert_eq!(
            sessions[0].id,
            format!("00000000-0000-4000-8000-{:012}", total * 2 - 6)
        );
        let reply = app.clone().oneshot(get(ARCHIVE_PATH)).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 1 << 22).await.unwrap();
        let entries = ListArchiveResponse::decode(body).unwrap().entries;
        assert_eq!(entries.len(), MAX_LISTED_SESSIONS);
        assert!(entries.iter().all(|e| e.workspace_id == workspace_id));
        // Archiving removes the session's model-readable turn files.
        let archived = format!("00000000-0000-4000-8000-{:012}", 0);
        let files = AgentFiles::for_session(&archived).unwrap();
        files
            .write("results/example.txt", b"Synthetic output")
            .unwrap();
        let request = Request::builder()
            .method("POST")
            .uri(format!("/v1/sessions/{archived}/archive"))
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        assert!(!files.root().exists());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn metrics_route_requires_auth_and_returns_bounded_session_facts() {
        let root =
            std::env::temp_dir().join(format!("beale-metrics-route-example-{}", Uuid::new_v4()));
        let workspace_id = Uuid::new_v4().to_string();
        let session_id = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example workspace".into(),
            directory: "example-directory".into(),
        }])
        .unwrap();
        db.append_turn(
            &SessionRow {
                agent_name: String::new(),
                id: session_id.clone(),
                workspace_id,
                title: "Example session".into(),
                created_at_ms: 1,
                last_message_at_ms: 401,
            },
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".into(),
                prompt: "Example question".into(),
                answer: "Example answer".into(),
                duration_ms: 400,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        let app = router(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let path = SESSION_METRICS_PATH.replace("{id}", &session_id);
        let request = |uri: &str, auth: bool| {
            let mut builder = Request::builder().uri(uri);
            if auth {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::empty()).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(&path, false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(&format!("{path}?limit=0"), true))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let first = app
            .clone()
            .oneshot(request(&format!("{path}?limit=1"), true))
            .await
            .unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        let first = beale_contracts::v1::SessionMetricsResponse::decode(
            to_bytes(first.into_body(), 1 << 20).await.unwrap(),
        )
        .unwrap();
        assert_eq!(first.session_id, session_id);
        assert_eq!(first.events.len(), 1);
        assert!(first.more_events && first.event_history_complete);
        assert!(
            first
                .values
                .iter()
                .any(|metric| metric.name == "turn.committed"
                    && metric.value == 1
                    && metric.unit == "count")
        );
        let second = app
            .oneshot(request(
                &format!("{path}?limit=1&after_event={}", first.next_event_id),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::OK);
        let second = beale_contracts::v1::SessionMetricsResponse::decode(
            to_bytes(second.into_body(), 1 << 20).await.unwrap(),
        )
        .unwrap();
        assert_eq!(second.events.len(), 1);
        assert!(second.next_event_id > first.next_event_id);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn swarm_limit_route_requires_auth_and_updates_session_detail() {
        let root = std::env::temp_dir().join(format!(
            "beale-swarm-limit-route-example-{}",
            Uuid::new_v4()
        ));
        let workspace_id = Uuid::new_v4().to_string();
        let session_id = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example workspace".into(),
            directory: "example-directory".into(),
        }])
        .unwrap();
        db.append_turn(
            &SessionRow {
                agent_name: String::new(),
                id: session_id.clone(),
                workspace_id,
                title: "Example session".into(),
                created_at_ms: 1,
                last_message_at_ms: 1,
            },
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".into(),
                prompt: "Example question".into(),
                answer: "Example answer".into(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        let app = router(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let path = SESSION_SWARM_LIMIT_PATH.replace("{id}", &session_id);
        let request = |authorized: bool, value: u32| {
            let mut builder = Request::builder()
                .method("POST")
                .uri(&path)
                .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE);
            if authorized {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder
                .body(Body::from(
                    UpdateSessionSwarmLimitRequest { max_agents: value }.encode_to_vec(),
                ))
                .unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(false, 3))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(true, 0))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let updated = app.clone().oneshot(request(true, 3)).await.unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        assert_eq!(
            UpdateSessionSwarmLimitRequest::decode(
                to_bytes(updated.into_body(), 4096).await.unwrap()
            )
            .unwrap()
            .max_agents,
            3
        );
        let detail = app
            .oneshot(
                Request::builder()
                    .uri(SESSION_DETAIL_PATH.replace("{id}", &session_id))
                    .header("authorization", "Bearer example-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(detail.status(), StatusCode::OK);
        assert_eq!(
            SessionDetail::decode(to_bytes(detail.into_body(), 1 << 20).await.unwrap())
                .unwrap()
                .swarm_max_agents,
            3
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn archiving_hides_a_session_from_the_workspace_list() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let workspace_id = Uuid::new_v4().to_string();
        let session_id = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example Workspace".to_owned(),
            directory: "example-directory".to_owned(),
        }])
        .unwrap();
        db.append_turn(
            &SessionRow {
                agent_name: String::new(),
                id: session_id.clone(),
                workspace_id,
                title: "Example session".to_owned(),
                created_at_ms: 1,
                last_message_at_ms: 1,
            },
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                prompt: "Example question".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let request = Request::builder()
            .method("POST")
            .uri(format!("/v1/sessions/{session_id}/archive"))
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        let request = Request::builder()
            .uri(SESSIONS_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        assert!(
            ListSessionsResponse::decode(body)
                .unwrap()
                .sessions
                .is_empty()
        );
        let request = Request::builder()
            .uri(ARCHIVE_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let entries = ListArchiveResponse::decode(body).unwrap().entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, session_id);
        assert_eq!(entries[0].model, "model-example");
        assert_eq!(entries[0].turn_count, 1);
        assert_eq!(entries[0].last_message_at_ms, 1);
        let request = Request::builder()
            .method("POST")
            .uri(format!("/v1/sessions/{session_id}/restore"))
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        let request = Request::builder()
            .uri(SESSIONS_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.oneshot(request).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let sessions = ListSessionsResponse::decode(body).unwrap().sessions;
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].last_message_at_ms, 1);
        assert!(db.session(&session_id).unwrap().is_some());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn subagent_detail_is_authenticated_and_scoped_to_its_session() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let workspace_id = Uuid::new_v4().to_string();
        let session_id = Uuid::new_v4().to_string();
        let child_id = Uuid::new_v4().to_string();
        let tool_id = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example Workspace".to_owned(),
            directory: "example-directory".to_owned(),
        }])
        .unwrap();
        let mut child_messages = vec![
            json!({"role":"reasoning","text":"Checking the example boundary."}),
            json!({"role":"tool","tool_call_id":tool_id,"name":"read","summary":"Read example.txt","is_error":false}),
            json!({"role":"assistant","text":"Example observation"}),
        ];
        child_messages.extend(
            (0..70)
                .map(|index| json!({"role":"assistant","text":format!("Synthetic note {index}")})),
        );
        let child = ChildTurnRow {
            agent_id: child_id.clone(),
            role: "scout".to_owned(),
            task: "Inspect the example fixture".to_owned(),
            result: "Example observation".to_owned(),
            is_error: false,
            status: "cancelled".to_owned(),
            messages_json: Value::Array(child_messages).to_string(),
            reasoning_json: "[]".to_owned(),
            completed_at_ms: 2,
        };
        let tool = ToolCallRow {
            id: tool_id,
            turn_number: 1,
            ordinal: 0,
            name: "read".to_owned(),
            summary: "Read example.txt".to_owned(),
            arguments: "{}".to_owned(),
            output: "Synthetic output".to_owned(),
            is_error: false,
            agent_role: "main".to_owned(),
            created_at_ms: 0,
        };
        db.append_turn_with_metadata(
            &SessionRow {
                agent_name: String::new(),
                id: session_id.clone(),
                workspace_id,
                title: "Example session".to_owned(),
                created_at_ms: 1,
                last_message_at_ms: 1,
            },
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                prompt: "Example question".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
            TurnActivity {
                tools: &[tool],
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                child_turns: &[child],
                ..TurnMetadata::default()
            },
        )
        .unwrap();
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let path = SESSION_SUBAGENT_DETAIL_PATH
            .replace("{id}", &session_id)
            .replace("{agent_id}", &child_id);
        let request = |path: &str, authorized: bool| {
            let builder = Request::builder().uri(path);
            let builder = if authorized {
                builder.header("authorization", "Bearer example-token")
            } else {
                builder
            };
            builder.body(Body::empty()).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(&path, false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let reply = app.clone().oneshot(request(&path, true)).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 65_536).await.unwrap();
        let detail = SessionSubagentDetail::decode(body).unwrap();
        assert_eq!(detail.summary.as_ref().unwrap().id, child_id);
        assert_eq!(detail.summary.as_ref().unwrap().status, "cancelled");
        assert_eq!(
            detail
                .items
                .iter()
                .take(3)
                .map(|item| item.kind.as_str())
                .collect::<Vec<_>>(),
            ["reasoning", "tool", "message"]
        );
        assert_eq!(
            (detail.offset, detail.next_offset, detail.total_items),
            (0, 64, 73)
        );
        assert!(detail.result.is_empty());
        assert_eq!(
            detail.items[1].tool.as_ref().unwrap().summary,
            "Read example.txt"
        );
        assert!(!String::from_utf8_lossy(&detail.encode_to_vec()).contains("Synthetic output"));
        let final_reply = app
            .clone()
            .oneshot(request(&format!("{path}?offset=64"), true))
            .await
            .unwrap();
        assert_eq!(final_reply.status(), StatusCode::OK);
        let final_body = to_bytes(final_reply.into_body(), 65_536).await.unwrap();
        let final_page = SessionSubagentDetail::decode(final_body).unwrap();
        assert_eq!(
            (
                final_page.offset,
                final_page.next_offset,
                final_page.total_items
            ),
            (64, 73, 73)
        );
        assert_eq!(final_page.items.len(), 9);
        assert_eq!(final_page.result, "Example observation");
        let other_path = SESSION_SUBAGENT_DETAIL_PATH
            .replace("{id}", &Uuid::new_v4().to_string())
            .replace("{agent_id}", &child_id);
        assert_eq!(
            app.oneshot(request(&other_path, true))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn quick_chat_requires_auth_and_keeps_unconfigured_chats_out_of_sessions() {
        let root =
            std::env::temp_dir().join(format!("beale-quick-chat-example-{}", Uuid::new_v4()));
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let payload = beale_contracts::v1::QuickChatTurnRequest {
            chat_id: String::new(),
            prompt: "Example question".to_owned(),
            workspace_id: String::new(),
        }
        .encode_to_vec();
        let request = Request::builder()
            .method("POST")
            .uri(QUICK_CHAT_TURNS_PATH)
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(payload.clone()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .method("POST")
            .uri(QUICK_CHAT_TURNS_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(payload))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::CONFLICT
        );
        let request = Request::builder()
            .method("POST")
            .uri(QUICK_CHAT_TURNS_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(
                beale_contracts::v1::QuickChatTurnRequest {
                    chat_id: String::new(),
                    prompt: "Example question".to_owned(),
                    workspace_id: Uuid::new_v4().to_string(),
                }
                .encode_to_vec(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        let request = Request::builder()
            .uri(SESSIONS_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let list = ListSessionsResponse::decode(body).unwrap();
        assert!(list.sessions.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn archived_quick_chat_can_be_loaded_without_provider_access() {
        let root = std::env::temp_dir().join(format!("beale-chat-example-{}", Uuid::new_v4()));
        let id = Uuid::new_v4().to_string();
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        db.append_new_quick_chat_turn(
            &SessionRow {
                agent_name: String::new(),
                id: id.clone(),
                workspace_id: quick_chat::WORKSPACE_ID.to_owned(),
                title: "Example chat".to_owned(),
                created_at_ms: 1,
                last_message_at_ms: 1,
            },
            &TurnRow {
                number: 1,
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                prompt: "Example question".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            "",
        )
        .unwrap();
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let request = Request::builder()
            .uri(format!("/v1/quick-chats/{id}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .uri(format!("/v1/quick-chats/{id}"))
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let detail = beale_contracts::v1::QuickChatDetail::decode(body).unwrap();
        assert_eq!(detail.chat_id, id);
        assert_eq!(detail.messages.len(), 2);
        let request = Request::builder()
            .uri(ARCHIVE_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.oneshot(request).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let entries = ListArchiveResponse::decode(body).unwrap().entries;
        assert_eq!(entries.len(), 1);
        assert!(entries[0].quick_chat);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn streamed_turn_reports_validation_failure_in_framed_event() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root).unwrap(),
        )
        .unwrap();
        let request = SubmitSessionTurnRequest {
            compute: None,
            swarm_max_agents: 0,
            workspace_id: Uuid::new_v4().to_string(),
            session_id: String::new(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            prompt: "Example prompt".to_owned(),
            reasoning_effort: ReasoningEffort::High as i32,
            goal_mode: false,
            goal_max_turns: 0,
            goal_max_duration_minutes: 0,
            repeat_preset: String::new(),
            agent_role: String::new(),
            time_limit_minutes: 0,
        };
        let request = Request::builder()
            .method("POST")
            .uri(SESSION_TURN_STREAM_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(request.encode_to_vec()))
            .unwrap();
        let reply = app.oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        assert_eq!(
            reply.headers()[header::CONTENT_TYPE],
            PROTOBUF_STREAM_CONTENT_TYPE
        );
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let size = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize;
        assert_eq!(body.len(), size + 4);
        let event = SessionStreamEvent::decode(&body[4..]).unwrap();
        assert_eq!(event.kind, SessionStreamKind::Failed as i32);
        assert_eq!(event.text, "Workspace or session is unavailable.");
    }

    #[tokio::test]
    async fn tool_detail_route_requires_auth_and_returns_bounded_pages() {
        let root = std::env::temp_dir().join(format!("beale-session-example-{}", Uuid::new_v4()));
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let db = HostDatabase::open(&root).unwrap();
        crate::features::migrate(&db).unwrap();
        let workspace_id = Uuid::new_v4().to_string();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: workspace_id.clone(),
            name: "Example".to_owned(),
            directory: workspace.to_string_lossy().into_owned(),
        }])
        .unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id,
            title: "Example".to_owned(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        let turn = TurnRow {
            number: 1,
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            prompt: "Read".to_owned(),
            answer: "Done".to_owned(),
            duration_ms: 3_456,
            internal_prompt: false,
        };
        let tool = ToolCallRow {
            id: Uuid::new_v4().to_string(),
            turn_number: 1,
            ordinal: 0,
            name: "read".to_owned(),
            summary: "Read example.txt".to_owned(),
            arguments: "{\"path\":\"example.txt\"}".to_owned(),
            output: "x".repeat(20_000),
            is_error: false,
            agent_role: "main".to_owned(),
            created_at_ms: 0,
        };
        db.append_turn_with_tools(&session, &turn, true, std::slice::from_ref(&tool))
            .unwrap();
        let app = router(
            "example-token".to_owned(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let path = SESSION_TOOL_DETAIL_PATH
            .replace("{id}", &session.id)
            .replace("{tool_id}", &tool.id);
        let request = Request::builder()
            .uri(format!("{path}?offset=0"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let request = Request::builder()
            .uri(format!("{path}?offset=0"))
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let page =
            SessionToolDetailPage::decode(to_bytes(response.into_body(), 100_000).await.unwrap())
                .unwrap();
        assert_eq!(page.output.len(), TOOL_PAGE_BYTES);
        assert_eq!(page.next_offset, TOOL_PAGE_BYTES as u64);
        assert_eq!(page.total_bytes, 20_000);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
