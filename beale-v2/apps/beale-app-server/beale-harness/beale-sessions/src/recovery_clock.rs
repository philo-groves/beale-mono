//! Host work time, independent of client connections and wall-clock adjustments.
use super::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema(
        "session-work-clock",
        &[
            "CREATE TABLE session_work_clocks (
        job TEXT PRIMARY KEY REFERENCES session_recovery(id), turn_number INTEGER NOT NULL,
        elapsed_ms INTEGER NOT NULL);",
            "ALTER TABLE session_work_clocks ADD COLUMN prompt_at_ms INTEGER NOT NULL DEFAULT 0;",
        ],
    )
}

pub(crate) struct WorkClock {
    pub(crate) prompt_at_ms: u64,
    recovery: Arc<Recovery>,
    turn: i64,
    base: u64,
    started: Instant,
    task: tokio::task::JoinHandle<()>,
}

impl WorkClock {
    pub(crate) fn elapsed(&self) -> u64 {
        self.base
            .saturating_add(self.started.elapsed().as_millis().min(u64::MAX as u128) as u64)
    }
}

fn record(recovery: &Recovery, turn: i64, elapsed: u64) -> Result<()> {
    recovery.db.with_connection(|db| {
        db.execute(
            "UPDATE session_work_clocks SET elapsed_ms=max(elapsed_ms,?3)
            WHERE job=?1 AND turn_number=?2",
            params![recovery.id, turn, i64::try_from(elapsed)?],
        )?;
        Ok(())
    })
}

impl Drop for WorkClock {
    fn drop(&mut self) {
        self.task.abort();
        if let Err(error) = record(&self.recovery, self.turn, self.elapsed()) {
            beale_host_log::error!("Could not save session work duration: {error:#}");
        }
    }
}

impl Recovery {
    pub(crate) fn work_time(&self) -> Result<(u64, u64)> {
        self.db.with_connection(|db| {
            let saved: Option<(i64, i64)> = db
                .query_row(
                    "SELECT turn_number,elapsed_ms FROM session_work_clocks WHERE job=?1",
                    [&self.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (turn, elapsed) = saved.unwrap_or((0, 0));
            Ok((u64::try_from(turn)?, u64::try_from(elapsed)?))
        })
    }

    pub(crate) fn start_work_clock(&self, turn: i64) -> Result<WorkClock> {
        let (base, prompt_at_ms) = self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let saved: Option<(i64, i64, i64)> = tx.query_row(
                "SELECT turn_number,elapsed_ms,prompt_at_ms FROM session_work_clocks WHERE job=?1", [&self.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?;
            let prompt_at_ms = match saved {
                Some((number, _, at_ms)) if number == turn => u64::try_from(at_ms)?,
                _ => crate::runner::now(),
            };
            let base = if let Some((number, elapsed, _)) = saved {
                ensure!(number <= turn, "work clock cannot rewind a turn");
                if number == turn { u64::try_from(elapsed)? } else { 0 }
            } else {
                // Upgrade an existing ordinary checkpoint without resetting its work.
                let checkpoint: Option<String> = tx.query_row(
                    "SELECT checkpoint FROM session_recovery WHERE id=?1", [&self.id], |row| row.get(0))?;
                let mut elapsed = checkpoint.map(|text| serde_json::from_str::<Snapshot>(&text))
                    .transpose()?.map_or(0, |snapshot| snapshot.elapsed_ms);
                let runners: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='runner_operations')", [], |row| row.get(0))?;
                if runners {
                    let started: Option<i64> = tx.query_row("SELECT min(started_at_ms) FROM runner_operations
                        WHERE assignment_id=?1 AND started_at_ms>0", [format!("{}.{turn}", self.id)], |row| row.get(0))?;
                    if let Some(started) = started {
                        // Legacy guest checkpoints had no duration counter. This
                        // one-time upgrade uses the earliest host receipt.
                        elapsed = elapsed.max(crate::runner::now().saturating_sub(u64::try_from(started)?));
                    }
                }
                elapsed
            };
            let tool_elapsed: Option<i64> = tx.query_row("SELECT max(json_extract(result,'$.elapsed_ms'))
                FROM session_recovery_tools WHERE job=?1 AND result IS NOT NULL
                AND json_extract(result,'$.row.turn_number')=?2", params![self.id, turn], |row| row.get(0))?;
            let base = base.max(u64::try_from(tool_elapsed.unwrap_or(0))?);
            tx.execute("INSERT INTO session_work_clocks(job,turn_number,elapsed_ms,prompt_at_ms) VALUES(?1,?2,?3,?4)
                ON CONFLICT(job) DO UPDATE SET turn_number=excluded.turn_number,elapsed_ms=excluded.elapsed_ms,prompt_at_ms=excluded.prompt_at_ms",
                params![self.id, turn, i64::try_from(base)?, i64::try_from(prompt_at_ms)?])?;
            tx.commit()?;
            Ok((base, prompt_at_ms))
        })?;
        let started = Instant::now();
        let recovery = Arc::new(self.clone());
        let weak = Arc::downgrade(&recovery);
        let task = tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(1));
            loop {
                timer.tick().await;
                let Some(recovery) = weak.upgrade() else {
                    break;
                };
                let elapsed =
                    base.saturating_add(started.elapsed().as_millis().min(u64::MAX as u128) as u64);
                if let Err(error) = record(&recovery, turn, elapsed) {
                    beale_host_log::error!("Could not checkpoint session work duration: {error:#}");
                }
            }
        });
        Ok(WorkClock {
            prompt_at_ms,
            recovery,
            turn,
            base,
            started,
            task,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn work_time_survives_reopen_and_old_turns_cannot_change_new_turns() {
        let path =
            std::env::temp_dir().join(format!("beale-clock-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&path).unwrap();
        super::super::migrate(&db).unwrap();
        let recovery =
            Recovery::admit(&db, "turn-example", &SubmitSessionTurnRequest::default()).unwrap();
        let clock = recovery.start_work_clock(1).unwrap();
        assert!(clock.prompt_at_ms > 0);
        let prompt_at_ms = clock.prompt_at_ms;
        record(&recovery, 1, 90_000).unwrap();
        drop(clock);
        assert_eq!(recovery.work_time().unwrap(), (1, 90_000));
        let reopened = Recovery {
            db: HostDatabase::open(&path).unwrap(),
            id: recovery.id.clone(),
        };
        let clock = reopened.start_work_clock(1).unwrap();
        assert_eq!(clock.base, 90_000);
        assert_eq!(clock.prompt_at_ms, prompt_at_ms);
        drop(clock);
        let next = reopened.start_work_clock(2).unwrap();
        assert_eq!(next.base, 0);
        record(&recovery, 1, 180_000).unwrap();
        assert_eq!(reopened.work_time().unwrap(), (2, 0));
        drop(next);
        drop(reopened);
        drop(recovery);
        drop(db);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(path).unwrap();
    }
}
