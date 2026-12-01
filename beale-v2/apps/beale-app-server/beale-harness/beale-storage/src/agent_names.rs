use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::HostDatabase;

const ADJECTIVES: [&str; 32] = [
    "amber", "brisk", "cobalt", "cosmic", "daring", "ember", "frost", "glimmer", "hollow",
    "indigo", "jade", "kinetic", "lunar", "mellow", "neon", "nimble", "opal", "quartz", "radiant",
    "ripple", "silver", "solar", "swift", "tidal", "ultra", "velvet", "vivid", "wild", "winter",
    "xenial", "yellow", "zenith",
];
const NOUNS: [&str; 32] = [
    "arc", "beacon", "comet", "delta", "echo", "falcon", "glide", "harbor", "isotope", "jolt",
    "kite", "lantern", "meteor", "nova", "orbit", "pulse", "quasar", "raven", "signal", "spark",
    "thunder", "vector", "voyager", "wave", "whisper", "zephyr", "atlas", "cipher", "drift",
    "flare", "glow", "prism",
];

fn name_for_ordinal(ordinal: u64) -> String {
    let mut value = ordinal;
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % 36) as usize] as char);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    let suffix: String = digits.into_iter().rev().collect();
    format!(
        "{}-{}-{suffix:0>4}",
        ADJECTIVES[(ordinal % ADJECTIVES.len() as u64) as usize],
        NOUNS[((ordinal / ADJECTIVES.len() as u64) % NOUNS.len() as u64) as usize]
    )
}

pub(crate) fn reserve(
    tx: &Transaction<'_>,
    workspace: &str,
    session: Option<&str>,
) -> Result<String> {
    ensure!(!workspace.is_empty(), "missing agent workspace");
    if let Some(session) = session {
        if let Some(name) = tx
            .query_row(
                "SELECT name FROM workspace_agent_names WHERE session_id=?1 AND workspace_id=?2",
                params![session, workspace],
                |row| row.get(0),
            )
            .optional()?
        {
            return Ok(name);
        }
        ensure!(
            tx.query_row(
                "SELECT workspace_id FROM workspace_agent_names WHERE session_id=?1",
                [session],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_none(),
            "session agent belongs to another workspace"
        );
    }
    let mut ordinal: i64 = tx.query_row(
        "SELECT COALESCE(MAX(ordinal) + 1, 0) FROM workspace_agent_names WHERE workspace_id=?1",
        [workspace],
        |row| row.get(0),
    )?;
    for _ in 0..1024 {
        let name = name_for_ordinal(u64::try_from(ordinal)?);
        if tx.execute(
            "INSERT OR IGNORE INTO workspace_agent_names(workspace_id,ordinal,name,session_id) VALUES(?1,?2,?3,?4)",
            params![workspace, ordinal, name, session],
        )? == 1
        {
            return Ok(name);
        }
        ordinal = ordinal
            .checked_add(1)
            .context("agent name sequence exhausted")?;
    }
    anyhow::bail!("agent name reservation exhausted")
}

impl HostDatabase {
    pub fn ensure_session_agent_name(&self, workspace: &str, session: &str) -> Result<String> {
        ensure!(
            !session.is_empty() && session.len() <= 128,
            "invalid agent session"
        );
        self.with_connection(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let name = reserve(&tx, workspace, Some(session))?;
            tx.commit()?;
            Ok(name)
        })
    }

    pub fn session_agent_name(&self, session: &str) -> Result<Option<String>> {
        self.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT name FROM workspace_agent_names WHERE session_id=?1",
                    [session],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }
}

pub(crate) fn migrate_existing(db: &mut rusqlite::Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let old_swarm_names: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='swarm_agent_names')",
        [],
        |row| row.get(0),
    )?;
    let imported: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM workspace_agent_name_migrations WHERE key='legacy-swarm')",
        [],
        |row| row.get(0),
    )?;
    if old_swarm_names && !imported {
        tx.execute(
            "INSERT OR IGNORE INTO workspace_agent_names(workspace_id,ordinal,name)
             SELECT workspace_id,ordinal,name FROM swarm_agent_names",
            [],
        )?;
        tx.execute(
            "INSERT INTO workspace_agent_name_migrations(key) VALUES('legacy-swarm')",
            [],
        )?;
    }
    let swarm_scans: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='swarm_scans')",
        [],
        |row| row.get(0),
    )?;
    let sessions = {
        let mut statement = tx.prepare(
            "SELECT id,workspace_id FROM sessions WHERE workspace_id!='internal:quick-chats'
             AND id NOT IN (SELECT session_id FROM workspace_agent_names WHERE session_id IS NOT NULL)
             ORDER BY created_at_ms,id",
        )?;
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if sessions.is_empty() {
        tx.commit()?;
        return Ok(());
    }
    if swarm_scans {
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS legacy_swarm_sessions (
               session_id TEXT PRIMARY KEY, name TEXT NOT NULL);
             DELETE FROM legacy_swarm_sessions;
             INSERT OR IGNORE INTO legacy_swarm_sessions(session_id,name)
             SELECT CASE WHEN json_extract(agent.value,'$.summary.parent_id') IS NULL
                         THEN scan.id ELSE json_extract(agent.value,'$.summary.id') END,
                    COALESCE(json_extract(agent.value,'$.summary.name'),'')
             FROM swarm_scans AS scan,
                  json_each(CASE WHEN json_valid(scan.document) THEN scan.document ELSE '{}' END,'$.agents') AS agent;",
        )?;
    }
    for (session, workspace) in sessions {
        if swarm_scans {
            let swarm_name: Option<String> = tx
                .query_row(
                    "SELECT name FROM legacy_swarm_sessions WHERE session_id=?1",
                    [&session],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(name) = swarm_name {
                if !name.is_empty() {
                    tx.execute(
                        "UPDATE workspace_agent_names SET session_id=?1 WHERE workspace_id=?2 AND name=?3",
                        params![session, workspace, name],
                    )?;
                }
                continue;
            }
        }
        reserve(&tx, &workspace, Some(&session))?;
    }
    if swarm_scans {
        tx.execute_batch("DROP TABLE legacy_swarm_sessions;")?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn one_million_names_are_distinct_and_bounded() {
        let mut seen = HashSet::with_capacity(1_000_000);
        for ordinal in 0..1_000_000 {
            let name = name_for_ordinal(ordinal);
            assert!(name.len() <= 64);
            assert!(
                name.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            );
            assert!(seen.insert(name));
        }
    }

    #[test]
    fn main_names_survive_restart_and_import_prior_swarm_reservations() {
        let root =
            std::env::temp_dir().join(format!("beale-agent-names-test-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let first = db
            .ensure_session_agent_name("workspace-example", "session-first-example")
            .unwrap();
        assert_eq!(
            db.ensure_session_agent_name("workspace-example", "session-first-example")
                .unwrap(),
            first
        );
        db.with_connection(|connection| {
            connection.execute_batch(
                r#"CREATE TABLE swarm_agent_names (
                   workspace_id TEXT NOT NULL, ordinal INTEGER NOT NULL, name TEXT NOT NULL,
                   PRIMARY KEY(workspace_id,ordinal), UNIQUE(workspace_id,name));
                 INSERT INTO swarm_agent_names VALUES('workspace-example',1,'brisk-arc-0001');
                 CREATE TABLE swarm_scans (id TEXT PRIMARY KEY, document TEXT NOT NULL);
                 INSERT INTO swarm_scans VALUES(
                   'scan-legacy-example',
                   '{"agents":[{"summary":{"id":"agent-legacy-example","parent_id":null,"name":"brisk-arc-0001"}}]}');
                 INSERT INTO sessions(id,workspace_id,title,created_at_ms,last_message_at_ms)
                 VALUES('session-legacy-example','workspace-example','Example',1,1),
                       ('scan-legacy-example','workspace-example','Example Swarm',2,2);"#,
            )?;
            Ok(())
        })
        .unwrap();
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        let legacy = reopened
            .session_agent_name("session-legacy-example")
            .unwrap()
            .unwrap();
        assert_eq!(
            reopened
                .session_agent_name("scan-legacy-example")
                .unwrap()
                .as_deref(),
            Some("brisk-arc-0001")
        );
        assert_ne!(legacy, first);
        assert_ne!(legacy, "brisk-arc-0001");
        assert_eq!(
            reopened
                .ensure_session_agent_name("workspace-example", "session-first-example")
                .unwrap(),
            first
        );
        assert_eq!(
            reopened
                .ensure_session_agent_name("workspace-other-example", "session-other-example")
                .unwrap(),
            first
        );
        drop(reopened);
        let again = HostDatabase::open(&root).unwrap();
        assert_eq!(
            again
                .session_agent_name("scan-legacy-example")
                .unwrap()
                .as_deref(),
            Some("brisk-arc-0001")
        );
        let imports: i64 = again
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT count(*) FROM workspace_agent_name_migrations WHERE key='legacy-swarm'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(imports, 1);
        drop(again);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn separate_connections_allocate_distinct_names_concurrently() {
        let root =
            std::env::temp_dir().join(format!("beale-agent-names-test-{}", uuid::Uuid::new_v4()));
        let first = HostDatabase::open(&root).unwrap();
        let second = HostDatabase::open(&root).unwrap();
        let mut tasks = Vec::new();
        for index in 0..32 {
            let db = if index % 2 == 0 {
                first.clone()
            } else {
                second.clone()
            };
            tasks.push(std::thread::spawn(move || {
                db.ensure_session_agent_name(
                    "workspace-example",
                    &format!("session-example-{index}"),
                )
                .unwrap()
            }));
        }
        let names = tasks
            .into_iter()
            .map(|task| task.join().unwrap())
            .collect::<HashSet<_>>();
        assert_eq!(names.len(), 32);
        drop(first);
        drop(second);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn host_v3_sessions_receive_names_on_upgrade() {
        let root =
            std::env::temp_dir().join(format!("beale-agent-names-test-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        db.with_connection(|connection| {
            connection.execute_batch(
                "DROP TABLE workspace_agent_names;
                 DROP TABLE workspace_agent_name_migrations;
                 UPDATE schema_versions SET version=3 WHERE owner='host';
                 INSERT INTO sessions(id,workspace_id,title,created_at_ms,last_message_at_ms)
                 VALUES('session-existing-example','workspace-example','Existing example',1,1);",
            )?;
            Ok(())
        })
        .unwrap();
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        assert_eq!(reopened.schema_version("host").unwrap(), 4);
        let session = reopened
            .session("session-existing-example")
            .unwrap()
            .unwrap();
        assert!(!session.session.agent_name.is_empty());
        assert_eq!(
            reopened
                .ensure_session_agent_name("workspace-example", "session-existing-example")
                .unwrap(),
            session.session.agent_name
        );
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
