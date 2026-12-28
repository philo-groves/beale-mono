//! Durable independent scheduled jobs and web event listeners.
use super::{
    AutomationClaim, AutomationOptions, AutomationRunRow, HostDatabase, automation_schedule,
};
use anyhow::{Context, Result, ensure};
use beale_contracts::compute::{Selection, SwarmConfiguration};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug)]
pub struct Definition {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub kind: String,
    pub schedule: String,
    pub listener_spec: String,
    pub listener_value: String,
    pub listener_matched: bool,
    pub provider: i32,
    pub method: i32,
    pub model: String,
    pub prompt: String,
    pub time_limit_minutes: i64,
    pub next_run_at_ms: i64,
    pub last_run_at_ms: i64,
    pub canceled: bool,
    pub last_error: String,
}

/// Observation persisted by one listener poll, including an observation failure.
pub struct ListenerObservation<'a> {
    pub value: &'a str,
    pub matched: bool,
    pub error: &'a str,
}

struct ScheduledDefinition {
    job_id: String,
    workspace_id: String,
    title: String,
    schedule: String,
    provider: i32,
    method: i32,
    model: String,
    prompt: String,
    time_limit_minutes: i64,
}

struct ListenerState {
    was_matched: bool,
    previous_value: String,
    workspace_id: String,
    provider: i32,
    method: i32,
    model: String,
    prompt: String,
    title: String,
    time_limit_minutes: i64,
}

impl HostDatabase {
    pub fn create_automation_definition(&self, definition: &Definition) -> Result<()> {
        ensure!(
            definition.kind == "schedule" || definition.kind == "event",
            "invalid automation kind"
        );
        ensure!(
            !definition.prompt.trim().is_empty() && definition.prompt.len() <= 32_768,
            "invalid automation prompt"
        );
        ensure!(
            !definition.model.is_empty() && definition.model.len() <= 200,
            "invalid automation model"
        );
        ensure!(
            !definition.title.is_empty() && definition.title.len() <= 512,
            "invalid automation title"
        );
        ensure!(
            definition.time_limit_minutes >= 0
                && definition.time_limit_minutes
                    <= beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES as i64,
            "invalid automation time limit"
        );
        if definition.kind == "schedule" {
            automation_schedule::next(&definition.schedule, definition.next_run_at_ms - 60_000)?;
        } else {
            ensure!(
                !definition.listener_spec.is_empty() && definition.listener_spec.len() <= 8_192,
                "invalid listener spec"
            );
        }
        self.with_connection(|db| {
            db.execute("INSERT INTO automation_definitions
                (id,workspace_id,title,kind,schedule,listener_spec,listener_value,listener_matched,
                 provider,method,model,prompt,time_limit_minutes,next_run_at_ms,last_run_at_ms,canceled,last_error)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![definition.id, definition.workspace_id, definition.title, definition.kind,
                    definition.schedule, definition.listener_spec, definition.listener_value,
                    definition.listener_matched, definition.provider, definition.method,
                    definition.model, definition.prompt, definition.time_limit_minutes,
                    definition.next_run_at_ms, definition.last_run_at_ms, definition.canceled,
                    definition.last_error])?;
            Ok(())
        })
    }

    pub fn automation_definitions(&self) -> Result<Vec<Definition>> {
        self.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id,workspace_id,title,kind,schedule,listener_spec,
                listener_value,listener_matched,provider,method,model,prompt,time_limit_minutes,
                next_run_at_ms,last_run_at_ms,canceled,last_error
                FROM automation_definitions ORDER BY canceled,next_run_at_ms,title LIMIT 2048",
            )?;
            let rows = query.query_map([], |row| {
                Ok(Definition {
                    id: row.get(0)?,
                    workspace_id: row.get(1)?,
                    title: row.get(2)?,
                    kind: row.get(3)?,
                    schedule: row.get(4)?,
                    listener_spec: row.get(5)?,
                    listener_value: row.get(6)?,
                    listener_matched: row.get(7)?,
                    provider: row.get(8)?,
                    method: row.get(9)?,
                    model: row.get(10)?,
                    prompt: row.get(11)?,
                    time_limit_minutes: row.get(12)?,
                    next_run_at_ms: row.get(13)?,
                    last_run_at_ms: row.get(14)?,
                    canceled: row.get(15)?,
                    last_error: row.get(16)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Into::into)
        })
    }

    pub fn automation_definition_runs(&self) -> Result<Vec<AutomationRunRow>> {
        self.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id,job_id,session_id,title,started_at_ms,
                completed_at_ms,status,error FROM automation_definition_runs
                ORDER BY status=1 DESC,started_at_ms DESC LIMIT 1024",
            )?;
            let rows = query.query_map([], |row| {
                Ok(AutomationRunRow {
                    id: row.get(0)?,
                    job_id: row.get(1)?,
                    session_id: row.get(2)?,
                    title: row.get(3)?,
                    started_at_ms: row.get(4)?,
                    completed_at_ms: row.get(5)?,
                    status: row.get(6)?,
                    error: row.get(7)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Into::into)
        })
    }

    pub fn cancel_automation_definition(&self, id: &str, series: bool, now: i64) -> Result<bool> {
        self.with_connection(|db| {
            let current: Option<(String, String)> = db
                .query_row(
                    "SELECT kind,schedule FROM automation_definitions WHERE id=?1 AND canceled=0",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((kind, schedule)) = current else {
                return Ok(false);
            };
            if series || (kind == "schedule" && schedule.starts_with("at:")) {
                db.execute(
                    "UPDATE automation_definitions SET canceled=1 WHERE id=?1",
                    [id],
                )?;
            } else if kind == "schedule" {
                let next = automation_schedule::next(
                    &schedule,
                    now.max(db.query_row(
                        "SELECT next_run_at_ms FROM automation_definitions WHERE id=?1",
                        [id],
                        |row| row.get(0),
                    )?),
                )?;
                db.execute(
                    "UPDATE automation_definitions SET next_run_at_ms=?2 WHERE id=?1",
                    params![id, next],
                )?;
            } else {
                db.execute(
                    "UPDATE automation_definitions SET next_run_at_ms=?2 WHERE id=?1",
                    params![id, now.saturating_add(60_000)],
                )?;
            }
            Ok(true)
        })
    }

    pub fn claim_due_definition(&self, now: i64) -> Result<Option<AutomationClaim>> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let due: Option<ScheduledDefinition> = tx.query_row(
                "SELECT id,workspace_id,title,schedule,provider,method,model,prompt,time_limit_minutes
                 FROM automation_definitions d WHERE kind='schedule' AND canceled=0 AND next_run_at_ms<=?1
                 AND NOT EXISTS (SELECT 1 FROM automation_definition_runs r WHERE r.job_id=d.id AND r.status=1)
                 ORDER BY next_run_at_ms LIMIT 1", [now],
                |r| Ok(ScheduledDefinition { job_id:r.get(0)?,workspace_id:r.get(1)?,title:r.get(2)?,schedule:r.get(3)?,provider:r.get(4)?,method:r.get(5)?,model:r.get(6)?,prompt:r.get(7)?,time_limit_minutes:r.get(8)? })
            ).optional()?;
            let Some(ScheduledDefinition { job_id,workspace_id,title,schedule,provider,method,model,prompt,time_limit_minutes }) = due else { return Ok(None) };
            let one_time = schedule.starts_with("at:");
            let next = if one_time { i64::MAX } else { automation_schedule::next(&schedule,now)? };
            let run_id = uuid::Uuid::new_v4().to_string();
            tx.execute("UPDATE automation_definitions SET next_run_at_ms=?2 WHERE id=?1",
                params![job_id,next])?;
            tx.execute("INSERT INTO automation_definition_runs
                (id,job_id,title,started_at_ms,status,lease_expires_at_ms) VALUES (?1,?2,?3,?4,1,?5)",
                params![run_id,job_id,title,now,now.checked_add(30_000).context("lease overflow")?])?;
            tx.commit()?;
            Ok(Some(AutomationClaim { compute: Selection { swarm_configuration: Some(SwarmConfiguration::None), ..Selection::default() },
                run_id,job_id,workspace_id,provider,method,model,prompt,time_limit_minutes:u64::try_from(time_limit_minutes)?,
                independent:true,options:AutomationOptions::default() }))
        })
    }

    pub fn due_event_listeners(&self, now: i64) -> Result<Vec<Definition>> {
        self.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id,workspace_id,title,kind,schedule,listener_spec,
                listener_value,listener_matched,provider,method,model,prompt,time_limit_minutes,
                next_run_at_ms,last_run_at_ms,canceled,last_error FROM automation_definitions
                WHERE kind='event' AND canceled=0 AND next_run_at_ms<=?1
                ORDER BY next_run_at_ms LIMIT 32",
            )?;
            let rows = query.query_map([now], |row| {
                Ok(Definition {
                    id: row.get(0)?,
                    workspace_id: row.get(1)?,
                    title: row.get(2)?,
                    kind: row.get(3)?,
                    schedule: row.get(4)?,
                    listener_spec: row.get(5)?,
                    listener_value: row.get(6)?,
                    listener_matched: row.get(7)?,
                    provider: row.get(8)?,
                    method: row.get(9)?,
                    model: row.get(10)?,
                    prompt: row.get(11)?,
                    time_limit_minutes: row.get(12)?,
                    next_run_at_ms: row.get(13)?,
                    last_run_at_ms: row.get(14)?,
                    canceled: row.get(15)?,
                    last_error: row.get(16)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Into::into)
        })
    }

    /// Advances the next poll and atomically starts a run only on a new matched edge.
    pub fn record_listener_poll(
        &self,
        id: &str,
        old_due: i64,
        next: i64,
        observation: ListenerObservation<'_>,
        now: i64,
    ) -> Result<Option<AutomationClaim>> {
        let ListenerObservation {
            value,
            matched,
            error,
        } = observation;
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let previous: Option<ListenerState> = tx.query_row(
                "SELECT listener_matched,listener_value,workspace_id,provider,method,model,prompt,title,time_limit_minutes
                 FROM automation_definitions WHERE id=?1 AND kind='event' AND canceled=0 AND next_run_at_ms=?2",
                params![id,old_due], |r| Ok(ListenerState { was_matched:r.get(0)?,previous_value:r.get(1)?,workspace_id:r.get(2)?,provider:r.get(3)?,method:r.get(4)?,model:r.get(5)?,prompt:r.get(6)?,title:r.get(7)?,time_limit_minutes:r.get(8)? })
            ).optional()?;
            let Some(ListenerState { was_matched,previous_value,workspace_id,provider,method,model,prompt,title,time_limit_minutes })=previous else {return Ok(None)};
            let active: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM automation_definition_runs WHERE job_id=?1 AND status=1)",
                [id], |r| r.get(0))?;
            let new_edge = error.is_empty() && matched && (!was_matched || value != previous_value);
            // Retain a matching edge while its previous agent is active.
            let hold_edge = new_edge && active;
            let effective_matched = if error.is_empty() && !hold_edge { matched } else { was_matched };
            let effective_value = if error.is_empty() && !hold_edge { value } else { &previous_value };
            tx.execute("UPDATE automation_definitions SET next_run_at_ms=?2,listener_value=?3,
                listener_matched=?4,last_error=?5 WHERE id=?1",
                params![id,next,effective_value,effective_matched,error])?;
            let trigger = new_edge && !active;
            if !trigger { tx.commit()?; return Ok(None) }
            let run_id=uuid::Uuid::new_v4().to_string();
            tx.execute("INSERT INTO automation_definition_runs
                (id,job_id,title,started_at_ms,status,lease_expires_at_ms) VALUES (?1,?2,?3,?4,1,?5)",
                params![run_id,id,title,now,now.checked_add(30_000).context("lease overflow")?])?;
            tx.commit()?;
            Ok(Some(AutomationClaim { compute: Selection { swarm_configuration: Some(SwarmConfiguration::None), ..Selection::default() },
                run_id,job_id:id.to_owned(),workspace_id,provider,method,model,prompt,
                time_limit_minutes:u64::try_from(time_limit_minutes)?,independent:true,options:AutomationOptions::default() }))
        })
    }

    pub fn finish_definition_run(
        &self,
        run_id: &str,
        session_id: Option<&str>,
        status: i32,
        error: &str,
        now: i64,
    ) -> Result<bool> {
        ensure!(
            matches!(status, 2..=4) && error.len() <= 512,
            "invalid automation outcome"
        );
        self.with_connection(|db| {
            let tx=db.transaction()?;
            let changed=tx.execute("UPDATE automation_definition_runs SET session_id=?2,
                completed_at_ms=?3,status=?4,error=?5,lease_expires_at_ms=0 WHERE id=?1 AND status=1",
                params![run_id,session_id,now,status,error])?;
            if changed==1 {
                tx.execute("UPDATE automation_definitions SET last_run_at_ms=?2,
                    canceled=CASE WHEN schedule LIKE 'at:%' THEN 1 ELSE canceled END WHERE id=
                    (SELECT job_id FROM automation_definition_runs WHERE id=?1)",params![run_id,now])?;
                if status != 2 && session_id.is_none() {
                    tx.execute("UPDATE automation_definitions SET listener_matched=0 WHERE kind='event'
                        AND id=(SELECT job_id FROM automation_definition_runs WHERE id=?1)",[run_id])?;
                }
            }
            tx.commit()?;
            Ok(changed==1)
        })
    }

    pub fn renew_definition_lease(&self, run_id: &str, now: i64) -> Result<bool> {
        self.with_connection(|db| {
            Ok(db.execute(
                "UPDATE automation_definition_runs SET lease_expires_at_ms=?2
            WHERE id=?1 AND status=1",
                params![run_id, now.checked_add(30_000).context("lease overflow")?],
            )? == 1)
        })
    }

    pub fn interrupt_definition_runs(&self, now: i64) -> Result<usize> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let changed = tx.execute("UPDATE automation_definition_runs SET status=4,
            completed_at_ms=?1,lease_expires_at_ms=0,error='The app-server stopped before this occurrence completed.'
            WHERE status=1 AND lease_expires_at_ms<=?1",[now])?;
            tx.execute("UPDATE automation_definitions SET canceled=1 WHERE schedule LIKE 'at:%'
                AND EXISTS (SELECT 1 FROM automation_definition_runs r WHERE r.job_id=automation_definitions.id AND r.status=4)",[])?;
            tx.execute("UPDATE automation_definitions SET listener_matched=0 WHERE kind='event'
                AND EXISTS (SELECT 1 FROM automation_definition_runs r WHERE r.job_id=automation_definitions.id
                    AND r.status=4 AND r.session_id IS NULL AND r.completed_at_ms=?1)",[now])?;
            tx.commit()?;
            Ok(changed)
        })
    }

    pub fn definition_canceled(&self, id: &str) -> Result<bool> {
        self.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT canceled FROM automation_definitions WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(true))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(kind: &str, now: i64) -> Definition {
        Definition {
            id: uuid::Uuid::new_v4().to_string(),
            workspace_id: "workspace-example".into(),
            title: "Example automation".into(),
            kind: kind.into(),
            schedule: if kind == "schedule" {
                "*/5 * * * *".into()
            } else {
                String::new()
            },
            listener_spec: if kind == "event" {
                "{\"url\":\"https://example.test/status\",\"pointer\":\"/state\",\"equals\":\"ready\",\"poll_seconds\":60}".into()
            } else {
                String::new()
            },
            listener_value: "pending".into(),
            listener_matched: false,
            provider: 1,
            method: 2,
            model: "model-example".into(),
            prompt: "Inspect the event".into(),
            time_limit_minutes: 15,
            next_run_at_ms: now,
            last_run_at_ms: 0,
            canceled: false,
            last_error: String::new(),
        }
    }

    #[test]
    fn scheduled_definition_claims_once_and_survives_reopen() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", uuid::Uuid::new_v4()));
        let now = 1_800_000_000_000;
        let db = HostDatabase::open(&root).unwrap();
        let job = definition(
            "schedule",
            automation_schedule::next("*/5 * * * *", now).unwrap(),
        );
        db.create_automation_definition(&job).unwrap();
        assert!(
            db.claim_due_definition(job.next_run_at_ms - 1)
                .unwrap()
                .is_none()
        );
        let claim = db
            .claim_due_definition(job.next_run_at_ms)
            .unwrap()
            .unwrap();
        assert!(claim.independent);
        assert_eq!(claim.time_limit_minutes, 15);
        assert_eq!(
            claim.compute.swarm_configuration,
            Some(SwarmConfiguration::None)
        );
        assert!(
            db.claim_due_definition(job.next_run_at_ms)
                .unwrap()
                .is_none()
        );
        assert_eq!(db.automation_definition_runs().unwrap().len(), 1);
        assert!(
            db.finish_definition_run(
                &claim.run_id,
                None,
                3,
                "Example failure",
                job.next_run_at_ms + 1
            )
            .unwrap()
        );
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        assert_eq!(reopened.automation_definitions().unwrap().len(), 1);
        assert_eq!(reopened.automation_definition_runs().unwrap()[0].status, 3);
        assert!(
            reopened
                .cancel_automation_definition(&job.id, true, now)
                .unwrap()
        );
        assert!(reopened.definition_canceled(&job.id).unwrap());
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn listener_fires_only_on_new_matching_edge() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", uuid::Uuid::new_v4()));
        let now = 1_800_000_000_000;
        let db = HostDatabase::open(&root).unwrap();
        let job = definition("event", now);
        db.create_automation_definition(&job).unwrap();
        assert!(
            db.record_listener_poll(
                &job.id,
                now,
                now + 60_000,
                ListenerObservation {
                    value: "pending",
                    matched: false,
                    error: ""
                },
                now,
            )
            .unwrap()
            .is_none()
        );
        let first = db
            .record_listener_poll(
                &job.id,
                now + 60_000,
                now + 120_000,
                ListenerObservation {
                    value: "ready",
                    matched: true,
                    error: "",
                },
                now + 60_000,
            )
            .unwrap()
            .unwrap();
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 120_000,
                now + 180_000,
                ListenerObservation {
                    value: "ready",
                    matched: true,
                    error: ""
                },
                now + 120_000,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 180_000,
                now + 240_000,
                ListenerObservation {
                    value: "",
                    matched: false,
                    error: "HTTP unavailable"
                },
                now + 180_000,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 240_000,
                now + 300_000,
                ListenerObservation {
                    value: "ready",
                    matched: true,
                    error: ""
                },
                now + 240_000,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 300_000,
                now + 360_000,
                ListenerObservation {
                    value: "pending",
                    matched: false,
                    error: ""
                },
                now + 300_000,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 360_000,
                now + 420_000,
                ListenerObservation {
                    value: "ready",
                    matched: true,
                    error: ""
                },
                now + 360_000,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            db.finish_definition_run(&first.run_id, None, 3, "Example unavailable", now + 420_000)
                .unwrap()
        );
        assert!(
            db.record_listener_poll(
                &job.id,
                now + 420_000,
                now + 480_000,
                ListenerObservation {
                    value: "ready",
                    matched: true,
                    error: ""
                },
                now + 420_000,
            )
            .unwrap()
            .is_some()
        );
        assert_eq!(db.automation_definition_runs().unwrap().len(), 2);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn one_time_job_stays_live_during_its_run_then_closes() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", uuid::Uuid::new_v4()));
        let now = 1_800_000_000_000;
        let at = now + 60_000;
        let mut job = definition("schedule", at);
        job.schedule = format!(
            "at:{}",
            chrono::DateTime::from_timestamp_millis(at)
                .unwrap()
                .to_rfc3339()
        );
        let db = HostDatabase::open(&root).unwrap();
        db.create_automation_definition(&job).unwrap();
        let claim = db.claim_due_definition(at).unwrap().unwrap();
        assert!(!db.definition_canceled(&job.id).unwrap());
        assert!(db.claim_due_definition(at + 1).unwrap().is_none());
        assert!(
            db.finish_definition_run(&claim.run_id, None, 2, "", at + 1)
                .unwrap()
        );
        assert!(db.definition_canceled(&job.id).unwrap());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
