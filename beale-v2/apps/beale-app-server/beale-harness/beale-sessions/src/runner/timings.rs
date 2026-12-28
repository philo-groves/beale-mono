//! Phase observations never approve work or change operation receipts.
use super::*;
use beale_contracts::timing::{Phase, Timings};
use beale_storage::rusqlite::{Connection, OptionalExtension, params};

pub(super) fn migrate(db: &HostDatabase) -> anyhow::Result<()> {
    db.migrate_schema("runner-timings", &["CREATE TABLE runner_operation_timings(assignment_id TEXT NOT NULL,operation_id TEXT NOT NULL,epoch INTEGER NOT NULL,document TEXT NOT NULL,PRIMARY KEY(assignment_id,operation_id));"])?;
    Ok(())
}
pub(crate) fn transition(
    db: &Connection,
    assignment: &str,
    operation: &str,
    epoch: u64,
    phase: Option<Phase>,
    time: u64,
) -> anyhow::Result<()> {
    let prior:Option<(i64,String)>=db.query_row("SELECT epoch,document FROM runner_operation_timings WHERE assignment_id=?1 AND operation_id=?2",params![assignment,operation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let mut value = prior
        .as_ref()
        .map(|(_, s)| serde_json::from_str::<Timings>(s))
        .transpose()?
        .unwrap_or_default();
    if prior
        .as_ref()
        .is_some_and(|(e, _)| u64::try_from(*e).is_ok_and(|e| e > epoch))
    {
        return Ok(());
    }
    if prior
        .as_ref()
        .is_some_and(|(e, _)| u64::try_from(*e).ok() != Some(epoch))
    {
        let end = value.observed_through_ms.unwrap_or(time);
        let active = value.current_phase.is_some();
        finish(&mut value, end);
        value.interrupted |= active;
    }
    let time = time.max(value.observed_through_ms.unwrap_or(0));
    if value.current_phase != phase {
        finish(&mut value, time);
        value.current_phase = phase;
        value.phase_started_at_ms = phase.map(|_| time);
    }
    value.observed_through_ms = Some(time);
    db.execute("INSERT INTO runner_operation_timings VALUES(?1,?2,?3,?4) ON CONFLICT(assignment_id,operation_id) DO UPDATE SET epoch=excluded.epoch,document=excluded.document",params![assignment,operation,i64::try_from(epoch)?,serde_json::to_string(&value)?])?;
    Ok(())
}
fn finish(value: &mut Timings, time: u64) {
    if let (Some(phase), Some(start)) = (value.current_phase, value.phase_started_at_ms) {
        let total = value.elapsed_ms.entry(phase).or_default();
        *total = total.saturating_add(time.saturating_sub(start));
    }
    value.current_phase = None;
    value.phase_started_at_ms = None;
}
pub(crate) fn interrupt_on(db: &Connection, assignment: Option<&str>) -> anyhow::Result<()> {
    let mut q=db.prepare("SELECT assignment_id,operation_id,document FROM runner_operation_timings WHERE (?1 IS NULL OR assignment_id=?1) AND json_extract(document,'$.current_phase') IS NOT NULL")?;
    let rows = q
        .query_map([assignment], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (a, o, s) in rows {
        let mut v: Timings = serde_json::from_str(&s)?;
        let end = v.observed_through_ms.unwrap_or(0);
        finish(&mut v, end);
        v.interrupted = true;
        db.execute("UPDATE runner_operation_timings SET document=?3 WHERE assignment_id=?1 AND operation_id=?2",params![a,o,serde_json::to_string(&v)?])?;
    }
    Ok(())
}
#[cfg(any(feature = "swarm", test))]
pub(crate) fn read_on(
    db: &Connection,
    assignment: &str,
    operation: Option<&str>,
    epoch: u64,
    time: u64,
    live: bool,
) -> anyhow::Result<Option<Timings>> {
    let mut q=db.prepare("SELECT epoch,document FROM runner_operation_timings WHERE assignment_id=?1 AND (?2 IS NULL OR operation_id=?2) ORDER BY rowid")?;
    let rows = q
        .query_map(params![assignment, operation], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut total = Timings::default();
    for (e, s) in rows {
        let mut v: Timings = serde_json::from_str(&s)?;
        let current = live && u64::try_from(e).ok() == Some(epoch);
        let phase = v.current_phase;
        let start = v.phase_started_at_ms;
        let end = if current && phase.is_some() {
            time.max(v.observed_through_ms.unwrap_or(0))
        } else {
            v.observed_through_ms.unwrap_or(0)
        };
        finish(&mut v, end);
        for (p, n) in v.elapsed_ms {
            let t = total.elapsed_ms.entry(p).or_default();
            *t = t.saturating_add(n);
        }
        total.interrupted |= v.interrupted || (!current && phase.is_some());
        total.observed_through_ms = Some(total.observed_through_ms.unwrap_or(0).max(end));
        if current && phase.is_some() {
            total.current_phase = phase;
            total.phase_started_at_ms = start;
        }
    }
    Ok(Some(total))
}
pub(crate) fn close_on(
    db: &Connection,
    assignment: &str,
    only: Option<Phase>,
    time: u64,
) -> anyhow::Result<()> {
    let mut q=db.prepare("SELECT operation_id,epoch,document FROM runner_operation_timings WHERE assignment_id=?1 AND json_extract(document,'$.current_phase') IS NOT NULL")?;
    let rows = q
        .query_map([assignment], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (o, e, s) in rows {
        let v: Timings = serde_json::from_str(&s)?;
        if only.is_none() || v.current_phase == only {
            transition(db, assignment, &o, u64::try_from(e)?, None, time)?;
        }
    }
    Ok(())
}
impl Journal {
    pub(crate) fn timing_owner(
        db: &HostDatabase,
        workspace: &str,
        session: &str,
        agent: &str,
        operation: &str,
    ) -> anyhow::Result<Option<Assignment>> {
        db.with_connection(|db| {
            let available: bool = db.query_row("SELECT count(*)=3 FROM sqlite_master WHERE type='table' AND name IN ('runner_assignments','runner_operations','runner_operation_timings')",[],|r|r.get(0))?;
            if !available { return Ok(None); }
            let saved:Option<String>=db.query_row("SELECT a.document FROM runner_assignments a JOIN runner_operations o ON o.assignment_id=a.id WHERE o.id=?1 AND a.completed=0 AND o.kind='call_tool' AND o.state IN ('running','reviewing','waiting_user') AND json_extract(a.document,'$.workspace_id')=?2 AND json_extract(a.document,'$.session_id')=?3 AND json_extract(a.document,'$.agent_id')=?4 LIMIT 1",params![operation,workspace,session,agent],|r|r.get(0)).optional()?;
            Ok(saved.as_deref().map(serde_json::from_str).transpose()?)
        })
    }
    pub(crate) fn timing_phase(
        db: &HostDatabase,
        assignment: &Assignment,
        operation: &str,
        phase: Option<Phase>,
    ) -> anyhow::Result<()> {
        db.with_connection(|db| {
            let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1 AND completed=0 AND json_extract(document,'$.lease.epoch')=?2 AND json_extract(document,'$.lease_expires_at_ms')>?3) AND EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND id=?4 AND state IN ('running','reviewing','waiting_user','executing'))",params![assignment.lease.assignment_id,i64::try_from(assignment.lease.epoch)?,i64::try_from(now())?,operation],|r|r.get(0))?;
            if exists {transition(db,&assignment.lease.assignment_id,operation,assignment.lease.epoch,phase,now())?;}
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
