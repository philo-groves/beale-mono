use crate::flow::{Directive, Registry};
use anyhow::{Context, Result, ensure};
use beale_contracts::{agent_state::Ending, swarm::*};
use beale_storage::{
    HostDatabase,
    rusqlite::{Connection, OptionalExtension, TransactionBehavior, params},
};
use serde_json::Value;
use uuid::Uuid;
mod activity;
mod board;
mod holds;
mod legacy_task_schema;
mod metrics;
mod session_identity;
pub use metrics::{Metrics, Sample, StatusCounts, session_metrics};
pub use session_identity::SessionIdentity;

pub const MIGRATION: &str = "
CREATE TABLE swarm_runs(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, session_id TEXT NOT NULL, document TEXT NOT NULL, initial TEXT NOT NULL, host_config TEXT NOT NULL, finished INTEGER NOT NULL DEFAULT 0);
CREATE TABLE swarm_members(assignment_id TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, UNIQUE(run_id,agent_id));
CREATE TABLE swarm_lineage_receipts(run_id TEXT NOT NULL, agent_id TEXT NOT NULL, operation_id TEXT NOT NULL, request TEXT NOT NULL, child_id TEXT NOT NULL, PRIMARY KEY(run_id,agent_id,operation_id));
";

// Version 1 used swarm_receipts before its collision with the removed Swarms
// owner's table was discovered. Fresh databases use the distinct name above;
// migrate() upgrades already initialized version-1 databases atomically.
pub const MIGRATIONS: &[&str] = &[
    MIGRATION,
    "CREATE TABLE IF NOT EXISTS swarm_lineage_receipts(run_id TEXT NOT NULL, agent_id TEXT NOT NULL, operation_id TEXT NOT NULL, request TEXT NOT NULL, child_id TEXT NOT NULL, PRIMARY KEY(run_id,agent_id,operation_id));",
    "UPDATE swarm_runs SET
      document=json_set(document,'$.schema_version',2,'$.agents',json((SELECT json_group_array(json_set(value,'$.purpose',coalesce(json_extract(host_config,'$.root.purpose'),'discovery'))) FROM json_each(document,'$.agents')))),
      initial=json_set(initial,'$.schema_version',2,'$.agents',json((SELECT json_group_array(json_set(value,'$.purpose',coalesce(json_extract(host_config,'$.root.purpose'),'discovery'))) FROM json_each(initial,'$.agents'))));
     UPDATE swarm_lineage_receipts SET request=json_set(request,'$.purpose',coalesce((SELECT json_extract(host_config,'$.root.purpose') FROM swarm_runs WHERE id=run_id),'discovery'));",
    legacy_task_schema::TASKS,
    legacy_task_schema::QUEUE,
    legacy_task_schema::TOOLS,
    legacy_task_schema::OPERATOR,
    legacy_task_schema::COMPUTE,
    legacy_task_schema::REQUEUE,
    legacy_task_schema::ASSESSMENTS,
    crate::artifacts::MIGRATION,
    crate::artifacts::cleanup::MIGRATION,
    legacy_task_schema::CONTINUATION,
    legacy_task_schema::ASSESSOR,
    crate::artifacts::USAGE_MIGRATION,
    metrics::MIGRATION,
    "UPDATE session_child_turns
     SET status='cancelled',is_error=0
     WHERE status='failed' AND EXISTS (
       SELECT 1 FROM swarm_runs r, json_each(r.document,'$.agents') a
       WHERE r.session_id=session_child_turns.session_id
         AND json_extract(a.value,'$.id')=session_child_turns.agent_id
         AND json_extract(a.value,'$.status')='cancelled'
     );",
    "CREATE TABLE IF NOT EXISTS swarm_steering(sequence INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, source TEXT NOT NULL, target TEXT NOT NULL, operation_id TEXT NOT NULL, message TEXT NOT NULL, UNIQUE(run_id,source,operation_id));
     CREATE INDEX IF NOT EXISTS swarm_steering_target ON swarm_steering(run_id,target,sequence);",
    board::MIGRATION,
    activity::MIGRATION,
    board::CHANNEL_MIGRATION,
    board::PRIORITY_MIGRATION,
];

pub fn migrate(db: &HostDatabase) -> Result<()> {
    if db.schema_version(crate::FEATURE_ID)? == 1 {
        db.with_connection(|connection| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let version: i64 = tx.query_row("SELECT version FROM schema_versions WHERE owner=?1", [crate::FEATURE_ID], |row| row.get(0))?;
            if version == 1 {
                let target_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='swarm_lineage_receipts')", [], |row| row.get(0))?;
                let sql = if target_exists { "PRAGMA table_info(swarm_lineage_receipts)" } else { "PRAGMA table_info(swarm_receipts)" };
                let columns = {
                    let mut statement = tx.prepare(sql)?;
                    statement.query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, bool>(3)?, row.get::<_, i64>(5)?)))?.collect::<Result<Vec<_>, _>>()?
                };
                let expected = [ ("run_id",1), ("agent_id",2), ("operation_id",3), ("request",0), ("child_id",0) ].map(|(name,key)| (name.to_owned(),"TEXT".to_owned(),true,key));
                ensure!(columns == expected, "Swarm schema 1 receipt table is incompatible; existing records were left unchanged");
                if !target_exists {
                    tx.execute_batch("ALTER TABLE swarm_receipts RENAME TO swarm_lineage_receipts;")?;
                }
                tx.execute("UPDATE schema_versions SET version=2 WHERE owner=?1", [crate::FEATURE_ID])?;
            }
            tx.commit()?;
            Ok(())
        })?;
    }
    db.migrate_schema(crate::FEATURE_ID, MIGRATIONS)
}

#[derive(Clone)]
pub struct Store {
    db: HostDatabase,
    flows: Registry,
}
impl Store {
    /// Re-arm only this coordinator, atomically with the host's checkpoint
    /// repair. Descendants, their cancellation flags and review holds stay exact.
    pub fn recover_coordinator(
        &self,
        id: &str,
        recover: impl FnOnce(&Connection, &Run, &Agent) -> Result<bool>,
    ) -> Result<bool> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut run = read(&tx, id)?;
            let root = run.agent(&run.root_agent_id).context("missing root")?;
            if run.flow != FlowId::orchestrated()
                || root.cancel_requested
                || root.status != AgentStatus::Running
            {
                return Ok(false);
            }
            let coordinator = run
                .agents
                .iter()
                .find(|agent| {
                    agent.role == "orchestrator" && agent.parent_id.as_deref() == Some(&root.id)
                })
                .context("missing coordinator")?;
            if coordinator.cancel_requested
                || coordinator.status == AgentStatus::Cancelled
                || !recover(&tx, &run, coordinator)?
            {
                return Ok(false);
            }
            let coordinator = run
                .agents
                .iter_mut()
                .find(|agent| agent.role == "orchestrator")
                .context("missing coordinator")?;
            coordinator.status = AgentStatus::Running;
            coordinator.outcome = None;
            save(&tx, &mut run)?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Reopen only a joining root, atomically with the execution owner's
    /// checkpoint recovery. Descendant lineage and outcomes are untouched.
    pub fn recover_joining_root(
        &self,
        id: &str,
        recover: impl FnOnce(&Connection, &Run, &Agent) -> Result<bool>,
    ) -> Result<bool> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut run = read(&tx, id)?;
            let root = run.agent(&run.root_agent_id).context("missing root")?;
            if run.flow != FlowId::orchestrated()
                || root.status != AgentStatus::Joining
                || root.cancel_requested
                || !root
                    .outcome
                    .as_ref()
                    .is_some_and(|o| o.ending == Ending::Answer)
                || !run
                    .agents
                    .iter()
                    .any(|a| a.id != root.id && !a.status.terminal())
                || !recover(&tx, &run, root)?
            {
                return Ok(false);
            }
            let root = run
                .agents
                .iter_mut()
                .find(|a| a.id == run.root_agent_id)
                .context("missing root")?;
            root.status = AgentStatus::Running;
            root.outcome = None;
            save(&tx, &mut run)?;
            tx.commit()?;
            Ok(true)
        })
    }

    pub fn open(db: HostDatabase, flows: Registry) -> Result<Self> {
        migrate(&db)?;
        holds::migrate(&db)?;
        Ok(Self { db, flows })
    }
    /// Host-only config is never included in Run or model tool observations.
    pub fn start(&self, run: Run, host_config: &Value) -> Result<Run> {
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let result = self.start_on(&tx, run, host_config)?;
            tx.commit()?;
            Ok(result)
        })
    }
    fn start_on(&self, db: &Connection, run: Run, host_config: &Value) -> Result<Run> {
        self.flows.get(&run.flow)?;
        ensure!(
            run.schema_version == SCHEMA_VERSION
                && run.revision == 0
                && run.agents.len()
                    == if run.flow == FlowId::orchestrated() {
                        2
                    } else {
                        1
                    },
            "invalid initial Swarm state"
        );
        let root = run.agents[0].clone();
        if run.flow == FlowId::orchestrated() {
            let coordinator = &run.agents[1];
            ensure!(
                root.role == "main"
                    && coordinator.role == "orchestrator"
                    && coordinator.parent_id.as_deref() == Some(&root.id)
                    && coordinator.allow_subdelegation
                    && coordinator.status == AgentStatus::Queued
                    && !coordinator.cancel_requested
                    && coordinator.outcome.is_none()
                    && coordinator.id != root.id
                    && coordinator.assignment_id != root.assignment_id
                    && identifier(&coordinator.id)
                    && identifier(&coordinator.assignment_id),
                "invalid initial Swarm orchestrator"
            );
            Delegate {
                role: coordinator.role.clone(),
                task: coordinator.task.clone(),
                purpose: coordinator.purpose,
                allow_subdelegation: true,
            }
            .validate()
            .map_err(anyhow::Error::msg)?;
        }
        ensure!(
            [
                &run.id,
                &run.workspace_id,
                &run.session_id,
                &root.id,
                &root.assignment_id
            ]
            .iter()
            .all(|id| identifier(id)),
            "invalid Swarm identity"
        );
        ensure!(
            root.id == run.root_agent_id
                && root.parent_id.is_none()
                && root.status == AgentStatus::Queued
                && root.outcome.is_none()
                && !root.cancel_requested,
            "invalid root state"
        );
        Delegate {
            role: root.role.clone(),
            task: root.task.clone(),
            purpose: root.purpose,
            allow_subdelegation: root.allow_subdelegation,
        }
        .validate()
        .map_err(anyhow::Error::msg)?;
        let initial = serde_json::to_string(&run)?;
        let config = serde_json::to_string(host_config)?;
        ensure!(
            config.len() <= beale_contracts::runner::MAX_FRAME_BYTES,
            "Swarm configuration exceeds limit"
        );

        let prior: Option<(String, String)> = db
            .query_row(
                "SELECT initial,host_config FROM swarm_runs WHERE id=?1",
                [&run.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((old, stored)) = prior {
            ensure!(
                serde_json::from_str::<Run>(&old)? == run && stored == config,
                "Swarm start identity conflict"
            );
            return read(db, &run.id);
        }
        if run.flow == FlowId::orchestrated() {
            let active: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_runs WHERE session_id=?1 AND finished=0 AND json_extract(document,'$.flow.name')='orchestrated')",
                [&run.session_id],
                |row| row.get(0),
            )?;
            ensure!(!active, "session orchestrator is already active");
        }
        db.execute("INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config) VALUES(?1,?2,?3,?4,?4,?5)",params![run.id,run.workspace_id,run.session_id,initial,config])?;
        db.execute(
            "INSERT INTO swarm_members VALUES(?1,?2,?3)",
            params![root.assignment_id, run.id, root.id],
        )?;
        if run.flow == FlowId::orchestrated() {
            let coordinator = &run.agents[1];
            db.execute(
                "INSERT INTO swarm_members VALUES(?1,?2,?3)",
                params![coordinator.assignment_id, run.id, coordinator.id],
            )?;
            activity::record(
                db,
                &run.id,
                activity::Kind::Spawned,
                &root.id,
                Some(&coordinator.id),
                &coordinator.role,
            )?;
        }
        metrics::record(db, &run)?;
        Ok(run)
    }
    pub fn get(&self, id: &str) -> Result<Run> {
        self.db.with_connection(|db| read(db, id))
    }
    pub fn host_config(&self, id: &str) -> Result<Value> {
        self.db.with_connection(|db| {
            let text: String = db.query_row(
                "SELECT host_config FROM swarm_runs WHERE id=?1",
                [id],
                |r| r.get(0),
            )?;
            Ok(serde_json::from_str(&text)?)
        })
    }
    pub fn active(&self) -> Result<Vec<String>> {
        self.db.with_connection(|db| {
            let mut q = db.prepare("SELECT id FROM swarm_runs WHERE finished=0 ORDER BY id")?;
            Ok(q.query_map([], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }
    pub fn owner(&self, assignment: &str) -> Result<(String, String)> {
        self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT run_id,agent_id FROM swarm_members WHERE assignment_id=?1",
                [assignment],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
    }
    pub fn delegate(
        &self,
        run_id: &str,
        parent_id: &str,
        operation: &str,
        request: &Delegate,
    ) -> Result<Agent> {
        self.delegate_for(run_id, parent_id, parent_id, operation, request)
    }
    pub fn delegate_for(
        &self,
        run_id: &str,
        sponsor_id: &str,
        parent_id: &str,
        operation: &str,
        request: &Delegate,
    ) -> Result<Agent> {
        request.validate().map_err(anyhow::Error::msg)?;
        ensure!(identifier(operation), "invalid delegation identity");
        let encoded = serde_json::to_string(request)?;
        self.db.with_connection(|db| {
            let tx=db.transaction()?; let mut run=read(&tx,run_id)?;
            let prior:Option<(String,String)>=tx.query_row("SELECT request,child_id FROM swarm_lineage_receipts WHERE run_id=?1 AND agent_id=?2 AND operation_id=?3",params![run_id,sponsor_id,operation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((old,child))=prior {
                ensure!(serde_json::from_str::<Delegate>(&old)?==*request,"delegation identity conflict");
                let child=run.agent(&child).cloned().context("missing delegated agent")?;
                ensure!(child.parent_id.as_deref()==Some(parent_id),"delegation parent identity conflict");
                return Ok(child);
            }
            ensure!(run.agents.len()<MAX_AGENTS,"Swarm lineage exceeds record limit");
            ensure!(holds::effective_on(&tx,&run,sponsor_id)?.is_empty() && holds::effective_on(&tx,&run,parent_id)?.is_empty(),beale_contracts::tool_error::ToolError::rejected("Delegation is paused by a recorded branch hold. Inspect swarm_hold ownership; new tasks do not clear it."));
            if run.flow == FlowId::orchestrated() {
                let sponsor=run.agent(sponsor_id).context("delegation sponsor is outside Swarm")?;
                ensure!(sponsor.role=="orchestrator" && sponsor.parent_id.as_deref()==Some(&run.root_agent_id),"only the session orchestrator can approve workers");
                ensure!(sponsor.status==AgentStatus::Running && sponsor.outcome.is_none() && !sponsor.cancel_requested,"session orchestrator is no longer approving workers");
                ensure!(run.contains_descendant(sponsor_id,parent_id),"delegation parent is outside orchestrator lineage");
                ensure!(!request.allow_subdelegation,"orchestrated workers cannot admit agents directly");
            } else {
                ensure!(sponsor_id==parent_id,"lineage delegation must use its own parent");
            }
            let parent=run.agent(parent_id).context("parent is outside Swarm")?;
            ensure!(!parent.status.terminal() && parent.outcome.is_none() && !parent.cancel_requested,"parent is no longer accepting children");
            self.flows.get(&run.flow)?.admit(&run,parent,request)?;
            let child=Agent {id:Uuid::new_v4().to_string(),assignment_id:Uuid::new_v4().to_string(),parent_id:Some(parent_id.into()),role:request.role.clone(),task:request.task.clone(),purpose:request.purpose,allow_subdelegation:request.allow_subdelegation,status:AgentStatus::Queued,cancel_requested:false,outcome:None};
            run.agents.push(child.clone());
            tx.execute("INSERT INTO swarm_members VALUES(?1,?2,?3)",params![child.assignment_id,run_id,child.id])?;
            tx.execute("INSERT INTO swarm_lineage_receipts VALUES(?1,?2,?3,?4,?5)",params![run_id,sponsor_id,operation,encoded,child.id])?;
            activity::record(&tx, run_id, activity::Kind::Spawned, sponsor_id, Some(&child.id), &child.role)?;
            save(&tx,&mut run)?; tx.commit()?; Ok(child)
        })
    }
    pub fn view(&self, run_id: &str, caller: &str, target: &str) -> Result<Vec<Agent>> {
        let run = self.get(run_id)?;
        ensure!(
            run.agent(caller).is_some()
                && run.agent(target).is_some()
                && run.contains_descendant(caller, target),
            "agent is outside caller lineage"
        );
        Ok(run
            .agents
            .iter()
            .filter(|a| run.contains_descendant(target, &a.id))
            .cloned()
            .collect())
    }
    pub fn cancel(&self, run_id: &str, caller: &str, target: &str) -> Result<()> {
        self.change(run_id, |db, run| {
            ensure!(
                run.agent(caller).is_some()
                    && run.agent(target).is_some()
                    && run.contains_descendant(caller, target),
                "agent is outside caller lineage"
            );
            let ids: Vec<_> = run
                .agents
                .iter()
                .filter(|a| run.contains_descendant(target, &a.id))
                .map(|a| a.id.clone())
                .collect();
            for agent in &mut run.agents {
                if ids.contains(&agent.id) && !agent.status.terminal() {
                    if !agent.cancel_requested {
                        activity::record(
                            db,
                            run_id,
                            activity::Kind::CancellationRequested,
                            caller,
                            Some(&agent.id),
                            &agent.role,
                        )?;
                    }
                    agent.cancel_requested = true;
                }
            }
            Ok(())
        })
    }
    /// An observation is authoritative only after the guest journal committed
    /// completion. Lease loss is uncertainty, never a retry or success signal.
    pub fn observe(
        &self,
        run_id: &str,
        agent_id: &str,
        outcome: Option<Outcome>,
        uncertain: bool,
    ) -> Result<()> {
        if let Some(value) = &outcome {
            ensure!(
                value.answer.len() <= MAX_RESULT_BYTES,
                "Swarm outcome exceeds limit"
            );
        }
        self.change(run_id, |_, run| {
            let agent = run
                .agents
                .iter_mut()
                .find(|a| a.id == agent_id)
                .context("missing agent")?;
            if agent.status.terminal() {
                ensure!(
                    outcome.is_none() || agent.outcome == outcome,
                    "terminal outcome changed"
                );
                return Ok(());
            }
            if let Some(outcome) = outcome {
                ensure!(
                    agent.outcome.as_ref().is_none_or(|old| old == &outcome),
                    "known outcome changed"
                );
                agent.outcome = Some(outcome);
                agent.status = AgentStatus::Joining;
            } else if agent.outcome.is_none() {
                agent.status = if uncertain {
                    AgentStatus::Uncertain
                } else {
                    AgentStatus::Running
                };
            }
            Ok(())
        })
    }
    /// Only the adapter may confirm that a cancelled dispatch intent never
    /// reached the execution journal, under its dispatch/control serialization.
    pub fn not_dispatched(&self, run_id: &str, agent_id: &str) -> Result<()> {
        self.change(run_id, |_, run| {
            let agent = run
                .agents
                .iter_mut()
                .find(|a| a.id == agent_id)
                .context("missing agent")?;
            ensure!(
                agent.cancel_requested
                    && matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching),
                "execution needs reconciliation"
            );
            agent.outcome = Some(Outcome {
                ending: Ending::Stopped,
                answer: String::new(),
            });
            agent.status = AgentStatus::Joining;
            Ok(())
        })
    }
    /// Capacity rejection occurs before reservation or guest assignment. Keep
    /// that work queued; it remains eligible for a future scheduling pass.
    pub fn queue(&self, run_id: &str, agent_id: &str) -> Result<()> {
        self.change(run_id, |_, run| {
            let agent = run
                .agents
                .iter_mut()
                .find(|a| a.id == agent_id)
                .context("missing agent")?;
            ensure!(
                agent.status == AgentStatus::Dispatching && agent.outcome.is_none(),
                "agent has already executed"
            );
            agent.status = AgentStatus::Queued;
            Ok(())
        })
    }
    /// Persist dispatch intents before returning any host effects. Repeated
    /// plans replay pending effects; an adapter must consume them idempotently.
    pub fn plan(&self, id: &str) -> Result<Vec<Directive>> {
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let mut run = read(&tx, id)?;
            let before = run.clone();
            for agent in &mut run.agents {
                if agent.status.terminal() {
                    continue;
                }
                let retired_attempt: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM swarm_task_attempts WHERE assignment_id=?1)",
                    [&agent.assignment_id],
                    |row| row.get(0),
                )?;
                if retired_attempt || agent.role == "task-assessor" {
                    agent.cancel_requested = true;
                }
            }
            let directives = self.flows.get(&run.flow)?.plan(&run)?;
            let mut effects = Vec::new();
            for directive in directives {
                match directive {
                    Directive::Dispatch(ref id) => {
                        if !holds::effective_on(&tx, &run, id)?.is_empty() {
                            continue;
                        }
                        let agent = run
                            .agents
                            .iter_mut()
                            .find(|a| a.id == *id)
                            .context("flow named missing agent")?;
                        ensure!(
                            matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                                && !agent.cancel_requested,
                            "invalid flow dispatch"
                        );
                        agent.status = AgentStatus::Dispatching;
                        effects.push(directive);
                    }
                    Directive::Stop(ref id) => {
                        let agent = run.agent(id).context("flow named missing agent")?;
                        ensure!(
                            agent.cancel_requested && !agent.status.terminal(),
                            "invalid flow stop"
                        );
                        effects.push(directive);
                    }
                    Directive::Finish {
                        agent_id: id,
                        status,
                    } => {
                        ensure!(
                            run.agents
                                .iter()
                                .filter(|a| a.parent_id.as_deref() == Some(&id))
                                .all(|a| a.status.terminal()),
                            "cannot finish with unresolved descendants"
                        );
                        let agent = run
                            .agents
                            .iter_mut()
                            .find(|a| a.id == id)
                            .context("flow named missing agent")?;
                        let outcome = agent
                            .outcome
                            .as_ref()
                            .context("cannot finish without known outcome")?;
                        ensure!(!agent.status.terminal(), "agent already finished");
                        ensure!(
                            status.terminal()
                                && (status != AgentStatus::Completed
                                    || (outcome.ending == Ending::Answer
                                        && !agent.cancel_requested)),
                            "invalid flow completion"
                        );
                        agent.status = status;
                        let kind = match status {
                            AgentStatus::Completed => activity::Kind::Completed,
                            AgentStatus::Cancelled => activity::Kind::Cancelled,
                            _ => activity::Kind::Failed,
                        };
                        activity::record(&tx, &run.id, kind, &agent.id, None, &agent.role)?;
                    }
                }
            }
            if run != before {
                save(&tx, &mut run)?;
            }
            tx.commit()?;
            Ok(effects)
        })
    }
    fn change(
        &self,
        id: &str,
        change: impl FnOnce(&Connection, &mut Run) -> Result<()>,
    ) -> Result<()> {
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let mut run = read(&tx, id)?;
            let before = run.clone();
            change(&tx, &mut run)?;
            if run != before {
                save(&tx, &mut run)?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}
impl Store {
    pub fn steer(
        &self,
        run_id: &str,
        source: &str,
        target: &str,
        operation: &str,
        message: &str,
    ) -> Result<u64> {
        ensure!(
            identifier(operation) && text(message, MAX_STEERING_BYTES),
            "invalid Swarm steering message"
        );
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let run = read(&tx, run_id)?;
            ensure!(run.flow == FlowId::orchestrated(), "steering requires an orchestrated run");
            ensure!(source == "operator" || run.agent(source).is_some(), "steering source is outside the run");
            let prior: Option<(i64,String,String)> = tx.query_row(
                "SELECT sequence,target,message FROM swarm_steering WHERE run_id=?1 AND source=?2 AND operation_id=?3",
                params![run_id,source,operation],
                |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
            ).optional()?;
            if let Some((sequence,prior_target,prior_message)) = prior {
                ensure!(prior_target == target && prior_message == message, "steering identity conflict");
                return Ok(u64::try_from(sequence)?);
            }
            ensure!(run.agent(target).is_some_and(|agent| !agent.status.terminal()), "steering target is unavailable");
            tx.execute("INSERT INTO swarm_steering(run_id,source,target,operation_id,message) VALUES(?1,?2,?3,?4,?5)",
                params![run_id,source,target,operation,message])?;
            let sequence = u64::try_from(tx.last_insert_rowid())?;
            activity::record(&tx, run_id, activity::Kind::Steered, source, Some(target), message)?;
            tx.commit()?;
            Ok(sequence)
        })
    }
    pub fn steering(&self, run_id: &str, target: &str) -> Result<Vec<SteeringNote>> {
        self.db.with_connection(|db| {
            let run = read(db, run_id)?;
            ensure!(run.agent(target).is_some(), "steering target is outside the run");
            let mut statement = db.prepare("SELECT sequence,source,message FROM swarm_steering WHERE run_id=?1 AND target=?2 ORDER BY sequence DESC LIMIT 16")?;
            let rows = statement.query_map(params![run_id,target], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?)))?
                .collect::<std::result::Result<Vec<_>,_>>()?;
            rows.into_iter().rev().map(|(sequence,source,message)| Ok(SteeringNote {
                sequence: u64::try_from(sequence)?,
                from: if source == "operator" { "user".into() } else { run.agent(&source).map_or("agent", |agent| agent.role.as_str()).to_owned() },
                message,
            })).collect()
        })
    }
}
fn read(db: &Connection, id: &str) -> Result<Run> {
    let document: String =
        db.query_row("SELECT document FROM swarm_runs WHERE id=?1", [id], |r| {
            r.get(0)
        })?;
    let run: Run = serde_json::from_str(&document)?;
    ensure!(
        run.schema_version == SCHEMA_VERSION,
        "unsupported Swarm state version"
    );
    Ok(run)
}
fn save(db: &Connection, run: &mut Run) -> Result<()> {
    run.revision = run
        .revision
        .checked_add(1)
        .context("Swarm revision overflow")?;
    db.execute(
        "UPDATE swarm_runs SET document=?2,finished=?3 WHERE id=?1",
        params![run.id, serde_json::to_string(run)?, run.finished()],
    )?;
    metrics::record(db, run)?;
    Ok(())
}

#[cfg(test)]
mod tests;
