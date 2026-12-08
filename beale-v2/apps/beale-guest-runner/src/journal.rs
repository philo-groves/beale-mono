//! Guest-local recovery records. No provider configuration or canonical store.
use anyhow::{Context, Result, ensure};
use beale_contracts::runner::*;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Journal(Arc<Inner>);
struct Inner {
    db: Mutex<Connection>,
    _lock: File,
    root: PathBuf,
    instance: String,
    previous: Option<String>,
}

pub enum Dispatch {
    Start,
    Recorded(ExecutionOutcome),
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Journal {
    pub fn open(root: &Path) -> Result<Self> {
        Self::open_with_instance(root, None)
    }
    pub fn open_with_instance(root: &Path, replacement: Option<&str>) -> Result<Self> {
        ensure!(
            replacement.is_none_or(valid_id),
            "invalid replacement process identity"
        );
        std::fs::create_dir_all(root)?;
        crate::files::regular_directory(root)?;
        let root = root.canonicalize()?;
        for name in [
            "runner.lock",
            "recovery.sqlite",
            "recovery.sqlite-wal",
            "recovery.sqlite-shm",
        ] {
            let path = root.join(name);
            if path.exists() {
                crate::files::regular_file(&path)?;
            }
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("runner.lock"))?;
        lock.try_lock()
            .context("guest recovery directory is already in use")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        }
        let mut db = Connection::open(root.join("recovery.sqlite"))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000;",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(
            (0..=1).contains(&version),
            "unsupported guest journal version"
        );
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS metadata(key TEXT PRIMARY KEY,value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS assignments(id TEXT PRIMARY KEY,document TEXT NOT NULL,materialized INTEGER NOT NULL DEFAULT 0,pending TEXT);
            CREATE TABLE IF NOT EXISTS requests(assignment_id TEXT NOT NULL,id TEXT NOT NULL,fingerprint TEXT NOT NULL,request TEXT NOT NULL,response TEXT,PRIMARY KEY(assignment_id,id));
            CREATE TABLE IF NOT EXISTS executions(id TEXT PRIMARY KEY,assignment_id TEXT NOT NULL,operation_id TEXT NOT NULL,task TEXT NOT NULL,state TEXT NOT NULL,outcome TEXT,acknowledged INTEGER NOT NULL DEFAULT 0,UNIQUE(assignment_id,operation_id));
            PRAGMA user_version=1;")?;
        let previous = tx
            .query_row("SELECT value FROM metadata WHERE key='instance'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        let instance = replacement
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        tx.execute("INSERT INTO metadata VALUES('instance',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[&instance])?;
        tx.execute(
            "UPDATE executions SET state='uncertain' WHERE state='started'",
            [],
        )?;
        tx.commit()?;
        Ok(Self(Arc::new(Inner {
            db: Mutex::new(db),
            _lock: lock,
            root,
            instance,
            previous,
        })))
    }
    pub fn instance(&self) -> &str {
        &self.0.instance
    }
    pub fn previous_instance(&self) -> Option<&str> {
        self.0.previous.as_deref()
    }
    pub fn root(&self) -> &Path {
        &self.0.root
    }
    fn db<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        f(&mut *self
            .0
            .db
            .lock()
            .map_err(|_| anyhow::anyhow!("guest journal lock failed"))?)
    }
    pub fn bind_runner(&self, runner: &str) -> Result<()> {
        self.db(|db| {
            let old = db
                .query_row("SELECT value FROM metadata WHERE key='runner'", [], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?;
            ensure!(
                old.as_deref().is_none_or(|old| old == runner),
                "recovery journal belongs to another runner"
            );
            db.execute(
                "INSERT OR IGNORE INTO metadata VALUES('runner',?1)",
                [runner],
            )?;
            Ok(())
        })
    }
    pub fn assignment(&self, assignment: &Assignment) -> Result<bool> {
        self.db(|db| {
            let old: Option<(String, bool)> = db
                .query_row(
                    "SELECT document,materialized FROM assignments WHERE id=?1",
                    [&assignment.lease.assignment_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((document, ready)) = old {
                let old: Assignment = serde_json::from_str(&document)?;
                ensure!(
                    old.workspace_id == assignment.workspace_id
                        && old.session_id == assignment.session_id
                        && old.runner_id == assignment.runner_id,
                    "assignment ownership changed"
                );
                ensure!(
                    old.files == assignment.files
                        && old.plugins == assignment.plugins
                        && old.workspace_revision == assignment.workspace_revision,
                    "resource reconfiguration requires a new assignment"
                );
                ensure!(
                    assignment.lease.epoch >= old.lease.epoch
                        && assignment.config_revision >= old.config_revision,
                    "stale assignment"
                );
                db.execute(
                    "UPDATE assignments SET document=?2 WHERE id=?1",
                    params![
                        assignment.lease.assignment_id,
                        serde_json::to_string(assignment)?
                    ],
                )?;
                Ok(ready)
            } else {
                db.execute(
                    "INSERT INTO assignments(id,document) VALUES(?1,?2)",
                    params![
                        assignment.lease.assignment_id,
                        serde_json::to_string(assignment)?
                    ],
                )?;
                Ok(false)
            }
        })
    }
    pub fn materialized(&self, id: &str) -> Result<()> {
        self.db(|db| {
            db.execute("UPDATE assignments SET materialized=1 WHERE id=?1", [id])?;
            Ok(())
        })
    }
    pub fn has_request(&self, assignment: &str, operation: &str) -> Result<bool> {
        self.db(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM requests WHERE assignment_id=?1 AND id=?2)",
                params![assignment, operation],
                |r| r.get(0),
            )?)
        })
    }

    pub fn request(
        &self,
        assignment: &str,
        id: &str,
        request: &Request,
    ) -> Result<Option<Response>> {
        let mut value = serde_json::to_value(request)?;
        value["payload"]["context"]["lease"]["epoch"] = serde_json::json!(0);
        let fingerprint = hash(&serde_json::to_vec(&value)?);
        self.db(|db| {
            let old: Option<(String, Option<String>)> = db
                .query_row(
                    "SELECT fingerprint,response FROM requests WHERE assignment_id=?1 AND id=?2",
                    params![assignment, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((old, response)) = old {
                ensure!(old == fingerprint, "guest operation identity conflict");
                return response
                    .map(|s| serde_json::from_str(&s).map_err(Into::into))
                    .transpose();
            }
            db.execute(
                "INSERT INTO requests VALUES(?1,?2,?3,?4,NULL)",
                params![assignment, id, fingerprint, serde_json::to_string(request)?],
            )?;
            Ok(None)
        })
    }
    pub fn response(&self, assignment: &str, id: &str, response: &Response) -> Result<()> {
        self.db(|db| {
            db.execute(
                "UPDATE requests SET response=?3 WHERE assignment_id=?1 AND id=?2",
                params![assignment, id, serde_json::to_string(response)?],
            )?;
            Ok(())
        })
    }
    /// Commit the execution identity before invoking any file or process effect.
    pub fn receive_execution(
        &self,
        assignment: &str,
        operation: &str,
        execution: &Execute,
    ) -> Result<()> {
        self.db(|db| {
            let row:Option<(String,String,String)>=db.query_row("SELECT assignment_id,operation_id,task FROM executions WHERE id=?1",[&execution.execution_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            if let Some((owner,op,task))=row {
                ensure!(owner==assignment && op==operation && serde_json::from_str::<GuestTask>(&task)?==execution.task,"execution identity conflict");
            } else {
                db.execute("INSERT INTO executions(id,assignment_id,operation_id,task,state) VALUES(?1,?2,?3,?4,'prepared')",params![execution.execution_id,assignment,operation,serde_json::to_string(&execution.task)?])?;
            }
            Ok(())
        })
    }

    pub fn execution_prepared(&self, execution: &str) -> Result<bool> {
        self.db(|db| {
            Ok(db.query_row(
                "SELECT state='prepared' FROM executions WHERE id=?1",
                [execution],
                |r| r.get(0),
            )?)
        })
    }

    /// Only prepared executions can cross the durable dispatch boundary.
    pub fn dispatch(
        &self,
        assignment: &str,
        operation: &str,
        execution: &Execute,
    ) -> Result<Dispatch> {
        self.receive_execution(assignment, operation, execution)?;
        self.db(|db| {
            let tx=db.transaction()?;
            let old:Option<(String,String,String,Option<String>)>=tx.query_row("SELECT assignment_id,operation_id,task,outcome FROM executions WHERE id=?1",[&execution.execution_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            if let Some((owner,op,task,outcome))=old {
                ensure!(owner==assignment && op==operation && serde_json::from_str::<GuestTask>(&task)?==execution.task,"execution identity conflict");
                let state:String=tx.query_row("SELECT state FROM executions WHERE id=?1",[&execution.execution_id],|r|r.get(0))?;
                if state=="prepared" {
                    tx.execute("UPDATE executions SET state='started' WHERE id=?1",[&execution.execution_id])?;
                    tx.commit()?;return Ok(Dispatch::Start);
                }
                return Ok(Dispatch::Recorded(outcome.map(|s|serde_json::from_str(&s)).transpose()?.unwrap_or(ExecutionOutcome::Indeterminate)));
            }
            tx.execute("INSERT INTO executions(id,assignment_id,operation_id,task,state) VALUES(?1,?2,?3,?4,'started')",params![execution.execution_id,assignment,operation,serde_json::to_string(&execution.task)?])?;
            tx.commit()?; Ok(Dispatch::Start)
        })
    }
    pub fn result(&self, execution: &str, outcome: &ExecutionOutcome) -> Result<()> {
        self.db(|db| {
            let count = db.execute(
                "UPDATE executions SET outcome=?2,state='result' WHERE id=?1 AND state='started'",
                params![execution, serde_json::to_string(outcome)?],
            )?;
            ensure!(count == 1, "execution result is already fixed or uncertain");
            Ok(())
        })
    }
    pub fn execution_for(
        &self,
        assignment: &str,
        operation: &str,
    ) -> Result<Option<(String, ExecutionOutcome)>> {
        self.db(|db| {
            let row:Option<(String,Option<String>,String)>=db.query_row("SELECT id,outcome,state FROM executions WHERE assignment_id=?1 AND operation_id=?2",params![assignment,operation],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            row.map(|(id,outcome,state)|Ok((id,outcome.map(|s|serde_json::from_str(&s)).transpose()?.unwrap_or_else(||if state=="prepared" {ExecutionOutcome::Interrupted {output:"Execution was received but never dispatched.".into()}}else{ExecutionOutcome::Indeterminate})))).transpose()
        })
    }
    pub fn acknowledge(&self, execution: &str) -> Result<()> {
        self.db(|db| {
            db.execute(
                "UPDATE executions SET acknowledged=1 WHERE id=?1 AND state='result'",
                [execution],
            )?;
            Ok(())
        })
    }
    pub fn record_not_started(&self, execution: &str, outcome: &ExecutionOutcome) -> Result<()> {
        if !matches!(outcome, ExecutionOutcome::Interrupted { .. }) {
            return Ok(());
        }
        self.db(|db| {
            db.execute(
                "UPDATE executions SET state='result',outcome=?2 WHERE id=?1 AND state='prepared'",
                params![execution, serde_json::to_string(outcome)?],
            )?;
            Ok(())
        })
    }
    /// A known canonical host outcome can resolve a crash gap. Local started
    /// entries alone never establish success and are never rerun.
    pub fn reconcile(&self, assignment: &str, record: &ExecutionRecord) -> Result<()> {
        let outcome = record
            .outcome
            .as_ref()
            .context("host execution outcome is missing")?;
        ensure!(
            record.status == OperationStatus::Committed
                && !matches!(outcome, ExecutionOutcome::Indeterminate),
            "host execution is unresolved"
        );
        self.db(|db| {
            let (owner, operation, task, old): (String, String, String, Option<String>) = db
                .query_row(
                    "SELECT assignment_id,operation_id,task,outcome FROM executions WHERE id=?1",
                    [&record.execution_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?;
            ensure!(
                owner == assignment
                    && operation == record.operation_id
                    && serde_json::from_str::<GuestTask>(&task)? == record.task,
                "host execution identity mismatch"
            );
            if let Some(old) = old {
                let old: ExecutionOutcome = serde_json::from_str(&old)?;
                ensure!(
                    old == *outcome || matches!(old, ExecutionOutcome::Indeterminate),
                    "known execution outcome changed"
                );
            }
            db.execute(
                "UPDATE executions SET state='result',outcome=?2 WHERE id=?1",
                params![record.execution_id, serde_json::to_string(outcome)?],
            )?;
            Ok(())
        })
    }
    pub fn pending_checkpoint(
        &self,
        assignment: &str,
    ) -> Result<Option<Operation<SaveCheckpoint>>> {
        self.db(|db| {
            let document: Option<String> = db.query_row(
                "SELECT pending FROM assignments WHERE id=?1",
                [assignment],
                |r| r.get(0),
            )?;
            document
                .map(|s| serde_json::from_str(&s).map_err(Into::into))
                .transpose()
        })
    }
    pub fn save_checkpoint(
        &self,
        assignment: &str,
        pending: Option<&Operation<SaveCheckpoint>>,
    ) -> Result<()> {
        self.db(|db| {
            db.execute(
                "UPDATE assignments SET pending=?2 WHERE id=?1",
                params![assignment, pending.map(serde_json::to_string).transpose()?],
            )?;
            Ok(())
        })
    }
}
