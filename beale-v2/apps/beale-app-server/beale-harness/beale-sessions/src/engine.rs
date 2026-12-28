//! The session turn engine: request validation, context and toolset assembly,
//! the provider and tool round loop, Goal Mode continuation, and persistence.
//!
//! The engine reports [`TurnError`] rather than HTTP status codes so routes,
//! automations share one typed failure contract.
//! HTTP handlers translate errors at the route boundary.

use super::*;

#[cfg(feature = "swarm")]
mod guest_session;
mod ports;

/// Why a turn could not run or complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnError {
    /// The request is malformed or names an unsupported option.
    Invalid,
    /// The workspace or session does not exist.
    NotFound,
    /// The session is busy or changed, a required feature is off, or history is full.
    Conflict,
    /// The provider failed before any activity could be saved.
    Provider,
    /// Host storage or another internal operation failed.
    Internal,
    /// An assignment or interrupted tool has no trustworthy outcome yet.
    Uncertain,
    /// This build does not include the selected compute or Subagents runtime.
    ComputeUnavailable,
    /// The selected guest compute needs operator setup before this turn can run.
    ComputeEndpoint,
    ComputePackage,
    ComputeShell,
    ComputeImage,
    ComputeBuild,
    ComputeBuildPythonPackage,
    InferenceAccess,
    /// Required startup files could not be staged; no target work was dispatched.
    StartupWorkspace,
}

impl TurnError {
    fn from_failed_event(status: StatusCode, message: &str) -> Self {
        if status == StatusCode::UNPROCESSABLE_ENTITY {
            for candidate in [
                Self::ComputeEndpoint,
                Self::ComputePackage,
                Self::ComputeShell,
                Self::ComputeImage,
                Self::ComputeBuild,
                Self::ComputeBuildPythonPackage,
                Self::InferenceAccess,
                Self::StartupWorkspace,
            ] {
                if candidate.message() == message {
                    return candidate;
                }
            }
        }
        Self::from(status)
    }
    pub(crate) fn status(self) -> StatusCode {
        match self {
            TurnError::Invalid => StatusCode::BAD_REQUEST,
            TurnError::NotFound => StatusCode::NOT_FOUND,
            TurnError::Conflict => StatusCode::CONFLICT,
            TurnError::Provider => StatusCode::BAD_GATEWAY,
            TurnError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            TurnError::Uncertain => StatusCode::PRECONDITION_FAILED,
            TurnError::ComputeUnavailable => StatusCode::NOT_IMPLEMENTED,
            TurnError::ComputeEndpoint
            | TurnError::ComputePackage
            | TurnError::ComputeShell
            | TurnError::ComputeImage
            | TurnError::ComputeBuild
            | TurnError::ComputeBuildPythonPackage
            | TurnError::InferenceAccess
            | TurnError::StartupWorkspace => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }

    /// A bounded, client-safe description.
    pub(crate) fn message(self) -> &'static str {
        match self {
            TurnError::Invalid => "The session request is invalid.",
            TurnError::NotFound => "Workspace or session is unavailable.",
            TurnError::Conflict => "Session changed or reached a turn or time limit.",
            TurnError::Provider => "The provider could not complete this turn.",
            TurnError::Internal => "Session request failed.",
            TurnError::Uncertain => {
                "Work is retained, but execution has an unknown outcome. Reconcile it before continuing."
            }
            TurnError::ComputeUnavailable => {
                "The selected compute or Subagents runtime is not available in this app-server build."
            }
            TurnError::ComputeEndpoint => {
                "The selected guest cannot reach the app server. Set BEALE_GUEST_PROXY_URL to a guest-reachable runner WebSocket URL."
            }
            TurnError::ComputePackage => {
                "The selected guest needs a runner package built for this app-server version and image platform. Rebuild and install the matching package."
            }
            TurnError::ComputeShell => {
                "The selected container needs Bash, sh, or zsh on Linux, or PowerShell on Windows."
            }
            TurnError::ComputeImage => {
                "The selected image is incompatible with its guest-runner package."
            }
            TurnError::ComputeBuild => {
                "The selected container Dockerfile failed to build on its app server. Run a Docker build of that Dockerfile to inspect the error."
            }
            TurnError::ComputeBuildPythonPackage => {
                "The selected container Dockerfile requests a Python package unavailable for this image. Check the pip install step and image architecture."
            }
            TurnError::InferenceAccess => {
                "Every selected inference server must be online and configured to access the selected model before starting a session."
            }
            TurnError::StartupWorkspace => {
                "Session startup could not load workspace metadata or stage required files. Check that the workspace, guidance, and plugin files are readable and within size limits, then retry."
            }
        }
    }
}

/// Save one atomic turn without replaying model inference or tools.
pub(crate) async fn save_checkpoint<T>(
    save: impl FnOnce() -> anyhow::Result<T>,
) -> Result<T, TurnError> {
    save().map_err(|error| {
        beale_host_log::error!("session checkpoint save failed: {error:#}");
        TurnError::Internal
    })
}

/// Shared host helpers (workspace registry, transcript loading, session detail)
/// still report status codes; the engine maps them to its own contract.
impl From<StatusCode> for TurnError {
    fn from(status: StatusCode) -> Self {
        match status {
            StatusCode::BAD_REQUEST => TurnError::Invalid,
            StatusCode::NOT_FOUND => TurnError::NotFound,
            StatusCode::CONFLICT => TurnError::Conflict,
            StatusCode::BAD_GATEWAY => TurnError::Provider,
            StatusCode::PRECONDITION_FAILED => TurnError::Uncertain,
            StatusCode::NOT_IMPLEMENTED => TurnError::ComputeUnavailable,
            _ => TurnError::Internal,
        }
    }
}

pub(crate) fn reasoning_effort_name(value: i32) -> Result<Option<&'static str>, TurnError> {
    match ReasoningEffort::try_from(value) {
        Ok(ReasoningEffort::Unspecified) => Ok(None),
        Ok(ReasoningEffort::None) => Ok(Some("none")),
        Ok(ReasoningEffort::Minimal) => Ok(Some("minimal")),
        Ok(ReasoningEffort::Low) => Ok(Some("low")),
        Ok(ReasoningEffort::Medium) => Ok(Some("medium")),
        Ok(ReasoningEffort::High) => Ok(Some("high")),
        Ok(ReasoningEffort::Xhigh) => Ok(Some("xhigh")),
        Ok(ReasoningEffort::Max) => Ok(Some("max")),
        Err(_) => Err(TurnError::Invalid),
    }
}

pub(crate) fn stop_requested(stop: &Option<watch::Receiver<bool>>) -> bool {
    stop.as_ref().is_some_and(|receiver| *receiver.borrow())
}

pub(crate) async fn until_stopped<F: Future>(
    future: F,
    stop: &mut Option<watch::Receiver<bool>>,
) -> Option<F::Output> {
    tokio::pin!(future);
    if let Some(receiver) = stop.as_mut() {
        tokio::select! {
            result = &mut future => Some(result),
            changed = receiver.changed() => {
                if changed.is_ok() && *receiver.borrow() {
                    None
                } else {
                    Some(future.await)
                }
            }
        }
    } else {
        Some(future.await)
    }
}

pub(crate) fn goal_signal_for_answer(
    answer: &str,
    signal: Option<beale_goals::Signal>,
) -> Option<beale_goals::Signal> {
    if answer.starts_with(INTERRUPTED_ANSWER)
        || answer == STOPPED_ANSWER
        || beale_agent_loop::answers::is_review_unavailable(answer)
    {
        None
    } else {
        signal.or(Some(beale_goals::Signal::Continue))
    }
}

pub(crate) async fn run_turn_named(
    state: SessionState,
    request: SubmitSessionTurnRequest,
    progress: Option<mpsc::Sender<SessionStreamEvent>>,
    stop: Option<watch::Receiver<bool>>,
    id: Uuid,
) -> Result<SessionDetail, TurnError> {
    let recovery = recovery::Recovery::admit(&state.db, &id.to_string(), &request)
        .map_err(|_| TurnError::Internal)?;
    recovery::start(&state, recovery.clone())
        .await
        .map_err(|_| TurnError::Internal)?;
    let mut cursor = 0;
    loop {
        if stop_requested(&stop) {
            state
                .db
                .with_connection(|db| {
                    db.execute(
                        "UPDATE session_recovery SET stopped=1 WHERE id=?1",
                        [&recovery.id],
                    )?;
                    Ok(())
                })
                .map_err(|_| TurnError::Internal)?;
            if let Some(sender) = state.turn_stops.lock().await.get(&id) {
                sender.send_replace(true);
            }
        }
        let (events, done) = recovery.events(cursor).map_err(|_| TurnError::Internal)?;
        for event in events {
            cursor += 1;
            if event.kind == SessionStreamKind::Completed as i32 {
                return event.detail.ok_or(TurnError::Internal);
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
                    .map_err(|_| TurnError::Internal)?;
                return Err(TurnError::from_failed_event(
                    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                    &event.text,
                ));
            }
            if let Some(tx) = &progress {
                let _ = tx.send(event).await;
            }
        }
        if done {
            return Err(TurnError::Internal);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

pub(crate) async fn run_recoverable(
    state: SessionState,
    progress: Option<mpsc::Sender<SessionStreamEvent>>,
    stop: Option<watch::Receiver<bool>>,
    recovery: &recovery::Recovery,
) -> Result<SessionDetail, TurnError> {
    let (mut request, mut automatic) = recovery.current().map_err(|_| TurnError::Internal)?;
    let lock = if request.session_id.is_empty() {
        Arc::new(Mutex::new(()))
    } else {
        session_lock(&state, &request.session_id).await
    };
    let _guard = lock.try_lock().map_err(|_| TurnError::Conflict)?;
    loop {
        let detail = if let Some(id) = recovery.committed().map_err(|_| TurnError::Internal)? {
            let (session, turns) = load_persisted(&state.db, parse_id(&id)?)?;
            self::detail(&state.db, &session, &turns)?
        } else {
            run_one_turn(
                &state,
                request.clone(),
                progress.clone(),
                automatic,
                &lock,
                stop.clone(),
                recovery,
            )
            .await?
        };
        if let Some(goal) = &detail.goal
            && goal.status == GoalStatus::Active as i32
        {
            let session_id = &detail.summary.as_ref().ok_or(TurnError::Internal)?.id;
            let time_limit_reached = time_limit::get(&state.db, session_id)
                .map_err(|_| TurnError::Internal)?
                .is_some_and(|limit| limit.soft(time_limit::now_ms()));
            if stop_requested(&stop) || time_limit_reached {
                let id = session_id;
                state
                    .db
                    .set_goal_status(id, GoalStatus::Paused as i32)
                    .map_err(|_| TurnError::Internal)?;
                let (session, turns) = load_persisted(&state.db, parse_id(id)?)?;
                return Ok(self::detail(&state.db, &session, &turns)?);
            }
            if let Some(tx) = &progress {
                let _ = tx
                    .send(SessionStreamEvent {
                        finding_score: None,
                        kind: SessionStreamKind::TurnCompleted as i32,
                        text: String::new(),
                        tool: None,
                        detail: Some(detail.clone()),
                        segment_index: 0,
                        ..Default::default()
                    })
                    .await;
            }
            prepare_goal_continuation(
                &mut request,
                &detail.summary.as_ref().ok_or(TurnError::Internal)?.id,
                &goal.objective,
            )?;

            automatic = true;
            recovery.next(&request).map_err(|_| TurnError::Internal)?;
            continue;
        }
        return Ok(detail);
    }
}

fn prepare_goal_continuation(
    request: &mut SubmitSessionTurnRequest,
    session_id: &str,
    objective: &str,
) -> Result<(), TurnError> {
    request.session_id = session_id.to_owned();
    request.prompt =
        beale_goals::continuation_prompt(objective).map_err(|_| TurnError::Internal)?;
    request.goal_mode = false;
    request.goal_max_turns = 0;
    request.goal_max_duration_minutes = 0;
    request.repeat_preset.clear();
    request.compute = None;
    request.time_limit_minutes = 0;
    request.swarm_max_agents = 0;
    Ok(())
}

/// Request fields resolved before any host state is read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ValidatedRequest {
    pub(super) provider: Provider,
    pub(super) mode: AuthMode,
    pub(super) reasoning_effort: Option<&'static str>,
}

/// Checks the request shape and resolves its provider, credential method, and
/// reasoning effort. Host-dependent checks (workspace, feature scope,
/// saved session) follow separately.
#[cfg(test)]
pub(super) fn validate_request(
    request: &SubmitSessionTurnRequest,
) -> Result<ValidatedRequest, TurnError> {
    validate_request_limit(request, 16_384)
}

fn validate_request_limit(
    request: &SubmitSessionTurnRequest,
    prompt_limit: usize,
) -> Result<ValidatedRequest, TurnError> {
    if request.prompt.trim().is_empty()
        || request.prompt.len() > prompt_limit
        || request.model.is_empty()
        || request.model.len() > 200
        || !request.model.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/')
        })
    {
        return Err(TurnError::Invalid);
    }
    let provider = match ProviderId::try_from(request.provider) {
        Ok(ProviderId::Openai) => Provider::OpenAi,
        Ok(ProviderId::Xai) => Provider::Xai,
        Ok(ProviderId::Anthropic) => Provider::Anthropic,
        Ok(ProviderId::Zai) => Provider::Zai,
        Ok(ProviderId::Openrouter) => Provider::OpenRouter,
        Ok(ProviderId::Custom) => Provider::Custom,
        _ => return Err(TurnError::Invalid),
    };
    let mode = match AuthMethod::try_from(request.method) {
        Ok(AuthMethod::Subscription) => AuthMode::Subscription,
        Ok(AuthMethod::ApiKey) => AuthMode::ApiKey,
        _ => return Err(TurnError::Invalid),
    };
    if provider == Provider::Custom && mode != AuthMode::ApiKey {
        return Err(TurnError::Invalid);
    }
    let reasoning_effort = reasoning_effort_name(request.reasoning_effort)?;
    if !request.goal_mode && (request.goal_max_turns != 0 || request.goal_max_duration_minutes != 0)
    {
        return Err(TurnError::Invalid);
    }
    if request.goal_max_turns > i64::MAX as u64
        || request.goal_max_duration_minutes > i64::MAX as u64 / 60_000
        || request.time_limit_minutes > time_limit::MAX_MINUTES
        || (!request.session_id.is_empty() && request.time_limit_minutes != 0)
        || (request.swarm_max_agents > 0
            && (request.swarm_max_agents > swarm_limit::MAX || !request.session_id.is_empty()))
    {
        return Err(TurnError::Invalid);
    }
    if !request.repeat_preset.is_empty()
        && (!request.session_id.is_empty()
            || !matches!(
                request.repeat_preset.as_str(),
                "minute" | "hour" | "day" | "week" | "month"
            ))
    {
        return Err(TurnError::Invalid);
    }
    Ok(ValidatedRequest {
        provider,
        mode,
        reasoning_effort,
    })
}

fn require_top_level_compute_route(
    compute: &beale_contracts::compute::Selection,
) -> Result<(), TurnError> {
    if cfg!(not(feature = "swarm"))
        && (compute.agent.is_some() || compute.lead.is_some() || compute.is_swarm())
    {
        return Err(TurnError::ComputeUnavailable);
    }
    Ok(())
}

/// Runtime state that decides which dynamic features apply to a turn.
struct DynamicFeatures<'a> {
    fleet_note: Option<&'a str>,
    goal_active: bool,
}

/// Scoped tool definitions and compact catalogs for one turn.
struct TurnCatalog {
    definitions: Vec<Value>,
    catalog: crate::catalog::Catalog,

    callable_plugins: HashSet<String>,
}

/// Builds the available catalogs; model-facing tool schemas are selected from
/// this scoped inventory after successful loader calls.
async fn assemble_catalog(
    state: &SessionState,
    workspace_id: &str,
    dynamic: &DynamicFeatures<'_>,
) -> Result<TurnCatalog, TurnError> {
    let _ = dynamic;
    let workspace_mode = state
        .db
        .registered_workspace_mode(workspace_id)
        .map_err(|_| TurnError::Internal)?;
    let mut definitions = definitions();
    definitions.push(crate::catalog::definition());
    definitions.push(beale_contracts::questions::definition());
    let mut catalog = crate::catalog::Catalog::default();

    for feature in features::native_features() {
        let profile = feature.for_mode(workspace_mode);
        let (enabled, tools, guidance): (bool, Vec<Value>, &str) = match feature.id {
            #[cfg(feature = "surfaces")]
            beale_surfaces::FEATURE_ID => (
                feature_applies(&state.db, feature.id, workspace_id)?,
                state
                    .research_mcp
                    .client(workspace_id)
                    .map_err(|_| TurnError::Internal)?
                    .definitions_for(feature.id)
                    .await
                    .map_err(|_| TurnError::Internal)?,
                "",
            ),
            #[cfg(feature = "findings")]
            beale_findings::FEATURE_ID => (
                feature_applies(&state.db, feature.id, workspace_id)?,
                state
                    .research_mcp
                    .client(workspace_id)
                    .map_err(|_| TurnError::Internal)?
                    .definitions_for(feature.id)
                    .await
                    .map_err(|_| TurnError::Internal)?,
                "",
            ),
            // Swarm tools require a durable agent identity from its coordinator.
            // Ordinary session turns are not implicitly converted into Swarms.
            #[cfg(feature = "swarm")]
            beale_swarm::FEATURE_ID => (false, Vec::new(), ""),
            beale_fleet::FEATURE_ID => (
                dynamic.fleet_note.is_some(),
                Vec::new(),
                dynamic.fleet_note.unwrap_or(""),
            ),
            beale_goals::FEATURE_ID => (dynamic.goal_active, vec![beale_goals::definition()], ""),

            _ => (
                feature_applies(&state.db, feature.id, workspace_id)?,
                profile.definitions,
                profile.guidance,
            ),
        };
        if !enabled || (tools.is_empty() && guidance.is_empty()) {
            continue;
        }
        let id = feature.id;
        catalog.entries.push(crate::catalog::Entry {
            kind: crate::catalog::Kind::Feature,
            plugin_manifest: None,
            id: id.into(),
            name: profile.name.into(),
            use_case: profile.use_case.into(),
            guidance: if id == beale_goals::FEATURE_ID {
                "Follow the active Goal Mode instructions in the system prompt.".into()
            } else {
                guidance.into()
            },
            tools: tools
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
                .collect(),
        });

        definitions.extend(tools);
    }
    let available_plugins = state.plugins.available(workspace_id).map_err(|error| {
        beale_host_log::error!("plugin directory failed: {error:#}");
        TurnError::Internal
    })?;
    let mut callable_plugins = HashSet::new();
    for plugin in &available_plugins {
        match state.plugins.snapshot(&plugin.name, workspace_id).await {
            Ok(snapshot) => {
                let has_tools = snapshot.manifest.has_tools;
                catalog.entries.push(crate::catalog::Entry {
                    kind: crate::catalog::Kind::Plugin,
                    plugin_manifest: Some(snapshot.manifest),
                    id: plugin.name.clone(),
                    name: plugin.name.clone(),
                    use_case: plugin.description.clone(),
                    guidance: String::new(),
                    tools: if has_tools {
                        vec!["plugin_call".into()]
                    } else {
                        Vec::new()
                    },
                });
                if has_tools {
                    callable_plugins.insert(plugin.name.clone());
                }
            }
            Err(error) => {
                beale_host_log::error!("plugin preparation failed: {error:#}");
            }
        }
    }
    if !callable_plugins.is_empty() {
        definitions.push(plugin_call_definition());
    }

    Ok(TurnCatalog {
        definitions,
        catalog,

        callable_plugins,
    })
}

pub(crate) async fn run_one_turn(
    state: &SessionState,
    request: SubmitSessionTurnRequest,
    progress: Option<mpsc::Sender<SessionStreamEvent>>,
    automatic: bool,
    lock: &Arc<Mutex<()>>,
    mut stop: Option<watch::Receiver<bool>>,
    recovery: &recovery::Recovery,
) -> Result<SessionDetail, TurnError> {
    let transcript_prompt = request.prompt.clone();
    let started = Instant::now();
    let _workspace_id = parse_id(&request.workspace_id)?;
    if !state.workspaces.contains(&request.workspace_id)? {
        return Err(TurnError::NotFound);
    }
    let ValidatedRequest {
        provider,
        mode,
        reasoning_effort,
    } = validate_request_limit(&request, 16_384)?;

    let (mut session, mut turns) = if request.session_id.is_empty() {
        let id = Uuid::new_v4();
        register_session_lock(state, &id.to_string(), lock).await;
        let created_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| TurnError::Internal)?
            .as_millis();
        (
            StoredSession {
                id: id.to_string(),
                workspace_id: request.workspace_id.clone(),
                title: title(&transcript_prompt),
                agent_name: String::new(),
                created_at_ms,
                last_message_at_ms: u64::try_from(created_at_ms)
                    .map_err(|_| TurnError::Internal)?,
            },
            Vec::new(),
        )
    } else {
        let id = parse_id(&request.session_id)?;
        let (session, turns) = load_persisted(&state.db, id)?;
        if session.workspace_id != request.workspace_id {
            return Err(TurnError::Conflict);
        }
        (session, turns)
    };
    session = recovery.seed(&session).map_err(|_| TurnError::Internal)?;
    register_session_lock(state, &session.id, lock).await;
    if request.session_id.is_empty() {
        swarm_limit::set_initial(
            &state.db,
            &session.id,
            if request.swarm_max_agents == 0 {
                swarm_limit::DEFAULT
            } else {
                request.swarm_max_agents
            },
        )
        .map_err(|_| TurnError::Internal)?;
    }
    let limit = if request.session_id.is_empty() {
        time_limit::set(
            &state.db,
            &session.id,
            session.created_at_ms,
            request.time_limit_minutes,
        )
        .map_err(|_| TurnError::Internal)?
    } else {
        time_limit::get(&state.db, &session.id).map_err(|_| TurnError::Internal)?
    };
    if limit.is_some_and(|limit| limit.soft(time_limit::now_ms()))
        && !request.session_id.is_empty()
        && !automatic
    {
        return Err(TurnError::Conflict);
    }
    let saved_compute = state
        .db
        .session_compute(&session.id)
        .map_err(|_| TurnError::Internal)?;
    let compute = request
        .compute
        .clone()
        .map(beale_contracts::compute::Selection::try_from)
        .transpose()
        .map_err(|_| TurnError::Invalid)?
        .unwrap_or_else(|| saved_compute.clone());
    require_top_level_compute_route(&compute)?;
    if !request.session_id.is_empty() && compute != saved_compute {
        return Err(TurnError::Conflict);
    }
    if request.session_id.is_empty()
        && state
            .db
            .session(&session.id)
            .map_err(|_| TurnError::Internal)?
            .is_none()
    {
        crate::inference_routing::preflight(
            state,
            &compute,
            &beale_contracts::inference_route::ModelCheck {
                provider: request.provider,
                method: request.method,
                model: request.model.clone(),
                research_mode: state
                    .db
                    .registered_workspace_mode(&session.workspace_id)
                    .map_err(|_| TurnError::Internal)?,
            },
        )
        .await
        .map_err(|_| TurnError::InferenceAccess)?;
    }
    let compute_commit = beale_storage::compute::SelectionCommit::admit(
        &state.db,
        &session.workspace_id,
        compute.clone(),
    )
    .map_err(|error| {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::InvalidInput)
        {
            TurnError::Conflict
        } else {
            TurnError::Internal
        }
    })?;
    {
        session.agent_name = state
            .db
            .ensure_session_agent_name(&session.workspace_id, &session.id)
            .map_err(|_| TurnError::Internal)?;
    }
    let next_turn_number = turns.last().map_or(Ok(1), |turn| {
        turn.number.checked_add(1).ok_or(TurnError::Conflict)
    })?;
    let work_clock = recovery
        .start_work_clock(next_turn_number)
        .map_err(|_| TurnError::Internal)?;

    #[cfg(feature = "swarm")]
    if compute.agent.is_some() || compute.is_swarm() {
        return guest_session::run(
            state,
            request,
            progress,
            stop,
            recovery,
            session,
            turns,
            compute,
            compute_commit,
            provider,
            mode,
            next_turn_number,
            automatic,
            &work_clock,
        )
        .await;
    }

    let persisted_goal = saved_goal(&state.db, &session.id).map_err(|_| TurnError::Internal)?;
    let mut goal = persisted_goal;

    if let Some(saved) = &goal
        && (saved.turns_used < 0
            || saved.active_ms < 0
            || saved.max_turns < 0
            || saved.max_duration_minutes < 0
            || !matches!(
                GoalStatus::try_from(saved.status),
                Ok(GoalStatus::Active
                    | GoalStatus::Complete
                    | GoalStatus::Waiting
                    | GoalStatus::Paused)
            ))
    {
        return Err(TurnError::Internal);
    }
    {
        if request.goal_mode && !turns.is_empty() {
            return Err(TurnError::Invalid);
        }
        if request.goal_mode && turns.is_empty() {
            goal = Some(GoalRow {
                session_id: session.id.clone(),
                objective: request.prompt.clone(),
                status: GoalStatus::Active as i32,
                turns_used: 0,
                required_state: String::new(),
                max_turns: request.goal_max_turns as i64,
                max_duration_minutes: request.goal_max_duration_minutes as i64,
                active_ms: 0,
            });
        } else if !automatic
            && let Some(goal) = goal.as_mut()
            && matches!(
                GoalStatus::try_from(goal.status),
                Ok(GoalStatus::Waiting | GoalStatus::Paused)
            )
        {
            let limits = beale_goals::Limits {
                max_turns: goal.max_turns as u64,
                max_duration_minutes: goal.max_duration_minutes as u64,
            };
            if !limits.reached(goal.turns_used as u64, goal.active_ms as u64) {
                goal.status = GoalStatus::Active as i32;
                goal.required_state.clear();
            }
        }
    }
    let goal_active = goal
        .as_ref()
        .is_some_and(|goal| goal.status == GoalStatus::Active as i32);
    let model_prompts = state
        .db
        .session_model_prompts(&session.id)
        .map_err(|_| TurnError::Internal)?;
    let mut messages = Vec::with_capacity(turns.len() * 2 + 1);
    for turn in &turns {
        messages.push(TextMessage {
            role: TextRole::User,
            text: model_prompts
                .get(&turn.number)
                .unwrap_or(&turn.prompt)
                .clone(),
        });
        messages.push(TextMessage {
            role: TextRole::Assistant,
            text: turn.answer.clone(),
        });
    }
    messages.push(TextMessage {
        role: TextRole::User,
        text: request.prompt.clone(),
    });

    let history_bytes = messages
        .iter()
        .map(|message| message.text.len())
        .sum::<usize>();
    if history_bytes.saturating_add(INTERRUPTED_ANSWER.len()) > MAX_HISTORY_BYTES {
        return Err(TurnError::Conflict);
    }
    let workspace = state.workspaces.directory(&request.workspace_id)?;

    let workspace_details = state.workspaces.details_for_host(&request.workspace_id)?;

    // The VM inventory starts a PowerShell process; skip it unless some VM
    // setting can allow commands at all.
    let fleet_prompt_note = if fleet_vm_may_run(&state.db)? {
        beale_fleet::machine_prompt_note(&state.db, &request.workspace_id)
            .await
            .map_err(|_| TurnError::Internal)?
    } else {
        None
    };

    let mut input = input_messages(&messages);
    let reuse_prior_context = turns.last().is_some_and(|turn| {
        turn.provider == request.provider
            && turn.method == request.method
            && turn.model == request.model
            && !turn.answer.starts_with(INTERRUPTED_ANSWER)
    });

    let saved_context = state
        .db
        .provider_context(&session.id)
        .map_err(|_| TurnError::Internal)?;
    let reuse_saved_context = provider == Provider::OpenAi && reuse_prior_context;

    if reuse_saved_context && let Some(saved) = saved_context {
        let mut previous: Vec<Value> =
            serde_json::from_str(&saved).map_err(|_| TurnError::Internal)?;
        if provider == Provider::OpenAi {
            close_unanswered_openai_calls(&mut previous);
        }
        if provider != Provider::OpenAi {
            previous.retain(|item| item.get("role").and_then(Value::as_str) != Some("system"));
        }
        previous.push(json!({"role":"user","content":request.prompt}));
        input = previous;
    }
    let goal_section = goal.as_ref().filter(|_| goal_active).map(|goal| {
        beale_goals::system_section(
            beale_goals::Limits {
                max_turns: goal.max_turns as u64,
                max_duration_minutes: goal.max_duration_minutes as u64,
            },
            goal.turns_used as u64,
            goal.active_ms as u64,
        )
    });
    // Saved provider context can reference earlier turns' files, so turns
    // share the session's tree; archiving and the startup sweep remove it.
    let agent_files = Arc::new(AgentFiles::for_session(&session.id).map_err(|error| {
        beale_host_log::error!("agent files failed: {error:#}");
        TurnError::Internal
    })?);
    let redactor = Arc::new(tool_runtime::host_redactor(state));
    let TurnCatalog {
        definitions,
        catalog,

        callable_plugins,
    } = assemble_catalog(
        state,
        &request.workspace_id,
        &DynamicFeatures {
            fleet_note: fleet_prompt_note.as_deref(),
            goal_active,
        },
    )
    .await?;
    let catalog_section = catalog.prompt();

    let mode_section =
        system_prompt::workspace_mode(&workspace_details).map_err(|_| TurnError::Internal)?;
    let execution_tools = system_prompt::execution_tools(&definitions);
    let sections = [
        execution_tools.as_str(),
        catalog_section.as_str(),
        mode_section.as_str(),
        goal_section.as_deref().unwrap_or_default(),
    ];
    let system = system_prompt::load(state.workspaces.root(), &sections).map_err(|error| {
        beale_host_log::error!("session system prompt failed: {error:#}");
        TurnError::Internal
    })?;

    if !request.agent_role.is_empty() {
        return Err(TurnError::Invalid);
    }

    let active_model = SessionModel {
        node_id: "main".to_owned(),
        provider: request.provider,
        method: request.method,
        model: request.model.clone(),
    };

    #[allow(unused_mut)]
    let mut system = system;
    {
        system.push_str(&format!(
            "\n\nMain research agent name: {}. Session identity: {}. Use this stable name when identifying yourself as an author.",
            session.agent_name, session.id
        ));
    }

    if provider != Provider::OpenAi {
        input.insert(0, json!({"role":"system","content":system}));
    }
    // Title inference has its own bounded call and runs alongside the first
    // research turn. A title provider failure leaves the prompt fallback.
    let title_research_mode = state
        .db
        .registered_workspace_mode(&session.workspace_id)
        .map_err(|_| TurnError::Internal)?;
    let title_request = (next_turn_number == 1).then(|| session_title::TitleRequest {
        client: state.provider.clone(),
        credentials: state.credentials.clone(),
        provider,
        mode,
        model: request.model.clone(),
        research_mode: title_research_mode,
        prompt: transcript_prompt.clone(),
        recovery: recovery.clone(),
        session_id: session.id.clone(),
    });
    // The shared agent loop owns rounds, retries, call replay, and endings;
    // the engine ports stream progress and collect rows for one commit.
    let loop_config = beale_agent_loop::LoopConfig::session(provider == Provider::Anthropic);
    let mut loop_state =
        beale_agent_loop::LoopState::new(beale_providers::message_format(provider, mode), input);
    #[cfg(feature = "surfaces")]
    let _surface_activity = state
        .surface_activity
        .start_session(&request.workspace_id, &session.id);
    let mut ports = ports::EnginePorts {
        recovery,
        state,
        workspace_id: &request.workspace_id,
        session_id: &session.id,
        current_user_prompt: (!automatic).then_some(transcript_prompt.as_str()),
        provider,
        mode,
        active_model: &active_model,
        definitions: &definitions,
        catalog: &catalog,
        system: &system,
        reasoning_effort,
        workspace: &workspace,
        callable_plugins: &callable_plugins,
        redactor: &redactor,
        agent_files: &agent_files,
        progress: progress.clone(),
        stop: stop.take(),
        goal_active,
        next_turn_number,
        started,
        elapsed_before_ms: 0,
        openai_connection: OpenAiConnection::default(),
        goal_signal: None,
        tool_rows: Vec::new(),
        reasoning_rows: Vec::new(),
        commentary_rows: Vec::new(),
        model_usage: Vec::new(),
        segment_index: 0,
        call_started: Instant::now(),
    };
    if let Some(saved) = recovery.load().map_err(|_| TurnError::Internal)? {
        loop_state = saved.state.clone();
        ports.restore(saved);
    }
    recovery
        .save(&ports.snapshot(&loop_state))
        .map_err(|_| TurnError::Internal)?;
    let (finished, generated_title) = {
        let main_turn = beale_agent_loop::run(&mut loop_state, &loop_config, &mut ports);
        tokio::pin!(main_turn);
        let title = async {
            match title_request {
                Some(request) => session_title::generate_and_seed(request).await,
                None => None,
            }
        };
        tokio::pin!(title);
        tokio::select! {
            result = &mut main_turn => {
                let generated = if result.is_ok() {
                    if let Some(limit) = limit {
                        let remaining_ms = limit.hard_ms.saturating_sub(time_limit::now_ms());
                        tokio::time::timeout(
                            std::time::Duration::from_millis(remaining_ms as u64),
                            &mut title,
                        ).await.ok().flatten()
                    } else {
                        title.await
                    }
                } else { None };
                (result, generated)
            }
            generated = &mut title => {
                let result = main_turn.await;
                (result, generated)
            },
        }
    };
    let elapsed_ms = work_clock.elapsed();
    let ports::EnginePorts {
        stop: loop_stop,
        goal_signal,
        tool_rows,
        reasoning_rows,
        commentary_rows,
        model_usage,
        ..
    } = ports;
    stop = loop_stop;
    let mut input = loop_state.input;
    let child_turns = Vec::<ChildTurnRow>::new();

    let mut answer = match finished {
        Ok(finished) => finished.answer,
        Err(beale_agent_loop::LoopError::Provider { message }) => {
            recovery
                .failure_message(&message)
                .map_err(|_| TurnError::Internal)?;
            keep_unsaved_usage(&state.db, &session.id, &model_usage);
            return Err(TurnError::Provider);
        }
        Err(
            beale_agent_loop::LoopError::InvalidCall
            | beale_agent_loop::LoopError::ProviderExhausted { .. },
        ) => {
            keep_unsaved_usage(&state.db, &session.id, &model_usage);
            return Err(TurnError::Provider);
        }
        Err(beale_agent_loop::LoopError::Port(error)) => {
            beale_host_log::error!("session turn failed: {error:#}");
            return Err(if error.downcast_ref::<recovery::Uncertain>().is_some() {
                TurnError::Uncertain
            } else {
                TurnError::Internal
            });
        }
    };
    // The shared loop already rejected an empty answer; only the session's
    // history boundary remains to check.
    if history_bytes.saturating_add(answer.len()) > MAX_HISTORY_BYTES {
        if tool_rows.is_empty() {
            if let Some(tx) = &progress {
                let _ = tx
                    .send(SessionStreamEvent {
                        finding_score: None,
                        turn_number: 0,
                        kind: SessionStreamKind::Failed as i32,
                        sleep: None,
                        text: "The provider answer exceeded this session's history limit."
                            .to_owned(),
                        tool: None,
                        detail: None,
                        segment_index: 0,
                        agent_role: active_model.node_id.clone(),
                        tool_detail: None,
                        usage_delta: None,
                        subagent_id: String::new(),
                        subagent: None,
                    })
                    .await;
            }
            keep_unsaved_usage(&state.db, &session.id, &model_usage);
            return Err(TurnError::Provider);
        }
        answer = beale_agent_loop::answers::interrupted(
            "The provider answer exceeded the session history boundary.",
        );
    }
    if let Some(goal) = goal.as_mut().filter(|_| goal_active) {
        goal.turns_used = goal.turns_used.checked_add(1).ok_or(TurnError::Conflict)?;
        goal.active_ms = goal.active_ms.saturating_add(
            i64::try_from(elapsed_ms.min(i64::MAX as u64)).map_err(|_| TurnError::Internal)?,
        );
        let signal = goal_signal_for_answer(&answer, goal_signal);
        match beale_goals::after_turn(
            signal,
            goal.turns_used as u64,
            goal.active_ms as u64,
            beale_goals::Limits {
                max_turns: goal.max_turns as u64,
                max_duration_minutes: goal.max_duration_minutes as u64,
            },
        ) {
            beale_goals::Outcome::Active => {}
            beale_goals::Outcome::Complete => goal.status = GoalStatus::Complete as i32,
            beale_goals::Outcome::Waiting(required) => {
                goal.status = GoalStatus::Waiting as i32;
                goal.required_state = required;
            }
            beale_goals::Outcome::Paused => goal.status = GoalStatus::Paused as i32,
        }
        if stop_requested(&stop) && goal.status == GoalStatus::Active as i32 {
            goal.status = GoalStatus::Paused as i32;
        }
    }
    session.last_message_at_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| TurnError::Internal)?
            .as_millis(),
    )
    .map_err(|_| TurnError::Internal)?;
    turns.push(StoredTurn {
        prompt_at_ms: work_clock.prompt_at_ms,
        completed_at_ms: session.last_message_at_ms,
        number: next_turn_number,
        provider: active_model.provider,
        method: active_model.method,
        model: active_model.model.clone(),
        prompt: transcript_prompt,
        answer,
        duration_ms: elapsed_ms,
        internal_prompt: automatic,
        agent_role: active_model.node_id.clone(),
    });
    let repeat_preset = request.repeat_preset;
    let automation_options = AutomationOptions {
        reasoning_effort: request.reasoning_effort,
        goal_mode: request.goal_mode,
        goal_max_turns: request.goal_max_turns,
        goal_max_duration_minutes: request.goal_max_duration_minutes,
    };
    let latest = turns.last().ok_or(TurnError::Internal)?;

    if provider == Provider::OpenAi {
        close_unanswered_openai_calls(&mut input);
    }

    // Without a saved context the previous one is retired and the next turn
    // starts again from the trimmed text history.
    let provider_context_json =
        if provider == Provider::OpenAi && !latest.answer.starts_with(INTERRUPTED_ANSWER) {
            saved_provider_context(&input)?
        } else {
            None
        };
    if let Some(generated) = generated_title {
        session.title = generated;
    }
    let session_row = SessionRow {
        agent_name: String::new(),
        id: session.id.clone(),
        workspace_id: session.workspace_id.clone(),
        title: session.title.clone(),
        created_at_ms: i64::try_from(session.created_at_ms).map_err(|_| TurnError::Internal)?,
        last_message_at_ms: i64::try_from(session.last_message_at_ms)
            .map_err(|_| TurnError::Internal)?,
    };
    let goal_commit = goal.as_ref().map(beale_goals::GoalCommit);

    let agent_role = None;

    save_checkpoint(|| {
        // Which extensions apply depends on the compiled features.
        let candidates: Vec<Option<&dyn beale_storage::TurnExtension>> = vec![
            Some(&compute_commit),
            Some(recovery),
            goal_commit
                .as_ref()
                .map(|commit| commit as &dyn beale_storage::TurnExtension),
        ];
        let extensions: Vec<&dyn beale_storage::TurnExtension> =
            candidates.into_iter().flatten().collect();

        state.db.append_turn_with_metadata(
            &session_row,
            &TurnRow {
                number: next_turn_number,
                provider: latest.provider,
                method: latest.method,
                model: latest.model.clone(),
                prompt: latest.prompt.clone(),
                answer: latest.answer.clone(),
                duration_ms: i64::try_from(latest.duration_ms)?,
                internal_prompt: latest.internal_prompt,
            },
            next_turn_number == 1,
            TurnActivity {
                tools: &tool_rows,
                reasoning: &reasoning_rows,
                commentary: &commentary_rows,
            },
            (!repeat_preset.is_empty()).then_some((repeat_preset.as_str(), automation_options)),
            TurnMetadata {
                prompt_at_ms: i64::try_from(latest.prompt_at_ms)?,
                model_prompt: None,
                provider_context_json: provider_context_json.as_deref(),
                agent_role,
                model_usage: Some(&model_usage),
                child_turns: &child_turns,
                extensions: &extensions,
            },
        )
    })
    .await?;

    trim_recent_turns(&mut turns);
    detail(&state.db, &session, &turns).map_err(|error| error.into())
}

/// Largest replayable provider context saved for the next turn. Both OpenAI
/// authentication paths support backend compaction. This separate storage
/// bound rebuilds oversized replay context from trimmed text history.
const MAX_SAVED_PROVIDER_CONTEXT_BYTES: usize = 2 * MAX_RECENT_HISTORY_BYTES;

/// The encoded OpenAI context to replay next turn, or `None` when it would
/// exceed [`MAX_SAVED_PROVIDER_CONTEXT_BYTES`].
fn saved_provider_context(input: &[Value]) -> Result<Option<String>, TurnError> {
    let encoded =
        serde_json::to_string(&compact_openai_context(input)).map_err(|_| TurnError::Internal)?;
    Ok((encoded.len() <= MAX_SAVED_PROVIDER_CONTEXT_BYTES).then_some(encoded))
}

/// Keeps the billed usage of a turn that ends without a saved turn row.
/// Best effort: the turn's own failure is what the caller reports.
fn keep_unsaved_usage(db: &HostDatabase, session_id: &str, usage: &[ModelUsageRow]) {
    if let Err(error) = db.record_unsaved_turn_usage(session_id, usage) {
        beale_host_log::error!("unsaved turn usage could not be recorded: {error:#}");
    }
}

/// Inventory is needed only when at least one registered VM is enabled.
fn fleet_vm_may_run(db: &HostDatabase) -> Result<bool, TurnError> {
    db.with_connection(|connection| {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'fleet_vm_settings')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(false);
        }
        Ok(connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM fleet_vm_settings WHERE enabled = 1)",
            [],
            |row| row.get(0),
        )?)
    })
    .map_err(|_| TurnError::Internal)
}

struct SessionModel {
    node_id: String,
    provider: i32,
    method: i32,
    model: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "findings", feature = "surfaces"))]
    #[tokio::test]
    async fn loading_findings_from_mcp_does_not_expose_research_map_tools() {
        let (root, state, recovery) = crate::recovery::registered_fixture_for_mode(
            beale_contracts::workspace_mode::WorkspaceMode::History,
        )
        .await;
        let workspace = recovery.current().unwrap().0.workspace_id;
        let turn = assemble_catalog(
            &state,
            &workspace,
            &DynamicFeatures {
                fleet_note: None,
                goal_active: false,
            },
        )
        .await
        .unwrap();
        let output = turn
            .catalog
            .load(
                &state,
                &workspace,
                "session-example",
                false,
                json!({"kind":"feature","id":beale_findings::FEATURE_ID}),
            )
            .await
            .unwrap();
        let loaded =
            crate::catalog::loaded(std::iter::once((crate::catalog::LOAD, output.as_str())));
        let visible = turn.catalog.visible(&turn.definitions, &loaded);
        assert!(
            visible
                .iter()
                .any(|tool| tool["name"] == "research_findings_read")
        );
        assert!(!visible.iter().any(|tool| {
            tool["name"]
                .as_str()
                .unwrap_or_default()
                .starts_with("research_map_")
        }));
        assert_eq!(
            serde_json::from_str::<Value>(&output).unwrap()["guidance"],
            beale_findings::research::GUIDANCE
        );
        state
            .db
            .set_feature_enabled(beale_findings::FEATURE_ID, false)
            .unwrap();
        let turn = assemble_catalog(
            &state,
            &workspace,
            &DynamicFeatures {
                fleet_note: None,
                goal_active: false,
            },
        )
        .await
        .unwrap();
        assert!(
            !turn
                .catalog
                .entries
                .iter()
                .any(|entry| entry.id == beale_findings::FEATURE_ID)
        );
        assert!(
            turn.catalog
                .entries
                .iter()
                .any(|entry| entry.id == beale_surfaces::FEATURE_ID)
        );
        drop(recovery);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn ordinary_catalog_respects_scope_and_defers_feature_schemas() {
        let root =
            std::env::temp_dir().join(format!("beale-catalog-turn-example-{}", Uuid::new_v4()));
        let state = build_state(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        state
            .db
            .replace_workspaces(&[beale_storage::WorkspaceRow {
                id: "workspace-example".into(),
                name: "Example".into(),
                directory: "example-directory".into(),
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            }])
            .unwrap();
        for active in [false, true] {
            let turn = assemble_catalog(
                &state,
                "workspace-example",
                &DynamicFeatures {
                    fleet_note: None,
                    goal_active: active,
                },
            )
            .await
            .unwrap();
            let initial = turn.catalog.visible(&turn.definitions, &HashSet::new());
            assert!(
                initial
                    .iter()
                    .any(|tool| tool["name"] == crate::catalog::LOAD)
            );
            assert!(
                !initial
                    .iter()
                    .any(|tool| tool["name"] == beale_goals::TOOL_NAME)
            );
            assert_eq!(
                turn.catalog
                    .entries
                    .iter()
                    .any(|entry| entry.id == beale_goals::FEATURE_ID),
                active
            );
            assert!(
                !turn
                    .catalog
                    .prompt()
                    .contains(beale_goals::PROMPT_EXTENSION)
            );
        }
        #[cfg(feature = "webfetch")]
        {
            state
                .db
                .set_extension_scope("feature", beale_webfetch::FEATURE_ID, false, &[])
                .unwrap();
            let turn = assemble_catalog(
                &state,
                "workspace-example",
                &DynamicFeatures {
                    fleet_note: None,
                    goal_active: false,
                },
            )
            .await
            .unwrap();
            assert!(
                !turn
                    .catalog
                    .entries
                    .iter()
                    .any(|entry| entry.id == beale_webfetch::FEATURE_ID)
            );
            assert!(
                !turn
                    .definitions
                    .iter()
                    .any(|tool| tool["name"] == "web_search")
            );
            assert!(
                turn.catalog
                    .load(
                        &state,
                        "workspace-example",
                        "session-example",
                        false,
                        json!({"kind":"feature","id":beale_webfetch::FEATURE_ID})
                    )
                    .await
                    .is_err()
            );
        }
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn guest_setup_errors_are_terminal_and_keep_their_messages() {
        for error in [
            TurnError::ComputeEndpoint,
            TurnError::ComputePackage,
            TurnError::ComputeShell,
            TurnError::ComputeImage,
            TurnError::ComputeBuild,
            TurnError::ComputeBuildPythonPackage,
            TurnError::StartupWorkspace,
        ] {
            assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(
                TurnError::from_failed_event(error.status(), error.message()),
                error
            );
        }
    }

    #[test]
    fn saved_provider_context_is_bounded_after_compaction() {
        let small = vec![
            json!({"role":"user","content":"Older synthetic task"}),
            json!({"type":"compaction","encrypted_content":"opaque-example"}),
            json!({"role":"user","content":"Synthetic task"}),
        ];
        let saved: Value =
            serde_json::from_str(&saved_provider_context(&small).unwrap().unwrap()).unwrap();
        assert_eq!(saved.as_array().unwrap().len(), 2);
        assert_eq!(saved[0]["type"], "compaction");
        // Uncompacted growth past the bound is not replayed; the next turn
        // rebuilds from text history.
        let grown: Vec<Value> = (0..3)
            .map(|_| json!({"type":"function_call_output","call_id":"call-example","output":"x".repeat(MAX_SAVED_PROVIDER_CONTEXT_BYTES / 2)}))
            .collect();
        assert_eq!(saved_provider_context(&grown).unwrap(), None);
        // A compaction item after the growth brings it back under the bound.
        let mut compacted = grown;
        compacted.push(json!({"type":"compaction","encrypted_content":"opaque-example"}));
        assert!(saved_provider_context(&compacted).unwrap().is_some());
    }

    #[test]
    fn fleet_vm_inventory_is_needed_only_when_a_registered_vm_is_enabled() {
        let root = std::env::temp_dir().join(format!("beale-vm-gate-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        assert!(!fleet_vm_may_run(&db).unwrap());
        db.with_connection(|connection| {
            connection.execute_batch(
                "CREATE TABLE fleet_vm_settings (vm_id TEXT PRIMARY KEY, enabled INTEGER NOT NULL,
                     all_workspaces INTEGER NOT NULL);
                 INSERT INTO fleet_vm_settings VALUES ('hyper-v:example-a', 0, 1);
                 INSERT INTO fleet_vm_settings VALUES ('hyper-v:example-b', 0, 1);",
            )?;
            Ok(())
        })
        .unwrap();
        assert!(!fleet_vm_may_run(&db).unwrap());
        db.with_connection(|connection| {
            connection.execute(
                "UPDATE fleet_vm_settings SET enabled = 1 WHERE vm_id = 'hyper-v:example-a'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert!(fleet_vm_may_run(&db).unwrap());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn example_request() -> SubmitSessionTurnRequest {
        SubmitSessionTurnRequest {
            workspace_id: Uuid::new_v4().to_string(),
            prompt: "Inspect the example module".to_owned(),
            model: "example-model".to_owned(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            ..Default::default()
        }
    }

    #[test]
    fn request_validation_resolves_provider_mode_and_effort() {
        let mut request = example_request();
        request.reasoning_effort = ReasoningEffort::High as i32;
        assert_eq!(
            validate_request(&request),
            Ok(ValidatedRequest {
                provider: Provider::OpenAi,
                mode: AuthMode::ApiKey,
                reasoning_effort: Some("high"),
            })
        );
    }

    #[test]
    fn session_time_limit_is_optional_and_first_turn_only() {
        let mut request = example_request();
        assert!(validate_request(&request).is_ok());
        request.time_limit_minutes = 30;
        assert!(validate_request(&request).is_ok());
        request.session_id = Uuid::new_v4().to_string();
        assert_eq!(validate_request(&request), Err(TurnError::Invalid));
        request.session_id.clear();
        request.time_limit_minutes = time_limit::MAX_MINUTES + 1;
        assert_eq!(validate_request(&request), Err(TurnError::Invalid));
    }

    #[test]
    fn session_swarm_max_is_bounded_and_first_turn_only() {
        let mut request = example_request();
        request.swarm_max_agents = 20;
        assert!(validate_request(&request).is_ok());
        request.swarm_max_agents = swarm_limit::MAX + 1;
        assert_eq!(validate_request(&request), Err(TurnError::Invalid));
        request.swarm_max_agents = 20;
        request.session_id = Uuid::new_v4().to_string();
        assert_eq!(validate_request(&request), Err(TurnError::Invalid));
    }

    #[test]
    fn goal_continuation_drops_first_turn_only_options() {
        let mut request = example_request();
        request.goal_mode = true;
        request.swarm_max_agents = 30;
        request.time_limit_minutes = 15;
        request.compute = Some(beale_contracts::compute::Selection::default().into());
        assert!(validate_request(&request).is_ok());

        let session_id = Uuid::new_v4().to_string();
        prepare_goal_continuation(&mut request, &session_id, "Synthetic objective").unwrap();
        assert_eq!(request.session_id, session_id);
        assert!(validate_request(&request).is_ok());
        assert!(!request.goal_mode);
        assert!(request.compute.is_none());
        assert_eq!(request.swarm_max_agents, 0);
        assert_eq!(request.time_limit_minutes, 0);
    }

    #[test]
    fn top_level_guest_route_requires_compiled_runner_support() {
        use beale_contracts::compute::{Selection, SwarmConfiguration};
        assert!(require_top_level_compute_route(&Selection::default()).is_ok());
        for selection in [
            Selection {
                agent: Some(Uuid::new_v4()),
                swarm_configuration: Some(SwarmConfiguration::None),
                ..Default::default()
            },
            Selection {
                swarm_configuration: Some(SwarmConfiguration::Subagents),
                ..Default::default()
            },
            Selection {
                lead: Some(Uuid::new_v4()),
                swarm_configuration: Some(SwarmConfiguration::Subagents),
                ..Default::default()
            },
        ] {
            assert_eq!(
                require_top_level_compute_route(&selection),
                if cfg!(feature = "swarm") {
                    Ok(())
                } else {
                    Err(TurnError::ComputeUnavailable)
                }
            );
        }
    }

    #[test]
    fn request_validation_rejects_malformed_requests_before_host_reads() {
        let invalid: [fn(&mut SubmitSessionTurnRequest); 8] = [
            |request| request.prompt = "  ".to_owned(),
            |request| request.model = "example model".to_owned(),
            |request| request.provider = 99,
            |request| request.method = 99,
            |request| {
                request.provider = ProviderId::Custom as i32;
                request.method = AuthMethod::Subscription as i32;
            },
            |request| request.goal_max_turns = 3,
            |request| request.repeat_preset = "fortnight".to_owned(),
            |request| request.reasoning_effort = 99,
        ];
        for change in invalid {
            let mut request = example_request();
            change(&mut request);
            assert_eq!(validate_request(&request), Err(TurnError::Invalid));
        }
    }

    #[test]
    fn turn_errors_round_trip_through_route_status_codes() {
        for error in [
            TurnError::Invalid,
            TurnError::NotFound,
            TurnError::Conflict,
            TurnError::Provider,
            TurnError::Internal,
            TurnError::ComputeUnavailable,
        ] {
            assert_eq!(TurnError::from(error.status()), error);
            assert!(!error.message().is_empty());
        }
        assert_eq!(TurnError::from(StatusCode::FORBIDDEN), TurnError::Internal);
    }
}
