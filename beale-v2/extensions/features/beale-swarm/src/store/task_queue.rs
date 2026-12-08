use super::*;
use beale_contracts::swarm::tasks::{
    Admission, Attempt, AttemptStatus, Priority, QueueTask, Task, TaskStatus,
};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_queue_receipts(
 run_id TEXT NOT NULL, parent_agent_id TEXT NOT NULL, operation_id TEXT NOT NULL,
 request TEXT NOT NULL, attempt_id TEXT NOT NULL,
 PRIMARY KEY(run_id,parent_agent_id,operation_id),
 FOREIGN KEY(attempt_id) REFERENCES swarm_task_attempts(id));
CREATE INDEX IF NOT EXISTS swarm_task_admission_time ON swarm_task_attempts(json_extract(document,'$.queued_at_ms'));
";

impl Store {
    /// Admission creates all durable ownership before the allocator can see the
    /// agent. Retry receipt lookup precedes revision and parent-state checks.
    pub fn queue_task(
        &self,
        run_id: &str,
        parent_id: &str,
        operation: &str,
        request: &QueueTask,
    ) -> Result<Admission> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let admission = self.queue_task_on(&tx, run_id, parent_id, operation, request)?;
            tx.commit()?;
            Ok(admission)
        })
    }
    pub(super) fn queue_task_on(
        &self,
        db: &Connection,
        run_id: &str,
        parent_id: &str,
        operation: &str,
        request: &QueueTask,
    ) -> Result<Admission> {
        request.validate().map_err(anyhow::Error::msg)?;
        ensure!(identifier(operation), "invalid task queue operation");
        let encoded = serde_json::to_string(request)?;
        let mut run = read(db, run_id)?;
        let prior: Option<(String,String)> = db.query_row("SELECT request,attempt_id FROM swarm_task_queue_receipts WHERE run_id=?1 AND parent_agent_id=?2 AND operation_id=?3",
                params![run_id,parent_id,operation], |r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((old, id)) = prior {
            ensure!(old == encoded, "task queue identity conflict");
            let document: String = db.query_row(
                "SELECT document FROM swarm_task_attempts WHERE id=?1",
                [id],
                |r| r.get(0),
            )?;
            let attempt: Attempt = serde_json::from_str(&document)?;
            return Ok(Admission {
                task: crate::tasks::read(db, &run.workspace_id, &attempt.task_id)?,
                agent: run
                    .agent(&attempt.agent_id)
                    .cloned()
                    .context("missing task agent")?,
                attempt,
            });
        }
        let mut task = crate::tasks::read(db, &run.workspace_id, &request.task_id)?;
        ensure!(
            task.revision == request.expected_revision,
            "task revision conflict"
        );
        ensure!(
            matches!(
                task.status,
                TaskStatus::Planned | TaskStatus::Failed | TaskStatus::Cancelled
            ),
            "task is already admitted or resolved"
        );
        let active: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain'))",[&task.id],|r|r.get(0))?;
        ensure!(!active, "task has an active or unresolved attempt");
        ensure!(
            run.agents.len() < MAX_AGENTS,
            "Swarm lineage exceeds record limit"
        );
        let parent = run.agent(parent_id).context("parent is outside Swarm")?;
        ensure!(
            !parent.cancel_requested && parent.outcome.is_none() && !parent.status.terminal(),
            "parent is no longer accepting tasks"
        );
        let delegate = Delegate {
            role: request.role.clone(),
            purpose: task.spec.purpose,
            task: task.spec.instructions.clone(),
            allow_subdelegation: true,
        };
        self.flows.get(&run.flow)?.admit(&run, parent, &delegate)?;
        // Structured plan context stays within the existing assignment input
        // envelope. It does not inject provider configuration or authorization.
        let prompt = format!(
            "Planned task ID: {}\nPlanned task: {}\n\n{}\n\nInvalidation condition: {}\nCompletion criteria: {}\nAssess these conditions using recorded evidence. Report results for assessment after the attempt completes. Use swarm_task_status to read the current revision before an invalidation decision; do not claim completion solely because execution ended.",
            task.id,
            task.spec.description,
            task.spec.instructions,
            task.spec.invalidation_condition,
            task.spec.completion_criteria
        );
        let agent = Agent {
            id: Uuid::new_v4().to_string(),
            assignment_id: Uuid::new_v4().to_string(),
            parent_id: Some(parent_id.into()),
            role: request.role.clone(),
            task: prompt,
            purpose: task.spec.purpose,
            allow_subdelegation: true,
            status: AgentStatus::Queued,
            cancel_requested: false,
            outcome: None,
        };
        // Keep FIFO stable through same-millisecond admissions and wall-clock
        // adjustments. The immediate transaction serializes this watermark.
        let last_queued: i64=db.query_row("SELECT max(coalesce((SELECT max(json_extract(document,'$.queued_at_ms')) FROM swarm_task_attempts),0),coalesce((SELECT max(queued_at_ms) FROM swarm_manual_tasks),0))",[],|r|r.get(0))?;
        let queued_at_ms = crate::tasks::now_ms().max(u64::try_from(
            last_queued
                .checked_add(1)
                .context("task queue time overflow")?,
        )?);
        let attempt = Attempt {
            schema_version: beale_contracts::swarm::tasks::SCHEMA_VERSION,
            id: Uuid::new_v4().to_string(),
            task_id: task.id.clone(),
            task_revision: task.revision,
            spec: task.spec.clone(),
            run_id: run_id.into(),
            agent_id: agent.id.clone(),
            assignment_id: agent.assignment_id.clone(),
            status: AttemptStatus::Queued,
            queued_at_ms,
            started_at_ms: None,
            finished_at_ms: None,
            status_reason: None,
        };
        db.execute(
            "INSERT INTO swarm_members VALUES(?1,?2,?3)",
            params![agent.assignment_id, run_id, agent.id],
        )?;
        db.execute(
            "INSERT INTO swarm_task_attempts VALUES(?1,?2,?3,?4,?5,?6,'queued',?7)",
            params![
                attempt.id,
                task.workspace_id,
                task.id,
                run_id,
                agent.id,
                agent.assignment_id,
                serde_json::to_string(&attempt)?
            ],
        )?;
        db.execute(
            "INSERT INTO swarm_task_queue_receipts VALUES(?1,?2,?3,?4,?5)",
            params![run_id, parent_id, operation, encoded, attempt.id],
        )?;
        run.agents.push(agent.clone());
        set_task(db, &mut task, TaskStatus::Queued, None)?;
        save(db, &mut run)?;
        // sync may mark a dependency wait as Blocked, but the admitted
        // attempt and its agent retain their original queued identities.
        let task = crate::tasks::read(db, &run.workspace_id, &task.id)?;
        let saved: String = db.query_row(
            "SELECT document FROM swarm_task_attempts WHERE id=?1",
            [&attempt.id],
            |r| r.get(0),
        )?;
        let attempt = serde_json::from_str(&saved)?;
        Ok(Admission {
            task,
            attempt,
            agent,
        })
    }

    /// Global scheduler order, independent of the run's orchestration policy.
    pub fn dispatch_priority(&self, assignment_id: &str) -> Result<(Priority, u64, String)> {
        self.db.with_connection(|db| {
            let document: Option<String> = db
                .query_row(
                    "SELECT document FROM swarm_task_attempts WHERE assignment_id=?1 OR id=(SELECT attempt_id FROM swarm_task_assessors WHERE assessor_assignment_id=?1)",
                    [assignment_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(document) = document {
                let attempt: Attempt = serde_json::from_str(&document)?;
                Ok((attempt.spec.priority, attempt.queued_at_ms, attempt.id))
            } else {
                Ok((Priority::Normal, 0, assignment_id.into()))
            }
        })
    }
}

pub(super) fn dependencies_ready(db: &Connection, task: &Task) -> Result<bool> {
    for id in &task.spec.depends_on {
        if crate::tasks::read(db, &task.workspace_id, id)?.status != TaskStatus::Completed {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) const DEPENDENCY_WAIT: &str = "Waiting for task dependencies.";
pub(super) const DEPENDENCY_DEAD: &str =
    "A dependency was invalidated and can never complete. Cancel this task or plan a replacement.";
/// Why a task with unfinished dependencies is waiting. An invalidated
/// dependency is terminal and cannot be requeued, so its dependents would
/// otherwise wait forever with no indication.
pub(super) fn dependency_wait_reason(db: &Connection, task: &Task) -> Result<&'static str> {
    for id in &task.spec.depends_on {
        if crate::tasks::read(db, &task.workspace_id, id)?.status == TaskStatus::Invalidated {
            return Ok(DEPENDENCY_DEAD);
        }
    }
    Ok(DEPENDENCY_WAIT)
}
pub(super) fn ready(db: &Connection, run: &Run, agent_id: &str) -> Result<bool> {
    let id: Option<String> = db
        .query_row(
            "SELECT task_id FROM swarm_task_attempts WHERE run_id=?1 AND agent_id=?2",
            params![run.id, agent_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        let task = crate::tasks::read(db, &run.workspace_id, &id)?;
        Ok(super::task_tools::decision(db, &id)?.is_none()
            && matches!(task.status, TaskStatus::Queued | TaskStatus::Blocked)
            && dependencies_ready(db, &task)?)
    } else {
        Ok(true)
    }
}

pub(super) fn sync(db: &Connection, run: &Run) -> Result<()> {
    let mut query = db.prepare("SELECT document FROM swarm_task_attempts WHERE run_id=?1 AND status IN ('queued','dispatching','running','uncertain')")?;
    let rows = query
        .query_map([&run.id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for document in rows {
        let mut attempt: Attempt = serde_json::from_str(&document)?;
        let agent = run
            .agent(&attempt.agent_id)
            .context("task attempt agent missing")?;
        let mut task = crate::tasks::read(db, &run.workspace_id, &attempt.task_id)?;
        let (status, mut task_status, mut reason) = match agent.status {
            AgentStatus::Queued if !dependencies_ready(db, &task)? => (
                AttemptStatus::Queued,
                TaskStatus::Blocked,
                Some(dependency_wait_reason(db, &task)?),
            ),
            AgentStatus::Queued => (AttemptStatus::Queued, TaskStatus::Queued, None),
            AgentStatus::Dispatching => (AttemptStatus::Dispatching, TaskStatus::Queued, None),
            AgentStatus::Running | AgentStatus::Joining => {
                (AttemptStatus::Running, TaskStatus::Running, None)
            }
            AgentStatus::Uncertain => (
                AttemptStatus::Uncertain,
                TaskStatus::Blocked,
                Some("Execution outcome is uncertain; reconciliation is required."),
            ),
            AgentStatus::Completed => (
                AttemptStatus::Completed,
                TaskStatus::Blocked,
                Some("Execution completed; completion criteria need assessment."),
            ),
            AgentStatus::Failed => (
                AttemptStatus::Failed,
                TaskStatus::Failed,
                Some("Agent execution failed."),
            ),
            AgentStatus::Cancelled => (
                AttemptStatus::Cancelled,
                TaskStatus::Cancelled,
                Some(if attempt.started_at_ms.is_none() {
                    "Cancelled before execution started."
                } else {
                    "Agent execution was cancelled."
                }),
            ),
        };
        if status == AttemptStatus::Completed
            && matches!(
                task.origin,
                beale_contracts::swarm::tasks::Origin::Assessment { .. }
            )
        {
            if super::task_assessments::resolved(db, &task)? {
                task_status = TaskStatus::Completed;
                reason = Some("Assessment finished; the source task is resolved.");
            } else {
                task_status = TaskStatus::Failed;
                reason = Some(
                    "Assessment finished without resolving the source task. Requeue the assessment to retry.",
                );
            }
        }
        if matches!(status, AttemptStatus::Running)
            && agent.outcome.is_none()
            && attempt.started_at_ms.is_none()
        {
            attempt.started_at_ms = Some(crate::tasks::now_ms());
        }
        if status.terminal() {
            attempt.finished_at_ms = Some(crate::tasks::now_ms());
        }
        attempt.status = status;
        attempt.status_reason = reason.map(str::to_owned);
        let encoded = serde_json::to_string(&attempt)?;
        if encoded != document {
            db.execute(
                "UPDATE swarm_task_attempts SET status=?2,document=?3 WHERE id=?1",
                params![
                    attempt.id,
                    serde_json::to_value(status)?
                        .as_str()
                        .context("invalid attempt status")?,
                    encoded
                ],
            )?;
        }
        if let Some(decision) = super::task_tools::decision(db, &task.id)? {
            ensure!(
                decision.request.decision
                    == beale_contracts::swarm::tasks::DecisionKind::Invalidate,
                "active attempt has a completion decision"
            );
            set_task(
                db,
                &mut task,
                if status.terminal() {
                    TaskStatus::Invalidated
                } else {
                    TaskStatus::Blocked
                },
                Some(if status.terminal() {
                    decision.request.reason
                } else {
                    "Invalidation recorded; waiting for execution cancellation and reconciliation."
                        .into()
                }),
            )?;
        } else {
            set_task(db, &mut task, task_status, reason.map(str::to_owned))?;
        }
    }
    Ok(())
}
pub(super) fn set_task(
    db: &Connection,
    task: &mut Task,
    status: TaskStatus,
    reason: Option<String>,
) -> Result<()> {
    if task.status == status && task.status_reason == reason {
        return Ok(());
    }
    task.status = status;
    task.status_reason = reason;
    task.revision = task
        .revision
        .checked_add(1)
        .context("task revision overflow")?;
    task.updated_at_ms = crate::tasks::now_ms().max(task.updated_at_ms);
    db.execute(
        "UPDATE swarm_task_records SET document=?3 WHERE workspace_id=?1 AND id=?2",
        params![task.workspace_id, task.id, serde_json::to_string(task)?],
    )?;
    Ok(())
}
