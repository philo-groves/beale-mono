//! Surface compatibility operations persist their changes and receipts atomically in SQLite.
//! Never hold a separate host write transaction while invoking this compatibility adapter.
use super::*;
use anyhow::{Context, ensure};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceTarget {
    Manifest,
    ThreatModel(String),
}

impl SurfaceTarget {
    pub fn threat_model(id: &str) -> anyhow::Result<Self> {
        ensure!(
            threat_model::valid_id(id, 'S'),
            beale_contracts::tool_error::ToolError::invalid("invalid surface ID")
        );
        Ok(Self::ThreatModel(id.to_owned()))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SurfaceReceipt {
    pub(super) operation: String,
    pub(super) request_hash: String,
    pub(super) result: String,
}

pub(super) fn validate_receipts(receipts: &[SurfaceReceipt]) -> Result<(), WorkspaceError> {
    let mut ids = HashSet::new();
    if receipts.iter().any(|r| {
        !beale_contracts::valid_id(&r.operation)
            || !beale_contracts::plugins::digest(&r.request_hash)
            || r.result.len() > 524_288
            || !serde_json::from_str::<serde_json::Value>(&r.result)
                .is_ok_and(|value| value.is_object())
            || !ids.insert(&r.operation)
    }) {
        return Err(WorkspaceError::Internal(
            "invalid Surface operation receipt",
        ));
    }
    Ok(())
}

pub(super) enum PendingSurface {
    Manifest(StoredManifest),
    Threat(threat_model::StoredThreatModel),
}

pub(super) struct SurfaceStage {
    pub entry: RegistryEntry,
    pending: Mutex<Option<PendingSurface>>,
}
impl SurfaceStage {
    pub fn save(&self, pending: PendingSurface) -> Result<(), WorkspaceError> {
        let mut slot = self
            .pending
            .lock()
            .map_err(|_| WorkspaceError::Internal("Surface staging lock"))?;
        if slot.is_some() {
            return Err(WorkspaceError::Internal(
                "multiple Surface writes in one operation",
            ));
        }
        *slot = Some(pending);
        Ok(())
    }
}

pub struct SurfaceWriter<'a> {
    store: &'a WorkspaceStore,
    entry: RegistryEntry,
}

impl WorkspaceStore {
    /// The scoped writer holds no database lock. Its action may open the
    /// canonical receipt transaction before executing the prepared file edit.
    pub fn with_surface_writer<T>(
        &self,
        workspace: &str,
        action: impl FnOnce(&SurfaceWriter<'_>) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| anyhow::anyhow!("workspace write lock"))?;
        let entry = self
            .entry(workspace)
            .map_err(|e| anyhow::anyhow!("workspace unavailable: {}", e.status()))?;
        action(&SurfaceWriter { store: self, entry })
    }
}

impl SurfaceWriter<'_> {
    fn load(&self, target: &SurfaceTarget) -> anyhow::Result<PendingSurface> {
        self.store
            .ensure_surfaces(&self.entry)
            .map_err(WorkspaceError::tool_boundary)?;
        let key = match target {
            SurfaceTarget::Manifest => "manifest",
            SurfaceTarget::ThreatModel(id) => id,
        };
        let receipts=self.store.db.with_connection(|db|{
            let mut q=db.prepare("SELECT operation,request_hash,result FROM surface_operation_receipts WHERE workspace_id=?1 AND target=?2")?;
            Ok(q.query_map(beale_storage::rusqlite::params![self.entry.id,key],|r|Ok(SurfaceReceipt{operation:r.get(0)?,request_hash:r.get(1)?,result:r.get(2)?}))?.collect::<Result<Vec<_>,_>>()?)
        })?;
        validate_receipts(&receipts).map_err(WorkspaceError::tool_boundary)?;
        match target {
            SurfaceTarget::Manifest => {
                let mut manifest = self
                    .store
                    .manifest(&self.entry)
                    .map_err(WorkspaceError::tool_boundary)?;
                manifest.surface_receipts = receipts;
                Ok(PendingSurface::Manifest(manifest))
            }
            SurfaceTarget::ThreatModel(id) => {
                let mut model = self
                    .store
                    .stored_threat(&self.entry.id, id)
                    .map_err(WorkspaceError::tool_boundary)?
                    .unwrap_or_else(|| threat_model::empty(id));
                model.surface_receipts = receipts;
                Ok(PendingSurface::Threat(model))
            }
        }
    }

    /// Only Surface feature logic may be passed here. Its writes are staged,
    /// then the result and edit commit in one SQLite transaction.
    pub fn execute(
        &self,
        target: &SurfaceTarget,
        operation: &str,
        request_hash: &str,
        action: impl FnOnce(&WorkspaceStore) -> anyhow::Result<String>,
    ) -> anyhow::Result<String> {
        ensure!(
            beale_contracts::valid_id(operation) && beale_contracts::plugins::digest(request_hash),
            "invalid Surface operation identity"
        );
        let current = self.load(target)?;
        if let Some(receipt) = current.receipts().iter().find(|r| r.operation == operation) {
            ensure!(
                receipt.request_hash == request_hash,
                "Surface operation reused with changed content"
            );
            return Ok(receipt.result.clone());
        }
        let stage = Arc::new(SurfaceStage {
            entry: self.entry.clone(),
            pending: Mutex::new(None),
        });
        let mut view = self.store.clone();
        view.surface_stage = Some(stage.clone());
        let result = action(&view)?;
        ensure!(
            result.len() <= 524_288,
            "Surface result exceeds receipt bound"
        );
        ensure!(
            serde_json::from_str::<serde_json::Value>(&result).is_ok_and(|value| value.is_object()),
            "Surface mutation result must be an object"
        );
        let mut pending = stage
            .pending
            .lock()
            .map_err(|_| anyhow::anyhow!("Surface staging lock"))?
            .take()
            .context("Surface operation did not stage a mutation")?;
        ensure!(
            pending.matches(target),
            "Surface operation wrote a different target"
        );
        pending.receipts_mut().push(SurfaceReceipt {
            operation: operation.into(),
            request_hash: request_hash.into(),
            result: result.clone(),
        });
        self.write(&pending)?;
        Ok(result)
    }

    /// Call after the leader receipt commits. Failure only leaves recovery
    /// metadata behind; it cannot invalidate the accepted canonical result.
    pub fn forget(&self, target: &SurfaceTarget, operation: &str) -> anyhow::Result<()> {
        let key = match target {
            SurfaceTarget::Manifest => "manifest",
            SurfaceTarget::ThreatModel(id) => id,
        };
        self.store.db.with_connection(|db|{db.execute("DELETE FROM surface_operation_receipts WHERE workspace_id=?1 AND target=?2 AND operation=?3",beale_storage::rusqlite::params![self.entry.id,key,operation])?;Ok(())})
    }
    fn write(&self, pending: &PendingSurface) -> anyhow::Result<()> {
        match pending {
            PendingSurface::Manifest(manifest) => self.store.save_surface_manifest(
                &self.entry,
                manifest,
                manifest
                    .surfaces_revision
                    .checked_sub(1)
                    .context("invalid surface revision")?,
            ),
            PendingSurface::Threat(model) => self.store.save_threat(
                &self.entry.id,
                model,
                model
                    .revision
                    .checked_sub(1)
                    .context("invalid model revision")?,
            ),
        }
        .map_err(WorkspaceError::tool_boundary)
    }
}

impl PendingSurface {
    fn matches(&self, target: &SurfaceTarget) -> bool {
        match (self, target) {
            (Self::Manifest(_), SurfaceTarget::Manifest) => true,
            (Self::Threat(model), SurfaceTarget::ThreatModel(id)) => model.surface_id == *id,
            _ => false,
        }
    }
    fn receipts(&self) -> &[SurfaceReceipt] {
        match self {
            Self::Manifest(m) => &m.surface_receipts,
            Self::Threat(m) => &m.surface_receipts,
        }
    }
    fn receipts_mut(&mut self) -> &mut Vec<SurfaceReceipt> {
        match self {
            Self::Manifest(m) => &mut m.surface_receipts,
            Self::Threat(m) => &mut m.surface_receipts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn staged_surface_failure_has_no_effect_and_sqlite_receipts_survive_reopen() {
        let root = std::env::temp_dir().join(format!(
            "beale-surface-operation-example-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&root).unwrap();
        let workspace = root.join("workspace");
        let store = WorkspaceStore::at(root.join("host")).unwrap();
        let created = store
            .create(CreateWorkspaceRequest {
                name: "Example".into(),
                directory: workspace.to_string_lossy().into(),
                rules: vec!["Synthetic authorized scope".into()],
                ..Default::default()
            })
            .unwrap();
        store
            .ensure_surfaces(&store.entry(&created.id).unwrap())
            .unwrap();
        let before = fs::read(workspace.join("workspace.json")).unwrap();
        let input = || {
            vec![WorkspaceSurfaceInput {
                id: String::new(),
                definition: Some(SurfaceDefinition {
                    research_question: None,
                    type_id: "domain".into(),
                    name: "Example domain".into(),
                    locator: Some(SurfaceLocator {
                        kind: "domain".into(),
                        value: "example.test".into(),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    scope_state: SurfaceScopeState::Approved as i32,
                    ..Default::default()
                }),
                relationships: vec![],
            }]
        };
        let prepare = |view: &WorkspaceStore| -> anyhow::Result<String> {
            let saved = view
                .update_surfaces_for_agent(&created.id, 1, input())
                .map_err(|s| anyhow::anyhow!("{s}"))?;
            Ok(json!({"id":saved.surfaces[0].id,"revision":saved.revision}).to_string())
        };
        let target = SurfaceTarget::Manifest;
        let fingerprint = "a".repeat(64);
        let failed = store.with_surface_writer(&created.id, |writer| {
            writer.execute(&target, "operation-example", &fingerprint, |view| {
                prepare(view)?;
                anyhow::bail!("synthetic feature failure after staging")
            })
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(workspace.join("workspace.json")).unwrap(), before);
        for invalid_result in ["null".to_owned(), "{".to_owned(), "x".repeat(524_289)] {
            assert!(
                store
                    .with_surface_writer(&created.id, |writer| {
                        writer.execute(&target, "invalid-result", &fingerprint, |view| {
                            prepare(view)?;
                            Ok(invalid_result)
                        })
                    })
                    .is_err()
            );
            assert_eq!(fs::read(workspace.join("workspace.json")).unwrap(), before);
        }
        // Canonical surface writes no longer depend on companion-file persistence.
        assert_eq!(store.surfaces_for_host(&created.id).unwrap().revision, 1);
        let accepted = store
            .with_surface_writer(&created.id, |writer| {
                writer.execute(&target, "operation-example", &fingerprint, prepare)
            })
            .unwrap();
        drop(store);
        let reopened = WorkspaceStore::at(root.join("host")).unwrap();
        let replay = reopened
            .with_surface_writer(&created.id, |writer| {
                writer.execute(&target, "operation-example", &fingerprint, |_| {
                    panic!("replay must not execute the feature")
                })
            })
            .unwrap();
        assert_eq!(accepted, replay);
        let original_result=reopened.db.with_connection(|db|{let result:String=db.query_row("SELECT result FROM surface_operation_receipts WHERE workspace_id=?1 AND operation='operation-example'",[&created.id],|r|r.get(0))?;db.execute("UPDATE surface_operation_receipts SET result='null' WHERE workspace_id=?1",[&created.id])?;Ok(result)}).unwrap();
        assert!(
            reopened
                .with_surface_writer(&created.id, |writer| {
                    writer.execute(&target, "operation-example", &fingerprint, |_| {
                        panic!("corrupt receipt must not execute the feature")
                    })
                })
                .is_err()
        );
        reopened
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE surface_operation_receipts SET result=?2 WHERE workspace_id=?1",
                    beale_storage::rusqlite::params![created.id, original_result],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(
            reopened
                .with_surface_writer(&created.id, |writer| writer.execute(
                    &target,
                    "operation-example",
                    &"b".repeat(64),
                    |_| panic!("changed retry must not execute")
                ))
                .is_err()
        );
        let saved = fs::read(workspace.join("workspace.json")).unwrap();
        assert!(
            reopened
                .with_surface_writer(&created.id, |writer| writer.execute(
                    &SurfaceTarget::ThreatModel("S1".into()),
                    "wrong-target",
                    &fingerprint,
                    |view| {
                        view.update_surfaces_for_agent(&created.id, 2, vec![])
                            .map_err(|s| anyhow::anyhow!("{s}"))?;
                        Ok("{}".into())
                    }
                ))
                .is_err()
        );
        assert_eq!(fs::read(workspace.join("workspace.json")).unwrap(), saved);
        reopened
            .with_surface_writer(&created.id, |writer| {
                writer.forget(&target, "operation-example")
            })
            .unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(workspace.join("workspace.json")).unwrap()).unwrap();
        assert!(manifest.get("surfaceReceipts").is_none());
        assert_eq!(reopened.surfaces_for_host(&created.id).unwrap().revision, 2);
        drop(reopened);
        fs::remove_dir_all(root).unwrap();
    }
}
