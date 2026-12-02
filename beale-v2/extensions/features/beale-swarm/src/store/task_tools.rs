//! Model assessments remain durable intents. Only the harness executes Stop or
//! dispatch, and an invalidation never resolves an uncertain guest operation.
use super::*;
use beale_contracts::swarm::tasks::*;

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_decisions(
 task_id TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL,
 operation_id TEXT NOT NULL, request TEXT NOT NULL, document TEXT NOT NULL CHECK(json_valid(document)),
 UNIQUE(run_id,agent_id,operation_id),
 FOREIGN KEY(task_id) REFERENCES swarm_task_records(id),
 FOREIGN KEY(run_id,agent_id) REFERENCES swarm_members(run_id,agent_id));
";

pub(super) fn decision(db: &Connection, task_id: &str) -> Result<Option<DecisionRecord>> {
    let document: Option<String> = db
        .query_row(
            "SELECT document FROM swarm_task_decisions WHERE task_id=?1",
            [task_id],
            |r| r.get(0),
        )
        .optional()?;
    document
        .map(|document| Ok(serde_json::from_str(&document)?))
        .transpose()
}

impl Store {
    /// Counts and a bounded summary page share one read transaction. Workspace
    /// membership is supplied by the host registry, never chosen by the client.
    pub fn task_sidebar(
        &self,
        workspaces: &[String],
        request: &client::sidebar::Request,
    ) -> Result<client::sidebar::Response> {
        use client::sidebar::*;
        request.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            workspaces.iter().all(|id| identifier(id)),
            "invalid sidebar workspaces"
        );
        let scope = serde_json::to_string(workspaces)?;
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let mut counts = Counts::default();
            let mut query = tx.prepare("SELECT json_extract(document,'$.status'),count(*) FROM swarm_task_records WHERE workspace_id IN (SELECT value FROM json_each(?1)) GROUP BY json_extract(document,'$.status')")?;
            let rows = query.query_map([&scope], |row|Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
            for (status,count) in rows {
                let count = u64::try_from(count)?;
                let status: TaskStatus = serde_json::from_value(serde_json::Value::String(status))?;
                match Filter::from(status) { Filter::Queued=>counts.queued+=count,Filter::Working=>counts.working+=count,Filter::Waiting=>counts.waiting+=count,Filter::Done=>counts.done+=count }
            }
            let statuses: &[&str] = match request.filter { Filter::Queued=>&["planned","queued"],Filter::Working=>&["running"],Filter::Waiting=>&["blocked"],Filter::Done=>&["completed","failed","cancelled","invalidated"] };
            let mut query = tx.prepare("SELECT document FROM swarm_task_records WHERE workspace_id IN (SELECT value FROM json_each(?1)) AND json_extract(document,'$.status') IN (SELECT value FROM json_each(?2)) AND (?3 IS NULL OR json_extract(document,'$.created_at_ms')<?3 OR (json_extract(document,'$.created_at_ms')=?3 AND id>?4)) ORDER BY json_extract(document,'$.created_at_ms') DESC,id LIMIT ?5")?;
            let rows = query.query_map(params![scope,serde_json::to_string(statuses)?,request.after.as_ref().map(|cursor|i64::try_from(cursor.created_at_ms)).transpose()?,request.after.as_ref().map(|cursor|cursor.id.as_str()),request.limit+1], |row|row.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            let summaries: Vec<Summary> = rows.into_iter().map(|document| {
                let task: Task = serde_json::from_str(&document)?;
                Ok(Summary { id:task.id,workspace_id:task.workspace_id,description:task.spec.description,status:task.status,created_at_ms:task.created_at_ms })
            }).collect::<Result<_>>()?;
            let mut tasks: Vec<Summary> = Vec::new();
            let mut bytes=0;
            let mut next=None;
            for task in summaries {
                let size=serde_json::to_vec(&task)?.len();
                if tasks.len()==request.limit as usize || bytes+size > MAX_BYTES-4096 {
                    next=tasks.last().map(Summary::cursor);break;
                }
                bytes+=size;tasks.push(task);
            }
            let response = Response {version:client::VERSION,counts,tasks,next};
            response.validate(request).map_err(anyhow::Error::msg)?;
            Ok(response)
        })
    }
    pub fn decide_task(
        &self,
        run_id: &str,
        actor: &str,
        operation: &str,
        request: &DecideTask,
    ) -> Result<DecisionResult> {
        request.validate().map_err(anyhow::Error::msg)?;
        ensure!(identifier(operation), "invalid task decision operation");
        let encoded = serde_json::to_string(request)?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let caller = read(&tx, run_id)?;
            ensure!(caller.agent(actor).is_some(), "task decision actor is outside run");
            let mut task = crate::tasks::read(&tx, &caller.workspace_id, &request.task_id)?;
            let prior: Option<String> = tx.query_row(
                "SELECT request FROM swarm_task_decisions WHERE run_id=?1 AND agent_id=?2 AND operation_id=?3",
                params![run_id,actor,operation], |r|r.get(0)).optional()?;
            if let Some(prior) = prior {
                ensure!(prior == encoded, "task decision identity conflict");
                return Ok(DecisionResult { task, decision: decision(&tx, &request.task_id)?.context("missing task decision")? });
            }
            super::task_assessments::validate_decision(&tx,run_id,actor,&request.task_id)?;
            ensure!(task.revision == request.expected_revision, "task revision conflict");
            ensure!(!matches!(task.status, TaskStatus::Completed | TaskStatus::Invalidated), "task is already resolved");
            ensure!(decision(&tx, &task.id)?.is_none(), "task already has a decision");
            let active: Option<(String,String)> = tx.query_row(
                "SELECT run_id,agent_id FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain')",
                [&task.id], |r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if request.decision == DecisionKind::Complete {
                let latest: Option<String> = tx.query_row("SELECT status FROM swarm_task_attempts WHERE task_id=?1 ORDER BY rowid DESC LIMIT 1", [&task.id], |r|r.get(0)).optional()?;
                ensure!(active.is_none() && task.status == TaskStatus::Blocked && latest.as_deref() == Some("completed"), "task execution has not completed");
            }
            let record = DecisionRecord { request: request.clone(), origin: Origin::Agent { run_id: run_id.into(), agent_id: actor.into() }, recorded_at_ms: crate::tasks::now_ms() };
            tx.execute("INSERT INTO swarm_task_decisions VALUES(?1,?2,?3,?4,?5,?6)",
                params![task.id,run_id,actor,operation,encoded,serde_json::to_string(&record)?])?;
            if let Some((owner, target)) = active {
                let mut run = read(&tx, &owner)?;
                ensure!(run.workspace_id == caller.workspace_id, "task execution workspace mismatch");
                let ids: Vec<_> = run.agents.iter().filter(|agent| run.contains_descendant(&target, &agent.id)).map(|agent| agent.id.clone()).collect();
                for agent in &mut run.agents {
                    if ids.contains(&agent.id) && !agent.status.terminal() { agent.cancel_requested = true; }
                }
                // Cancellation intent, assessment and task state commit together.
                // save synchronizes the pending invalidation without freeing it.
                save(&tx, &mut run)?;
                task = crate::tasks::read(&tx, &caller.workspace_id, &request.task_id)?;
            } else {
                task_queue::set_task(&tx, &mut task,
                    if request.decision == DecisionKind::Complete { TaskStatus::Completed } else { TaskStatus::Invalidated },
                    Some(request.reason.clone()))?;
            }
            tx.commit()?;
            Ok(DecisionResult { task, decision: record })
        })
    }

    /// A bounded, consistent workspace observation, including reports from prior
    /// runs. No host configuration or unrelated lineage members are returned.
    pub fn task_status(&self, workspace: &str, request: &TaskQuery) -> Result<TaskObservation> {
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            Self::task_status_on(&tx, workspace, request)
        })
    }
    /// Allows host metadata to share the same read snapshot as the task page.
    pub fn task_status_on(
        tx: &Connection,
        workspace: &str,
        request: &TaskQuery,
    ) -> Result<TaskObservation> {
        request.validate().map_err(anyhow::Error::msg)?;
        ensure!(identifier(workspace), "invalid workspace");
        if request.task_id.is_empty() {
            let mut query = tx.prepare("SELECT document FROM swarm_task_records WHERE workspace_id=?1 AND id>?2 ORDER BY id LIMIT ?3")?;
            let rows = query
                .query_map(
                    params![workspace, request.after_id, request.limit + 1],
                    |r| r.get::<_, String>(0),
                )?
                .collect::<Result<Vec<_>, _>>()?;
            let mut tasks: Vec<Task> = Vec::new();
            let mut bytes = 0;
            let mut next_after_id = None;
            for row in rows {
                let task: Task = serde_json::from_str(&row)?;
                let size = serde_json::to_vec(&task)?.len();
                if tasks.len() == request.limit as usize || bytes + size > 1000 * 1024 {
                    ensure!(!tasks.is_empty(), "task observation exceeds limit");
                    next_after_id = tasks.last().map(|task| task.id.clone());
                    break;
                }
                bytes += size;
                tasks.push(task);
            }
            return Ok(TaskObservation::List {
                tasks,
                next_after_id,
            });
        }
        let task = crate::tasks::read(tx, workspace, &request.task_id)?;
        let decision = decision(tx, &task.id)?;
        let mut query = tx.prepare("SELECT document FROM swarm_task_attempts WHERE workspace_id=?1 AND task_id=?2 AND id>?3 ORDER BY id LIMIT ?4")?;
        let rows = query
            .query_map(
                params![workspace, task.id, request.after_id, request.limit + 1],
                |r| r.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let mut attempts: Vec<AttemptObservation> = Vec::new();
        // Leave envelope headroom and include JSON escaping in the budget.
        let mut bytes = serde_json::to_vec(&(&task, &decision))?.len();
        let mut next_after_id = None;
        for document in rows {
            let attempt: Attempt = serde_json::from_str(&document)?;
            let run = read(tx, &attempt.run_id)?;
            let outcome = run
                .agent(&attempt.agent_id)
                .context("task agent missing")?
                .outcome
                .clone();
            let item = AttemptObservation { attempt, outcome };
            let size = serde_json::to_vec(&item)?.len();
            if attempts.len() == request.limit as usize || bytes + size > 1000 * 1024 {
                ensure!(!attempts.is_empty(), "task observation exceeds limit");
                next_after_id = attempts.last().map(|item| item.attempt.id.clone());
                break;
            }
            bytes += size;
            attempts.push(item);
        }
        Ok(TaskObservation::Detail {
            task: Box::new(task),
            attempts,
            decision,
            next_after_id,
        })
    }
}
