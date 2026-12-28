//! Human reconciliation of interrupted host tools. Never retries an effect.
use super::*;
use anyhow::{Result, ensure};
use beale_contracts::{
    agent_state::Phase,
    questions::{Answer, Draft, Kind},
};
use beale_storage::rusqlite::{TransactionBehavior, params};

pub(super) async fn recover(state: &crate::SessionState, assignment: &Assignment) -> Result<()> {
    let pending = state.db.with_connection(|db| {
        let mut query = db.prepare("SELECT request FROM runner_operations WHERE assignment_id=?1 AND kind='call_tool' AND state='indeterminate' ORDER BY started_at_ms,id")?;
        Ok(query.query_map([&assignment.lease.assignment_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?)
    })?;
    let mut stopping = false;
    for encoded in pending {
        let Request::CallTool(operation) = serde_json::from_str(&encoded)? else {
            anyhow::bail!("interrupted operation is not a tool call");
        };
        let call = &operation.payload;
        if stopping {
            settle(&state.db, assignment, &operation, true, "")?;
            continue;
        }
        let owner = crate::questions::Owner {
            workspace: &assignment.workspace_id,
            session: &assignment.session_id,
            agent: &assignment.agent_id,
            role: &assignment.role,
            operation: &operation.context.operation_id,
            assignment: Some(assignment),
        };
        let action = format!("{}\n{}", call.call.name, call.call.arguments);
        let action = if action.chars().count() > 3500 {
            format!(
                "{}\n[Preview truncated; inspect the full action in this agent's activity.]",
                action.chars().take(3500).collect::<String>()
            )
        } else {
            action
        };
        let (question, answer) = crate::questions::wait_answer(state, &owner, crate::questions::Request {
            draft: Draft {
                question: "This agent's tool was interrupted before its result was recorded. Inspect the action's effects before continuing. Continue records an unknown outcome without replaying it; Other adds your observations and continues. Only this agent waits.".into(),
                options: vec!["Continue with the outcome recorded as unknown".into(), "Stop this agent".into()],
            },
            kind: Kind::Question,
            action,
            fingerprint: encoded.clone(),
        }).await?;
        ensure!(
            answer.valid(&question.draft),
            "Interrupted effects require an operator acknowledgement; Guardian advice is not an operator answer."
        );
        let stop = matches!(answer, Answer::Option { index: 1 });
        stopping = stop;
        let note = match answer {
            Answer::Other { text } | Answer::Delegated { text } => {
                crate::tool_runtime::host_redactor(state)
                    .redact(&text)
                    .into_owned()
            }
            _ => String::new(),
        };
        settle(&state.db, assignment, &operation, stop, &note)?;
    }
    Ok(())
}

fn settle(
    db: &HostDatabase,
    expected: &Assignment,
    operation: &Operation<beale_contracts::agent_state::PendingCall>,
    stop: bool,
    note: &str,
) -> Result<()> {
    db.with_connection(|db| {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (current, _, completed) = super::journal::saved_assignment(&tx, &expected.lease.assignment_id)?;
        ensure!(!completed && current.runner_id == HOST_RUNNER && current.lease == expected.lease, "Recovery assignment changed.");
        let Phase::Tools { calls, .. } = &current.checkpoint.state.phase else {
            anyhow::bail!("Recovery tool phase changed.");
        };
        ensure!(calls.contains(&operation.payload), "Recovery call changed.");
        let output = format!("Outcome unknown: the host was interrupted before recording this tool's result. The user acknowledged this interruption. This is not evidence of success or failure. Do not repeat the action without inspecting its effects.\nUser observations: {note}");
        let response = Response::ToolResult(ToolResult {
            model_output: output,
            is_error: true,
            review_unavailable: false,
            committed_operations: vec![operation.context.operation_id.clone()],
        });
        let updated = tx.execute("UPDATE runner_operations SET state='committed',response=?3 WHERE assignment_id=?1 AND id=?2 AND kind='call_tool' AND state='indeterminate'", params![current.lease.assignment_id, operation.context.operation_id, serde_json::to_string(&response)?])?;
        ensure!(updated == 1, "Recovery outcome changed.");
        if stop {
            tx.execute("INSERT INTO runner_controls(assignment_id,epoch,command) VALUES(?1,?2,?3) ON CONFLICT(assignment_id) DO UPDATE SET epoch=excluded.epoch,command=excluded.command", params![current.lease.assignment_id, i64::try_from(current.lease.epoch)?, serde_json::to_string(&Control::Stop)?])?;
        }
        tx.commit()?;
        Ok(())
    })
}
