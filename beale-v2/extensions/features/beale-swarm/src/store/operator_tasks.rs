use super::*;
use beale_contracts::swarm::tasks::{
    Attempt, AttemptStatus, Origin, Task, TaskStatus,
    client::{VERSION, operator::*},
};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_manual_tasks(task_id TEXT PRIMARY KEY, run_id TEXT NOT NULL UNIQUE, session_id TEXT NOT NULL UNIQUE,
 agent_id TEXT NOT NULL UNIQUE, attempt_id TEXT NOT NULL UNIQUE, queued_at_ms INTEGER NOT NULL,
 template TEXT, started INTEGER NOT NULL DEFAULT 0, retry_after_ms INTEGER NOT NULL DEFAULT 0,
 FOREIGN KEY(task_id) REFERENCES swarm_task_records(id));
";

pub(super) const COMPUTE_MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_compute(task_id TEXT PRIMARY KEY REFERENCES swarm_task_records(id), cluster_id TEXT);
UPDATE swarm_task_create_receipts SET request=json_set(request,'$.cluster_id',NULL)
 WHERE json_type(request)='object' AND json_type(request,'$.queue') IS NOT NULL AND json_type(request,'$.cluster_id') IS NULL;
INSERT OR IGNORE INTO swarm_task_compute(task_id,cluster_id)
 SELECT task_id,json_extract(request,'$.cluster_id') FROM swarm_task_create_receipts
 WHERE json_type(request)='object' AND json_type(request,'$.queue') IS NOT NULL;
";

pub(super) const REQUEUE_MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_manual_task_history(
 task_id TEXT NOT NULL,run_id TEXT NOT NULL,session_id TEXT NOT NULL,agent_id TEXT NOT NULL,attempt_id TEXT PRIMARY KEY,
 queued_at_ms INTEGER NOT NULL,template TEXT,started INTEGER NOT NULL,retry_after_ms INTEGER NOT NULL,archived_at_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS swarm_task_creation_attempts(task_id TEXT PRIMARY KEY,attempt_id TEXT NOT NULL);
INSERT OR IGNORE INTO swarm_task_creation_attempts
 SELECT m.task_id,m.attempt_id FROM swarm_manual_tasks m JOIN swarm_task_create_receipts r ON r.task_id=m.task_id
 WHERE json_type(r.request)='object' AND json_extract(r.request,'$.queue')=1;
CREATE TABLE IF NOT EXISTS swarm_task_requeue_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id));
";

fn task_cluster(db: &Connection, task: &str) -> Result<Option<Uuid>> {
    let id: Option<String> = db
        .query_row(
            "SELECT cluster_id FROM swarm_task_compute WHERE task_id=?1",
            [task],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(id.map(|id| Uuid::parse_str(&id)).transpose()?)
}

/// Manual task placement follows the task even when a later attempt uses another run.
/// None means an agent-created task that inherits its session selection.
pub fn assignment_cluster(db: &Connection, assignment: &str) -> Result<Option<Option<Uuid>>> {
    let id: Option<Option<String>> = db.query_row("SELECT c.cluster_id FROM swarm_task_compute c JOIN swarm_task_attempts a ON a.task_id=c.task_id WHERE a.assignment_id=?1 OR a.id=(SELECT s.attempt_id FROM swarm_task_assessors s WHERE s.assessor_assignment_id=?1)", [assignment], |r| r.get(0)).optional()?;
    id.map(|id| Ok(id.map(|id| Uuid::parse_str(&id)).transpose()?))
        .transpose()
}

/// Host-only startup intent. Identities precede provisioning and survive restart.
#[derive(Clone)]
pub struct ManualTask {
    pub task: Task,
    pub cluster_id: Option<Uuid>,
    pub run_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub attempt_id: String,
    pub queued_at_ms: u64,
    pub template: Option<Value>,
}
impl Store {
    /// Only operator-submitted task instructions can serve as guest-session
    /// permission context. Agent-created task text cannot grant permission.
    pub fn operator_session_prompt(&self, session_id: &str) -> Result<Option<String>> {
        self.db.with_connection(|db| {
            let document: Option<String> = db
                .query_row(
                    "SELECT t.document FROM swarm_manual_tasks m JOIN swarm_task_records t ON t.id = m.task_id WHERE m.session_id = ?1",
                    [session_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(document) = document else {
                return Ok(None);
            };
            let task: Task = serde_json::from_str(&document)?;
            ensure!(matches!(task.origin, Origin::Operator), "task is not operator-submitted");
            Ok(Some(format!("{}\n\n{}", task.spec.description, task.spec.instructions)))
        })
    }

    pub fn task_submission_exists(&self, workspace: &str, operation: &str) -> Result<bool> {
        self.db.with_connection(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM swarm_task_create_receipts WHERE workspace_id=?1 AND operation_id=?2)",
            params![workspace, operation], |row| row.get(0))?))
    }
    /// Queuing stores only an intent; the harness creates its run after allocation.
    pub fn submit_task(&self, request: &Submit) -> Result<Submitted> {
        request.validate().map_err(anyhow::Error::msg)?;
        let encoded = serde_json::to_string(request)?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let replay:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_create_receipts WHERE workspace_id=?1 AND operation_id=?2)",params![request.workspace_id,request.operation_id],|r|r.get(0))?;
            if !replay {
                beale_storage::compute::validate_selection(&tx,&request.workspace_id,&beale_contracts::compute::Selection::for_purpose(request.cluster_id,request.spec.purpose))?;
            }
            let mut task=crate::tasks::create_on(&tx,&request.workspace_id,&request.operation_id,Origin::Operator,request.spec.clone(),&encoded)?;
            if !replay {
                tx.execute("INSERT INTO swarm_task_compute(task_id,cluster_id) VALUES(?1,?2)",params![task.id,request.cluster_id.map(|id|id.to_string())])?;
            }
            // Creation replay acknowledges the original choice even after an operator edit.
            let cluster_id=request.cluster_id;
            if request.queue {
                let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM swarm_manual_tasks WHERE task_id=?1)",[&task.id],|r|r.get(0))?;
                if !exists {
                    ensure!(task.status==TaskStatus::Planned,"task is already admitted");
                    let last:i64=tx.query_row("SELECT max(coalesce((SELECT max(queued_at_ms) FROM swarm_manual_tasks),0),coalesce((SELECT max(json_extract(document,'$.queued_at_ms')) FROM swarm_task_attempts),0))",[],|r|r.get(0))?;
                    let queued=crate::tasks::now_ms().max(u64::try_from(last.checked_add(1).context("queue time overflow")?)?);
                    tx.execute("INSERT INTO swarm_manual_tasks(task_id,run_id,session_id,agent_id,attempt_id,queued_at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
                        params![task.id,Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),i64::try_from(queued)?])?;
                    tx.execute("INSERT INTO swarm_task_creation_attempts SELECT task_id,attempt_id FROM swarm_manual_tasks WHERE task_id=?1",[&task.id])?;
                    task_queue::set_task(&tx,&mut task,TaskStatus::Queued,Some("Waiting for harness allocation.".into()))?;
                }
            }
            let attempt:Option<String>=if request.queue {tx.query_row("SELECT a.document FROM swarm_task_attempts a JOIN swarm_task_creation_attempts m ON m.attempt_id=a.id WHERE m.task_id=?1",[&task.id],|r|r.get(0)).optional()?} else {None};
            let response=Submitted {version:VERSION,cluster_id,task,attempt:attempt.map(|s|serde_json::from_str(&s)).transpose()?};
            response.validate(request).map_err(anyhow::Error::msg)?;
            ensure!(serde_json::to_vec(&response)?.len()<=MAX_BYTES,"operator task response exceeds envelope");
            tx.commit()?;
            Ok(response)
        })
    }
    /// Caller fences the scheduler and checks reconciliation before admission.
    /// Archive old startup identities; never overwrite attempts or their runs.
    pub fn requeue_task_on(
        db: &Connection,
        workspace: &str,
        id: &str,
        cluster_id: Option<Uuid>,
    ) -> Result<Task> {
        let mut task = crate::tasks::read(db, workspace, id)?;
        ensure!(
            matches!(task.status, TaskStatus::Cancelled | TaskStatus::Failed),
            "task cannot be requeued"
        );
        ensure!(
            task_tools::decision(db, id)?.is_none(),
            "task has an assessment"
        );
        let active:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain')) OR EXISTS(SELECT 1 FROM swarm_manual_tasks WHERE task_id=?1 AND started=0)",[id],|r|r.get(0))?;
        ensure!(!active, "task still has admitted work");
        let last:i64=db.query_row("SELECT max(coalesce((SELECT max(queued_at_ms) FROM swarm_manual_tasks),0),coalesce((SELECT max(json_extract(document,'$.queued_at_ms')) FROM swarm_task_attempts),0))",[],|r|r.get(0))?;
        let queued = crate::tasks::now_ms().max(u64::try_from(
            last.checked_add(1).context("queue time overflow")?,
        )?);
        db.execute("INSERT INTO swarm_manual_task_history SELECT task_id,run_id,session_id,agent_id,attempt_id,queued_at_ms,template,started,retry_after_ms,?2 FROM swarm_manual_tasks WHERE task_id=?1",params![id,i64::try_from(crate::tasks::now_ms())?])?;
        db.execute("INSERT INTO swarm_manual_tasks(task_id,run_id,session_id,agent_id,attempt_id,queued_at_ms) VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT(task_id) DO UPDATE SET run_id=excluded.run_id,session_id=excluded.session_id,agent_id=excluded.agent_id,attempt_id=excluded.attempt_id,queued_at_ms=excluded.queued_at_ms,template=NULL,started=0,retry_after_ms=0",
            params![id,Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),i64::try_from(queued)?])?;
        db.execute("INSERT INTO swarm_task_compute VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET cluster_id=excluded.cluster_id",params![id,cluster_id.map(|id|id.to_string())])?;
        task_queue::set_task(
            db,
            &mut task,
            TaskStatus::Queued,
            Some("Waiting for harness allocation.".into()),
        )?;
        Ok(task)
    }
    pub fn pending_manual_tasks(&self, now: u64) -> Result<Vec<ManualTask>> {
        self.db.with_connection(|db| {
            let mut q=db.prepare("SELECT t.document,m.run_id,m.session_id,m.agent_id,m.attempt_id,m.queued_at_ms,m.template FROM swarm_manual_tasks m JOIN swarm_task_records t ON t.id=m.task_id WHERE m.started=0 AND m.retry_after_ms<=?1")?;
            let rows=q.query_map([i64::try_from(now)?],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,Option<String>>(6)?)))?.collect::<Result<Vec<_>,_>>()?;
            rows.into_iter().map(|(task,run_id,session_id,agent_id,attempt_id,queued_at_ms,template)| {
                let task: Task=serde_json::from_str(&task)?;
                Ok(ManualTask {cluster_id:task_cluster(db,&task.id)?,task,run_id,session_id,agent_id,attempt_id,queued_at_ms:u64::try_from(queued_at_ms)?,template:template.map(|s|serde_json::from_str(&s)).transpose()?})
            }).collect()
        })
    }
    pub fn prepare_manual_task(&self, id: &str, template: &Value) -> Result<()> {
        let encoded = serde_json::to_string(template)?;
        ensure!(
            encoded.len() <= beale_contracts::runner::MAX_FRAME_BYTES,
            "manual configuration exceeds limit"
        );
        self.db.with_connection(|db| {db.execute("UPDATE swarm_manual_tasks SET template=?2 WHERE task_id=?1 AND template IS NULL AND started=0",params![id,encoded])?;Ok(())})
    }
    pub fn manual_task_wait(&self, job: &ManualTask, reason: &str, retry_after: u64) -> Result<()> {
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut task=crate::tasks::read(&tx,&job.task.workspace_id,&job.task.id)?;
            if matches!(task.status,TaskStatus::Queued|TaskStatus::Blocked) {
                task_queue::set_task(&tx,&mut task,TaskStatus::Queued,Some(reason.into()))?;
                tx.execute("UPDATE swarm_manual_tasks SET retry_after_ms=?2 WHERE task_id=?1 AND started=0",params![task.id,i64::try_from(retry_after)?])?;
            }
            tx.commit()?;Ok(())
        })
    }
    pub fn manual_task_ready(&self, job: &ManualTask) -> Result<bool> {
        self.db.with_connection(|db| {
            let task = crate::tasks::read(db, &job.task.workspace_id, &job.task.id)?;
            Ok(
                matches!(task.status, TaskStatus::Queued | TaskStatus::Blocked)
                    && task_tools::decision(db, &task.id)?.is_none()
                    && task_queue::dependencies_ready(db, &task)?,
            )
        })
    }
    /// Called inside the app server's session-creation transaction.
    pub fn admit_manual_task(
        &self,
        db: &Connection,
        job: &ManualTask,
        run: Run,
        config: &Value,
    ) -> Result<()> {
        let mut task = crate::tasks::read(db, &job.task.workspace_id, &job.task.id)?;
        ensure!(
            matches!(task.status, TaskStatus::Queued | TaskStatus::Blocked)
                && task_tools::decision(db, &task.id)?.is_none()
                && task_queue::dependencies_ready(db, &task)?,
            "task is no longer ready"
        );
        ensure!(
            run.id == job.run_id
                && run.session_id == job.session_id
                && run.workspace_id == task.workspace_id
                && run.root_agent_id == job.agent_id
                && run.agents.len() == 1
                && run.agents[0].assignment_id == job.run_id,
            "manual run ownership changed"
        );
        let stored: (String,String,String,String,Option<String>,i32)=db.query_row("SELECT run_id,session_id,agent_id,attempt_id,template,started FROM swarm_manual_tasks WHERE task_id=?1",[&task.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)))?;
        ensure!(
            stored.0 == job.run_id
                && stored.1 == job.session_id
                && stored.2 == job.agent_id
                && stored.3 == job.attempt_id
                && stored.5 == 0
                && stored
                    .4
                    .as_deref()
                    .map(serde_json::from_str::<Value>)
                    .transpose()?
                    .as_ref()
                    == Some(config),
            "manual intent changed"
        );
        ensure!(
            task_cluster(db, &task.id)? == job.cluster_id,
            "manual task compute changed"
        );
        let selection =
            beale_contracts::compute::Selection::for_purpose(job.cluster_id, task.spec.purpose);
        beale_storage::compute::validate_selection(db, &task.workspace_id, &selection)?;
        beale_storage::compute::insert_session_selection(db, &job.session_id, &selection)?;
        self.start_on(db, run, config)?;
        let attempt = Attempt {
            schema_version: tasks::SCHEMA_VERSION,
            id: job.attempt_id.clone(),
            task_id: task.id.clone(),
            task_revision: task.revision,
            spec: task.spec.clone(),
            run_id: job.run_id.clone(),
            agent_id: job.agent_id.clone(),
            assignment_id: job.run_id.clone(),
            status: AttemptStatus::Queued,
            queued_at_ms: job.queued_at_ms,
            started_at_ms: None,
            finished_at_ms: None,
            status_reason: None,
        };
        db.execute(
            "INSERT INTO swarm_task_attempts VALUES(?1,?2,?3,?4,?5,?6,'queued',?7)",
            params![
                attempt.id,
                task.workspace_id,
                task.id,
                attempt.run_id,
                attempt.agent_id,
                attempt.assignment_id,
                serde_json::to_string(&attempt)?
            ],
        )?;
        task_queue::set_task(db, &mut task, TaskStatus::Queued, None)?;
        db.execute(
            "UPDATE swarm_manual_tasks SET started=1 WHERE task_id=?1",
            [&task.id],
        )?;
        Ok(())
    }
    /// Whether the task is Blocked only because its dependencies have not
    /// completed. Such a task has not executed and may still be cancelled.
    pub fn waiting_on_dependencies_on(db: &Connection, task: &Task) -> Result<bool> {
        Ok(task.status == TaskStatus::Blocked && !task_queue::dependencies_ready(db, task)?)
    }
    /// The reason shown while a queued operator task waits on dependencies.
    pub fn dependency_wait_reason(&self, job: &ManualTask) -> Result<&'static str> {
        self.db.with_connection(|db| {
            let task = crate::tasks::read(db, &job.task.workspace_id, &job.task.id)?;
            task_queue::dependency_wait_reason(db, &task)
        })
    }
    /// Host must fence dispatch and prove no execution journal exists before
    /// calling this inside its cancellation receipt transaction.
    pub fn cancel_unstarted_task_on(db: &Connection, workspace: &str, id: &str) -> Result<Task> {
        let task = crate::tasks::read(db, workspace, id)?;
        ensure!(
            task.status == TaskStatus::Queued || Self::waiting_on_dependencies_on(db, &task)?,
            "task is not queued"
        );
        let attempts = {
            let mut q=db.prepare("SELECT run_id,agent_id FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching')")?;
            q.query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        for (run_id, agent_id) in attempts {
            let mut run = super::read(db, &run_id)?;
            ensure!(run.workspace_id == workspace, "task run ownership mismatch");
            let agent = run
                .agents
                .iter_mut()
                .find(|a| a.id == agent_id)
                .context("task agent missing")?;
            ensure!(
                matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                    && agent.outcome.is_none(),
                "agent already started"
            );
            agent.cancel_requested = true;
            agent.status = AgentStatus::Cancelled;
            agent.outcome = Some(Outcome {
                ending: Ending::Stopped,
                answer: String::new(),
            });
            super::save(db, &mut run)?;
        }
        let mut task = crate::tasks::read(db, workspace, id)?;
        task_queue::set_task(
            db,
            &mut task,
            TaskStatus::Cancelled,
            Some("Cancelled before execution started.".into()),
        )?;
        db.execute("UPDATE swarm_manual_tasks SET started=2,retry_after_ms=0 WHERE task_id=?1 AND started=0",[id])?;
        Ok(task)
    }
    pub fn discard_manual_intent(&self, id: &str) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE swarm_manual_tasks SET started=2 WHERE task_id=?1 AND started=0",
                [id],
            )?;
            Ok(())
        })
    }
}
