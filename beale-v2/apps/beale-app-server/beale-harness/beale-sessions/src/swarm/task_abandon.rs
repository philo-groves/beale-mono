//! Operator settlement of a dispatched execution that can no longer finish.
//!
//! A lost guest process, an expired lease, an operation left indeterminate by a
//! host restart, or an unacknowledged Stop each leave an assignment unresolved.
//! Abandoning records it as interrupted so the ordinary reconciliation pass
//! fails the attempt, releases its capacity and makes the task requeueable. It
//! never starts replacement work and does not claim the guest process stopped:
//! the fenced lease only guarantees that process can commit nothing further.
use super::*;
use beale_contracts::swarm::tasks::{
    Task,
    client::abandon::{Abandoned, Request},
};
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

pub const MIGRATION: &str = "
CREATE TABLE swarm_task_abandon_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id));
";

/// The dispatched, unfinished assignment of the task's active attempt when it
/// is stuck: its outcome is uncertain, or cancellation was requested and the
/// execution has not acknowledged it.
pub(super) fn stuck_assignment(db: &Connection, task: &Task, now: u64) -> Result<Option<String>> {
    let attempt: Option<(String, String, String)> = db
        .query_row(
            "SELECT assignment_id,run_id,agent_id FROM swarm_task_attempts WHERE task_id=?1
             AND status IN ('queued','dispatching','running','uncertain')",
            [&task.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((assignment, run_id, agent_id)) = attempt else {
        return Ok(None);
    };
    let Some(uncertain) = crate::runner::Journal::unfinished_on(db, &assignment, now)? else {
        return Ok(None);
    };
    if uncertain {
        return Ok(Some(assignment));
    }
    let document: String = db.query_row(
        "SELECT document FROM swarm_runs WHERE id=?1",
        [&run_id],
        |r| r.get(0),
    )?;
    let run: Run = serde_json::from_str(&document)?;
    Ok(run
        .agent(&agent_id)
        .is_some_and(|agent| agent.cancel_requested)
        .then_some(assignment))
}
impl Service {
    pub(super) fn task_abandonment_exists(&self, workspace: &str, operation: &str) -> Result<bool> {
        self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_task_abandon_receipts WHERE workspace_id=?1 AND operation_id=?2)",
                params![workspace, operation],
                |r| r.get(0),
            )?)
        })
    }
    pub(super) async fn abandon_task(&self, request: &Request) -> Result<Abandoned> {
        request.validate().map_err(anyhow::Error::msg)?;
        let _scheduler = self.scheduler.lock().await;
        let _dispatch = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let receipt: Option<String> = tx
                .query_row(
                    "SELECT document FROM swarm_task_abandon_receipts WHERE workspace_id=?1 AND operation_id=?2",
                    params![request.workspace_id, request.operation_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(receipt) = receipt {
                let response: Abandoned = serde_json::from_str(&receipt)?;
                response.validate(request).map_err(anyhow::Error::msg)?;
                return Ok(response);
            }
            let task = task_compute::task(&tx, &request.workspace_id, &request.task_id)?;
            ensure!(
                task.revision == request.expected_revision,
                "task changed since it was inspected"
            );
            let now = crate::runner::now();
            let assignment_id = stuck_assignment(&tx, &task, now)?
                .context("task execution is not abandonable")?;
            crate::runner::Journal::abandon_on(
                &tx,
                &assignment_id,
                now,
                "The operator abandoned this execution because its outcome could not be established.",
            )?;
            let response = Abandoned {
                request: request.clone(),
                assignment_id,
            };
            response.validate(request).map_err(anyhow::Error::msg)?;
            tx.execute(
                "INSERT INTO swarm_task_abandon_receipts VALUES(?1,?2,?3)",
                params![
                    request.workspace_id,
                    request.operation_id,
                    serde_json::to_string(&response)?
                ],
            )?;
            tx.commit()?;
            Ok(response)
        })
    }
}
