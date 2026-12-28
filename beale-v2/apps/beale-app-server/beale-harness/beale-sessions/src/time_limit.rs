//! Durable wall-clock limit shared by a research session and its Swarm runs.
use anyhow::{Result, ensure};
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};

pub(crate) const GRACE_MS: i64 = 10 * 60_000;
pub(crate) const MAX_MINUTES: u64 = beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES;
pub(crate) const SOFT_NOTICE: &str = "The research session time limit has been reached. Finish current work, save useful results, and provide a final summary now. The hard cutoff is at most 10 minutes away. Do not start new work.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limit {
    pub soft_ms: i64,
    pub hard_ms: i64,
}

impl Limit {
    pub fn minutes(self, started_ms: u128) -> u64 {
        ((self.soft_ms.max(0) as u128).saturating_sub(started_ms) / 60_000)
            .min(u128::from(MAX_MINUTES)) as u64
    }

    pub fn soft(self, now_ms: i64) -> bool {
        now_ms >= self.soft_ms
    }
    pub fn hard(self, now_ms: i64) -> bool {
        now_ms >= self.hard_ms
    }
}

pub(crate) fn now_ms() -> i64 {
    crate::runner::now() as i64
}

pub(crate) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("session-time-limit", &["CREATE TABLE session_time_limits (session_id TEXT PRIMARY KEY, soft_ms INTEGER NOT NULL, hard_ms INTEGER NOT NULL CHECK(hard_ms > soft_ms));"])
}

pub(crate) fn set(
    db: &HostDatabase,
    session_id: &str,
    started_ms: u128,
    minutes: u64,
) -> Result<Option<Limit>> {
    if minutes == 0 {
        return get(db, session_id);
    }
    ensure!(minutes <= MAX_MINUTES, "invalid session time limit");
    let started = i64::try_from(started_ms)?;
    let soft_ms = started
        .checked_add(
            i64::try_from(minutes)?
                .checked_mul(60_000)
                .ok_or_else(|| anyhow::anyhow!("time limit overflow"))?,
        )
        .ok_or_else(|| anyhow::anyhow!("time limit overflow"))?;
    let hard_ms = soft_ms
        .checked_add(GRACE_MS)
        .ok_or_else(|| anyhow::anyhow!("time limit overflow"))?;
    db.with_connection(|connection| {
        connection.execute("INSERT OR IGNORE INTO session_time_limits(session_id,soft_ms,hard_ms) VALUES (?1,?2,?3)", params![session_id,soft_ms,hard_ms])?;
        Ok(())
    })?;
    let saved = get(db, session_id)?;
    ensure!(
        saved == Some(Limit { soft_ms, hard_ms }),
        "session time limit changed"
    );
    Ok(saved)
}

pub(crate) fn get(db: &HostDatabase, session_id: &str) -> Result<Option<Limit>> {
    db.with_connection(|connection| {
        Ok(connection
            .query_row(
                "SELECT soft_ms,hard_ms FROM session_time_limits WHERE session_id=?1",
                [session_id],
                |row| {
                    Ok(Limit {
                        soft_ms: row.get(0)?,
                        hard_ms: row.get(1)?,
                    })
                },
            )
            .optional()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durable_limit_has_soft_and_ten_minute_hard_deadlines() {
        let root =
            std::env::temp_dir().join(format!("beale-time-limit-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        migrate(&db).unwrap();
        assert_eq!(set(&db, "session-example", 1_000, 0).unwrap(), None);
        let limit = set(&db, "session-example", 1_000, 2).unwrap().unwrap();
        assert_eq!(limit.soft_ms, 121_000);
        assert_eq!(limit.minutes(1_000), 2);
        assert_eq!(limit.hard_ms, 721_000);
        assert!(!limit.soft(120_999));
        assert!(limit.soft(121_000));
        assert!(!limit.hard(720_999));
        assert!(limit.hard(721_000));
        assert_eq!(get(&db, "session-example").unwrap(), Some(limit));
        assert_eq!(set(&db, "session-example", 1_000, 2).unwrap(), Some(limit));
        assert!(set(&db, "session-example", 1_000, 3).is_err());
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        migrate(&reopened).unwrap();
        assert_eq!(get(&reopened, "session-example").unwrap(), Some(limit));
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
