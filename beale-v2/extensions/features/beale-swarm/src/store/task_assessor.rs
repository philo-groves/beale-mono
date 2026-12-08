//! Durable, context-isolated assessors for completed task worker segments.
use super::*;
use beale_contracts::swarm::tasks::{Attempt, AttemptStatus, Origin, Task, TaskStatus};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_assessors(
 source_assignment_id TEXT NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 3),
 attempt_id TEXT NOT NULL REFERENCES swarm_task_attempts(id),
 run_id TEXT NOT NULL, worker_agent_id TEXT NOT NULL,
 assessor_agent_id TEXT NOT NULL UNIQUE, assessor_assignment_id TEXT NOT NULL UNIQUE,
 PRIMARY KEY(source_assignment_id,ordinal),
 FOREIGN KEY(run_id,worker_agent_id) REFERENCES swarm_members(run_id,agent_id),
 FOREIGN KEY(run_id,assessor_agent_id) REFERENCES swarm_members(run_id,agent_id));
";

/// Assessor feedback rounds one attempt may go through before it fails.
pub const MAX_FEEDBACK_ROUNDS: u32 = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssessorFeedback {
    pub run_id: String,
    pub worker_agent_id: String,
    pub source_assignment_id: String,
    pub answer: String,
}

impl Store {
    pub fn assessor_obsolete(&self, run_id: &str, agent_id: &str) -> Result<bool> {
        self.db.with_connection(|db| {
            let source: Option<(String, String, String)> = db.query_row(
                "SELECT t.document,a.assignment_id,s.source_assignment_id FROM swarm_task_assessors s
                 JOIN swarm_task_attempts a ON a.id=s.attempt_id
                 JOIN swarm_task_records t ON t.id=a.task_id
                 WHERE s.run_id=?1 AND s.assessor_agent_id=?2",
                params![run_id,agent_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let Some((document, current_assignment, source_assignment)) = source else {
                return Ok(false);
            };
            let task: Task = serde_json::from_str(&document)?;
            Ok(current_assignment != source_assignment
                || matches!(task.status, TaskStatus::Completed | TaskStatus::Invalidated | TaskStatus::Failed)
                || task_tools::decision(db, &task.id)?.is_some())
        })
    }

    /// Reconcile completed worker segments after restart. A source assignment
    /// receives at most one assessor; subsequent worker turns have new IDs.
    pub fn schedule_task_assessors(&self, enabled_workspaces: &[String]) -> Result<()> {
        self.db.with_connection(|db| {
            let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let candidates = {
                let mut query = tx.prepare("SELECT a.document,t.document FROM swarm_task_attempts a
                  JOIN swarm_task_records t ON t.id=a.task_id
                  WHERE a.status='completed' AND json_extract(t.document,'$.status')='blocked'
                  AND json_extract(t.document,'$.origin.kind')<>'assessment'
                  AND a.rowid=(SELECT max(b.rowid) FROM swarm_task_attempts b WHERE b.task_id=a.task_id)
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_decisions d WHERE d.task_id=a.task_id)
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_assessments legacy WHERE legacy.source_attempt_id=a.id)
                  ORDER BY a.rowid")?;
                query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            // One unschedulable candidate must not prevent assessment of the
            // others. Each candidate commits or rolls back on its own.
            let mut failure = None;
            for (attempt_document, task_document) in candidates {
                let tx = tx.savepoint()?;
                let scheduled = (|| -> Result<()> {
                let attempt: Attempt = serde_json::from_str(&attempt_document)?;
                let mut task: Task = serde_json::from_str(&task_document)?;
                if !enabled_workspaces.contains(&task.workspace_id) { return Ok(()); }
                if attempt.status != AttemptStatus::Completed || !matches!(task.origin, Origin::Operator | Origin::Agent { .. }) {
                    return Ok(());
                }
                let mut run = read(&tx, &attempt.run_id)?;
                let prior: Option<(String, u32)> = tx.query_row(
                    "SELECT assessor_agent_id,ordinal FROM swarm_task_assessors WHERE source_assignment_id=?1 ORDER BY ordinal DESC LIMIT 1",
                    [&attempt.assignment_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
                let ordinal = if let Some((assessor_id, ordinal)) = prior {
                    let assessor = run.agent(&assessor_id).context("task assessor missing")?;
                    // Cancellation is sticky: a cancelled assessor is never
                    // replaced, so a cancelled run cannot resume this task.
                    if assessor.status == AgentStatus::Cancelled {
                        task_queue::set_task(&tx, &mut task, TaskStatus::Cancelled,
                            Some("Task assessment was cancelled before a decision; requeue the task to retry.".into()))?;
                        return Ok(());
                    }
                    if assessor.status != AgentStatus::Failed {
                        return Ok(());
                    }
                    if ordinal >= 3 {
                        task_queue::set_task(&tx, &mut task, TaskStatus::Failed,
                            Some("Task assessment failed after three attempts; requeue the task to retry.".into()))?;
                        return Ok(());
                    }
                    ordinal + 1
                } else { 1 };
                let worker = run.agent(&attempt.agent_id).context("task worker missing")?;
                ensure!(worker.assignment_id == attempt.assignment_id && worker.status == AgentStatus::Completed
                    && worker.outcome.as_ref().is_some_and(|outcome| outcome.ending == Ending::Answer),
                    "task worker is not ready for assessment");
                if run.agents.len() >= MAX_AGENTS {
                    task_queue::set_task(&tx, &mut task, TaskStatus::Failed,
                        Some("Task assessment reached the run's agent limit; requeue the task to retry.".into()))?;
                    return Ok(());
                }
                let assessor = Agent {
                    id: Uuid::new_v4().to_string(),
                    assignment_id: Uuid::new_v4().to_string(),
                    parent_id: Some(worker.id.clone()),
                    role: "task-assessor".into(),
                    task: format!("Independently assess task {} after attempt {}. First inspect the plan, criteria, evidence and worker report through swarm_task_status. Complete or invalidate the task only if the recorded evidence supports that decision. If more work is needed, answer with specific missing evidence and next checks. Do not create a task or delegate work.", task.id, attempt.id),
                    purpose: task.spec.purpose,
                    allow_subdelegation: false,
                    status: AgentStatus::Queued,
                    cancel_requested: false,
                    outcome: None,
                };
                run.agents.push(assessor.clone());
                tx.execute("INSERT INTO swarm_members VALUES(?1,?2,?3)",
                    params![assessor.assignment_id, run.id, assessor.id])?;
                tx.execute("INSERT INTO swarm_task_assessors VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![attempt.assignment_id, ordinal, attempt.id, run.id, attempt.agent_id,
                        assessor.id, assessor.assignment_id])?;
                save(&tx, &mut run)
                })();
                match scheduled {
                    Ok(()) => tx.commit()?,
                    Err(error) => {
                        drop(tx);
                        failure.get_or_insert(error);
                    }
                }
            }
            tx.commit()?;
            failure.map_or(Ok(()), Err)
        })
    }

    /// Ends an assessment that keeps asking the same worker for more work
    /// without ever deciding. Returns true when the task was failed instead of
    /// being continued again; it can then be requeued.
    pub fn fail_exhausted_assessment(&self, feedback: &AssessorFeedback) -> Result<bool> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let row: Option<(String, String)> = tx
                .query_row(
                    "SELECT a.id,t.document FROM swarm_task_attempts a
                     JOIN swarm_task_records t ON t.id=a.task_id
                     WHERE a.assignment_id=?1 AND a.run_id=?2",
                    params![feedback.source_assignment_id, feedback.run_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((attempt_id, document)) = row else {
                return Ok(false);
            };
            let rounds: u32 = tx.query_row(
                "SELECT count(*) FROM swarm_task_continuations WHERE attempt_id=?1",
                [&attempt_id],
                |r| r.get(0),
            )?;
            if rounds < MAX_FEEDBACK_ROUNDS {
                return Ok(false);
            }
            let mut task: Task = serde_json::from_str(&document)?;
            if task.status != TaskStatus::Blocked {
                return Ok(false);
            }
            task_queue::set_task(
                &tx,
                &mut task,
                TaskStatus::Failed,
                Some(format!(
                    "Task assessment asked for more work {MAX_FEEDBACK_ROUNDS} times without a decision; requeue the task to retry."
                )),
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Only a settled assessor answer with no decision can ask the same worker
    /// to continue. The continuation receipt makes a repeated scan harmless.
    pub fn pending_assessor_feedback(&self) -> Result<Vec<AssessorFeedback>> {
        self.db.with_connection(|db| {
            let mut query = db.prepare("SELECT s.source_assignment_id,s.run_id,s.worker_agent_id,s.assessor_agent_id,t.document,a.document
                FROM swarm_task_assessors s JOIN swarm_task_attempts a ON a.id=s.attempt_id
                JOIN swarm_task_records t ON t.id=a.task_id
                WHERE a.assignment_id=s.source_assignment_id AND a.status='completed'
                  AND s.ordinal=(SELECT max(other.ordinal) FROM swarm_task_assessors other WHERE other.source_assignment_id=s.source_assignment_id)
                  AND json_extract(t.document,'$.status')='blocked'
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_decisions d WHERE d.task_id=a.task_id)
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_continuations c WHERE c.source_assignment_id=s.source_assignment_id)")?;
            let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?,r.get::<_, String>(5)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut result = Vec::new();
            for (source, run_id, worker_id, assessor_id, task_document, attempt_document) in rows {
                let task: Task = serde_json::from_str(&task_document)?;
                let attempt: Attempt = serde_json::from_str(&attempt_document)?;
                if task.status != TaskStatus::Blocked || attempt.status != AttemptStatus::Completed {
                    continue;
                }
                let run = read(db, &run_id)?;
                let assessor = run.agent(&assessor_id).context("task assessor missing")?;
                if assessor.status != AgentStatus::Completed {
                    continue;
                }
                let Some(outcome) = &assessor.outcome else { continue; };
                if outcome.ending != Ending::Answer { continue; }
                result.push(AssessorFeedback {
                    run_id,
                    worker_agent_id: worker_id,
                    source_assignment_id: source,
                    answer: outcome.answer.clone(),
                });
            }
            Ok(result)
        })
    }
}
