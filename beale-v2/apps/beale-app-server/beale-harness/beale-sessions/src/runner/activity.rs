//! Read-only projections of canonical operation receipts. Quiet workers are not
//! presumed stalled; lease expiry/recovery explicitly invalidates live waits.
use super::*;
use beale_contracts::swarm::{
    Agent, AgentStatus,
    worker_activity::{Activity, Phase, ProviderWait, ReviewWait},
};
use beale_storage::rusqlite::{OptionalExtension, params};

struct ActiveOperation {
    id: String,
    kind: String,
    state: String,
    epoch: i64,
    tool: Option<String>,
    review_stage: Option<String>,
    inference_retryable: Option<bool>,
    finished_at_ms: i64,
    transfer_pending: bool,
}

impl Journal {
    pub(crate) fn worker_activity(
        &self,
        workspace: &str,
        session: &str,
        agent: &Agent,
        time: u64,
    ) -> anyhow::Result<Activity> {
        self.db.with_connection(|db| {
            let lifecycle = match agent.status {
                AgentStatus::Queued => Some(Phase::Queued),
                AgentStatus::Dispatching => Some(Phase::Dispatching),
                AgentStatus::Joining => Some(Phase::WaitingChildren),
                AgentStatus::Uncertain => Some(Phase::Recovering),
                AgentStatus::Completed => Some(Phase::Completed),
                AgentStatus::Failed => Some(Phase::Failed),
                AgentStatus::Cancelled => Some(Phase::Cancelled),
                _ => None,
            };
            let mut activity = Activity {
                phase:lifecycle.unwrap_or(Phase::Unknown),
                stale: agent.status == AgentStatus::Uncertain,
                ..Activity::default()
            };
            let saved: Option<(String, bool)> = db.query_row(
                "SELECT document,completed FROM runner_assignments WHERE id=?1",
                [&agent.assignment_id], |row| Ok((row.get(0)?,row.get(1)?)),
            ).optional()?;
            let Some((document, completed)) = saved else {
                activity.stale = lifecycle.is_none() || agent.status == AgentStatus::Uncertain;
                return Ok(activity);
            };
            let assignment: Assignment = serde_json::from_str(&document)?;
            // Never expose another assignment's history through a mismatched
            // workspace/session/agent binding, even if its ID was reused.
            ensure_code(assignment.workspace_id == workspace && assignment.session_id == session && assignment.agent_id == agent.id, ErrorCode::OperationConflict)?;
            let (progress, inference, inference_completed): (i64,i64,i64) = db.query_row(
                "SELECT coalesce(max(max(started_at_ms,updated_at_ms)),0),
                        coalesce(max(CASE WHEN kind='infer' THEN started_at_ms END),0),
                        coalesce(max(CASE WHEN kind='infer' THEN finished_at_ms END),0)
                 FROM runner_operations WHERE assignment_id=?1",
                [&agent.assignment_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
            )?;
            let reported:i64 = db.query_row("SELECT coalesce(max(recorded_at_ms),0) FROM runner_progress WHERE assignment_id=?1", [&agent.assignment_id], |row| row.get(0))?;
            activity.last_progress_at_ms = nonzero(u64::try_from(progress.max(reported))?);
            activity.last_inference_at_ms = nonzero(u64::try_from(inference)?);
            activity.last_inference_completed_at_ms = nonzero(u64::try_from(inference_completed)?);
            activity.wait_timings = super::timings::read_on(db,&agent.assignment_id,None,assignment.lease.epoch,time,
                !completed && assignment.lease_expires_at_ms>time && !agent.status.terminal() && agent.status!=AgentStatus::Uncertain)?;
            if lifecycle.is_some() { return Ok(activity); }
            if completed || matches!(assignment.checkpoint.state.phase, beale_contracts::agent_state::Phase::Done { .. }) {
                activity.phase = Phase::Finalizing;
                return Ok(activity);
            }
            if assignment.lease_expires_at_ms <= time {
                activity.phase = Phase::Recovering;
                activity.stale = true;
                return Ok(activity);
            }
            let operation = db.query_row(
                "SELECT kind,state,epoch,
                    CASE WHEN request<>'' THEN json_extract(request,'$.payload.payload.call.name') END,
                    review_stage,json_extract(response,'$.payload.retryable'),finished_at_ms,id,
                    coalesce(json_extract(response,'$.kind')='artifact_transfer',0)
                 FROM runner_operations WHERE assignment_id=?1 AND kind IN ('infer','call_tool') ORDER BY rowid DESC LIMIT 1",
                [&agent.assignment_id], |row| Ok(ActiveOperation {
                    kind:row.get(0)?,state:row.get(1)?,epoch:row.get(2)?,tool:row.get(3)?,review_stage:row.get(4)?,inference_retryable:row.get(5)?,finished_at_ms:row.get(6)?,id:row.get(7)?,transfer_pending:row.get(8)?,
                }),
            ).optional()?;
            let Some(operation) = operation else {
                activity.phase = Phase::Ready;
                return Ok(activity);
            };
            activity.active_operation_id = Some(operation.id.clone());
            if (operation.state != "committed" || operation.inference_retryable == Some(true)) && operation.epoch != i64::try_from(assignment.lease.epoch)? {
                activity.phase = Phase::Recovering;
                activity.stale = true;
                return Ok(activity);
            }
            if matches!(operation.state.as_str(), "indeterminate" | "user_retry") {
                activity.phase = Phase::Recovering;
                activity.stale = true;
                return Ok(activity);
            }
            if operation.kind == "infer" {
                if operation.state == "running" {
                    activity.phase = Phase::Inference;
                    activity.provider_wait = Some(ProviderWait::Request);
                } else if operation.state == "committed" && operation.inference_retryable == Some(true) {
                    if operation.finished_at_ms == 0 {
                        activity.phase = Phase::Recovering;
                        activity.stale = true;
                        return Ok(activity);
                    }
                    activity.phase = Phase::ProviderBackoff;
                    if let beale_contracts::agent_state::Phase::Infer {operation_id}=&assignment.checkpoint.state.phase { activity.active_operation_id=Some(operation_id.clone()); }
                    activity.provider_wait = Some(ProviderWait::RetryBackoff);
                } else {
                    activity.phase = Phase::Ready;
                    activity.active_operation_id=None;
                }
                return Ok(activity);
            }
            if operation.state == "committed" && !operation.transfer_pending {
                activity.phase = Phase::Ready;
                activity.active_operation_id=None;
                return Ok(activity);
            }
            activity.active_tool = operation.tool.filter(|name| assignment.tools.iter().any(|tool| tool.name == *name) && name.len() <= 128 && !name.chars().any(char::is_control));
            // Review questions intentionally retain the receipt's reviewing
            // state for safe recovery. Inspect the authoritative question queue
            // without changing execution/authorization state for telemetry.
            if matches!(operation.state.as_str(), "reviewing" | "waiting_user") {
                let questions_exist:bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='session_questions' AND type='table')", [], |row| row.get(0))?;
                if questions_exist {
                    let question = db.query_row("SELECT delegated_at_ms,created_ms FROM session_questions WHERE workspace_id=?1 AND session_id=?2 AND assignment_id=?3 AND operation_id=?4 AND cancelled=0 AND answer IS NULL ORDER BY created_ms DESC LIMIT 1",
                        params![workspace,session,agent.assignment_id,operation.id], |row| Ok((row.get::<_,Option<i64>>(0)?,row.get::<_,i64>(1)?))).optional()?;
                    if let Some((delegated, created)) = question {
                        activity.last_progress_at_ms = nonzero(activity.last_progress_at_ms.unwrap_or(0).max(u64::try_from(created.max(delegated.unwrap_or(0)))?));
                        activity.phase = if delegated.is_some() { Phase::Review } else { Phase::WaitingUser };
                        activity.review_wait = if delegated.is_some() { Some(ReviewWait::Guardian) } else if activity.active_tool.as_deref() != Some(beale_contracts::questions::TOOL) { Some(ReviewWait::Operator) } else { None };
                        return Ok(activity);
                    }
                }
            }
            match operation.state.as_str() {
                "reviewing" => {
                    activity.phase = Phase::Review;
                    activity.review_wait = Some(match operation.review_stage.as_deref() {
                        Some("auto_review") => ReviewWait::AutoReview,
                        Some("guardian") => ReviewWait::Guardian,
                        _ => ReviewWait::Pending,
                    });
                }
                "waiting_user" => {
                    activity.phase = Phase::WaitingUser;
                    if activity.active_tool.as_deref() != Some(beale_contracts::questions::TOOL) {
                        activity.review_wait = Some(ReviewWait::Operator);
                    }
                }
                "running" | "executing" => activity.phase = Phase::ToolExecution,
                "committed" if operation.transfer_pending => activity.phase = Phase::ToolExecution,
                _ => { activity.phase = Phase::Unknown; activity.active_tool = None; }
            }
            Ok(activity)
        })
    }

    /// Review telemetry cannot approve work or change receipt state. Late
    /// observers from replaced leases cannot overwrite the current operation.
    pub(crate) fn review_stage(
        db: &HostDatabase,
        assignment: &Assignment,
        operation: &str,
        stage: beale_contracts::v1::ReviewStage,
    ) -> anyhow::Result<()> {
        let stage = match stage {
            beale_contracts::v1::ReviewStage::AutoReview => Some("auto_review"),
            beale_contracts::v1::ReviewStage::Guardian => Some("guardian"),
            beale_contracts::v1::ReviewStage::Unspecified => None,
        };
        db.with_connection(|db| {
            db.execute("UPDATE runner_operations SET review_stage=?3,updated_at_ms=?4
                WHERE assignment_id=?1 AND id=?2 AND kind='call_tool' AND state='reviewing' AND epoch=?5
                AND EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1 AND completed=0 AND json_extract(document,'$.lease.epoch')=?5 AND json_extract(document,'$.lease_expires_at_ms')>?4)",
                params![assignment.lease.assignment_id,operation,stage,i64::try_from(now())?,i64::try_from(assignment.lease.epoch)?])?;
            Ok(())
        })
    }
}

fn nonzero(value: u64) -> Option<u64> {
    (value > 0).then_some(value)
}
