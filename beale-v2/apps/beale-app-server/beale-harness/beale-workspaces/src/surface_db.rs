//! Canonical workspace-owned surface data. Files are migration inputs and exports.
use super::*;
use anyhow::{Context, Result, ensure};
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

pub(super) const SCHEMA: &str = "
CREATE TABLE surface_workspaces(workspace_id TEXT PRIMARY KEY, revision INTEGER NOT NULL,
 next_id INTEGER NOT NULL, scope_revision INTEGER NOT NULL, source_digest TEXT NOT NULL,active_count INTEGER NOT NULL DEFAULT 0);
CREATE TABLE surface_records(workspace_id TEXT NOT NULL, id TEXT NOT NULL, ordinal INTEGER NOT NULL,
 retired INTEGER NOT NULL, revision INTEGER NOT NULL, created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL,
 created_by TEXT NOT NULL, definition TEXT NOT NULL, type_id TEXT NOT NULL, name TEXT NOT NULL,
 locator_kind TEXT NOT NULL, locator TEXT NOT NULL, scope TEXT NOT NULL, scope_state TEXT NOT NULL, number INTEGER NOT NULL,locator_identity TEXT NOT NULL,
 PRIMARY KEY(workspace_id,id));
CREATE TRIGGER surface_count_insert AFTER INSERT ON surface_records WHEN NEW.retired=0 BEGIN UPDATE surface_workspaces SET active_count=active_count+1 WHERE workspace_id=NEW.workspace_id; END;
CREATE TRIGGER surface_count_retire AFTER UPDATE OF retired ON surface_records WHEN NEW.retired<>OLD.retired BEGIN UPDATE surface_workspaces SET active_count=active_count+OLD.retired-NEW.retired WHERE workspace_id=NEW.workspace_id; END;
CREATE INDEX surface_record_cursor ON surface_records(workspace_id,retired);
CREATE INDEX surface_record_number ON surface_records(workspace_id,retired,number);
CREATE INDEX surface_identity ON surface_records(workspace_id,type_id,locator_identity);
CREATE VIRTUAL TABLE surface_search USING fts5(workspace_id,surface_id UNINDEXED,content);
CREATE INDEX surface_record_order ON surface_records(workspace_id,retired,ordinal,id);
CREATE INDEX surface_record_type ON surface_records(workspace_id,retired,type_id,id);
CREATE INDEX surface_record_scope ON surface_records(workspace_id,retired,scope,scope_state,id);
CREATE INDEX surface_record_locator ON surface_records(workspace_id,type_id,locator_kind,locator);
CREATE TABLE surface_relationships(workspace_id TEXT NOT NULL, source TEXT NOT NULL, ordinal INTEGER NOT NULL,
 target TEXT NOT NULL, type_id TEXT NOT NULL, document TEXT NOT NULL, PRIMARY KEY(workspace_id,source,ordinal));
CREATE INDEX surface_edge_target ON surface_relationships(workspace_id,target,type_id,source);
CREATE TABLE surface_revisions(workspace_id TEXT NOT NULL, surface_id TEXT NOT NULL, number INTEGER NOT NULL,
 document TEXT NOT NULL, PRIMARY KEY(workspace_id,surface_id,number));
CREATE TABLE surface_threat_models(workspace_id TEXT NOT NULL,surface_id TEXT NOT NULL,document TEXT NOT NULL,
 PRIMARY KEY(workspace_id,surface_id));
CREATE TABLE surface_operation_receipts(workspace_id TEXT NOT NULL,target TEXT NOT NULL,operation TEXT NOT NULL,
 request_hash TEXT NOT NULL,result TEXT NOT NULL,PRIMARY KEY(workspace_id,target,operation));
CREATE TABLE surface_changes(sequence INTEGER PRIMARY KEY AUTOINCREMENT,workspace_id TEXT NOT NULL,
 map_revision INTEGER NOT NULL,surface_id TEXT NOT NULL,record_revision INTEGER NOT NULL,retired INTEGER NOT NULL);
CREATE INDEX surface_change_cursor ON surface_changes(workspace_id,sequence);
";

pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("workspace-surfaces", &[SCHEMA])
}

pub(super) fn failure(error: anyhow::Error) -> WorkspaceError {
    beale_host_log::error!("surface storage failed: {error:#}");
    match error.downcast::<beale_contracts::tool_error::ToolError>() {
        Ok(error) => WorkspaceError::Tool(error),
        Err(_) => WorkspaceError::Internal("surface storage unavailable"),
    }
}

pub(super) fn exists(db: &Connection, workspace: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM surface_workspaces WHERE workspace_id=?1)",
        [workspace],
        |r| r.get(0),
    )?)
}

pub(super) fn sql(value: u64) -> Result<i64> {
    Ok(i64::try_from(value)?)
}
pub(super) fn unsigned(
    row: &beale_storage::rusqlite::Row<'_>,
    index: usize,
) -> beale_storage::rusqlite::Result<u64> {
    u64::try_from(row.get::<_, i64>(index)?).map_err(|e| {
        beale_storage::rusqlite::Error::FromSqlConversionFailure(
            index,
            beale_storage::rusqlite::types::Type::Integer,
            Box::new(e),
        )
    })
}
pub(super) fn meta(db: &Connection, workspace: &str) -> Result<(u64, u64, u64)> {
    Ok(db.query_row(
        "SELECT revision,next_id,scope_revision FROM surface_workspaces WHERE workspace_id=?1",
        [workspace],
        |r| Ok((unsigned(r, 0)?, unsigned(r, 1)?, unsigned(r, 2)?)),
    )?)
}

pub(super) fn hydrate(mut surface: StoredSurface) -> StoredSurface {
    if let Some(d) = &surface.definition {
        surface.kind = match d.type_id.as_str() {
            "repository" | "code.module" | "code.package" | "code.file" => "repository",
            "documentation" => "documentation",
            "binary" | "configuration" => "binary",
            "service" | "api.endpoint" => "service",
            "domain" | "host" => "domain",
            _ => "other",
        }
        .into();
        surface.scope.clone_from(&d.scope);
        surface.scope_state.clone_from(&d.scope_state);
        surface.value.clone_from(&d.locator.value);
        surface
            .out_of_scope_reason
            .clone_from(&d.out_of_scope_reason);
    }
    surface
}

pub(super) fn read_one(
    db: &Connection,
    workspace: &str,
    id: &str,
    history: bool,
) -> Result<Option<(StoredSurface, bool)>> {
    let row = db.query_row("SELECT definition,retired,revision,created_ms,updated_ms,created_by FROM surface_records WHERE workspace_id=?1 AND id=?2",params![workspace,id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,unsigned(r,2)?,unsigned(r,3)?,unsigned(r,4)?,r.get::<_,String>(5)?))).optional()?;
    let Some((definition, retired, revision, created_at_ms, updated_at_ms, created_by)) = row
    else {
        return Ok(None);
    };
    let mut q=db.prepare("SELECT document FROM surface_relationships WHERE workspace_id=?1 AND source=?2 ORDER BY ordinal")?;
    let relationships = q
        .query_map(params![workspace, id], |r| r.get::<_, String>(0))?
        .map(|r| Ok(serde_json::from_str(&r?)?))
        .collect::<Result<Vec<_>>>()?;
    let lineage = if history {
        let mut q=db.prepare("SELECT document FROM surface_revisions WHERE workspace_id=?1 AND surface_id=?2 ORDER BY number")?;
        q.query_map(params![workspace, id], |r| r.get::<_, String>(0))?
            .map(|r| Ok(serde_json::from_str(&r?)?))
            .collect::<Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    Ok(Some((
        hydrate(StoredSurface {
            id: id.into(),
            kind: String::new(),
            scope: String::new(),
            scope_state: String::new(),
            value: String::new(),
            created_by,
            out_of_scope_reason: None,
            relationships,
            definition: Some(serde_json::from_str(&definition)?),
            legacy_ids: Vec::new(),
            created_at_ms,
            updated_at_ms,
            revision,
            lineage,
        }),
        retired,
    )))
}

pub(super) fn read_all(
    db: &Connection,
    workspace: &str,
    retired: bool,
    history: bool,
) -> Result<Vec<StoredSurface>> {
    let ids = {
        let mut q=db.prepare("SELECT id FROM surface_records WHERE workspace_id=?1 AND retired=?2 ORDER BY ordinal,id")?;
        q.query_map(params![workspace, retired], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    ids.into_iter()
        .map(|id| {
            read_one(db, workspace, &id, history)?
                .map(|r| r.0)
                .context("surface disappeared in snapshot")
        })
        .collect()
}

pub(super) fn put(
    db: &Connection,
    workspace: &str,
    surface: &StoredSurface,
    ordinal: usize,
    retired: bool,
    map_revision: u64,
) -> Result<()> {
    let previous = db
        .query_row(
            "SELECT revision,retired,ordinal FROM surface_records WHERE workspace_id=?1 AND id=?2",
            params![workspace, surface.id],
            |r| Ok((unsigned(r, 0)?, r.get::<_, bool>(1)?, unsigned(r, 2)?)),
        )
        .optional()?;
    if previous == Some((surface.revision, retired, ordinal as u64)) {
        return Ok(());
    }
    let d = surface
        .definition
        .as_ref()
        .context("surface definition missing")?;
    db.execute("INSERT INTO surface_records VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
        ON CONFLICT(workspace_id,id) DO UPDATE SET ordinal=excluded.ordinal,retired=excluded.retired,revision=excluded.revision,created_ms=excluded.created_ms,updated_ms=excluded.updated_ms,created_by=excluded.created_by,definition=excluded.definition,type_id=excluded.type_id,name=excluded.name,locator_kind=excluded.locator_kind,locator=excluded.locator,scope=excluded.scope,scope_state=excluded.scope_state,locator_identity=excluded.locator_identity",
        params![workspace,surface.id,i64::try_from(ordinal)?,retired,sql(surface.revision)?,sql(surface.created_at_ms)?,sql(surface.updated_at_ms)?,surface.created_by,serde_json::to_string(d)?,d.type_id,d.name,d.locator.kind,d.locator.value,d.scope,d.scope_state,sql(surface_number(&surface.id).context("invalid surface number")?)?,locator_identity(d)])?;
    db.execute(
        "DELETE FROM surface_search WHERE rowid=(SELECT rowid FROM surface_records WHERE workspace_id=?1 AND id=?2)",
        params![workspace, surface.id],
    )?;
    if !retired {
        db.execute(
            "INSERT INTO surface_search(rowid,workspace_id,surface_id,content) VALUES((SELECT rowid FROM surface_records WHERE workspace_id=?1 AND id=?2),?1,?2,?3)",
            params![
                workspace,
                surface.id,
                format!("{} {} {}", d.name, d.locator.value, d.description)
            ],
        )?;
    }
    db.execute(
        "DELETE FROM surface_relationships WHERE workspace_id=?1 AND source=?2",
        params![workspace, surface.id],
    )?;
    for (n, edge) in surface.relationships.iter().enumerate() {
        db.execute(
            "INSERT INTO surface_relationships VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                workspace,
                surface.id,
                i64::try_from(n)?,
                edge.target_id,
                edge.type_id,
                serde_json::to_string(edge)?
            ],
        )?;
    }
    for revision in &surface.lineage {
        let document = serde_json::to_string(revision)?;
        let old:Option<String>=db.query_row("SELECT document FROM surface_revisions WHERE workspace_id=?1 AND surface_id=?2 AND number=?3",params![workspace,surface.id,sql(revision.number)?],|r|r.get(0)).optional()?;
        if let Some(old) = old {
            ensure!(old == document, "immutable surface history differs");
        } else {
            db.execute(
                "INSERT INTO surface_revisions VALUES(?1,?2,?3,?4)",
                params![workspace, surface.id, sql(revision.number)?, document],
            )?;
        }
    }
    db.execute("INSERT INTO surface_changes(workspace_id,map_revision,surface_id,record_revision,retired) VALUES(?1,?2,?3,?4,?5)",params![workspace,sql(map_revision)?,surface.id,sql(surface.revision)?,retired])?;
    Ok(())
}

fn receipt(
    db: &Connection,
    workspace: &str,
    target: &str,
    r: &surface_operations::SurfaceReceipt,
) -> Result<()> {
    db.execute("INSERT INTO surface_operation_receipts VALUES(?1,?2,?3,?4,?5) ON CONFLICT(workspace_id,target,operation) DO NOTHING",params![workspace,target,r.operation,r.request_hash,r.result])?;
    Ok(())
}

pub(super) fn write_threat(
    db: &Connection,
    workspace: &str,
    model: &threat_model::StoredThreatModel,
) -> Result<()> {
    let mut clean = model.clone();
    clean.surface_receipts.clear();
    db.execute("INSERT INTO surface_threat_models VALUES(?1,?2,?3) ON CONFLICT(workspace_id,surface_id) DO UPDATE SET document=excluded.document",params![workspace,model.surface_id,serde_json::to_string(&clean)?])?;
    for r in &model.surface_receipts {
        receipt(db, workspace, &model.surface_id, r)?;
    }
    Ok(())
}

impl WorkspaceStore {
    pub(super) fn finish_surface_descriptor(
        &self,
        entry: &RegistryEntry,
    ) -> Result<(), WorkspaceError> {
        let mut manifest = Self::descriptor(entry)?;
        if manifest.schema_version != 11
            || !manifest.surfaces.is_empty()
            || !manifest.retired_surfaces.is_empty()
        {
            manifest.schema_version = 11;
            manifest.surfaces.clear();
            manifest.retired_surfaces.clear();
            manifest.surface_receipts.clear();
            write_manifest(Path::new(&entry.directory), &manifest)?;
        }
        self.surface_ready
            .lock()
            .map_err(|_| WorkspaceError::Internal("surface migration lock"))?
            .insert(entry.id.clone());
        Ok(())
    }
    pub(super) fn ensure_surfaces(&self, entry: &RegistryEntry) -> Result<(), WorkspaceError> {
        let _migration = self
            .surface_migration_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("surface migration lock"))?;
        if self
            .surface_ready
            .lock()
            .map_err(|_| WorkspaceError::Internal("surface migration lock"))?
            .contains(&entry.id)
        {
            return Ok(());
        }
        if self
            .db
            .with_connection(|db| exists(db, &entry.id))
            .map_err(failure)?
        {
            return self.finish_surface_descriptor(entry);
        }
        let source_path = Path::new(&entry.directory).join("workspace.json");
        let initial_bytes = fs::read(&source_path)
            .map_err(|_| WorkspaceError::Internal("read surface migration input"))?;
        let manifest = Self::read_manifest(Path::new(&entry.directory))?;
        if manifest.workspace_id != entry.id
            || manifest.mode != entry.mode
            || manifest.name != entry.name
            || manifest.schema_version != 10
        {
            return Err(WorkspaceError::Internal(
                "surface data requires import from its owning app-server",
            ));
        }
        let bytes = fs::read(Path::new(&entry.directory).join("workspace.json"))
            .map_err(|_| WorkspaceError::Internal("read surface migration input"))?;
        if bytes != initial_bytes {
            return Err(WorkspaceError::Internal(
                "surface migration source changed; retry",
            ));
        }
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let backup = Path::new(&entry.directory)
            .join(".beale")
            .join("surface-migration");
        fs::create_dir_all(&backup)
            .map_err(|_| WorkspaceError::Internal("create surface migration backup"))?;
        let backup_file = backup.join(format!("{digest}.json"));
        if !backup_file.exists() {
            write_new(&backup_file, &bytes)?;
            sync_directory(&backup)?;
        }
        // A host-owned consistent backup keeps findings and their surface references together.
        if !manifest.surfaces.is_empty() || !manifest.retired_surfaces.is_empty() {
            let saved = self.root.join("surface-migration-backup.sqlite");
            if !saved.exists() {
                let temporary = self
                    .root
                    .join(format!("surface-backup-{}.sqlite", Uuid::new_v4()));
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temporary)
                    .map_err(|_| WorkspaceError::Internal("create surface database backup"))?;
                HostDatabase::protect_database_file(&self.root, &temporary).map_err(failure)?;
                let result = self.db.with_connection(|db| {
                    db.execute(
                        "VACUUM main INTO ?1",
                        [temporary.to_string_lossy().as_ref()],
                    )?;
                    file.sync_all()?;
                    fs::rename(&temporary, &saved)?;
                    Ok(())
                });
                if result.is_err() {
                    let _ = fs::remove_file(&temporary);
                }
                result.map_err(failure)?;
                sync_directory(&self.root)?;
            }
        }
        let mut models = Vec::new();
        for surface in manifest.surfaces.iter().chain(&manifest.retired_surfaces) {
            if let Some(model) = threat_model::read(Path::new(&entry.directory), &surface.id)? {
                write_new_if_missing(
                    &backup.join(format!("{}-{}.json", digest, surface.id)),
                    &serde_json::to_vec(&model)
                        .map_err(|_| WorkspaceError::Internal("encode threat model backup"))?,
                )?;
                models.push(model);
            }
        }
        self.db
            .with_connection(|db| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if exists(&tx, &entry.id)? {
                    return Ok(());
                }
                tx.execute(
                    "INSERT INTO surface_workspaces(workspace_id,revision,next_id,scope_revision,source_digest) VALUES(?1,?2,?3,?2,?4)",
                    params![
                        entry.id,
                        sql(manifest.surfaces_revision)?,
                        sql(manifest.next_surface_number)?,
                        digest
                    ],
                )?;
                for (retired, records) in [
                    (false, &manifest.surfaces),
                    (true, &manifest.retired_surfaces),
                ] {
                    for (ordinal, surface) in records.iter().enumerate() {
                        put(
                            &tx,
                            &entry.id,
                            surface,
                            ordinal,
                            retired,
                            manifest.surfaces_revision,
                        )?;
                    }
                    let restored = read_all(&tx, &entry.id, retired, true)?;
                    ensure!(
                        serde_json::to_value(records)? == serde_json::to_value(restored)?,
                        "surface migration verification failed"
                    );
                }
                for r in &manifest.surface_receipts {
                    receipt(&tx, &entry.id, "manifest", r)?;
                }
                for model in &models {
                    write_threat(&tx, &entry.id, model)?;
                    let document:String=tx.query_row("SELECT document FROM surface_threat_models WHERE workspace_id=?1 AND surface_id=?2",params![entry.id,model.surface_id],|r|r.get(0))?;
                    let mut expected=model.clone();expected.surface_receipts.clear();ensure!(serde_json::from_str::<serde_json::Value>(&document)?==serde_json::to_value(expected)?,"threat model migration verification failed");
                }
                for (target,receipts) in std::iter::once(("manifest",manifest.surface_receipts.as_slice())).chain(models.iter().map(|m|(m.surface_id.as_str(),m.surface_receipts.as_slice()))){for receipt in receipts{let saved:(String,String)=tx.query_row("SELECT request_hash,result FROM surface_operation_receipts WHERE workspace_id=?1 AND target=?2 AND operation=?3",params![entry.id,target,receipt.operation],|r|Ok((r.get(0)?,r.get(1)?)))?;ensure!(saved==(receipt.request_hash.clone(),receipt.result.clone()),"surface receipt migration verification failed");}}
                ensure!(
                    fs::read(&source_path)? == bytes,
                    "surface migration source changed; retry"
                );
                tx.commit()?;
                Ok(())
            })
            .map_err(failure)?;
        self.finish_surface_descriptor(entry)
    }

    pub(super) fn surface_manifest(
        &self,
        entry: &RegistryEntry,
        mut manifest: StoredManifest,
    ) -> Result<StoredManifest, WorkspaceError> {
        self.ensure_surfaces(entry)?;
        self.db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let (revision, next_id, _) = meta(&tx, &entry.id)?;
                manifest.surfaces = read_all(&tx, &entry.id, false, false)?;
                manifest.retired_surfaces = Vec::new();
                manifest.surfaces_revision = revision;
                manifest.next_surface_number = next_id;
                manifest.schema_version = 11;
                tx.commit()?;
                Ok(manifest)
            })
            .map_err(failure)
    }

    pub(super) fn save_surface_manifest(
        &self,
        entry: &RegistryEntry,
        manifest: &StoredManifest,
        expected: u64,
    ) -> Result<(), WorkspaceError> {
        self.db.with_connection(|db|{
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            ensure!(meta(&tx,&entry.id)?.0==expected,beale_contracts::tool_error::ToolError::conflict("surface revision conflict"));
            let mut scope_changed=false;
            for (retired,records) in [(false,&manifest.surfaces),(true,&manifest.retired_surfaces)]{
                for (ordinal,surface) in records.iter().enumerate(){let old=read_one(&tx,&entry.id,&surface.id,false)?;scope_changed|=old.as_ref().is_none_or(|(old,was_retired)|*was_retired!=retired||old.definition.as_ref().map(surface_api::scope_key)!=surface.definition.as_ref().map(surface_api::scope_key));put(&tx,&entry.id,surface,ordinal,retired,manifest.surfaces_revision)?;}
            }
            for r in &manifest.surface_receipts{receipt(&tx,&entry.id,"manifest",r)?;}
            tx.execute("UPDATE surface_workspaces SET revision=?2,next_id=?3,scope_revision=scope_revision+?4 WHERE workspace_id=?1",params![entry.id,sql(manifest.surfaces_revision)?,sql(manifest.next_surface_number)?,i64::from(scope_changed)])?;
            tx.commit()?;Ok(())
        }).map_err(failure)
    }

    pub(super) fn stored_surface(
        &self,
        workspace: &str,
        id: &str,
        history: bool,
    ) -> Result<Option<(StoredSurface, bool, u64)>, WorkspaceError> {
        let entry = self.entry(workspace)?;
        self.ensure_surfaces(&entry)?;
        self.db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let revision = meta(&tx, workspace)?.0;
                let result = read_one(&tx, workspace, id, history)?.map(|(s, d)| (s, d, revision));
                tx.commit()?;
                Ok(result)
            })
            .map_err(failure)
    }

    pub(super) fn stored_threat(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<Option<threat_model::StoredThreatModel>, WorkspaceError> {
        self.db.with_connection(|db|{let document:Option<String>=db.query_row("SELECT document FROM surface_threat_models WHERE workspace_id=?1 AND surface_id=?2",params![workspace,id],|r|r.get(0)).optional()?;document.map(|d|serde_json::from_str(&d).map_err(Into::into)).transpose()}).map_err(failure)
    }

    pub(super) fn save_threat(
        &self,
        workspace: &str,
        model: &threat_model::StoredThreatModel,
        expected: u64,
    ) -> Result<(), WorkspaceError> {
        self.db.with_connection(|db|{let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let old:Option<String>=tx.query_row("SELECT document FROM surface_threat_models WHERE workspace_id=?1 AND surface_id=?2",params![workspace,model.surface_id],|r|r.get(0)).optional()?;
            let revision=old.map(|s|serde_json::from_str::<threat_model::StoredThreatModel>(&s)).transpose()?.map_or(1,|m|m.revision);
            ensure!(revision==expected,beale_contracts::tool_error::ToolError::conflict("threat model revision conflict"));
            write_threat(&tx,workspace,model)?;tx.commit()?;Ok(())
        }).map_err(failure)
    }
}

impl WorkspaceStore {
    pub(super) fn surface_names(
        &self,
        workspace: &str,
    ) -> Result<std::collections::HashMap<String, String>, WorkspaceError> {
        let entry = self.entry(workspace)?;
        self.ensure_surfaces(&entry)?;
        self.db
            .with_connection(|db| {
                let mut q =
                    db.prepare("SELECT id,name FROM surface_records WHERE workspace_id=?1")?;
                Ok(q.query_map([workspace], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?)
            })
            .map_err(failure)
    }
}

fn write_new_if_missing(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    if !path.exists() {
        write_new(path, bytes)?;
    }
    Ok(())
}
