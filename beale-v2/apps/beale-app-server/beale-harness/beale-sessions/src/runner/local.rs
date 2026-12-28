//! Trusted in-process execution of assigned swarm agents. No guest process,
//! enrollment credential, socket, or virtualization resource is involved.
use super::*;
#[path = "local_artifacts.rs"]
mod artifacts;
use anyhow::{Context, Result, ensure};
use beale_agent_loop::{AgentPorts, InferOutcome, LoopState, ModelStep, PendingCall, ToolOutcome};
use beale_storage::rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;

pub(crate) struct StopMonitor {
    pub receiver: tokio::sync::watch::Receiver<bool>,
    task: Option<tokio::task::JoinHandle<()>>,
}
impl Drop for StopMonitor {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
impl StopMonitor {
    pub(crate) async fn close(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}
pub(crate) fn monitor_stop(db: HostDatabase, assignment: &Assignment) -> Option<StopMonitor> {
    (assignment.runner_id == HOST_RUNNER).then(|| monitor_operation_stop(db, assignment))
}
pub(crate) fn monitor_operation_stop(db: HostDatabase, assignment: &Assignment) -> StopMonitor {
    let lease = assignment.lease.clone();
    let runner = assignment.runner_id.clone();
    let (sender, receiver) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(async move {
        let journal = Journal { db };
        loop {
            let stopped = journal.controls(&runner).map_or(true, |controls| {
                controls
                    .iter()
                    .any(|(current, command)| current == &lease && *command == Control::Stop)
            });
            if stopped {
                sender.send_replace(true);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    });
    StopMonitor {
        receiver,
        task: Some(task),
    }
}

pub(crate) fn prepare(assignment: &mut Assignment) -> Result<()> {
    let os = if cfg!(windows) {
        GuestOs::Windows
    } else if cfg!(target_os = "macos") {
        GuestOs::Macos
    } else {
        GuestOs::Linux
    };
    let mut shells = beale_tools::available_shells()
        .into_iter()
        .map(|name| format!("shell.{name}"))
        .collect::<Vec<_>>();
    if let Some(default) = beale_tools::preferred_unix_shell() {
        shells.push(format!("shell.default.{default}"));
    }
    crate::runner_contract::retarget_shell(&mut assignment.tools, os, &shells)
        .map_err(anyhow::Error::msg)?;
    for tool in &mut assignment.tools {
        if tool.owner == ToolOwner::Base {
            if let Some(definition) = beale_tools::definitions()
                .into_iter()
                .find(|definition| definition["name"] == tool.name)
            {
                tool.definition = definition;
            } else if matches!(tool.name.as_str(), "sh" | "zsh") {
                tool.definition["description"] = serde_json::Value::String(format!(
                    "Run a {} command in this workspace.",
                    tool.name
                ));
                if let Some(properties) =
                    tool.definition["parameters"]["properties"].as_object_mut()
                {
                    properties.remove("machine");
                }
            }
            tool.location = ToolLocation::AppServer;
        } else if tool.name == "findings_verify" {
            tool.location = ToolLocation::AppServer;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct Executor {
    journal: Journal,
    backend: std::sync::Weak<dyn Backend>,
    slots: Arc<tokio::sync::Semaphore>,
    running: Arc<Mutex<HashSet<String>>>,
}

impl Executor {
    pub(crate) fn new(proxy: Proxy) -> Self {
        Self {
            journal: proxy.journal.clone(),
            backend: Arc::downgrade(&proxy.backend),
            slots: proxy.slots.clone(),
            running: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(crate) fn running_guard(&self) -> Result<std::sync::MutexGuard<'_, HashSet<String>>> {
        self.running
            .lock()
            .map_err(|_| anyhow::anyhow!("host worker lock failed"))
    }

    pub(crate) fn start(&self, id: &str) -> Result<()> {
        let mut running = self
            .running
            .lock()
            .map_err(|_| anyhow::anyhow!("host worker lock failed"))?;
        if running.contains(id) {
            return Ok(());
        }
        let Some(observation) = self.journal.observation(id, now())? else {
            return Ok(());
        };
        if observation.completed || observation.assignment.runner_id != HOST_RUNNER {
            return Ok(());
        }
        if observation.assignment.lease_expires_at_ms <= now() {
            let recovered = self.journal.recover_host_inference(id, now())?;
            if recovered > 0 {
                beale_host_log::info!(
                    "Recovered {recovered} interrupted host inference receipt(s) for assignment {id}"
                );
            }
        }
        let mut assignment = observation.assignment;
        if self.journal.reconcile_host_checkpoint(id, now())? {
            assignment = self
                .journal
                .observation(id, now())?
                .context("reconciled host assignment missing")?
                .assignment;
        }
        let unresolved: bool = self.journal.db.with_connection(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state='indeterminate')",
            [id], |row| row.get(0),
        )?))?;
        if unresolved {
            // Stopped work stays available for explicit turn settlement. Do
            // not recreate a cancelled recovery question on every dispatch.
            if self
                .journal
                .controls(HOST_RUNNER)?
                .iter()
                .any(|(lease, control)| {
                    lease == &assignment.lease && matches!(control, Control::Stop)
                })
            {
                return Ok(());
            }
            let backend = self.backend.upgrade().context("host executor stopped")?;
            running.insert(id.into());
            let active = self.running.clone();
            let id = id.to_owned();
            tokio::spawn(async move {
                if let Err(error) = backend.recover_host(&assignment).await {
                    beale_host_log::error!("Host agent recovery pending: {error:#}");
                }
                if let Ok(mut running) = active.lock() {
                    running.remove(&id);
                }
            });
            return Ok(());
        }
        if assignment.lease_expires_at_ms <= now() {
            let control = self
                .journal
                .controls(HOST_RUNNER)?
                .into_iter()
                .find(|(lease, _)| lease == &assignment.lease)
                .map(|(_, command)| command);
            assignment = self
                .journal
                .fence(&assignment.lease, now())
                .context("host recovery fence")?;
            if let Some(command) = control {
                self.journal
                    .control(&assignment.lease, command)
                    .context("host recovery control")?;
            }
        }
        let proxy = Proxy {
            journal: self.journal.clone(),
            backend: self.backend.upgrade().context("host executor stopped")?,
            slots: self.slots.clone(),
        };
        running.insert(id.into());
        let active = self.running.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            if let Err(error) = Self::run(proxy, assignment).await {
                beale_host_log::error!("host swarm worker interrupted: {error:#}");
            }
            if let Ok(mut running) = active.lock() {
                running.remove(&id);
            }
        });
        Ok(())
    }

    async fn run(proxy: Proxy, assignment: Assignment) -> Result<()> {
        let mut state = assignment.checkpoint.state.clone();
        let mut ports = Ports {
            files: beale_tools::AgentFiles::for_session(&assignment.session_id)?,
            proxy: proxy.clone(),
            revision: assignment.checkpoint.revision,
            assignment,
        };
        let mut config = beale_agent_loop::LoopConfig::session(
            state.format == beale_contracts::inference::MessageFormat::Anthropic,
        );
        config.context_budget = Some(512 * 1024);
        let heartbeat_context = ports.context(Uuid::new_v4().to_string());
        let mut work = Box::pin(beale_agent_loop::run(&mut state, &config, &mut ports));
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
        let outcome = loop {
            tokio::select! {
                result = &mut work => break result,
                _ = timer.tick() => {
                    proxy.journal.heartbeat(HOST_RUNNER, &heartbeat_context, now())?;
                }
            }
        };
        drop(work);
        if let Err(error) = outcome {
            match error {
                beale_agent_loop::LoopError::Port(error) => return Err(error),
                _ => {
                    state.finish(
                        beale_agent_loop::Ending::Interrupted,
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
        let response = ports
            .request(Request::Complete(Operation {
                context: ports.context(Uuid::new_v4().to_string()),
                payload: ports.revision,
            }))
            .await?;
        ensure!(
            matches!(response, Response::Accepted),
            "host completion was not accepted"
        );
        Ok(())
    }
}

struct Ports {
    files: beale_tools::AgentFiles,
    proxy: Proxy,
    assignment: Assignment,
    revision: u64,
}

impl Ports {
    fn context(&self, operation_id: String) -> OperationContext {
        OperationContext {
            lease: self.assignment.lease.clone(),
            operation_id,
            config_revision: self.assignment.config_revision,
        }
    }
    async fn request(&self, request: Request) -> Result<Response> {
        ensure!(
            self.assignment.runner_id == HOST_RUNNER,
            "host executor cannot run a guest assignment"
        );
        let principal = Principal {
            runner_id: HOST_RUNNER.into(),
            generation: 0,
            expires: u64::MAX,
            credential: String::new(),
        };
        self.proxy.dispatch_owned(&principal, &request).await
    }
    fn control(&self) -> Result<Control> {
        Ok(self
            .proxy
            .journal
            .controls(HOST_RUNNER)?
            .into_iter()
            .find(|(lease, _)| lease == &self.assignment.lease)
            .map_or(Control::Continue, |(_, command)| command))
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
        let response = self
            .request(Request::Infer(Operation {
                context: self.context(operation_id.into()),
                payload: Infer {
                    context_usage,
                    input: input.to_vec(),
                    attempt: 0,
                },
            }))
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
            Response::Inference(InferenceResult::Safeguard) => Ok(InferOutcome::Safeguard),
            Response::Inference(InferenceResult::Stopped) => Ok(InferOutcome::Stopped),
            _ => anyhow::bail!("host inference receipt unavailable"),
        }
    }
    async fn observe_step(&mut self, _state: &LoopState, step: &ModelStep) -> Result<()> {
        if !step.text.is_empty() {
            let sequence: i64 = self.proxy.journal.db.with_connection(|db| {
                Ok(db.query_row(
                "SELECT coalesce(max(sequence),0)+1 FROM runner_progress WHERE assignment_id=?1",
                [&self.assignment.lease.assignment_id], |r| r.get(0),
            )?)
            })?;
            let response = self
                .request(Request::Progress(Operation {
                    context: self.context(Uuid::new_v4().to_string()),
                    payload: ProgressUpdate {
                        sequence: u64::try_from(sequence)?,
                        event: Progress::Commentary {
                            text: step.text.clone(),
                        },
                    },
                }))
                .await?;
            ensure!(
                matches!(response, Response::Accepted),
                "host progress unavailable"
            );
        }
        Ok(())
    }
    async fn recover_tool(
        &mut self,
        state: &LoopState,
        call: &PendingCall,
    ) -> Result<Option<ToolOutcome>> {
        let saved: Option<String> = self.proxy.journal.db.with_connection(|db| Ok(db.query_row(
            "SELECT state FROM runner_operations WHERE assignment_id=?1 AND id=?2 ORDER BY attempt DESC LIMIT 1",
            params![self.assignment.lease.assignment_id, call.publish_id], |r| r.get(0),
        ).optional()?))?;
        match saved.as_deref() {
            None | Some("user_retry") => Ok(None),
            Some("committed") => self.run_tool(state, call, None).await.map(Some),
            _ => anyhow::bail!("host tool outcome is uncertain; reconcile before continuing"),
        }
    }
    async fn run_tool(
        &mut self,
        _state: &LoopState,
        call: &PendingCall,
        _arguments: Option<&Value>,
    ) -> Result<ToolOutcome> {
        let response = self
            .request(Request::CallTool(Operation {
                context: self.context(call.publish_id.clone()),
                payload: call.clone(),
            }))
            .await?;
        let response = if let Response::ArtifactTransfer(transfer) = response {
            artifacts::run(self, &transfer).await?
        } else {
            response
        };
        let Response::ToolResult(result) = response else {
            anyhow::bail!("host tool receipt unavailable");
        };
        Ok(ToolOutcome {
            model_output: if call.call.name == crate::catalog::LOAD {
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
        let revision = self
            .revision
            .checked_add(1)
            .context("checkpoint revision overflow")?;
        let response = self
            .request(Request::Checkpoint(Operation {
                context: self.context(Uuid::new_v4().to_string()),
                payload: SaveCheckpoint {
                    expected_revision: self.revision,
                    checkpoint: Checkpoint {
                        schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
                        revision,
                        state: state.clone(),
                    },
                    incorporated_operations,
                },
            }))
            .await?;
        if let Response::Error { code, .. } = &response {
            anyhow::bail!("host checkpoint not committed: {code:?}");
        }
        ensure!(
            matches!(response, Response::CheckpointCommitted { revision: saved } if saved == revision),
            "host checkpoint not committed"
        );
        self.revision = revision;
        Ok(())
    }
    fn stop_requested(&mut self) -> bool {
        self.control()
            .map_or(true, |control| control == Control::Stop)
    }
    fn yield_requested(&mut self) -> Result<bool> {
        Ok(self.control()? == Control::Yield)
    }
}
