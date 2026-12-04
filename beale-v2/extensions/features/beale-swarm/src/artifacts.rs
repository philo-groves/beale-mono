//! Swarm artifact ownership and publication. Bytes are streamed into private
//! app-server files; only manifests, provenance and receipts enter SQLite.
pub mod cleanup;
mod client;
use anyhow::{Context, Result, ensure};
use beale_artifact_io as io;
use beale_contracts::swarm::artifacts::*;
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_artifact_transfers(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, assignment_id TEXT NOT NULL, operation_id TEXT NOT NULL, request TEXT NOT NULL, document TEXT NOT NULL, sealed INTEGER NOT NULL DEFAULT 0, result TEXT, UNIQUE(assignment_id,operation_id));
CREATE TABLE IF NOT EXISTS swarm_artifact_entries(transfer_id TEXT NOT NULL, ordinal INTEGER NOT NULL, document TEXT NOT NULL, PRIMARY KEY(transfer_id,ordinal));
CREATE TABLE IF NOT EXISTS swarm_artifact_catalog(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, transfer_id TEXT NOT NULL, document TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS swarm_artifact_workspace ON swarm_artifact_catalog(workspace_id,id);
";

/// Declared bytes one assignment may hold in unfinished transfers. This also
/// bounds a single publication or workspace download.
pub const MAX_ASSIGNMENT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Declared bytes of spooled and published artifact content per workspace.
pub const MAX_WORKSPACE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Per-transfer totals keep admission independent of manifest length.
pub const USAGE_MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_artifact_usage(transfer_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, assignment_id TEXT NOT NULL, bytes INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS swarm_artifact_usage_workspace ON swarm_artifact_usage(workspace_id);
CREATE INDEX IF NOT EXISTS swarm_artifact_usage_assignment ON swarm_artifact_usage(assignment_id);
INSERT OR IGNORE INTO swarm_artifact_usage SELECT t.id,t.workspace_id,t.assignment_id,sum(json_extract(e.document,'$.size')) FROM swarm_artifact_transfers t JOIN swarm_artifact_entries e ON e.transfer_id=t.id GROUP BY t.id;
";
const OVER_LIMIT: &str = "The selection exceeds the artifact storage limit for this agent or workspace. Nothing was transferred or published. Select less content.";

/// Only accepted catalog entries are citable. This hook does not enable Swarm;
/// the composing host must first check its availability in the workspace.
pub fn accepted_manifest(
    db: &HostDatabase,
    workspace: &str,
    id: &str,
) -> Result<Option<Vec<Entry>>> {
    db.with_connection(|db| {
        let transfer: Option<String> = db
            .query_row(
                "SELECT transfer_id FROM swarm_artifact_catalog WHERE workspace_id=?1 AND id=?2",
                params![workspace, id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(transfer) = transfer else {
            return Ok(None);
        };
        let mut statement = db.prepare(
            "SELECT document FROM swarm_artifact_entries WHERE transfer_id=?1 ORDER BY ordinal",
        )?;
        let rows = statement
            .query_map([transfer], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let entries = rows
            .iter()
            .map(|row| serde_json::from_str::<Entry>(row))
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(
            valid_manifest(&entries),
            "accepted artifact manifest is invalid"
        );
        Ok(Some(entries))
    })
}

#[derive(Clone)]
pub struct Store {
    db: HostDatabase,
    root: PathBuf,
    /// Assignment and workspace byte limits.
    limits: (u64, u64),
}
#[derive(Clone, Serialize, Deserialize)]
struct Intent {
    transfer: Transfer,
    artifact: Artifact,
    source_transfer: Option<String>,
}
pub enum Started {
    Transfer(Transfer),
    Result(Value),
}
pub enum Outcome {
    Reply(Reply),
    Committed { operation_id: String, value: Value },
}
impl Store {
    pub fn open(db: HostDatabase) -> Result<Self> {
        crate::migrate(&db)?;
        let path = db.with_connection(|db| {
            Ok(PathBuf::from(
                db.path().context("artifact database has no file")?,
            ))
        })?;
        let root = path
            .parent()
            .context("artifact database parent missing")?
            .join("swarm-artifacts");
        io::directory(&root)?;
        Ok(Self {
            db,
            root,
            limits: (MAX_ASSIGNMENT_BYTES, MAX_WORKSPACE_BYTES),
        })
    }
    fn spool(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            uuid::Uuid::parse_str(id).is_ok(),
            "invalid transfer identity"
        );
        let retired = self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_artifact_cleanup WHERE transfer_id=?1)",
                [id],
                |r| r.get::<_, bool>(0),
            )?)
        })?;
        ensure!(!retired, "artifact transfer was reclaimed");
        let path = self.root.join(id);
        io::directory(&path)?;
        Ok(path)
    }
    pub fn provenance(
        &self,
        assignment: &beale_contracts::runner::Assignment,
        operation: &str,
    ) -> Result<Provenance> {
        self.db.with_connection(|db| {
            let (run,agent,workspace,session):(String,String,String,String)=db.query_row("SELECT m.run_id,m.agent_id,r.workspace_id,r.session_id FROM swarm_members m JOIN swarm_runs r ON r.id=m.run_id WHERE m.assignment_id=?1",[&assignment.lease.assignment_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            ensure!(workspace==assignment.workspace_id && session==assignment.session_id && agent==assignment.agent_id,"artifact actor ownership mismatch");
            let attempt=client::task_owner(db,&run,&agent)?;
            Ok(Provenance {workspace_id:workspace,run_id:run,agent_id:agent,assignment_id:assignment.lease.assignment_id.clone(),operation_id:operation.into(),task_id:attempt.as_ref().map(|a|a.0.clone()),attempt_id:attempt.map(|a|a.1)})
        })
    }
    pub fn list(&self, workspace: &str, query: Query) -> Result<Value> {
        ensure!(query.cursor.len() <= 256, "invalid artifact cursor");
        self.db.with_connection(|db| {
            let mut statement=db.prepare("SELECT document FROM swarm_artifact_catalog WHERE workspace_id=?1 AND id>?2 ORDER BY id LIMIT ?3")?;
            let records=statement.query_map(params![workspace,query.cursor,(PAGE_SIZE+1) as u32],|row|row.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            let mut artifacts=records.iter().map(|v|serde_json::from_str::<Artifact>(v)).collect::<Result<Vec<_>,_>>()?;
            let more=artifacts.len()>PAGE_SIZE; artifacts.truncate(PAGE_SIZE);
            let next=if more {artifacts.last().map(|a|a.id.clone())}else{None};
            Ok(json!({"artifacts":artifacts,"next_cursor":next}))
        })
    }
    pub fn browse(root: &Path, query: Browse) -> Result<Value> {
        ensure!(query.cursor.len() <= 512, "invalid workspace cursor");
        let directory = io::resolve(root, &query.path, false)?;
        ensure!(
            io::regular(&directory)?.is_dir(),
            "workspace selection is not a directory"
        );
        // Bounded page retained in memory even for very large directories.
        let mut page = std::collections::BTreeMap::new();
        for item in std::fs::read_dir(directory)? {
            let item = item?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("unsupported filename"))?;
            if name <= query.cursor || name == ".beale" || name == ".git" {
                continue;
            }
            let path = if query.path.is_empty() {
                name.clone()
            } else {
                format!("{}/{name}", query.path)
            };
            if !beale_contracts::runner::workspace_path(&path) {
                continue;
            }
            let Ok(meta) = io::regular(&item.path()) else {
                continue;
            };
            page.insert(name,json!({"path":path,"directory":meta.is_dir(),"bytes":if meta.is_file(){meta.len()}else{0}}));
            if page.len() > PAGE_SIZE + 1 {
                page.pop_last();
            }
        }
        let more = page.len() > PAGE_SIZE;
        if more {
            page.pop_last();
        }
        let next = if more {
            page.last_key_value().map(|(k, _)| k.clone())
        } else {
            None
        };
        Ok(json!({"entries":page.into_values().collect::<Vec<_>>(),"next_cursor":next}))
    }
    pub fn start(
        &self,
        actor: Provenance,
        name: &str,
        args: Value,
        workspace: &Path,
        time: u64,
    ) -> Result<Started> {
        ensure!(valid_arguments(name, &args), "invalid artifact arguments");
        let fingerprint = serde_json::to_string(&json!({"name":name,"arguments":args}))?;
        let proposed = match name {
            PUBLISH => {
                let request: Publish = serde_json::from_value(args)?;
                ensure!(
                    beale_contracts::runner::workspace_path(&request.path)
                        && !request.name.trim().is_empty()
                        && request.name.len() <= 160
                        && request.description.len() <= 4096,
                    "invalid artifact publication"
                );
                (
                    true,
                    request.path.clone(),
                    request.name,
                    request.description,
                    Source::Artifact,
                    request.path,
                    None,
                )
            }
            FETCH => {
                let request: Fetch = serde_json::from_value(args)?;
                ensure!(
                    beale_contracts::runner::workspace_path(&request.destination),
                    "invalid download destination"
                );
                let source = if request.source == Source::Artifact {
                    let id = request
                        .reference
                        .strip_prefix("artifact:")
                        .unwrap_or(&request.reference);
                    Some(self.db.with_connection(|db|Ok(db.query_row("SELECT transfer_id FROM swarm_artifact_catalog WHERE workspace_id=?1 AND id=?2",params![actor.workspace_id,id],|r|r.get::<_,String>(0))?))?)
                } else {
                    ensure!(
                        beale_contracts::runner::workspace_path(&request.reference),
                        "invalid workspace source"
                    );
                    None
                };
                (
                    false,
                    request.destination,
                    request.reference.clone(),
                    String::new(),
                    request.source,
                    request.reference,
                    source,
                )
            }
            _ => anyhow::bail!("unknown artifact transfer tool"),
        };
        let intent=self.db.with_connection(|db| {
            let tx=db.transaction()?;
            let old:Option<(String,String)>=tx.query_row("SELECT request,document FROM swarm_artifact_transfers WHERE assignment_id=?1 AND operation_id=?2",params![actor.assignment_id,actor.operation_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((request,document))=old {ensure!(request==fingerprint,"artifact operation conflict");return Ok(serde_json::from_str::<Intent>(&document)?);}
            let id=uuid::Uuid::new_v4().to_string();
            let intent=Intent {transfer:Transfer{id:id.clone(),operation_id:actor.operation_id.clone(),upload:proposed.0,path:proposed.1},artifact:Artifact{id:id.clone(),evidence_ref:format!("artifact:{id}"),name:proposed.2,description:proposed.3,provenance:actor,source:proposed.4,source_path:proposed.5,entries:0,bytes:0,created_at_ms:time},source_transfer:proposed.6};
            tx.execute("INSERT INTO swarm_artifact_transfers(id,workspace_id,assignment_id,operation_id,request,document) VALUES(?1,?2,?3,?4,?5,?6)",params![id,intent.artifact.provenance.workspace_id,intent.artifact.provenance.assignment_id,intent.transfer.operation_id,fingerprint,serde_json::to_string(&intent)?])?;tx.commit()?;Ok(intent)
        })?;
        let _lock = self
            .transfer_lock(&intent.transfer.id, true)?
            .context("artifact lock unavailable")?;
        let result = self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT result FROM swarm_artifact_transfers WHERE id=?1",
                [&intent.transfer.id],
                |r| r.get::<_, Option<String>>(0),
            )?)
        })?;
        if let Some(result) = result {
            return Ok(Started::Result(serde_json::from_str(&result)?));
        }
        if !intent.transfer.upload && intent.source_transfer.is_none() {
            // Capturing the registered host selection is replayable and never
            // runs under the scheduler lock or canonical database mutex.
            let source = io::resolve(workspace, &intent.artifact.source_path, false)?;
            let entries = io::capture(&source, &self.spool(&intent.transfer.id)?)?;
            let mut admitted = true;
            for (index, entry) in entries.iter().enumerate() {
                if !self.add_entry(&intent.transfer.id, index as u32, entry)? {
                    admitted = false;
                    break;
                }
            }
            if admitted {
                self.seal(&intent.transfer.id, entries.len() as u32)?;
            } else {
                self.reject(&intent.transfer.id)?;
            }
        }
        let result = self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT result FROM swarm_artifact_transfers WHERE id=?1",
                [&intent.transfer.id],
                |r| r.get::<_, Option<String>>(0),
            )?)
        })?;
        Ok(match result {
            Some(result) => Started::Result(serde_json::from_str(&result)?),
            None => Started::Transfer(intent.transfer),
        })
    }
    fn entries(&self, id: &str) -> Result<Vec<Entry>> {
        self.db.with_connection(|db| {
            let mut statement = db.prepare(
                "SELECT document FROM swarm_artifact_entries WHERE transfer_id=?1 ORDER BY ordinal",
            )?;
            let records = statement
                .query_map([id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(records
                .iter()
                .map(|s| serde_json::from_str(s))
                .collect::<Result<Vec<_>, _>>()?)
        })
    }
    /// Ends a transfer whose declared content exceeds a storage limit. Its
    /// spool is reclaimed with the other failed transfers.
    fn reject(&self, id: &str) -> Result<Value> {
        let value = json!({"failed":true,"message":OVER_LIMIT});
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            tx.execute(
                "UPDATE swarm_artifact_transfers SET result=?2 WHERE id=?1 AND result IS NULL",
                params![id, serde_json::to_string(&value)?],
            )?;
            let saved: String = tx.query_row(
                "SELECT result FROM swarm_artifact_transfers WHERE id=?1",
                [id],
                |r| r.get(0),
            )?;
            tx.commit()?;
            Ok(serde_json::from_str(&saved)?)
        })
    }
    /// Returns false, recording nothing, when the entry would exceed the
    /// assignment or workspace storage limit.
    fn add_entry(&self, id: &str, index: u32, entry: &Entry) -> Result<bool> {
        ensure!(
            entry.valid() && (index as usize) < MAX_ENTRIES,
            "invalid artifact entry"
        );
        self.db.with_connection(|db| {
            let tx=db.transaction()?;
            let old:Option<String>=tx.query_row("SELECT document FROM swarm_artifact_entries WHERE transfer_id=?1 AND ordinal=?2",params![id,index],|r|r.get(0)).optional()?;
            let encoded=serde_json::to_string(entry)?;
            if let Some(old)=old {ensure!(old==encoded,"artifact manifest conflict");return Ok(true);}
            let sealed:bool=tx.query_row("SELECT sealed FROM swarm_artifact_transfers WHERE id=?1",[id],|r|r.get(0))?;ensure!(!sealed,"artifact manifest already sealed");
            let count:u32=tx.query_row("SELECT count(*) FROM swarm_artifact_entries WHERE transfer_id=?1",[id],|r|r.get(0))?;ensure!(count==index,"artifact manifest has a gap");
            let (workspace,assignment):(String,String)=tx.query_row("SELECT workspace_id,assignment_id FROM swarm_artifact_transfers WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
            let held:i64=tx.query_row("SELECT coalesce(sum(u.bytes),0) FROM swarm_artifact_usage u JOIN swarm_artifact_transfers t ON t.id=u.transfer_id WHERE u.assignment_id=?1 AND t.result IS NULL",[&assignment],|r|r.get(0))?;
            let stored:i64=tx.query_row("SELECT coalesce(sum(bytes),0) FROM swarm_artifact_usage WHERE workspace_id=?1",[&workspace],|r|r.get(0))?;
            let within=|used:i64,limit:u64|u64::try_from(used).ok().and_then(|used|used.checked_add(entry.size)).is_some_and(|total|total<=limit);
            if !within(held,self.limits.0) || !within(stored,self.limits.1) {return Ok(false);}
            tx.execute("INSERT INTO swarm_artifact_entries VALUES(?1,?2,?3)",params![id,index,encoded])?;
            tx.execute("INSERT INTO swarm_artifact_usage VALUES(?1,?2,?3,?4) ON CONFLICT(transfer_id) DO UPDATE SET bytes=bytes+excluded.bytes",params![id,workspace,assignment,i64::try_from(entry.size)?])?;
            tx.commit()?;Ok(true)
        })
    }
    fn seal(&self, id: &str, count: u32) -> Result<()> {
        let entries = self.entries(id)?;
        ensure!(
            entries.len() == count as usize && valid_manifest(&entries),
            "invalid artifact manifest"
        );
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE swarm_artifact_transfers SET sealed=1 WHERE id=?1",
                [id],
            )?;
            Ok(())
        })
    }
    pub fn rpc(&self, workspace: &str, assignment: &str, request: Rpc) -> Result<Outcome> {
        self.rpc_checked(workspace, assignment, request, &|| Ok(()))
    }
    pub fn rpc_checked(
        &self,
        workspace: &str,
        assignment: &str,
        request: Rpc,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Outcome> {
        check()?;
        ensure!(request.valid(), "invalid artifact RPC");
        let _lock = self
            .transfer_lock(&request.transfer_id, true)?
            .context("artifact lock unavailable")?;
        check()?;
        let (intent,result):(Intent,Option<String>)=self.db.with_connection(|db| {
            let (doc,result):(String,Option<String>)=db.query_row("SELECT document,result FROM swarm_artifact_transfers WHERE id=?1 AND workspace_id=?2 AND assignment_id=?3",params![request.transfer_id,workspace,assignment],|r|Ok((r.get(0)?,r.get(1)?)))?;
            Ok((serde_json::from_str(&doc)?,result))
        })?;
        let id = &intent.transfer.id;
        let content = intent.source_transfer.as_deref().unwrap_or(id);
        if let Some(result) = result {
            return Ok(Outcome::Committed {
                operation_id: intent.transfer.operation_id,
                value: serde_json::from_str(&result)?,
            });
        }
        match request.command {
            Command::Probe => {}
            command @ (Command::Cancel | Command::Failed { .. }) => {
                let value = match command {
                    Command::Failed {
                        reason: TransferFailure::SourceUnavailable,
                    } => {
                        json!({"failed":true,"message":"The selected source is unavailable, changed during capture, or could not be staged. Correct the source or storage condition and retry with a new tool call."})
                    }
                    Command::Failed {
                        reason: TransferFailure::DestinationUnavailable,
                    } => {
                        json!({"failed":true,"message":"The destination already exists, cannot be written, or failed content verification. Select a fresh destination or correct the storage condition before retrying."})
                    }
                    _ => {
                        json!({"cancelled":true,"message":"Artifact transfer cancelled by harness; no new artifact was published."})
                    }
                };
                let value=self.db.with_connection(|db| {let tx=db.transaction()?;tx.execute("UPDATE swarm_artifact_transfers SET result=?2 WHERE id=?1 AND result IS NULL",params![id,serde_json::to_string(&value)?])?;let saved:String=tx.query_row("SELECT result FROM swarm_artifact_transfers WHERE id=?1",[id],|r|r.get(0))?;tx.commit()?;Ok(serde_json::from_str::<Value>(&saved)?)})?;
                return Ok(Outcome::Committed {
                    operation_id: intent.transfer.operation_id,
                    value,
                });
            }
            Command::Entry { index, entry } => {
                ensure!(intent.transfer.upload, "download manifest is immutable");
                if !self.add_entry(id, index, &entry)? {
                    return Ok(Outcome::Committed {
                        operation_id: intent.transfer.operation_id,
                        value: self.reject(id)?,
                    });
                }
            }
            Command::Seal { count } => {
                ensure!(intent.transfer.upload, "download manifest is immutable");
                self.seal(id, count)?;
            }
            Command::Manifest { offset } => {
                let entries = self.entries(content)?;
                ensure!(
                    valid_manifest(&entries) && offset as usize <= entries.len(),
                    "manifest unavailable"
                );
                let end = (offset as usize + PAGE_SIZE).min(entries.len());
                return Ok(Outcome::Reply(Reply::Manifest {
                    entries: entries[offset as usize..end].to_vec(),
                    next: (end < entries.len()).then_some(end as u32),
                }));
            }
            Command::Commit => {
                let sealed: bool = self.db.with_connection(|db| {
                    Ok(db.query_row(
                        "SELECT sealed FROM swarm_artifact_transfers WHERE id=?1",
                        [content],
                        |r| r.get(0),
                    )?)
                })?;
                ensure!(sealed, "artifact manifest is incomplete");
                let entries = self.entries(content)?;
                io::verify_checked(&self.spool(content)?, &entries, check)?;
                let mut artifact = intent.artifact;
                artifact.entries = entries.len() as u32;
                artifact.bytes = entries.iter().try_fold(0u64, |sum, e| {
                    sum.checked_add(e.size).context("artifact size overflow")
                })?;
                let value = if intent.source_transfer.is_some() {
                    self.db.with_connection(|db|{let doc:String=db.query_row("SELECT document FROM swarm_artifact_catalog WHERE transfer_id=?1 AND workspace_id=?2",params![content,workspace],|r|r.get(0))?;Ok(json!({"artifact":serde_json::from_str::<Artifact>(&doc)?,"destination":intent.transfer.path}))})?
                } else {
                    json!({"artifact":artifact,"destination":if intent.transfer.upload{None}else{Some(&intent.transfer.path)}})
                };
                check()?;
                let value=self.db.with_connection(|db| {
                    let tx=db.transaction()?;
                    let existing:Option<String>=tx.query_row("SELECT result FROM swarm_artifact_transfers WHERE id=?1",[id],|r|r.get(0))?;
                    if let Some(saved)=existing { return Ok(serde_json::from_str::<Value>(&saved)?); }
                    if intent.source_transfer.is_none(){tx.execute("INSERT OR IGNORE INTO swarm_artifact_catalog VALUES(?1,?2,?3,?4)",params![artifact.id,workspace,id,serde_json::to_string(&artifact)?])?;}
                    tx.execute("UPDATE swarm_artifact_transfers SET result=?2 WHERE id=?1 AND result IS NULL",params![id,serde_json::to_string(&value)?])?;tx.commit()?;Ok(value)
                })?;
                return Ok(Outcome::Committed {
                    operation_id: intent.transfer.operation_id,
                    value,
                });
            }
            command => {
                let index = match &command {
                    Command::Status { index }
                    | Command::Write { index, .. }
                    | Command::Read { index, .. } => *index,
                    _ => unreachable!(),
                };
                let entries = self.entries(content)?;
                let entry = entries
                    .get(index as usize)
                    .context("artifact entry missing")?;
                ensure!(!entry.directory, "artifact entry is a directory");
                let path = io::data(&self.spool(content)?, index as usize);
                return Ok(Outcome::Reply(match command {
                    Command::Status { .. } => Reply::Status {
                        received: io::status(&path)?,
                    },
                    Command::Write { offset, bytes, .. } => {
                        ensure!(intent.transfer.upload, "artifact download is read only");
                        // Serialize chunk appends with other writers; never hold
                        // this lock while hashing a large completed file.
                        let received = self
                            .db
                            .with_connection(|_| io::write(&path, entry.size, offset, &bytes))?;
                        Reply::Status { received }
                    }
                    Command::Read { offset, length, .. } => {
                        ensure!(
                            !intent.transfer.upload
                                && offset
                                    .checked_add(length as u64)
                                    .is_some_and(|end| end <= entry.size),
                            "invalid artifact read"
                        );
                        Reply::Bytes {
                            offset,
                            bytes: io::read(&path, offset, length as usize)?,
                        }
                    }
                    _ => unreachable!(),
                }));
            }
        }
        Ok(Outcome::Reply(Reply::Accepted))
    }
}

pub fn definitions() -> Vec<Value> {
    vec![
        json!({"type":"function","name":LIST,"description":"List durable filesystem artifacts in this workspace, including provenance and evidence references. Bytes are never returned to the model. Use next_cursor to page.","parameters":{"type":"object","properties":{"cursor":{"type":"string"}},"required":["cursor"],"additionalProperties":false}}),
        json!({"type":"function","name":BROWSE,"description":"Browse files and directories in the registered app-server workspace on demand. Empty path selects the workspace root. Runtime and Git metadata, links and special files are excluded.","parameters":{"type":"object","properties":{"path":{"type":"string"},"cursor":{"type":"string"}},"required":["path","cursor"],"additionalProperties":false}}),
        json!({"type":"function","name":FETCH,"description":"Fetch an immutable artifact or snapshot an explicit app-server workspace file/directory into a new relative destination in the assigned workspace. Resumes large transfers. Does not merge or overwrite existing destinations. Use the returned evidence reference for provenance.","parameters":{"type":"object","properties":{"source":{"type":"string","enum":["artifact","workspace"]},"reference":{"type":"string"},"destination":{"type":"string"}},"required":["source","reference","destination"],"additionalProperties":false}}),
        json!({"type":"function","name":PUBLISH,"description":"Persist an explicit workspace file or directory on the owning app server for other Swarm agents. Path is relative to the assigned workspace. Includes empty directories and regular files; excludes runtime/Git metadata and rejects links and special files. Wait for the durable evidence reference before relying on publication. Does not verify a research conclusion.","parameters":{"type":"object","properties":{"path":{"type":"string"},"name":{"type":"string","maxLength":160},"description":{"type":"string","maxLength":4096}},"required":["path","name","description"],"additionalProperties":false}}),
    ]
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reference_tests {
    use super::*;

    #[test]
    fn citations_require_an_accepted_workspace_owned_manifest() {
        let root = std::env::temp_dir().join(format!(
            "beale-artifact-reference-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema("example-artifact-owner", &[MIGRATION])
            .unwrap();
        let entry = Entry {
            path: String::new(),
            directory: false,
            size: 1,
            sha256: "a".repeat(64),
            executable: false,
        };
        db.with_connection(|db| {
            db.execute(
                "INSERT INTO swarm_artifact_entries VALUES('transfer-example',0,?1)",
                [serde_json::to_string(&entry)?],
            )?;
            Ok(())
        })
        .unwrap();
        assert!(
            accepted_manifest(&db, "workspace-example", "artifact-example")
                .unwrap()
                .is_none()
        );
        db.with_connection(|db| {
            db.execute("INSERT INTO swarm_artifact_catalog VALUES('artifact-example','workspace-example','transfer-example','{}')",[])?;
            Ok(())
        }).unwrap();
        assert_eq!(
            accepted_manifest(&db, "workspace-example", "artifact-example").unwrap(),
            Some(vec![entry])
        );
        assert!(
            accepted_manifest(&db, "workspace-other", "artifact-example")
                .unwrap()
                .is_none()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
