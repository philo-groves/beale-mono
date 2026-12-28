//! Host-owned snapshots and transactional candidate/publication storage.
//! Content and receipts share SQLite's commit boundary; no guest path is used
//! as a host destination, and uploads are not evidence until publication.
use super::*;
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{io::Read, path::Path};

const MAX_HOST_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_TRANSFER_OPERATIONS: i64 = 16_384;
const MIGRATION: &str = "
CREATE TABLE runner_blobs(digest TEXT PRIMARY KEY, size INTEGER NOT NULL, bytes BLOB NOT NULL);
CREATE TABLE runner_snapshots(workspace_id TEXT NOT NULL, revision TEXT NOT NULL, document TEXT NOT NULL,
 PRIMARY KEY(workspace_id,revision));
CREATE TABLE runner_workspace_heads(workspace_id TEXT PRIMARY KEY, revision TEXT NOT NULL);
CREATE TABLE runner_uploads(assignment_id TEXT NOT NULL, digest TEXT NOT NULL, size INTEGER NOT NULL,
 received INTEGER NOT NULL DEFAULT 0, complete INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(assignment_id,digest));
CREATE TABLE runner_chunks(assignment_id TEXT NOT NULL, digest TEXT NOT NULL, offset INTEGER NOT NULL, bytes BLOB NOT NULL,
 PRIMARY KEY(assignment_id,digest,offset));
CREATE TABLE runner_artifacts(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, assignment_id TEXT NOT NULL,
 operation_id TEXT NOT NULL, document TEXT NOT NULL, UNIQUE(assignment_id,operation_id));
";

pub(super) fn migrate(db: &HostDatabase) -> anyhow::Result<()> {
    db.migrate_schema("runner-resources", &[MIGRATION])
}

/// Host lookup result. References identify accepted bytes, not a vulnerability
/// conclusion. Resolving them always requires workspace ownership.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedArtifact {
    pub artifact_id: String,
    pub evidence_ref: String,
    pub workspace_id: String,
    pub session_id: String,
    pub assignment_id: String,
    pub producing_operation_id: String,
    pub workspace_revision: String,
    pub candidate: ArtifactCandidate,
}

fn snapshot(db: &Connection, workspace: &str, revision: &str) -> anyhow::Result<WorkspaceSnapshot> {
    let document: Option<String> = db
        .query_row(
            "SELECT document FROM runner_snapshots WHERE workspace_id=?1 AND revision=?2",
            params![workspace, revision],
            |r| r.get(0),
        )
        .optional()?;
    Ok(serde_json::from_str(
        &document.ok_or_else(|| fault(ErrorCode::RevisionConflict))?,
    )?)
}

pub(super) fn check_snapshot(db: &Connection, assignment: &Assignment) -> anyhow::Result<()> {
    // Resource-free assignments remain valid without a staged workspace.
    if assignment.files.is_empty() && assignment.plugins.is_empty() {
        return Ok(());
    }
    let staged = snapshot(db, &assignment.workspace_id, &assignment.workspace_revision)?;
    ensure_code(
        assignment
            .files
            .iter()
            .all(|file| staged.files.contains(file))
            && staged.plugins == assignment.plugins,
        ErrorCode::ConfigChanged,
    )
}

fn head(db: &Connection, workspace: &str) -> anyhow::Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT revision FROM runner_workspace_heads WHERE workspace_id=?1",
            [workspace],
            |r| r.get(0),
        )
        .optional()?)
}

fn save_snapshot(db: &Connection, value: &WorkspaceSnapshot) -> anyhow::Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO runner_snapshots VALUES(?1,?2,?3)",
        params![
            value.workspace_id,
            value.revision,
            serde_json::to_string(value)?
        ],
    )?;
    db.execute("INSERT INTO runner_workspace_heads VALUES(?1,?2) ON CONFLICT(workspace_id) DO UPDATE SET revision=excluded.revision",
        params![value.workspace_id, value.revision])?;
    Ok(())
}

fn capacity(db: &Connection, additional: u64) -> anyhow::Result<()> {
    // Reservations include incomplete candidates and completed upload grants;
    // conservative double accounting prevents final assembly exceeding quota.
    let used: u64 = db.query_row("SELECT (SELECT coalesce(sum(size),0) FROM runner_blobs)+(SELECT coalesce(sum(size),0) FROM runner_uploads)", [], |r| r.get::<_,u32>(0).map(u64::from))?;
    ensure_code(
        used.saturating_add(additional) <= MAX_HOST_BYTES,
        ErrorCode::Unavailable,
    )
}

fn install(db: &Connection, blob: &Blob, bytes: &[u8]) -> anyhow::Result<()> {
    ensure_code(
        bytes.len() as u64 == blob.size && journal::digest(bytes) == blob.sha256,
        ErrorCode::Invalid,
    )?;
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runner_blobs WHERE digest=?1 AND size=?2)",
        params![blob.sha256, i64::try_from(blob.size)?],
        |r| r.get(0),
    )?;
    if !exists {
        capacity(db, blob.size)?;
        db.execute(
            "INSERT INTO runner_blobs VALUES(?1,?2,?3)",
            params![blob.sha256, i64::try_from(blob.size)?, bytes],
        )?;
    }
    Ok(())
}

fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn capture(root: &Path, relative: &str) -> anyhow::Result<(WorkspaceFile, Vec<u8>)> {
    ensure_code(workspace_path(relative), ErrorCode::Invalid)?;
    let mut path = root.to_path_buf();
    for component in relative.split('/') {
        path.push(component);
        ensure_code(
            !is_link(&std::fs::symlink_metadata(&path)?),
            ErrorCode::Invalid,
        )?;
    }
    ensure_code(path.canonicalize()?.starts_with(root), ErrorCode::Invalid)?;
    // Reject devices/FIFOs before open, which could otherwise block capture.
    let selected = std::fs::symlink_metadata(&path)?;
    ensure_code(
        selected.is_file() && !is_link(&selected) && selected.len() <= MAX_BLOB_BYTES,
        ErrorCode::Invalid,
    )?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(&path)?;
    let metadata = file.metadata()?;
    ensure_code(
        metadata.is_file() && !is_link(&metadata) && metadata.len() <= MAX_BLOB_BYTES,
        ErrorCode::Invalid,
    )?;
    let mut bytes = Vec::new();
    file.take(MAX_BLOB_BYTES + 1).read_to_end(&mut bytes)?;
    ensure_code(bytes.len() as u64 <= MAX_BLOB_BYTES, ErrorCode::Invalid)?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Ok((
        WorkspaceFile {
            path: relative.into(),
            blob: Blob {
                sha256: journal::digest(&bytes),
                size: bytes.len() as u64,
            },
            executable,
        },
        bytes,
    ))
}

impl Journal {
    /// Capture only explicitly selected registered-workspace files. Plugin
    /// snapshots come from PluginRuntime's portable-resource projection.
    /// `expected_revision` is None only for the first snapshot of a workspace.
    pub fn stage_workspace(
        &self,
        workspaces: &beale_workspaces::WorkspaceStore,
        workspace: &str,
        paths: &[String],
        plugins: &[beale_extender::PluginSnapshot],
        expected_revision: Option<&str>,
    ) -> anyhow::Result<WorkspaceSnapshot> {
        let root = workspaces
            .directory(workspace)
            .map_err(|_| fault(ErrorCode::Invalid))?;
        self.stage_directory(workspace, &root, paths, plugins, expected_revision)
    }

    pub(super) fn stage_directory(
        &self,
        workspace: &str,
        root: &Path,
        paths: &[String],
        plugins: &[beale_extender::PluginSnapshot],
        expected: Option<&str>,
    ) -> anyhow::Result<WorkspaceSnapshot> {
        self.stage_directory_inner(workspace, root, paths, plugins, expected, false)
    }

    /// Refresh required startup metadata while retaining canonical publications.
    /// New tasks receive only the explicitly selected startup files.
    #[cfg(feature = "swarm")]
    pub(crate) fn stage_task_workspace(
        &self,
        workspaces: &beale_workspaces::WorkspaceStore,
        workspace: &str,
        paths: &[String],
        plugins: &[beale_extender::PluginSnapshot],
        expected: Option<&str>,
    ) -> anyhow::Result<WorkspaceSnapshot> {
        let root = workspaces
            .directory(workspace)
            .map_err(|_| fault(ErrorCode::Invalid))?;
        let mut snapshot =
            self.stage_directory_inner(workspace, &root, paths, plugins, expected, true)?;
        snapshot.files.retain(|file| paths.contains(&file.path));
        Ok(snapshot)
    }

    fn stage_directory_inner(
        &self,
        workspace: &str,
        root: &Path,
        paths: &[String],
        plugins: &[beale_extender::PluginSnapshot],
        expected: Option<&str>,
        retain: bool,
    ) -> anyhow::Result<WorkspaceSnapshot> {
        ensure_code(
            valid_id(workspace) && paths.len() <= MAX_WORKSPACE_FILES && plugins.len() <= 128,
            ErrorCode::Invalid,
        )?;
        ensure_code(
            !is_link(&std::fs::symlink_metadata(root)?) && root.is_dir(),
            ErrorCode::Invalid,
        )?;
        let root = root.canonicalize()?;
        let mut files = if retain {
            match expected {
                Some(revision) => self
                    .db
                    .with_connection(|db| Ok(snapshot(db, workspace, revision)?.files))?,
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let mut content = Vec::new();
        let mut total = files.iter().map(|file| file.blob.size).sum::<u64>();
        for path in paths {
            let (file, bytes) = capture(&root, path)?;
            if retain {
                files.retain(|old| {
                    if old.path == file.path {
                        total = total.saturating_sub(old.blob.size);
                        false
                    } else {
                        true
                    }
                });
            }
            total = total.saturating_add(file.blob.size);
            ensure_code(total <= MAX_TRANSFER_BYTES, ErrorCode::Invalid)?;
            content.push((file.blob.clone(), bytes));
            files.push(file);
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        validate_workspace_files(&files).map_err(|_| fault(ErrorCode::Invalid))?;
        let mut manifests = Vec::new();
        let mut names = std::collections::HashSet::new();
        for plugin in plugins {
            plugin.validate()?;
            ensure_code(names.insert(&plugin.manifest.plugin), ErrorCode::Invalid)?;
            for resource in &plugin.resources {
                total = total.saturating_add(resource.file.size);
                ensure_code(total <= MAX_TRANSFER_BYTES, ErrorCode::Invalid)?;
                content.push((
                    Blob {
                        sha256: resource.file.sha256.clone(),
                        size: resource.file.size,
                    },
                    resource.bytes.clone(),
                ));
            }
            manifests.push(plugin.manifest.clone());
        }
        manifests.sort_by(|a, b| a.plugin.cmp(&b.plugin));
        validate_resources(&files, &manifests).map_err(|_| fault(ErrorCode::Invalid))?;
        // An opaque revision prevents ABA when source content returns to an
        // earlier value after another staging/publication operation.
        let revision = Uuid::new_v4().to_string();
        let staged = WorkspaceSnapshot {
            workspace_id: workspace.into(),
            revision,
            files,
            plugins: manifests,
        };
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current = head(&tx, workspace)?;
            ensure_code(current.as_deref() == expected, ErrorCode::RevisionConflict)?;
            for (blob, bytes) in &content {
                install(&tx, blob, bytes)?;
            }
            save_snapshot(&tx, &staged)?;
            tx.commit()?;
            Ok(staged)
        })
    }

    pub fn workspace_snapshot(&self, workspace: &str) -> anyhow::Result<WorkspaceSnapshot> {
        self.db.with_connection(|db| {
            snapshot(
                db,
                workspace,
                &head(db, workspace)?.ok_or_else(|| fault(ErrorCode::RevisionConflict))?,
            )
        })
    }

    pub fn published_artifact(
        &self,
        workspace: &str,
        evidence_ref: &str,
    ) -> anyhow::Result<PublishedArtifact> {
        let id = evidence_ref
            .strip_prefix("artifact:")
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let document: Option<String> = db
                .query_row(
                    "SELECT document FROM runner_artifacts WHERE workspace_id=?1 AND id=?2",
                    params![workspace, id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(serde_json::from_str(
                &document.ok_or_else(|| fault(ErrorCode::Invalid))?,
            )?)
        })
    }

    /// Host consumers resolve accepted bytes without exposing a database path.
    pub fn artifact_bytes(&self, workspace: &str, evidence_ref: &str) -> anyhow::Result<Vec<u8>> {
        let artifact = self.published_artifact(workspace, evidence_ref)?;
        self.db
            .with_connection(|db| blob_bytes(db, &artifact.candidate.blob))
    }

    pub(super) fn transfer(
        &self,
        principal: &Principal,
        request: &Request,
        time: u64,
    ) -> anyhow::Result<Response> {
        let context = context(request).ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let generation: i64 = tx.query_row("SELECT generation FROM runner_hosts WHERE id=?1", [&principal.runner_id], |r| r.get(0))?;
            ensure_code(generation == principal.generation && principal.expires > time, ErrorCode::StaleLease)?;
            let (assignment, _, completed) = journal::saved_assignment(&tx, &context.lease.assignment_id)?;
            ensure_code(assignment.runner_id == principal.runner_id && assignment.lease == context.lease && assignment.lease_expires_at_ms > time, ErrorCode::StaleLease)?;
            ensure_code(assignment.config_revision == context.config_revision, ErrorCode::ConfigChanged)?;
            if let Request::ReadBlob(op) = request {
                authorize_blob(&tx, &assignment, &op.payload.blob)?;
                let bytes = range_bytes(&tx, &op.payload.blob, op.payload.offset, u64::from(op.payload.length))?;
                return Ok(Response::Blob(BlobChunk {blob: op.payload.blob.clone(), offset: op.payload.offset, bytes}));
            }
            // Intent, content mutation, revision and receipt use one transaction.
            // A crash rolls all of them back or retains all of them. Retrying
            // cannot turn an uncertain guest execution into another execution.
            let mut payload = serde_json::to_value(request)?;
            payload["payload"]["context"]["lease"]["epoch"] = serde_json::json!(0);
            let fingerprint = journal::digest(&serde_json::to_vec(&payload)?);
            let existing: Option<(String, Option<String>)> = tx.query_row(
                "SELECT fingerprint,response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=0",
                params![assignment.lease.assignment_id, context.operation_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((old, response)) = existing {
                ensure_code(old == fingerprint, ErrorCode::OperationConflict)?;
                return Ok(serde_json::from_str(&response.ok_or_else(|| fault(ErrorCode::Indeterminate))?)?);
            }
            ensure_code(!completed, ErrorCode::RevisionConflict)?;
            let count: i64 = tx.query_row("SELECT count(*) FROM runner_operations WHERE assignment_id=?1 AND kind IN ('write_blob','discard_upload','publish_artifact')",
                [&assignment.lease.assignment_id], |r| r.get(0))?;
            ensure_code(count < MAX_TRANSFER_OPERATIONS, ErrorCode::Unavailable)?;
            // Chunk content is kept once in content storage, not repeated as a
            // JSON byte array in the operation journal. Fingerprints bind it.
            if let Request::WriteBlob(_) = request { payload["payload"]["payload"]["bytes"] = serde_json::Value::Null; }
            tx.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request) VALUES(?1,?2,0,?3,?4,'running',NULL,?5)",
                params![assignment.lease.assignment_id, context.operation_id, payload["kind"].as_str(), fingerprint, serde_json::to_string(&payload)?])?;
            let response = match request {
                Request::WriteBlob(op) => write_chunk(&tx, &assignment, &op.payload)?,
                Request::DiscardUpload(op) => {
                    let complete: Option<(u32,bool)> = tx.query_row("SELECT size,complete FROM runner_uploads WHERE assignment_id=?1 AND digest=?2",
                        params![assignment.lease.assignment_id,op.payload.sha256], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
                    ensure_code(complete.is_none_or(|(size,complete)| u64::from(size) == op.payload.size && !complete), ErrorCode::OperationConflict)?;
                    tx.execute("DELETE FROM runner_chunks WHERE assignment_id=?1 AND digest=?2", params![assignment.lease.assignment_id,op.payload.sha256])?;
                    tx.execute("DELETE FROM runner_uploads WHERE assignment_id=?1 AND digest=?2", params![assignment.lease.assignment_id,op.payload.sha256])?;
                    Response::Accepted
                }
                Request::PublishArtifact(op) => publish(&tx, &assignment, context, &op.payload)?,
                _ => return Err(fault(ErrorCode::Invalid)),
            };
            journal::put_response(&tx, context, 0, &response, "committed", time)?;
            tx.commit()?;
            Ok(response)
        })
    }
}

fn blob_bytes(db: &Connection, blob: &Blob) -> anyhow::Result<Vec<u8>> {
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT bytes FROM runner_blobs WHERE digest=?1 AND size=?2",
            params![blob.sha256, i64::try_from(blob.size)?],
            |r| r.get(0),
        )
        .optional()?;
    let bytes = bytes.ok_or_else(|| fault(ErrorCode::Invalid))?;
    ensure_code(
        bytes.len() as u64 == blob.size && journal::digest(&bytes) == blob.sha256,
        ErrorCode::Unavailable,
    )?;
    Ok(bytes)
}
fn range_bytes(db: &Connection, blob: &Blob, offset: u64, length: u64) -> anyhow::Result<Vec<u8>> {
    let bytes: Option<Vec<u8>> = db.query_row("SELECT CASE WHEN ?4=0 THEN X'' ELSE substr(bytes,?3+1,?4) END FROM runner_blobs WHERE digest=?1 AND size=?2",
        params![blob.sha256, i64::try_from(blob.size)?, i64::try_from(offset)?, i64::try_from(length)?], |r| r.get(0)).optional()?;
    let bytes = bytes.ok_or_else(|| fault(ErrorCode::Invalid))?;
    ensure_code(bytes.len() as u64 == length, ErrorCode::Unavailable)?;
    Ok(bytes)
}
fn authorize_blob(db: &Connection, assignment: &Assignment, blob: &Blob) -> anyhow::Result<()> {
    let granted = assignment.files.iter().any(|file| file.blob == *blob)
        || assignment
            .plugins
            .iter()
            .flat_map(|plugin| &plugin.files)
            .any(|file| file.sha256 == blob.sha256 && file.size == blob.size);
    if granted {
        check_snapshot(db, assignment)?;
        return Ok(());
    }
    let uploaded: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM runner_uploads WHERE assignment_id=?1 AND digest=?2 AND size=?3 AND complete=1)",
        params![assignment.lease.assignment_id, blob.sha256, i64::try_from(blob.size)?], |r| r.get(0))?;
    ensure_code(uploaded, ErrorCode::Invalid)
}

fn write_chunk(
    db: &Connection,
    assignment: &Assignment,
    chunk: &BlobChunk,
) -> anyhow::Result<Response> {
    let blob = &chunk.blob;
    let assignment_id = &assignment.lease.assignment_id;
    let end = chunk.offset + chunk.bytes.len() as u64;
    ensure_code(
        chunk.offset.is_multiple_of(MAX_BLOB_CHUNK_BYTES as u64)
            && (chunk.bytes.len() == MAX_BLOB_CHUNK_BYTES || end == blob.size),
        ErrorCode::Invalid,
    )?;
    let previous: Option<(u64,u64,bool)> = db.query_row("SELECT size,received,complete FROM runner_uploads WHERE assignment_id=?1 AND digest=?2",
        params![assignment_id,blob.sha256], |r| Ok((u64::from(r.get::<_,u32>(0)?),u64::from(r.get::<_,u32>(1)?),r.get(2)?))).optional()?;
    let (received, complete) = if let Some((size, received, complete)) = previous {
        ensure_code(size == blob.size, ErrorCode::OperationConflict)?;
        (received, complete)
    } else {
        let (reserved, count): (u64, u64) = db.query_row(
            "SELECT coalesce(sum(size),0),count(*) FROM runner_uploads WHERE assignment_id=?1",
            [assignment_id],
            |r| {
                Ok((
                    u64::from(r.get::<_, u32>(0)?),
                    u64::from(r.get::<_, u32>(1)?),
                ))
            },
        )?;
        ensure_code(
            reserved.saturating_add(blob.size) <= MAX_TRANSFER_BYTES
                && count < MAX_WORKSPACE_FILES as u64,
            ErrorCode::Unavailable,
        )?;
        capacity(db, blob.size.saturating_mul(2))?;
        db.execute(
            "INSERT INTO runner_uploads(assignment_id,digest,size) VALUES(?1,?2,?3)",
            params![assignment_id, blob.sha256, i64::try_from(blob.size)?],
        )?;
        (0, false)
    };
    if complete || chunk.offset < received {
        ensure_code(end <= received, ErrorCode::OperationConflict)?;
        let saved: Vec<u8> = if complete {
            range_bytes(db, blob, chunk.offset, chunk.bytes.len() as u64)?
        } else {
            db.query_row("SELECT bytes FROM runner_chunks WHERE assignment_id=?1 AND digest=?2 AND offset=?3", params![assignment_id,blob.sha256,i64::try_from(chunk.offset)?], |r| r.get(0))?
        };
        ensure_code(saved == chunk.bytes, ErrorCode::OperationConflict)?;
        return Ok(Response::BlobStored {
            blob: blob.clone(),
            received_bytes: received,
            complete,
        });
    }
    ensure_code(chunk.offset == received, ErrorCode::OperationConflict)?;
    db.execute(
        "INSERT INTO runner_chunks VALUES(?1,?2,?3,?4)",
        params![
            assignment_id,
            blob.sha256,
            i64::try_from(chunk.offset)?,
            chunk.bytes
        ],
    )?;
    let complete = end == blob.size;
    if complete {
        let mut bytes = Vec::with_capacity(blob.size as usize);
        let mut statement = db.prepare(
            "SELECT bytes FROM runner_chunks WHERE assignment_id=?1 AND digest=?2 ORDER BY offset",
        )?;
        for part in statement.query_map(params![assignment_id, blob.sha256], |r| {
            r.get::<_, Vec<u8>>(0)
        })? {
            bytes.extend(part?);
        }
        install(db, blob, &bytes)?;
        db.execute(
            "DELETE FROM runner_chunks WHERE assignment_id=?1 AND digest=?2",
            params![assignment_id, blob.sha256],
        )?;
    }
    db.execute(
        "UPDATE runner_uploads SET received=?3,complete=?4 WHERE assignment_id=?1 AND digest=?2",
        params![assignment_id, blob.sha256, i64::try_from(end)?, complete],
    )?;
    Ok(Response::BlobStored {
        blob: blob.clone(),
        received_bytes: end,
        complete,
    })
}

fn publish(
    db: &Connection,
    assignment: &Assignment,
    context: &OperationContext,
    candidate: &ArtifactCandidate,
) -> anyhow::Result<Response> {
    authorize_blob(db, assignment, &candidate.blob)?;
    // Verify accepted content again at the publication boundary.
    blob_bytes(db, &candidate.blob)?;
    snapshot(db, &assignment.workspace_id, &assignment.workspace_revision)?;
    ensure_code(
        head(db, &assignment.workspace_id)?.as_deref()
            == Some(candidate.workspace_revision.as_str()),
        ErrorCode::RevisionConflict,
    )?;
    let producer: Option<(String,String)> = db.query_row("SELECT kind,response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND state='committed' ORDER BY attempt DESC LIMIT 1",
        params![assignment.lease.assignment_id,candidate.producing_operation_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (kind, response) = producer.ok_or_else(|| fault(ErrorCode::OperationConflict))?;
    ensure_code(
        kind == "call_tool"
            && matches!(
                serde_json::from_str::<Response>(&response)?,
                Response::ToolResult(ToolResult {
                    is_error: false,
                    ..
                })
            ),
        ErrorCode::OperationConflict,
    )?;
    let mut next = snapshot(db, &assignment.workspace_id, &candidate.workspace_revision)?;
    // Replace exact paths only; reject case aliases and file/directory collisions.
    next.files.retain(|file| file.path != candidate.path);
    next.files.push(WorkspaceFile {
        path: candidate.path.clone(),
        blob: candidate.blob.clone(),
        executable: false,
    });
    next.files.sort_by(|a, b| a.path.cmp(&b.path));
    validate_resources(&next.files, &next.plugins).map_err(|_| fault(ErrorCode::Invalid))?;
    next.revision = Uuid::new_v4().to_string();
    let id = Uuid::new_v4().to_string();
    let artifact = PublishedArtifact {
        artifact_id: id.clone(),
        evidence_ref: format!("artifact:{id}"),
        workspace_id: assignment.workspace_id.clone(),
        session_id: assignment.session_id.clone(),
        assignment_id: assignment.lease.assignment_id.clone(),
        producing_operation_id: candidate.producing_operation_id.clone(),
        workspace_revision: next.revision.clone(),
        candidate: candidate.clone(),
    };
    db.execute(
        "INSERT INTO runner_artifacts VALUES(?1,?2,?3,?4,?5)",
        params![
            id,
            assignment.workspace_id,
            assignment.lease.assignment_id,
            context.operation_id,
            serde_json::to_string(&artifact)?
        ],
    )?;
    save_snapshot(db, &next)?;
    Ok(Response::ArtifactAccepted {
        artifact_id: id,
        evidence_ref: artifact.evidence_ref,
        workspace_revision: next.revision,
    })
}
