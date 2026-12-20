//! Portable, checksummed surface exports. No credentials or database handles cross the API.
use super::*;
use anyhow::{Context, Result, ensure};
use beale_contracts::{surfaces as wire, tool_error::ToolError};
use beale_storage::rusqlite::{TransactionBehavior, params};
use prost::Message;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use surface_db::{meta, sql, unsigned};

fn frame(
    writer: &mut impl Write,
    hash: &mut Sha256,
    value: wire::TransferFrame,
    hashed: bool,
) -> Result<()> {
    let bytes = value.encode_to_vec();
    ensure!(
        bytes.len() <= wire::MAX_TRANSFER_FRAME,
        "surface transfer frame exceeds bound"
    );
    let length = u32::try_from(bytes.len())?.to_be_bytes();
    writer.write_all(&length)?;
    writer.write_all(&bytes)?;
    if hashed {
        hash.update(length);
        hash.update(bytes);
    }
    Ok(())
}
fn next(reader: &mut impl Read) -> Result<Option<(wire::TransferFrame, Vec<u8>)>> {
    let mut length = [0; 4];
    let n = reader.read(&mut length[..1])?;
    if n == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut length[1..])?;
    let size = u32::from_be_bytes(length) as usize;
    ensure!(
        size > 0 && size <= wire::MAX_TRANSFER_FRAME,
        ToolError::invalid("invalid surface transfer frame size")
    );
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    let message = wire::TransferFrame::decode(bytes.as_slice())?;
    let fields = usize::from(message.header.is_some())
        + usize::from(message.record.is_some())
        + usize::from(message.revision.is_some())
        + usize::from(message.threat_model.is_some())
        + usize::from(message.receipt.is_some())
        + usize::from(!message.final_sha256.is_empty());
    ensure!(
        fields == 1,
        ToolError::invalid("surface transfer frame must contain one item")
    );
    let mut framed = length.to_vec();
    framed.extend(bytes);
    Ok(Some((message, framed)))
}
impl WorkspaceStore {
    pub fn export_surfaces(&self, workspace: &str, writer: &mut impl Write) -> Result<()> {
        let entry = self
            .entry(workspace)
            .map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        let snapshot = self.db.read_snapshot()?;
        snapshot.with_connection(|db|{
            let(revision,next_id,scope_revision)=meta(db,workspace)?;let mut hash=Sha256::new();
            frame(writer,&mut hash,wire::TransferFrame{header:Some(wire::TransferHeader{version:1,workspace_id:workspace.into(),mode:entry.mode.context("workspace mode missing")? as i32,map_revision:revision,scope_revision,next_surface_number:next_id}),..Default::default()},true)?;
            let mut q=db.prepare("SELECT id,ordinal FROM surface_records WHERE workspace_id=?1 ORDER BY number")?;
            for row in q.query_map([workspace],|r|Ok((r.get::<_,String>(0)?,unsigned(r,1)?)))?{
                let(id,ordinal)=row?;let(s,retired)=surface_db::read_one(db,workspace,&id,false)?.context("surface missing from snapshot")?;
                let transfer=wire::TransferRecord{ordinal,created_at_ms:s.created_at_ms,updated_at_ms:s.updated_at_ms,created_by:s.created_by.clone(),record:Some(wire::Record{revision:s.revision,retired,surface:Some(surface_dto(s).map_err(WorkspaceError::tool_boundary)?)})};
                frame(writer,&mut hash,wire::TransferFrame{record:Some(transfer),..Default::default()},true)?;
                let mut history=db.prepare("SELECT document FROM surface_revisions WHERE workspace_id=?1 AND surface_id=?2 ORDER BY number")?;
                for row in history.query_map(params![workspace,id],|r|r.get::<_,String>(0))?{
                    let r:StoredRevision=serde_json::from_str(&row?)?;
                    let revision=beale_contracts::v1::SurfaceRevision{number:r.number,at_ms:r.at_ms,actor:r.actor,action:r.action,changes:r.changes.into_iter().map(|c|beale_contracts::v1::SurfaceChange{field:c.field,before_json:c.before_json,after_json:c.after_json}).collect()};
                    frame(writer,&mut hash,wire::TransferFrame{revision:Some(wire::TransferRevision{surface_id:id.clone(),revision:Some(revision)}),..Default::default()},true)?;
                }
            }
            let mut models=db.prepare("SELECT document FROM surface_threat_models WHERE workspace_id=?1 ORDER BY surface_id")?;
            for row in models.query_map([workspace],|r|r.get::<_,String>(0))?{let model:threat_model::StoredThreatModel=serde_json::from_str(&row?)?;frame(writer,&mut hash,wire::TransferFrame{threat_model:Some(threat_model::dto(&model)),..Default::default()},true)?;}
            let mut receipts=db.prepare("SELECT target,operation,request_hash,result FROM surface_operation_receipts WHERE workspace_id=?1 ORDER BY target,operation")?;
            for row in receipts.query_map([workspace],|r|Ok(wire::TransferReceipt{target:r.get(0)?,operation_id:r.get(1)?,request_hash:r.get(2)?,result:r.get(3)?}))?{frame(writer,&mut hash,wire::TransferFrame{receipt:Some(row?),..Default::default()},true)?;}
            let digest=hash.clone().finalize().to_vec();frame(writer,&mut hash,wire::TransferFrame{final_sha256:digest,..Default::default()},false)?;Ok(())
        })
    }
    /// Import into an empty registered workspace. Forking is explicit; IDs remain
    /// local to the destination workspace and external evidence references are retained.
    pub fn import_surfaces(
        &self,
        workspace: &str,
        reader: &mut impl Read,
        fork: bool,
    ) -> Result<wire::Page> {
        let entry = self
            .entry(workspace)
            .map_err(WorkspaceError::tool_boundary)?;
        let descriptor = Self::descriptor(&entry).map_err(WorkspaceError::tool_boundary)?;
        ensure!(
            descriptor.surfaces.is_empty() && descriptor.retired_surfaces.is_empty(),
            ToolError::conflict(
                "import requires an empty workspace; migrate existing surfaces first"
            )
        );
        let (first, encoded) = next(reader)?.context(ToolError::invalid("empty surface export"))?;
        let header = first
            .header
            .context(ToolError::invalid("surface export header missing"))?;
        ensure!(
            header.version == 1
                && header.map_revision > 0
                && header.scope_revision > 0
                && header.next_surface_number > 0,
            ToolError::invalid("unsupported surface export")
        );
        ensure!(
            header.workspace_id == workspace || fork,
            ToolError::conflict("export belongs to another workspace; explicit fork required")
        );
        ensure!(
            entry.mode.is_some_and(|m| m as i32 == header.mode),
            ToolError::invalid("surface export workspace mode differs")
        );
        let mut hash = Sha256::new();
        hash.update(encoded);
        let staging_path = self
            .root
            .join(format!("surface-staging-{}.sqlite", Uuid::new_v4()));
        let _cleanup = TemporaryImport(staging_path.clone());
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging_path)?;
        HostDatabase::protect_database_file(&self.root, &staging_path)?;
        let mut staging = beale_storage::rusqlite::Connection::open(&staging_path)?;
        staging.execute_batch(surface_db::SCHEMA)?;
        let mut result = (|| {
            let db = &mut staging;

            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let count: i64 = tx.query_row(
                "SELECT count(*) FROM surface_records WHERE workspace_id=?1",
                [workspace],
                |r| r.get(0),
            )?;
            ensure!(
                count == 0,
                ToolError::conflict(
                    "surface import requires an empty workspace; existing data is retained"
                )
            );
            let pending: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM surface_operation_receipts WHERE workspace_id=?1)",
                [workspace],
                |r| r.get(0),
            )?;
            ensure!(
                !pending,
                ToolError::conflict("workspace has existing operation receipts")
            );
            tx.execute("INSERT INTO surface_workspaces(workspace_id,revision,next_id,scope_revision,source_digest) VALUES(?1,?2,?3,?4,'import') ON CONFLICT(workspace_id) DO UPDATE SET revision=excluded.revision,next_id=excluded.next_id,scope_revision=excluded.scope_revision,source_digest=excluded.source_digest",params![workspace,sql(header.map_revision)?,sql(header.next_surface_number)?,sql(header.scope_revision)?])?;
            let mut seen = HashSet::new();
            let mut models = HashSet::new();
            let mut active = 0;
            let mut finished = false;
            while let Some((frame, bytes)) = next(reader)? {
                if !frame.final_sha256.is_empty() {
                    ensure!(
                        frame.final_sha256 == hash.clone().finalize().to_vec(),
                        ToolError::invalid("surface export checksum mismatch")
                    );
                    ensure!(
                        next(reader)?.is_none(),
                        ToolError::invalid("unexpected data after surface export")
                    );
                    finished = true;
                    break;
                }
                hash.update(bytes);
                if let Some(r) = frame.record {
                    let record = r
                        .record
                        .context(ToolError::invalid("surface record missing"))?;
                    let dto = record
                        .surface
                        .context(ToolError::invalid("surface definition missing"))?;
                    let number = surface_number(&dto.id)
                        .context(ToolError::invalid("invalid surface ID"))?;
                    ensure!(
                        number < header.next_surface_number
                            && seen.insert(dto.id.clone())
                            && record.revision > 0
                            && dto.lineage.is_empty(),
                        ToolError::invalid("invalid surface record identity or revision")
                    );
                    let definition = validate_definition(
                        dto.definition
                            .context(ToolError::invalid("surface definition required"))?,
                    )
                    .map_err(WorkspaceError::tool_boundary)?;
                    let relationships = dto
                        .relationships
                        .into_iter()
                        .map(|r| {
                            Ok(StoredRelationship {
                                target_id: r.target_id,
                                label: r.label,
                                type_id: r.type_id,
                                evidence_refs: validate_evidence_refs(r.evidence_refs)
                                    .map_err(WorkspaceError::tool_boundary)?,
                            })
                        })
                        .collect::<Result<_>>()?;
                    let mut surface: StoredSurface =
                        serde_json::from_value(serde_json::json!({"id":dto.id}))?;
                    surface.definition = Some(definition);
                    surface.relationships = relationships;
                    surface.revision = record.revision;
                    surface.created_at_ms = r.created_at_ms;
                    surface.updated_at_ms = r.updated_at_ms;
                    surface.created_by = r.created_by;
                    surface = surface_db::hydrate(surface);
                    validate_map_mode(
                        entry.mode.context("mode missing")?,
                        std::slice::from_ref(&surface),
                    )
                    .map_err(WorkspaceError::tool_boundary)?;
                    surface_db::put(
                        &tx,
                        workspace,
                        &surface,
                        usize::try_from(r.ordinal)?,
                        record.retired,
                        header.map_revision,
                    )?;
                    active += usize::from(!record.retired);
                    ensure!(
                        active <= beale_contracts::MAX_WORKSPACE_SURFACES
                            && seen.len() <= 1_000_000,
                        ToolError::invalid("surface export exceeds record bound")
                    );
                } else if let Some(r) = frame.revision {
                    ensure!(
                        seen.contains(&r.surface_id),
                        ToolError::invalid("revision precedes its surface")
                    );
                    let r0 = r.revision.context(ToolError::invalid("revision missing"))?;
                    ensure!(
                        r0.number > 0 && r0.at_ms > 0,
                        ToolError::invalid("invalid surface revision")
                    );
                    let revision = StoredRevision {
                        number: r0.number,
                        at_ms: r0.at_ms,
                        actor: r0.actor,
                        action: r0.action,
                        changes: r0
                            .changes
                            .into_iter()
                            .map(|c| StoredChange {
                                field: c.field,
                                before_json: c.before_json,
                                after_json: c.after_json,
                            })
                            .collect(),
                    };
                    for c in &revision.changes {
                        serde_json::from_str::<serde_json::Value>(&c.before_json)?;
                        serde_json::from_str::<serde_json::Value>(&c.after_json)?;
                    }
                    tx.execute(
                        "INSERT INTO surface_revisions VALUES(?1,?2,?3,?4)",
                        params![
                            workspace,
                            r.surface_id,
                            sql(revision.number)?,
                            serde_json::to_string(&revision)?
                        ],
                    )?;
                } else if let Some(model) = frame.threat_model {
                    ensure!(
                        seen.contains(&model.surface_id) && models.insert(model.surface_id.clone()),
                        ToolError::invalid("unknown threat model surface")
                    );
                    let stored =
                        threat_model::from_export(model).map_err(WorkspaceError::tool_boundary)?;
                    surface_db::write_threat(&tx, workspace, &stored)?;
                } else if let Some(receipt) = frame.receipt {
                    ensure!(
                        beale_contracts::valid_id(&receipt.operation_id)
                            && receipt.request_hash.len() == 64
                            && receipt.request_hash.bytes().all(|b| b.is_ascii_hexdigit()),
                        ToolError::invalid("invalid mutation receipt")
                    );
                    ensure!(
                        ["manifest", "batch", "tool"].contains(&receipt.target.as_str())
                            || seen.contains(&receipt.target),
                        ToolError::invalid("unknown receipt target")
                    );
                    if !fork {
                        tx.execute(
                            "INSERT INTO surface_operation_receipts VALUES(?1,?2,?3,?4,?5)",
                            params![
                                workspace,
                                receipt.target,
                                receipt.operation_id,
                                receipt.request_hash,
                                receipt.result
                            ],
                        )?;
                    }
                } else {
                    anyhow::bail!(ToolError::invalid("unexpected export header"));
                }
            }
            ensure!(finished, ToolError::invalid("surface export is truncated"));
            for id in &seen {
                let (surface, retired) = surface_db::read_one(&tx, workspace, id, false)?
                    .context("imported surface missing")?;
                let(count,min,max):(i64,i64,i64)=tx.query_row("SELECT count(*),coalesce(min(number),0),coalesce(max(number),0) FROM surface_revisions WHERE workspace_id=?1 AND surface_id=?2",params![workspace,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
                ensure!(
                    min == 1 && max == sql(surface.revision)? && count == max,
                    ToolError::invalid("incomplete surface revision history")
                );
                if !retired {
                    surface_api::validate_record_graph(&tx, workspace, &surface)?;
                }
            }
            let cursor = tx.query_row(
                "SELECT coalesce(max(sequence),0) FROM surface_changes WHERE workspace_id=?1",
                [workspace],
                |r| unsigned(r, 0),
            )?;
            tx.commit()?;
            Ok(wire::Page {
                map_revision: header.map_revision,
                total_active: active as u64,
                change_cursor: cursor,
                ..Default::default()
            })
        })()?;
        drop(staging);
        result.change_cursor=self.db.with_connection(|db|{
            db.execute("ATTACH DATABASE ?1 AS surface_import",[staging_path.to_string_lossy().as_ref()])?;
            let published=(||{
                let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let occupied:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM surface_records WHERE workspace_id=?1) OR EXISTS(SELECT 1 FROM surface_operation_receipts WHERE workspace_id=?1)",[workspace],|r|r.get(0))?;
                ensure!(!occupied,ToolError::conflict("surface import requires an empty workspace; existing data is retained"));
                tx.execute("INSERT INTO surface_workspaces(workspace_id,revision,next_id,scope_revision,source_digest) VALUES(?1,?2,?3,?4,'import') ON CONFLICT(workspace_id) DO UPDATE SET revision=excluded.revision,next_id=excluded.next_id,scope_revision=excluded.scope_revision,source_digest=excluded.source_digest",params![workspace,sql(header.map_revision)?,sql(header.next_surface_number)?,sql(header.scope_revision)?])?;
                for table in ["surface_records","surface_relationships","surface_revisions","surface_threat_models","surface_operation_receipts"]{tx.execute(&format!("INSERT INTO main.{table} SELECT * FROM surface_import.{table} WHERE workspace_id=?1"),[workspace])?;}
                tx.execute("INSERT INTO main.surface_search(rowid,workspace_id,surface_id,content) SELECT r.rowid,s.workspace_id,s.surface_id,s.content FROM surface_import.surface_search s JOIN main.surface_records r ON r.workspace_id=s.workspace_id AND r.id=s.surface_id WHERE s.workspace_id=?1",[workspace])?;
                tx.execute("INSERT INTO main.surface_changes(workspace_id,map_revision,surface_id,record_revision,retired) SELECT workspace_id,map_revision,surface_id,record_revision,retired FROM surface_import.surface_changes WHERE workspace_id=?1 ORDER BY sequence",[workspace])?;
                let cursor=tx.query_row("SELECT coalesce(max(sequence),0) FROM surface_changes WHERE workspace_id=?1",[workspace],|r|unsigned(r,0))?;tx.commit()?;Ok(cursor)
            })();
            let detached=db.execute("DETACH DATABASE surface_import",[]);let result=published?;detached?;Ok(result)
        })?;
        self.finish_surface_descriptor(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        Ok(result)
    }
}

struct TemporaryImport(PathBuf);
impl Drop for TemporaryImport {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct ChannelWriter(tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>);
impl Write for ChannelWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        tokio::runtime::Handle::current()
            .block_on(async {
                tokio::time::timeout(
                    std::time::Duration::from_secs(30),
                    self.0.send(Ok(Bytes::copy_from_slice(bytes))),
                )
                .await
            })
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "export receiver stalled")
            })?
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "export receiver closed")
            })?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub(super) fn routes() -> Router<WorkspaceState> {
    Router::new()
        .route(wire::EXPORT_PATH, axum::routing::get(export))
        .route(
            wire::IMPORT_PATH,
            axum::routing::post(import).layer(DefaultBodyLimit::disable()),
        )
}
async fn export(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    state.store.entry(&id).map_err(|e| e.status())?;
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    tokio::task::spawn_blocking(move || {
        let mut writer = ChannelWriter(sender.clone());
        if state.store.export_surfaces(&id, &mut writer).is_err() {
            let _ = sender.try_send(Err(std::io::Error::other("surface export failed")));
        }
    });
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async {
        receiver.recv().await.map(|item| (item, receiver))
    });
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/vnd.beale.surfaces",
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=surfaces.beale",
            ),
        ],
        axum::body::Body::from_stream(stream),
    ))
}
#[derive(Deserialize)]
struct ImportOptions {
    #[serde(default)]
    fork: bool,
}
async fn import(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    axum::extract::Query(options): axum::extract::Query<ImportOptions>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    use futures_util::StreamExt;
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    state.store.entry(&id).map_err(|e| e.status())?;
    let path = state
        .store
        .root
        .join(format!("surface-import-{}.tmp", Uuid::new_v4()));
    let cleanup = TemporaryImport(path.clone());
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let mut stream = body.into_data_stream();
    let mut length = 0u64;
    let mut failure = None;
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(chunk) => {
                length += chunk.len() as u64;
                if length > 8_000_000_000 {
                    failure = Some(StatusCode::PAYLOAD_TOO_LARGE);
                    break;
                }
                if tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
                    .await
                    .is_err()
                {
                    failure = Some(StatusCode::INTERNAL_SERVER_ERROR);
                    break;
                }
            }
            Err(_) => {
                failure = Some(StatusCode::BAD_REQUEST);
                break;
            }
        }
    }
    drop(file);
    if let Some(error) = failure {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(error);
    }
    let result = tokio::task::spawn_blocking(move || {
        let _cleanup = cleanup;
        let result = (|| {
            let file = fs::File::open(&path)?;
            state
                .store
                .import_surfaces(&id, &mut std::io::BufReader::new(file), options.fork)
        })();
        let _ = fs::remove_file(&path);
        result
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|e| surface_db::failure(e).status())?;
    Ok(response(result))
}
