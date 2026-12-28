use crate::{
    context, executor, files,
    journal::{Dispatch, Journal, hash},
    transport::Client,
};
use anyhow::{Context, Result, ensure};
use beale_agent_loop::{
    AgentPorts, InferOutcome, LoopConfig, LoopState, ModelStep, PendingCall, ToolOutcome,
};
use beale_contracts::{
    agent_state::{Ending, Phase},
    runner::*,
};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

pub async fn run(client: Client, journal: Journal, assignment: Assignment) -> Result<()> {
    client.wait_connected(&assignment).await?;
    journal.assignment(&assignment)?;
    let resumed = client
        .call(Request::Resume(Operation {
            context: context(&assignment, uuid::Uuid::new_v4().to_string()),
            payload: Resume {
                checkpoint_revision: assignment.checkpoint.revision,
                outstanding_operations: vec![],
            },
        }))
        .await?;
    let Response::Resumed {
        checkpoint,
        completion,
        ..
    } = resumed
    else {
        anyhow::bail!("assignment could not be resumed");
    };
    if completion != CompletionStatus::Active {
        return Ok(());
    }
    let workspace = files::materialize(&client, &journal, &assignment).await?;
    let mut ports = Ports {
        files: beale_tools::AgentFiles::for_session(&assignment.session_id)?,
        client,
        journal,
        assignment,
        workspace,
        revision: checkpoint.revision,
    };
    let mut state = checkpoint.state;
    if let Some(mut pending) = ports
        .journal
        .pending_checkpoint(&ports.assignment.lease.assignment_id)?
    {
        if pending.payload.checkpoint.revision > ports.revision {
            ensure!(
                pending.payload.expected_revision == ports.revision,
                "pending checkpoint conflicts with host"
            );
            pending.context.lease = ports.assignment.lease.clone();
            let response = ports
                .request(
                    &pending.context.operation_id.clone(),
                    Request::Checkpoint(pending.clone()),
                )
                .await?;
            ensure!(
                matches!(response,Response::CheckpointCommitted {revision} if revision==pending.payload.checkpoint.revision),
                "pending checkpoint was not acknowledged"
            );
            ports.revision = pending.payload.checkpoint.revision;
            state = pending.payload.checkpoint.state;
        }
        ports
            .journal
            .save_checkpoint(&ports.assignment.lease.assignment_id, None)?;
    }
    let mut config =
        LoopConfig::session(state.format == beale_contracts::inference::MessageFormat::Anthropic);
    config.dedupe = true;
    config.context_budget = Some(8 * 1024 * 1024);
    loop {
        ports.client.wait_connected(&ports.assignment).await?;
        let control = ports.client.state.borrow().control(&ports.assignment);
        if control == Control::Reconfigure {
            let mut changed = ports.client.state.clone();
            let paused =
                changed.borrow_and_update().control(&ports.assignment) == Control::Reconfigure;
            if paused {
                changed
                    .changed()
                    .await
                    .context("runner transport stopped during reconfiguration")?;
            }
            continue;
        }
        if control == Control::Yield && matches!(state.phase, Phase::Infer { .. }) {
            state.finish(
                Ending::Yielded,
                beale_agent_loop::answers::DELEGATION_ANSWER.into(),
            );
            ports
                .checkpoint(&state, beale_agent_loop::Checkpoint::Transition)
                .await?;
        }
        if matches!(state.phase, Phase::Done { .. }) {
            break;
        }
        match beale_agent_loop::step(&mut state, &config, &mut ports).await {
            Ok(_) => {}
            // A port failure may leave an operation unresolved; the host
            // reconciles it. Every other loop failure is final for this turn,
            // so finish as interrupted like the in-process runner does instead
            // of leaving a live lease that nothing will ever complete.
            Err(beale_agent_loop::LoopError::Port(error)) => return Err(error),
            Err(_) => {
                state.finish(
                    Ending::Interrupted,
                    beale_agent_loop::answers::interrupted(
                        "The provider could not finish this agent turn.",
                    ),
                );
                ports
                    .checkpoint(&state, beale_agent_loop::Checkpoint::Transition)
                    .await?;
            }
        }
    }
    let id = format!("complete-{}", ports.revision);
    let response = ports
        .request(
            &id,
            Request::Complete(Operation {
                context: context(&ports.assignment, id.clone()),
                payload: ports.revision,
            }),
        )
        .await?;
    ensure!(
        matches!(response, Response::Accepted),
        "assignment completion was not acknowledged"
    );
    Ok(())
}

struct Ports {
    files: beale_tools::AgentFiles,
    client: Client,
    journal: Journal,
    assignment: Assignment,
    workspace: PathBuf,
    revision: u64,
}
impl Ports {
    async fn request(&self, id: &str, request: Request) -> Result<Response> {
        let assignment = &self.assignment.lease.assignment_id;
        if let Some(response) = self.journal.request(assignment, id, &request)? {
            return Ok(response);
        }
        loop {
            let response = self.client.call(request.clone()).await?;
            if matches!(
                response,
                Response::Error {
                    code: ErrorCode::Indeterminate,
                    ..
                }
            ) && !matches!(request, Request::ExecutionReport(_))
            {
                let resumed = self
                    .client
                    .call(Request::Resume(Operation {
                        context: context(&self.assignment, uuid::Uuid::new_v4().to_string()),
                        payload: Resume {
                            checkpoint_revision: self.revision,
                            outstanding_operations: vec![id.into()],
                        },
                    }))
                    .await?;
                if let Response::Resumed { operations, .. } = resumed
                    && operations
                        .iter()
                        .any(|op| op.operation_id == id && op.status == OperationStatus::Running)
                {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }
            }
            if !matches!(response, Response::Error { .. } | Response::Execute(_)) {
                self.journal.response(assignment, id, &response)?;
            }
            return Ok(response);
        }
    }

    async fn report(&self, execution_id: &str, outcome: ExecutionOutcome) -> Result<Response> {
        self.journal.record_not_started(execution_id, &outcome)?;
        let id = format!(
            "report-{execution_id}-{}",
            &hash(&serde_json::to_vec(&outcome)?)[..16]
        );
        let response = self
            .request(
                &id,
                Request::ExecutionReport(Operation {
                    context: context(&self.assignment, id.clone()),
                    payload: ExecutionReport {
                        execution_id: execution_id.into(),
                        outcome,
                    },
                }),
            )
            .await?;
        if matches!(response, Response::ToolResult(_)) {
            self.journal.acknowledge(execution_id)?;
        }
        Ok(response)
    }

    async fn reconcile(&self, operation: &str) -> Result<Response> {
        let (execution, outcome) = self
            .journal
            .execution_for(&self.assignment.lease.assignment_id, operation)?
            .context("execution remains uncertain; host reconciliation required")?;
        let response = self
            .client
            .call(Request::ReconcileExecutions(Operation {
                context: context(&self.assignment, uuid::Uuid::new_v4().to_string()),
                payload: ExecutionQuery {
                    execution_ids: vec![execution.clone()],
                },
            }))
            .await?;
        let Response::Executions { records } = response else {
            anyhow::bail!("execution reconciliation unavailable");
        };
        let record = records
            .into_iter()
            .find(|record| record.execution_id == execution && record.operation_id == operation)
            .context("execution reconciliation mismatch")?;
        if record
            .outcome
            .as_ref()
            .is_some_and(|value| !matches!(value, ExecutionOutcome::Indeterminate))
        {
            self.journal
                .reconcile(&self.assignment.lease.assignment_id, &record)?;
        }
        let outcome = record
            .outcome
            .filter(|value| !matches!(value, ExecutionOutcome::Indeterminate))
            .unwrap_or(outcome);
        self.report(&execution, outcome).await
    }
}

impl AgentPorts for Ports {
    async fn infer(
        &mut self,
        input: &[Value],
        context_usage: Option<beale_contracts::inference::ContextUsage>,
        operation_id: &str,
        _retry: bool,
    ) -> Result<InferOutcome> {
        // The shared loop gives each retry a fresh operation ID. A transport
        // retry keeps that ID and attempt zero, so billing is not duplicated.
        let response = self
            .request(
                operation_id,
                Request::Infer(Operation {
                    context: context(&self.assignment, operation_id.into()),
                    payload: Infer {
                        context_usage,
                        input: input.to_vec(),
                        attempt: 0,
                    },
                }),
            )
            .await?;
        match response {
            Response::Inference(InferenceResult::Compacted { input, usage }) => {
                Ok(InferOutcome::Compacted { input, usage })
            }
            Response::Inference(InferenceResult::Completed {
                continue_after_answer,
                text,
                calls,
                continuation,
                reasoning_summaries,
                usage,
            }) => Ok(InferOutcome::Completed(ModelStep {
                continue_after_answer,
                text,
                calls,
                continuation,
                reasoning_summaries,
                usage,
            })),
            Response::Inference(InferenceResult::Failed { retryable, message }) => {
                Ok(InferOutcome::Failed { retryable, message })
            }
            Response::Inference(InferenceResult::Stopped) => Ok(InferOutcome::Stopped),
            Response::Inference(InferenceResult::Safeguard) => Ok(InferOutcome::Safeguard),
            _ => anyhow::bail!("inference outcome is unresolved or unavailable"),
        }
    }
    async fn observe_step(&mut self, _state: &LoopState, _step: &ModelStep) -> Result<()> {
        Ok(())
    }
    async fn recover_tool(
        &mut self,
        state: &LoopState,
        call: &PendingCall,
    ) -> Result<Option<ToolOutcome>> {
        if !self
            .journal
            .has_request(&self.assignment.lease.assignment_id, &call.publish_id)?
        {
            return Ok(None);
        }
        let response = self
            .client
            .call(Request::Resume(Operation {
                context: context(&self.assignment, uuid::Uuid::new_v4().to_string()),
                payload: Resume {
                    checkpoint_revision: self.revision,
                    outstanding_operations: vec![call.publish_id.clone()],
                },
            }))
            .await?;
        let Response::Resumed { operations, .. } = response else {
            anyhow::bail!("pending tool reconciliation unavailable");
        };
        let operation = operations
            .iter()
            .find(|op| op.operation_id == call.publish_id)
            .context("missing tool reconciliation")?;
        if operation.status == OperationStatus::NotStarted {
            ensure!(
                self.journal
                    .execution_for(&self.assignment.lease.assignment_id, &call.publish_id)?
                    .is_none(),
                "local execution lacks a canonical receipt"
            );
            return Ok(None);
        }
        // The canonical receipt already owns this effect. run_tool replays
        // known results or reconciles execution; guest dispatch observes Stop
        // before starting any process, including a previously lost Execute.
        self.run_tool(state, call, None).await.map(Some)
    }

    async fn run_tool(
        &mut self,
        _state: &LoopState,
        call: &PendingCall,
        _arguments: Option<&Value>,
    ) -> Result<ToolOutcome> {
        let id = &call.publish_id;
        let response = self
            .request(
                id,
                Request::CallTool(Operation {
                    context: context(&self.assignment, id.clone()),
                    payload: call.clone(),
                }),
            )
            .await?;
        let response = match response {
            Response::ArtifactTransfer(transfer) => {
                ensure!(
                    transfer.operation_id == *id
                        && beale_contracts::swarm::artifacts::transfer_tool(&call.call.name),
                    "unexpected artifact transfer"
                );
                crate::artifacts::run(
                    &self.client,
                    &self.journal,
                    &self.assignment,
                    &self.workspace,
                    &transfer,
                )
                .await?
            }
            Response::Execute(execution) => {
                ensure!(
                    execution.context.matches(&self.assignment)
                        && execution.context.operation_id == *id,
                    "execution assignment mismatch"
                );
                execution
                    .payload
                    .task
                    .validate()
                    .map_err(anyhow::Error::msg)?;
                let location = match &execution.payload.task {
                    GuestTask::Tool { call: task } if task == &call.call => ToolLocation::Guest,
                    GuestTask::VerificationBatch {
                        command,
                        timeout_seconds,
                    } if call.call.name == "findings_verify" => {
                        let arguments: beale_contracts::findings::Command =
                            serde_json::from_str(&call.call.arguments)?;
                        arguments.validate().map_err(anyhow::Error::msg)?;
                        ensure!(
                            arguments.command == *command
                                && arguments.timeout_seconds == *timeout_seconds,
                            "verifier task differs from assigned call"
                        );
                        ToolLocation::AppServerWithGuestExecution
                    }
                    _ => anyhow::bail!("guest execution does not match assigned call"),
                };
                ensure!(
                    self.assignment
                        .tools
                        .iter()
                        .any(|binding| binding.name == call.call.name
                            && binding.location == location
                            && matches!(
                                (&binding.owner, location),
                                (ToolOwner::Base, ToolLocation::Guest)
                                    | (
                                        ToolOwner::Feature(_),
                                        ToolLocation::AppServerWithGuestExecution
                                    )
                            )),
                    "execution tool was not assigned to this guest"
                );
                self.journal.receive_execution(
                    &self.assignment.lease.assignment_id,
                    id,
                    &execution.payload,
                )?;
                // A lost connection before dispatch is not permission to run.
                self.client.wait_connected(&self.assignment).await?;
                if self
                    .journal
                    .execution_prepared(&execution.payload.execution_id)?
                {
                    loop {
                        self.client.wait_connected(&self.assignment).await?;
                        let generation = self.client.state.borrow().connection_generation;
                        let authorization = self
                            .client
                            .call(Request::AuthorizeExecution(Operation {
                                context: execution.context.clone(),
                                payload: ExecutionAuthorization {
                                    execution_id: execution.payload.execution_id.clone(),
                                },
                            }))
                            .await?;
                        ensure!(
                            matches!(authorization, Response::Accepted),
                            "guest execution authorization changed or is unavailable; execution was not started"
                        );
                        // An acknowledgement from an earlier connection cannot authorize dispatch.
                        let current = self.client.state.borrow();
                        if current.leased(&self.assignment, crate::now())
                            && current.connection_generation == generation
                        {
                            break;
                        }
                    }
                }
                let outcome = match self.journal.dispatch(
                    &self.assignment.lease.assignment_id,
                    id,
                    &execution.payload,
                )? {
                    Dispatch::Start => {
                        let result = executor::execute(
                            &execution.payload.task,
                            &self.workspace,
                            self.journal.root(),
                            &self.assignment,
                            self.client.state.clone(),
                        )
                        .await;
                        self.journal
                            .result(&execution.payload.execution_id, &result)?;
                        result
                    }
                    Dispatch::Recorded(result) => result,
                };
                self.report(&execution.payload.execution_id, outcome)
                    .await?
            }
            Response::Error {
                code: ErrorCode::Indeterminate,
                ..
            } => self.reconcile(id).await?,
            Response::ToolResult(_)
                if self
                    .journal
                    .execution_for(&self.assignment.lease.assignment_id, id)?
                    .is_some_and(|(_, outcome)| {
                        matches!(outcome, ExecutionOutcome::Indeterminate)
                    }) =>
            {
                self.reconcile(id).await?
            }
            other => other,
        };
        let Response::ToolResult(result) = response else {
            anyhow::bail!("execution remains unresolved; no automatic retry");
        };
        // Only the host-redacted output enters the shared loop/model context.
        self.journal.response(
            &self.assignment.lease.assignment_id,
            id,
            &Response::ToolResult(result.clone()),
        )?;
        Ok(ToolOutcome {
            model_output: if call.call.name == "load_plugin_or_feature" {
                result.model_output
            } else {
                beale_tools::model_preview(&result.model_output, &self.files)
            },
            review_unavailable: result.review_unavailable,
            operations: result.committed_operations,
        })
    }
    async fn checkpoint(
        &mut self,
        state: &LoopState,
        point: beale_agent_loop::Checkpoint<'_>,
    ) -> Result<()> {
        let incorporated_operations = match point {
            beale_agent_loop::Checkpoint::Inference { operation_id } => vec![operation_id.into()],
            beale_agent_loop::Checkpoint::Call {
                outcome: Some(outcome),
                ..
            } => outcome.operations.clone(),
            _ => vec![],
        };
        let id = uuid::Uuid::new_v4().to_string();
        let pending = Operation {
            context: context(&self.assignment, id.clone()),
            payload: SaveCheckpoint {
                expected_revision: self.revision,
                checkpoint: Checkpoint {
                    schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
                    revision: self
                        .revision
                        .checked_add(1)
                        .context("checkpoint revision overflow")?,
                    state: state.clone(),
                },
                incorporated_operations,
            },
        };
        // Generated next-call IDs and the checkpoint request survive a crash
        // between applying a loop transition and receiving the host receipt.
        self.journal
            .save_checkpoint(&self.assignment.lease.assignment_id, Some(&pending))?;
        let response = self
            .request(&id, Request::Checkpoint(pending.clone()))
            .await?;
        ensure!(
            matches!(response,Response::CheckpointCommitted {revision} if revision==pending.payload.checkpoint.revision),
            "checkpoint not committed"
        );
        self.revision = pending.payload.checkpoint.revision;
        self.journal
            .save_checkpoint(&self.assignment.lease.assignment_id, None)?;
        Ok(())
    }
    fn stop_requested(&mut self) -> bool {
        self.client.state.borrow().control(&self.assignment) == Control::Stop
    }
    fn yield_requested(&mut self) -> Result<bool> {
        Ok(self.client.state.borrow().control(&self.assignment) == Control::Yield)
    }
}
