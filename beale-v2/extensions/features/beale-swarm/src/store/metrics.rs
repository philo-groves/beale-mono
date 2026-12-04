//! Durable, content-free Swarm state samples. A sample shares the run mutation transaction.
use anyhow::{Result, ensure};
use beale_contracts::swarm::{AgentStatus, Run};
use beale_storage::HostDatabase;
use beale_storage::rusqlite::{Connection, params};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_metric_samples (
 id INTEGER PRIMARY KEY,
 session_id TEXT NOT NULL,
 run_id TEXT NOT NULL,
 revision INTEGER NOT NULL,
 at_ms INTEGER NOT NULL CHECK(at_ms >= 0),
 queued INTEGER NOT NULL, dispatching INTEGER NOT NULL, running INTEGER NOT NULL,
 joining INTEGER NOT NULL, uncertain INTEGER NOT NULL, completed INTEGER NOT NULL,
 failed INTEGER NOT NULL, cancelled INTEGER NOT NULL,
 UNIQUE(run_id,revision)
);
CREATE INDEX IF NOT EXISTS swarm_metric_samples_page ON swarm_metric_samples(session_id,id);
";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusCounts {
    pub queued: u64,
    pub dispatching: u64,
    pub running: u64,
    pub joining: u64,
    pub uncertain: u64,
    pub completed: u64,
    pub failed: u64,
    pub cancelled: u64,
}
impl StatusCounts {
    pub fn total(&self) -> u64 {
        self.queued
            + self.dispatching
            + self.running
            + self.joining
            + self.uncertain
            + self.completed
            + self.failed
            + self.cancelled
    }
    fn add(&mut self, status: AgentStatus, amount: u64) {
        match status {
            AgentStatus::Queued => self.queued += amount,
            AgentStatus::Dispatching => self.dispatching += amount,
            AgentStatus::Running => self.running += amount,
            AgentStatus::Joining => self.joining += amount,
            AgentStatus::Uncertain => self.uncertain += amount,
            AgentStatus::Completed => self.completed += amount,
            AgentStatus::Failed => self.failed += amount,
            AgentStatus::Cancelled => self.cancelled += amount,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub id: u64,
    pub run_id: String,
    pub revision: u64,
    pub at_ms: u64,
    pub counts: StatusCounts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub run_count: u64,
    pub current: StatusCounts,
    pub samples: Vec<Sample>,
    pub next_id: u64,
    pub has_more: bool,
    pub history_complete: bool,
    pub sampled_peak_running: u64,
}

pub(super) fn record(db: &Connection, run: &Run) -> Result<()> {
    let mut counts = StatusCounts::default();
    for agent in &run.agents {
        counts.add(agent.status, 1);
    }
    let at_ms = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    db.execute(
        "INSERT INTO swarm_metric_samples(session_id,run_id,revision,at_ms,queued,dispatching,running,joining,uncertain,completed,failed,cancelled) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![run.session_id,run.id,i64::try_from(run.revision)?,at_ms,
            i64::try_from(counts.queued)?,i64::try_from(counts.dispatching)?,
            i64::try_from(counts.running)?,i64::try_from(counts.joining)?,
            i64::try_from(counts.uncertain)?,i64::try_from(counts.completed)?,
            i64::try_from(counts.failed)?,i64::try_from(counts.cancelled)?],
    )?;
    Ok(())
}

/// `run_id` narrows a session query to one run; `None` combines all runs.
pub fn session_metrics(
    db: &HostDatabase,
    session_id: &str,
    run_id: Option<&str>,
    after: u64,
    limit: u32,
) -> Result<Option<Metrics>> {
    ensure!((1..=256).contains(&limit), "invalid Swarm metric page size");
    ensure!(
        run_id.is_none_or(beale_contracts::swarm::identifier),
        "invalid Swarm run identity"
    );
    let run_id = run_id.unwrap_or("");
    db.with_connection(|db| {
            let run_count: i64 = db.query_row(
                "SELECT count(*) FROM swarm_runs WHERE session_id=?1 AND (?2='' OR id=?2)",
                params![session_id,run_id], |r| r.get(0),
            )?;
            if !run_id.is_empty() && run_count == 0 {
                return Ok(None);
            }
            let mut current = StatusCounts::default();
            let mut statement = db.prepare(
                "SELECT json_extract(a.value,'$.status'),count(*) FROM swarm_runs r,json_each(r.document,'$.agents') a WHERE r.session_id=?1 AND (?2='' OR r.id=?2) GROUP BY json_extract(a.value,'$.status')",
            )?;
            let rows = statement.query_map(params![session_id,run_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?)))?
                .collect::<beale_storage::rusqlite::Result<Vec<_>>>()?;
            for (status, count) in rows {
                let status: AgentStatus = serde_json::from_value(serde_json::Value::String(status))?;
                current.add(status, u64::try_from(count)?);
            }
            let missing_history: i64 = db.query_row(
                "SELECT count(*) FROM swarm_runs r WHERE r.session_id=?1 AND (?2='' OR r.id=?2) AND NOT EXISTS(SELECT 1 FROM swarm_metric_samples s WHERE s.run_id=r.id AND s.revision=0)",
                params![session_id,run_id], |r| r.get(0),
            )?;
            let sampled_peak_running: i64 = db.query_row(
                "SELECT coalesce(max(running),0) FROM swarm_metric_samples WHERE session_id=?1 AND (?2='' OR run_id=?2)",
                params![session_id,run_id], |r| r.get(0),
            )?;
            let mut statement = db.prepare(
                "SELECT id,run_id,revision,at_ms,queued,dispatching,running,joining,uncertain,completed,failed,cancelled FROM swarm_metric_samples WHERE session_id=?1 AND (?2='' OR run_id=?2) AND id>?3 ORDER BY id LIMIT ?4",
            )?;
            let rows = statement.query_map(params![session_id,run_id,i64::try_from(after)?,i64::from(limit)+1], |r| {
                Ok((r.get::<_, i64>(0)?,r.get::<_, String>(1)?,r.get::<_, i64>(2)?,r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,r.get::<_, i64>(5)?,r.get::<_, i64>(6)?,r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,r.get::<_, i64>(9)?,r.get::<_, i64>(10)?,r.get::<_, i64>(11)?))
            })?.collect::<beale_storage::rusqlite::Result<Vec<_>>>()?;
            let has_more = rows.len() > limit as usize;
            let samples = rows.into_iter().take(limit as usize).map(|r| {
                Ok(Sample {
                    id: u64::try_from(r.0)?, run_id: r.1, revision: u64::try_from(r.2)?, at_ms: u64::try_from(r.3)?,
                    counts: StatusCounts {
                        queued: u64::try_from(r.4)?, dispatching: u64::try_from(r.5)?, running: u64::try_from(r.6)?,
                        joining: u64::try_from(r.7)?, uncertain: u64::try_from(r.8)?, completed: u64::try_from(r.9)?,
                        failed: u64::try_from(r.10)?, cancelled: u64::try_from(r.11)?,
                    },
                })
            }).collect::<Result<Vec<_>>>()?;
            Ok(Some(Metrics {
                run_count: u64::try_from(run_count)?, current, next_id: samples.last().map_or(after, |item| item.id),
                samples, has_more, history_complete: missing_history == 0,
                sampled_peak_running: u64::try_from(sampled_peak_running)?,
            }))
        })
}
