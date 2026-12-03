//! Swarm's host adapter. Hive provides infrastructure; this service owns agent
//! lineage, allocation, guest startup, durable dispatch and control.
pub mod allocation;
mod artifacts;
pub(crate) mod host;
mod launch;
mod manual;
mod memory;
pub(crate) mod task_artifacts;
mod task_cancel;
mod task_compute;
pub(crate) mod task_http;
mod task_requeue;
use crate::runner::{Journal, Profile};
use anyhow::{Context, Result, ensure};
use beale_contracts::{
    agent_state::{Ending, LoopState, Phase},
    runner::*,
    swarm::{self, Agent, AgentStatus, Delegate, FlowId, Outcome, Run},
};
use beale_storage::HostDatabase;
use beale_swarm::{
    Store,
    flow::{Directive, Registry},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Service {
    db: HostDatabase,
    store: Store,
    journal: Journal,
    dispatch: Arc<Mutex<()>>,
    scheduler: Arc<tokio::sync::Mutex<()>>,
    allocator: allocation::Allocator,
}
#[derive(Serialize, Deserialize)]
struct Template {
    root: Assignment,
    profile: Profile,
    #[serde(default)]
    continuations: BTreeMap<String, Assignment>,
}

pub(crate) fn native_hosts(
    db: HostDatabase,
    root: std::path::PathBuf,
) -> Result<host::NetworkHosts> {
    host::NetworkHosts::new(
        host::Host::native(db, root)?,
        std::env::var("BEALE_GUEST_PROXY_URL").unwrap_or_default(),
    )
}
pub(crate) fn compute_router(hosts: &host::NetworkHosts, token: String) -> axum::Router {
    host::router(hosts.local.clone(), token)
}

impl Service {
    pub fn new(
        db: HostDatabase,
        journal: Journal,
        flows: Registry,
        hosts: Arc<dyn allocation::Hosts>,
    ) -> Result<Self> {
        Ok(Self {
            store: Store::open(db.clone(), flows)?,
            allocator: allocation::Allocator::new(db.clone(), journal.clone(), hosts)?,
            db,
            journal,
            dispatch: Arc::new(Mutex::new(())),
            scheduler: Arc::new(tokio::sync::Mutex::new(())),
        })
    }
    /// Called by the host session boundary after assembling resources. The
    /// runner_id is replaced by harness allocation; models supply only purpose.
    pub fn start(
        &self,
        mut root: Assignment,
        profile: Profile,
        flow: FlowId,
        task: String,
    ) -> Result<Run> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        ensure!(
            crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &root.workspace_id)?,
            "Swarm is disabled for this workspace"
        );
        ensure!(
            root.parent_agent_id.is_none()
                && root.checkpoint.revision == 0
                && matches!(root.checkpoint.state.phase, Phase::Infer { .. }),
            "Swarm requires a fresh root assignment"
        );
        ensure!(
            profile.id == root.inference_profile_id,
            "Swarm profile mismatch"
        );
        if self
            .journal
            .observation(&root.lease.assignment_id, crate::runner::now())?
            .is_some()
        {
            let (run_id, agent_id) = self
                .store
                .owner(&root.lease.assignment_id)
                .context("root assignment is already owned outside Swarm")?;
            ensure!(
                run_id == root.lease.assignment_id && agent_id == root.agent_id,
                "root assignment ownership changed"
            );
        }
        let session = self
            .db
            .session(&root.session_id)?
            .context("Swarm session does not exist")?;
        ensure!(
            session.session.workspace_id == root.workspace_id
                && !self.db.session_archived(&root.session_id)?,
            "Swarm session workspace is unavailable"
        );
        for definition in beale_swarm::definitions() {
            if root.role == "task-worker"
                && matches!(
                    definition["name"].as_str(),
                    Some(
                        beale_swarm::TASK_CREATE
                            | beale_swarm::TASK_QUEUE
                            | beale_swarm::TASK_LIST
                            | beale_swarm::TASK_COMPLETE
                    )
                )
            {
                continue;
            }
            let name = definition["name"]
                .as_str()
                .context("missing Swarm tool name")?
                .to_owned();
            let binding = ToolBinding {
                name: name.clone(),
                owner: ToolOwner::Feature(beale_swarm::FEATURE_ID.into()),
                definition,
                location: if swarm::artifacts::transfer_tool(&name) {
                    ToolLocation::AppServerWithGuestExecution
                } else {
                    ToolLocation::AppServer
                },
                review: Review::Exempt,
            };
            if let Some(old) = root.tools.iter().find(|t| t.name == name) {
                ensure!(old == &binding, "Swarm tool binding conflict");
            } else {
                root.tools.push(binding);
            }
        }
        if !root
            .required_capabilities
            .iter()
            .any(|c| c == swarm::artifacts::CAPABILITY)
        {
            root.required_capabilities
                .push(swarm::artifacts::CAPABILITY.into());
        }
        root.features.retain(|f| f.id != beale_swarm::FEATURE_ID);
        root.features.push(FeatureBinding {
            id: beale_swarm::FEATURE_ID.into(),
            guidance: if root.role == "task-worker" {
                beale_swarm::TASK_WORKER_GUIDANCE
            } else {
                beale_swarm::GUIDANCE
            }
            .into(),
            subagents: true,
        });
        let run = Run {
            schema_version: swarm::SCHEMA_VERSION,
            id: root.lease.assignment_id.clone(),
            workspace_id: root.workspace_id.clone(),
            session_id: root.session_id.clone(),
            flow,
            revision: 0,
            root_agent_id: root.agent_id.clone(),
            agents: vec![Agent {
                id: root.agent_id.clone(),
                assignment_id: root.lease.assignment_id.clone(),
                parent_id: None,
                role: root.role.clone(),
                task,
                purpose: root.purpose,
                status: AgentStatus::Queued,
                cancel_requested: false,
                outcome: None,
            }],
        };
        self.store.start(
            run,
            &serde_json::to_value(Template {
                root,
                profile,
                continuations: BTreeMap::new(),
            })?,
        )
    }
    /// Prepare a successor turn for the same worker and task attempt. The
    /// scheduler dispatches this durable intent using its normal retry path.
    pub fn continue_task_worker(
        &self,
        run_id: &str,
        worker_id: &str,
        source_assignment_id: &str,
        expected_revision: u64,
        feedback: &str,
    ) -> Result<beale_swarm::store::WorkerContinuation> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let run = self.store.get(run_id)?;
        ensure!(
            crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
                && !self.db.session_archived(&run.session_id)?,
            "Swarm continuation is unavailable"
        );
        let source = self
            .journal
            .observation(source_assignment_id, crate::runner::now())?
            .context("source assignment is unavailable")?;
        ensure!(source.completed, "source assignment has not completed");
        self.store.continue_task_worker(
            run_id,
            worker_id,
            expected_revision,
            &source.assignment,
            feedback,
        )
    }
    pub fn get(&self, id: &str) -> Result<Run> {
        self.store.get(id)
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let run = self.store.get(id)?;
        self.store
            .cancel(id, &run.root_agent_id, &run.root_agent_id)
    }
    /// Host admission boundary; the scheduler owns every subsequent placement
    /// attempt. Workspace and provider ownership come from the selected run.
    pub fn queue_task(
        &self,
        run_id: &str,
        parent_id: &str,
        operation: &str,
        request: &swarm::tasks::QueueTask,
    ) -> Result<swarm::tasks::Admission> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let run = self.store.get(run_id)?;
        ensure!(
            crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
                && !self.db.session_archived(&run.session_id)?,
            "Swarm task admission is unavailable"
        );
        self.store.queue_task(run_id, parent_id, operation, request)
    }
    /// Fresh tool calls are scoped from the authenticated assignment, never an
    /// agent/workspace identifier supplied by the model. Retries reuse receipts.
    pub(crate) fn tool(
        &self,
        assignment: &Assignment,
        operation: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let (id, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&id)?;
        ensure!(
            run.workspace_id == assignment.workspace_id
                && run.session_id == assignment.session_id
                && agent == assignment.agent_id,
            "Swarm assignment ownership mismatch"
        );
        let current = self
            .journal
            .observation(&assignment.lease.assignment_id, crate::runner::now())?
            .context("Swarm assignment missing")?;
        ensure!(
            !current.completed
                && current.assignment.lease == assignment.lease
                && current.assignment.config_revision == assignment.config_revision
                && current.assignment.lease_expires_at_ms > crate::runner::now(),
            "Swarm assignment is stale"
        );
        ensure!(
            crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
                && !self.db.session_archived(&run.session_id)?,
            "Swarm tools are unavailable"
        );
        match name {
            beale_swarm::TASK_CREATE => {
                let spec: swarm::tasks::TaskSpec = serde_json::from_value(arguments)?;
                let origin = swarm::tasks::Origin::Agent {
                    run_id: id,
                    agent_id: agent,
                };
                Ok(serde_json::to_value(
                    beale_swarm::tasks::TaskStore::open(self.db.clone())?.create(
                        &run.workspace_id,
                        operation,
                        origin,
                        spec,
                    )?,
                )?)
            }
            beale_swarm::TASK_QUEUE => {
                let request: swarm::tasks::QueueTask = serde_json::from_value(arguments)?;
                Ok(serde_json::to_value(
                    self.store.queue_task(&id, &agent, operation, &request)?,
                )?)
            }
            beale_swarm::TASK_STATUS | beale_swarm::TASK_LIST => {
                let request: swarm::tasks::TaskQuery = if name == beale_swarm::TASK_LIST {
                    beale_swarm::task_list(arguments)?
                } else {
                    serde_json::from_value(arguments)?
                };
                ensure!(
                    name == beale_swarm::TASK_LIST || !request.task_id.is_empty(),
                    "use swarm_task_list to list tasks"
                );
                Ok(serde_json::to_value(
                    self.store.task_status(&run.workspace_id, &request)?,
                )?)
            }
            // Previously admitted assignments may still replay the canonical decision call.
            // New descriptors expose only the explicit completion and invalidation tools.
            beale_swarm::TASK_DECIDE
            | beale_swarm::TASK_COMPLETE
            | beale_swarm::TASK_INVALIDATE => {
                let request: swarm::tasks::DecideTask = if name == beale_swarm::TASK_DECIDE {
                    serde_json::from_value(arguments)?
                } else {
                    beale_swarm::task_assessment(name, arguments)?
                };
                Ok(serde_json::to_value(
                    self.store.decide_task(&id, &agent, operation, &request)?,
                )?)
            }
            beale_swarm::DELEGATE => {
                let request: Delegate = serde_json::from_value(arguments)?;
                Ok(serde_json::to_value(
                    self.store.delegate(&id, &agent, operation, &request)?,
                )?)
            }
            beale_swarm::STATUS => {
                let selection: swarm::AgentSelection = serde_json::from_value(arguments)?;
                let target = if selection.agent_id.is_empty() {
                    &agent
                } else {
                    &selection.agent_id
                };
                let view = self.store.view(&id, &agent, target)?;
                // Bound aggregate model output independently of stored outcomes.
                let mut page = Vec::new();
                let mut bytes = 0;
                let mut truncated = false;
                for item in view {
                    let encoded = serde_json::to_vec(&item)?;
                    if bytes + encoded.len() > 256 * 1024 {
                        truncated = true;
                        break;
                    }
                    bytes += encoded.len();
                    page.push(item);
                }
                Ok(
                    json!({"agents":page,"truncated":truncated,"guidance":"Query a descendant directly to inspect its subtree."}),
                )
            }
            beale_swarm::CANCEL => {
                let selection: swarm::AgentSelection = serde_json::from_value(arguments)?;
                ensure!(
                    selection.agent_id != agent,
                    "use the host Stop control to stop yourself"
                );
                self.store.cancel(&id, &agent, &selection.agent_id)?;
                Ok(json!({"cancel_requested":true,"agent_id":selection.agent_id}))
            }
            _ => anyhow::bail!("unknown Swarm tool"),
        }
    }
    pub async fn tick(&self) -> Result<()> {
        self.tick_manual(None).await
    }
    pub(crate) async fn tick_manual(&self, context: Option<&crate::SessionState>) -> Result<()> {
        let _guard = self.scheduler.lock().await;
        let mut failure = None;
        let mut pending = Vec::new();
        for id in self.store.active()? {
            match self.prepare(&id).await {
                Ok(effects) => {
                    let run = self.store.get(&id)?;
                    for effect in effects {
                        let key = match &effect {
                            Directive::Dispatch(agent_id) => {
                                let agent =
                                    run.agent(agent_id).context("missing dispatch agent")?;
                                let (priority, queued, id) =
                                    self.store.dispatch_priority(&agent.assignment_id)?;
                                (1, priority, queued, id)
                            }
                            _ => (0, swarm::tasks::Priority::Normal, 0, id.clone()),
                        };
                        pending.push((key, id.clone(), Some(effect)));
                    }
                }
                Err(error) if failure.is_none() => failure = Some(error),
                Err(_) => {}
            }
        }
        // Free known completed capacity before considering this pass's ready
        // work. Uncertain reservations retain ownership regardless of priority.
        if let Err(error) = self.allocator.reap().await
            && failure.is_none()
        {
            failure = Some(error);
        }
        for feedback in self.store.pending_assessor_feedback()? {
            let run = self.store.get(&feedback.run_id)?;
            if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
                || self.db.session_archived(&run.session_id)?
            {
                continue;
            }
            let message = if feedback.answer.trim().is_empty() {
                "The assessor recorded no decision. Reinspect the task criteria and missing evidence."
            } else {
                feedback.answer.as_str()
            };
            let mut end = message.len().min(16_384);
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            self.continue_task_worker(
                &feedback.run_id,
                &feedback.worker_agent_id,
                &feedback.source_assignment_id,
                run.revision,
                &message[..end],
            )?;
        }
        let mut enabled_workspaces = Vec::new();
        for workspace in self.db.workspaces()? {
            if crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &workspace.id)? {
                enabled_workspaces.push(workspace.id);
            }
        }
        self.store.schedule_task_assessors(&enabled_workspaces)?;
        let mut manual = std::collections::BTreeMap::new();
        for job in self.store.pending_manual_tasks(crate::runner::now())? {
            pending.push((
                (
                    1,
                    job.task.spec.priority,
                    job.queued_at_ms,
                    job.attempt_id.clone(),
                ),
                job.run_id.clone(),
                None,
            ));
            manual.insert(job.run_id.clone(), job);
        }
        pending.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, id, effect) in pending {
            let result = if let Some(effect) = effect {
                self.apply(&id, effect).await
            } else if let Some(job) = manual.get(&id) {
                self.apply_manual(job, context).await
            } else {
                Ok(())
            };
            if let Err(error) = result
                && failure.is_none()
            {
                failure = Some(error);
            }
        }
        // Release acknowledgements can be lost after a run finishes. Reconcile
        // those intents independently of the active-run list on every tick.
        if let Err(error) = self.allocator.reap().await
            && failure.is_none()
        {
            failure = Some(error);
        }
        if let Some(error) = failure {
            Err(error)
        } else {
            Ok(())
        }
    }
    async fn prepare(&self, id: &str) -> Result<Vec<Directive>> {
        let run = self.store.get(id)?;
        if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
            || self.db.session_archived(&run.session_id)?
        {
            self.store
                .cancel(id, &run.root_agent_id, &run.root_agent_id)?;
        }
        for agent in run
            .agents
            .iter()
            .filter(|agent| agent.role == "task-assessor" && !agent.status.terminal())
        {
            if self.store.assessor_obsolete(id, &agent.id)? {
                self.store.cancel(id, &run.root_agent_id, &agent.id)?;
            }
        }
        for agent in run.agents.iter().filter(|a| !a.status.terminal()) {
            if let Some(observation) = self
                .journal
                .observation(&agent.assignment_id, crate::runner::now())?
            {
                ensure!(
                    observation.assignment.workspace_id == run.workspace_id
                        && observation.assignment.session_id == run.session_id
                        && observation.assignment.agent_id == agent.id
                        && observation.assignment.parent_agent_id == agent.parent_id,
                    "guest assignment ownership differs from Swarm lineage"
                );
                if !observation.completed {
                    self.allocator.dispatched(&agent.assignment_id).await?;
                }
                let outcome = if observation.completed {
                    let Phase::Done { answer, ending, .. } =
                        observation.assignment.checkpoint.state.phase
                    else {
                        anyhow::bail!("completed guest has no final checkpoint");
                    };
                    if ending != Ending::Answer {
                        for child in run
                            .agents
                            .iter()
                            .filter(|a| a.parent_id.as_deref() == Some(&agent.id))
                        {
                            self.store.cancel(id, &agent.id, &child.id)?;
                        }
                    }
                    Some(Outcome {
                        ending,
                        answer: bounded(answer),
                    })
                } else {
                    None
                };
                self.store
                    .observe(id, &agent.id, outcome, observation.uncertain)?;
            }
        }
        self.store.plan(id)
    }
    async fn apply(&self, id: &str, effect: Directive) -> Result<()> {
        let run = self.store.get(id)?;
        let template: Template = serde_json::from_value(self.store.host_config(id)?)?;
        match effect {
            Directive::Dispatch(agent_id) => {
                let agent = run.agent(&agent_id).context("missing dispatch agent")?;
                if agent.cancel_requested
                    || !matches!(agent.status, AgentStatus::Dispatching | AgentStatus::Queued)
                {
                    return Ok(());
                }
                if agent.role == "task-assessor" && self.store.assessor_obsolete(id, &agent_id)? {
                    self.store.cancel(id, &run.root_agent_id, &agent_id)?;
                    return Ok(());
                }
                if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
                    || self.db.session_archived(&run.session_id)?
                {
                    self.store
                        .cancel(id, &run.root_agent_id, &run.root_agent_id)?;
                    return Ok(());
                }
                let mut assignment =
                    assignment(&template.root, agent, template.continuations.get(&agent.id));
                // Never change a dispatched contract. Old queued templates can
                // shed adapters the shipped worker cannot execute.
                if let Some(prior) = self
                    .journal
                    .observation(&agent.assignment_id, crate::runner::now())?
                {
                    assignment.tools = prior.assignment.tools;
                    assignment.required_capabilities = prior.assignment.required_capabilities;
                    assignment.instructions = prior.assignment.instructions;
                } else {
                    crate::runner_contract::restrict_worker_execution(&mut assignment);
                }
                let runner = match self.allocator.allocate(&assignment).await {
                    Ok(Some(runner)) => runner,
                    Ok(None) => {
                        if !self.allocator.reserved(&agent.assignment_id)? {
                            self.store.queue(id, &agent_id)?;
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                assignment.runner_id = runner;
                assignment.lease_expires_at_ms = crate::runner::now() + 300_000;
                let guest = self
                    .journal
                    .descriptor(&assignment.runner_id)?
                    .context("allocated guest has not enrolled")?;
                crate::runner_contract::retarget_shell(&mut assignment.tools, guest.os)
                    .map_err(anyhow::Error::msg)?;
                {
                    let _guard = self
                        .dispatch
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
                    // Tool cancellation may arrive while native startup awaits.
                    let fresh = self.store.get(id)?;
                    if fresh.agent(&agent_id).is_none_or(|a| a.cancel_requested) {
                        return Ok(());
                    }
                    if agent.role == "task-assessor"
                        && self.store.assessor_obsolete(id, &agent_id)?
                    {
                        self.store.cancel(id, &run.root_agent_id, &agent_id)?;
                        return Ok(());
                    }
                    if !crate::features::applies(
                        &self.db,
                        beale_swarm::FEATURE_ID,
                        &run.workspace_id,
                    )? || self.db.session_archived(&run.session_id)?
                    {
                        self.store
                            .cancel(id, &run.root_agent_id, &run.root_agent_id)?;
                        return Ok(());
                    }
                    self.journal.assign_once(&assignment, &template.profile)?;
                    // A crash before this acknowledgement replays the same
                    // durable assignment intent, never a second execution.
                    self.store.observe(id, &agent_id, None, false)?;
                }
                self.allocator.dispatched(&agent.assignment_id).await?;
            }
            Directive::Stop(agent_id) => {
                let agent = run.agent(&agent_id).context("missing cancellation agent")?;
                if let Some(observation) = self
                    .journal
                    .observation(&agent.assignment_id, crate::runner::now())?
                {
                    if !observation.completed {
                        self.journal
                            .control(&observation.assignment.lease, Control::Stop)?;
                    }
                } else {
                    self.allocator.release(&agent.assignment_id).await?;
                    self.store.not_dispatched(id, &agent_id)?;
                }
            }
            Directive::Finish { .. } => anyhow::bail!("unexpected external finish directive"),
        }
        Ok(())
    }
}
fn assignment(
    template: &Assignment,
    agent: &Agent,
    continuation: Option<&Assignment>,
) -> Assignment {
    let mut value = template.clone();
    value.lease.assignment_id = agent.assignment_id.clone();
    value.lease.epoch = 1;
    value.lease_expires_at_ms = crate::runner::now() + 300_000;
    value.agent_id = agent.id.clone();
    value.parent_agent_id = agent.parent_id.clone();
    value.role = agent.role.clone();
    value.purpose = agent.purpose;
    if agent.parent_id.is_some() {
        value.features.retain(|f| f.subagents);
        value.tools.retain(|tool| match &tool.owner {
            ToolOwner::Feature(id) => value.features.iter().any(|f| &f.id == id),
            _ => true,
        });
        value.checkpoint.revision = 0;
        value.checkpoint.state = LoopState::new(
            template.checkpoint.state.format,
            vec![json!({"role":"user","content":agent.task})],
        );
        value.checkpoint.state.phase = Phase::Infer {
            operation_id: format!("initial-{}", agent.id),
        };
    }
    if agent.role == "task-assessor" {
        value.instructions = value.instructions.replace(
            beale_swarm::TASK_WORKER_GUIDANCE,
            beale_swarm::TASK_ASSESSOR_GUIDANCE,
        );
        value.instructions = value
            .instructions
            .replace(beale_swarm::GUIDANCE, beale_swarm::TASK_ASSESSOR_GUIDANCE);
        if !value
            .instructions
            .contains(beale_swarm::TASK_ASSESSOR_GUIDANCE)
        {
            value.instructions.push('\n');
            value
                .instructions
                .push_str(beale_swarm::TASK_ASSESSOR_GUIDANCE);
        }
        value.tools.retain(|tool| match &tool.owner {
            ToolOwner::Feature(id) if id == beale_swarm::FEATURE_ID => matches!(
                tool.name.as_str(),
                beale_swarm::TASK_STATUS
                    | beale_swarm::TASK_INVALIDATE
                    | beale_contracts::swarm::artifacts::LIST
                    | beale_contracts::swarm::artifacts::BROWSE
                    | beale_contracts::swarm::artifacts::FETCH
            ),
            _ => true,
        });
        let definition = beale_swarm::definitions()
            .into_iter()
            .find(|definition| definition["name"] == beale_swarm::TASK_COMPLETE)
            .expect("Swarm completion definition");
        value.tools.push(ToolBinding {
            name: beale_swarm::TASK_COMPLETE.into(),
            owner: ToolOwner::Feature(beale_swarm::FEATURE_ID.into()),
            definition,
            location: ToolLocation::AppServer,
            review: Review::Exempt,
        });
        if let Some(feature) = value
            .features
            .iter_mut()
            .find(|f| f.id == beale_swarm::FEATURE_ID)
        {
            feature.guidance = beale_swarm::TASK_ASSESSOR_GUIDANCE.into();
        }
        value.instructions.push_str("\nYou are an independent task assessor. Your prompt contains no worker conversation. Inspect the task record and evidence before deciding. If evidence is insufficient, answer with concrete missing checks for the same worker.");
    }
    if let Some(saved) = continuation {
        value = saved.clone();
        value.lease.assignment_id = agent.assignment_id.clone();
        value.lease.epoch = 1;
        value.lease_expires_at_ms = crate::runner::now() + 300_000;
        value.agent_id = agent.id.clone();
        value.parent_agent_id = agent.parent_id.clone();
    }
    value
}
fn bounded(mut answer: String) -> String {
    if answer.len() > swarm::MAX_RESULT_BYTES {
        let mut end = swarm::MAX_RESULT_BYTES;
        while !answer.is_char_boundary(end) {
            end -= 1;
        }
        answer.truncate(end);
    }
    answer
}

#[cfg(test)]
mod tests;
