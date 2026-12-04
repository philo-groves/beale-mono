//! Durable, session-wide Swarm admission ceiling.
use anyhow::{Result, ensure};
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};

pub(crate) const DEFAULT: u32 = beale_contracts::DEFAULT_SESSION_SWARM_MAX_AGENTS;
pub(crate) const MAX: u32 = beale_contracts::MAX_SESSION_SWARM_MAX_AGENTS;

pub(crate) fn validate(value: u32) -> Result<u32> {
    ensure!((1..=MAX).contains(&value), "invalid session Swarm maximum");
    Ok(value)
}

pub(crate) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("session-swarm-limit", &["CREATE TABLE session_swarm_limits (session_id TEXT PRIMARY KEY, max_agents INTEGER NOT NULL CHECK(max_agents BETWEEN 1 AND 1024));"])
}

pub(crate) fn get(db: &HostDatabase, session_id: &str) -> Result<u32> {
    db.with_connection(|connection| {
        let present: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='session_swarm_limits')",
            [], |row| row.get(0),
        )?;
        if !present {
            return Ok(DEFAULT);
        }
        Ok(connection
            .query_row(
                "SELECT max_agents FROM session_swarm_limits WHERE session_id=?1",
                [session_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(DEFAULT))
    })
}

pub(crate) fn set(db: &HostDatabase, session_id: &str, value: u32) -> Result<()> {
    let value = validate(value)?;
    db.with_connection(|connection| {
        connection.execute("INSERT INTO session_swarm_limits(session_id,max_agents) VALUES (?1,?2) ON CONFLICT(session_id) DO UPDATE SET max_agents=excluded.max_agents", params![session_id, value])?;
        Ok(())
    })
}

pub(crate) fn set_initial(db: &HostDatabase, session_id: &str, value: u32) -> Result<()> {
    let value = validate(value)?;
    db.with_connection(|connection| {
        connection.execute(
            "INSERT OR IGNORE INTO session_swarm_limits(session_id,max_agents) VALUES (?1,?2)",
            params![session_id, value],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_persists_and_defaults() {
        let root = std::env::temp_dir().join(format!(
            "beale-swarm-limit-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        migrate(&db).unwrap();
        assert_eq!(get(&db, "session-example").unwrap(), DEFAULT);
        assert!(validate(0).is_err());
        assert!(validate(MAX + 1).is_err());
        set(&db, "session-example", 40).unwrap();
        assert_eq!(get(&db, "session-example").unwrap(), 40);
        set(&db, "session-example", 4).unwrap();
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        migrate(&reopened).unwrap();
        assert_eq!(get(&reopened, "session-example").unwrap(), 4);
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
