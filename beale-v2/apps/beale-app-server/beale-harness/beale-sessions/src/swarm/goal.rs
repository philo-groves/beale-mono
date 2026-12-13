//! Continue the lead inside its existing swarm; never replay a completed tool.
use super::*;
use beale_contracts::v1::{GoalStatus, SubmitSessionTurnRequest};
use beale_storage::rusqlite::{Connection, params};
use prost::Message;

const NOTICE: &str = "The Goal Mode objective remains active. Your answer was retained as a progress update. Continue as the lead of this same swarm: inspect current results and steering, review evidence, and direct the existing orchestrator. Existing researchers continue independently; do not drain, replace, or duplicate them for a routine report. Record a fresh goal_status before your next answer. Use achieved only for verified completion, waiting_on_external_state for a concrete external blocker, or continue for useful next work. Explicit stop, final wrap-up, and time limits take precedence.";

pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema(
        "swarm-goal-recovery",
        &["CREATE TABLE swarm_goal_recoveries (
        assignment_id TEXT NOT NULL, revision INTEGER NOT NULL, boundary_rowid INTEGER NOT NULL,
        epoch INTEGER NOT NULL, prior_assignment TEXT NOT NULL,
        PRIMARY KEY(assignment_id, revision));"],
    )
}

/// Count intermediate lead answers, including recovered answers from older hosts.
/// Their receipts survive context compaction and process restarts.
pub(crate) fn boundaries(db: &Connection, assignment: &str) -> Result<(u64, i64)> {
    let (count, boundary): (i64, i64) = db.query_row(
        "SELECT count(*),coalesce(max(boundary),0) FROM (
          SELECT rowid AS boundary FROM runner_operations WHERE assignment_id=?1
            AND kind='infer' AND state='committed'
            AND json_extract(response,'$.payload.continue_after_answer') IS NOT NULL
          UNION ALL SELECT boundary_rowid FROM swarm_goal_recoveries WHERE assignment_id=?1)",
        [assignment],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((u64::try_from(count)?, boundary))
}

fn signal(db: &Connection, assignment: &str, after: i64) -> Result<Option<beale_goals::Signal>> {
    let mut query = db.prepare(
        "SELECT request,response FROM runner_operations
        WHERE assignment_id=?1 AND rowid>?2 AND kind='call_tool' AND state='committed'
          AND json_extract(request,'$.payload.payload.call.name')='goal_status'
        ORDER BY rowid DESC",
    )?;
    for row in query.query_map(params![assignment, after], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (request, response) = row?;
        if let (Request::CallTool(call), Response::ToolResult(result)) = (
            serde_json::from_str(&request)?,
            serde_json::from_str(&response)?,
        ) && !result.is_error
            && !result.review_unavailable
        {
            return Ok(Some(beale_goals::parse_signal(&serde_json::from_str::<
                Value,
            >(
                &call.payload.call.arguments,
            )?)?));
        }
    }
    Ok(None)
}

fn eligible(db: &Connection, run: &Run, assignment: &Assignment, now: u64) -> Result<bool> {
    let root = run.agent(&run.root_agent_id).context("missing root")?;
    if run.flow != FlowId::orchestrated()
        || assignment.role != "main"
        || assignment.agent_id != root.id
        || assignment.lease.assignment_id != root.assignment_id
        || assignment.session_id != run.session_id
        || assignment.workspace_id != run.workspace_id
        || root.cancel_requested
        || root.status.terminal()
        || !assignment
            .features
            .iter()
            .any(|f| f.id == beale_goals::FEATURE_ID && !f.guidance.is_empty())
        || !run
            .agents
            .iter()
            .any(|a| a.id != root.id && !a.status.terminal())
    {
        return Ok(false);
    }
    let job = run.id.split('.').next().context("missing turn identity")?;
    let request: Option<(Vec<u8>, bool)> = db.query_row(
        "SELECT current,automatic FROM session_recovery WHERE id=?1 AND session_key=?2 AND stopped=0 AND done=0",
        params![job, run.session_id], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?;
    let Some((request, automatic)) = request else {
        return Ok(false);
    };
    let request = SubmitSessionTurnRequest::decode(request.as_slice())?;
    let stopped: bool = db.query_row(
        "SELECT
        EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND archived_at_ms IS NOT NULL) OR
        EXISTS(SELECT 1 FROM session_time_limits WHERE session_id=?1 AND soft_ms<=?2) OR
        EXISTS(SELECT 1 FROM runner_controls WHERE assignment_id=?3 AND command=?4)",
        params![
            run.session_id,
            i64::try_from(now)?,
            root.assignment_id,
            serde_json::to_string(&Control::Stop)?
        ],
        |row| row.get(0),
    )?;
    if stopped {
        return Ok(false);
    }
    let saved = db
        .query_row(
            "SELECT status,turns_used,active_ms,max_turns,max_duration_minutes
        FROM session_goals WHERE session_id=?1",
            [&run.session_id],
            |row| {
                Ok((
                    row.get::<_, i32>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()?;
    let (turns, active, limits) = match saved {
        Some((status, turns, active, max_turns, max_duration_minutes))
            if status == GoalStatus::Active as i32
                // A user turn resumes a paused/waiting goal in memory before
                // its new status is committed. Its active feature binding is
                // already captured in this assignment.
                || (!automatic && matches!(GoalStatus::try_from(status),
                    Ok(GoalStatus::Paused | GoalStatus::Waiting))) =>
        {
            (
                u64::try_from(turns)?,
                u64::try_from(active)?,
                beale_goals::Limits {
                    max_turns: u64::try_from(max_turns)?,
                    max_duration_minutes: u64::try_from(max_duration_minutes)?,
                },
            )
        }
        None if request.goal_mode => (
            0,
            0,
            beale_goals::Limits {
                max_turns: request.goal_max_turns,
                max_duration_minutes: request.goal_max_duration_minutes,
            },
        ),
        _ => return Ok(false),
    };
    let (continued, boundary) = boundaries(db, &root.assignment_id)?;
    if matches!(
        signal(db, &root.assignment_id, boundary)?,
        Some(beale_goals::Signal::Achieved | beale_goals::Signal::Waiting(_))
    ) {
        return Ok(false);
    }
    let started: Option<i64> = db.query_row(
        "SELECT min(started_at_ms) FROM runner_operations
        WHERE assignment_id=?1 AND started_at_ms>0",
        [&root.assignment_id],
        |row| row.get(0),
    )?;
    Ok(!limits.reached(
        turns.saturating_add(continued).saturating_add(1),
        active.saturating_add(
            now.saturating_sub(started.map(u64::try_from).transpose()?.unwrap_or(now)),
        ),
    ))
}

pub(super) fn continuation(service: &Service, assignment: &Assignment) -> Result<Option<String>> {
    let run: Option<String> = service.db.with_connection(|db| {
        Ok(db
            .query_row(
                "SELECT run_id FROM swarm_members WHERE assignment_id=?1",
                [&assignment.lease.assignment_id],
                |row| row.get(0),
            )
            .optional()?)
    })?;
    let Some(run) = run else { return Ok(None) };
    let run = service.store.get(&run)?;
    service.db.with_connection(|db| {
        Ok(eligible(db, &run, assignment, crate::runner::now())?.then(|| NOTICE.into()))
    })
}

/// Host maintenance entry point. The existing scheduler resumes only the lead.
/// This can also run beside an older host without restarting its researchers.
pub fn recover_joining_lead(db: &HostDatabase, run_id: &str) -> Result<bool> {
    migrate(db)?;
    let store = Store::open(db.clone(), Registry::default())?;
    recover_with_store(db, &store, run_id)
}

pub(super) fn recover_with_store(db: &HostDatabase, store: &Store, run_id: &str) -> Result<bool> {
    let run = store.get(run_id)?;
    if !crate::features::applies(db, beale_swarm::FEATURE_ID, &run.workspace_id)? {
        return Ok(false);
    }
    store.recover_joining_root(run_id, |connection, run, root| {
        let (encoded, completed): (String, bool) = connection.query_row(
            "SELECT document,completed FROM runner_assignments WHERE id=?1", [&root.assignment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut assignment: Assignment = serde_json::from_str(&encoded)?;
        if assignment.runner_id != crate::runner::HOST_RUNNER { return Ok(false) }
        // A pre-upgrade scheduler may have read the old completion just before
        // recovery committed. Clear only that stale lineage observation; never
        // reopen the now-running checkpoint or increment its epoch twice.
        if !completed {
            let recovered: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM swarm_goal_recoveries
                WHERE assignment_id=?1 AND epoch=?2)", params![root.assignment_id, i64::try_from(assignment.lease.epoch)?],
                |row| row.get(0))?;
            return Ok(recovered && !matches!(assignment.checkpoint.state.phase, Phase::Done { .. }));
        }
        if !matches!(assignment.checkpoint.state.phase, Phase::Done { ending: Ending::Answer, .. })
            || !eligible(connection, run, &assignment, crate::runner::now())?
        { return Ok(false) }
        let unresolved: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations
            WHERE assignment_id=?1 AND state!='committed')", [&root.assignment_id], |row| row.get(0))?;
        if unresolved { return Ok(false) }
        let boundary: i64 = connection.query_row("SELECT coalesce(max(rowid),0) FROM runner_operations
            WHERE assignment_id=?1", [&root.assignment_id], |row| row.get(0))?;
        assignment.lease.epoch = assignment.lease.epoch.checked_add(1).context("lease epoch overflow")?;
        assignment.lease_expires_at_ms = crate::runner::now().saturating_add(300_000);
        let revision = assignment.checkpoint.revision;
        assignment.checkpoint.revision = revision.checked_add(1).context("checkpoint revision overflow")?;
        assignment.checkpoint.state.input.push(json!({"role":"user","content":NOTICE}));
        assignment.checkpoint.state.phase = Phase::Infer { operation_id: uuid::Uuid::new_v4().to_string() };
        connection.execute("INSERT INTO swarm_goal_recoveries(assignment_id,revision,boundary_rowid,epoch,prior_assignment)
            VALUES(?1,?2,?3,?4,?5)", params![root.assignment_id, i64::try_from(revision)?, boundary, i64::try_from(assignment.lease.epoch)?, encoded])?;
        connection.execute("UPDATE runner_assignments SET document=?2,completed=0 WHERE id=?1",
            params![root.assignment_id, serde_json::to_string(&assignment)?])?;
        Ok(true)
    })
}
