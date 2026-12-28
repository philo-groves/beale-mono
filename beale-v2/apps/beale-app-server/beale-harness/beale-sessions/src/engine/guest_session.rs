//! Durable top-level assigned turns executed on the host or selected guest.
use super::*;
use crate::runner::Profile;
use beale_contracts::{
    agent_state::{LoopState, Phase},
    compute::Selection,
    runner::{
        Assignment, Checkpoint, Control, GuestOs, InferenceResult, Lease, Progress, ProgressUpdate,
        Purpose, Request as RunnerRequest, Response as RunnerResponse,
    },
    swarm::{AgentStatus, FlowId},
};
use beale_storage::rusqlite::{OptionalExtension, params};
use std::time::Duration;

fn internal(error: impl std::fmt::Display) -> TurnError {
    beale_host_log::error!("guest session failed: {error}");
    TurnError::Internal
}
fn runner_assignment_error(error: anyhow::Error) -> TurnError {
    if crate::runner::is_stale_lease(&error) {
        beale_host_log::error!(
            "runner assignment lease is stale; execution requires reconciliation: {error:#}"
        );
        TurnError::Uncertain
    } else {
        internal(error)
    }
}
fn compute_error(error: anyhow::Error) -> TurnError {
    if let Some(setup) = error.downcast_ref::<crate::swarm::SetupError>() {
        beale_host_log::error!("guest compute setup failed: {setup}");
        return match setup {
            crate::swarm::SetupError::Endpoint => TurnError::ComputeEndpoint,
            crate::swarm::SetupError::Manager => TurnError::Internal,
            crate::swarm::SetupError::Package => TurnError::ComputePackage,
            crate::swarm::SetupError::Shell => TurnError::ComputeShell,
            crate::swarm::SetupError::Image => TurnError::ComputeImage,
            crate::swarm::SetupError::Build => TurnError::ComputeBuild,
            crate::swarm::SetupError::BuildPythonPackage => TurnError::ComputeBuildPythonPackage,
        };
    }
    internal(error)
}

fn session_started_detail(
    state: &SessionState,
    session: &StoredSession,
    request: &SubmitSessionTurnRequest,
    compute: &Selection,
) -> Result<SessionDetail, TurnError> {
    Ok(SessionDetail {
        summary: Some(summary(&state.db, session)?),
        provider: request.provider,
        method: request.method,
        model: request.model.clone(),
        first_turn_number: 1,
        compute: Some(compute.clone().into()),
        swarm_max_agents: swarm_limit::get(&state.db, &session.id).map_err(internal)?,
        time_limit_minutes: time_limit::get(&state.db, &session.id)
            .map_err(internal)?
            .map_or(0, |limit| limit.minutes(session.created_at_ms)),
        time_limit_soft_ms: time_limit::get(&state.db, &session.id)
            .map_err(internal)?
            .map_or(0, |limit| limit.soft_ms.max(0) as u64),
        ..Default::default()
    })
}

fn commentary_event(
    turn: i64,
    sequence: i64,
    text: String,
    agent_role: &str,
    subagent_id: &str,
) -> Option<SessionStreamEvent> {
    let segment_index = u32::try_from(sequence).ok()?.checked_mul(17)?;
    if segment_index == 0 || text.is_empty() || text.len() > 1_048_576 {
        return None;
    }
    Some(SessionStreamEvent {
        turn_number: turn as u64,
        kind: SessionStreamKind::MessageDelta as i32,
        text,
        segment_index,
        agent_role: agent_role.into(),
        subagent_id: subagent_id.into(),
        ..Default::default()
    })
}

fn live_runner_progress(
    state: &SessionState,
    recovery: &recovery::Recovery,
    assignment_id: &str,
    turn_number: i64,
    agent_role: &str,
    subagent_id: &str,
) -> Result<(), TurnError> {
    let cursor = recovery
        .guest_progress_cursor(assignment_id)
        .map_err(internal)?;
    let documents: Vec<(i64, String)> = state.db.with_connection(|db| {
        let mut query = db.prepare("SELECT sequence,document FROM runner_progress WHERE assignment_id=?1 AND sequence>?2 ORDER BY sequence")?;
        Ok(query.query_map(params![assignment_id,cursor], |row| Ok((row.get(0)?,row.get(1)?)))?.collect::<Result<Vec<_>, _>>()?)
    }).map_err(internal)?;
    for (sequence, document) in documents {
        let event = if let Ok(ProgressUpdate {
            event: Progress::Commentary { text },
            ..
        }) = serde_json::from_str(&document)
        {
            commentary_event(turn_number, sequence, text, agent_role, subagent_id)
        } else {
            None
        };
        recovery
            .append_guest_progress(assignment_id, sequence, event.as_ref())
            .map_err(internal)?;
    }
    Ok(())
}

fn live_tool_event(
    state: &SessionState,
    session: &StoredSession,
    turn_number: i64,
    id: String,
    call: beale_contracts::agent_state::PendingCall,
    response: Option<RunnerResponse>,
    agent: (&str, &str),
) -> SessionStreamEvent {
    let name = call.call.name;
    let arguments = call.call.arguments;
    let parsed = serde_json::from_str(&arguments).unwrap_or(Value::Null);
    let raw_summary = tool_summary(state, &session.workspace_id, &session.id, &name, &parsed);
    let summary = if raw_summary.is_empty() {
        name.clone()
    } else {
        raw_summary
    };
    let summary = page(&summary, 0, 512).map_or_else(|_| name.clone(), |(text, _)| text);
    let mut event = SessionStreamEvent {
        turn_number: turn_number as u64,
        kind: SessionStreamKind::ToolStarted as i32,
        tool: Some(SessionToolSummary {
            id: id.clone(),
            name: name.clone(),
            summary,
            is_error: false,
            agent_role: agent.0.into(),
        }),
        agent_role: agent.0.into(),
        subagent_id: agent.1.into(),
        ..Default::default()
    };
    if let Some(RunnerResponse::ToolResult(output)) = response {
        event.kind = SessionStreamKind::ToolFinished as i32;
        if let Some(tool) = event.tool.as_mut() {
            tool.is_error = output.is_error;
        }
        let first_page = page(&output.model_output, 0, TOOL_PAGE_BYTES);
        event.tool_detail = Some(SessionToolDetailPage {
            id,
            name,
            arguments: if arguments.len() <= 16_384 {
                arguments
            } else {
                "Arguments preview unavailable during this turn.".into()
            },
            output: first_page
                .as_ref()
                .map_or_else(|_| String::new(), |(text, _)| text.clone()),
            offset: 0,
            next_offset: first_page.as_ref().map_or(0, |(_, next)| *next as u64),
            total_bytes: output.model_output.len() as u64,
            is_error: output.is_error,
        });
    }
    event
}

type GuestOperationRow = (
    i64,
    String,
    i64,
    String,
    String,
    String,
    Option<String>,
    String,
);

fn pending_guest_operations(
    db: &HostDatabase,
    recovery: &recovery::Recovery,
    assignment_id: &str,
) -> Result<Vec<GuestOperationRow>, TurnError> {
    db.with_connection(|db| {
        let mut query = db.prepare("SELECT o.rowid,o.id,o.attempt,o.kind,o.state,o.request,o.response,a.profile
            FROM runner_operations o JOIN runner_assignments a ON a.id=o.assignment_id
            WHERE o.assignment_id=?1 AND (
              (o.kind='infer' AND o.state='committed' AND (
                NOT EXISTS (SELECT 1 FROM session_recovery_guest_events e WHERE e.job=?2 AND e.event_key=?1||':infer:'||o.id||':'||o.attempt||':done')
                OR NOT EXISTS (SELECT 1 FROM session_recovery_guest_events e WHERE e.job=?2 AND e.event_key=?1||':infer:'||o.id||':'||o.attempt||':usage')))
              OR (o.kind='call_tool' AND (
                NOT EXISTS (SELECT 1 FROM session_recovery_guest_events e WHERE e.job=?2 AND e.event_key=?1||':tool:'||o.id||':'||o.attempt||':start')
                OR (o.state='committed' AND NOT EXISTS (SELECT 1 FROM session_recovery_guest_events e WHERE e.job=?2 AND e.event_key=?1||':tool:'||o.id||':'||o.attempt||':finish'))
              ))
            ) ORDER BY o.rowid LIMIT 64")?;
        Ok(query.query_map(params![assignment_id,&recovery.id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?,row.get(7)?)))?.collect::<Result<Vec<_>, _>>()?)
    }).map_err(internal)
}

fn guest_usage_event(
    profile: &str,
    usage: Option<&beale_contracts::inference::InferenceUsage>,
    turn_number: i64,
    agent_role: &str,
    subagent_id: &str,
) -> Result<SessionStreamEvent, TurnError> {
    let profile: Profile = serde_json::from_str(profile).map_err(internal)?;
    let row = ModelUsageRow {
        agent_id: if subagent_id.is_empty() {
            "main"
        } else {
            subagent_id
        }
        .into(),
        role: agent_role.into(),
        provider: profile.provider,
        method: profile.method,
        model: profile.model,
        input_tokens: usage.map(|usage| usage.input_tokens as i64),
        output_tokens: usage.map(|usage| usage.output_tokens as i64),
        cache_read_tokens: usage
            .and_then(|usage| usage.cache_read_tokens.map(|value| value as i64)),
        work_elapsed_ms: None,
        duration_ms: 0,
        observed_at_ms: 0,
    };
    let mut event = usage_update(&row, agent_role);
    event.turn_number = turn_number as u64;
    event.subagent_id = subagent_id.into();
    Ok(event)
}

fn live_runner_activity(
    state: &SessionState,
    session: &StoredSession,
    recovery: &recovery::Recovery,
    assignment_id: &str,
    turn_number: i64,
    agent_role: &str,
    subagent_id: &str,
) -> Result<(), TurnError> {
    let operations = pending_guest_operations(&state.db, recovery, assignment_id)?;
    for (rowid, id, attempt, kind, status, request, response, profile) in operations {
        if kind == "infer" && status == "committed" {
            let completed = response
                .as_deref()
                .and_then(|response| serde_json::from_str::<RunnerResponse>(response).ok())
                .and_then(|response| match response {
                    RunnerResponse::Inference(InferenceResult::Completed {
                        reasoning_summaries,
                        usage,
                        ..
                    }) => Some((reasoning_summaries, usage)),
                    RunnerResponse::Inference(InferenceResult::Compacted { usage, .. }) => {
                        Some((Vec::new(), usage))
                    }
                    _ => None,
                });
            if let Some((reasoning_summaries, usage)) = completed {
                for (index, text) in reasoning_summaries.into_iter().enumerate() {
                    let Some(segment_index) = u32::try_from(rowid)
                        .ok()
                        .and_then(|value| value.checked_mul(1024))
                        .and_then(|value| {
                            u32::try_from(index)
                                .ok()
                                .and_then(|index| value.checked_add(index + 1))
                        })
                    else {
                        continue;
                    };
                    if text.trim().is_empty() || text.len() > 16_384 {
                        continue;
                    }
                    let event = SessionStreamEvent {
                        turn_number: turn_number as u64,
                        kind: SessionStreamKind::ReasoningDelta as i32,
                        text,
                        segment_index,
                        agent_role: agent_role.into(),
                        subagent_id: subagent_id.into(),
                        ..Default::default()
                    };
                    recovery
                        .append_guest_event_once(
                            &format!("{assignment_id}:infer:{id}:{attempt}:{index}"),
                            &event,
                        )
                        .map_err(internal)?;
                }
                let event = guest_usage_event(
                    &profile,
                    usage.as_ref(),
                    turn_number,
                    agent_role,
                    subagent_id,
                )?;
                recovery
                    .append_guest_event_once(
                        &format!("{assignment_id}:infer:{id}:{attempt}:usage"),
                        &event,
                    )
                    .map_err(internal)?;
            } else {
                // Failed, stopped, and safeguard replies have no usage row.
                recovery
                    .mark_guest_event_seen(&format!("{assignment_id}:infer:{id}:{attempt}:usage"))
                    .map_err(internal)?;
            }
            recovery
                .mark_guest_event_seen(&format!("{assignment_id}:infer:{id}:{attempt}:done"))
                .map_err(internal)?;
        } else if kind == "call_tool" {
            let Ok(RunnerRequest::CallTool(call)) = serde_json::from_str(&request) else {
                continue;
            };
            let start = live_tool_event(
                state,
                session,
                turn_number,
                id.clone(),
                call.payload.clone(),
                None,
                (agent_role, subagent_id),
            );
            recovery
                .append_guest_event_once(
                    &format!("{assignment_id}:tool:{id}:{attempt}:start"),
                    &start,
                )
                .map_err(internal)?;
            if status == "committed" {
                let result = response
                    .as_deref()
                    .and_then(|value| serde_json::from_str(value).ok());
                if matches!(result, Some(RunnerResponse::ToolResult(_))) {
                    let finish = live_tool_event(
                        state,
                        session,
                        turn_number,
                        id.clone(),
                        call.payload,
                        result,
                        (agent_role, subagent_id),
                    );
                    recovery
                        .append_guest_event_once(
                            &format!("{assignment_id}:tool:{id}:{attempt}:finish"),
                            &finish,
                        )
                        .map_err(internal)?;
                }
            }
        }
    }
    Ok(())
}

fn subagent_stream_status(
    agent: &beale_contracts::swarm::Agent,
) -> (&'static str, SessionStreamKind) {
    if agent.cancel_requested && !agent.status.terminal() {
        return ("stopping", SessionStreamKind::SubagentStarted);
    }
    match agent.status {
        AgentStatus::Queued => ("queued", SessionStreamKind::SubagentStarted),
        AgentStatus::Dispatching => ("dispatching", SessionStreamKind::SubagentStarted),
        AgentStatus::Running | AgentStatus::Joining => {
            ("active", SessionStreamKind::SubagentStarted)
        }
        AgentStatus::Uncertain => ("uncertain", SessionStreamKind::SubagentStarted),
        AgentStatus::Completed => ("completed", SessionStreamKind::SubagentCompleted),
        AgentStatus::Failed => ("failed", SessionStreamKind::SubagentCompleted),
        AgentStatus::Cancelled => ("cancelled", SessionStreamKind::SubagentCompleted),
    }
}

fn live_swarm_agents(
    state: &SessionState,
    session: &StoredSession,
    service: &crate::swarm::Service,
    recovery: &recovery::Recovery,
    assignment_id: &str,
    turn_number: i64,
) -> Result<(), TurnError> {
    let run = service.get(assignment_id).map_err(internal)?;
    for agent in run.agents.iter().filter(|agent| agent.parent_id.is_some()) {
        live_runner_progress(
            state,
            recovery,
            &agent.assignment_id,
            turn_number,
            &agent.role,
            &agent.id,
        )?;
        live_runner_activity(
            state,
            session,
            recovery,
            &agent.assignment_id,
            turn_number,
            &agent.role,
            &agent.id,
        )?;
        let parent_role = agent
            .parent_id
            .as_ref()
            .and_then(|id| run.agent(id))
            .map_or("main", |parent| parent.role.as_str());
        let (status, kind) = subagent_stream_status(agent);
        let event = SessionStreamEvent {
            turn_number: turn_number as u64,
            kind: kind as i32,
            subagent_id: agent.id.clone(),
            subagent: Some(SessionSubagentSummary {
                id: agent.id.clone(),
                parent_role: parent_role.into(),
                role: agent.role.clone(),
                task: agent.task.clone(),
                status: status.into(),
                completed_at_ms: if agent.status.terminal() {
                    crate::runner::now()
                } else {
                    0
                },
            }),
            agent_role: parent_role.into(),
            ..Default::default()
        };
        recovery
            .append_guest_event_once(
                &format!("{assignment_id}:agent:{}:{status}", agent.id),
                &event,
            )
            .map_err(internal)?;
        let pending_setup = service
            .placement_setup_failure(&agent.assignment_id)
            .map_err(internal)?;
        let failed_setup = [
            crate::swarm::SetupError::Build,
            crate::swarm::SetupError::BuildPythonPackage,
        ]
        .into_iter()
        .find(|setup| {
            agent
                .outcome
                .as_ref()
                .is_some_and(|outcome| outcome.answer == setup.to_string())
        });
        if let Some(setup) = pending_setup.or(failed_setup) {
            let event = SessionStreamEvent {
                turn_number: turn_number as u64,
                kind: SessionStreamKind::MessageDelta as i32,
                text: if failed_setup.is_some() {
                    format!("Guest setup failed: {setup}.")
                } else {
                    format!("Guest setup is blocked: {setup}.")
                },
                segment_index: 1,
                agent_role: agent.role.clone(),
                subagent_id: agent.id.clone(),
                ..Default::default()
            };
            recovery
                .append_guest_event_once(
                    &format!("{assignment_id}:agent:{}:setup:{setup:?}", agent.id),
                    &event,
                )
                .map_err(internal)?;
        }
    }
    Ok(())
}

fn session_row(session: &StoredSession) -> Result<SessionRow, TurnError> {
    Ok(SessionRow {
        id: session.id.clone(),
        workspace_id: session.workspace_id.clone(),
        title: session.title.clone(),
        agent_name: session.agent_name.clone(),
        created_at_ms: i64::try_from(session.created_at_ms).map_err(internal)?,
        last_message_at_ms: i64::try_from(session.last_message_at_ms).map_err(internal)?,
    })
}

struct Activity {
    tools: Vec<ToolCallRow>,
    reasoning: Vec<ReasoningSummaryRow>,
    commentary: Vec<CommentaryRow>,
    usage: Vec<ModelUsageRow>,
}

fn goal_signal(activity: &Activity) -> Option<beale_goals::Signal> {
    activity
        .tools
        .iter()
        .rev()
        .filter(|row| row.name == beale_goals::TOOL_NAME && !row.is_error)
        .find_map(|row| {
            serde_json::from_str::<Value>(&row.arguments)
                .ok()
                .and_then(|value| beale_goals::parse_signal(&value).ok())
        })
}

/// Read only committed host receipts. The guest checkpoint is authoritative
/// for the answer, while these rows supply the transcript and usage detail.
fn activity(
    db: &HostDatabase,
    assignment_id: &str,
    request: &SubmitSessionTurnRequest,
    turn_number: i64,
    summarize: &impl Fn(&str, &Value) -> String,
) -> Result<Activity, TurnError> {
    let operations: Vec<(String, Option<String>, String, i64)> = db
        .with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id,CASE WHEN kind='call_tool' THEN request END,response,started_at_ms FROM runner_operations
             WHERE assignment_id=?1 AND state='committed' AND kind IN ('infer','call_tool')
             ORDER BY rowid",
            )?;
            Ok(query
                .query_map([assignment_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .map_err(internal)?;
    let mut result = Activity {
        tools: Vec::new(),
        reasoning: Vec::new(),
        commentary: Vec::new(),
        usage: Vec::new(),
    };
    for (id, encoded_request, encoded_response, started_at_ms) in operations {
        // Inference request bodies are not retained; only tool calls are read.
        let operation: Option<RunnerRequest> = encoded_request
            .map(|request| serde_json::from_str(&request))
            .transpose()
            .map_err(internal)?;
        let response: RunnerResponse = serde_json::from_str(&encoded_response).map_err(internal)?;
        match (operation, response) {
            (Some(RunnerRequest::CallTool(call)), RunnerResponse::ToolResult(output)) => {
                let arguments: Value =
                    serde_json::from_str(&call.payload.call.arguments).unwrap_or(Value::Null);
                let summary = summarize(&call.payload.call.name, &arguments);
                result.tools.push(ToolCallRow {
                    id,
                    turn_number,
                    ordinal: result.tools.len() as i64,
                    name: call.payload.call.name,
                    summary,
                    arguments: call.payload.call.arguments,
                    output: output.model_output,
                    is_error: output.is_error,
                    agent_role: "main".into(),
                    created_at_ms: started_at_ms.max(0),
                });
            }
            (
                None,
                RunnerResponse::Inference(InferenceResult::Completed {
                    text,
                    calls,
                    reasoning_summaries,
                    usage,
                    ..
                }),
            ) => {
                for text in reasoning_summaries
                    .into_iter()
                    .filter(|text| !text.trim().is_empty())
                {
                    result.reasoning.push(ReasoningSummaryRow {
                        turn_number,
                        ordinal: result.reasoning.len() as i64,
                        after_tool_count: result.tools.len() as i64,
                        text,
                        agent_role: "main".into(),
                    });
                }
                if !calls.is_empty() && !text.trim().is_empty() {
                    result.commentary.push(CommentaryRow {
                        turn_number,
                        ordinal: result.commentary.len() as i64,
                        after_tool_count: result.tools.len() as i64,
                        text,
                        agent_role: "main".into(),
                    });
                }
                result.usage.push(ModelUsageRow {
                    agent_id: "main".into(),
                    role: "main".into(),
                    provider: request.provider,
                    method: request.method,
                    model: request.model.clone(),
                    input_tokens: usage.as_ref().map(|usage| usage.input_tokens as i64),
                    output_tokens: usage.as_ref().map(|usage| usage.output_tokens as i64),
                    cache_read_tokens: usage
                        .as_ref()
                        .and_then(|usage| usage.cache_read_tokens.map(|value| value as i64)),
                    work_elapsed_ms: None,
                    duration_ms: 0,
                    observed_at_ms: started_at_ms.max(0),
                });
            }
            (None, RunnerResponse::Inference(InferenceResult::Compacted { usage, .. })) => {
                result.usage.push(ModelUsageRow {
                    agent_id: "main".into(),
                    role: "main".into(),
                    provider: request.provider,
                    method: request.method,
                    model: request.model.clone(),
                    input_tokens: usage.as_ref().map(|usage| usage.input_tokens as i64),
                    output_tokens: usage.as_ref().map(|usage| usage.output_tokens as i64),
                    cache_read_tokens: usage
                        .as_ref()
                        .and_then(|usage| usage.cache_read_tokens.map(|value| value as i64)),
                    work_elapsed_ms: None,
                    duration_ms: 0,
                    observed_at_ms: started_at_ms.max(0),
                });
            }
            _ => {}
        }
    }
    Ok(result)
}

// Rebuild the complete durable activity on a blocking worker, with one surface
// name snapshot shared by the main assignment and every child.
fn committed_activity(
    state: &SessionState,
    workspace_id: &str,
    session_id: &str,
    assignment_id: &str,
    request: &SubmitSessionTurnRequest,
    turn_number: i64,
    is_swarm: bool,
) -> Result<(Activity, Vec<ChildTurnRow>), TurnError> {
    // Names are display metadata only; authorization still uses fresh scope.
    #[cfg(feature = "surfaces")]
    let surface_names = state
        .workspaces
        .surface_names_for_host(workspace_id)
        .unwrap_or_default();
    let summarize = |name: &str, arguments: &Value| {
        #[cfg(feature = "surfaces")]
        if name.starts_with("surface_") {
            return beale_surfaces::summary_with_lookup(name, arguments, &|id| {
                surface_names.get(id).cloned()
            });
        }
        tool_summary(state, workspace_id, session_id, name, arguments)
    };
    let mut activity = activity(&state.db, assignment_id, request, turn_number, &summarize)?;
    let mut child_turns = Vec::new();
    if is_swarm {
        let service = state.swarm.get().ok_or(TurnError::ComputeUnavailable)?;
        let run = service.get(assignment_id).map_err(internal)?;
        for child in run.agents.iter().filter(|agent| agent.parent_id.is_some()) {
            let mut child_activity = self::activity(
                &state.db,
                &child.assignment_id,
                request,
                turn_number,
                &summarize,
            )?;
            let profile: Option<Profile> = state
                .db
                .with_connection(|db| {
                    let encoded: Option<String> = db
                        .query_row(
                            "SELECT profile FROM runner_assignments WHERE id=?1",
                            [&child.assignment_id],
                            |row| row.get(0),
                        )
                        .optional()?;
                    encoded
                        .map(|value| serde_json::from_str(&value).map_err(Into::into))
                        .transpose()
                })
                .map_err(internal)?;
            for usage in &mut child_activity.usage {
                usage.agent_id = child.id.clone();
                usage.role = child.role.clone();
                if let Some(profile) = &profile {
                    usage.provider = profile.provider;
                    usage.method = profile.method;
                    usage.model = profile.model.clone();
                }
            }
            activity.usage.extend(child_activity.usage);
            let Some(outcome) = &child.outcome else {
                continue;
            };
            let mut messages = vec![json!({"role":"user","text":child.task})];
            for reasoning in &child_activity.reasoning {
                messages.push(json!({"role":"reasoning","text":reasoning.text}));
            }
            for tool in &mut child_activity.tools {
                tool.agent_role = child.role.clone();
                tool.ordinal = activity.tools.len() as i64;
                messages.push(json!({"role":"tool","tool_call_id":tool.id,"name":tool.name,"summary":tool.summary,"is_error":tool.is_error}));
                activity.tools.push(tool.clone());
            }
            messages.push(json!({"role":"assistant","text":outcome.answer}));
            child_turns.push(ChildTurnRow {
                agent_id: child.id.clone(),
                role: child.role.clone(),
                task: child.task.clone(),
                result: outcome.answer.clone(),
                is_error: child.status == beale_contracts::swarm::AgentStatus::Failed,
                status: match child.status {
                    beale_contracts::swarm::AgentStatus::Completed => "completed",
                    beale_contracts::swarm::AgentStatus::Cancelled => "cancelled",
                    _ => "failed",
                }
                .to_owned(),
                messages_json: Value::Array(messages).to_string(),
                reasoning_json: "[]".into(),
                completed_at_ms: time_limit::now_ms(),
            });
        }
    }
    Ok((activity, child_turns))
}

#[allow(clippy::too_many_arguments)]
async fn prepare(
    state: &SessionState,
    request: &SubmitSessionTurnRequest,
    session: &StoredSession,
    turns: &[StoredTurn],
    assignment_id: &str,
    turn_number: i64,
    goal: Option<&GoalRow>,
) -> Result<(Assignment, Profile), TurnError> {
    let details = state
        .workspaces
        .details_for_host(&request.workspace_id)
        .map_err(|status| {
            if status == StatusCode::INTERNAL_SERVER_ERROR {
                beale_host_log::error!("session startup workspace metadata could not be loaded");
                TurnError::StartupWorkspace
            } else {
                status.into()
            }
        })?;
    let workspace_mode = state
        .db
        .registered_workspace_mode(&request.workspace_id)
        .map_err(internal)?;
    let mut enabled = Vec::new();
    let mut definitions = beale_tools::definitions();
    definitions.push(crate::catalog::definition());
    definitions.push(beale_contracts::questions::definition());
    for feature in features::native_features() {
        if feature.id == beale_goals::FEATURE_ID
            || feature.id == beale_fleet::FEATURE_ID
            || feature.id == beale_swarm::FEATURE_ID
        {
            continue;
        }
        if features::applies(&state.db, feature.id, &request.workspace_id).map_err(internal)? {
            enabled.push(feature.id.to_owned());
            #[cfg(feature = "surfaces")]
            if feature.id == beale_surfaces::FEATURE_ID {
                definitions.extend(
                    state
                        .research_mcp
                        .client(&request.workspace_id)
                        .map_err(internal)?
                        .definitions_for(feature.id)
                        .await
                        .map_err(internal)?,
                );
                continue;
            }
            #[cfg(feature = "findings")]
            if feature.id == beale_findings::FEATURE_ID {
                definitions.extend(
                    state
                        .research_mcp
                        .client(&request.workspace_id)
                        .map_err(internal)?
                        .definitions_for(feature.id)
                        .await
                        .map_err(internal)?,
                );
                continue;
            }
            definitions.extend(feature.for_mode(workspace_mode).definitions);
        }
    }
    let goal_active = goal.is_some_and(|goal| goal.status == GoalStatus::Active as i32);
    if goal_active {
        enabled.push(beale_goals::FEATURE_ID.into());
        definitions.push(beale_goals::definition());
    }
    let mut plugins = Vec::new();
    for plugin in state
        .plugins
        .available(&request.workspace_id)
        .map_err(internal)?
    {
        plugins.push(
            state
                .plugins
                .snapshot(&plugin.name, &request.workspace_id)
                .await
                .map_err(internal)?,
        );
    }
    if plugins.iter().any(|plugin| plugin.manifest.has_tools) {
        definitions.push(beale_tools::plugin_call_definition());
    }
    let mut catalog = crate::runner_contract::catalog_for_mode(
        workspace_mode,
        &definitions,
        &enabled,
        GuestOs::Linux,
    )
    .map_err(internal)?;
    let journal = state
        .swarm
        .get()
        .ok_or(TurnError::ComputeUnavailable)?
        .session_journal();
    let root = state.workspaces.directory(&request.workspace_id)?;
    let mut paths = Vec::new();
    // The canonical manifest includes potentially large edit history. It is
    // host-owned state, not a runner input; surface tools read it on demand.
    for name in ["AGENTS.md", "RULES.md"] {
        if root.join(name).try_exists().map_err(internal)? {
            paths.push(name.to_owned());
        }
    }
    let old = journal.workspace_snapshot(&request.workspace_id).ok();
    let snapshot = journal
        .stage_task_workspace(
            &state.workspaces,
            &request.workspace_id,
            &paths,
            &plugins,
            old.as_ref().map(|snapshot| snapshot.revision.as_str()),
        )
        .map_err(|error| {
            beale_host_log::error!("session startup staging failed: {error:#}");
            TurnError::StartupWorkspace
        })?;
    let context = startup_workspace_context(&details.guidance, &details.rules, &details.surfaces);
    let mode_section = system_prompt::workspace_mode(&details).map_err(internal)?;
    let goal_section = goal
        .filter(|_| goal_active)
        .map(|goal| {
            beale_goals::system_section(
                beale_goals::Limits {
                    max_turns: goal.max_turns as u64,
                    max_duration_minutes: goal.max_duration_minutes as u64,
                },
                goal.turns_used as u64,
                goal.active_ms as u64,
            )
        })
        .unwrap_or_default();
    let guest_section = "The harness routes each agent to its selected compute. Local Only executes on the app-server host; explicit VM and container selections execute in that guest. The app server retains credentials and canonical research records.";
    if let Some(binding) = catalog
        .features
        .iter_mut()
        .find(|feature| feature.id == beale_goals::FEATURE_ID)
    {
        binding.guidance = goal_section;
    }
    let instructions = system_prompt::load(
        state.workspaces.root(),
        &[&context, &mode_section, guest_section],
    )
    .map_err(internal)?;
    let mut messages = Vec::with_capacity(turns.len() * 2 + 1);
    for turn in turns {
        messages.push(TextMessage {
            role: TextRole::User,
            text: turn.prompt.clone(),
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
    let mut input = input_messages(&messages);
    let provider = match ProviderId::try_from(request.provider) {
        Ok(ProviderId::Openai) => Provider::OpenAi,
        Ok(ProviderId::Anthropic) => Provider::Anthropic,
        Ok(ProviderId::Xai) => Provider::Xai,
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
    if provider != Provider::OpenAi {
        input.insert(0, json!({"role":"system","content":instructions}));
    }
    let profile = Profile {
        id: assignment_id.to_owned(),
        provider: request.provider,
        method: request.method,
        model: request.model.clone(),
        reasoning_effort: request.reasoning_effort,
        custom_provider_id: String::new(),
    };
    let assignment = Assignment {
        lease: Lease {
            assignment_id: assignment_id.to_owned(),
            epoch: 1,
        },
        runner_id: "pending-allocation".into(),
        lease_expires_at_ms: crate::runner::now() + 300_000,
        workspace_id: request.workspace_id.clone(),
        session_id: session.id.clone(),
        agent_id: format!("main-{turn_number}"),
        parent_agent_id: None,
        role: "main".into(),
        turn_number: turn_number as u64,
        purpose: Purpose::Discovery,
        config_revision: 1,
        inference_profile_id: profile.id.clone(),
        instructions,
        tools: catalog.tools,
        features: catalog.features,
        plugins: snapshot.plugins,
        workspace_revision: snapshot.revision,
        files: snapshot.files,
        required_capabilities: catalog.required_capabilities,
        checkpoint: Checkpoint {
            schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
            revision: 0,
            state: LoopState::new(beale_providers::message_format(provider, mode), input),
        },
    };
    Ok((assignment, profile))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    state: &SessionState,
    request: SubmitSessionTurnRequest,
    _progress: Option<mpsc::Sender<SessionStreamEvent>>,
    stop: Option<watch::Receiver<bool>>,
    recovery: &recovery::Recovery,
    mut session: StoredSession,
    mut turns: Vec<StoredTurn>,
    compute: Selection,
    compute_commit: beale_storage::compute::SelectionCommit,
    _provider: Provider,
    _mode: AuthMode,
    turn_number: i64,
    automatic: bool,
    work_clock: &recovery::WorkClock,
) -> Result<SessionDetail, TurnError> {
    let service = state.swarm.get().ok_or(TurnError::ComputeUnavailable)?;
    let assignment_key = format!("{}.{}", recovery.id, turn_number);
    let is_swarm = compute.is_swarm();
    if is_swarm
        && !features::applies(&state.db, beale_swarm::FEATURE_ID, &session.workspace_id)
            .map_err(internal)?
    {
        return Err(TurnError::Conflict);
    }
    if !request.agent_role.is_empty() {
        return Err(TurnError::Invalid);
    }
    let history_bytes = request.prompt.len()
        + turns
            .iter()
            .map(|turn| turn.prompt.len().saturating_add(turn.answer.len()))
            .sum::<usize>();
    if history_bytes.saturating_add(INTERRUPTED_ANSWER.len()) > MAX_HISTORY_BYTES {
        return Err(TurnError::Conflict);
    }
    let mut goal = saved_goal(&state.db, &session.id).map_err(internal)?;
    if request.goal_mode {
        if !turns.is_empty() || goal.is_some() {
            return Err(TurnError::Invalid);
        }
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
        && let Some(saved) = goal.as_mut()
        && matches!(
            GoalStatus::try_from(saved.status),
            Ok(GoalStatus::Waiting | GoalStatus::Paused)
        )
    {
        let limits = beale_goals::Limits {
            max_turns: saved.max_turns as u64,
            max_duration_minutes: saved.max_duration_minutes as u64,
        };
        if !limits.reached(saved.turns_used as u64, saved.active_ms as u64) {
            saved.status = GoalStatus::Active as i32;
            saved.required_state.clear();
        }
    }
    // A guest must have a durable session owner before it can call feature
    // tools. Retry observes this row instead of creating a second session.
    if state.db.session(&session.id).map_err(internal)?.is_none() {
        let row = session_row(&session)?;
        state
            .db
            .create_session(&row, None, |tx| {
                beale_storage::compute::insert_session_selection(tx, &session.id, &compute)
            })
            .map_err(internal)?;
    }
    if compute.is_oai948() {
        if !features::applies(&state.db, "surfaces", &session.workspace_id).map_err(internal)? {
            return Err(TurnError::Conflict);
        }
        crate::coverage::initialize(
            &state.db,
            &state.workspaces,
            &session.workspace_id,
            &session.id,
        )
        .map_err(internal)?;
    }
    if turns.is_empty() {
        recovery
            .append_guest_event_once(
                &format!("{}:session-started", session.id),
                &SessionStreamEvent {
                    kind: SessionStreamKind::SessionStarted as i32,
                    detail: Some(session_started_detail(state, &session, &request, &compute)?),
                    ..Default::default()
                },
            )
            .map_err(internal)?;
    }
    // One recovery job may advance several Goal Mode turns. Give each turn a
    // distinct runner and Swarm identity while retaining the recovery owner.
    let assignment_id = assignment_key.as_str();
    let journal = service.session_journal();
    if is_swarm {
        if service.get(assignment_id).is_err() {
            let (assignment, profile) = prepare(
                state,
                &request,
                &session,
                &turns,
                assignment_id,
                turn_number,
                goal.as_ref(),
            )
            .await?;
            service
                .start(
                    assignment,
                    profile,
                    FlowId::orchestrated(),
                    request.prompt.clone(),
                )
                .map_err(runner_assignment_error)?;
        }
    } else if journal
        .observation(assignment_id, crate::runner::now())
        .map_err(runner_assignment_error)?
        .is_none()
    {
        let (mut assignment, profile) = prepare(
            state,
            &request,
            &session,
            &turns,
            assignment_id,
            turn_number,
            goal.as_ref(),
        )
        .await?;
        loop {
            if stop_requested(&stop) {
                // Nothing was dispatched, so give the reserved capacity back
                // now instead of leaving it to expire on its owner.
                let _ = service.release_session(assignment_id).await;
                return Err(TurnError::Conflict);
            }
            let placement = match service.allocate_session(&assignment, compute.agent).await {
                Ok(placement) => placement,
                Err(error) => {
                    let error = compute_error(error);
                    // An internal failure is retried under this same identity
                    // and replays its reservation. Any other failure ends the
                    // turn, so its reservation would never be used.
                    if !matches!(error, TurnError::Internal) {
                        let _ = service.release_session(assignment_id).await;
                    }
                    return Err(error);
                }
            };
            match placement {
                Some(runner_id) => {
                    assignment.runner_id = runner_id;
                    assignment.lease_expires_at_ms = crate::runner::now() + 300_000;
                    if assignment.runner_id == crate::runner::HOST_RUNNER {
                        service
                            .start_host_assignment(&mut assignment, &profile)
                            .map_err(runner_assignment_error)?;
                    } else {
                        let guest = journal
                            .descriptor(&assignment.runner_id)
                            .map_err(internal)?
                            .ok_or(TurnError::Internal)?;
                        crate::runner_contract::retarget_shell(
                            &mut assignment.tools,
                            guest.os,
                            &guest.capabilities,
                        )
                        .map_err(internal)?;
                        journal
                            .assign_once(&assignment, &profile)
                            .map_err(runner_assignment_error)?;
                    }
                    service
                        .session_dispatched(assignment_id)
                        .await
                        .map_err(internal)?;
                    break;
                }
                None => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }
    let mut stop_sent = false;
    let (mut answer, ending) = loop {
        service
            .resume_host_assignment(assignment_id)
            .map_err(runner_assignment_error)?;
        if stop_requested(&stop) && !stop_sent {
            if is_swarm {
                service
                    .cancel(assignment_id)
                    .map_err(runner_assignment_error)?;
            }
            if let Some(observation) = journal
                .observation(assignment_id, crate::runner::now())
                .map_err(runner_assignment_error)?
                && !observation.completed
            {
                journal
                    .control(&observation.assignment.lease, Control::Stop)
                    .map_err(runner_assignment_error)?;
            }
            recovery
                .append(
                    &SessionStreamEvent {
                        kind: SessionStreamKind::Recovering as i32,
                        text: "Stop requested. Waiting for agents to confirm termination; saved work is retained.".into(),
                        ..Default::default()
                    },
                    false,
                )
                .map_err(internal)?;
            if is_swarm {
                // Publish the stopping state before host-wide reconciliation,
                // which may wait on an unresponsive guest host.
                live_swarm_agents(
                    state,
                    &session,
                    service,
                    recovery,
                    assignment_id,
                    turn_number,
                )?;
            }
            stop_sent = true;
        }
        if is_swarm {
            // The pass is host-wide. A failure in another run, workspace or
            // peer must not end this turn; the scheduler reports it and the
            // loop below still observes this assignment's own outcome.
            if !(stop_requested(&stop)
                && service
                    .get(assignment_id)
                    .map_err(runner_assignment_error)?
                    .finished())
            {
                let _ = service.tick().await;
            }
            // This turn's own lead cannot start until the operator fixes the
            // guest setup. End the run and report that specific problem.
            if let Some(setup) = service
                .placement_setup_failure(assignment_id)
                .map_err(runner_assignment_error)?
                && setup != crate::swarm::SetupError::Manager
            {
                service
                    .cancel(assignment_id)
                    .map_err(runner_assignment_error)?;
                return Err(compute_error(anyhow::Error::new(setup)));
            }
        }
        live_runner_activity(
            state,
            &session,
            recovery,
            assignment_id,
            turn_number,
            "main",
            "",
        )?;
        if is_swarm {
            live_swarm_agents(
                state,
                &session,
                service,
                recovery,
                assignment_id,
                turn_number,
            )?;
        }
        live_runner_progress(state, recovery, assignment_id, turn_number, "main", "")?;
        // The coordinator may be stopped before the main agent is ever
        // dispatched. Its cancelled run is complete even though there is no
        // main runner checkpoint to observe.
        if is_swarm
            && stop_requested(&stop)
            && service
                .get(assignment_id)
                .map_err(runner_assignment_error)?
                .finished()
            && journal
                .observation(assignment_id, crate::runner::now())
                .map_err(runner_assignment_error)?
                .is_none()
        {
            break (
                crate::STOPPED_ANSWER.into(),
                beale_contracts::agent_state::Ending::Stopped,
            );
        }
        if let Some(observation) = journal
            .observation(assignment_id, crate::runner::now())
            .map_err(runner_assignment_error)?
        {
            if observation.uncertain {
                return Err(TurnError::Uncertain);
            }
            if observation.completed {
                if is_swarm
                    && !service
                        .get(assignment_id)
                        .map_err(runner_assignment_error)?
                        .finished()
                {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                if let Phase::Done { answer, ending, .. } =
                    observation.assignment.checkpoint.state.phase
                {
                    break (answer, ending);
                }
                return Err(TurnError::Internal);
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    if history_bytes.saturating_add(answer.len()) > MAX_HISTORY_BYTES {
        answer = beale_agent_loop::answers::interrupted(
            "The provider answer exceeded the session history boundary.",
        );
    }
    if matches!(ending, beale_contracts::agent_state::Ending::Interrupted) {
        recovery
            .failure_message("Assigned agent loop was interrupted.")
            .map_err(internal)?;
    }
    session.last_message_at_ms = u64::try_from(time_limit::now_ms()).map_err(internal)?;
    let title_research_mode = state
        .db
        .registered_workspace_mode(&session.workspace_id)
        .map_err(internal)?;
    let title_request = (turn_number == 1).then(|| session_title::TitleRequest {
        client: state.provider.clone(),
        credentials: state.credentials.clone(),
        provider: _provider,
        mode: _mode,
        model: request.model.clone(),
        research_mode: title_research_mode,
        prompt: request.prompt.clone(),
        recovery: recovery.clone(),
        session_id: session.id.clone(),
    });
    if let Some(title_request) = title_request
        && let Some(title) = session_title::generate_and_seed(title_request).await
    {
        session.title = title;
    }
    if compute.is_oai948() {
        let coverage = crate::coverage::page(&state.db, &session.id, 0).map_err(internal)?;
        answer.push_str(&format!("\n\nOAI 948 — Find Audit Targets: {} of {} surfaces have recorded outcomes ({} audit targets, {} not selected, {} limited). {} pending, {} assigned, {} failed. These are initial triage assessments, not validated vulnerabilities. Coverage and evidence are retained with this session.", coverage.total-coverage.remaining()-coverage.failed, coverage.total, coverage.audit_targets, coverage.not_selected, coverage.limited, coverage.pending, coverage.assigned, coverage.failed));
    }
    turns.push(StoredTurn {
        prompt_at_ms: work_clock.prompt_at_ms,
        completed_at_ms: session.last_message_at_ms,
        number: turn_number,
        provider: request.provider,
        method: request.method,
        model: request.model.clone(),
        prompt: request.prompt.clone(),
        answer,
        duration_ms: work_clock.elapsed(),
        internal_prompt: automatic,
        agent_role: "main".into(),
    });
    let row = session_row(&session)?;
    let latest = turns.last().ok_or(TurnError::Internal)?;
    let activity_state = state.clone();
    let activity_workspace = session.workspace_id.clone();
    let activity_session = session.id.clone();
    let activity_assignment = assignment_id.to_owned();
    let activity_request = request.clone();
    let (activity, child_turns) = tokio::task::spawn_blocking(move || {
        committed_activity(
            &activity_state,
            &activity_workspace,
            &activity_session,
            &activity_assignment,
            &activity_request,
            turn_number,
            is_swarm,
        )
    })
    .await
    .map_err(internal)??;
    if let Some(saved) = goal
        .as_mut()
        .filter(|saved| saved.status == GoalStatus::Active as i32)
    {
        let continued = if is_swarm {
            state
                .db
                .with_connection(|db| {
                    crate::swarm::goal::boundaries(db, assignment_id).map(|(count, _)| count)
                })
                .map_err(internal)?
        } else {
            0
        };
        saved.turns_used = saved
            .turns_used
            .checked_add(i64::try_from(continued).map_err(internal)?)
            .and_then(|count| count.checked_add(1))
            .ok_or(TurnError::Conflict)?;
        saved.active_ms = saved
            .active_ms
            .saturating_add(i64::try_from(latest.duration_ms).map_err(internal)?);
        let signal = goal_signal_for_answer(&latest.answer, goal_signal(&activity));
        match beale_goals::after_turn(
            if matches!(
                ending,
                beale_contracts::agent_state::Ending::Stopped
                    | beale_contracts::agent_state::Ending::Interrupted
                    | beale_contracts::agent_state::Ending::ReviewUnavailable
            ) {
                None
            } else {
                signal
            },
            saved.turns_used as u64,
            saved.active_ms as u64,
            beale_goals::Limits {
                max_turns: saved.max_turns as u64,
                max_duration_minutes: saved.max_duration_minutes as u64,
            },
        ) {
            beale_goals::Outcome::Active => {}
            beale_goals::Outcome::Complete => saved.status = GoalStatus::Complete as i32,
            beale_goals::Outcome::Waiting(required) => {
                saved.status = GoalStatus::Waiting as i32;
                saved.required_state = required;
            }
            beale_goals::Outcome::Paused => saved.status = GoalStatus::Paused as i32,
        }
    }
    if is_swarm {
        // Best effort: the scheduler reconciles the finished run again.
        let _ = service.tick().await;
    } else {
        service
            .release_session(assignment_id)
            .await
            .map_err(internal)?;
    }
    {
        let goal_commit = goal.as_ref().map(beale_goals::GoalCommit);
        let automation = AutomationOptions {
            reasoning_effort: request.reasoning_effort,
            goal_mode: request.goal_mode,
            goal_max_turns: request.goal_max_turns,
            goal_max_duration_minutes: request.goal_max_duration_minutes,
        };
        let repeat = (turn_number == 1 && !request.repeat_preset.is_empty())
            .then_some((request.repeat_preset.as_str(), automation));
        let mut extensions: Vec<&dyn beale_storage::TurnExtension> =
            vec![&compute_commit, recovery];
        if let Some(commit) = &goal_commit {
            extensions.push(commit);
        }
        state
            .db
            .append_turn_with_metadata(
                &row,
                &TurnRow {
                    number: turn_number,
                    provider: latest.provider,
                    method: latest.method,
                    model: latest.model.clone(),
                    prompt: latest.prompt.clone(),
                    answer: latest.answer.clone(),
                    duration_ms: i64::try_from(latest.duration_ms).map_err(internal)?,
                    internal_prompt: latest.internal_prompt,
                },
                false,
                TurnActivity {
                    tools: &activity.tools,
                    reasoning: &activity.reasoning,
                    commentary: &activity.commentary,
                },
                repeat,
                TurnMetadata {
                    prompt_at_ms: i64::try_from(latest.prompt_at_ms).map_err(internal)?,
                    model_usage: Some(&activity.usage),
                    child_turns: &child_turns,
                    extensions: &extensions,
                    ..Default::default()
                },
            )
            .map_err(internal)?;
    }
    trim_recent_turns(&mut turns);
    detail(&state.db, &session, &turns).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::{
        agent_state::PendingCall,
        inference::{InferenceCall, InferenceUsage},
        runner::{Infer, Operation, OperationContext, ToolResult},
    };

    #[test]
    fn session_started_detail_includes_the_durable_deadline() {
        let root = std::env::temp_dir().join(format!(
            "beale-session-start-example-{}",
            uuid::Uuid::new_v4()
        ));
        let workspaces = WorkspaceStore::at(root.clone()).unwrap();
        let state = build_state("example-token".into(), workspaces).unwrap();
        let session = StoredSession {
            id: uuid::Uuid::new_v4().to_string(),
            workspace_id: uuid::Uuid::new_v4().to_string(),
            title: "Synthetic research".into(),
            agent_name: "Main Agent".into(),
            created_at_ms: 1_000,
            last_message_at_ms: 1_000,
        };
        swarm_limit::set_initial(&state.db, &session.id, swarm_limit::DEFAULT).unwrap();
        time_limit::set(&state.db, &session.id, session.created_at_ms, 20).unwrap();
        let request = SubmitSessionTurnRequest {
            time_limit_minutes: 20,
            ..Default::default()
        };
        let initial =
            session_started_detail(&state, &session, &request, &Selection::default()).unwrap();
        assert_eq!(initial.time_limit_soft_ms, 1_201_000);
        assert_eq!(initial.time_limit_minutes, 20);
        assert_eq!(initial.summary.unwrap().id, session.id);
        drop(state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cancellation_is_reported_as_stopping_until_the_runner_finishes() {
        let mut agent = beale_contracts::swarm::Agent {
            id: "agent-example".into(),
            assignment_id: "assignment-example".into(),
            parent_id: Some("parent-example".into()),
            role: "helper".into(),
            task: "Synthetic task".into(),
            purpose: Purpose::Discovery,
            allow_subdelegation: false,
            status: AgentStatus::Running,
            cancel_requested: true,
            outcome: None,
        };
        assert_eq!(subagent_stream_status(&agent).0, "stopping");
        agent.status = AgentStatus::Cancelled;
        assert_eq!(subagent_stream_status(&agent).0, "cancelled");
    }

    #[test]
    fn stale_runner_control_ends_recovery_instead_of_retrying() {
        let path = std::env::temp_dir().join(format!(
            "beale-stale-control-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&path).unwrap();
        let journal = crate::runner::Journal::open(db.clone()).unwrap();
        let stale = journal
            .control(
                &Lease {
                    assignment_id: "assignment-example".into(),
                    epoch: 1,
                },
                Control::Stop,
            )
            .unwrap_err();
        assert_eq!(runner_assignment_error(stale), TurnError::Uncertain);
        assert_eq!(
            runner_assignment_error(anyhow::anyhow!("synthetic storage failure")),
            TurnError::Internal
        );
        drop(journal);
        drop(db);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn guest_progress_cursor_and_stream_event_commit_once_across_restart() {
        let path = std::env::temp_dir().join(format!(
            "beale-guest-progress-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&path).unwrap();
        recovery::migrate(&db).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let request = SubmitSessionTurnRequest::default();
        let first = recovery::Recovery::admit(&db, &id, &request).unwrap();
        let update = commentary_event(1, 1, "Synthetic progress".into(), "main", "").unwrap();
        assert_eq!(update.segment_index, 17);
        assert_eq!(
            commentary_event(1, 2, "Next synthetic progress".into(), "main", "")
                .unwrap()
                .segment_index,
            34
        );
        assert!(commentary_event(1, 0, "Invalid sequence".into(), "main", "").is_none());
        assert!(commentary_event(1, 3, String::new(), "main", "").is_none());
        first
            .append_guest_progress("assignment-example", 1, Some(&update))
            .unwrap();
        let reasoning = SessionStreamEvent {
            turn_number: 1,
            kind: SessionStreamKind::ReasoningDelta as i32,
            text: "Synthetic reasoning".into(),
            segment_index: 1025,
            agent_role: "main".into(),
            ..Default::default()
        };
        first
            .append_guest_event_once("assignment-example:infer:reasoning", &reasoning)
            .unwrap();
        let reopened =
            recovery::Recovery::admit(&HostDatabase::open(&path).unwrap(), &id, &request).unwrap();
        reopened
            .append_guest_event_once("assignment-example:infer:reasoning", &reasoning)
            .unwrap();
        reopened
            .append_guest_progress("assignment-example", 1, Some(&update))
            .unwrap();
        assert_eq!(
            reopened
                .guest_progress_cursor("assignment-example")
                .unwrap(),
            1
        );
        assert_eq!(reopened.events(0).unwrap().0.len(), 2);
        reopened
            .append_guest_progress("assignment-example", 2, None)
            .unwrap();
        assert_eq!(
            reopened
                .guest_progress_cursor("assignment-example")
                .unwrap(),
            2
        );
        assert_eq!(reopened.events(0).unwrap().0.len(), 2);
        drop(reopened);
        drop(first);
        drop(db);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn committed_guest_usage_backfills_after_legacy_done_marker_once() {
        check_guest_usage_backfill(false);
    }

    #[test]
    fn committed_guest_compaction_usage_backfills_once_without_answer_activity() {
        check_guest_usage_backfill(true);
    }

    fn check_guest_usage_backfill(compaction: bool) {
        let path = std::env::temp_dir().join(format!(
            "beale-guest-usage-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&path).unwrap();
        let _journal = crate::runner::Journal::open(db.clone()).unwrap();
        recovery::migrate(&db).unwrap();
        let job = uuid::Uuid::new_v4().to_string();
        let assignment = "assignment-example";
        let agent = uuid::Uuid::new_v4().to_string();
        let recovery =
            recovery::Recovery::admit(&db, &job, &SubmitSessionTurnRequest::default()).unwrap();
        let profile = Profile {
            id: "profile-example".into(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".into(),
            reasoning_effort: 0,
            custom_provider_id: String::new(),
        };
        let usage = Some(InferenceUsage {
            input_tokens: 12,
            output_tokens: 8,
            cache_read_tokens: Some(3),
        });
        let response = RunnerResponse::Inference(if compaction {
            InferenceResult::Compacted {
                input: vec![json!({"type":"compaction","encrypted_content":"opaque-example"})],
                usage,
            }
        } else {
            InferenceResult::Completed {
                continue_after_answer: None,
                text: String::new(),
                calls: Vec::new(),
                continuation: Vec::new(),
                reasoning_summaries: Vec::new(),
                usage,
            }
        });
        db.with_connection(|db| {
            db.execute(
                "INSERT INTO runner_assignments(id,runner_id,document,profile) VALUES(?1,'runner-example','{}',?2)",
                params![assignment, serde_json::to_string(&profile)?],
            )?;
            db.execute(
                "INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request,started_at_ms) VALUES(?1,'infer-example',0,'infer','example','committed',?2,'{}',100)",
                params![assignment, serde_json::to_string(&response)?],
            )?;
            Ok(())
        }).unwrap();
        recovery
            .mark_guest_event_seen("assignment-example:infer:infer-example:0:done")
            .unwrap();
        let pending = pending_guest_operations(&db, &recovery, assignment).unwrap();
        assert_eq!(pending.len(), 1);
        let rows = activity(
            &db,
            assignment,
            &SubmitSessionTurnRequest::default(),
            1,
            &|_, _| String::new(),
        )
        .unwrap();
        assert_eq!(rows.usage.len(), 1);
        assert_eq!(rows.usage[0].input_tokens, Some(12));
        assert!(rows.tools.is_empty() && rows.reasoning.is_empty() && rows.commentary.is_empty());
        let RunnerResponse::Inference(
            InferenceResult::Completed { usage, .. } | InferenceResult::Compacted { usage, .. },
        ) = response
        else {
            unreachable!()
        };
        let event = guest_usage_event(&pending[0].7, usage.as_ref(), 1, "worker", &agent).unwrap();
        let delta = event.usage_delta.as_ref().unwrap();
        let counts = delta.usage.as_ref().unwrap();
        assert_eq!(
            (
                counts.input_tokens,
                counts.output_tokens,
                counts.cache_read_tokens
            ),
            (12, 8, 3)
        );
        assert_eq!(delta.role, "worker");
        assert_eq!(event.subagent_id, agent);
        let key = "assignment-example:infer:infer-example:0:usage";
        recovery.append_guest_event_once(key, &event).unwrap();
        recovery.append_guest_event_once(key, &event).unwrap();
        assert!(
            pending_guest_operations(&db, &recovery, assignment)
                .unwrap()
                .is_empty()
        );
        assert_eq!(recovery.events(0).unwrap().0.len(), 1);
        drop(recovery);
        drop(_journal);
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn committed_guest_receipts_become_session_activity() {
        let path = std::env::temp_dir().join(format!(
            "beale-guest-session-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&path).unwrap();
        let _journal = crate::runner::Journal::open(db.clone()).unwrap();
        let context = |id: &str| OperationContext {
            lease: Lease {
                assignment_id: "assignment-example".into(),
                epoch: 1,
            },
            operation_id: id.into(),
            config_revision: 1,
        };
        let infer = RunnerRequest::Infer(Operation {
            context: context("infer-example"),
            payload: Infer {
                context_usage: None,
                input: vec![],
                attempt: 0,
            },
        });
        let inferred = RunnerResponse::Inference(InferenceResult::Completed {
            continue_after_answer: None,
            text: "Inspecting the example fixture".into(),
            calls: vec![InferenceCall {
                id: "call-example".into(),
                name: "read".into(),
                arguments: r#"{"path":"example.txt"}"#.into(),
            }],
            continuation: vec![],
            reasoning_summaries: vec!["Check the example input.".into()],
            usage: Some(InferenceUsage {
                input_tokens: 12,
                output_tokens: 8,
                cache_read_tokens: Some(3),
            }),
        });
        let tool = RunnerRequest::CallTool(Operation {
            context: context("tool-example"),
            payload: PendingCall::new(InferenceCall {
                id: "call-example".into(),
                name: "read".into(),
                arguments: r#"{"path":"example.txt"}"#.into(),
            }),
        });
        let output = RunnerResponse::ToolResult(ToolResult {
            model_output: "Synthetic contents".into(),
            is_error: false,
            review_unavailable: false,
            committed_operations: vec![],
        });
        for (id, kind, request, response) in [
            ("infer-example", "infer", infer, inferred),
            ("tool-example", "call_tool", tool, output),
        ] {
            db.with_connection(|db| {
                db.execute(
                    "INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request,started_at_ms) VALUES('assignment-example',?1,0,?2,'example','committed',?3,?4,100)",
                    params![id, kind, serde_json::to_string(&response)?, serde_json::to_string(&request)?],
                )?;
                Ok(())
            }).unwrap();
        }
        let request = SubmitSessionTurnRequest {
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".into(),
            ..Default::default()
        };
        let rows = activity(&db, "assignment-example", &request, 1, &|name, args| {
            format!("Guest {}", base_tool_summary(name, args))
        })
        .unwrap();
        assert_eq!(rows.tools.len(), 1);
        assert_eq!(rows.tools[0].summary, "Guest Read example.txt");
        assert_eq!(rows.tools[0].output, "Synthetic contents");
        assert_eq!(rows.reasoning.len(), 1);
        assert_eq!(rows.commentary.len(), 1);
        assert_eq!(rows.usage[0].input_tokens, Some(12));
        let _ = std::fs::remove_dir_all(path);
    }
}
