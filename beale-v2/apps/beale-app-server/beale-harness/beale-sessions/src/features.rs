//! Native features compiled into this host, read from each crate's descriptor.
//!
//! Session assembly, subagent tool lists, review policy, and the host feature
//! catalog all iterate this list instead of restating per-feature details.

use beale_feature_api::Feature;
use beale_storage::HostDatabase;

/// Session-capable native features in this build, in extension-catalog order.
pub fn native_features() -> Vec<&'static Feature> {
    vec![
        #[cfg(feature = "swarm")]
        &beale_swarm::FEATURE,
        &beale_fleet::FEATURE,
        #[cfg(feature = "webfetch")]
        &beale_webfetch::FEATURE,
        #[cfg(feature = "surfaces")]
        &beale_surfaces::FEATURE,
        #[cfg(feature = "findings")]
        &beale_findings::FEATURE,
        #[cfg(feature = "agent-feedback")]
        &beale_agent_feedback::FEATURE,
        &beale_goals::FEATURE,
    ]
}

/// Applies every compiled feature's schema migrations and startup statements.
/// Features own their tables; a build without a feature never creates them.
pub fn migrate(db: &HostDatabase) -> anyhow::Result<()> {
    migrate_features(db, &native_features())
}

/// Applies the given features' migrations and startup statements.
pub fn migrate_features(db: &HostDatabase, features: &[&Feature]) -> anyhow::Result<()> {
    for feature in features {
        migrate_feature_schema(db, feature)?;
        if !feature.startup.is_empty() {
            db.run_startup_statements(feature.id, feature.startup)?;
        }
    }
    Ok(())
}

fn migrate_feature_schema(db: &HostDatabase, feature: &Feature) -> anyhow::Result<()> {
    #[cfg(feature = "swarm")]
    if feature.id == beale_swarm::FEATURE_ID {
        // Swarm schema 1 needs a shape-checked receipt-table rename. The
        // feature owns that upgrade; do not run its SQL list directly.
        return beale_swarm::migrate(db);
    }
    if !feature.migrations.is_empty() {
        db.migrate_schema(feature.id, feature.migrations)?;
    }
    Ok(())
}

/// Whether a compiled feature is enabled and scoped to the workspace.
pub(crate) fn applies(db: &HostDatabase, id: &str, workspace_id: &str) -> anyhow::Result<bool> {
    if id == beale_goals::FEATURE_ID || id == beale_fleet::FEATURE_ID {
        return Ok(true);
    }
    Ok(native_features().iter().any(|feature| feature.id == id)
        && db.feature_enabled(id)?
        && db.extension_applies_to("feature", id, workspace_id)?)
}

/// Whether a feature tool call needs Auto-Review.
pub(crate) fn reviews(name: &str) -> bool {
    native_features()
        .iter()
        .any(|feature| feature.reviews(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_features_default_on_without_overriding_saved_preferences_or_scope() {
        let root = std::env::temp_dir().join(format!(
            "beale-feature-defaults-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: "workspace-example".into(),
            name: "Example workspace".into(),
            directory: "example-directory".into(),
        }])
        .unwrap();
        for feature in native_features() {
            assert!(applies(&db, feature.id, "workspace-example").unwrap());
            if matches!(feature.id, "fleet" | "goal-mode") {
                continue;
            }
            db.set_feature_enabled(feature.id, false).unwrap();
            migrate(&db).unwrap();
            assert!(!applies(&db, feature.id, "workspace-example").unwrap());
            db.set_feature_enabled(feature.id, true).unwrap();
            db.set_extension_scope("feature", feature.id, false, &["workspace-example".into()])
                .unwrap();
            assert!(applies(&db, feature.id, "workspace-example").unwrap());
            assert!(!applies(&db, feature.id, "workspace-other").unwrap());
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn descriptors_are_unique_and_match_their_static_definitions() {
        let features = native_features();
        let mut ids = std::collections::HashSet::new();
        let mut tools = std::collections::HashSet::new();
        for feature in &features {
            assert!(ids.insert(feature.id), "duplicate feature {}", feature.id);
            assert!(
                !feature.use_case.is_empty(),
                "{} has no use case",
                feature.id
            );
            for name in feature.tool_names {
                assert!(tools.insert(*name), "tool {name} is owned twice");
                assert!(!matches!(
                    *name,
                    "read"
                        | "write"
                        | "edit"
                        | "bash"
                        | "sh"
                        | "zsh"
                        | "powershell"
                        | "shell"
                        | "plugin_call"
                ));
            }
            if let Some(mut names) = feature.definition_names() {
                let mut declared: Vec<String> = feature
                    .tool_names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect();
                names.sort();
                declared.sort();
                assert_eq!(names, declared, "{} definitions drifted", feature.id);
            }
        }
    }

    #[test]
    fn startup_applies_each_compiled_feature_schema_once() {
        let root =
            std::env::temp_dir().join(format!("beale-feature-schemas-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        #[cfg(feature = "swarm")]
        db.migrate_schema("swarms", &["CREATE TABLE swarm_receipts(scan_id TEXT NOT NULL,actor TEXT NOT NULL,operation_id TEXT NOT NULL,content TEXT NOT NULL,result TEXT NOT NULL,PRIMARY KEY(scan_id,actor,operation_id));"]).unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        for feature in native_features() {
            assert_eq!(
                db.schema_version(feature.id).unwrap(),
                feature.migrations.len() as i64,
                "{}",
                feature.id
            );
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "swarm")]
    #[test]
    fn startup_upgrades_existing_lineage_receipts_before_opening_coordinator() {
        let root = std::env::temp_dir().join(format!(
            "beale-feature-upgrade-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        migrate(&db).unwrap();
        db.with_connection(|connection| {connection.execute_batch("ALTER TABLE swarm_lineage_receipts RENAME TO swarm_receipts; UPDATE schema_versions SET version=1 WHERE owner='beale-swarm'; INSERT INTO swarm_receipts VALUES('run-example','agent-example','operation-example','{}','child-example');")?;Ok(())}).unwrap();
        migrate(&db).unwrap();
        beale_swarm::Store::open(db.clone(), beale_swarm::flow::Registry::default()).unwrap();
        db.with_connection(|connection| {
            let child: String =
                connection.query_row("SELECT child_id FROM swarm_lineage_receipts", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(child, "child-example");
            Ok(())
        })
        .unwrap();
        assert_eq!(
            db.schema_version(beale_swarm::FEATURE_ID).unwrap(),
            beale_swarm::store::MIGRATIONS.len() as i64
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn uncompiled_or_unknown_features_never_apply() {
        let root = std::env::temp_dir().join(format!("beale-features-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        assert!(!applies(&db, "example-unknown-feature", "workspace-example").unwrap());
        #[cfg(not(feature = "swarm"))]
        {
            migrate(&db).unwrap();
            db.set_feature_enabled("beale-swarm", true).unwrap();
            assert!(!applies(&db, "beale-swarm", "workspace-example").unwrap());
            assert_eq!(db.schema_version("beale-swarm").unwrap(), 0);
            db.with_connection(|connection| {
                let exists: bool = connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='swarm_task_records')",
                    [],
                    |row| row.get(0),
                )?;
                assert!(!exists);
                Ok(())
            })
            .unwrap();
            assert!(!native_features().iter().any(|f| f.id == "beale-swarm"));
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retired_features_are_not_registered() {
        let features = native_features();
        assert!(
            !features
                .iter()
                .any(|feature| matches!(feature.id, "beale-memories" | "beale-runbooks"))
        );
    }

    #[test]
    fn standard_harness_components_ignore_legacy_feature_state() {
        let root =
            std::env::temp_dir().join(format!("beale-standard-features-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        for id in [beale_goals::FEATURE_ID, beale_fleet::FEATURE_ID] {
            db.set_feature_enabled(id, false).unwrap();
            db.set_extension_scope("feature", id, false, &[]).unwrap();
            assert!(applies(&db, id, "workspace-example").unwrap());
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
