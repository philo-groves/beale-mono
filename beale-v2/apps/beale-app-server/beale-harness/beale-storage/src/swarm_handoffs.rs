//! Canonical handoff custody and lifecycle, in the same transaction as inbox delivery.
use super::*;
use beale_contracts::{swarm_local::HandoffAction, tool_error::ToolError};

fn owner(h: &WorkflowHandoff) -> &str {
    h.assignment_context
        .as_deref()
        .unwrap_or(&h.request.parent_id)
}

/// Retired IDs kept for the custody correction prepended to each claim. The
/// oldest are dropped first, so the correction cannot grow without bound.
const MAX_RETIRED_HANDOFFS: usize = 64;
/// Blocked handoff IDs named in one parent notice.
const MAX_NOTICE_HANDOFFS: usize = 64;

/// Applies an executor outcome to every non-terminal handoff `agent` owns.
/// Returns the IDs this call newly blocked so the caller can name them to the
/// owner's parent. Canceled items lose their executable delivery and receive
/// a custody correction.
pub(super) fn lifecycle(
    state: &mut ScanState,
    local: &mut LocalState,
    agent: &str,
    status: HandoffStatus,
) -> Result<Vec<String>> {
    let mut changed = vec![];
    for h in &mut state.handoffs {
        // An explicit model block is already Blocked and must never become
        // retryable merely because its executor later finishes or fails.
        if owner(h) == agent
            && h.status != status
            && handoff_transition(h.status, status, h.assignment_context.is_some())
        {
            h.status = status;
            h.revision = next(h.revision)?;
            changed.push(h.request.id.clone());
        }
    }
    let control = local
        .controls
        .iter_mut()
        .find(|c| c.agent_id == agent)
        .context("missing control")?;
    for id in &changed {
        control.recoverable_handoffs.retain(|item| item != id);
        if status == HandoffStatus::Blocked {
            control.recoverable_handoffs.push(id.clone());
        }
    }
    for id in &changed {
        match status {
            HandoffStatus::Blocked => drop_inputs(local, agent, id),
            HandoffStatus::Canceled => retire(local, agent, id)?,
            _ => (),
        }
    }
    Ok(if status == HandoffStatus::Blocked {
        changed
    } else {
        vec![]
    })
}

/// Names handoffs an executor outcome blocked to the owner's parent, so the
/// parent can retry them (`swarm_message_subagent`), re-route or cancel them.
pub(super) fn notify_blocked(
    state: &mut ScanState,
    local: &mut LocalState,
    operation: &str,
    agent: &str,
    blocked: &[String],
) -> Result<()> {
    let Some(parent) = state.agent(agent)?.summary.parent_id.clone() else {
        return Ok(());
    };
    if blocked.is_empty() {
        return Ok(());
    }
    let listed = &blocked[..blocked.len().min(MAX_NOTICE_HANDOFFS)];
    let more = blocked.len() - listed.len();
    let mut message = format!(
        "Child {agent} left handoffs blocked; they are retained. Message the child with swarm_message_subagent to retry them, forward them to another direct child, or cancel them. Blocked handoffs: {}",
        serde_json::to_string(listed)?
    );
    if more > 0 {
        message.push_str(&format!(" and {more} more"));
    }
    enqueue_lifecycle(
        state,
        local,
        &format!("{operation}-blocked-handoffs"),
        agent,
        &parent,
        &message,
    )
}

/// Only an explicit parent/operator message retries executor-blocked work.
/// Claiming unrelated inbox work is not a retry decision. Routed work becomes
/// Assigned again; work that was blocked before routing returns to Pending.
pub(super) fn retry(state: &mut ScanState, local: &mut LocalState, agent: &str) -> Result<()> {
    let control = local
        .controls
        .iter_mut()
        .find(|c| c.agent_id == agent)
        .context("missing control")?;
    let ids = std::mem::take(&mut control.recoverable_handoffs);
    for id in ids {
        if let Some(h) = state.handoffs.iter_mut().find(|h| h.request.id == id)
            && owner(h) == agent
            && h.status == HandoffStatus::Blocked
        {
            let routed = h.assignment_context.is_some();
            h.status = if routed {
                HandoffStatus::Assigned
            } else {
                HandoffStatus::Pending
            };
            h.revision = next(h.revision)?;
            let request = h.request.clone();
            let operation = format!("handoff-retry-{}-{}", request.id, h.revision);
            drop_inputs(local, agent, &id);
            enqueue_lifecycle(
                state,
                local,
                &operation,
                "harness",
                agent,
                // Both forms keep the documented retry wording; unrouted work
                // is retried by routing it, never by executing it in place.
                if routed {
                    "Retry executor-blocked handoff with retained evidence"
                } else {
                    "Retry executor-blocked handoff by routing it along its saved path"
                },
            )?;
            let mail = local.inbox.last_mut().context("missing retry mail")?;
            mail.handoff = Some(request);
            local.handoff_inputs.push(mail.sequence);
        }
    }
    Ok(())
}

fn drop_inputs(local: &mut LocalState, agent: &str, id: &str) {
    // Retire only executable deliveries. A result or status notification can
    // legitimately reach a former owner after it delegates to a child.
    local.inbox.retain(|m| {
        !(m.to == agent
            && local.handoff_inputs.contains(&m.sequence)
            && m.handoff.as_ref().is_some_and(|h| h.id == id))
    });
    local
        .handoff_inputs
        .retain(|sequence| local.inbox.iter().any(|m| m.sequence == *sequence));
}

/// Removes `agent`'s executable delivery and retry eligibility for `id`.
fn release<'a>(local: &'a mut LocalState, agent: &str, id: &str) -> Result<&'a mut LocalControl> {
    drop_inputs(local, agent, id);
    let control = local
        .controls
        .iter_mut()
        .find(|c| c.agent_id == agent)
        .context("missing control")?;
    control.recoverable_handoffs.retain(|item| item != id);
    Ok(control)
}

/// Revokes custody and records a correction for the agent's next claims.
pub(super) fn retire(local: &mut LocalState, agent: &str, id: &str) -> Result<()> {
    let control = release(local, agent, id)?;
    control.retired_handoffs.retain(|item| item != id);
    control.retired_handoffs.push(id.into());
    let excess = control
        .retired_handoffs
        .len()
        .saturating_sub(MAX_RETIRED_HANDOFFS);
    control.retired_handoffs.drain(..excess);
    Ok(())
}

pub(super) fn dispatch(
    tx: &Transaction<'_>,
    state: &mut ScanState,
    local: &mut LocalState,
    actor: &AgentSummary,
    operation: &str,
    action: HandoffAction,
) -> Result<Value> {
    let index = state
        .handoffs
        .iter()
        .position(|h| h.request.id == action.id())
        .context(ToolError::missing("unknown handoff"))?;
    let saved = state.handoffs[index].clone();
    ensure!(
        !matches!(
            saved.status,
            HandoffStatus::Completed | HandoffStatus::Canceled
        ),
        ToolError::conflict("handoff is terminal")
    );
    let owner_id = owner(&saved).to_owned();
    let owns = owner_id == actor.id;
    let parent_controls = state.agent(&owner_id)?.summary.parent_id.as_ref() == Some(&actor.id);
    let routed = saved.assignment_context.is_some();
    let transition = |to: HandoffStatus| {
        ensure!(
            handoff_transition(saved.status, to, routed),
            ToolError::conflict(format!(
                "handoff cannot move from {:?} to {to:?}",
                saved.status
            ))
        );
        Ok::<_, anyhow::Error>(())
    };
    let mut outcome = None;
    // A delivery that resumes a recipient its recovery or a stop parked must
    // not be refused by the ordinary mailbox limit: only that turn drains it.
    let mut resumes = false;
    let (status, recipient) = match action {
        HandoffAction::Forward { to, .. } => {
            transition(HandoffStatus::Assigned)?;
            ensure!(
                owns || (parent_controls
                    && saved.status == HandoffStatus::Blocked
                    && !active(state, &owner_id)),
                ToolError::rejected("handoff belongs to another agent")
            );
            let target = state.agent(&to)?.summary.clone();
            let upstream =
                !routed && actor.role == Role::Deputy && actor.parent_id.as_ref() == Some(&to);
            // A deputy delegates only work its leader routed to it. An unrouted
            // item (submitted by its own worker) goes to the leader first, even
            // when the saved route returns to the same deputy profile.
            let downstream = target.parent_id.as_ref() == Some(&actor.id)
                && match actor.role {
                    Role::Leader => target.profile == saved.request.destination_profile,
                    Role::Deputy => {
                        routed
                            && actor.profile == saved.request.destination_profile
                            && target.role == Role::Worker
                    }
                    Role::Worker => false,
                };
            ensure!(
                upstream || downstream,
                ToolError::rejected(
                    "handoff must follow its saved route through immediate parents and direct children"
                )
            );
            let target_control = local
                .controls
                .iter()
                .find(|c| c.agent_id == to)
                .context("missing recipient control")?;
            ensure!(
                !target_control.stop_requested,
                ToolError::rejected("handoff recipient is stopped")
            );
            // An independent reviewer takes exactly one handoff, before it first
            // runs. Only the same item may return to it (a retry or re-route).
            ensure!(
                !target_control.independent
                    || (target.state != AgentState::Completed
                        && (to == owner_id
                            || (!state.attempts.iter().any(|a| a.agent_id == to)
                                && !state.handoffs.iter().any(|h| {
                                    h.request.id != saved.request.id
                                        && h.assignment_context.as_deref() == Some(to.as_str())
                                })))),
                ToolError::rejected("start a fresh independent reviewer")
            );
            resumes = target_control.failures >= 3;
            // Forwarding to a completed reusable deputy creates normal resumed work.
            // The envelope travels separately, so even a 64 KiB handoff fits intact.
            if matches!(target.state, AgentState::Completed | AgentState::Blocked) {
                let id = new_id();
                state.assignments.push(Assignment {
                    id: id.clone(),
                    parent_id: target
                        .parent_id
                        .clone()
                        .context("cannot resume leader as child")?,
                    child_id: to.clone(),
                    task: saved.request.task.clone(),
                    state: AssignmentState::Queued,
                    wait_reason: "Awaiting handoff execution".into(),
                });
                state
                    .agents
                    .iter_mut()
                    .find(|a| Some(&a.summary.id) == target.parent_id.as_ref())
                    .context("missing recipient parent")?
                    .checkpoint
                    .pending_assignments
                    .push(id);
            }
            local
                .controls
                .iter_mut()
                .find(|c| c.agent_id == to)
                .context("missing recipient control")?
                .failures = 0;
            state.handoffs[index].assignment_context = Some(to.clone());
            if owner_id != to {
                // An owner that forwards its own item already knows it no
                // longer holds it; only revoked custody needs a correction.
                if owns {
                    release(local, &owner_id, &saved.request.id)?;
                } else {
                    retire(local, &owner_id, &saved.request.id)?;
                }
            }
            let target_control = local
                .controls
                .iter_mut()
                .find(|c| c.agent_id == to)
                .context("missing recipient control")?;
            target_control
                .retired_handoffs
                .retain(|id| id != &saved.request.id);
            target_control
                .recoverable_handoffs
                .retain(|id| id != &saved.request.id);
            (HandoffStatus::Assigned, Some(to))
        }
        HandoffAction::Complete { result, .. } => {
            ensure!(
                owns,
                ToolError::rejected("only the handoff owner can complete it")
            );
            // Completion is the destination stage's assessment: the owner must
            // be that deputy or one of its workers, holding routed custody.
            let stage = match actor.role {
                Role::Deputy => actor.profile.id.clone(),
                Role::Worker => state
                    .agent(actor.parent_id.as_deref().context("worker has no parent")?)?
                    .summary
                    .profile
                    .id
                    .clone(),
                Role::Leader => String::new(),
            };
            ensure!(
                stage == saved.request.destination_profile.id,
                ToolError::rejected(
                    "only the destination stage can complete a handoff; forward it along its saved route"
                )
            );
            ensure!(
                routed,
                ToolError::rejected(
                    "handoff has not been routed to the destination stage; forward it to your parent"
                )
            );
            transition(HandoffStatus::Completed)?;
            ensure!(
                result.completion == Completion::Complete,
                ToolError::invalid("use block for incomplete work")
            );
            crate::swarm_files::validate_record_artifacts(
                tx,
                &state.config.scan_id,
                &state.config.workspace_id,
                &serde_json::to_value(&result)?,
            )?;
            outcome = Some(result);
            (HandoffStatus::Completed, actor.parent_id.clone())
        }
        HandoffAction::Block { .. } => {
            ensure!(
                owns,
                ToolError::rejected("only the handoff owner can block it")
            );
            transition(HandoffStatus::Blocked)?;
            (HandoffStatus::Blocked, actor.parent_id.clone())
        }
        HandoffAction::Cancel { .. } => {
            ensure!(
                owns || parent_controls,
                ToolError::rejected("handoff cancellation requires owner or immediate parent")
            );
            transition(HandoffStatus::Canceled)?;
            (
                HandoffStatus::Canceled,
                if owns {
                    actor.parent_id.clone()
                } else {
                    Some(owner_id.clone())
                },
            )
        }
    };
    if status == HandoffStatus::Blocked {
        drop_inputs(local, &owner_id, &saved.request.id);
    } else if matches!(status, HandoffStatus::Completed | HandoffStatus::Canceled) {
        retire(local, &owner_id, &saved.request.id)?;
    }
    if status != HandoffStatus::Assigned {
        local
            .controls
            .iter_mut()
            .find(|c| c.agent_id == owner_id)
            .context("missing owner control")?
            .recoverable_handoffs
            .retain(|id| id != &saved.request.id);
    }
    let h = &mut state.handoffs[index];
    h.status = status;
    h.result = outcome.clone();
    h.revision = next(h.revision)?;
    let reply = json!({"id":h.request.id,"revision":h.revision,"status":h.status});
    if let Some(to) = recipient {
        enqueue_message(
            state,
            local,
            operation,
            &actor.id,
            &to,
            &format!("Handoff {}: {status:?}", saved.request.id),
            resumes,
        )?;
        let mail = local.inbox.last_mut().context("missing handoff mail")?;
        mail.handoff = Some(saved.request);
        mail.handoff_result = outcome;
        if status == HandoffStatus::Assigned {
            local.handoff_inputs.push(mail.sequence);
        }
    }
    Ok(reply)
}

#[test]
fn one_handoff_state_machine_gates_completion_on_routed_custody() {
    use HandoffStatus::*;
    for routed in [false, true] {
        assert!(!handoff_transition(Pending, Completed, routed));
        assert_eq!(handoff_transition(Assigned, Completed, routed), routed);
        assert_eq!(handoff_transition(Blocked, Completed, routed), routed);
        assert_eq!(handoff_transition(Blocked, Pending, routed), !routed);
        assert!(handoff_transition(Pending, Assigned, routed));
        assert!(handoff_transition(Assigned, Assigned, routed));
        assert!(!handoff_transition(Blocked, Blocked, routed));
        for to in [Pending, Assigned, Blocked, Completed, Canceled] {
            assert!(!handoff_transition(Completed, to, routed));
            assert!(!handoff_transition(Canceled, to, routed));
        }
    }
}
