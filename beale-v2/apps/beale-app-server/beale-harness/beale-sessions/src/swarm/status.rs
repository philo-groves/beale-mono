use super::*;
use beale_contracts::{
    swarm::status::{self, TextField},
    tool_error::{ToolError, arguments},
};

impl Service {
    pub(crate) fn read_status(
        &self,
        assignment: &Assignment,
        value: Value,
        redactor: &beale_tools::Redactor,
    ) -> Result<Value> {
        self.validate_active_assignment(assignment)?;
        let (id, caller) = self.store.owner(&assignment.lease.assignment_id)?;
        self.status_page(&self.store.get(&id)?, &caller, arguments(value)?, redactor)
    }
    pub(super) fn status_page(
        &self,
        run: &Run,
        caller: &str,
        request: status::Request,
        redactor: &beale_tools::Redactor,
    ) -> Result<Value> {
        ensure!(
            request.valid(),
            ToolError::invalid(
                "Invalid status page. Use limit 1–25 and the returned agent cursor, or field with byte offset/page_bytes. Do not combine roster cursors and text pages."
            )
        );
        let target = if request.agent_id.is_empty() {
            caller
        } else {
            &request.agent_id
        };
        ensure!(
            run.agent(caller).is_some()
                && run.agent(target).is_some()
                && run.contains_descendant(caller, target),
            ToolError::rejected(
                "Status target is outside your lineage. Omit agent_id to inspect your own subtree. Parent and sibling status belongs to their coordinator; contact your parent through Session messaging."
            )
        );
        let observed_at_ms = crate::runner::now();
        let mut steering = self.store.steering(&run.id, caller)?;
        if let Some(field) = request.field {
            let member = run.agent(target).context("status member missing")?;
            let source = match field {
                TextField::Task => member.task.clone(),
                TextField::Answer => member
                    .outcome
                    .as_ref()
                    .map(|o| o.answer.clone())
                    .unwrap_or_default(),
                TextField::Steering => {
                    ensure!(
                        target == caller,
                        ToolError::rejected("Only your own steering is available here.")
                    );
                    serde_json::to_string(&steering)?
                }
            };
            let safe = redactor.redact(&source);
            let mut limit = request.page_bytes;
            loop {
                let (text, next) = beale_tools::page(&safe, request.offset, limit).map_err(|_|ToolError::invalid("Invalid text offset; follow next_offset without splitting UTF-8 characters."))?;
                let page = status::TextPage {
                    observed_at_ms,
                    run_revision: run.revision,
                    agent_id: target.into(),
                    field,
                    text,
                    offset: request.offset,
                    next_offset: (next < safe.len()).then_some(next),
                    total_bytes: safe.len(),
                };
                let encoded = serde_json::to_value(page)?;
                if serde_json::to_vec(&encoded)?.len() <= status::MAX_PAGE_BYTES {
                    return Ok(encoded);
                }
                ensure!(limit > 4, "status text envelope exceeds bound");
                limit /= 2;
            }
        }
        let view: Vec<_> = run
            .agents
            .iter()
            .filter(|a| run.contains_descendant(target, &a.id))
            .collect();
        let after = match request.after_agent_id.as_deref() {
            None => 0,
            Some(id) => {
                view.iter().position(|a| a.id == id).ok_or_else(|| {
                    ToolError::invalid(
                        "Status cursor is not in this subtree. Restart without after_agent_id.",
                    )
                })? + 1
            }
        };
        let matches =
            |a: &Agent| request.statuses.is_empty() || request.statuses.contains(&a.status);
        let mut counts = status::Counts::default();
        for agent in &view {
            counts.add(agent.status);
        }
        let matched_agents = view.iter().filter(|a| matches(a)).count();
        let remaining: Vec<_> = view
            .iter()
            .skip(after)
            .filter(|a| matches(a))
            .copied()
            .collect();
        let mut steering_truncated = steering.len() > 2;
        if steering.len() > 2 {
            steering.drain(..steering.len() - 2);
        }
        for note in &mut steering {
            note.from = redactor.redact(&note.from).into_owned();
            note.message = redactor.redact(&note.message).into_owned();
            steering_truncated |= shorten(&mut note.message, 192);
        }
        let mut page = status::Page {
            observed_at_ms, run_revision:run.revision, scope_agent_id:target.into(), total_agents:view.len(), matched_agents, counts, agents:vec![],
            next_after_agent_id:None, has_more:!remaining.is_empty(), truncated:!remaining.is_empty(), steering, steering_truncated,
            orchestrator_agent_id: if run.flow==FlowId::orchestrated() {run.agents.iter().find(|a|a.role=="orchestrator" && a.parent_id.as_deref()==Some(&run.root_agent_id)).map(|a|a.id.clone())} else {None},
            max_concurrent_agents:crate::swarm_limit::get(&self.db,&run.session_id)?, research_progress:self.research_progress(run)?,
            guidance:"Counts cover the selected subtree; statuses filters rows only. Follow next_after_agent_id with the same agent_id and statuses. Each page is live; refresh from the start to observe changes before the cursor. Task/answer previews may be shortened; read field=task or answer with byte pagination. Read field=steering for full own steering. Inspect review/provider waits before diagnosing a stall. Preserve recorded holds and scope; only the orchestrator admits workers in orchestrated runs.".into(),
        };
        for member in remaining.iter().take(request.limit) {
            let mut agent = (**member).clone();
            agent.role = redactor.redact(&agent.role).into_owned();
            agent.task = redactor.redact(&agent.task).into_owned();
            let mut details_truncated = shorten(&mut agent.task, 128);
            if let Some(outcome) = &mut agent.outcome {
                outcome.answer = redactor.redact(&outcome.answer).into_owned();
                details_truncated |= shorten(&mut outcome.answer, 160);
            }
            page.agents.push(swarm::worker_activity::StatusAgent {
                activity: self.journal.worker_activity(
                    &run.workspace_id,
                    &run.session_id,
                    &agent,
                    observed_at_ms,
                )?,
                agent,
                details_truncated,
                holds: self.store.hold_summary(run, &member.id)?,
            });
            page.next_after_agent_id = page.agents.last().map(|a| a.agent.id.clone());
            page.has_more = page.agents.len() < remaining.len();
            page.truncated = page.has_more;
            if serde_json::to_vec(&page)?.len() > status::MAX_PAGE_BYTES {
                page.agents.pop();
                page.has_more = true;
                page.truncated = true;
                page.next_after_agent_id = page.agents.last().map(|a| a.agent.id.clone());
                break;
            }
        }
        ensure!(
            remaining.is_empty() || !page.agents.is_empty(),
            "status row exceeds page bound"
        );
        if !page.has_more {
            page.next_after_agent_id = None;
        }
        let value = serde_json::to_value(page)?;
        ensure!(
            serde_json::to_vec(&value)?.len() <= status::MAX_PAGE_BYTES,
            "status page exceeds bound"
        );
        Ok(value)
    }
}
fn shorten(value: &mut String, bytes: usize) -> bool {
    if value.len() <= bytes {
        return false;
    }
    value.truncate(value.floor_char_boundary(bytes));
    value.push('…');
    true
}
