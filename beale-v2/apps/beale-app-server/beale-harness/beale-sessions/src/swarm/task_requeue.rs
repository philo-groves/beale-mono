//! Fresh operator startup admission without an active parent, preserving history.
use super::*;
use beale_contracts::swarm::tasks::{
    Task, TaskStatus,
    client::requeue::{Request, Requeued},
};
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

pub(super) fn eligible(db: &Connection, task: &Task) -> Result<bool> {
    if !matches!(task.status, TaskStatus::Cancelled | TaskStatus::Failed) {
        return Ok(false);
    }
    let blocked:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_decisions WHERE task_id=?1)
        OR EXISTS(SELECT 1 FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain'))
        OR EXISTS(SELECT 1 FROM swarm_manual_tasks WHERE task_id=?1 AND started=0)
        OR EXISTS(SELECT 1 FROM runner_assignments r WHERE r.completed=0 AND r.id IN (
            SELECT assignment_id FROM swarm_task_attempts WHERE task_id=?1 UNION SELECT run_id FROM swarm_manual_tasks WHERE task_id=?1))",[&task.id],|r|r.get(0))?;
    Ok(!blocked)
}
impl Service {
    pub(super) fn task_requeue_exists(&self, workspace: &str, operation: &str) -> Result<bool> {
        self.db.with_connection(|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_requeue_receipts WHERE workspace_id=?1 AND operation_id=?2)",params![workspace,operation],|r|r.get(0))?))
    }
    pub(super) async fn requeue_task(&self, request: &Request) -> Result<Requeued> {
        request.validate().map_err(anyhow::Error::msg)?;
        let _scheduler = self.scheduler.lock().await;
        let _dispatch = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let receipt:Option<String>=tx.query_row("SELECT document FROM swarm_task_requeue_receipts WHERE workspace_id=?1 AND operation_id=?2",params![request.workspace_id,request.operation_id],|r|r.get(0)).optional()?;
            if let Some(receipt)=receipt {
                let response:Requeued=serde_json::from_str(&receipt)?;
                response.validate(request).map_err(anyhow::Error::msg)?;return Ok(response);
            }
            let task=task_compute::task(&tx,&request.workspace_id,&request.task_id)?;
            ensure!(task.revision==request.expected_revision && eligible(&tx,&task)?,"task changed or previous work is unresolved");
            // Keep the effective choice, including inherited or currently unavailable clusters.
            let cluster=task_compute::selection(&tx,&task)?.0;
            let task=Store::requeue_task_on(&tx,&request.workspace_id,&request.task_id,cluster)?;
            let response=Requeued {request:request.clone(),revision:task.revision};
            response.validate(request).map_err(anyhow::Error::msg)?;
            tx.execute("INSERT INTO swarm_task_requeue_receipts VALUES(?1,?2,?3)",params![request.workspace_id,request.operation_id,serde_json::to_string(&response)?])?;
            tx.commit()?;Ok(response)
        })
    }
}
