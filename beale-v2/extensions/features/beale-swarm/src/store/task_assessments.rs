//! Compatibility for previously scheduled assessment tasks and decision scope.
use super::*;
use beale_contracts::swarm::tasks::*;

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_assessments(
 source_attempt_id TEXT PRIMARY KEY REFERENCES swarm_task_attempts(id),
 task_id TEXT NOT NULL UNIQUE REFERENCES swarm_task_records(id));
";

fn latest(db: &Connection, task: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT id FROM swarm_task_attempts WHERE task_id=?1 ORDER BY rowid DESC LIMIT 1",
            [task],
            |r| r.get(0),
        )
        .optional()?)
}
/// An assessment can report success only after its exact source is resolved.
pub(super) fn resolved(db: &Connection, task: &Task) -> Result<bool> {
    let Origin::Assessment {
        task_id,
        attempt_id,
    } = &task.origin
    else {
        return Ok(false);
    };
    let source = crate::tasks::read(db, &task.workspace_id, task_id)?;
    Ok(matches!(
        source.status,
        TaskStatus::Completed | TaskStatus::Invalidated
    ) && latest(db, task_id)?.as_deref() == Some(attempt_id))
}
/// An assessment actor may decide only the attempt it was assigned to review.
pub(super) fn validate_decision(
    db: &Connection,
    run: &str,
    actor: &str,
    target: &str,
) -> Result<()> {
    let source: Option<(String, String)> = db.query_row(
        "SELECT a.task_id,s.attempt_id FROM swarm_task_assessors s JOIN swarm_task_attempts a ON a.id=s.attempt_id WHERE s.run_id=?1 AND s.assessor_agent_id=?2",
        params![run,actor], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((task_id, attempt_id)) = source {
        ensure!(
            target == task_id && latest(db, &task_id)?.as_deref() == Some(&attempt_id),
            "assessor target attempt changed"
        );
    }
    let document:Option<String>=db.query_row("SELECT t.document FROM swarm_task_attempts a JOIN swarm_task_records t ON t.id=a.task_id WHERE a.run_id=?1 AND a.agent_id=?2",params![run,actor],|r|r.get(0)).optional()?;
    if let Some(document) = document {
        let task: Task = serde_json::from_str(&document)?;
        if let Origin::Assessment {
            task_id,
            attempt_id,
        } = &task.origin
        {
            ensure!(
                target == task_id && latest(db, task_id)?.as_deref() == Some(attempt_id),
                "assessment target attempt changed"
            );
        }
    }
    Ok(())
}
impl Store {
    pub fn assessment_obsolete(&self, task: &Task) -> Result<bool> {
        self.db.with_connection(|db| {
            let Origin::Assessment {
                task_id,
                attempt_id,
            } = &task.origin
            else {
                return Ok(false);
            };
            let source = crate::tasks::read(db, &task.workspace_id, task_id)?;
            Ok(matches!(
                source.status,
                TaskStatus::Completed | TaskStatus::Invalidated
            ) || latest(db, task_id)?.as_deref() != Some(attempt_id))
        })
    }
    /// The host releases any pending startup reservation before retiring it.
    pub fn retire_assessment(&self, job: &ManualTask) -> Result<()> {
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM swarm_manual_tasks WHERE task_id=?1 AND run_id=?2 AND started=0)",params![job.task.id,job.run_id],|r|r.get(0))?;
            if current {
                let mut task=crate::tasks::read(&tx,&job.task.workspace_id,&job.task.id)?;
                task_queue::set_task(&tx,&mut task,TaskStatus::Cancelled,Some("Assessment no longer needed; the source task was resolved or superseded.".into()))?;
                tx.execute("UPDATE swarm_manual_tasks SET started=2 WHERE task_id=?1",[&task.id])?;
            }
            tx.commit()?;Ok(())
        })
    }
}
