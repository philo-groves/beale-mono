//! Task persistence owned by the optional Swarm feature. The coordinator admits
//! plans atomically; this module never launches or retries an agent.
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm::{identifier, tasks::*};
use beale_storage::{
    HostDatabase,
    rusqlite::{Connection, OptionalExtension, TransactionBehavior, params},
};

pub(crate) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_records(
 workspace_id TEXT NOT NULL, id TEXT NOT NULL UNIQUE, document TEXT NOT NULL CHECK(json_valid(document)),
 PRIMARY KEY(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_dependencies(
 workspace_id TEXT NOT NULL, task_id TEXT NOT NULL, depends_on TEXT NOT NULL,
 PRIMARY KEY(workspace_id,task_id,depends_on), CHECK(task_id<>depends_on),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id),
 FOREIGN KEY(workspace_id,depends_on) REFERENCES swarm_task_records(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_create_receipts(
 workspace_id TEXT NOT NULL, operation_id TEXT NOT NULL, request TEXT NOT NULL, task_id TEXT NOT NULL,
 PRIMARY KEY(workspace_id,operation_id),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_attempts(
 id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, task_id TEXT NOT NULL,
 run_id TEXT NOT NULL, agent_id TEXT NOT NULL, assignment_id TEXT NOT NULL UNIQUE,
 status TEXT NOT NULL CHECK(status IN ('queued','dispatching','running','uncertain','completed','failed','cancelled')),
 document TEXT NOT NULL CHECK(json_valid(document))
 CHECK(coalesce(json_extract(document,'$.id')=id AND json_extract(document,'$.task_id')=task_id
 AND json_extract(document,'$.run_id')=run_id AND json_extract(document,'$.agent_id')=agent_id
 AND json_extract(document,'$.assignment_id')=assignment_id AND json_extract(document,'$.status')=status,0)),
 UNIQUE(run_id,agent_id),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id),
 FOREIGN KEY(run_id,agent_id) REFERENCES swarm_members(run_id,agent_id),
 FOREIGN KEY(assignment_id) REFERENCES swarm_members(assignment_id));
CREATE UNIQUE INDEX IF NOT EXISTS swarm_task_active_attempt ON swarm_task_attempts(task_id)
 WHERE status IN ('queued','dispatching','running','uncertain');
CREATE INDEX IF NOT EXISTS swarm_task_queue ON swarm_task_attempts(status,task_id);
CREATE TRIGGER IF NOT EXISTS swarm_task_attempt_owner BEFORE INSERT ON swarm_task_attempts
 WHEN NOT EXISTS(SELECT 1 FROM swarm_runs r JOIN swarm_members m ON m.run_id=r.id
 WHERE r.id=NEW.run_id AND r.workspace_id=NEW.workspace_id AND m.agent_id=NEW.agent_id AND m.assignment_id=NEW.assignment_id)
 BEGIN SELECT RAISE(ABORT,'task attempt ownership mismatch'); END;
CREATE TRIGGER IF NOT EXISTS swarm_task_attempt_identity BEFORE UPDATE ON swarm_task_attempts
 WHEN NEW.id<>OLD.id OR NEW.workspace_id<>OLD.workspace_id OR NEW.task_id<>OLD.task_id
 OR NEW.run_id<>OLD.run_id OR NEW.agent_id<>OLD.agent_id OR NEW.assignment_id<>OLD.assignment_id
 OR json_extract(NEW.document,'$.spec') IS NOT json_extract(OLD.document,'$.spec')
 OR json_extract(NEW.document,'$.task_revision') IS NOT json_extract(OLD.document,'$.task_revision')
 BEGIN SELECT RAISE(ABORT,'task attempt identity and plan are immutable'); END;
";

#[derive(Clone)]
pub struct TaskStore {
    db: HostDatabase,
}
impl TaskStore {
    pub fn open(db: HostDatabase) -> Result<Self> {
        crate::migrate(&db)?;
        Ok(Self { db })
    }

    /// Host supplies workspace, actor, and stable operation identity. A lost
    /// response replays this receipt even if the task was subsequently edited.
    pub fn create(
        &self,
        workspace: &str,
        operation: &str,
        origin: Origin,
        spec: TaskSpec,
    ) -> Result<Task> {
        ensure!(
            identifier(workspace) && identifier(operation),
            "invalid task identity"
        );
        spec.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            !matches!(origin, Origin::Assessment { .. }),
            "assessment creation belongs to the harness scheduler"
        );
        let request = serde_json::to_string(&(&origin, &spec))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let task = create_on(&tx, workspace, operation, origin, spec, &request)?;
            tx.commit()?;
            Ok(task)
        })
    }

    pub fn get(&self, workspace: &str, id: &str) -> Result<Task> {
        self.db.with_connection(|db| read(db, workspace, id))
    }

    /// Bounded, workspace-scoped pagination. Queue ordering belongs to the
    /// scheduler, not this general task listing.
    pub fn list(&self, workspace: &str, after_id: &str, limit: u32) -> Result<Vec<Task>> {
        ensure!(
            identifier(workspace)
                && (after_id.is_empty() || identifier(after_id))
                && (1..=200).contains(&limit),
            "invalid task page"
        );
        self.db.with_connection(|db| {
            let mut query = db.prepare("SELECT document FROM swarm_task_records WHERE workspace_id=?1 AND id>?2 ORDER BY id LIMIT ?3")?;
            let rows = query.query_map(params![workspace,after_id,limit], |r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            rows.into_iter().map(|text| Ok(serde_json::from_str(&text)?)).collect()
        })
    }

    /// Edit only unadmitted plans. A future execution attempt owns an immutable
    /// spec snapshot; editing an executing task must not alter its instructions.
    pub fn edit(
        &self,
        workspace: &str,
        id: &str,
        expected_revision: u64,
        spec: TaskSpec,
    ) -> Result<Task> {
        spec.validate().map_err(anyhow::Error::msg)?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut task = read(&tx, workspace, id)?;
            ensure!(task.revision == expected_revision, "task revision conflict");
            ensure!(task.status == TaskStatus::Planned, "task is already admitted or resolved");
            let active: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_attempts WHERE task_id=?1 AND status IN ('queued','dispatching','running','uncertain'))", [id], |r| r.get(0))?;
            ensure!(!active, "task has an active or unresolved attempt");
            task.spec = spec;
            task.revision = task.revision.checked_add(1).context("task revision overflow")?;
            task.updated_at_ms = now_ms().max(task.updated_at_ms);
            dependencies(&tx, &task)?;
            tx.execute("UPDATE swarm_task_records SET document=?3 WHERE workspace_id=?1 AND id=?2", params![workspace,id,serde_json::to_string(&task)?])?;
            tx.commit()?;
            Ok(task)
        })
    }

    pub fn attempts(&self, workspace: &str, task_id: &str) -> Result<Vec<Attempt>> {
        self.db.with_connection(|db| {
            read(db,workspace,task_id)?;
            let mut query = db.prepare("SELECT document FROM swarm_task_attempts WHERE workspace_id=?1 AND task_id=?2 ORDER BY rowid")?;
            let rows = query.query_map(params![workspace,task_id], |r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            rows.into_iter().map(|text| Ok(serde_json::from_str(&text)?)).collect()
        })
    }

    /// Host records its assessment of completion criteria after known execution.
    /// An answer alone cannot unblock dependent tasks. A repeated acknowledgement
    /// with the original revision and reason is safe after response loss.
    pub fn complete(
        &self,
        workspace: &str,
        id: &str,
        expected_revision: u64,
        reason: &str,
    ) -> Result<Task> {
        ensure!(
            beale_contracts::swarm::text(reason, 4096),
            "completion assessment is empty or too large"
        );
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut task=read(&tx,workspace,id)?;
            if task.status==TaskStatus::Completed && expected_revision.checked_add(1)==Some(task.revision) && task.status_reason.as_deref()==Some(reason) { return Ok(task); }
            ensure!(task.revision==expected_revision && task.status==TaskStatus::Blocked,"task completion revision or state conflict");
            let latest: Option<String>=tx.query_row("SELECT status FROM swarm_task_attempts WHERE task_id=?1 ORDER BY rowid DESC LIMIT 1",[id],|r|r.get(0)).optional()?;
            ensure!(latest.as_deref()==Some("completed"),"task execution has not completed");
            task.status=TaskStatus::Completed;
            task.status_reason=Some(reason.into());
            task.revision=task.revision.checked_add(1).context("task revision overflow")?;
            task.updated_at_ms=now_ms().max(task.updated_at_ms);
            tx.execute("UPDATE swarm_task_records SET document=?3 WHERE workspace_id=?1 AND id=?2",params![workspace,id,serde_json::to_string(&task)?])?;
            tx.commit()?;
            Ok(task)
        })
    }
}

pub(crate) fn read(db: &Connection, workspace: &str, id: &str) -> Result<Task> {
    let text: Option<String> = db
        .query_row(
            "SELECT document FROM swarm_task_records WHERE workspace_id=?1 AND id=?2",
            params![workspace, id],
            |r| r.get(0),
        )
        .optional()?;
    let task: Task = serde_json::from_str(&text.context("task not found in workspace")?)?;
    ensure!(
        task.schema_version == SCHEMA_VERSION,
        "unsupported task schema"
    );
    Ok(task)
}
fn dependencies(db: &Connection, task: &Task) -> Result<()> {
    db.execute(
        "DELETE FROM swarm_task_dependencies WHERE workspace_id=?1 AND task_id=?2",
        params![task.workspace_id, task.id],
    )?;
    for dependency in &task.spec.depends_on {
        read(db, &task.workspace_id, dependency)?;
        ensure!(dependency != &task.id, "task cannot depend on itself");
        let cycle: bool = db.query_row("WITH RECURSIVE reachable(id) AS (SELECT ?2 UNION SELECT d.depends_on FROM swarm_task_dependencies d JOIN reachable r ON d.task_id=r.id WHERE d.workspace_id=?1) SELECT EXISTS(SELECT 1 FROM reachable WHERE id=?3)", params![task.workspace_id,dependency,task.id], |r|r.get(0))?;
        ensure!(!cycle, "task dependencies contain a cycle");
        db.execute(
            "INSERT INTO swarm_task_dependencies VALUES(?1,?2,?3)",
            params![task.workspace_id, task.id, dependency],
        )?;
    }
    Ok(())
}
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis().min(i64::MAX as u128) as u64)
}

#[cfg(test)]
mod tests;

pub(crate) fn create_on(
    db: &Connection,
    workspace: &str,
    operation: &str,
    origin: Origin,
    spec: TaskSpec,
    request: &str,
) -> Result<Task> {
    let prior: Option<(String, String)> = db.query_row(
                "SELECT request,task_id FROM swarm_task_create_receipts WHERE workspace_id=?1 AND operation_id=?2",
                params![workspace, operation], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((old, id)) = prior {
        ensure!(old == request, "task creation identity conflict");
        return read(db, workspace, &id);
    }
    if let Origin::Agent { run_id, agent_id } = &origin {
        let owned: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM swarm_runs r JOIN swarm_members m ON m.run_id=r.id WHERE r.workspace_id=?1 AND r.id=?2 AND m.agent_id=?3)",
                    params![workspace,run_id,agent_id], |r|r.get(0))?;
        ensure!(owned, "task origin is outside workspace");
    }
    if let Origin::Assessment {
        task_id,
        attempt_id,
    } = &origin
    {
        let owned:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_task_attempts a JOIN swarm_task_records t ON t.id=a.task_id WHERE a.id=?1 AND a.task_id=?2 AND a.workspace_id=?3 AND a.status='completed' AND json_extract(t.document,'$.origin.kind')<>'assessment')",params![attempt_id,task_id,workspace],|r|r.get(0))?;
        ensure!(
            owned,
            "assessment source is outside workspace or not completed work"
        );
    }
    let now = now_ms();
    let task = Task {
        schema_version: SCHEMA_VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        workspace_id: workspace.into(),
        revision: 0,
        spec,
        origin,
        status: TaskStatus::Planned,
        status_reason: None,
        created_at_ms: now,
        updated_at_ms: now,
    };
    db.execute(
        "INSERT INTO swarm_task_records VALUES(?1,?2,?3)",
        params![workspace, task.id, serde_json::to_string(&task)?],
    )?;
    dependencies(db, &task)?;
    db.execute(
        "INSERT INTO swarm_task_create_receipts VALUES(?1,?2,?3,?4)",
        params![workspace, operation, request, task.id],
    )?;

    Ok(task)
}
