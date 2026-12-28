//! Bounded recovery of a coordinator's completed inference failure, never tools.
use super::*;
use beale_storage::rusqlite::params;

pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema(
        "swarm-coordinator-recovery",
        &["CREATE TABLE swarm_coordinator_events(
        run_id TEXT NOT NULL,assignment_id TEXT NOT NULL,epoch INTEGER NOT NULL,kind TEXT NOT NULL,
        at_ms INTEGER NOT NULL,notified INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(assignment_id,epoch,kind));"],
    )?;
    Ok(())
}

const NOTICE: &str = "[Beale harness: coordinator inference recovery]\nContinue the same coordination task from its saved state. Completed tool effects must not be repeated. Preserve the original operator instructions, branch ownership, review denials, holds and stopped/cancelled descendants. Check current status and canonical findings; do not infer authorization or restart stopped work from this recovery notice.";

impl Service {
    pub(super) fn cancellation_answer(
        &self,
        run: &Run,
        agent: &Agent,
        answer: String,
    ) -> Result<String> {
        if agent.parent_id.is_none() {
            return Ok(answer);
        }
        let actor:Option<String>=self.db.with_connection(|db|Ok(db.query_row(
            "SELECT actor_id FROM swarm_activity WHERE run_id=?1 AND target_id=?2 AND json_extract(kind,'$')='cancellation_requested' ORDER BY sequence DESC LIMIT 1",
            params![run.id,agent.id],|r|r.get(0)).optional()?))?;
        Ok(
            match actor.and_then(|id| run.agent(&id).map(|actor| actor.role.clone())) {
                Some(role) => format!(
                    "Stopped following a Swarm control request from agent {role}. Completed tool activity was saved."
                ),
                None => {
                    "Stopped following a Swarm control request. Completed tool activity was saved."
                        .into()
                }
            },
        )
    }
    pub(super) fn recover_coordinator(&self, id: &str) -> Result<bool> {
        let now = crate::runner::now();
        let run = self.store.get(id)?;
        if !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &run.workspace_id)? {
            return Ok(false);
        }
        self.store.recover_coordinator(id, |db,run,agent| {
            let installed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='session_recovery')",[],|r|r.get(0))?;
            if !installed { return Ok(false); }
            let open:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM session_recovery WHERE session_key=?1 AND done=0 AND stopped=0)", [&run.session_id], |r|r.get(0))?;
            let archived:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND archived_at_ms IS NOT NULL)",[&run.session_id],|r|r.get(0))?;
            let limits:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='session_time_limits')",[],|r|r.get(0))?;
            let stopped=archived || (limits && db.query_row("SELECT EXISTS(SELECT 1 FROM session_time_limits WHERE session_id=?1 AND soft_ms<=?2)",params![run.session_id,i64::try_from(now)?],|r|r.get::<_,bool>(0))?);
            if !open || stopped { return Ok(false); }
            // The lead's Done checkpoint can precede the scheduler's Joining
            // status. Never re-arm coordination in that completion window.
            let root = run.agent(&run.root_agent_id).context("missing root")?;
            let lead: Option<(String, bool)> = db.query_row("SELECT document,completed FROM runner_assignments WHERE id=?1", [&root.assignment_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((lead, finished)) = lead else { return Ok(false); };
            let lead: Assignment = serde_json::from_str(&lead)?;
            if finished || matches!(lead.checkpoint.state.phase, Phase::Done { .. }) { return Ok(false); }
            let saved:Option<(String,bool)>=db.query_row("SELECT document,completed FROM runner_assignments WHERE id=?1",[&agent.assignment_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let Some((encoded,completed))=saved else {return Ok(false)};
            let mut assignment:Assignment=serde_json::from_str(&encoded)?;
            if !completed || assignment.runner_id!=crate::runner::HOST_RUNNER
                || assignment.agent_id!=agent.id || assignment.session_id!=run.session_id || assignment.workspace_id!=run.workspace_id
                || !matches!(assignment.checkpoint.state.phase,Phase::Done{ending:Ending::Interrupted,..}) { return Ok(false); }
            let unresolved:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state!='committed')",[&agent.assignment_id],|r|r.get(0))?;
            let control:Option<String>=db.query_row("SELECT command FROM runner_controls WHERE assignment_id=?1 AND epoch=?2",params![agent.assignment_id,i64::try_from(assignment.lease.epoch)?],|r|r.get(0)).optional()?;
            if unresolved || control.as_deref().map(serde_json::from_str::<Control>).transpose()?==Some(Control::Stop) { return Ok(false); }
            let failures:i64=db.query_row("SELECT count(*) FROM swarm_coordinator_events WHERE assignment_id=?1 AND kind='recovered'",[&agent.assignment_id],|r|r.get(0))?;
            if failures>=3 { return Ok(false); }
            let last_infer:Option<String>=db.query_row("SELECT response FROM runner_operations WHERE assignment_id=?1 AND kind='infer' AND state='committed' ORDER BY rowid DESC LIMIT 1",[&agent.assignment_id],|r|r.get(0)).optional()?;
            let inference_failed=last_infer.as_deref().map(serde_json::from_str::<Response>).transpose()?.is_some_and(|response|matches!(response,Response::Inference(InferenceResult::Failed{..})));
            let bounded=beale_contracts::inference::bound_tool_outputs(&mut assignment.checkpoint.state.input);
            if !bounded && assignment.checkpoint.state.context_compactions<8 && !inference_failed { return Ok(false); }
            let prior_epoch=assignment.lease.epoch;
            assignment.lease.epoch=prior_epoch.checked_add(1).context("lease epoch overflow")?;
            assignment.lease_expires_at_ms=now.saturating_add(300_000);
            assignment.checkpoint.revision=assignment.checkpoint.revision.checked_add(1).context("checkpoint revision overflow")?;
            assignment.checkpoint.state.context_compactions=0;
            assignment.checkpoint.state.context_usage=None;
            assignment.checkpoint.state.provider_failures=0;
            assignment.checkpoint.state.input.push(json!({"role":"user","content":NOTICE}));
            assignment.checkpoint.state.phase=Phase::Infer{operation_id:uuid::Uuid::new_v4().to_string()};
            db.execute("UPDATE runner_assignments SET document=?2,completed=0 WHERE id=?1",params![agent.assignment_id,serde_json::to_string(&assignment)?])?;
            db.execute("INSERT INTO swarm_coordinator_events(run_id,assignment_id,epoch,kind,at_ms) VALUES(?1,?2,?3,'recovered',?4)",params![run.id,agent.assignment_id,i64::try_from(prior_epoch)?,i64::try_from(now)?])?;
            Ok(true)
        })
    }

    pub(crate) fn coordination_event(&self, assignment: &Assignment) -> Result<Option<Value>> {
        if let Some(event) = self.validated_sleep_yield_event(assignment)? {
            return Ok(Some(event));
        }
        if assignment.role != "main" {
            return Ok(None);
        }
        let (run_id, _) = self.store.owner(&assignment.lease.assignment_id)?;
        let run = self.store.get(&run_id)?;
        let Some(coordinator) = run.agents.iter().find(|agent| agent.role == "orchestrator") else {
            return Ok(None);
        };
        let failed_epoch = if coordinator.status == AgentStatus::Uncertain
            || (coordinator.status.terminal() && coordinator.status != AgentStatus::Completed)
        {
            self.journal
                .observation(&coordinator.assignment_id, crate::runner::now())?
                .map(|observed| observed.assignment.lease.epoch)
        } else {
            None
        };
        self.db.with_connection(|db| {
            let tx=db.transaction()?;
            if let Some(epoch)=failed_epoch {
                let kind = if coordinator.status == AgentStatus::Uncertain { "blocked" } else { "failed" };
                tx.execute("INSERT OR IGNORE INTO swarm_coordinator_events(run_id,assignment_id,epoch,kind,at_ms) VALUES(?1,?2,?3,?4,?5)",params![run_id,coordinator.assignment_id,i64::try_from(epoch)?,kind,i64::try_from(crate::runner::now())?])?;
            }
            let event:Option<(i64,String)>=tx.query_row("SELECT epoch,kind FROM swarm_coordinator_events WHERE run_id=?1 AND notified=0 ORDER BY at_ms LIMIT 1",[&run_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let Some((epoch,kind))=event else {return Ok(None)};
            tx.execute("UPDATE swarm_coordinator_events SET notified=1 WHERE assignment_id=?1 AND epoch=?2 AND kind=?3",params![coordinator.assignment_id,epoch,kind])?;
            tx.commit()?;
            Ok(Some(json!({"event":format!("coordinator_{kind}"),"agent_id":coordinator.id,"recovery_attempted":kind=="recovered","guidance":"Inspect current coordinator status and saved results. This lifecycle event does not clear review holds or authorize restarting cancelled branches."})))
        })
    }
}
