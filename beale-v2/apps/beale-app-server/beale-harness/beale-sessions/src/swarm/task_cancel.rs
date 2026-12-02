//! Operator cancellation is serialized with startup and retained for replay.
use super::*;
use beale_contracts::swarm::tasks::client::cancel::{Cancelled, Request};
use beale_storage::rusqlite::{OptionalExtension, TransactionBehavior, params};

pub const MIGRATION: &str = "
CREATE TABLE swarm_task_cancel_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id));
CREATE TABLE swarm_compute_cancellations(assignment_id TEXT PRIMARY KEY);
";
impl Service {
    pub(super) fn task_cancellation_exists(
        &self,
        workspace: &str,
        operation: &str,
    ) -> Result<bool> {
        self.db.with_connection(|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_cancel_receipts WHERE workspace_id=?1 AND operation_id=?2)",params![workspace,operation],|r|r.get(0))?))
    }
    pub(super) async fn cancel_task(&self, request: &Request) -> Result<Cancelled> {
        request.validate().map_err(anyhow::Error::msg)?;
        let _scheduler = self.scheduler.lock().await;
        let _dispatch = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let receipt:Option<String>=tx.query_row("SELECT document FROM swarm_task_cancel_receipts WHERE workspace_id=?1 AND operation_id=?2",params![request.workspace_id,request.operation_id],|r|r.get(0)).optional()?;
            if let Some(receipt)=receipt {
                let response:Cancelled=serde_json::from_str(&receipt)?;
                response.validate(request).map_err(anyhow::Error::msg)?;
                return Ok(response);
            }
            let task=task_compute::task(&tx,&request.workspace_id,&request.task_id)?;
            ensure!(task.revision==request.expected_revision && task_compute::queued_unstarted(&tx,&task)?,"task changed or execution already started");
            for id in task_compute::assignments(&tx,&task.id)? {
                tx.execute("INSERT OR IGNORE INTO swarm_compute_cancellations VALUES(?1)",[id])?;
            }
            let task=Store::cancel_unstarted_task_on(&tx,&request.workspace_id,&request.task_id)?;
            let response=Cancelled {request:request.clone(),revision:task.revision};
            response.validate(request).map_err(anyhow::Error::msg)?;
            tx.execute("INSERT INTO swarm_task_cancel_receipts VALUES(?1,?2,?3)",params![request.workspace_id,request.operation_id,serde_json::to_string(&response)?])?;
            tx.commit()?;Ok(response)
        })
    }
}
