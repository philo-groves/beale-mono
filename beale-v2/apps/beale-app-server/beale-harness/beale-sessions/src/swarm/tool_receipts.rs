//! Inspect existing receipts without re-running work or altering review state.
use super::*;
use beale_contracts::{
    swarm::tool_receipts::{self, Field, Receipt},
    tool_error::ToolError,
};
use beale_storage::rusqlite::params;

impl Service {
    pub(crate) fn read_tool_receipts(
        &self,
        caller: &Assignment,
        request: tool_receipts::Request,
        redactor: &beale_tools::Redactor,
    ) -> Result<tool_receipts::Response> {
        ensure!(
            request.valid(),
            ToolError::invalid(
                "Invalid receipt selection or byte range. List with agent_id; read with operation_id and field. Use the returned cursor or next_offset."
            )
        );
        self.validate_active_assignment(caller)?;
        let (run_id, agent_id) = self.store.owner(&caller.lease.assignment_id)?;
        let selected = self.store.view(&run_id, &agent_id, &request.agent_id)?;
        let target = selected
            .iter()
            .find(|agent| agent.id == request.agent_id)
            .context("receipt agent is outside lineage")?;
        self.db.with_connection(|db| {
            let identity: Option<String> = db.query_row("SELECT document FROM runner_assignments WHERE id=?1", [&target.assignment_id], |r| r.get(0)).optional()?;
            if let Some(identity) = identity {
                let saved: Assignment = serde_json::from_str(&identity)?;
                ensure!(saved.agent_id == target.id && saved.workspace_id == caller.workspace_id && saved.session_id == caller.session_id, "receipt assignment ownership mismatch");
            } else {
                return Err(ToolError::missing("Agent has no committed assignment receipts yet.").into());
            }
            if let Some(operation) = &request.operation_id {
                let saved: Option<(String, String, i64)> = db.query_row(
                    "SELECT request,response,finished_at_ms FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND kind='call_tool' AND state='committed' AND json_extract(response,'$.kind')='tool_result' ORDER BY attempt DESC LIMIT 1",
                    params![target.assignment_id, operation], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
                let Some((action, response, finished)) = saved else { return Err(ToolError::missing("No committed tool receipt with that operation_id exists for the selected agent. List its receipts first; pending actions are not completed results.").into()); };
                let Request::CallTool(action) = serde_json::from_str(&action)? else { anyhow::bail!("invalid committed tool action"); };
                let Response::ToolResult(result) = serde_json::from_str(&response)? else { anyhow::bail!("invalid committed tool result"); };
                let source = match request.field { Field::Arguments => action.payload.call.arguments, Field::Output => result.model_output };
                // Redact before slicing: page boundaries must never split a
                // credential and defeat exact-value redaction.
                let text = redactor.redact(&source);
                let (page, next) = beale_tools::page(&text, request.offset, request.limit)
                    .map_err(|_| ToolError::invalid("Invalid byte offset or range; follow next_offset and avoid splitting UTF-8 characters."))?;
                Ok(tool_receipts::Response::Read { agent_id: target.id.clone(),
                    receipt: Receipt { timings:crate::runner::timings::read_on(db,&target.assignment_id,Some(operation),caller.lease.epoch,crate::runner::now(),false)?, operation_id: operation.clone(), tool: action.payload.call.name, is_error: result.is_error, review_unavailable: result.review_unavailable, finished_at_ms: timestamp(finished)? },
                    field: request.field, text: page, offset: request.offset,
                    next_offset: (next < text.len()).then_some(next), total_bytes: text.len() })
            } else {
                let before = match &request.before_operation_id {
                    Some(operation) => db.query_row("SELECT rowid FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND kind='call_tool' AND state='committed'", params![target.assignment_id,operation], |r| r.get::<_,i64>(0)).optional()?.ok_or_else(|| ToolError::invalid("Receipt cursor is unavailable for this agent; restart its list without before_operation_id."))?,
                    None => i64::MAX,
                };
                let mut statement = db.prepare("SELECT id,json_extract(request,'$.payload.payload.call.name'),json_extract(response,'$.payload.is_error'),json_extract(response,'$.payload.review_unavailable'),finished_at_ms FROM runner_operations WHERE assignment_id=?1 AND rowid<?2 AND kind='call_tool' AND state='committed' AND json_extract(response,'$.kind')='tool_result' ORDER BY rowid DESC LIMIT 6")?;
                let rows = statement.query_map(params![target.assignment_id,before], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?,r.get::<_,i64>(4)?)))?.collect::<std::result::Result<Vec<_>,_>>()?;
                let more = rows.len() > 5;
                let receipts = rows.into_iter().take(5).map(|(operation_id,tool,is_error,review_unavailable,finished)| Ok(Receipt { timings:crate::runner::timings::read_on(db,&target.assignment_id,Some(&operation_id),caller.lease.epoch,crate::runner::now(),false)?, operation_id, tool, is_error, review_unavailable, finished_at_ms: timestamp(finished)? })).collect::<Result<Vec<_>>>()?;
                let next = more.then(|| receipts.last().map(|receipt| receipt.operation_id.clone())).flatten();
                Ok(tool_receipts::Response::List { agent_id: target.id.clone(), receipts, next_before_operation_id: next })
            }
        })
    }
}
fn timestamp(value: i64) -> Result<Option<u64>> {
    Ok((value > 0).then(|| u64::try_from(value)).transpose()?)
}
