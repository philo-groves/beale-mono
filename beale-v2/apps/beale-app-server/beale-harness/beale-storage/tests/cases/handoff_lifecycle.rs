use super::*;

/// Submits a handoff draft and returns the envelope the host must store: the
/// draft completed with the caller, its parent, the saved destination
/// revision and route, and the host-assigned ID from the reply.
fn submit(f: &Fixture, source: &LocalTurn, leader: &LocalTurn, id: &str) -> HandoffRequest {
    let draft = HandoffDraft {
        to_profile: "research".into(),
        route_id: None,
        task: task(),
        scope: vec!["Synthetic example.test".into()],
        record_revisions: vec![],
        artifact_refs: vec![],
        observations: vec!["x".repeat(4096); 12],
        unresolved_questions: vec![],
        payload: HandoffPayload::Task {},
    };
    let command = SwarmCommand::MessageParent(Box::new(MessageParent {
        message: "Synthetic handoff".into(),
        handoff: Some(draft.clone()),
    }));
    assert!(command.validate().is_ok());
    let reply = f
        .store
        .local_dispatch(source, id, command, Admission::Ready)
        .unwrap();
    let handoff_id = reply["handoff_id"].as_str().unwrap().to_owned();
    draft.into_request(
        handoff_id,
        source.agent_id.clone(),
        leader.agent_id.clone(),
        "research-request".into(),
        profile("research"),
    )
}
fn action(
    f: &Fixture,
    turn: &LocalTurn,
    operation: &str,
    action: HandoffAction,
) -> serde_json::Value {
    f.store
        .local_dispatch(
            turn,
            operation,
            SwarmCommand::Handoff(Box::new(action)),
            Admission::Ready,
        )
        .unwrap()
}
fn result() -> WorkResult {
    WorkResult {
        completion: Completion::Complete,
        assessment: Assessment::Inconclusive,
        summary: "Synthetic work completed without a supported conclusion".into(),
        observations: vec![],
        evidence_refs: vec![],
        artifact_refs: vec![],
        unresolved_questions: vec!["Need evidence".into()],
    }
}

#[test]
fn canonical_handoff_forwarding_is_lossless_atomic_authorized_and_replayable() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let dest = claim(&f, &dest);
    let expected = submit(&f, &source, &leader, "large-handoff");
    assert!(serde_json::to_vec(&expected).unwrap().len() > 48_000);
    let forward = HandoffAction::Forward {
        id: expected.id.clone(),
        to: dest.agent_id.clone(),
    };
    assert!(
        f.store
            .local_dispatch(
                &source,
                "sibling",
                SwarmCommand::Handoff(Box::new(forward.clone())),
                Admission::Ready
            )
            .is_err()
    );
    let reply = action(&f, &leader, "forward", forward.clone());
    assert_eq!(
        f.reopen()
            .local_dispatch(
                &leader,
                "forward",
                SwarmCommand::Handoff(Box::new(forward)),
                Admission::Ready
            )
            .unwrap(),
        reply
    );
    assert_eq!(
        f.store
            .local_state("scan-example")
            .unwrap()
            .inbox
            .iter()
            .filter(|m| m.id == "forward")
            .count(),
        1
    );
    assert_eq!(
        f.store
            .local_state("scan-example")
            .unwrap()
            .inbox
            .iter()
            .find(|m| m.id == "forward")
            .unwrap()
            .handoff
            .as_ref(),
        Some(&expected)
    );
    let spawn = SwarmCommand::Spawn(Spawn {
        handoff_id: Some(expected.id.clone()),
        profile: profile("investigator"),
        task: task(),
        independent: true,
    });
    let before = f.store.load("scan-example", true).unwrap();
    assert!(
        f.store
            .local_dispatch(&source, "steal-on-spawn", spawn.clone(), Admission::Ready)
            .is_err()
    );
    assert_eq!(f.store.load("scan-example", true).unwrap(), before);
    let queued = f
        .store
        .local_dispatch(&dest, "assigned-worker", spawn.clone(), Admission::Ready)
        .unwrap();
    assert_eq!(
        f.reopen()
            .local_dispatch(&dest, "assigned-worker", spawn.clone(), Admission::Ready)
            .unwrap(),
        queued
    );
    assert_eq!(f.store.load("scan-example", true).unwrap().agents.len(), 4);
    finish(&f, &source);
    let worker = claim(&f, queued["child_id"].as_str().unwrap());
    assert!(worker.prompt.contains(&"x".repeat(4096)));
    let mut invalid = result();
    invalid
        .artifact_refs
        .push(format!("artifact-{}", "a".repeat(64)));
    assert!(
        f.store
            .local_dispatch(
                &worker,
                "invalid-result",
                SwarmCommand::Handoff(Box::new(HandoffAction::Complete {
                    id: expected.id.clone(),
                    result: invalid
                })),
                Admission::Ready
            )
            .is_err()
    );
    assert!(
        f.store
            .local_dispatch(
                &leader,
                "non-direct-cancel",
                SwarmCommand::Handoff(Box::new(HandoffAction::Cancel {
                    id: expected.id.clone()
                })),
                Admission::Ready
            )
            .is_err()
    );
    action(
        &f,
        &worker,
        "block-active",
        HandoffAction::Block {
            id: expected.id.clone(),
        },
    );
    let before = f.store.load("scan-example", true).unwrap();
    assert!(
        f.store
            .local_dispatch(&dest, "replace-live-owner", spawn, Admission::Ready)
            .is_err()
    );
    assert_eq!(f.store.load("scan-example", true).unwrap(), before);
    let complete = HandoffAction::Complete {
        id: expected.id.clone(),
        result: result(),
    };
    let reply = action(&f, &worker, "complete", complete.clone());
    assert_eq!(
        f.reopen()
            .local_dispatch(
                &worker,
                "complete",
                SwarmCommand::Handoff(Box::new(complete)),
                Admission::Ready
            )
            .unwrap(),
        reply
    );
    finish(&f, &worker);
    let saved = f.reopen().load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].request, expected);
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Completed);
    assert_eq!(saved.handoffs[0].result, Some(result()));
    assert_eq!(
        f.store
            .local_state("scan-example")
            .unwrap()
            .inbox
            .iter()
            .find(|m| m.id == "complete")
            .unwrap()
            .handoff_result,
        Some(result())
    );
}

#[test]
fn handoff_recovery_resume_stop_and_scan_end_preserve_terminal_results() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let mut dest = claim(&f, &dest);
    let mut submitted = Vec::new();
    for id in ["recover-handoff", "cancel-handoff"] {
        let handoff = submit(&f, &source, &leader, id);
        action(
            &f,
            &leader,
            id,
            HandoffAction::Forward {
                id: handoff.id.clone(),
                to: dest.agent_id.clone(),
            },
        );
        submitted.push(handoff.id);
    }
    // Temporary provider failures do not invalidate ownership or accepted input.
    f.store.local_failed(&dest).unwrap();
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Assigned
    );
    dest = claim(&f, &dest.agent_id);
    f.store.local_recovery_exhausted(&dest).unwrap();
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Blocked
    );
    f.store
        .local_dispatch(
            &leader,
            "retry",
            SwarmCommand::MessageChild(MessageChild {
                child_id: dest.agent_id.clone(),
                message: "Retry with retained evidence".into(),
            }),
            Admission::Ready,
        )
        .unwrap();
    dest = claim(&f, &dest.agent_id);
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Assigned
    );
    action(
        &f,
        &dest,
        "complete-recovered",
        HandoffAction::Complete {
            id: submitted[0].clone(),
            result: result(),
        },
    );
    f.store.local_stop("scan-example", &dest.agent_id).unwrap();
    let saved = f.reopen().load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Completed);
    assert_eq!(saved.handoffs[1].status, HandoffStatus::Canceled);
    submit(&f, &source, &leader, "pending-at-end");
    f.store.end_scan("scan-example", 100).unwrap();
    let saved = f.reopen().load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].result, Some(result()));
    assert_eq!(saved.handoffs[2].status, HandoffStatus::Canceled);
}

#[test]
fn unrelated_handoff_and_messages_do_not_reactivate_explicitly_blocked_item() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let item_a = submit(&f, &source, &leader, "item-a");
    action(
        &f,
        &leader,
        "route-a",
        HandoffAction::Forward {
            id: item_a.id.clone(),
            to: dest.clone(),
        },
    );
    let dest_turn = claim(&f, &dest);
    action(
        &f,
        &dest_turn,
        "block-a",
        HandoffAction::Block {
            id: item_a.id.clone(),
        },
    );
    finish(&f, &dest_turn);
    assert_eq!(
        f.store.load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Blocked
    );
    let item_b = submit(&f, &source, &leader, "item-b");
    action(
        &f,
        &leader,
        "route-b",
        HandoffAction::Forward {
            id: item_b.id.clone(),
            to: dest.clone(),
        },
    );
    let next = claim(&f, &dest);
    assert!(!next.prompt.contains(&item_a.id));
    let status = f.store.load("scan-example", true).unwrap().handoffs[0].status;
    assert_eq!(status, HandoffStatus::Blocked);
    f.store.local_recovery_exhausted(&next).unwrap();
    // Failure blocks B for executor recovery without turning explicitly blocked A
    // into retryable work. Both decisions survive reopening the database.
    let reopened = f.reopen();
    reopened
        .local_dispatch(
            &leader,
            "retry-b",
            SwarmCommand::MessageChild(MessageChild {
                child_id: dest.clone(),
                message: "Retry executor-blocked work".into(),
            }),
            Admission::Ready,
        )
        .unwrap();
    let retried = claim(&f, &dest);
    let saved = reopened.load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Blocked);
    assert_eq!(saved.handoffs[1].status, HandoffStatus::Assigned);
    action(
        &f,
        &retried,
        "complete-b",
        HandoffAction::Complete {
            id: item_b.id.clone(),
            result: result(),
        },
    );
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Blocked
    );
    finish(&f, &retried);
    // An explicit per-item retry is still supported, even for a model block.
    action(
        &f,
        &leader,
        "retry-a-only",
        HandoffAction::Forward {
            id: item_a.id.clone(),
            to: dest.clone(),
        },
    );
    let resumed_a = claim(&f, &dest);
    assert!(resumed_a.prompt.contains(&item_a.id));
    let saved = f.reopen().load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Assigned);
    assert_eq!(saved.handoffs[1].status, HandoffStatus::Completed);
}
#[test]
fn replacement_retires_unread_input_and_invalidates_retained_custody() {
    for acknowledged in [false, true] {
        replacement_custody(acknowledged);
    }
}
fn replacement_custody(acknowledged: bool) {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let item = submit(&f, &source, &leader, "reassigned-item");
    action(
        &f,
        &leader,
        "route",
        HandoffAction::Forward {
            id: item.id.clone(),
            to: dest.clone(),
        },
    );
    let old = claim(&f, &dest);
    if acknowledged {
        finish(&f, &old);
        assert_eq!(
            f.reopen()
                .load("scan-example", true)
                .unwrap()
                .agent(&dest)
                .unwrap()
                .checkpoint
                .context,
            json!({"saved":"synthetic context"})
        );
    } else {
        f.store.local_recovery_exhausted(&old).unwrap();
    }
    let queued = f
        .store
        .local_dispatch(
            &leader,
            "replacement",
            SwarmCommand::Spawn(Spawn {
                handoff_id: Some(item.id.clone()),
                profile: profile("research"),
                task: task(),
                independent: false,
            }),
            Admission::Ready,
        )
        .unwrap();
    let replacement = claim(&f, queued["child_id"].as_str().unwrap());
    action(
        &f,
        &replacement,
        "completed",
        HandoffAction::Complete {
            id: item.id.clone(),
            result: result(),
        },
    );
    finish(&f, &replacement);
    // The custody change is durable, including the retired input classification.
    let reopened = f.reopen();
    assert!(
        reopened
            .local_state("scan-example")
            .unwrap()
            .controls
            .iter()
            .find(|c| c.agent_id == dest)
            .unwrap()
            .retired_handoffs
            .contains(&item.id)
    );
    reopened
        .local_dispatch(
            &leader,
            "unrelated-followup",
            SwarmCommand::MessageChild(MessageChild {
                child_id: dest.clone(),
                message: "Do unrelated synthetic work".into(),
            }),
            Admission::Ready,
        )
        .unwrap();
    let resumed = claim(&f, &dest);
    let h = &f.store.load("scan-example", true).unwrap().handoffs[0];
    assert_eq!(h.status, HandoffStatus::Completed);
    assert_eq!(
        h.assignment_context.as_deref(),
        Some(replacement.agent_id.as_str())
    );
    assert!(resumed.prompt.contains(&item.id));
    assert!(resumed.prompt.contains("no longer assigned to you"));
    assert!(!resumed.prompt.contains("Assigned"));
    let local = f.reopen().local_state("scan-example").unwrap();
    assert!(
        !local
            .inbox
            .iter()
            .any(|m| { m.to == dest && m.handoff.as_ref().is_some_and(|h| h.id == item.id) })
    );
    // Keep the original context intact; the next turn still receives a custody
    // correction even after the unrelated follow-up has been acknowledged.
    finish(&f, &resumed);
    f.store
        .local_message(
            "scan-example",
            "operator-followup",
            &dest,
            "More unrelated synthetic work",
        )
        .unwrap();
    let again = claim(&f, &dest);
    assert!(
        again.operator_text.as_deref() == Some("More unrelated synthetic work"),
        "custody correction must not hide operator input"
    );
    assert!(again.prompt.contains("no longer assigned to you"));
    assert!(again.prompt.contains(&item.id));
    assert!(again.prompt.contains("More unrelated synthetic work"));
}

#[test]
fn unrelated_delivery_does_not_retry_executor_blocked_work_but_operator_retry_does() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let recovery_a = submit(&f, &source, &leader, "recovery-a");
    action(
        &f,
        &leader,
        "route-a",
        HandoffAction::Forward {
            id: recovery_a.id.clone(),
            to: dest.clone(),
        },
    );
    let first = claim(&f, &dest);
    f.store.local_recovery_exhausted(&first).unwrap();
    let unrelated_b = submit(&f, &source, &leader, "unrelated-b");
    action(
        &f,
        &leader,
        "route-b",
        HandoffAction::Forward {
            id: unrelated_b.id.clone(),
            to: dest.clone(),
        },
    );
    let next = claim(&f, &dest);
    assert!(!next.prompt.contains(&recovery_a.id));
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Blocked
    );
    action(
        &f,
        &next,
        "complete-b",
        HandoffAction::Complete {
            id: unrelated_b.id.clone(),
            result: result(),
        },
    );
    finish(&f, &next);
    f.reopen()
        .local_message(
            "scan-example",
            "operator-retry",
            &dest,
            "Retry executor-blocked work",
        )
        .unwrap();
    let retry = claim(&f, &dest);
    assert!(retry.prompt.contains(&recovery_a.id));
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Assigned
    );
    action(
        &f,
        &retry,
        "complete-a",
        HandoffAction::Complete {
            id: recovery_a.id.clone(),
            result: result(),
        },
    );
    assert!(
        f.reopen()
            .load("scan-example", true)
            .unwrap()
            .handoffs
            .iter()
            .all(|h| h.status == HandoffStatus::Completed)
    );
}

fn code(error: anyhow::Error) -> beale_contracts::tool_error::ToolErrorCode {
    rejection(error).code
}

fn complete_command(id: &str) -> SwarmCommand {
    SwarmCommand::Handoff(Box::new(HandoffAction::Complete {
        id: id.into(),
        result: result(),
    }))
}

fn forward_command(id: &str, to: &str) -> SwarmCommand {
    SwarmCommand::Handoff(Box::new(HandoffAction::Forward {
        id: id.into(),
        to: to.into(),
    }))
}

/// A worker submits a same-profile handoff (research to research), so its
/// own deputy owns the Pending item.
fn worker_handoff(f: &Fixture, worker: &LocalTurn, id: &str) -> String {
    f.store
        .local_dispatch(worker, id, draft_command(task_draft()), Admission::Ready)
        .unwrap()["handoff_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn same_profile_handoffs_go_through_the_leader_to_the_destination_stage() {
    use beale_contracts::tool_error::ToolErrorCode;
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let worker = spawn(
        &f,
        &source,
        "source-worker",
        "investigator",
        Admission::Ready,
        false,
    );
    let worker = claim(&f, &worker);
    let id = worker_handoff(&f, &worker, "same-profile");
    let before = f.store.load("scan-example", true).unwrap();
    // The source deputy matches the destination profile but was never routed
    // the item: it can neither complete it nor delegate it to its own worker.
    assert_eq!(
        code(
            f.store
                .local_dispatch(
                    &source,
                    "early-complete",
                    complete_command(&id),
                    Admission::Ready
                )
                .unwrap_err()
        ),
        ToolErrorCode::Rejected
    );
    assert_eq!(
        code(
            f.store
                .local_dispatch(
                    &source,
                    "short-circuit",
                    forward_command(&id, &worker.agent_id),
                    Admission::Ready
                )
                .unwrap_err()
        ),
        ToolErrorCode::Rejected
    );
    assert_eq!(f.store.load("scan-example", true).unwrap(), before);
    action(
        &f,
        &source,
        "to-leader",
        HandoffAction::Forward {
            id: id.clone(),
            to: leader.agent_id.clone(),
        },
    );
    // The leader routes work; it is not the destination stage.
    assert_eq!(
        code(
            f.store
                .local_dispatch(
                    &leader,
                    "leader-complete",
                    complete_command(&id),
                    Admission::Ready
                )
                .unwrap_err()
        ),
        ToolErrorCode::Rejected
    );
    action(
        &f,
        &leader,
        "to-dest",
        HandoffAction::Forward {
            id: id.clone(),
            to: dest.clone(),
        },
    );
    let dest = claim(&f, &dest);
    action(
        &f,
        &dest,
        "dest-complete",
        HandoffAction::Complete {
            id: id.clone(),
            result: result(),
        },
    );
    let saved = f.store.load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Completed);
    // A terminal item accepts no further transition.
    assert_eq!(
        code(
            f.store
                .local_dispatch(
                    &dest,
                    "block-completed",
                    SwarmCommand::Handoff(Box::new(HandoffAction::Block { id: id.clone() })),
                    Admission::Ready
                )
                .unwrap_err()
        ),
        ToolErrorCode::Conflict
    );
}

#[test]
fn implicit_block_names_the_handoff_and_survives_scan_end_for_operator_retry() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let item = submit(&f, &source, &leader, "implicit-block");
    action(
        &f,
        &leader,
        "route",
        HandoffAction::Forward {
            id: item.id.clone(),
            to: dest.clone(),
        },
    );
    let first = claim(&f, &dest);
    // Finishing without an assessment blocks the item; the parent is told which.
    finish(&f, &first);
    let local = f.store.local_state("scan-example").unwrap();
    let notice = local
        .inbox
        .iter()
        .find(|m| m.to == leader.agent_id && m.id.ends_with("-blocked-handoffs"))
        .expect("blocked handoff notice");
    assert_eq!(notice.from, dest);
    assert!(notice.message.contains(&item.id));
    finish(&f, &source);
    finish(&f, &leader);
    f.store.end_scan("scan-example", 100).unwrap();
    let saved = f.reopen().load("scan-example", true).unwrap();
    assert_eq!(saved.handoffs[0].status, HandoffStatus::Blocked);
    f.store.reopen_scan("scan-example", true).unwrap();
    f.store
        .local_message(
            "scan-example",
            "operator-retry",
            &dest,
            "Retry the blocked synthetic item",
        )
        .unwrap();
    assert_eq!(
        f.reopen().load("scan-example", true).unwrap().handoffs[0].status,
        HandoffStatus::Assigned
    );
    let retried = claim(&f, &dest);
    assert!(retried.prompt.contains(&item.id));
    action(
        &f,
        &retried,
        "complete-retried",
        HandoffAction::Complete {
            id: item.id.clone(),
            result: result(),
        },
    );
}

#[test]
fn canceled_handoffs_lose_executable_delivery_and_get_a_custody_correction() {
    for end_scan in [false, true] {
        let (f, leader) = setup();
        let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
        let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
        let source = claim(&f, &source);
        let item = submit(&f, &source, &leader, "canceled-item");
        action(
            &f,
            &leader,
            "route",
            HandoffAction::Forward {
                id: item.id.clone(),
                to: dest.clone(),
            },
        );
        if end_scan {
            f.store.end_scan("scan-example", 100).unwrap();
        } else {
            f.store.local_stop("scan-example", &dest).unwrap();
        }
        let saved = f.reopen().load("scan-example", true).unwrap();
        assert_eq!(saved.handoffs[0].status, HandoffStatus::Canceled);
        let local = f.reopen().local_state("scan-example").unwrap();
        assert!(
            !local
                .inbox
                .iter()
                .any(|m| m.to == dest && m.handoff.as_ref().is_some_and(|h| h.id == item.id)),
            "a canceled item must not stay executable input"
        );
        assert!(
            local
                .controls
                .iter()
                .find(|c| c.agent_id == dest)
                .unwrap()
                .retired_handoffs
                .contains(&item.id)
        );
        if !end_scan {
            // A parent can resume the stopped child, which sees the correction.
            f.store
                .local_dispatch(
                    &leader,
                    "resume-dest",
                    SwarmCommand::MessageChild(MessageChild {
                        child_id: dest.clone(),
                        message: "Continue unrelated synthetic work".into(),
                    }),
                    Admission::Ready,
                )
                .unwrap();
            let resumed = claim(&f, &dest);
            assert!(resumed.prompt.contains("no longer assigned to you"));
            assert!(resumed.prompt.contains(&item.id));
        }
    }
}

#[test]
fn retired_custody_list_is_bounded_and_self_forwarding_adds_no_correction() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let dest = claim(&f, &dest);
    let mut ids = vec![];
    for n in 0..70 {
        let id = f
            .store
            .local_dispatch(
                &source,
                &format!("bounded-{n}"),
                draft_command(task_draft()),
                Admission::Ready,
            )
            .unwrap()["handoff_id"]
            .as_str()
            .unwrap()
            .to_owned();
        // The leader forwards its own item: no correction is recorded for it.
        action(
            &f,
            &leader,
            &format!("route-{n}"),
            HandoffAction::Forward {
                id: id.clone(),
                to: dest.agent_id.clone(),
            },
        );
        action(
            &f,
            &dest,
            &format!("cancel-{n}"),
            HandoffAction::Cancel { id: id.clone() },
        );
        ids.push(id);
    }
    let local = f.reopen().local_state("scan-example").unwrap();
    let control = |id: &str| local.controls.iter().find(|c| c.agent_id == id).unwrap();
    assert!(control(&leader.agent_id).retired_handoffs.is_empty());
    assert_eq!(control(&dest.agent_id).retired_handoffs, ids[6..].to_vec());
}

#[test]
fn independent_reviewers_take_one_handoff_before_they_first_run() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let first = submit(&f, &source, &leader, "review-first");
    let second = submit(&f, &source, &leader, "review-second");
    for (n, item) in [&first, &second].into_iter().enumerate() {
        action(
            &f,
            &leader,
            &format!("route-{n}"),
            HandoffAction::Forward {
                id: item.id.clone(),
                to: dest.clone(),
            },
        );
    }
    let dest = claim(&f, &dest);
    let reviewer = f
        .store
        .local_dispatch(
            &dest,
            "fresh-reviewer",
            SwarmCommand::Spawn(Spawn {
                handoff_id: Some(first.id.clone()),
                profile: profile("investigator"),
                task: task(),
                independent: true,
            }),
            Admission::Ready,
        )
        .unwrap()["child_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // A queued reviewer that already holds a handoff cannot take another.
    let before = f.store.load("scan-example", true).unwrap();
    assert!(
        f.store
            .local_dispatch(
                &dest,
                "reuse-queued",
                forward_command(&second.id, &reviewer),
                Admission::Ready
            )
            .is_err()
    );
    assert_eq!(f.store.load("scan-example", true).unwrap(), before);
    // Nor can a reviewer that has run (here: blocked by exhausted recovery).
    let turn = claim(&f, &reviewer);
    f.store.local_recovery_exhausted(&turn).unwrap();
    assert!(
        f.store
            .local_dispatch(
                &dest,
                "reuse-blocked",
                forward_command(&second.id, &reviewer),
                Admission::Ready
            )
            .is_err()
    );
    // Its own item may return to it.
    action(
        &f,
        &dest,
        "retry-own",
        HandoffAction::Forward {
            id: first.id.clone(),
            to: reviewer.clone(),
        },
    );
}

#[test]
fn resume_delivery_reaches_a_parked_agent_with_a_full_mailbox() {
    let (f, leader) = setup();
    let deputy = spawn(&f, &leader, "deputy", "research", Admission::Ready, false);
    let deputy = claim(&f, &deputy);
    let worker = spawn(
        &f,
        &deputy,
        "worker",
        "investigator",
        Admission::Ready,
        false,
    );
    let worker = claim(&f, &worker);
    f.store.local_recovery_exhausted(&deputy).unwrap();
    // A parked deputy never drains: fill its mailbox with child updates.
    for n in 0..1024 {
        f.store
            .local_dispatch(
                &worker,
                &format!("update-{n}"),
                SwarmCommand::MessageParent(Box::new(MessageParent {
                    message: "Synthetic update".into(),
                    handoff: None,
                })),
                Admission::Ready,
            )
            .unwrap();
    }
    assert!(
        f.store
            .local_dispatch(
                &worker,
                "overflow",
                SwarmCommand::MessageParent(Box::new(MessageParent {
                    message: "Ordinary mail keeps backpressure".into(),
                    handoff: None,
                })),
                Admission::Ready,
            )
            .is_err()
    );
    f.store
        .local_dispatch(
            &leader,
            "resume-deputy",
            SwarmCommand::MessageChild(MessageChild {
                child_id: deputy.agent_id.clone(),
                message: "Resume and drain your mailbox".into(),
            }),
            Admission::Ready,
        )
        .unwrap();
    assert!(
        claim(&f, &deputy.agent_id)
            .prompt
            .contains("Synthetic update")
    );
}

#[test]
fn a_blocked_deputy_worker_result_also_reaches_the_leader() {
    let (f, leader) = setup();
    let deputy = spawn(&f, &leader, "deputy", "research", Admission::Ready, false);
    let deputy = claim(&f, &deputy);
    let worker = spawn(
        &f,
        &deputy,
        "worker",
        "investigator",
        Admission::Ready,
        false,
    );
    let worker = claim(&f, &worker);
    f.store.local_recovery_exhausted(&deputy).unwrap();
    finish(&f, &worker);
    let local = f.store.local_state("scan-example").unwrap();
    // The original stays with the deputy for a later retry; the leader is told.
    assert!(
        local
            .inbox
            .iter()
            .any(|m| m.to == deputy.agent_id && m.from == worker.agent_id)
    );
    let escalated = local
        .inbox
        .iter()
        .find(|m| m.to == leader.agent_id && m.id.ends_with("-escalated"))
        .expect("escalated notice");
    assert_eq!(escalated.from, deputy.agent_id);
    assert!(escalated.message.contains("Synthetic evidence result"));
    assert!(escalated.message.len() <= 16384);
}

#[test]
fn fenced_execution_does_not_keep_a_completed_scan_open() {
    let (f, leader) = setup();
    let deputy = spawn(&f, &leader, "deputy", "research", Admission::Ready, false);
    let deputy = claim(&f, &deputy);
    f.store
        .local_stop("scan-example", &deputy.agent_id)
        .unwrap();
    finish(&f, &leader);
    let saved = f.store.load("scan-example", true).unwrap();
    assert_eq!(
        saved.agent(&leader.agent_id).unwrap().summary.state,
        AgentState::Completed
    );
    // A running execution keeps the scan open.
    assert!(!saved.ready_to_end().unwrap());
    f.store
        .fence_attempt("scan-example", &deputy.attempt_id, false)
        .unwrap();
    let saved = f.store.load("scan-example", true).unwrap();
    assert!(
        saved
            .attempts
            .iter()
            .any(|a| a.state == ExecutionState::TerminationUnconfirmed)
    );
    assert!(saved.ready_to_end().unwrap());
    // Ending keeps the unconfirmed execution recorded as such.
    f.store.end_scan("scan-example", 100).unwrap();
    assert!(
        f.store
            .load("scan-example", true)
            .unwrap()
            .attempts
            .iter()
            .any(|a| a.agent_id == deputy.agent_id
                && a.state == ExecutionState::TerminationUnconfirmed)
    );
}

#[test]
fn saved_profile_limit_rejects_spawn_with_a_typed_rejection() {
    use beale_contracts::tool_error::ToolErrorCode;
    let mut c = config();
    if let ScanMode::Swarm { snapshot } = &mut c.mode {
        for p in &mut snapshot.profiles {
            if p.profile.id == "investigator" {
                p.max_concurrent = Some(2);
            }
        }
    }
    let (f, leader) = setup_with(c);
    let deputy = spawn(&f, &leader, "deputy", "research", Admission::Ready, false);
    let deputy = claim(&f, &deputy);
    let first = spawn(
        &f,
        &deputy,
        "worker-1",
        "investigator",
        Admission::Ready,
        false,
    );
    spawn(
        &f,
        &deputy,
        "worker-2",
        "investigator",
        Admission::Ready,
        false,
    );
    let third = SwarmCommand::Spawn(Spawn {
        handoff_id: None,
        profile: profile("investigator"),
        task: task(),
        independent: false,
    });
    assert_eq!(
        code(
            f.store
                .local_dispatch(&deputy, "worker-3", third.clone(), Admission::Ready)
                .unwrap_err()
        ),
        ToolErrorCode::Rejected
    );
    // A finished agent frees its slot.
    let first = claim(&f, &first);
    finish(&f, &first);
    f.store
        .local_dispatch(&deputy, "worker-3", third, Admission::Ready)
        .unwrap();
}

#[test]
fn coordinator_finalization_keeps_the_scan_open_for_undelivered_mail() {
    let (f, leader) = setup();
    let source = spawn(&f, &leader, "source", "research", Admission::Ready, false);
    let dest = spawn(&f, &leader, "dest", "research", Admission::Ready, false);
    let source = claim(&f, &source);
    let item = submit(&f, &source, &leader, "canceled-after-completion");
    action(
        &f,
        &leader,
        "route",
        HandoffAction::Forward {
            id: item.id.clone(),
            to: dest.clone(),
        },
    );
    let dest_turn = claim(&f, &dest);
    finish(&f, &dest_turn);
    finish(&f, &source);
    // Canceling the completed child's blocked item only mails that child.
    action(
        &f,
        &leader,
        "cancel-blocked",
        HandoffAction::Cancel {
            id: item.id.clone(),
        },
    );
    finish(&f, &leader);
    let (turn, key) = loop {
        let key = Uuid::new_v4();
        let turn = f
            .store
            .local_claim_owned("scan-example", &leader.agent_id, 3, 4, key)
            .unwrap()
            .expect("leader has unread mail");
        finish(&f, &turn);
        let saved = f.store.load("scan-example", true).unwrap();
        if saved.agent(&leader.agent_id).unwrap().summary.state == AgentState::Completed {
            break (turn, key);
        }
    };
    let saved = f.store.load("scan-example", true).unwrap();
    assert!(saved.ready_to_end().unwrap());
    f.store
        .complete_coordinator(&turn.attempt_id, key, 1000)
        .unwrap();
    let saved = f.store.load("scan-example", true).unwrap();
    assert!(saved.ended_at_ms.is_none());
    assert!(claim(&f, &dest).prompt.contains(&item.id));
}
