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
use std::collections::HashSet;

pub(crate) struct HostBackend(pub(crate) SessionState);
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
fn model(profile: &Profile, provider: Provider) -> anyhow::Result<String> {
    if provider == Provider::Custom && !profile.custom_provider_id.is_empty() {
        beale_providers::qualified_model(&profile.custom_provider_id, &profile.model)
    } else {
        Ok(profile.model.clone())
    }
}
impl Backend for HostBackend {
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
            let instructions = guest_instructions(assignment);
            let step = self
                .0
                .provider
                .tool_step(
                    provider,
                    mode,
                    ToolStepRequest {
                        model: &model,
                        input: &request.input,
                        tools: &definitions,
                        instructions: Some(&instructions),
                        reasoning_effort: reasoning,
                        workspace_root: Some(&workspace),
                    },
                    &self.0.credentials,
                    None,
                )
                .await;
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
            let call = &pending.call;
            let binding = assignment
                .tools
                .iter()
                .find(|tool| tool.name == call.name)
                .ok_or_else(|| fault(ErrorCode::UnsupportedCapability))?;
            // Verification launches target commands in the existing host runtime.
            // Until its guest orchestration adapter is installed, never dispatch
            // it to that host implementation for a guest assignment.
            #[cfg(feature = "findings")]
            if call.name == beale_findings::VERIFY {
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
                ensure_code(
                    assignment.parent_agent_id.is_none() || feature.subagents,
                    ErrorCode::UnsupportedCapability,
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
                    super::swarm_artifacts::tool(&state, &assignment, &operation, &name, arguments)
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
                let response =
                    match service.tool(assignment, &pending.publish_id, &call.name, arguments) {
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
            if binding.location == ToolLocation::Guest {
                let decision = crate::tool_runtime::review_current_scope(
                    &self.0,
                    &assignment.workspace_id,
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
            if binding.location == ToolLocation::AppServerWithGuestExecution {
                return Ok(Action::Reply(error_response(
                    ErrorCode::UnsupportedCapability,
                )));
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
            let output = runtime
                .dispatch(
                    &pending.publish_id,
                    &call.name,
                    Ok(arguments),
                    &[],
                    &mut None,
                )
                .await;
            Ok(Action::Reply(result(
                output.output,
                output.is_error,
                output.review_unavailable,
            )))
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
            ExecutionOutcome::Indeterminate | ExecutionOutcome::Process { .. } => {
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
