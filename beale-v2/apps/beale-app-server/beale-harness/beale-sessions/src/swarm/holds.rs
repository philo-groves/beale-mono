use super::*;
use beale_contracts::{swarm::holds, tool_error::ToolError};

use std::sync::atomic::{AtomicU64, Ordering};
pub(crate) struct HoldCursor {
    sequence: AtomicU64,
    generation: AtomicU64,
}

impl Service {
    pub(crate) fn hold_cursor(&self, assignment: &Assignment) -> Result<HoldCursor> {
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        let (run, _) = self.store.owner(&assignment.lease.assignment_id)?;
        Ok(HoldCursor {
            sequence: AtomicU64::new(self.store.hold_event_cursor(&run)?),
            generation: AtomicU64::new(self.hold_generation.load(Ordering::Acquire)),
        })
    }
    pub(crate) fn hold_wake(
        &self,
        assignment: &Assignment,
        cursor: &HoldCursor,
    ) -> Result<Option<Value>> {
        let generation = self.hold_generation.load(Ordering::Acquire);
        if cursor.generation.load(Ordering::Relaxed) == generation {
            return Ok(None);
        }
        self.validate_active_assignment(assignment)?;
        let (id, caller) = self.store.owner(&assignment.lease.assignment_id)?;
        let events = self
            .store
            .hold_events_after(&id, cursor.sequence.load(Ordering::Relaxed))?;
        if events.is_empty() {
            cursor.generation.store(generation, Ordering::Relaxed);
            return Ok(None);
        }
        let caught_up = events.len() < 32;
        let run = self.store.get(&id)?;
        for event in events {
            cursor.sequence.store(event.sequence, Ordering::Relaxed);
            if event.kind != "acknowledged"
                && (run.contains_descendant(&caller, &event.target_agent_id)
                    || run.contains_descendant(&event.target_agent_id, &caller))
            {
                return Ok(Some(
                    json!({"event":"hold_changed","hold_id":event.hold_id,"revision":event.revision,"owner_agent_id":event.owner_agent_id,"change":event.kind}),
                ));
            }
        }
        if caught_up {
            cursor.generation.store(generation, Ordering::Relaxed);
        }
        Ok(None)
    }

    pub(crate) fn check_hold_action(
        &self,
        assignment: &Assignment,
        name: &str,
        args: &Value,
    ) -> Result<()> {
        let owner = self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT run_id,agent_id FROM swarm_members WHERE assignment_id=?1",
                    [&assignment.lease.assignment_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?)
        })?;
        let Some((id, caller)) = owner else {
            return Ok(());
        };
        let run = self.store.get(&id)?;
        ensure!(
            run.workspace_id == assignment.workspace_id
                && run.session_id == assignment.session_id
                && caller == assignment.agent_id,
            "hold assignment ownership mismatch"
        );
        if matches!(
            name,
            beale_swarm::STATUS
                | beale_swarm::BOARD_POST
                | beale_swarm::BOARD_READ
                | beale_swarm::CANCEL
                | beale_swarm::STEER
                | holds::TOOL
                | swarm::tool_receipts::TOOL
                | beale_contracts::questions::TOOL
        ) {
            return Ok(());
        }
        if name == swarm::sleep::TOOL
            && serde_json::from_value::<swarm::sleep::Request>(args.clone())
                .is_ok_and(|r| r.is_plain())
        {
            return Ok(());
        }
        let summary = self.store.hold_summary(&run, &caller)?;
        ensure!(
            summary.count == 0,
            ToolError::rejected(format!(
                "Coordination hold active: {}. Read swarm_hold for the recorded owner and current revision; acknowledgement is not release. No new execution occurred for this call. Release does not approve denied operations or reconcile unknown effects.",
                serde_json::to_string(&summary)?
            ))
        );
        Ok(())
    }

    pub(crate) fn hold_context(&self, assignment: &Assignment) -> Result<Option<String>> {
        let (id, caller) = self.store.owner(&assignment.lease.assignment_id)?;
        let summary = self.store.hold_summary(&self.store.get(&id)?, &caller)?;
        let encoded = serde_json::to_string(&summary)?;
        Ok((summary.count > 0).then(|| format!("Active coordination holds: {}. Use swarm_hold read to inspect ownership/reason and acknowledge receipt; coordinate with the recorded owner. Plain swarm_sleep remains available. Do not substitute another tool or delegate around the hold. Only an explicit recorded release ends this coordination pause; original user restrictions, review denials, stops and unknown effects remain in force.", encoded)))
    }

    pub(super) fn hold_action(
        &self,
        assignment: &Assignment,
        operation: &str,
        request: holds::Request,
    ) -> Result<Value> {
        self.validate_active_assignment(assignment)?;
        if let holds::Request::Create {
            source: Some(source),
            ..
        } = &request
        {
            // Reference an actual committed receipt, not a claimed result.
            self.read_tool_receipts(
                assignment,
                swarm::tool_receipts::Request {
                    agent_id: source.agent_id.clone(),
                    operation_id: Some(source.operation_id.clone()),
                    field: swarm::tool_receipts::Field::Output,
                    offset: 0,
                    limit: 4,
                    before_operation_id: None,
                },
                &beale_tools::Redactor::default(),
            )?;
        }
        let (run, caller) = self.store.owner(&assignment.lease.assignment_id)?;
        let changes = matches!(
            request,
            holds::Request::Create { .. }
                | holds::Request::Acknowledge { .. }
                | holds::Request::Release { .. }
                | holds::Request::Transfer { .. }
        );
        let response =
            self.store
                .hold_tool(&run, &caller, operation, request, crate::runner::now())?;
        if changes {
            self.hold_generation.fetch_add(1, Ordering::Release);
        }
        Ok(response)
    }
}
