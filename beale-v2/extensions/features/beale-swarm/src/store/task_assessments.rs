//! Harness-owned assessment tasks. A durable source-attempt link prevents loops
//! and duplicate scheduling after interruption; no model can request exemption.
use super::*;
use beale_contracts::{runner::Purpose, swarm::tasks::*};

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
    /// Reconcile persisted completions, including those committed before a host
    /// restart or upgrade. Task, source link and startup intent commit together.
    pub fn schedule_task_assessments(&self) -> Result<()> {
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let rows={
                let mut q=tx.prepare("SELECT t.document,a.document,r.session_id FROM swarm_task_records t
                  JOIN swarm_task_attempts a ON a.task_id=t.id JOIN swarm_runs r ON r.id=a.run_id
                  WHERE a.status='completed' AND json_extract(t.document,'$.status')='blocked'
                  AND json_extract(t.document,'$.origin.kind')<>'assessment'
                  AND a.rowid=(SELECT max(b.rowid) FROM swarm_task_attempts b WHERE b.task_id=t.id)
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_decisions d WHERE d.task_id=t.id)
                  AND NOT EXISTS(SELECT 1 FROM swarm_task_assessments s WHERE s.source_attempt_id=a.id)
                  ORDER BY a.rowid")?;
                q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<Result<Vec<_>,_>>()?
            };
            for (document,attempt,session) in rows {
                let source:Task=serde_json::from_str(&document)?;
                let attempt:Attempt=serde_json::from_str(&attempt)?;
                let saved:Option<Option<String>>=tx.query_row("SELECT cluster_id FROM swarm_task_compute WHERE task_id=?1",[&source.id],|r|r.get(0)).optional()?;
                let cluster=match saved {
                    Some(value)=>value,
                    None=> {let selection=beale_storage::compute::session_selection(&tx,&session)?;
                        match source.spec.purpose {Purpose::Discovery=>selection.discovery,Purpose::Validation=>selection.validation}.map(|id|id.to_string())}
                };
                let origin=Origin::Assessment {task_id:source.id.clone(),attempt_id:attempt.id.clone()};
                let spec=TaskSpec {
                    description:format!("Assess task: {}",source.spec.description.chars().take(56).collect::<String>()),
                    instructions:format!("Assess task {} after completed attempt {}. Use swarm_task_status to read its current plan, criteria, revision, decisions and attempt reports; follow next_after_id pages to find this exact attempt. Inspect the referenced evidence. If already resolved, report that and stop. Otherwise call swarm_task_complete or swarm_task_invalidate on the ORIGINAL task at its current revision: complete only when its completion criteria are met, or invalidate only when its invalidation condition is supported. Include a reason and supporting references. If neither decision is justified, explain the missing evidence and stop without inventing a verdict. Do not decide this assessment task or create a replacement assessment; the harness settles it automatically. Assess conclusions against the workspace domain standards; a worker report alone does not establish them.",source.id,attempt.id),
                    invalidation_condition:"The source task has already been resolved or this attempt is no longer current.".into(),
                    completion_criteria:"The source task has a recorded completion or invalidation decision for the reviewed attempt.".into(),
                    priority:source.spec.priority,purpose:source.spec.purpose,depends_on:vec![],
                };
                spec.validate().map_err(anyhow::Error::msg)?;
                let operation=Uuid::new_v4().to_string();
                let request=serde_json::to_string(&(&origin,&spec))?;
                let mut task=crate::tasks::create_on(&tx,&source.workspace_id,&operation,origin,spec,&request)?;
                tx.execute("INSERT INTO swarm_task_assessments VALUES(?1,?2)",params![attempt.id,task.id])?;
                tx.execute("INSERT INTO swarm_task_compute VALUES(?1,?2)",params![task.id,cluster])?;
                let last:i64=tx.query_row("SELECT max(coalesce((SELECT max(queued_at_ms) FROM swarm_manual_tasks),0),coalesce((SELECT max(json_extract(document,'$.queued_at_ms')) FROM swarm_task_attempts),0))",[],|r|r.get(0))?;
                let queued=crate::tasks::now_ms().max(u64::try_from(last.checked_add(1).context("queue time overflow")?)?);
                tx.execute("INSERT INTO swarm_manual_tasks(task_id,run_id,session_id,agent_id,attempt_id,queued_at_ms) VALUES(?1,?2,?3,?4,?5,?6)",params![task.id,Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),i64::try_from(queued)?])?;
                task_queue::set_task(&tx,&mut task,TaskStatus::Queued,Some("Waiting for harness allocation.".into()))?;
            }
            tx.commit()?;Ok(())
        })
    }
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
