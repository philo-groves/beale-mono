//! Bounded same-assignment evidence for review, never an authorization source.
use super::*;
use beale_storage::{ToolCallRow, rusqlite::OptionalExtension};

impl Journal {
    pub(crate) fn recent_review_calls(
        &self,
        assignment: &Assignment,
        redactor: &beale_tools::Redactor,
    ) -> anyhow::Result<Vec<ToolCallRow>> {
        self.db.with_connection(|db| {
            let saved: Option<String> = db.query_row("SELECT document FROM runner_assignments WHERE id=?1", [&assignment.lease.assignment_id], |r| r.get(0)).optional()?;
            let Some(saved) = saved else { return Ok(Vec::new()); };
            let saved: Assignment = serde_json::from_str(&saved)?;
            ensure_code(saved.workspace_id == assignment.workspace_id && saved.session_id == assignment.session_id && saved.agent_id == assignment.agent_id && saved.lease == assignment.lease, ErrorCode::StaleLease)?;
            let mut statement = db.prepare("SELECT id,rowid,request,response,finished_at_ms FROM runner_operations WHERE assignment_id=?1 AND kind='call_tool' AND state='committed' AND json_extract(response,'$.kind')='tool_result' AND json_extract(response,'$.payload.is_error')=0 AND json_extract(response,'$.payload.review_unavailable')=0 ORDER BY rowid DESC LIMIT 4")?;
            let rows = statement.query_map([&assignment.lease.assignment_id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?)))?.collect::<Result<Vec<_>,_>>()?;
            let mut history = Vec::new();
            for (id, ordinal, action, response, created_at_ms) in rows.into_iter().rev() {
                let Request::CallTool(action) = serde_json::from_str(&action)? else { continue; };
                let Response::ToolResult(result) = serde_json::from_str(&response)? else { continue; };
                history.push(ToolCallRow {
                    id, ordinal, turn_number: i64::try_from(assignment.turn_number)?, summary: action.payload.call.name.clone(), name: action.payload.call.name,
                    arguments: excerpt(&action.payload.call.arguments, redactor, 8192),
                    output: excerpt(&result.model_output, redactor, 16384),
                    is_error: false, agent_role: assignment.role.clone(), created_at_ms,
                });
            }
            Ok(history)
        })
    }
}
fn excerpt(text: &str, redactor: &beale_tools::Redactor, limit: usize) -> String {
    let safe = redactor.redact(text);
    if safe.len() <= limit {
        return safe.into_owned();
    }
    format!(
        "{}\n[Recent activity excerpt; remaining content omitted.]",
        &safe[..safe.floor_char_boundary(limit)]
    )
}
