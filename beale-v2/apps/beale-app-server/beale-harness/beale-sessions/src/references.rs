//! Host composition of independent optional record owners.
use beale_contracts::evidence::{EvidenceKind, ObjectRef, Resolution};
use beale_feature_api::ReferenceResolver;
use beale_storage::HostDatabase;
use beale_workspaces::WorkspaceStore;

#[derive(Clone)]
pub struct ResearchReferences {
    pub db: HostDatabase,
    pub workspaces: WorkspaceStore,
}

impl ResearchReferences {
    fn lookup(&self, workspace: &str, object: &ObjectRef) -> anyhow::Result<Resolution> {
        #[cfg(not(any(
            feature = "surfaces",
            feature = "findings",
            feature = "swarm",
            feature = "runbooks"
        )))]
        let _ = workspace;
        anyhow::ensure!(object.valid(), "invalid research reference");
        match object.kind {
            #[cfg(feature = "surfaces")]
            EvidenceKind::Surface | EvidenceKind::ThreatScenario => {
                use prost::Message;
                if !super::features::applies(&self.db, beale_surfaces::FEATURE_ID, workspace)? {
                    return Ok(Resolution::Unavailable);
                }
                let (id, scenario) = if object.kind == EvidenceKind::ThreatScenario {
                    let Some((id, scenario)) = object.reference.split_once('/') else {
                        return Ok(Resolution::Missing);
                    };
                    (id, Some(scenario))
                } else {
                    (object.reference.as_str(), None)
                };
                let Some((mut surface, retired, _)) = self
                    .workspaces
                    .surface_with_revision_for_host(workspace, id)
                    .map_err(|_| anyhow::anyhow!("surface unavailable"))?
                else {
                    return Ok(Resolution::Missing);
                };
                if retired {
                    return Ok(Resolution::Retired);
                }
                if let Some(scenario) = scenario {
                    let model = self
                        .workspaces
                        .threat_model_for_agent(workspace, id)
                        .map_err(|_| anyhow::anyhow!("threat model unavailable"))?;
                    let Some(scenario) = model.scenarios.iter().find(|s| s.id == scenario) else {
                        return Ok(Resolution::Missing);
                    };
                    return Ok(Resolution::Available {
                        revision: model.revision,
                        sha256: digest(&scenario.encode_to_vec()),
                    });
                }
                let revision = surface.lineage.last().map_or(1, |r| r.number);
                surface.lineage.clear();
                Ok(Resolution::Available {
                    revision,
                    sha256: digest(&surface.encode_to_vec()),
                })
            }
            #[cfg(feature = "findings")]
            EvidenceKind::Finding => {
                use beale_findings::FindingStore;
                if !super::features::applies(&self.db, beale_findings::FEATURE_ID, workspace)? {
                    return Ok(Resolution::Unavailable);
                }
                let Some(mut record) = self.db.finding_get(workspace, &object.reference)? else {
                    return Ok(Resolution::Missing);
                };
                record.history.clear();
                record.applicability = beale_contracts::findings::Applicability::Unchecked;
                Ok(Resolution::Available {
                    revision: record.revision,
                    sha256: digest(&serde_json::to_vec(&record)?),
                })
            }
            #[cfg(feature = "swarm")]
            EvidenceKind::Artifact => {
                if !super::features::applies(&self.db, beale_swarm::FEATURE_ID, workspace)? {
                    return Ok(Resolution::Unavailable);
                }
                let id = object
                    .reference
                    .strip_prefix("artifact:")
                    .unwrap_or(&object.reference);
                let Some(entries) =
                    beale_swarm::artifacts::accepted_manifest(&self.db, workspace, id)?
                else {
                    return Ok(Resolution::Missing);
                };
                Ok(Resolution::Available {
                    revision: 1,
                    sha256: digest(&serde_json::to_vec(&entries)?),
                })
            }
            #[cfg(feature = "runbooks")]
            EvidenceKind::Document if object.reference.starts_with("runbook:") => {
                use beale_runbooks::RunbookStore;
                if !super::features::applies(&self.db, beale_runbooks::FEATURE_ID, workspace)? {
                    return Ok(Resolution::Unavailable);
                }
                let id = object.reference.trim_start_matches("runbook:");
                let Some(record) = self.db.runbook_get(workspace, id)? else {
                    return Ok(Resolution::Missing);
                };
                Ok(Resolution::Available {
                    revision: record.revision,
                    sha256: digest(&serde_json::to_vec(&record)?),
                })
            }
            EvidenceKind::Url | EvidenceKind::Other | EvidenceKind::SessionTurn => {
                Ok(Resolution::External)
            }
            EvidenceKind::Document if !object.reference.starts_with("runbook:") => {
                Ok(Resolution::External)
            }
            _ => Ok(Resolution::Unavailable),
        }
    }
}

impl ReferenceResolver for ResearchReferences {
    fn resolve(&self, workspace: &str, object: &ObjectRef) -> Result<Resolution, String> {
        self.lookup(workspace, object)
            .map_err(|_| "reference owner unavailable".to_owned())
    }
}

#[cfg(any(
    feature = "surfaces",
    feature = "findings",
    feature = "swarm",
    feature = "runbooks"
))]
fn digest(value: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "findings")]
    #[test]
    fn finding_owner_resolves_only_workspace_records_and_obeys_runtime_scope() {
        let root =
            std::env::temp_dir().join(format!("beale-owner-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        beale_findings::migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            id: "workspace-example".into(),
            name: "Example".into(),
            directory: "example-directory".into(),
            mode: None,
        }])
        .unwrap();
        let context = beale_findings::ToolContext {
            references: None,
            workspace_id: "workspace-example",
            session_id: "session-example",
            evidence_role: None,
            pending: &[],
        };
        beale_findings::execute(&db,&context,"findings_create",&serde_json::json!({"title":"Example","summary":"Synthetic claim","hypothesis":"Synthetic hypothesis","impact_score":50,"reachability_score":50})).unwrap();
        let resolver = ResearchReferences {
            db: db.clone(),
            workspaces: WorkspaceStore::at(root.join("workspaces")).unwrap(),
        };
        let object = ObjectRef {
            kind: EvidenceKind::Finding,
            reference: "F1".into(),
            revision: None,
        };
        assert!(matches!(
            resolver.resolve("workspace-example", &object).unwrap(),
            Resolution::Available { revision: 1, .. }
        ));
        assert_eq!(
            resolver.resolve("workspace-other", &object).unwrap(),
            Resolution::Missing
        );
        db.set_extension_scope("feature", beale_findings::FEATURE_ID, false, &[])
            .unwrap();
        assert_eq!(
            resolver.resolve("workspace-example", &object).unwrap(),
            Resolution::Unavailable
        );
        db.set_extension_scope("feature", beale_findings::FEATURE_ID, true, &[])
            .unwrap();
        db.set_feature_enabled(beale_findings::FEATURE_ID, false)
            .unwrap();
        assert_eq!(
            resolver.resolve("workspace-example", &object).unwrap(),
            Resolution::Unavailable
        );
        drop(resolver);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn disabled_owners_are_unavailable_without_reading_or_creating_their_tables() {
        let root =
            std::env::temp_dir().join(format!("beale-reference-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let workspaces = WorkspaceStore::at(root.join("workspaces")).unwrap();
        for owner in [
            "surfaces",
            "beale-findings",
            "beale-swarm",
            "beale-runbooks",
        ] {
            db.set_feature_enabled(owner, false).unwrap();
        }
        let resolver = ResearchReferences {
            db: db.clone(),
            workspaces,
        };
        for (kind, id) in [
            (EvidenceKind::Surface, "S1"),
            (EvidenceKind::Finding, "F1"),
            (EvidenceKind::Artifact, "artifact-example"),
            (EvidenceKind::ThreatScenario, "S1/T1"),
            (EvidenceKind::Document, "runbook:example"),
        ] {
            assert_eq!(
                resolver
                    .resolve(
                        "workspace-example",
                        &ObjectRef {
                            kind,
                            reference: id.into(),
                            revision: None
                        }
                    )
                    .unwrap(),
                Resolution::Unavailable
            );
        }
        assert_eq!(db.schema_version("beale-findings").unwrap(), 0);
        assert_eq!(db.schema_version("beale-swarm").unwrap(), 0);
        drop(resolver);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
