//! Swarm's host adapter. Hive provides infrastructure; this service owns agent
//! lineage, allocation, guest startup, durable dispatch and control.
pub mod allocation;
mod artifacts;
mod execution;
pub(crate) mod host;
mod launch;
mod manual;
mod memory;
mod task_abandon;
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
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, TransactionBehavior},
};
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

/// A directive (or manual startup when `None`) with its global dispatch order.
type PendingEffect = (
    (u8, swarm::tasks::Priority, u64, String),
    String,
    Option<Directive>,
);
/// Admit a small number per pass so a newly raised ceiling does not create a
/// simultaneous provider or guest startup burst.
const NEW_ADMISSIONS_PER_SESSION_TICK: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetupError {
    Endpoint,
    Package,
    Shell,
    Image,
    Build,
    BuildPythonPackage,
}
impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Endpoint => "guest runner WebSocket endpoint is unavailable",
            Self::Package => "compatible guest runner package could not be installed or rebuilt",
            Self::Shell => "selected guest image is missing its required command shell",
            Self::Image => "selected guest image and runner package are incompatible",
            Self::Build => "selected container Dockerfile failed to build",
            Self::BuildPythonPackage => {
                "selected container Dockerfile requests a Python package unavailable for this image"
            }
        })
    }
}
impl std::error::Error for SetupError {}

#[derive(Clone)]
pub struct Service {
    db: HostDatabase,
    store: Store,
    journal: Journal,
    dispatch: Arc<Mutex<()>>,
    scheduler: Arc<tokio::sync::Mutex<()>>,
    allocator: allocation::Allocator,
    local: Arc<std::sync::OnceLock<crate::runner::local::Executor>>,
    /// Placements whose guest setup outlasted one scheduler pass.
    placing: Arc<Mutex<BTreeMap<String, PlacementTask>>>,
}
struct PlacementTask {
    selection: beale_contracts::compute::Selection,
    task: tokio::task::JoinHandle<Result<Option<String>>>,
}
/// How long a scheduler pass waits for one placement before letting its guest
/// setup continue in the background.
const PLACEMENT_WAIT: std::time::Duration = std::time::Duration::from_millis(250);
enum Placement {
    /// A runner is ready, or `None` when no capacity is available yet.
    Settled(Option<String>),
    /// Guest setup is still running; a later pass picks up its result.
    Pending,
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
    pub(crate) fn attach_host_executor(&self, proxy: crate::runner::Proxy) -> Result<()> {
        self.local
            .set(crate::runner::local::Executor::new(proxy))
            .map_err(|_| anyhow::anyhow!("host executor already attached"))
    }

    pub(crate) fn start_host_assignment(
        &self,
        assignment: &mut Assignment,
        profile: &Profile,
    ) -> Result<()> {
        ensure!(
            assignment.runner_id == crate::runner::HOST_RUNNER,
            "assignment is not local"
        );
        let executor = self.local.get().context("host executor unavailable")?;
        crate::runner::local::prepare(assignment)?;
        self.journal.assign_once(assignment, profile)?;
        executor.start(&assignment.lease.assignment_id)
    }

    pub(crate) fn resume_host_assignment(&self, id: &str) -> Result<()> {
        if let Some(executor) = self.local.get() {
            executor.start(id)?;
        }
        Ok(())
    }

    pub(crate) fn session_journal(&self) -> &Journal {
        &self.journal
    }

    pub(crate) async fn allocate_session(
        &self,
        assignment: &Assignment,
        cluster_id: Option<uuid::Uuid>,
    ) -> Result<Option<String>> {
        self.allocator
            .allocate_with_selection(
                assignment,
                &beale_contracts::compute::Selection {
                    agent: cluster_id,
                    ..Default::default()
                },
            )
            .await
    }

    pub(crate) async fn session_dispatched(&self, id: &str) -> Result<()> {
        self.allocator.dispatched(id).await
    }

    /// Places an assignment without holding up the scheduler pass. Reserving
    /// and replaying a finished setup are quick and settle within the pass.
    /// An image build, VM start or package copy that takes longer continues in
    /// the background, so other dispatch, Stop and cancellation keep working.
    async fn place(
        &self,
        assignment: &Assignment,
        selection: beale_contracts::compute::Selection,
    ) -> Result<Placement> {
        let id = assignment.lease.assignment_id.clone();
        let finished = {
            let mut placing = self
                .placing
                .lock()
                .map_err(|_| anyhow::anyhow!("Swarm placement lock failed"))?;
            match placing.get(&id) {
                Some(placement) if !placement.task.is_finished() => {
                    return Ok(Placement::Pending);
                }
                Some(_) => placing.remove(&id),
                None => None,
            }
        };
        if let Some(finished) = finished {
            // Consume the completed placement. Starting it again here leaves
            // an assignment dispatching forever when each placement pass
            // takes longer than PLACEMENT_WAIT.
            let placed = finished.task.await.context("placement task failed")??;
            if finished.selection == selection {
                return Ok(Placement::Settled(placed));
            }
            // Compute selection changed during setup. Reconcile the saved
            // placement against the current selection before dispatching.
        }
        let allocator = self.allocator.clone();
        let assignment = assignment.clone();
        let requested = selection.clone();
        let mut task = tokio::spawn(async move {
            allocator
                .allocate_with_selection(&assignment, &requested)
                .await
        });
        match tokio::time::timeout(PLACEMENT_WAIT, &mut task).await {
            Ok(result) => Ok(Placement::Settled(
                result.context("placement task failed")??,
            )),
            Err(_) => {
                self.placing
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Swarm placement lock failed"))?
                    .insert(id, PlacementTask { selection, task });
                Ok(Placement::Pending)
            }
        }
    }

    /// A guest setup problem that currently prevents this assignment from
    /// being placed. Transient placement failures are not reported.
    pub(crate) fn placement_setup_failure(&self, id: &str) -> Result<Option<SetupError>> {
        self.allocator.setup_failure(id)
    }

    pub(crate) async fn release_session(&self, id: &str) -> Result<()> {
        self.allocator.release(id).await
    }

    pub(crate) fn operator_session_prompt(&self, session_id: &str) -> Result<Option<String>> {
        self.store.operator_session_prompt(session_id)
    }

    pub fn new(
        db: HostDatabase,
        journal: Journal,
        flows: Registry,
        hosts: Arc<dyn allocation::Hosts>,
    ) -> Result<Self> {
        crate::time_limit::migrate(&db)?;
        crate::swarm_limit::migrate(&db)?;
        Ok(Self {
            store: Store::open(db.clone(), flows)?,
            allocator: allocation::Allocator::new(db.clone(), journal.clone(), hosts)?,
            db,
            journal,
            dispatch: Arc::new(Mutex::new(())),
            scheduler: Arc::new(tokio::sync::Mutex::new(())),
            local: Arc::new(std::sync::OnceLock::new()),
            placing: Arc::default(),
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
        if self.store.get(&root.lease.assignment_id).is_err() {
            ensure!(
                !crate::time_limit::get(&self.db, &root.session_id)?
                    .is_some_and(|limit| limit.soft(crate::time_limit::now_ms())),
                "Session time limit reached; no new Swarm run can start"
            );
        }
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
        let guidance = if root.role == "task-worker" {
            beale_swarm::TASK_WORKER_GUIDANCE
        } else {
            beale_swarm::GUIDANCE
        };
        let guidance = if root.role == "task-worker" {
            guidance.to_owned()
        } else {
            format!(
                "{guidance} This session permits up to {} concurrent Swarm agents, including the lead. When independent, authorized work is ready, create and queue durable tasks toward that capacity in small batches, inspect status, and avoid duplicate or speculative work. The harness admits queued agents gradually. This maximum can change during the session.",
                crate::swarm_limit::get(&self.db, &root.session_id)?,
            )
        };
        root.features.push(FeatureBinding {
            id: beale_swarm::FEATURE_ID.into(),
            guidance,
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
                allow_subdelegation: true,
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

    /// Explicit operator settlement after Stop when every unfinished guest
    /// lease has expired. Old runners are fenced and their outcomes remain
    /// interrupted; this does not prove their host processes have exited.
    pub(crate) fn settle_stopped_turn(&self, turn_id: &str) -> Result<Option<usize>> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let settled = self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let recovery: Option<(bool, bool, Option<String>)> = tx
                .query_row(
                    "SELECT stopped,done,session_key FROM session_recovery WHERE id=?1",
                    [turn_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((true, false, Some(session_id))) = recovery else {
                return Ok(None);
            };
            let mut query =
                tx.prepare("SELECT document FROM swarm_runs WHERE id GLOB ?1 AND finished=0")?;
            let runs = query
                .query_map([format!("{turn_id}.*")], |row| row.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            drop(query);
            let [encoded] = runs.as_slice() else {
                return Ok(None);
            };
            let run: Run = serde_json::from_str(encoded)?;
            if run.session_id != session_id {
                return Ok(None);
            }
            let now = crate::runner::now();
            let mut abandoned = Vec::new();
            for agent in run.agents.iter().filter(|agent| !agent.status.terminal()) {
                if !agent.cancel_requested {
                    return Ok(None);
                }
                match Journal::unfinished_on(&tx, &agent.assignment_id, now)? {
                    Some(true) => {
                        let (runner, document): (String, String) = tx.query_row(
                            "SELECT runner_id,document FROM runner_assignments WHERE id=?1",
                            [&agent.assignment_id],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        )?;
                        let assignment: Assignment = serde_json::from_str(&document)?;
                        if runner == crate::runner::HOST_RUNNER
                            || assignment.lease_expires_at_ms > now
                        {
                            return Ok(None);
                        }
                        abandoned.push(&agent.assignment_id);
                    }
                    Some(false) => return Ok(None),
                    None => {
                        let completed: Option<bool> = tx
                            .query_row(
                                "SELECT completed FROM runner_assignments WHERE id=?1",
                                [&agent.assignment_id],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if completed != Some(true) {
                            return Ok(None);
                        }
                    }
                }
            }
            for id in &abandoned {
                Journal::abandon_on(
                    &tx,
                    id,
                    now,
                    "The operator closed a stopped turn with unconfirmed guest execution.",
                )?;
            }
            tx.commit()?;
            Ok(Some((abandoned.len(), run)))
        })?;
        let Some((count, run)) = settled else {
            return Ok(None);
        };
        for agent in run.agents.iter().filter(|agent| !agent.status.terminal()) {
            let observed = self
                .journal
                .observation(&agent.assignment_id, crate::runner::now())?
                .context("settled guest assignment is unavailable")?;
            ensure!(observed.completed, "settled guest assignment is unfinished");
            let Phase::Done { answer, ending, .. } = observed.assignment.checkpoint.state.phase
            else {
                anyhow::bail!("settled guest assignment lacks a final checkpoint");
            };
            self.store.observe(
                &run.id,
                &agent.id,
                Some(Outcome {
                    ending,
                    answer: bounded(answer),
                }),
                false,
            )?;
        }
        for _ in 0..=run.agents.len() {
            if self.store.get(&run.id)?.finished() {
                return Ok(Some(count));
            }
            ensure!(
                self.store.plan(&run.id)?.is_empty(),
                "stopped run still needs external reconciliation"
            );
        }
        anyhow::bail!("stopped run did not settle")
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
        ensure!(
            !crate::time_limit::get(&self.db, &run.session_id)?
                .is_some_and(|limit| limit.soft(crate::time_limit::now_ms())),
            "Session time limit reached; no new task can be queued"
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
        if matches!(
            name,
            beale_swarm::TASK_CREATE | beale_swarm::TASK_QUEUE | beale_swarm::DELEGATE
        ) {
            ensure!(
                !crate::time_limit::get(&self.db, &run.session_id)?
                    .is_some_and(|limit| limit.soft(crate::time_limit::now_ms())),
                "Session time limit reached; finish current work"
            );
        }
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
                Ok(json!({
                    "agents":page,
                    "truncated":truncated,
                    "max_concurrent_agents":crate::swarm_limit::get(&self.db, &run.session_id)?,
                    "guidance":"Query a descendant directly to inspect its subtree. Queue independent planned work when useful; the harness admits agents gradually up to the session maximum."
                }))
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
        // One run, peer or task must not stop reconciliation and dispatch for
        // the rest of the host. Every step records its first failure and the
        // pass continues with the remaining work.
        let mut failure = None;
        let mut note = |result: Result<()>| {
            if let Err(error) = result
                && failure.is_none()
            {
                failure = Some(error);
            }
        };
        let mut pending = Vec::new();
        for id in self.store.active()? {
            match self.planned(&id).await {
                Ok(effects) => pending.extend(effects),
                Err(error) => note(Err(error)),
            }
        }
        // Free known completed capacity before considering this pass's ready
        // work. Uncertain reservations retain ownership regardless of priority.
        note(self.allocator.reap().await);
        match self.store.pending_assessor_feedback() {
            Ok(feedback) => {
                for feedback in feedback {
                    note(self.continue_assessed_worker(&feedback));
                }
            }
            Err(error) => note(Err(error)),
        }
        note(self.schedule_assessors());
        let mut manual = std::collections::BTreeMap::new();
        match self.store.pending_manual_tasks(crate::runner::now()) {
            Ok(jobs) => {
                for job in jobs {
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
            }
            Err(error) => note(Err(error)),
        }
        pending.sort_by(|a, b| a.0.cmp(&b.0));
        let mut occupied = BTreeMap::<String, u32>::new();
        let mut admitted = BTreeMap::<String, u32>::new();
        let placing = self
            .placing
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm placement lock failed"))?
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        for run_id in self.store.active()? {
            let run = self.store.get(&run_id)?;
            for agent in run.agents.iter().filter(|agent| !agent.status.terminal()) {
                let executing =
                    matches!(agent.status, AgentStatus::Running | AgentStatus::Uncertain)
                        || placing.contains(&agent.assignment_id)
                        || self.allocator.reserved(&agent.assignment_id)?
                        || self
                            .journal
                            .observation(&agent.assignment_id, crate::runner::now())?
                            .is_some();
                if executing {
                    *occupied.entry(run.session_id.clone()).or_default() += 1;
                }
            }
        }
        for (_, id, effect) in pending {
            if let Some(Directive::Dispatch(agent_id)) = &effect {
                let run = self.store.get(&id)?;
                let agent = run.agent(agent_id).context("missing dispatch agent")?;
                let already_occupied =
                    matches!(agent.status, AgentStatus::Running | AgentStatus::Uncertain)
                        || placing.contains(&agent.assignment_id)
                        || self.allocator.reserved(&agent.assignment_id)?
                        || self
                            .journal
                            .observation(&agent.assignment_id, crate::runner::now())?
                            .is_some();
                if !already_occupied {
                    let limit = crate::swarm_limit::get(&self.db, &run.session_id)?;
                    let used = occupied.entry(run.session_id.clone()).or_default();
                    let newly_admitted = admitted.entry(run.session_id.clone()).or_default();
                    if *used >= limit || *newly_admitted >= NEW_ADMISSIONS_PER_SESSION_TICK {
                        continue;
                    }
                    *used += 1;
                    *newly_admitted += 1;
                }
            }
            let result = if let Some(effect) = effect {
                self.apply(&id, effect).await
            } else if let Some(job) = manual.get(&id) {
                self.apply_manual(job, context).await
            } else {
                Ok(())
            };
            note(result);
        }
        // Release acknowledgements can be lost after a run finishes. Reconcile
        // those intents independently of the active-run list on every tick.
        note(self.allocator.reap().await);
        failure.map_or(Ok(()), Err)
    }
    /// Reconciles one run and returns its directives with their dispatch order.
    async fn planned(&self, id: &str) -> Result<Vec<PendingEffect>> {
        let effects = self.prepare(id).await?;
        let run = self.store.get(id)?;
        let mut pending = Vec::with_capacity(effects.len());
        for effect in effects {
            let key = match &effect {
                Directive::Dispatch(agent_id) => {
                    let agent = run.agent(agent_id).context("missing dispatch agent")?;
                    let (priority, queued, id) =
                        self.store.dispatch_priority(&agent.assignment_id)?;
                    (1, priority, queued, id)
                }
                _ => (0, swarm::tasks::Priority::Normal, 0, id.to_owned()),
            };
            pending.push((key, id.to_owned(), Some(effect)));
        }
        Ok(pending)
    }
    fn continue_assessed_worker(
        &self,
        feedback: &beale_swarm::store::AssessorFeedback,
    ) -> Result<()> {
        let run = self.store.get(&feedback.run_id)?;
        if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
            || self.db.session_archived(&run.session_id)?
        {
            return Ok(());
        }
        if self.store.fail_exhausted_assessment(feedback)? {
            return Ok(());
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
        Ok(())
    }
    fn schedule_assessors(&self) -> Result<()> {
        let mut enabled_workspaces = Vec::new();
        for workspace in self.db.workspaces()? {
            if crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &workspace.id)? {
                enabled_workspaces.push(workspace.id);
            }
        }
        self.store.schedule_task_assessors(&enabled_workspaces)?;
        Ok(())
    }
    async fn prepare(&self, id: &str) -> Result<Vec<Directive>> {
        let run = self.store.get(id)?;
        let limit = crate::time_limit::get(&self.db, &run.session_id)?;
        if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?
            || self.db.session_archived(&run.session_id)?
            || limit.is_some_and(|limit| limit.hard(crate::time_limit::now_ms()))
        {
            self.store
                .cancel(id, &run.root_agent_id, &run.root_agent_id)?;
        }
        if limit.is_some_and(|limit| limit.soft(crate::time_limit::now_ms())) {
            for agent in &run.agents {
                if agent.role != "task-assessor"
                    && matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                    && !agent.cancel_requested
                {
                    self.store.cancel(id, &run.root_agent_id, &agent.id)?;
                }
            }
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
            if let Some(local) = self.local.get() {
                local.start(&agent.assignment_id)?;
            }
            if let Some(mut observation) = self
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
                if observation.uncertain
                    && !observation.completed
                    && !agent.cancel_requested
                    && observation.assignment.runner_id != crate::runner::HOST_RUNNER
                {
                    match self.allocator.recover_stopped(&agent.assignment_id).await {
                        Ok(true) => {
                            observation = self
                                .journal
                                .observation(&agent.assignment_id, crate::runner::now())?
                                .context("recovered guest assignment missing")?;
                        }
                        Ok(false) => {}
                        Err(error) => {
                            beale_host_log::error!(
                                "Stopped guest recovery deferred for assignment {}: {error:#}",
                                agent.assignment_id
                            );
                        }
                    }
                }
                if !observation.completed
                    && let Err(error) = self.allocator.dispatched(&agent.assignment_id).await
                {
                    // The acknowledgement only settles pending-memory
                    // accounting on the owner and is retried on the next pass.
                    // An unreachable owner must not block lineage
                    // reconciliation, Stop or completion for this run.
                    beale_host_log::error!("Swarm dispatch acknowledgement deferred: {error:#}");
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
                if agent.role != "task-assessor"
                    && crate::time_limit::get(&self.db, &run.session_id)?
                        .is_some_and(|limit| limit.soft(crate::time_limit::now_ms()))
                {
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
                let prior = self
                    .journal
                    .observation(&agent.assignment_id, crate::runner::now())?;
                if let Some(prior) = &prior {
                    assignment.tools = prior.assignment.tools.clone();
                    assignment.required_capabilities =
                        prior.assignment.required_capabilities.clone();
                    assignment.instructions = prior.assignment.instructions.clone();
                }
                if prior.is_none() && self.allocator.deferred(&agent.assignment_id)? {
                    return Ok(());
                }
                let placement = if let Some(prior) = &prior {
                    Ok(Placement::Settled(Some(prior.assignment.runner_id.clone())))
                } else {
                    let selection = if agent.parent_id.is_none() && agent.role == "main" {
                        beale_contracts::compute::Selection {
                            agent: self.db.session_compute(&run.session_id)?.lead,
                            ..Default::default()
                        }
                    } else {
                        self.allocator.selection(&assignment)?
                    };
                    self.place(&assignment, selection).await
                };
                let runner = match placement {
                    Ok(Placement::Pending) => return Ok(()),
                    Ok(Placement::Settled(Some(runner))) => {
                        self.allocator.recovered(&agent.assignment_id)?;
                        runner
                    }
                    Ok(Placement::Settled(None)) => {
                        self.allocator.recovered(&agent.assignment_id)?;
                        if !self.allocator.reserved(&agent.assignment_id)? {
                            self.store.queue(id, &agent_id)?;
                        }
                        return Ok(());
                    }
                    Err(error) => {
                        if matches!(
                            error.downcast_ref::<SetupError>(),
                            Some(SetupError::Build | SetupError::BuildPythonPackage)
                        ) {
                            // This image revision cannot dispatch any work. A
                            // new Dockerfile has a new image tag and can be
                            // selected for later work without retrying this one.
                            let fresh = self.store.get(id)?;
                            if fresh.agent(&agent_id).is_some_and(|a| a.cancel_requested) {
                                self.store.not_dispatched(id, &agent_id)?;
                            } else {
                                self.store.observe(
                                    id,
                                    &agent_id,
                                    Some(Outcome {
                                        ending: Ending::Interrupted,
                                        answer: error.to_string(),
                                    }),
                                    false,
                                )?;
                            }
                            self.allocator.recovered(&agent.assignment_id)?;
                            self.allocator.release(&agent.assignment_id).await?;
                            return Ok(());
                        }
                        self.allocator.failed(&agent.assignment_id, &error)?;
                        return Err(error);
                    }
                };
                assignment.runner_id = runner;
                assignment.lease_expires_at_ms = crate::runner::now() + 300_000;
                let local = assignment.runner_id == crate::runner::HOST_RUNNER;
                if local {
                    ensure!(self.local.get().is_some(), "host executor is unavailable");
                    if prior.is_none() {
                        crate::runner::local::prepare(&mut assignment)?;
                    }
                } else if prior.is_none() {
                    let guest = self
                        .journal
                        .descriptor(&assignment.runner_id)?
                        .context("allocated guest has not enrolled")?;
                    crate::runner_contract::retarget_shell(
                        &mut assignment.tools,
                        guest.os,
                        &guest.capabilities,
                    )
                    .map_err(anyhow::Error::msg)?;
                }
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
                if local {
                    self.local
                        .get()
                        .context("host executor unavailable")?
                        .start(&agent.assignment_id)?;
                } else {
                    self.allocator.dispatched(&agent.assignment_id).await?;
                }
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
