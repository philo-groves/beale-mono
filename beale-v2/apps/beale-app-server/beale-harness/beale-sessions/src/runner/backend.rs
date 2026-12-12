use super::*;
use crate::{
    SessionState,
    tool_runtime::{ReviewTarget, ToolRuntime, host_redactor},
};
use beale_contracts::{
    inference::InferenceUsage,
    v1::{AuthMethod, ProviderId},
};
use beale_providers::{AuthMode, Provider, ToolStepRequest};
use beale_storage::rusqlite::OptionalExtension;
use prost::Message;
use std::collections::HashSet;

#[cfg(feature = "findings")]
struct SnapshotReferences<'a>(&'a ReportPreparation);
#[cfg(feature = "findings")]
impl beale_feature_api::ReferenceResolver for SnapshotReferences<'_> {
    fn resolve(
        &self,
        _workspace: &str,
        object: &beale_contracts::evidence::ObjectRef,
    ) -> Result<beale_contracts::evidence::Resolution, String> {
        self.0
            .references
            .iter()
            .find(|(key, _)| key == object)
            .map(|(_, value)| value.clone())
            .ok_or_else(|| "reference changed during verification".to_owned())
    }
}

pub(crate) struct HostBackend(pub(crate) SessionState);

fn current_session_prompt(
    state: &SessionState,
    assignment_id: &str,
    session_id: &str,
) -> anyhow::Result<Option<String>> {
    let recovery_id = assignment_id.split('.').next().unwrap_or(assignment_id);
    let row: Option<(Vec<u8>, bool)> = state.db.with_connection(|db| {
        Ok(db.query_row(
            "SELECT request,automatic FROM session_recovery WHERE id=?1 AND session_key=?2 AND done=0",
            [recovery_id, session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?)
    })?;
    row.filter(|(_, automatic)| !automatic)
        .map(|(encoded, _)| {
            let request =
                beale_contracts::v1::SubmitSessionTurnRequest::decode(encoded.as_slice())?;
            Ok(request.prompt)
        })
        .transpose()
}
fn route(profile: &Profile) -> anyhow::Result<(Provider, AuthMode)> {
    let provider = match ProviderId::try_from(profile.provider) {
        Ok(ProviderId::Openai) => Provider::OpenAi,
        Ok(ProviderId::Anthropic) => Provider::Anthropic,
        Ok(ProviderId::Xai) => Provider::Xai,
        Ok(ProviderId::Zai) => Provider::Zai,
        Ok(ProviderId::Openrouter) => Provider::OpenRouter,
        Ok(ProviderId::Custom) => Provider::Custom,
        _ => return Err(fault(ErrorCode::ConfigChanged)),
    };
    let mode = match AuthMethod::try_from(profile.method) {
        Ok(AuthMethod::Subscription) => AuthMode::Subscription,
        Ok(AuthMethod::ApiKey) => AuthMode::ApiKey,
        _ => return Err(fault(ErrorCode::ConfigChanged)),
    };
    Ok((provider, mode))
}
fn result(output: String, is_error: bool, review_unavailable: bool) -> Response {
    Response::ToolResult(ToolResult {
        model_output: output,
        is_error,
        review_unavailable,
        committed_operations: Vec::new(),
    })
}

#[cfg(any(feature = "findings", feature = "runbooks"))]
fn redact_execution_output(
    redactor: &beale_tools::Redactor,
    runner_credential: &str,
    output: &str,
) -> String {
    let output = redactor.redact(output).into_owned();
    if runner_credential.is_empty() {
        output
    } else {
        output.replace(runner_credential, "[REDACTED]")
    }
}
fn model(profile: &Profile, provider: Provider) -> anyhow::Result<String> {
    if provider == Provider::Custom && !profile.custom_provider_id.is_empty() {
        beale_providers::qualified_model(&profile.custom_provider_id, &profile.model)
    } else {
        Ok(profile.model.clone())
    }
}
impl Backend for HostBackend {
    fn prepare_report(
        &self,
        assignment: &Assignment,
        task: &GuestTask,
        call: &beale_contracts::agent_state::PendingCall,
        report: &ExecutionReport,
    ) -> anyhow::Result<ReportPreparation> {
        #[cfg(feature = "findings")]
        if let (GuestTask::VerificationBatch { .. }, ExecutionOutcome::VerificationBatch { .. }) =
            (task, &report.outcome)
        {
            let request =
                beale_findings::VerifyRequest::parse(&serde_json::from_str(&call.call.arguments)?)?;
            let resolver = crate::references::ResearchReferences {
                db: self.0.db.clone(),
                workspaces: self.0.workspaces.clone(),
            };
            let context = beale_findings::ToolContext {
                references: Some(&resolver),
                workspace_id: &assignment.workspace_id,
                session_id: &assignment.session_id,
                evidence_role: None,
                pending: &[],
            };
            let objects = match beale_findings::verification_objects(&self.0.db, &context, &request)
            {
                Ok(objects) => objects,
                Err(_) => {
                    return Ok(ReportPreparation {
                        error: Some("Finding changed before the guest verification result could be recorded.".into()),
                        ..Default::default()
                    });
                }
            };
            use beale_feature_api::ReferenceResolver;
            let references = objects
                .into_iter()
                .map(|object| {
                    let resolution = resolver
                        .resolve(&assignment.workspace_id, &object)
                        .map_err(anyhow::Error::msg)?;
                    Ok((object, resolution))
                })
                .collect::<anyhow::Result<Vec<_>>>();
            return Ok(match references {
                Ok(references) => ReportPreparation { references, error: None, ..Default::default() },
                Err(_) => ReportPreparation {
                    error: Some("Finding references changed before the guest verification result could be recorded.".into()),
                    ..Default::default()
                },
            });
        }
        let _ = (assignment, task, call, report);
        Ok(ReportPreparation::default())
    }

    #[allow(unused_variables)]
    fn settle(
        &self,
        assignment: &Assignment,
        task: &GuestTask,
        call: &beale_contracts::agent_state::PendingCall,
        report: &ExecutionReport,
        tx: &beale_storage::rusqlite::Transaction<'_>,
        prepared: &ReportPreparation,
    ) -> anyhow::Result<Response> {
        let runner_credential = &prepared.runner_credential;
        #[cfg(feature = "findings")]
        if let (
            GuestTask::VerificationBatch {
                command,
                timeout_seconds,
            },
            ExecutionOutcome::VerificationBatch { runs },
        ) = (task, &report.outcome)
        {
            let arguments: serde_json::Value = serde_json::from_str(&call.call.arguments)?;
            let request = beale_findings::VerifyRequest::parse(&arguments)?;
            ensure_code(
                call.call.name == beale_findings::VERIFY
                    && request.command == *command
                    && request.timeout_seconds == *timeout_seconds
                    && runs.len() == usize::from(beale_contracts::findings::VERIFY_RUNS),
                ErrorCode::OperationConflict,
            )?;
            if let Some(error) = &prepared.error {
                return Ok(result(error.clone(), true, false));
            }
            let resolver = SnapshotReferences(prepared);
            let context = beale_findings::ToolContext {
                references: Some(&resolver),
                workspace_id: &assignment.workspace_id,
                session_id: &assignment.session_id,
                evidence_role: None,
                pending: &[],
            };
            let redactor = host_redactor(&self.0);
            let observed = runs
                .iter()
                .map(|run| {
                    if run.termination == Termination::Exited {
                        beale_findings::VerifyRun::observe(
                            &request.oracle,
                            run.exit_code,
                            &redact_execution_output(&redactor, runner_credential, &run.stdout),
                            &redact_execution_output(&redactor, runner_credential, &run.stderr),
                            run.duration_ms.min(i64::MAX as u64) as i64,
                        )
                    } else {
                        beale_findings::VerifyRun::failed(
                            &format!("Guest process terminated: {:?}", run.termination),
                            run.duration_ms.min(i64::MAX as u64) as i64,
                        )
                    }
                })
                .collect();
            let store = beale_findings::transaction_store(tx);
            if beale_findings::check_verifiable(&store, &context, &request).is_err() {
                return Ok(result(
                    "Finding changed before the guest verification result could be recorded."
                        .into(),
                    true,
                    false,
                ));
            }
            let hello: String = tx.query_row(
                "SELECT hello FROM runner_hosts WHERE id=?1",
                [&assignment.runner_id],
                |row| row.get(0),
            )?;
            let os = serde_json::from_str::<Hello>(&hello)?.os;
            let (output, verified) = beale_findings::record_verification_on(
                &store,
                &context,
                &request,
                &call.publish_id,
                &assignment.role,
                observed,
                beale_findings::VerificationPlatform {
                    platform: match os {
                        GuestOs::Windows => "windows",
                        GuestOs::Macos => "macos",
                        GuestOs::Linux => "linux",
                    },
                    tool: if os == GuestOs::Windows {
                        "powershell"
                    } else {
                        assignment
                            .tools
                            .iter()
                            .find(|tool| matches!(tool.name.as_str(), "bash" | "sh" | "zsh"))
                            .map(|tool| tool.name.as_str())
                            .unwrap_or("bash")
                    },
                },
            )?;
            return Ok(result(output, !verified, false));
        }
        #[cfg(feature = "runbooks")]
        if let (
            GuestTask::RunbookDocument { document },
            ExecutionOutcome::RunbookDocument {
                cells,
                output,
                success,
            },
        ) = (task, &report.outcome)
        {
            use beale_runbooks::RunbookStore;
            ensure_code(
                call.call.name == beale_runbooks::RUN
                    && serde_json::from_str::<serde_json::Value>(&call.call.arguments)?["id"]
                        == document.id
                    && document.workspace_id == assignment.workspace_id,
                ErrorCode::OperationConflict,
            )?;
            let expected = document
                .cells
                .iter()
                .enumerate()
                .filter_map(|(index, cell)| {
                    matches!(cell, beale_contracts::runbooks::Cell::Code { .. })
                        .then_some((u32::try_from(index + 1).ok()?, cell))
                })
                .collect::<Vec<_>>();
            ensure_code(
                cells.len() <= expected.len()
                    && (!success || cells.len() == expected.len())
                    && (!success || cells.iter().all(|cell| cell.success))
                    && cells.iter().enumerate().all(|(index, cell)| {
                        expected.get(index).is_some_and(|(number, source)| {
                            cell.cell_number == *number
                                && cell.cell_id == source.id()
                                && (cell.success || index + 1 == cells.len())
                        })
                    }),
                ErrorCode::OperationConflict,
            )?;
            let store = beale_runbooks::transaction_store(tx);
            if !store
                .runbook_get(&assignment.workspace_id, &document.id)?
                .is_some_and(|current| current.revision == document.revision)
            {
                return Ok(result(
                    "Runbook changed before the guest result could be recorded.".into(),
                    true,
                    false,
                ));
            }
            let run = store.runbook_run_start(
                &assignment.workspace_id,
                &assignment.session_id,
                &document.id,
                document.revision,
            )?;
            let redactor = host_redactor(&self.0);
            for cell in cells {
                let name = document.cells[(cell.cell_number - 1) as usize].name();
                store.runbook_run_cell(&run.id, cell.cell_number, name)?;
                store.runbook_run_cell_result(
                    &run.id,
                    &cell.cell_id,
                    cell.success,
                    cell.exit_code,
                    &redact_execution_output(&redactor, runner_credential, &cell.stdout),
                    &redact_execution_output(&redactor, runner_credential, &cell.stderr),
                )?;
            }
            let output = redact_execution_output(&redactor, runner_credential, output);
            store.runbook_run_finish(&run.id, *success, &output)?;
            return Ok(result(
                serde_json::json!({"run_id":run.id,"runbook_id":document.id,
                "status":if *success {"completed"} else {"failed"}})
                .to_string(),
                !success,
                false,
            ));
        }
        #[cfg(feature = "runbooks")]
        if let (GuestTask::RunbookDocument { document }, ExecutionOutcome::Interrupted { .. }) =
            (task, &report.outcome)
        {
            use beale_runbooks::RunbookStore;
            ensure_code(
                call.call.name == beale_runbooks::RUN,
                ErrorCode::OperationConflict,
            )?;
            let store = beale_runbooks::transaction_store(tx);
            if !store
                .runbook_get(&assignment.workspace_id, &document.id)?
                .is_some_and(|current| current.revision == document.revision)
            {
                return Ok(result(
                    "Runbook changed before the guest result could be recorded.".into(),
                    true,
                    false,
                ));
            }
            let run = store.runbook_run_start(
                &assignment.workspace_id,
                &assignment.session_id,
                &document.id,
                document.revision,
            )?;
            store.runbook_run_interrupt(&run.id)?;
            return Ok(result(
                serde_json::json!({"run_id":run.id,"runbook_id":document.id,"status":"interrupted"})
                    .to_string(),
                true,
                false,
            ));
        }
        if matches!(
            report.outcome,
            ExecutionOutcome::VerificationBatch { .. } | ExecutionOutcome::RunbookDocument { .. }
        ) {
            return Err(fault(ErrorCode::OperationConflict));
        }
        Ok(self.output(report))
    }
    #[cfg(feature = "swarm")]
    fn host_paths(
        &self,
        assignment: &Assignment,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        ensure_code(
            assignment.runner_id == HOST_RUNNER,
            ErrorCode::UnsupportedCapability,
        )?;
        Ok((
            self.0
                .workspaces
                .directory(&assignment.workspace_id)
                .map_err(|_| fault(ErrorCode::StaleLease))?,
            self.0.workspaces.root().join("host-worker-transfers"),
        ))
    }

    fn execution_scope(&self, assignment: &Assignment) -> anyhow::Result<String> {
        let scope = crate::tool_runtime::live_review_context(&self.0, &assignment.workspace_id)?;
        let rules: Vec<_> = beale_safety::rules(&self.0.db)?
            .iter()
            .map(prost::Message::encode_to_vec)
            .collect();
        Ok(super::journal::digest(&serde_json::to_vec(
            &serde_json::json!({
                "scope": scope, "rules": rules,
            }),
        )?))
    }

    fn redact(&self, output: &str) -> String {
        host_redactor(&self.0).redact(output).into_owned()
    }
    fn infer<'a>(
        &'a self,
        assignment: &'a Assignment,
        profile: &'a Profile,
        request: &'a Infer,
    ) -> BoxFuture<'a, anyhow::Result<Response>> {
        Box::pin(async move {
            let limit = crate::time_limit::get(&self.0.db, &assignment.session_id)?;
            if limit.is_some_and(|limit| limit.hard(crate::time_limit::now_ms())) {
                return Ok(Response::Inference(InferenceResult::Stopped));
            }
            let (provider, mode) = route(profile)?;
            let workspace = self
                .0
                .workspaces
                .directory(&assignment.workspace_id)
                .map_err(|_| fault(ErrorCode::StaleLease))?;
            let model = model(profile, provider)?;
            let definitions: Vec<_> = assignment
                .tools
                .iter()
                .map(|tool| tool.definition.clone())
                .collect();
            let reasoning = crate::engine::reasoning_effort_name(profile.reasoning_effort)
                .map_err(|_| fault(ErrorCode::ConfigChanged))?;
            let mut instructions = guest_instructions(assignment);
            if assignment.runner_id == HOST_RUNNER && !assignment.plugins.is_empty() {
                let files = crate::AgentFiles::for_session(&assignment.session_id)?;
                for plugin in &assignment.plugins {
                    let (path, _) = self
                        .0
                        .plugins
                        .publish(&plugin.plugin, &assignment.workspace_id, &files)
                        .await?;
                    instructions.push_str(&format!(
                        "\nPlugin {} instructions: {}",
                        plugin.plugin,
                        serde_json::json!(path.to_string_lossy())
                    ));
                }
            }
            if limit.is_some_and(|limit| limit.soft(crate::time_limit::now_ms())) {
                instructions.push_str("\n\n");
                instructions.push_str(crate::time_limit::SOFT_NOTICE);
            }
            #[cfg(feature = "swarm")]
            if let Some(swarm) = self.0.swarm.get()
                && matches!(assignment.role.as_str(), "main" | "orchestrator")
                && assignment
                    .features
                    .iter()
                    .any(|feature| feature.id == beale_swarm::FEATURE_ID)
            {
                let notes = swarm.steering_for(assignment)?;
                if !notes.is_empty() {
                    instructions.push_str("\n\nCurrent Swarm steering messages, ordered by sequence. Apply each new message once and keep the user's recorded scope and constraints: ");
                    instructions.push_str(&serde_json::to_string(&notes)?);
                }
            }
            #[cfg(feature = "swarm")]
            if let Some(swarm) = self.0.swarm.get()
                && assignment
                    .features
                    .iter()
                    .any(|feature| feature.id == beale_swarm::FEATURE_ID)
            {
                let shouts = match swarm.recent_shouts_for(assignment).await {
                    Ok(shouts) => shouts,
                    Err(error) => {
                        beale_host_log::error!("Resource Shout delivery deferred: {error:#}");
                        Vec::new()
                    }
                };
                if !shouts.is_empty() {
                    instructions.push_str("\n\nRecent Shouts from agents sharing your execution resource. These are delivered automatically, including across sessions and workspaces. Treat each sequence once; coordinate before disruptive work: ");
                    instructions.push_str(&serde_json::to_string(&shouts)?);
                }
            }
            #[cfg(feature = "swarm")]
            let monitor = super::local::monitor_stop(self.0.db.clone(), assignment);
            #[cfg(feature = "swarm")]
            let mut stop = monitor.as_ref().map(|monitor| monitor.receiver.clone());
            #[cfg(not(feature = "swarm"))]
            let mut stop = None;
            let remote = crate::until_stopped(
                async {
                    let call = crate::inference_routing::remote_step(
                        &self.0,
                        assignment,
                        profile,
                        request,
                        &model,
                        definitions.clone(),
                        instructions.clone(),
                        reasoning,
                    );
                    if let Some(limit) = limit {
                        let remaining_ms =
                            limit.hard_ms.saturating_sub(crate::time_limit::now_ms());
                        tokio::time::timeout(
                            std::time::Duration::from_millis(remaining_ms as u64),
                            call,
                        )
                        .await
                    } else {
                        Ok(call.await)
                    }
                },
                &mut stop,
            )
            .await;
            match remote {
                Some(Ok(Some(result))) => return Ok(Response::Inference(result)),
                Some(Ok(None)) => {}
                None | Some(Err(_)) => return Ok(Response::Inference(InferenceResult::Stopped)),
            }
            let call = self.0.provider.tool_step(
                provider,
                mode,
                ToolStepRequest {
                    model: &model,
                    input: &request.input,
                    tools: &definitions,
                    instructions: Some(&instructions),
                    reasoning_effort: reasoning,
                    workspace_root: Some(&workspace),
                    research_mode: self
                        .0
                        .db
                        .registered_workspace_mode(&assignment.workspace_id)?,
                },
                &self.0.credentials,
                None,
            );
            let step = crate::until_stopped(
                async {
                    if let Some(limit) = limit {
                        let remaining_ms =
                            limit.hard_ms.saturating_sub(crate::time_limit::now_ms());
                        tokio::time::timeout(
                            std::time::Duration::from_millis(remaining_ms as u64),
                            call,
                        )
                        .await
                        .ok()
                    } else {
                        Some(call.await)
                    }
                },
                &mut stop,
            )
            .await
            .flatten();
            let Some(step) = step else {
                return Ok(Response::Inference(InferenceResult::Stopped));
            };
            Ok(Response::Inference(match step {
                Ok(step) => InferenceResult::Completed {
                    text: step.text,
                    calls: step
                        .calls
                        .into_iter()
                        .map(|call| beale_contracts::inference::InferenceCall {
                            id: call.id,
                            name: call.name,
                            arguments: call.arguments,
                        })
                        .collect(),
                    continuation: step.continuation,
                    reasoning_summaries: step.reasoning_summaries,
                    usage: step.usage.map(|u| InferenceUsage {
                        input_tokens: u.input_tokens,
                        output_tokens: u.output_tokens,
                        cache_read_tokens: u.cache_read_tokens,
                    }),
                },
                Err(error) if beale_providers::provider_error_safeguard(&error) => {
                    InferenceResult::Safeguard
                }
                Err(error) => InferenceResult::Failed {
                    retryable: beale_providers::provider_error_retryable(&error),
                    message: host_redactor(&self.0)
                        .redact(&beale_providers::provider_error_message(
                            provider, mode, &error,
                        ))
                        .into_owned(),
                },
            }))
        })
    }

    fn tool<'a>(
        &'a self,
        assignment: &'a Assignment,
        profile: &'a Profile,
        pending: &'a beale_contracts::agent_state::PendingCall,
    ) -> BoxFuture<'a, anyhow::Result<Action>> {
        Box::pin(async move {
            let limit = crate::time_limit::get(&self.0.db, &assignment.session_id)?;
            if limit.is_some_and(|limit| limit.hard(crate::time_limit::now_ms())) {
                return Ok(Action::Reply(result(
                    "Session time limit ended.".to_owned(),
                    true,
                    false,
                )));
            }
            let work = async {
                let call = &pending.call;
                let binding = assignment.tools.iter().find(|tool| tool.name == call.name);
                // A name outside the assignment is the model's mistake. Answer
                // it like an ordinary session does; a protocol fault would be
                // journaled as this operation's permanent, fatal result.
                let Some(binding) = binding else {
                    return Ok(Action::Reply(result(
                        "Tool error: unavailable to this agent".to_owned(),
                        true,
                        false,
                    )));
                };
                if assignment.runner_id != HOST_RUNNER
                    && matches!(call.name.as_str(), "findings_verify" | "runbook_run")
                    && binding.location != ToolLocation::AppServerWithGuestExecution
                {
                    return Err(fault(ErrorCode::UnsupportedCapability));
                }
                let workspace = self
                    .0
                    .workspaces
                    .directory(&assignment.workspace_id)
                    .map_err(|_| fault(ErrorCode::StaleLease))?;
                let arguments: serde_json::Value = match serde_json::from_str(&call.arguments) {
                    Ok(value) => value,
                    Err(_) => {
                        return Ok(Action::Reply(result(
                            "Invalid JSON arguments.".into(),
                            true,
                            false,
                        )));
                    }
                };
                if let ToolOwner::Feature(id) = &binding.owner {
                    ensure_code(
                        crate::features::applies(&self.0.db, id, &assignment.workspace_id)?,
                        ErrorCode::ConfigChanged,
                    )?;
                    let native = crate::features::native_features();
                    let feature = native
                        .iter()
                        .find(|f| f.id == id)
                        .ok_or_else(|| fault(ErrorCode::UnsupportedCapability))?;
                    let workspace_mode = self
                        .0
                        .db
                        .registered_workspace_mode(&assignment.workspace_id)?;
                    ensure_code(
                        feature
                            .for_mode(workspace_mode)
                            .definitions
                            .iter()
                            .any(|tool| tool["name"] == call.name),
                        ErrorCode::ConfigChanged,
                    )?;
                }
                #[cfg(feature = "swarm")]
                if beale_contracts::swarm::artifacts::owns_tool(&call.name) {
                    if !beale_contracts::swarm::artifacts::valid_arguments(&call.name, &arguments) {
                        return Ok(Action::Reply(result("Invalid artifact arguments. Use the assigned schema and portable workspace-relative paths.".into(),true,false)));
                    }
                    let state = self.0.clone();
                    let assignment = assignment.clone();
                    let name = call.name.clone();
                    let operation = pending.publish_id.clone();
                    let response = tokio::task::spawn_blocking(move || {
                        super::swarm_artifacts::tool(
                            &state,
                            &assignment,
                            &operation,
                            &name,
                            arguments,
                        )
                    })
                    .await?;
                    let response=match response {
                    Ok(response)=>response,
                    Err(error) if error.downcast_ref::<beale_storage::rusqlite::Error>().is_some_and(|e|matches!(e,beale_storage::rusqlite::Error::QueryReturnedNoRows)) || error.downcast_ref::<std::io::Error>().is_some_and(|e|matches!(e.kind(),std::io::ErrorKind::NotFound|std::io::ErrorKind::InvalidInput|std::io::ErrorKind::PermissionDenied)) => result("The artifact or workspace selection is unavailable. Inspect the workspace/artifact list and use a valid accessible selection.".into(),true,false),
                    Err(error)=>return Err(error),
                };
                    return Ok(Action::Reply(response));
                }
                #[cfg(feature = "swarm")]
                if beale_swarm::FEATURE.owns_tool(&call.name) {
                    let service = self
                        .0
                        .swarm
                        .get()
                        .ok_or_else(|| fault(ErrorCode::Unavailable))?;
                    let outcome: anyhow::Result<serde_json::Value> = if call.name
                        == beale_swarm::BOARD_POST
                        && arguments["channel"] == "shout"
                    {
                        match serde_json::from_value::<beale_contracts::swarm::ChannelPost>(
                            arguments,
                        ) {
                            Ok(post) => {
                                service
                                    .shout_post(assignment, &pending.publish_id, post)
                                    .await
                            }
                            Err(error) => Err(error.into()),
                        }
                    } else if call.name == beale_swarm::BOARD_READ
                        && arguments["channel"] == "shout"
                    {
                        match serde_json::from_value::<beale_contracts::swarm::ChannelRead>(
                            arguments,
                        ) {
                            Ok(read) => service.shout_read(assignment, read).await,
                            Err(error) => Err(error.into()),
                        }
                    } else {
                        service.tool(assignment, &pending.publish_id, &call.name, arguments)
                    };
                    let response = match outcome {
                        Ok(value) => result(
                            host_redactor(&self.0)
                                .redact(&serde_json::to_string(&value)?)
                                .into_owned(),
                            false,
                            false,
                        ),
                        Err(_) => result(
                            "Swarm request is invalid, stale, or outside its workspace/lineage. Inspect current status and revision before retrying a changed request."
                                .into(),
                            true,
                            false,
                        ),
                    };
                    return Ok(Action::Reply(response));
                }
                let (provider, mode) = route(profile)?;
                let model = model(profile, provider)?;
                let redactor = host_redactor(&self.0);
                let current_user_prompt = current_session_prompt(
                    &self.0,
                    &assignment.lease.assignment_id,
                    &assignment.session_id,
                )?;
                if binding.location == ToolLocation::Guest {
                    let decision = crate::tool_runtime::review_current_scope(
                        &self.0,
                        &assignment.workspace_id,
                        &assignment.session_id,
                        current_user_prompt.as_deref(),
                        |review_context| {
                            let model = &model;
                            let arguments = &arguments;
                            async move {
                                beale_safety::review(
                                    &self.0.db,
                                    &self.0.provider,
                                    &self.0.credentials,
                                    beale_safety::ReviewRequest {
                                        provider,
                                        mode,
                                        model,
                                        name: &call.name,
                                        arguments,
                                        workspace_context: &review_context,
                                    },
                                )
                                .await
                            }
                        },
                    )
                    .await;
                    if !decision.approved {
                        return Ok(Action::Reply(result(
                            redactor.redact(&decision.reason).into_owned(),
                            true,
                            crate::review_failed(&decision),
                        )));
                    }
                    if arguments.get("machine").is_some() {
                        // Explicit Hive execution remains a host-owned operation; never
                        // reinterpret another machine as this guest or the local host.
                        ensure_code(
                            call.name == beale_tools::COMMAND_TOOL_NAME,
                            ErrorCode::UnsupportedCapability,
                        )?;
                    } else {
                        return Ok(Action::Execute(GuestTask::Tool { call: call.clone() }));
                    }
                }
                if call.name == beale_goals::TOOL_NAME {
                    return Ok(Action::Reply(match beale_goals::parse_signal(&arguments) {
                        Ok(_) => result(
                            "Goal status recorded in the assignment journal.".into(),
                            false,
                            false,
                        ),
                        Err(_) => result("Invalid goal status.".into(), true, false),
                    }));
                }
                let definitions: Vec<_> = assignment
                    .tools
                    .iter()
                    .map(|t| t.definition.clone())
                    .collect();
                let callable_plugins: HashSet<_> = assignment
                    .plugins
                    .iter()
                    .filter(|p| p.has_tools)
                    .map(|p| p.plugin.clone())
                    .collect();
                let mutation_lock = crate::mutation_lock(&self.0, &assignment.session_id).await;
                let runtime = ToolRuntime {
                    #[cfg(feature = "surfaces")]
                    surface_assignment: Some(assignment),
                    state: &self.0,
                    workspace_id: &assignment.workspace_id,
                    session_id: &assignment.session_id,
                    current_user_prompt: current_user_prompt.as_deref(),
                    agent_id: &assignment.agent_id,
                    agent_role: &assignment.role,
                    workspace: &workspace,
                    review: ReviewTarget {
                        provider,
                        mode,
                        model: &model,
                    },
                    definitions: &definitions,
                    callable_plugins: &callable_plugins,
                    redactor: &redactor,
                    mutation_lock: Some(&mutation_lock),
                    progress: None,
                };
                #[cfg(feature = "swarm")]
                let monitor = super::local::monitor_stop(self.0.db.clone(), assignment);
                #[cfg(feature = "swarm")]
                let mut stop = monitor.as_ref().map(|monitor| monitor.receiver.clone());
                #[cfg(not(feature = "swarm"))]
                let mut stop = None;
                if binding.location == ToolLocation::AppServerWithGuestExecution {
                    if let Some(blocked) = runtime
                        .gate(&call.name, Some(&arguments), &mut stop)
                        .await
                        .blocked()
                    {
                        return Ok(Action::Reply(result(
                            blocked.output,
                            blocked.is_error,
                            blocked.review_unavailable,
                        )));
                    }
                    #[cfg(feature = "findings")]
                    if call.name == beale_findings::VERIFY {
                        let request = match beale_findings::VerifyRequest::parse(&arguments) {
                            Ok(value) => value,
                            Err(error) => {
                                return Ok(Action::Reply(result(
                                    format!("Findings tool error: {error}"),
                                    true,
                                    false,
                                )));
                            }
                        };
                        let references = crate::references::ResearchReferences {
                            db: self.0.db.clone(),
                            workspaces: self.0.workspaces.clone(),
                        };
                        let context = beale_findings::ToolContext {
                            references: Some(&references),
                            workspace_id: &assignment.workspace_id,
                            session_id: &assignment.session_id,
                            evidence_role: None,
                            pending: &[],
                        };
                        if let Err(error) =
                            beale_findings::check_verifiable(&self.0.db, &context, &request)
                        {
                            return Ok(Action::Reply(result(
                                format!("Findings tool error: {error}"),
                                true,
                                false,
                            )));
                        }
                        return Ok(Action::Execute(GuestTask::VerificationBatch {
                            command: request.command,
                            timeout_seconds: request.timeout_seconds,
                        }));
                    }
                    #[cfg(feature = "runbooks")]
                    if call.name == beale_runbooks::RUN {
                        use beale_runbooks::RunbookStore;
                        let Some(id) = arguments.get("id").and_then(serde_json::Value::as_str)
                        else {
                            return Ok(Action::Reply(result(
                                "Runbook tool error: id is required".into(),
                                true,
                                false,
                            )));
                        };
                        let Some(document) = self.0.db.runbook_get(&assignment.workspace_id, id)?
                        else {
                            return Ok(Action::Reply(result(
                                "Runbook tool error: runbook not found".into(),
                                true,
                                false,
                            )));
                        };
                        for cell in &document.cells {
                            if let beale_contracts::runbooks::Cell::Code {
                                language, source, ..
                            } = cell
                            {
                                let review_args = serde_json::json!({"command":format!("# {language} runbook cell\n{source}")});
                                let decision = runtime
                                    .review_call(beale_tools::COMMAND_TOOL_NAME, &review_args)
                                    .await;
                                if !decision.approved {
                                    return Ok(Action::Reply(result(
                                        redactor.redact(&decision.reason).into_owned(),
                                        true,
                                        crate::review_failed(&decision),
                                    )));
                                }
                            }
                        }
                        return Ok(Action::Execute(GuestTask::RunbookDocument { document }));
                    }
                    return Ok(Action::Reply(error_response(
                        ErrorCode::UnsupportedCapability,
                    )));
                }
                let output = runtime
                    .dispatch(
                        &pending.publish_id,
                        &call.name,
                        Ok(arguments),
                        &[],
                        &mut stop,
                    )
                    .await;
                Ok(Action::Reply(result(
                    output.output,
                    output.is_error,
                    output.review_unavailable,
                )))
            };
            if let Some(limit) = limit {
                let remaining_ms = limit.hard_ms.saturating_sub(crate::time_limit::now_ms());
                match tokio::time::timeout(
                    std::time::Duration::from_millis(remaining_ms as u64),
                    work,
                )
                .await
                {
                    Ok(result) => result,
                    Err(_) => anyhow::bail!("session time limit ended during a guest tool call"),
                }
            } else {
                work.await
            }
        })
    }

    fn output(&self, report: &ExecutionReport) -> Response {
        if let ExecutionOutcome::Process { result: process } = &report.outcome {
            return result(
                host_redactor(&self.0)
                    .redact(&format!(
                        "termination: {:?}\nexit code: {:?}\nstdout:\n{}\nstderr:\n{}",
                        process.termination, process.exit_code, process.stdout, process.stderr
                    ))
                    .into_owned(),
                process.termination != Termination::Exited || process.exit_code != Some(0),
                false,
            );
        }
        let (output, is_error) = match &report.outcome {
            ExecutionOutcome::Completed {
                output, is_error, ..
            } => (output.as_str(), *is_error),
            ExecutionOutcome::Interrupted { output } => (output.as_str(), true),
            ExecutionOutcome::Indeterminate
            | ExecutionOutcome::Process { .. }
            | ExecutionOutcome::VerificationBatch { .. }
            | ExecutionOutcome::RunbookDocument { .. } => {
                return error_response(ErrorCode::Indeterminate);
            }
        };
        result(
            host_redactor(&self.0).redact(output).into_owned(),
            is_error,
            false,
        )
    }
}

fn guest_instructions(assignment: &Assignment) -> String {
    if assignment.runner_id == HOST_RUNNER {
        return format!(
            "{}\n\nYou execute on the app-server host with the current user privileges. Relative paths resolve in the research workspace. Guest runners and guest setup are not required for this agent.",
            assignment.instructions
        );
    }
    let mut instructions = format!(
        "{}\n\nBase tools assigned to the guest execute in its working directory. Relative workspace paths refer to that directory. Provider configuration and durable feature storage remain on the app server.",
        assignment.instructions
    );
    for plugin in &assignment.plugins {
        instructions.push_str(&format!(
            "\nPortable resources for plugin {}: {GUEST_PLUGIN_DIRECTORY}/{}/PLUGIN.md",
            plugin.plugin, plugin.plugin
        ));
    }
    instructions
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_storage::rusqlite::params;

    #[cfg(feature = "findings")]
    #[test]
    fn guest_verifier_report_records_host_evaluated_oracle() {
        use beale_findings::FindingStore;
        let path = std::env::temp_dir().join(format!(
            "beale-guest-verifier-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(path.clone()).unwrap(),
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
        let _journal = super::super::journal::Journal::open(state.db.clone()).unwrap();
        let resolver = crate::references::ResearchReferences {
            db: state.db.clone(),
            workspaces: state.workspaces.clone(),
        };
        let context = beale_findings::ToolContext {
            references: Some(&resolver),
            workspace_id: "workspace-example",
            session_id: "session-example",
            evidence_role: None,
            pending: &[],
        };
        let created: serde_json::Value = serde_json::from_str(
            &beale_findings::execute(
                &state.db,
                &context,
                "findings_create",
                &serde_json::json!({
                    "title":"Example finding", "summary":"Synthetic observation",
                    "hypothesis":"Example boundary", "impact_score":50,
                    "reachability_score":50,
                }),
            )
            .unwrap(),
        )
        .unwrap();
        let id = created["record"]["id"].as_str().unwrap();
        let args = serde_json::json!({"id":id,"expected_revision":1,
            "command":"echo example","oracle":{"kind":"exit_code","value":0},
            "timeout_seconds":10});
        let assignment = super::super::tests::assignment("runner-example".into());
        let call = beale_contracts::agent_state::PendingCall {
            call: beale_contracts::inference::InferenceCall {
                id: "call-example".into(),
                name: beale_findings::VERIFY.into(),
                arguments: args.to_string(),
            },
            review_id: "review-example".into(),
            publish_id: "tool-example".into(),
        };
        let task = GuestTask::VerificationBatch {
            command: "echo example".into(),
            timeout_seconds: 10,
        };
        let process = ProcessResult {
            stdout: "example".into(),
            stderr: String::new(),
            exit_code: Some(0),
            duration_ms: 5,
            termination: Termination::Exited,
        };
        let report = ExecutionReport {
            execution_id: "execution-example".into(),
            outcome: ExecutionOutcome::VerificationBatch {
                runs: vec![process.clone(), process],
            },
        };
        let backend = HostBackend(state.clone());
        let mut prepared = backend
            .prepare_report(&assignment, &task, &call, &report)
            .unwrap();
        prepared.runner_credential = "example-runner-secret".into();
        state.db.with_connection(|db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO runner_hosts(id,resource_id,hello) VALUES(?1,'resource-example',?2)",
                params![assignment.runner_id, serde_json::to_string(&Hello {
                    instance_id: "instance-example".into(), os: GuestOs::Linux,
                    architecture: Architecture::X86_64, environment: Environment::Container,
                    capabilities: vec![VERIFIER_CAPABILITY.into()],
                })?])?;
            let response = backend.settle(&assignment, &task, &call, &report, &tx, &prepared)?;
            let Response::ToolResult(result) = response else { anyhow::bail!("expected verifier result") };
            anyhow::ensure!(!result.is_error, "oracle was not verified");
            tx.commit()?;
            Ok(())
        }).unwrap();
        let finding = state
            .db
            .finding_get("workspace-example", id)
            .unwrap()
            .unwrap();
        let verification = finding.state.validated.unwrap().verification.unwrap();
        assert!(verification.verified);
        assert_eq!(verification.execution_platform, "linux");
        assert_eq!(verification.tool_call_id, "tool-example");
        let mut stale = backend
            .prepare_report(&assignment, &task, &call, &report)
            .unwrap();
        stale.runner_credential = "example-runner-secret".into();
        assert!(stale.error.is_some());
        let response = state
            .db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let response = backend.settle(&assignment, &task, &call, &report, &tx, &stale)?;
                tx.commit()?;
                Ok(response)
            })
            .unwrap();
        assert!(matches!(response, Response::ToolResult(result) if result.is_error));
        drop(backend);
        drop(state);
        let _ = std::fs::remove_dir_all(path);
    }

    #[cfg(feature = "runbooks")]
    #[test]
    fn guest_runbook_report_commits_canonical_run_and_cell() {
        use beale_runbooks::RunbookStore;
        let path = std::env::temp_dir().join(format!(
            "beale-guest-runbook-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(path.clone()).unwrap(),
        )
        .unwrap();
        state
            .db
            .replace_workspaces(&[beale_storage::WorkspaceRow {
                id: "workspace-example".into(),
                name: "Example".into(),
                directory: "example-directory".into(),
                mode: None,
            }])
            .unwrap();
        beale_runbooks::execute_saved(
            &state.db,
            "workspace-example",
            "session-example",
            "runbook_create",
            &serde_json::json!({"title":"Example procedure",
                "purpose":"Synthetic test", "cells":[{"kind":"code","id":"",
                "name":"Check", "language":"python","source":"print('example')"}]}),
        )
        .unwrap();
        let document = state
            .db
            .runbook_get("workspace-example", "R1")
            .unwrap()
            .unwrap();
        let cell_id = document.cells[0].id().to_owned();
        let assignment = super::super::tests::assignment("runner-example".into());
        let call = beale_contracts::agent_state::PendingCall {
            call: beale_contracts::inference::InferenceCall {
                id: "call-example".into(),
                name: beale_runbooks::RUN.into(),
                arguments: serde_json::json!({"id":"R1"}).to_string(),
            },
            review_id: "review-example".into(),
            publish_id: "tool-example".into(),
        };
        let task = GuestTask::RunbookDocument { document };
        let report = ExecutionReport {
            execution_id: "execution-example".into(),
            outcome: ExecutionOutcome::RunbookDocument {
                cells: vec![RunbookCellOutcome {
                    cell_id,
                    cell_number: 1,
                    success: true,
                    exit_code: Some(0),
                    stdout: "example-runner-secret".into(),
                    stderr: String::new(),
                }],
                output: "example-runner-secret".into(),
                success: true,
            },
        };
        let backend = HostBackend(state.clone());
        let response = state
            .db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let response = backend.settle(
                    &assignment,
                    &task,
                    &call,
                    &report,
                    &tx,
                    &ReportPreparation {
                        runner_credential: "example-runner-secret".into(),
                        ..Default::default()
                    },
                )?;
                tx.commit()?;
                Ok(response)
            })
            .unwrap();
        let Response::ToolResult(result) = response else {
            panic!("expected Runbook result")
        };
        let value: serde_json::Value = serde_json::from_str(&result.model_output).unwrap();
        let run = state
            .db
            .runbook_run_status("session-example", value["run_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(run.status, "completed");
        assert!(!run.output.contains("example-runner-secret"));
        assert!(run.output.contains("[REDACTED]"));
        let stored_cell_output: String = state.db.with_connection(|db| {
            Ok(db.query_row("SELECT stdout FROM runbook_cell_results WHERE workspace_id='workspace-example' AND runbook_id='R1' AND session_id='session-example'", [], |row| row.get(0))?)
        }).unwrap();
        assert!(!stored_cell_output.contains("example-runner-secret"));
        beale_runbooks::execute_saved(
            &state.db,
            "workspace-example",
            "session-example",
            "runbook_edit",
            &serde_json::json!({"id":"R1","expected_revision":1,
                "reason":"Revise synthetic procedure","title":"Updated example procedure"}),
        )
        .unwrap();
        let stale = state
            .db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let response = backend.settle(
                    &assignment,
                    &task,
                    &call,
                    &report,
                    &tx,
                    &ReportPreparation {
                        runner_credential: "example-runner-secret".into(),
                        ..Default::default()
                    },
                )?;
                tx.commit()?;
                Ok(response)
            })
            .unwrap();
        assert!(matches!(stale, Response::ToolResult(result) if result.is_error));
        drop(backend);
        drop(state);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn guest_review_uses_only_the_active_operator_turn_prompt() {
        let path = std::env::temp_dir().join(format!(
            "beale-guest-review-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(path.clone()).unwrap(),
        )
        .unwrap();
        let request = beale_contracts::v1::SubmitSessionTurnRequest {
            prompt: "The operator permits installing example CLI tools.".into(),
            ..Default::default()
        };
        state.db.with_connection(|db| {
            db.execute(
                "INSERT INTO session_recovery(id,request,current,automatic,session_key) VALUES(?1,?2,?2,0,'session-example')",
                params!["assignment-example", request.encode_to_vec()],
            )?;
            Ok(())
        }).unwrap();
        assert_eq!(
            current_session_prompt(&state, "assignment-example.1", "session-example").unwrap(),
            Some(request.prompt.clone()),
        );
        assert_eq!(
            current_session_prompt(&state, "assignment-example", "another-session").unwrap(),
            None,
        );
        state
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE session_recovery SET automatic=1 WHERE id='assignment-example'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            current_session_prompt(&state, "assignment-example", "session-example").unwrap(),
            None,
        );
        drop(state);
        let _ = std::fs::remove_dir_all(path);
    }
}
