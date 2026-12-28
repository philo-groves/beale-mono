//! Swarm's host adapter. Hive provides infrastructure; this service owns agent
//! lineage, allocation, guest startup, durable dispatch and control.
pub mod allocation;
mod artifacts;
mod coordinator;
mod coverage;
mod execution;
pub(crate) mod goal;
pub use goal::recover_joining_lead;
pub(crate) mod execution_http;
mod holds;
pub(crate) use holds::HoldCursor;
pub(crate) mod host;
mod launch;
mod memory;
mod research_progress;
mod sleep_state;
mod status;
pub(crate) use sleep_state::SleepStateError;
mod tool_receipts;
use crate::runner::{Journal, Profile};
use anyhow::{Context, Result, ensure};
use beale_contracts::{
    agent_state::{Ending, LoopState, Phase},
    runner::*,
    swarm::{self, Agent, AgentStatus, DelegateCall, FlowId, Outcome, Run},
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
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// A directive with its global dispatch order.
type PendingEffect = ((u8, String), String, Directive);
/// Admit a small number per pass so a newly raised ceiling does not create a
/// simultaneous provider or guest startup burst.
const NEW_ADMISSIONS_PER_SESSION_TICK: u32 = 2;

#[derive(Debug)]
pub(crate) struct CoordinatorUnavailable;
impl std::fmt::Display for CoordinatorUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Coordinator recovery is unavailable: the work may be stopped, have unresolved effects or review holds, use unsupported execution, or have exhausted its recovery budget. Inspect current status and saved results; do not restart cancelled branches or bypass holds.")
    }
}
impl std::error::Error for CoordinatorUnavailable {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetupError {
    Endpoint,
    Manager,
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
            Self::Manager => "selected guest compute manager is not responding",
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
    hold_generation: Arc<std::sync::atomic::AtomicU64>,
    scheduler: Arc<tokio::sync::Mutex<()>>,
    allocator: allocation::Allocator,
    local: Arc<std::sync::OnceLock<crate::runner::local::Executor>>,
    /// Placements whose guest setup outlasted one scheduler pass.
    placing: Arc<Mutex<BTreeMap<String, PlacementTask>>>,
    /// Lost-runner probes must not block dispatch for other sessions.
    recovering: Arc<Mutex<BTreeMap<String, tokio::task::JoinHandle<Result<bool>>>>>,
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

    pub(crate) fn steer_turn(
        &self,
        turn_id: &str,
        request: &swarm::SteeringRequest,
    ) -> Result<u64> {
        ensure!(
            swarm::identifier(&request.id)
                && swarm::text(&request.message, swarm::MAX_STEERING_BYTES),
            "invalid session steering message"
        );
        let prefix = format!("{turn_id}.");
        let run_id = self
            .schedulable_runs()?
            .into_iter()
            .find(|id| id == turn_id || id.starts_with(&prefix))
            .context("active Swarm turn is unavailable")?;
        let run = self.store.get(&run_id)?;
        ensure!(
            run.flow == FlowId::orchestrated(),
            "session does not have an orchestrator"
        );
        let main = run
            .agent(&run.root_agent_id)
            .context("main agent missing")?;
        let target = if main.status.terminal() {
            run.agents
                .iter()
                .find(|agent| agent.role == "orchestrator" && !agent.status.terminal())
                .context("session orchestrator is unavailable")?
                .id
                .as_str()
        } else {
            &run.root_agent_id
        };
        self.store
            .steer(&run_id, "operator", target, &request.id, &request.message)
    }
    pub(crate) fn steering_for(&self, assignment: &Assignment) -> Result<Vec<swarm::SteeringNote>> {
        let (run_id, agent_id) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&run_id)?;
        ensure!(
            run.session_id == assignment.session_id && agent_id == assignment.agent_id,
            "Swarm steering ownership mismatch"
        );
        self.store.steering(&run_id, &agent_id)
    }

    fn guest_placement(&self, assignment: &Assignment) -> Result<(allocation::Candidate, String)> {
        ensure!(
            assignment.runner_id != crate::runner::HOST_RUNNER,
            "assignment is Local Only"
        );
        let (candidate, runtime_id): (String, String) = self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT candidate,runtime_id FROM swarm_compute_placements WHERE assignment_id=?1 AND released=0 AND runtime_id IS NOT NULL",
                [&assignment.lease.assignment_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })?;
        let candidate: allocation::Candidate = serde_json::from_str(&candidate)?;
        ensure!(
            swarm::identifier(&candidate.host) && swarm::identifier(&runtime_id),
            "invalid Shout resource"
        );
        Ok((candidate, runtime_id))
    }

    fn resource_area(&self, assignment: &Assignment) -> Result<String> {
        if assignment.runner_id == crate::runner::HOST_RUNNER {
            return Ok("local-only".into());
        }
        let (candidate, runtime_id) = self.guest_placement(assignment)?;
        Ok(format!(
            "{}:{}:{runtime_id}",
            candidate.host,
            candidate.resource.key()
        ))
    }

    fn authorize_shout(&self, assignment: &Assignment) -> Result<()> {
        let (run_id, agent_id) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&run_id)?;
        let member = run
            .agent(&agent_id)
            .context("Shout author is outside Swarm")?;
        ensure!(
            run.workspace_id == assignment.workspace_id
                && run.session_id == assignment.session_id
                && agent_id == assignment.agent_id
                && !member.status.terminal()
                && !member.cancel_requested,
            "Swarm Shout ownership mismatch"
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
        Ok(())
    }

    pub(crate) async fn recent_shouts_for(
        &self,
        assignment: &Assignment,
    ) -> Result<Vec<swarm::BoardMessage>> {
        self.authorize_shout(assignment)?;
        if assignment.runner_id == crate::runner::HOST_RUNNER {
            return self.store.recent_shouts("local-only", &assignment.agent_id);
        }
        let (candidate, _) = self.guest_placement(assignment)?;
        match self
            .allocator
            .hosts
            .call(
                &candidate.host,
                beale_contracts::swarm_compute::Request::ShoutRead {
                    priority: None,
                    assignment_id: self
                        .allocator
                        .reservation_id(&assignment.lease.assignment_id)?,
                    after_sequence: 0,
                    limit: 20,
                },
            )
            .await?
        {
            beale_contracts::swarm_compute::Response::Shouts { page } => Ok(page.messages),
            _ => anyhow::bail!("unexpected Shout response"),
        }
    }

    pub(crate) async fn shout_post(
        &self,
        assignment: &Assignment,
        operation: &str,
        call: swarm::ChannelPost,
    ) -> Result<Value> {
        ensure!(
            call.channel == swarm::MessageChannel::Shout
                && call.recipient_agent_id.is_none()
                && call.reply_to_sequence.is_none(),
            "invalid Shout request"
        );
        self.authorize_shout(assignment)?;
        if assignment.runner_id == crate::runner::HOST_RUNNER {
            return self.tool(
                assignment,
                operation,
                beale_swarm::BOARD_POST,
                serde_json::to_value(call)?,
            );
        }
        let (candidate, _) = self.guest_placement(assignment)?;
        let response = self
            .allocator
            .hosts
            .call(
                &candidate.host,
                beale_contracts::swarm_compute::Request::ShoutPost {
                    priority: call.priority,
                    assignment_id: self
                        .allocator
                        .reservation_id(&assignment.lease.assignment_id)?,
                    operation_id: operation.to_owned(),
                    agent_id: assignment.agent_id.clone(),
                    role: assignment.role.clone(),
                    message: call.message.clone(),
                },
            )
            .await?;
        let beale_contracts::swarm_compute::Response::ShoutPosted { message } = response else {
            anyhow::bail!("unexpected Shout response");
        };
        let (run_id, agent_id) = self.store.owner(&assignment.lease.assignment_id)?;
        self.store.board_post_channel(
            &run_id,
            &agent_id,
            operation,
            swarm::MessageChannel::Shout,
            Some(&self.resource_area(assignment)?),
            &call.post(),
        )?;
        Ok(serde_json::to_value(message)?)
    }

    pub(crate) async fn shout_read(
        &self,
        assignment: &Assignment,
        call: swarm::ChannelRead,
    ) -> Result<Value> {
        ensure!(
            call.channel == swarm::MessageChannel::Shout,
            "invalid Shout read"
        );
        self.authorize_shout(assignment)?;
        if assignment.runner_id == crate::runner::HOST_RUNNER {
            return self.tool(
                assignment,
                "shout-read",
                beale_swarm::BOARD_READ,
                serde_json::to_value(call)?,
            );
        }
        let (candidate, _) = self.guest_placement(assignment)?;
        let response = self
            .allocator
            .hosts
            .call(
                &candidate.host,
                beale_contracts::swarm_compute::Request::ShoutRead {
                    priority: None,
                    assignment_id: self
                        .allocator
                        .reservation_id(&assignment.lease.assignment_id)?,
                    after_sequence: call.after_sequence,
                    limit: call.limit,
                },
            )
            .await?;
        let beale_contracts::swarm_compute::Response::Shouts { page } = response else {
            anyhow::bail!("unexpected Shout response");
        };
        Ok(serde_json::to_value(page)?)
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
    async fn recover_guest(&self, id: &str) -> Result<Option<bool>> {
        let finished = {
            let mut recovering = self
                .recovering
                .lock()
                .map_err(|_| anyhow::anyhow!("Swarm recovery lock failed"))?;
            match recovering.get(id) {
                Some(task) if !task.is_finished() => return Ok(None),
                Some(_) => recovering.remove(id),
                None => None,
            }
        };
        if let Some(finished) = finished {
            return Ok(Some(finished.await.context("guest recovery task failed")??));
        }
        let allocator = self.allocator.clone();
        let assignment_id = id.to_owned();
        let mut task = tokio::spawn(async move {
            allocator
                .recover_stopped(&assignment_id)
                .await
                .map(Option::unwrap_or_default)
        });
        match tokio::time::timeout(std::time::Duration::from_millis(10), &mut task).await {
            Ok(result) => Ok(Some(result.context("guest recovery task failed")??)),
            Err(_) => {
                self.recovering
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Swarm recovery lock failed"))?
                    .insert(id.to_owned(), task);
                Ok(None)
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

    pub fn new(
        db: HostDatabase,
        journal: Journal,
        flows: Registry,
        hosts: Arc<dyn allocation::Hosts>,
    ) -> Result<Self> {
        crate::recovery::migrate(&db)?;
        crate::time_limit::migrate(&db)?;
        crate::swarm_limit::migrate(&db)?;
        goal::migrate(&db)?;
        coordinator::migrate(&db)?;
        Ok(Self {
            store: Store::open(db.clone(), flows)?,
            allocator: allocation::Allocator::new(db.clone(), journal.clone(), hosts)?,
            db,
            journal,
            dispatch: Arc::new(Mutex::new(())),
            hold_generation: Arc::default(),
            scheduler: Arc::new(tokio::sync::Mutex::new(())),
            local: Arc::new(std::sync::OnceLock::new()),
            placing: Arc::default(),
            recovering: Arc::default(),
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
        let oai948 = self.db.session_compute(&root.session_id)?.is_oai948();
        let mut definitions = beale_swarm::definitions();
        if oai948 {
            definitions.push(beale_contracts::coverage::definition());
        }
        for definition in definitions {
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
        let mut guidance = format!(
            "{} This session has {}. Delegate independent, authorized work in small batches and avoid duplicate or speculative assignments. The harness admits queued agents gradually. This maximum can change during the session.",
            beale_swarm::GUIDANCE,
            crate::swarm_limit::description(crate::swarm_limit::get(&self.db, &root.session_id)?),
        );
        if oai948 {
            guidance = format!(
                "{} Use Swarm status and messaging for coordination, and artifact tools to retain evidence. The host schedules scouts within the session capacity.",
                crate::coverage::GUIDANCE
            );
        }
        root.features.push(FeatureBinding {
            id: beale_swarm::FEATURE_ID.into(),
            guidance,
            subagents: true,
        });
        let orchestrated = flow == FlowId::orchestrated();
        let coordinator = orchestrated.then(|| Agent {
            id: stable_orchestrator_id(&root.session_id),
            assignment_id: stable_orchestrator_assignment(&root.lease.assignment_id),
            parent_id: Some(root.agent_id.clone()),
            role: "orchestrator".into(),
            task: bounded_task(format!(
                "Plan bounded worker assignments and coordinate their results. The main agent handles user communication and synthesis. User request:\n{}",
                task
            )),
            purpose: root.purpose,
            allow_subdelegation: true,
            status: AgentStatus::Queued,
            cancel_requested: false,
            outcome: None,
        });
        let mut run = Run {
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
                task: bounded_task(task),
                purpose: root.purpose,
                allow_subdelegation: !orchestrated,
                status: AgentStatus::Queued,
                cancel_requested: false,
                outcome: None,
            }],
        };
        if let Some(coordinator) = coordinator {
            run.agents.push(coordinator);
        }
        self.store.start(
            run,
            &serde_json::to_value(Template {
                root,
                profile,
                continuations: BTreeMap::new(),
            })?,
        )
    }
    pub fn get(&self, id: &str) -> Result<Run> {
        self.store.get(id)
    }

    pub(crate) fn answer_continuation(&self, assignment: &Assignment) -> Result<Option<String>> {
        if self.db.session_compute(&assignment.session_id)?.is_oai948() {
            return self.coverage_continuation(assignment);
        }
        if assignment.role == "main" {
            return goal::continuation(self, assignment);
        }
        if assignment.role != "orchestrator" {
            return Ok(None);
        }
        let (id, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&id)?;
        let template: Template = serde_json::from_value(self.store.host_config(&id)?)?;
        if run.flow != FlowId::orchestrated()
            || !template.root.features.iter().any(|feature| {
                feature.id == beale_goals::FEATURE_ID && !feature.guidance.is_empty()
            })
            || run.agent(&agent).is_none_or(|agent| agent.cancel_requested)
            || run
                .agent(&run.root_agent_id)
                .is_none_or(|root| root.cancel_requested || root.status.terminal())
            || crate::time_limit::get(&self.db, &run.session_id)?
                .is_some_and(|limit| limit.soft(crate::time_limit::now_ms()))
        {
            return Ok(None);
        }
        if self
            .journal
            .observation(&template.root.lease.assignment_id, crate::runner::now())?
            .is_none_or(|root| root.completed)
        {
            return Ok(None);
        }
        Ok(Some("The overall Goal Mode turn is still active. Your batch report has been retained as progress. Inspect current evidence and steering, choose a useful next step, and continue coordinating bounded work toward the objective. Completed workers and routine progress reports do not establish goal completion or require draining independent work. If concurrency is below the user's requested breadth, report the concrete reason and the next action or condition for widening to the lead; distinguish active workers from queued work and cumulative completions. Do not invent resource or provider constraints. If progress needs user input, ask through request_user_input so only you wait. The main agent owns final goal status; explicit final wrap-up, stop, and time-limit instructions take precedence.".into()))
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
        // Hold this through the journal transaction so a host assignment
        // cannot start between the idle check and its recovery fence.
        let local_running = self
            .local
            .get()
            .map(|executor| executor.running_guard())
            .transpose()?;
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
            let mut undispatched = Vec::new();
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
                        if assignment.lease_expires_at_ms > now
                            || (runner == crate::runner::HOST_RUNNER
                                && local_running
                                    .as_ref()
                                    .is_none_or(|running| running.contains(&agent.assignment_id)))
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
                        match completed {
                            Some(true) => {}
                            None if agent.status == AgentStatus::Joining
                                && agent
                                    .outcome
                                    .as_ref()
                                    .is_some_and(|outcome| outcome.ending == Ending::Stopped) =>
                            {
                                // Stop settled this dispatch before an assignment existed.
                                // There is no runner to fence or observe.
                                undispatched.push(agent.id.clone());
                            }
                            _ => return Ok(None),
                        }
                    }
                }
            }
            for id in &abandoned {
                Journal::abandon_on(
                    &tx,
                    id,
                    now,
                    "The operator closed a stopped turn with unconfirmed execution.",
                )?;
            }
            tx.commit()?;
            Ok(Some((abandoned.len(), run, undispatched)))
        })?;
        drop(local_running);
        let Some((count, run, undispatched)) = settled else {
            return Ok(None);
        };
        for agent in run
            .agents
            .iter()
            .filter(|agent| !agent.status.terminal() && !undispatched.contains(&agent.id))
        {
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
    /// Read-only operator inspection; the HTTP handler verifies session ownership.
    pub(crate) fn board_session_page(
        &self,
        request: &swarm::board::Request,
    ) -> Result<swarm::board::Response> {
        self.store.board_session_page(request)
    }

    pub(crate) async fn sleep_message_cursors(
        &self,
        assignment: &Assignment,
    ) -> Result<(u64, Option<u64>)> {
        self.validate_sleep(assignment)?;
        let shouts = if assignment.runner_id == crate::runner::HOST_RUNNER {
            None
        } else {
            Some(
                self.recent_shouts_for(assignment)
                    .await?
                    .iter()
                    .map(|message| message.sequence)
                    .max()
                    .unwrap_or(0),
            )
        };
        Ok((self.store.board_cursor()?, shouts))
    }

    pub(crate) fn urgent_sleep_messages(
        &self,
        assignment: &Assignment,
        after_sequence: u64,
    ) -> Result<Vec<swarm::sleep::MessageDelivery>> {
        self.validate_sleep(assignment)?;
        let (run, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let resource = (assignment.runner_id == crate::runner::HOST_RUNNER).then_some("local-only");
        self.store
            .urgent_after(&run, &agent, resource, after_sequence)
    }

    pub(crate) async fn urgent_sleep_shouts(
        &self,
        assignment: &Assignment,
        after_sequence: u64,
    ) -> Result<Vec<swarm::sleep::MessageDelivery>> {
        self.validate_sleep(assignment)?;
        let (candidate, _) = self.guest_placement(assignment)?;
        let response = self
            .allocator
            .hosts
            .call(
                &candidate.host,
                beale_contracts::swarm_compute::Request::ShoutRead {
                    priority: Some(swarm::MessagePriority::Urgent),
                    assignment_id: self
                        .allocator
                        .reservation_id(&assignment.lease.assignment_id)?,
                    after_sequence,
                    limit: 20,
                },
            )
            .await?;
        let beale_contracts::swarm_compute::Response::Shouts { page } = response else {
            anyhow::bail!("unexpected urgent Shout response");
        };
        Ok(page
            .messages
            .into_iter()
            .filter(|note| note.from_agent_id != assignment.agent_id)
            .map(|note| swarm::sleep::MessageDelivery {
                channel: swarm::MessageChannel::Shout,
                note,
            })
            .collect())
    }

    /// Read-only operator inspection; the HTTP handler verifies session ownership.
    pub(crate) fn activity_session_page(
        &self,
        request: &swarm::activity::Request,
    ) -> Result<swarm::activity::Response> {
        self.store.activity_session_page(request)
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
        self.check_hold_action(assignment, name, &arguments)?;
        if self.db.session_compute(&run.session_id)?.is_oai948() {
            ensure!(
                name != beale_swarm::DELEGATE,
                "OAI 948 workers are scheduled by the host"
            );
            if name == beale_contracts::coverage::TOOL {
                ensure!(
                    !run.agent(&agent)
                        .is_none_or(|a| a.cancel_requested || a.status.terminal()),
                    "Coverage assignment stopped"
                );
                let command = serde_json::from_value(arguments)?;
                if matches!(command, beale_contracts::coverage::Command::Claim {}) {
                    ensure!(
                        !crate::time_limit::get(&self.db, &run.session_id)?
                            .is_some_and(|limit| limit.soft(crate::time_limit::now_ms())),
                        "Session time limit reached"
                    );
                }
                return crate::coverage::command(&self.db, assignment, operation, command);
            }
        }
        if name == beale_swarm::DELEGATE {
            ensure!(
                !crate::time_limit::get(&self.db, &run.session_id)?
                    .is_some_and(|limit| limit.soft(crate::time_limit::now_ms())),
                "Session time limit reached; finish current work"
            );
        }
        if run.flow == FlowId::orchestrated() && name == beale_swarm::DELEGATE {
            ensure!(
                run.agent(&agent)
                    .is_some_and(|member| member.role == "orchestrator"),
                "only the session orchestrator can admit workers"
            );
            ensure!(
                crate::swarm_limit::get(&self.db, &run.session_id)? != 1,
                "the session has one Swarm slot; the orchestrator must work directly or the operator must raise the limit"
            );
        }
        match name {
            swarm::holds::TOOL => self.hold_action(
                assignment,
                operation,
                beale_contracts::tool_error::arguments(arguments)?,
            ),
            beale_swarm::DELEGATE => {
                let call: DelegateCall = serde_json::from_value(arguments)?;
                let parent_id = call
                    .parent_agent_id
                    .clone()
                    .unwrap_or_else(|| agent.clone());
                let request = call.request();
                Ok(serde_json::to_value(self.store.delegate_for(
                    &id, &agent, &parent_id, operation, &request,
                )?)?)
            }
            beale_swarm::STEER => {
                let request: swarm::SteerAgent = serde_json::from_value(arguments)?;
                ensure!(
                    run.flow == FlowId::orchestrated()
                        && agent == run.root_agent_id
                        && run
                            .agent(&request.agent_id)
                            .is_some_and(|target| target.role == "orchestrator"),
                    "only the main agent can steer the session orchestrator"
                );
                if run
                    .agent(&request.agent_id)
                    .is_some_and(|target| target.status.terminal())
                {
                    self.recover_coordinator(&id)?;
                    if self
                        .store
                        .get(&id)?
                        .agent(&request.agent_id)
                        .is_none_or(|target| target.status.terminal())
                    {
                        return Err(CoordinatorUnavailable.into());
                    }
                }
                let sequence = self.store.steer(
                    &id,
                    &agent,
                    &request.agent_id,
                    operation,
                    &request.message,
                )?;
                Ok(json!({"sequence":sequence,"delivered":true}))
            }
            beale_swarm::BOARD_POST => {
                let call: swarm::ChannelPost = serde_json::from_value(arguments)?;
                let channel = call.channel;
                ensure!(
                    channel != swarm::MessageChannel::Shout
                        || assignment.runner_id == crate::runner::HOST_RUNNER,
                    "guest Shouts require resource-owner routing"
                );
                let post = call.post();
                let resource = (channel == swarm::MessageChannel::Shout)
                    .then(|| self.resource_area(assignment))
                    .transpose()?;
                Ok(serde_json::to_value(self.store.board_post_channel(
                    &id,
                    &agent,
                    operation,
                    channel,
                    resource.as_deref(),
                    &post,
                )?)?)
            }
            beale_swarm::BOARD_READ => {
                let call: swarm::ChannelRead = serde_json::from_value(arguments)?;
                let channel = call.channel;
                ensure!(
                    channel != swarm::MessageChannel::Shout
                        || assignment.runner_id == crate::runner::HOST_RUNNER,
                    "guest Shouts require resource-owner routing"
                );
                let read = call.read();
                let resource = (channel == swarm::MessageChannel::Shout)
                    .then(|| self.resource_area(assignment))
                    .transpose()?;
                Ok(serde_json::to_value(self.store.board_read_channel(
                    &id,
                    &agent,
                    channel,
                    resource.as_deref(),
                    &read,
                )?)?)
            }
            beale_swarm::STATUS => self.status_page(
                &run,
                &agent,
                beale_contracts::tool_error::arguments(arguments)?,
                &beale_tools::Redactor::default(),
            ),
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
        let _guard = self.scheduler.lock().await;
        let active = self.schedulable_runs()?;
        // One run or peer must not stop reconciliation and dispatch for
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
        for id in &active {
            match self.planned(id).await {
                Ok(effects) => pending.extend(effects),
                Err(error) => note(Err(error)),
            }
        }
        // Free known completed capacity before considering this pass's ready
        // work. Uncertain reservations retain ownership regardless of priority.
        note(self.allocator.reap().await);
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
        for run_id in &active {
            let run = self.store.get(run_id)?;
            for agent in run.agents.iter().filter(|agent| !agent.status.terminal()) {
                let executing =
                    matches!(agent.status, AgentStatus::Running | AgentStatus::Uncertain)
                        || placing.contains(&agent.assignment_id)
                        || self.allocator.reserved(&agent.assignment_id)?
                        || self
                            .journal
                            .observation(&agent.assignment_id, crate::runner::now())?
                            .is_some_and(|observation| !observation.completed);
                if executing {
                    *occupied.entry(run.session_id.clone()).or_default() += 1;
                }
            }
        }
        for (_, id, effect) in pending {
            if let Directive::Dispatch(agent_id) = &effect {
                let run = self.store.get(&id)?;
                let agent = run.agent(agent_id).context("missing dispatch agent")?;
                let already_occupied =
                    matches!(agent.status, AgentStatus::Running | AgentStatus::Uncertain)
                        || placing.contains(&agent.assignment_id)
                        || self.allocator.reserved(&agent.assignment_id)?
                        || self
                            .journal
                            .observation(&agent.assignment_id, crate::runner::now())?
                            .is_some_and(|observation| !observation.completed);
                if !already_occupied {
                    let limit = crate::swarm_limit::get(&self.db, &run.session_id)?;
                    let used = occupied.entry(run.session_id.clone()).or_default();
                    let newly_admitted = admitted.entry(run.session_id.clone()).or_default();
                    if (limit != 0 && *used >= limit)
                        || *newly_admitted >= NEW_ADMISSIONS_PER_SESSION_TICK
                    {
                        continue;
                    }
                    *used += 1;
                    *newly_admitted += 1;
                }
            }
            note(self.apply(&id, effect).await);
        }
        // Release acknowledgements can be lost after a run finishes. Reconcile
        // those intents independently of the active-run list on every tick.
        note(self.allocator.reap().await);
        failure.map_or(Ok(()), Err)
    }
    /// A terminal session turn retains unresolved Swarm evidence, but cannot
    /// dispatch or resume workers. Recovery state, not member status, owns the
    /// decision to include a run in live scheduling.
    fn schedulable_runs(&self) -> Result<Vec<String>> {
        self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT s.id FROM swarm_runs AS s
                 LEFT JOIN session_recovery AS r
                   ON r.id = substr(s.id, 1, instr(s.id || '.', '.') - 1)
                 WHERE s.finished = 0 AND COALESCE(r.done, 0) = 0
                 ORDER BY s.id",
            )?;
            Ok(query
                .query_map([], |row| row.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?)
        })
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
                    (1, agent.assignment_id.clone())
                }
                _ => (0, id.to_owned()),
            };
            pending.push((key, id.to_owned(), effect));
        }
        Ok(pending)
    }
    async fn prepare(&self, id: &str) -> Result<Vec<Directive>> {
        self.recover_coordinator(id)?;
        goal::recover_with_store(&self.db, &self.store, id)?;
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
                if matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                    && !agent.cancel_requested
                {
                    self.store.cancel(id, &run.root_agent_id, &agent.id)?;
                }
            }
        }
        if run.flow == FlowId::orchestrated()
            && crate::swarm_limit::get(&self.db, &run.session_id)? == 1
        {
            let coordinator_id = run
                .agents
                .iter()
                .find(|agent| agent.role == "orchestrator")
                .context("orchestrated run has no coordinator")?
                .id
                .clone();
            for agent in run.agents.iter().filter(|agent| {
                agent.id != coordinator_id
                    && run.contains_descendant(&coordinator_id, &agent.id)
                    && matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                    && !agent.cancel_requested
            }) {
                self.store.cancel(id, &run.root_agent_id, &agent.id)?;
            }
        }
        for agent in run
            .agents
            .iter()
            .filter(|agent| agent.role == "task-assessor" && !agent.status.terminal())
        {
            self.store.cancel(id, &run.root_agent_id, &agent.id)?;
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
                if run.flow == FlowId::orchestrated()
                    && agent.cancel_requested
                    && observation.uncertain
                    && !observation.completed
                    && observation.assignment.runner_id != crate::runner::HOST_RUNNER
                    && observation.assignment.lease_expires_at_ms <= crate::runner::now()
                    && run
                        .agent(&run.root_agent_id)
                        .is_some_and(|root| !root.cancel_requested)
                    && run.agents.iter().any(|coordinator| {
                        coordinator.role == "orchestrator"
                            && coordinator.id != agent.id
                            && run.contains_descendant(&coordinator.id, &agent.id)
                    })
                {
                    let now = crate::runner::now();
                    self.journal.abandon_expired_guest(
                        &observation.assignment.lease,
                        now,
                        "A cancelled guest did not confirm completion before its lease expired.",
                    )?;
                    observation = self
                        .journal
                        .observation(&agent.assignment_id, now)?
                        .context("settled guest assignment missing")?;
                }
                if observation.uncertain
                    && !observation.completed
                    && !agent.cancel_requested
                    && observation.assignment.runner_id != crate::runner::HOST_RUNNER
                {
                    match self.recover_guest(&agent.assignment_id).await {
                        Ok(Some(true)) => {
                            observation = self
                                .journal
                                .observation(&agent.assignment_id, crate::runner::now())?
                                .context("recovered guest assignment missing")?;
                        }
                        Ok(Some(false) | None) => {}
                        Err(error) => {
                            beale_host_log::error!(
                                "Stopped guest recovery deferred for assignment {}: {error:#}",
                                agent.assignment_id
                            );
                        }
                    }
                }
                if observation.uncertain && agent.status != AgentStatus::Uncertain {
                    let (inference, effects) = self
                        .journal
                        .uncertain_operation_counts(&agent.assignment_id)?;
                    beale_host_log::error!(
                        "Swarm agent became uncertain: assignment={}, runner={}, lease_expired={}, unresolved_inference={}, unresolved_effects={}",
                        agent.assignment_id,
                        observation.assignment.runner_id,
                        observation.assignment.lease_expires_at_ms <= crate::runner::now(),
                        inference,
                        effects,
                    );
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
                        answer: bounded(if ending == Ending::Stopped {
                            self.cancellation_answer(&run, agent, answer)?
                        } else {
                            answer
                        }),
                    })
                } else {
                    None
                };
                self.store
                    .observe(id, &agent.id, outcome, observation.uncertain)?;
            }
        }
        self.schedule_coverage(id)?;
        self.store.plan(id)
    }
    async fn apply(&self, id: &str, effect: Directive) -> Result<()> {
        let run = self.store.get(id)?;
        let template: Template = serde_json::from_value(self.store.host_config(id)?)?;
        match effect {
            Directive::Dispatch(agent_id) => {
                let agent = run.agent(&agent_id).context("missing dispatch agent")?;
                if !self.store.effective_holds(&run, &agent_id)?.is_empty() {
                    return Ok(());
                }
                if agent.cancel_requested
                    || !matches!(agent.status, AgentStatus::Dispatching | AgentStatus::Queued)
                {
                    return Ok(());
                }
                if crate::time_limit::get(&self.db, &run.session_id)?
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
                let mut assignment = assignment(
                    &template.root,
                    agent,
                    template.continuations.get(&agent.id),
                    run.flow == FlowId::orchestrated(),
                );
                assignment
                    .tools
                    .retain(|tool| !tool.name.starts_with("swarm_task_"));
                if run.flow != FlowId::orchestrated() || agent.role != "main" {
                    assignment
                        .tools
                        .retain(|tool| tool.name != beale_swarm::STEER);
                }
                if run.flow == FlowId::orchestrated() {
                    match agent.role.as_str() {
                        "main" => {
                            assignment
                                .tools
                                .retain(|tool| tool.name != beale_swarm::DELEGATE);
                            orchestrated_guidance(
                                &mut assignment,
                                beale_swarm::ORCHESTRATED_LEAD_GUIDANCE,
                            );
                        }
                        "orchestrator" => {
                            let guidance = format!(
                                "{} This session has {}. If only one slot is available, do the work directly; workers cannot start while you occupy it.",
                                beale_swarm::ORCHESTRATOR_GUIDANCE,
                                crate::swarm_limit::description(crate::swarm_limit::get(
                                    &self.db,
                                    &run.session_id
                                )?),
                            );
                            orchestrated_guidance(&mut assignment, &guidance);
                            assignment.checkpoint.state.input =
                                template.root.checkpoint.state.input.clone();
                            for item in &mut assignment.checkpoint.state.input {
                                if item["role"] == "system" {
                                    item["content"] = json!(assignment.instructions);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if self.db.session_compute(&run.session_id)?.is_oai948() {
                    assignment
                        .tools
                        .retain(|tool| tool.name != beale_swarm::DELEGATE);
                    orchestrated_guidance(&mut assignment, crate::coverage::GUIDANCE);
                }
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
                    let selection = if (agent.parent_id.is_none() && agent.role == "main")
                        || (run.flow == FlowId::orchestrated() && agent.role == "orchestrator")
                    {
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
fn stable_orchestrator_id(session_id: &str) -> String {
    let digest = Sha256::digest(session_id.as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes).to_string()
}
fn stable_orchestrator_assignment(run_id: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(run_id.as_bytes()));
    format!("orchestrator-assignment-{}", &digest[..24])
}
fn bounded_task(mut task: String) -> String {
    if task.len() > swarm::MAX_TASK_BYTES {
        let mut end = swarm::MAX_TASK_BYTES;
        while !task.is_char_boundary(end) {
            end -= 1;
        }
        task.truncate(end);
    }
    task
}
fn orchestrated_guidance(value: &mut Assignment, guidance: &str) {
    value.instructions.push('\n');
    value.instructions.push_str(guidance);
}
fn assignment(
    template: &Assignment,
    agent: &Agent,
    continuation: Option<&Assignment>,
    orchestrated: bool,
) -> Assignment {
    let mut value = continuation.unwrap_or(template).clone();
    // Rebuild role guidance from the shared template on each dispatch.
    value.instructions = template.instructions.clone();
    value.lease.assignment_id = agent.assignment_id.clone();
    value.lease.epoch = 1;
    value.lease_expires_at_ms = crate::runner::now() + 300_000;
    value.agent_id = agent.id.clone();
    value.parent_agent_id = agent.parent_id.clone();
    value.role = agent.role.clone();
    if agent.parent_id.is_some()
        && !(orchestrated
            && agent.id == stable_orchestrator_id(&template.session_id)
            && agent.role == "orchestrator"
            && agent.parent_id.as_deref() == Some(&template.agent_id))
    {
        for tool in value
            .tools
            .iter_mut()
            .filter(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
        {
            tool.definition = beale_contracts::swarm::sleep::plain_definition();
        }
    }
    value.purpose = agent.purpose;
    if agent.parent_id.is_some() && continuation.is_none() {
        value.checkpoint.revision = 0;
        value.checkpoint.state = LoopState::new(
            template.checkpoint.state.format,
            vec![json!({"role":"user","content":agent.task})],
        );
        value.checkpoint.state.phase = Phase::Infer {
            operation_id: format!("initial-{}", agent.id),
        };
    }
    if agent.parent_id.is_some() && !agent.allow_subdelegation {
        value
            .tools
            .retain(|tool| !matches!(tool.name.as_str(), beale_swarm::DELEGATE));
        let guidance = if orchestrated {
            "This assignment cannot admit agents directly. For a child or subreview, send a directed swarm_message_post to the orchestrator; its ID is in swarm_status. The orchestrator decides whether to spawn a child under your lineage."
        } else {
            "This assignment cannot delegate agents. Report proposed follow-up work to your parent for admission."
        };
        value.instructions.push('\n');
        value.instructions.push_str(guidance);
    }
    if agent.parent_id.is_some() {
        // Goal continuation belongs to the user-facing root turn, not its workers.
        value
            .features
            .retain(|feature| feature.id != beale_goals::FEATURE_ID);
        value
            .tools
            .retain(|tool| tool.name != beale_goals::TOOL_NAME);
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
