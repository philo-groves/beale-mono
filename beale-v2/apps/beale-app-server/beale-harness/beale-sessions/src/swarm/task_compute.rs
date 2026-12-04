//! Host-owned queued placement edits. Scheduler and dispatch locks fence startup.
use super::*;
use beale_contracts::{
    compute::Selection,
    swarm::tasks::{Task, TaskStatus, client::compute::*},
};
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

pub const MIGRATION: &str = "
CREATE TABLE swarm_task_compute_receipts(workspace_id TEXT NOT NULL, operation_id TEXT NOT NULL, document TEXT NOT NULL, PRIMARY KEY(workspace_id,operation_id));
CREATE TABLE swarm_compute_reservation_ids(assignment_id TEXT PRIMARY KEY, reservation_id TEXT NOT NULL);
CREATE TABLE swarm_compute_replacements(assignment_id TEXT PRIMARY KEY, reservation_id TEXT NOT NULL);
";
pub(super) fn task(db: &Connection, workspace: &str, id: &str) -> Result<Task> {
    let document: String = db.query_row(
        "SELECT document FROM swarm_task_records WHERE workspace_id=?1 AND id=?2",
        params![workspace, id],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&document)?)
}
pub(super) fn assignments(db: &Connection, id: &str) -> Result<Vec<String>> {
    let mut q=db.prepare("SELECT assignment_id FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain')
 UNION SELECT run_id FROM swarm_manual_tasks WHERE task_id=?1 AND started=0")?;
    Ok(q.query_map([id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}
pub(super) fn queued_unstarted(db: &Connection, task: &Task) -> Result<bool> {
    Ok(task.status == TaskStatus::Queued && unstarted(db, task)?)
}
/// Queued work that has not started, including work that is only waiting on
/// its dependencies, may be cancelled.
pub(super) fn cancellable(db: &Connection, task: &Task) -> Result<bool> {
    Ok(
        (task.status == TaskStatus::Queued || Store::waiting_on_dependencies_on(db, task)?)
            && unstarted(db, task)?,
    )
}
fn unstarted(db: &Connection, task: &Task) -> Result<bool> {
    let decided: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM swarm_task_decisions WHERE task_id=?1)",
        [&task.id],
        |r| r.get(0),
    )?;
    let started:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain') AND (status NOT IN ('queued','dispatching') OR json_extract(document,'$.started_at_ms') IS NOT NULL))",[&task.id],|r|r.get(0))?;
    if decided || started {
        return Ok(false);
    }
    for id in assignments(db, &task.id)? {
        let dispatched: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1)",
            [id],
            |r| r.get(0),
        )?;
        if dispatched {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn selection(db: &Connection, task: &Task) -> Result<(Option<uuid::Uuid>, bool)> {
    let saved: Option<Option<String>> = db
        .query_row(
            "SELECT cluster_id FROM swarm_task_compute WHERE task_id=?1",
            [&task.id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(saved) = saved {
        return Ok((
            saved.map(|id| uuid::Uuid::parse_str(&id)).transpose()?,
            false,
        ));
    }
    let session:Option<String>=db.query_row("SELECT r.session_id FROM swarm_task_attempts a JOIN swarm_runs r ON r.id=a.run_id WHERE a.task_id=?1 ORDER BY json_extract(a.document,'$.queued_at_ms') DESC LIMIT 1",[&task.id],|r|r.get(0)).optional()?;
    let session = match (session, &task.origin) {
        (None, beale_contracts::swarm::tasks::Origin::Agent { run_id, .. }) => db
            .query_row(
                "SELECT session_id FROM swarm_runs WHERE id=?1",
                [run_id],
                |r| r.get(0),
            )
            .optional()?,
        (session, _) => session,
    };
    let selection = match session {
        Some(id) => beale_storage::compute::session_selection(db, &id)?,
        None => Selection::default(),
    };
    Ok((
        match task.spec.purpose {
            Purpose::Discovery => selection.discovery,
            Purpose::Validation => selection.validation,
        },
        true,
    ))
}
fn compute_on(db: &Connection, task: &Task) -> Result<Compute> {
    let (cluster_id, inherited) = selection(db, task)?;
    let label = if let Some(id) = cluster_id {
        let document: String = db.query_row(
            "SELECT document FROM compute_inventory WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        serde_json::from_str::<beale_contracts::compute::Inventory>(&document)?
            .clusters
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name)
            .unwrap_or_else(|| "Unavailable cluster".into())
    } else {
        beale_contracts::compute::LOCAL_ONLY.into()
    };
    Ok(Compute {
        cluster_id,
        label,
        inherited,
        editable: queued_unstarted(db, task)?,
    })
}
/// A fixed, client-safe description of why the task's queued execution has
/// not been placed. Host error text never crosses this boundary.
fn placement_issue(db: &Connection, task: &Task) -> Result<Option<String>> {
    for id in assignments(db, &task.id)? {
        if let Some(kind) = super::allocation::placement_issue(db, &id)? {
            return Ok(Some(
                match kind.as_str() {
                    "endpoint" => "The guest runner WebSocket endpoint is unavailable. Retrying.",
                    "package" => "A compatible guest runner package is missing or invalid on the compute host. Retrying.",
                    "shell" => "The selected guest image is missing its required command shell. Retrying.",
                    "image" => "The selected guest image and runner package are incompatible. Retrying.",
                    "container" => "The selected container is not defined on its app server. Save it again from Hive. Retrying.",
                    _ => "Compute placement failed and is being retried. See the app-server log.",
                }
                .into(),
            ));
        }
    }
    Ok(None)
}
impl Service {
    #[cfg(test)]
    pub(super) fn task_compute(&self, workspace: &str, id: &str) -> Result<Compute> {
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            compute_on(&tx, &task(&tx, workspace, id)?)
        })
    }
    pub(super) fn task_query(
        &self,
        request: &beale_contracts::swarm::tasks::client::Request,
    ) -> Result<beale_contracts::swarm::tasks::client::Response> {
        use beale_contracts::swarm::tasks::{TaskObservation, client};
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let observation = Store::task_status_on(&tx, &request.workspace_id, &request.query)?;
            let compute = match &observation {
                TaskObservation::Detail { task, .. } => Some(compute_on(&tx, task)?),
                TaskObservation::List { .. } => None,
            };
            let can_requeue = match &observation {
                TaskObservation::Detail { task, .. } => super::task_requeue::eligible(&tx, task)?,
                TaskObservation::List { .. } => false,
            };
            let can_abandon = match &observation {
                TaskObservation::Detail { task, .. } => {
                    super::task_abandon::stuck_assignment(&tx, task, crate::runner::now())?
                        .is_some()
                }
                TaskObservation::List { .. } => false,
            };
            let placement_issue = match &observation {
                TaskObservation::Detail { task, .. } => placement_issue(&tx, task)?,
                TaskObservation::List { .. } => None,
            };
            Ok(client::Response {
                version: client::VERSION,
                workspace_id: request.workspace_id.clone(),
                can_cancel: match &observation {
                    TaskObservation::Detail { task, .. } => cancellable(&tx, task)?,
                    TaskObservation::List { .. } => false,
                },
                can_requeue,
                can_abandon,
                placement_issue,
                observation,
                compute,
            })
        })
    }
    pub(super) fn compute_change_exists(&self, workspace: &str, operation: &str) -> Result<bool> {
        self.db.with_connection(|db| Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_compute_receipts WHERE workspace_id=?1 AND operation_id=?2)",params![workspace,operation],|r|r.get(0))?))
    }
    pub(super) async fn change_task_compute(&self, request: &Change) -> Result<Changed> {
        request.validate().map_err(anyhow::Error::msg)?;
        let _scheduler = self.scheduler.lock().await;
        let _dispatch = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let receipt:Option<String>=tx.query_row("SELECT document FROM swarm_task_compute_receipts WHERE workspace_id=?1 AND operation_id=?2",params![request.workspace_id,request.operation_id],|r|r.get(0)).optional()?;
            if let Some(receipt)=receipt {
                let response:Changed=serde_json::from_str(&receipt)?;
                response.validate(request).map_err(anyhow::Error::msg)?;
                return Ok(response);
            }
            let mut task=task(&tx,&request.workspace_id,&request.task_id)?;
            ensure!(task.revision==request.expected_revision && queued_unstarted(&tx,&task)?,"task changed or execution already started");
            let changed_cluster=selection(&tx,&task)?.0 != request.cluster_id;
            let selection=Selection::for_purpose(request.cluster_id,task.spec.purpose);
            beale_storage::compute::validate_selection(&tx,&task.workspace_id,&selection)?;
            for id in assignments(&tx,&task.id)?.into_iter().filter(|_|changed_cluster) {
                // Persist cleanup before acknowledging the edit. Allocation will
                // fence the old reservation even if its response was lost.
                tx.execute("INSERT OR IGNORE INTO swarm_compute_replacements SELECT assignment_id,?2 FROM swarm_compute_placements WHERE assignment_id=?1",params![id,uuid::Uuid::new_v4().to_string()])?;
            }
            tx.execute("INSERT INTO swarm_task_compute VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET cluster_id=excluded.cluster_id",params![task.id,request.cluster_id.map(|id|id.to_string())])?;
            tx.execute("UPDATE swarm_manual_tasks SET retry_after_ms=0 WHERE task_id=?1",[&task.id])?;
            tx.execute("UPDATE session_compute SET document=?2 WHERE session_id IN (SELECT session_id FROM swarm_manual_tasks WHERE task_id=?1)",params![task.id,serde_json::to_string(&selection)?])?;
            task.revision=task.revision.checked_add(1).context("task revision overflow")?;
            task.updated_at_ms=crate::runner::now().max(task.updated_at_ms);
            task.status_reason=Some("Waiting for allocation on the selected compute cluster.".into());
            tx.execute("UPDATE swarm_task_records SET document=?2 WHERE id=?1",params![task.id,serde_json::to_string(&task)?])?;
            let response=Changed {request:request.clone(),revision:task.revision};
            tx.execute("INSERT INTO swarm_task_compute_receipts VALUES(?1,?2,?3)",params![request.workspace_id,request.operation_id,serde_json::to_string(&response)?])?;
            tx.commit()?;Ok(response)
        })
    }
}
