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

    for (session, workspace) in sessions {
        reserve(&tx, &workspace, Some(&session))?;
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
        std::fs::create_dir_all(&root).unwrap();
        let mut db = rusqlite::Connection::open(root.join("state.sqlite")).unwrap();
        crate::schema::ensure_registry(&db).unwrap();
        crate::schema::apply(&mut db, crate::HOST_OWNER, &crate::HOST_MIGRATIONS[..3]).unwrap();
        db.execute_batch(
            "INSERT INTO sessions(id,workspace_id,title,created_at_ms,last_message_at_ms)
             VALUES('session-existing-example','workspace-example','Existing example',1,1);",
        )
        .unwrap();
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        assert_eq!(
            reopened.schema_version("host").unwrap(),
            crate::HOST_MIGRATIONS.len() as i64
        );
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
