use super::*;
use std::fmt;

#[derive(Debug)]
pub(crate) struct SleepStateError(pub(crate) &'static str);
impl fmt::Display for SleepStateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SleepStateError {}

impl Service {
    pub(crate) fn validate_sleep(&self, assignment: &Assignment) -> Result<()> {
        self.validate_active_assignment(assignment)
    }

    fn sleep_control(&self, assignment: &Assignment) -> Result<Control> {
        Ok(self
            .journal
            .controls(&assignment.runner_id)?
            .into_iter()
            .find(|(lease, _)| lease == &assignment.lease)
            .map_or(Control::Continue, |(_, control)| control))
    }

    pub(super) fn validate_active_assignment(&self, assignment: &Assignment) -> Result<()> {
        self.active_sleep_control(assignment).map(|_| ())
    }

    fn active_sleep_control(&self, assignment: &Assignment) -> Result<Control> {
        let (id, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&id)?;
        let member = run
            .agent(&agent)
            .ok_or(SleepStateError("Swarm agent is unavailable."))?;
        let current = self
            .journal
            .observation(&assignment.lease.assignment_id, crate::runner::now())?
            .ok_or(SleepStateError("Swarm assignment is unavailable."))?;
        let control = self.sleep_control(assignment)?;
        match control {
            Control::Stop => return Err(SleepStateError("Swarm assignment was stopped.").into()),
            Control::Reconfigure => {
                return Err(SleepStateError("Swarm assignment was reconfigured.").into());
            }
            Control::Continue | Control::Yield => {}
        }
        ensure!(
            run.workspace_id == assignment.workspace_id
                && run.session_id == assignment.session_id
                && agent == assignment.agent_id,
            SleepStateError("Swarm assignment ownership does not match.")
        );
        ensure!(
            !member.cancel_requested && !member.status.terminal(),
            SleepStateError("Swarm agent was stopped or has finished.")
        );
        ensure!(
            !current.completed,
            SleepStateError("Swarm assignment has completed.")
        );
        ensure!(
            current.assignment.lease == assignment.lease
                && current.assignment.config_revision == assignment.config_revision,
            SleepStateError("Swarm assignment changed; its saved lease or configuration is stale.")
        );
        ensure!(
            current.assignment.lease_expires_at_ms > crate::runner::now(),
            SleepStateError("Swarm assignment lease expired.")
        );
        ensure!(
            crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)?,
            SleepStateError("Swarm feature is disabled.")
        );
        ensure!(
            !self.db.session_archived(&run.session_id)?,
            SleepStateError("Swarm session was archived.")
        );
        Ok(control)
    }

    pub(crate) fn validate_sleep_commands(&self, assignment: &Assignment) -> Result<()> {
        ensure!(
            self.active_sleep_control(assignment)? == Control::Continue,
            SleepStateError("Swarm execution slot is yielding; sleep commands were not started.")
        );
        let (id, agent) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&id)?;
        let member = run.agent(&agent).context("Swarm agent unavailable")?;
        ensure!(
            agent == run.root_agent_id
                || (run.flow == FlowId::orchestrated()
                    && agent == stable_orchestrator_id(&run.session_id)
                    && member.role == "orchestrator"
                    && member.parent_id.as_deref() == Some(&run.root_agent_id)),
            "Delegated agents support plain Swarm waits only; polling and pending commands require the main agent or orchestrator"
        );
        Ok(())
    }

    pub(super) fn validated_sleep_yield_event(
        &self,
        assignment: &Assignment,
    ) -> Result<Option<Value>> {
        Ok((self.active_sleep_control(assignment)? == Control::Yield).then(|| json!({
            "event":"execution_yield_requested",
            "guidance":"The scheduler requested this execution slot. Finish the current checkpoint without starting polling or pending commands. Existing holds and unresolved effects remain in force."
        })))
    }
}
