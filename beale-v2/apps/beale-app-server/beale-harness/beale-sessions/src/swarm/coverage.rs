use super::*;
impl Service {
    pub(super) fn coverage_continuation(&self, assignment: &Assignment) -> Result<Option<String>> {
        let (id, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&id)?;
        if run.agent(&agent).is_none_or(|a| a.cancel_requested)
            || crate::time_limit::get(&self.db, &run.session_id)?
                .is_some_and(|l| l.soft(crate::time_limit::now_ms()))
        {
            return Ok(None);
        }
        let page = crate::coverage::page(&self.db, &run.session_id, 0)?;
        // The main agent joins the orchestrator through the existing lineage lifecycle.
        if assignment.role == "main" || page.remaining() == 0 {
            return Ok(None);
        }
        let owned:bool=self.db.with_connection(|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM session_coverage_items WHERE session_id=?1 AND assignment_id=?2 AND state='assigned')",beale_storage::rusqlite::params![run.session_id,assignment.lease.assignment_id],|r|r.get(0))?))?;
        if assignment.role == "orchestrator" || owned || page.pending > 0 {
            return Ok(Some(format!(
                "OAI 948 coverage remains: {} pending, {} assigned, {} audit targets, {} not selected, {} limited, {} failed. This answer is progress, not phase completion. {} Use swarm_coverage status for durable results. {}",
                page.pending,
                page.assigned,
                page.audit_targets,
                page.not_selected,
                page.limited,
                page.failed,
                if assignment.role == "orchestrator" {
                    "The host schedules scouts within the existing capacity. You may claim and explore a batch directly, including when capacity is one."
                } else {
                    "Complete your claimed items with swarm_coverage report, then claim another batch."
                },
                crate::coverage::GUIDANCE
            )));
        }
        Ok(None)
    }
    pub(super) fn schedule_coverage(&self, id: &str) -> Result<()> {
        let run = self.store.get(id)?;
        if !self.db.session_compute(&run.session_id)?.is_oai948() {
            return Ok(());
        }
        for agent in &run.agents {
            if agent.status.terminal() || agent.outcome.is_some() {
                crate::coverage::release(
                    &self.db,
                    &run.session_id,
                    &agent.assignment_id,
                    agent.status != AgentStatus::Cancelled && !agent.cancel_requested,
                )?;
            }
        }
        // Resume in a later turn only after the previous turn's assignments have settled.
        let previous:Vec<String>=self.db.with_connection(|db| {
            let mut q=db.prepare("SELECT DISTINCT c.assignment_id FROM session_coverage_items c JOIN runner_assignments a ON a.id=c.assignment_id WHERE c.session_id=?1 AND c.state='assigned' AND a.completed=1")?;
            Ok(q.query_map([&run.session_id],|r|r.get(0))?.collect::<Result<Vec<_>,_>>()?)
        })?;
        for assignment in previous {
            crate::coverage::release(&self.db, &run.session_id, &assignment, false)?;
        }
        if run
            .agent(&run.root_agent_id)
            .is_none_or(|a| a.cancel_requested || a.status.terminal())
            || crate::time_limit::get(&self.db, &run.session_id)?
                .is_some_and(|l| l.soft(crate::time_limit::now_ms()))
        {
            return Ok(());
        }
        let Some(coordinator) = run.agents.iter().find(|a| {
            a.role == "orchestrator"
                && a.status == AgentStatus::Running
                && a.outcome.is_none()
                && !a.cancel_requested
        }) else {
            return Ok(());
        };
        let page = crate::coverage::page(&self.db, &run.session_id, 0)?;
        if page.pending == 0 {
            return Ok(());
        }
        let limit = crate::swarm_limit::get(&self.db, &run.session_id)?;
        let limit = if limit == 0 { u32::MAX } else { limit };
        let active = run
            .agents
            .iter()
            .filter(|a| !a.status.terminal() && a.outcome.is_none())
            .count() as u32;
        // Bound both queued worker count and admission burst; allocation remains Classic's policy.
        let count = limit
            .saturating_sub(active)
            .min(2)
            .min(page.pending.div_ceil(8) as u32);
        for index in 0..count {
            self.store.delegate(id,&coordinator.id,&format!("coverage-{}-{index}",run.agents.len()),&swarm::Delegate {
                role:"scout".into(),task:format!("{} Start by calling swarm_coverage claim. Process only your claimed surfaces; continue claiming until no pending work remains.",crate::coverage::GUIDANCE),purpose:Purpose::Discovery,allow_subdelegation:false
            })?;
        }
        Ok(())
    }
}
