//! Fleet persistence in the shared host database.
//!
//! This feature owns these tables and applies [`MIGRATIONS`] under its feature
//! ID; builds without the feature never create them.

use anyhow::{Result, ensure};
use beale_storage::{
    HostDatabase,
    rusqlite::{self, OptionalExtension, params},
};
use std::collections::HashSet;

/// Ordered schema versions for this feature's tables.
pub const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7, V8, V9, V10];

const V1: &str = "
CREATE TABLE fleet_totp_secret (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    secret BLOB NOT NULL CHECK (length(secret) = 20)
);
CREATE TABLE manual_browsers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    executable TEXT NOT NULL UNIQUE
);
CREATE TABLE fleet_browser_settings (
    browser_id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    all_workspaces INTEGER NOT NULL CHECK (all_workspaces IN (0, 1))
);
CREATE TABLE fleet_browser_workspace_scope (
    browser_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    PRIMARY KEY(browser_id, workspace_id),
    FOREIGN KEY(browser_id) REFERENCES fleet_browser_settings(browser_id) ON DELETE CASCADE
);
CREATE TABLE fleet_preferred_browser (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    browser_id TEXT NOT NULL
);
CREATE TABLE fleet_vm_settings (
    vm_id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    all_workspaces INTEGER NOT NULL CHECK (all_workspaces IN (0, 1)),
    can_run INTEGER NOT NULL CHECK (can_run IN (0, 1)),
    can_clone INTEGER NOT NULL CHECK (can_clone IN (0, 1))
);
CREATE TABLE fleet_vm_workspace_scope (
    vm_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    PRIMARY KEY(vm_id, workspace_id),
    FOREIGN KEY(vm_id) REFERENCES fleet_vm_settings(vm_id) ON DELETE CASCADE
);
CREATE TABLE fleet_research_tool_settings (
    tool_id TEXT PRIMARY KEY,
    allow_locally INTEGER NOT NULL DEFAULT 0,
    allow_in_vms INTEGER NOT NULL DEFAULT 0
);
";

const V2: &str = "ALTER TABLE fleet_vm_settings DROP COLUMN can_clone;";

const V3: &str = "ALTER TABLE fleet_research_tool_settings DROP COLUMN allow_locally;
ALTER TABLE fleet_research_tool_settings DROP COLUMN allow_in_vms;
ALTER TABLE fleet_research_tool_settings ADD COLUMN preference INTEGER NOT NULL DEFAULT 0 CHECK(preference BETWEEN 0 AND 2);";
const V4: &str = "ALTER TABLE fleet_vm_settings ADD COLUMN used_for_discovery INTEGER NOT NULL DEFAULT 1 CHECK(used_for_discovery IN (0, 1));
ALTER TABLE fleet_vm_settings ADD COLUMN used_for_validation INTEGER NOT NULL DEFAULT 1 CHECK(used_for_validation IN (0, 1));";
const V5: &str = "ALTER TABLE fleet_vm_settings ADD COLUMN allow_auto_scaling INTEGER NOT NULL DEFAULT 0 CHECK(allow_auto_scaling IN (0, 1));";
const V6: &str = "CREATE TABLE fleet_vm_clones (
    clone_key TEXT PRIMARY KEY,
    source_vm_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    clone_name TEXT NOT NULL,
    clone_vm_id TEXT,
    last_used_ms INTEGER NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('preparing', 'ready', 'cleanup_pending')),
    UNIQUE(source_vm_id, session_id, agent_id)
);";

const V7: &str = "ALTER TABLE fleet_vm_settings DROP COLUMN can_run;";

// Keep legacy clone ownership records for operator reconciliation; no VM is deleted.
const V8: &str = "ALTER TABLE fleet_vm_settings DROP COLUMN allow_auto_scaling;";

const V9: &str = "ALTER TABLE fleet_vm_settings ADD COLUMN max_concurrent_agents INTEGER NOT NULL DEFAULT 1 CHECK(max_concurrent_agents BETWEEN 1 AND 4294967295);";

const V10: &str = "DROP TABLE fleet_research_tool_settings;";

/// Creates or upgrades this feature's tables.
pub fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema(crate::FEATURE_ID, MIGRATIONS)?;
    beale_storage::fleet_coordination::FleetCoordinationStore::open(db.clone())?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManualBrowserRow {
    pub id: String,
    pub name: String,
    pub executable: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserSettings {
    pub enabled: bool,
    pub all_workspaces: bool,
    pub workspace_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualMachineSettings {
    /// True when a settings row exists; saving settings registers the VM.
    pub registered: bool,
    pub enabled: bool,
    pub all_workspaces: bool,
    pub workspace_ids: Vec<String>,
    pub used_for: beale_contracts::hive::ComputeUsage,
    pub max_concurrent_agents: u32,
}

impl Default for VirtualMachineSettings {
    fn default() -> Self {
        Self {
            registered: false,
            enabled: true,
            all_workspaces: true,
            workspace_ids: Vec::new(),
            used_for: Default::default(),
            max_concurrent_agents: 1,
        }
    }
}

/// Fleet settings on the host database.
pub trait FleetStore {
    fn manual_browsers(&self) -> Result<Vec<ManualBrowserRow>>;
    fn add_manual_browser(&self, row: &ManualBrowserRow) -> Result<()>;
    fn remove_manual_browser(&self, id: &str) -> Result<bool>;
    fn browser_settings(&self, id: &str) -> Result<BrowserSettings>;
    fn preferred_browser_id(&self) -> Result<Option<String>>;
    fn set_preferred_browser_id(&self, id: &str) -> Result<()>;
    fn set_browser_settings(&self, id: &str, settings: &BrowserSettings) -> Result<()>;
    fn virtual_machine_settings(&self, id: &str) -> Result<VirtualMachineSettings>;
    fn set_virtual_machine_settings(
        &self,
        id: &str,
        settings: &VirtualMachineSettings,
    ) -> Result<()>;
    fn fleet_totp_secret(&self) -> Result<Option<Vec<u8>>>;
    fn get_or_create_fleet_totp_secret(&self, candidate: &[u8]) -> Result<Vec<u8>>;
    /// Replaces the authenticator secret; earlier authenticator entries stop working.
    fn rotate_fleet_totp_secret(&self, secret: &[u8]) -> Result<()>;
}

impl FleetStore for HostDatabase {
    fn manual_browsers(&self) -> Result<Vec<ManualBrowserRow>> {
        self.with_connection(|connection| {
            let mut statement = connection
                .prepare("SELECT id, name, executable FROM manual_browsers ORDER BY name, id")?;
            let rows = statement.query_map([], |row| {
                Ok(ManualBrowserRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    executable: row.get(2)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Into::into)
        })
    }

    fn add_manual_browser(&self, row: &ManualBrowserRow) -> Result<()> {
        self.with_connection(|connection| {
            connection.execute(
                "INSERT INTO manual_browsers(id, name, executable) VALUES (?1, ?2, ?3)",
                params![row.id, row.name, row.executable],
            )?;
            Ok(())
        })
    }

    fn remove_manual_browser(&self, id: &str) -> Result<bool> {
        self.with_connection(|connection| {
            let transaction = connection.transaction()?;
            let removed =
                transaction.execute("DELETE FROM manual_browsers WHERE id = ?1", [id])? > 0;
            if removed {
                transaction.execute(
                    "DELETE FROM fleet_browser_settings WHERE browser_id = ?1",
                    [id],
                )?;
                transaction.execute(
                    "DELETE FROM fleet_preferred_browser WHERE id = 1 AND browser_id = ?1",
                    [id],
                )?;
            }
            transaction.commit()?;
            Ok(removed)
        })
    }

    fn browser_settings(&self, id: &str) -> Result<BrowserSettings> {
        self.with_connection(|connection| {
            let (enabled, all_workspaces) = connection
                .query_row(
                    "SELECT enabled, all_workspaces FROM fleet_browser_settings WHERE browser_id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .unwrap_or((true, true));
            let mut statement = connection.prepare(
                "SELECT workspace_id FROM fleet_browser_workspace_scope WHERE browser_id = ?1 ORDER BY workspace_id",
            )?;
            let ids = statement.query_map([id], |row| row.get(0))?;
            Ok(BrowserSettings {
                enabled,
                all_workspaces,
                workspace_ids: ids.collect::<rusqlite::Result<Vec<_>>>()?,
            })
        })
    }

    fn preferred_browser_id(&self) -> Result<Option<String>> {
        self.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT browser_id FROM fleet_preferred_browser WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(Into::into)
        })
    }

    fn set_preferred_browser_id(&self, id: &str) -> Result<()> {
        ensure!(
            !id.is_empty() && id.len() <= 80 && !id.chars().any(char::is_control),
            "invalid browser id"
        );
        self.with_connection(|connection| {
            connection.execute(
                "INSERT INTO fleet_preferred_browser(id, browser_id) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET browser_id = excluded.browser_id",
                [id],
            )?;
            Ok(())
        })
    }

    fn set_browser_settings(&self, id: &str, settings: &BrowserSettings) -> Result<()> {
        ensure!(!id.is_empty() && id.len() <= 80, "invalid browser id");
        ensure!(
            settings.workspace_ids.len() <= 128,
            "too many selected workspaces"
        );
        ensure!(
            !settings.all_workspaces || settings.workspace_ids.is_empty(),
            "all-workspaces scope cannot include workspace ids"
        );
        let mut unique = HashSet::new();
        ensure!(
            settings.workspace_ids.iter().all(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && !id.chars().any(char::is_control)
                    && unique.insert(id)
            }),
            "invalid or duplicate workspace id"
        );
        self.with_connection(|connection| {
            let transaction = connection.transaction()?;
            transaction.execute(
                "INSERT INTO fleet_browser_settings(browser_id, enabled, all_workspaces) VALUES (?1, ?2, ?3)
                 ON CONFLICT(browser_id) DO UPDATE SET enabled = excluded.enabled, all_workspaces = excluded.all_workspaces",
                params![id, settings.enabled, settings.all_workspaces],
            )?;
            transaction.execute("DELETE FROM fleet_browser_workspace_scope WHERE browser_id = ?1", [id])?;
            for workspace_id in &settings.workspace_ids {
                transaction.execute(
                    "INSERT INTO fleet_browser_workspace_scope(browser_id, workspace_id) VALUES (?1, ?2)",
                    params![id, workspace_id],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    fn virtual_machine_settings(&self, id: &str) -> Result<VirtualMachineSettings> {
        self.with_connection(|connection| {
            let Some((enabled, all_workspaces, discovery, validation, max_concurrent_agents)) = connection
                .query_row(
                    "SELECT enabled, all_workspaces, used_for_discovery, used_for_validation, max_concurrent_agents FROM fleet_vm_settings WHERE vm_id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
                )
                .optional()?
            else {
                return Ok(VirtualMachineSettings::default());
            };
            let mut statement = connection.prepare(
                "SELECT workspace_id FROM fleet_vm_workspace_scope WHERE vm_id = ?1 ORDER BY workspace_id",
            )?;
            let ids = statement.query_map([id], |row| row.get(0))?;
            Ok(VirtualMachineSettings {
                max_concurrent_agents,
                registered: true,
                enabled,
                all_workspaces,
                workspace_ids: ids.collect::<rusqlite::Result<Vec<_>>>()?,
                used_for: beale_contracts::hive::ComputeUsage {
                    discovery,
                    validation,
                },
            })
        })
    }

    fn set_virtual_machine_settings(
        &self,
        id: &str,
        settings: &VirtualMachineSettings,
    ) -> Result<()> {
        ensure!(
            !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control),
            "invalid VM id"
        );
        ensure!(
            settings.workspace_ids.len() <= 128,
            "too many selected workspaces"
        );
        ensure!(
            !settings.all_workspaces || settings.workspace_ids.is_empty(),
            "all-workspaces scope cannot include workspace ids"
        );
        ensure!(
            settings.max_concurrent_agents > 0,
            "Max Concurrent Agents must be positive"
        );
        ensure!(
            settings.used_for.discovery || settings.used_for.validation,
            "VM must be used for discovery or validation"
        );
        let mut unique = HashSet::new();
        ensure!(
            settings.workspace_ids.iter().all(|workspace_id| {
                uuid::Uuid::parse_str(workspace_id).is_ok() && unique.insert(workspace_id)
            }),
            "invalid or duplicate workspace id"
        );
        self.with_connection(|connection| {
            let transaction = connection.transaction()?;
            transaction.execute(
                "INSERT INTO fleet_vm_settings(vm_id, enabled, all_workspaces, used_for_discovery, used_for_validation, max_concurrent_agents)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(vm_id) DO UPDATE SET enabled = excluded.enabled,
                     all_workspaces = excluded.all_workspaces,
                     used_for_discovery = excluded.used_for_discovery,
                     used_for_validation = excluded.used_for_validation,
                     max_concurrent_agents = excluded.max_concurrent_agents",
                params![
                    id,
                    settings.enabled,
                    settings.all_workspaces,
                    settings.used_for.discovery,
                    settings.used_for.validation,
                    settings.max_concurrent_agents,
                ],
            )?;
            transaction.execute(
                "DELETE FROM fleet_vm_workspace_scope WHERE vm_id = ?1",
                [id],
            )?;
            for workspace_id in &settings.workspace_ids {
                transaction.execute(
                    "INSERT INTO fleet_vm_workspace_scope(vm_id, workspace_id) VALUES (?1, ?2)",
                    params![id, workspace_id],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    fn fleet_totp_secret(&self) -> Result<Option<Vec<u8>>> {
        self.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT secret FROM fleet_totp_secret WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(Into::into)
        })
    }

    fn get_or_create_fleet_totp_secret(&self, candidate: &[u8]) -> Result<Vec<u8>> {
        ensure!(candidate.len() == 20, "invalid Hive TOTP secret length");
        self.with_connection(|connection| {
            let transaction = connection.transaction()?;
            transaction.execute(
                "INSERT OR IGNORE INTO fleet_totp_secret(id, secret) VALUES (1, ?1)",
                [candidate],
            )?;
            let secret: Vec<u8> = transaction.query_row(
                "SELECT secret FROM fleet_totp_secret WHERE id = 1",
                [],
                |row| row.get(0),
            )?;
            transaction.commit()?;
            ensure!(secret.len() == 20, "invalid stored Hive TOTP secret");
            Ok(secret)
        })
    }

    fn rotate_fleet_totp_secret(&self, secret: &[u8]) -> Result<()> {
        ensure!(secret.len() == 20, "invalid Hive TOTP secret length");
        self.with_connection(|connection| {
            connection.execute(
                "INSERT INTO fleet_totp_secret(id, secret) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET secret = excluded.secret",
                [secret],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn research_tool_settings_are_removed_from_upgraded_and_fresh_databases() {
        for upgrading in [false, true] {
            let root = root();
            let db = HostDatabase::open(&root).unwrap();
            if upgrading {
                db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..9])
                    .unwrap();
                db.with_connection(|connection| {
                    connection.execute("INSERT INTO fleet_research_tool_settings(tool_id, preference) VALUES ('example-tool', 2)", [])?;
                    Ok(())
                }).unwrap();
            }
            migrate(&db).unwrap();
            migrate(&db).unwrap();
            let count: i64 = db.with_connection(|connection| {
                Ok(connection.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'fleet_research_tool_settings'", [], |row| row.get(0))?)
            }).unwrap();
            assert_eq!(count, 0);
            assert_eq!(
                db.virtual_machine_settings("tart:example-vm").unwrap(),
                VirtualMachineSettings::default()
            );
            drop(db);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    fn root() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "beale-feature-store-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ))
    }

    fn open(root: &std::path::Path) -> HostDatabase {
        let db = HostDatabase::open(root).unwrap();
        migrate(&db).unwrap();
        db
    }

    #[test]
    fn vm_registration_defaults_absent_and_persists_settings() {
        let root = root();
        let migrated = open(&root);
        let id = "hyper-v:00000000-0000-4000-8000-000000000001";
        assert_eq!(
            migrated.virtual_machine_settings(id).unwrap(),
            VirtualMachineSettings::default()
        );
        let selected = VirtualMachineSettings {
            max_concurrent_agents: 4,
            registered: true,
            enabled: false,
            all_workspaces: false,
            workspace_ids: vec![uuid::Uuid::nil().to_string()],
            used_for: beale_contracts::hive::ComputeUsage {
                discovery: false,
                validation: true,
            },
        };
        migrated
            .set_virtual_machine_settings(id, &selected)
            .unwrap();
        drop(migrated);
        let reopened = open(&root);
        assert_eq!(reopened.virtual_machine_settings(id).unwrap(), selected);
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vm_settings_migration_removes_allowances_and_preserves_registration() {
        let root = root();
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema(crate::FEATURE_ID, &[V1]).unwrap();
        let id = "hyper-v:00000000-0000-4000-8000-000000000001";
        let workspace_id = uuid::Uuid::nil().to_string();
        db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO fleet_vm_settings(vm_id, enabled, all_workspaces, can_run, can_clone)
                 VALUES (?1, 1, 0, 1, 1)",
                [id],
            )?;
            connection.execute(
                "INSERT INTO fleet_vm_workspace_scope(vm_id, workspace_id) VALUES (?1, ?2)",
                params![id, &workspace_id],
            )?;
            Ok(())
        })
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(db.schema_version(crate::FEATURE_ID).unwrap(), 10);
        let settings = db.virtual_machine_settings(id).unwrap();
        assert!(settings.enabled && settings.registered);
        assert_eq!(settings.used_for, Default::default());
        assert!(!settings.all_workspaces);
        assert_eq!(settings.workspace_ids, vec![workspace_id]);
        let clone_columns: i64 = db
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT count(*) FROM pragma_table_info('fleet_vm_settings') WHERE name IN ('can_clone', 'can_run', 'allow_auto_scaling')",
                    [],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(clone_columns, 0);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vm_migration_preserves_enabled_scope_for_both_old_run_and_scaling_values() {
        let root = root();
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..6])
            .unwrap();
        db.with_connection(|connection| {
            for (id, enabled, can_run, scaling) in [("tart:example-a", true, false, true), ("tart:example-b", false, true, false)] {
                connection.execute("INSERT INTO fleet_vm_settings(vm_id,enabled,all_workspaces,can_run,allow_auto_scaling,used_for_discovery,used_for_validation) VALUES(?1,?2,0,?3,?4,0,1)", params![id, enabled, can_run, scaling])?;
                connection.execute("INSERT INTO fleet_vm_workspace_scope(vm_id,workspace_id) VALUES(?1,?2)", params![id, uuid::Uuid::nil().to_string()])?;
            }
            Ok(())
        }).unwrap();
        migrate(&db).unwrap();
        drop(db);
        let db = open(&root);
        for (id, enabled) in [("tart:example-a", true), ("tart:example-b", false)] {
            let settings = db.virtual_machine_settings(id).unwrap();
            assert!(settings.registered);
            assert_eq!(settings.enabled, enabled);
            assert!(!settings.used_for.discovery);
            assert!(settings.used_for.validation);
            assert!(!settings.all_workspaces);
            assert_eq!(settings.workspace_ids, [uuid::Uuid::nil().to_string()]);
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn agent_limits_migrate_to_one_and_remain_independent_after_reopen() {
        let root = root();
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..8])
            .unwrap();
        db.with_connection(|connection| {
            for id in ["tart:example-a", "tart:example-b"] {
                connection.execute(
                    "INSERT INTO fleet_vm_settings(vm_id,enabled,all_workspaces) VALUES(?1,1,1)",
                    [id],
                )?;
            }
            Ok(())
        })
        .unwrap();
        migrate(&db).unwrap();
        let mut settings = db.virtual_machine_settings("tart:example-a").unwrap();
        assert_eq!(settings.max_concurrent_agents, 1);
        settings.max_concurrent_agents = 7;
        db.set_virtual_machine_settings("tart:example-a", &settings)
            .unwrap();
        settings.max_concurrent_agents = 0;
        assert!(
            db.set_virtual_machine_settings("tart:example-a", &settings)
                .is_err()
        );
        drop(db);
        let db = open(&root);
        assert_eq!(
            db.virtual_machine_settings("tart:example-a")
                .unwrap()
                .max_concurrent_agents,
            7
        );
        assert_eq!(
            db.virtual_machine_settings("tart:example-b")
                .unwrap()
                .max_concurrent_agents,
            1
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retiring_vm_scaling_retains_legacy_clone_records() {
        let root = root();
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..7])
            .unwrap();
        db.with_connection(|connection| {
            for state in ["preparing", "ready", "cleanup_pending"] {
                connection.execute("INSERT INTO fleet_vm_clones(clone_key,source_vm_id,session_id,agent_id,clone_name,clone_vm_id,last_used_ms,state) VALUES (?1,'tart:example-base','example-session',?1,'beale-example-clone','example-clone',123,?1)", [state])?;
            }
            Ok(())
        }).unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        let count: i64 = db.with_connection(|connection| {
            Ok(connection.query_row("SELECT count(*) FROM fleet_vm_clones WHERE source_vm_id='tart:example-base' AND clone_name='beale-example-clone' AND clone_vm_id='example-clone' AND last_used_ms=123 AND state=clone_key", [], |row| row.get(0))?)
        }).unwrap();
        assert_eq!(count, 3);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fleet_totp_secret_is_created_once_and_survives_restart() {
        let root = root();
        let db = open(&root);
        assert!(db.fleet_totp_secret().unwrap().is_none());
        assert_eq!(
            db.get_or_create_fleet_totp_secret(&[7; 20]).unwrap(),
            [7; 20]
        );
        assert_eq!(
            db.get_or_create_fleet_totp_secret(&[8; 20]).unwrap(),
            [7; 20]
        );
        drop(db);
        let reopened = open(&root);
        assert_eq!(reopened.fleet_totp_secret().unwrap().unwrap(), [7; 20]);
        assert!(reopened.rotate_fleet_totp_secret(&[9; 19]).is_err());
        reopened.rotate_fleet_totp_secret(&[9; 20]).unwrap();
        assert_eq!(
            reopened.get_or_create_fleet_totp_secret(&[8; 20]).unwrap(),
            [9; 20]
        );
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
