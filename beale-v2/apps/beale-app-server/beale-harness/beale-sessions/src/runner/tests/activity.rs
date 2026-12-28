use super::*;
use beale_contracts::swarm::{
    Agent, AgentStatus,
    worker_activity::{Activity, Phase, ProviderWait, ReviewWait},
};

fn agent(f: &Fixture) -> Agent {
    Agent {
        id: f.assignment.agent_id.clone(),
        assignment_id: f.assignment.lease.assignment_id.clone(),
        parent_id: None,
        role: "worker".into(),
        task: "Inspect an example fixture".into(),
        purpose: Purpose::Discovery,
        allow_subdelegation: false,
        status: AgentStatus::Running,
        cancel_requested: false,
        outcome: None,
    }
}

fn observe(f: &Fixture, time: u64) -> Activity {
    f.proxy
        .journal
        .worker_activity(
            &f.assignment.workspace_id,
            &f.assignment.session_id,
            &agent(f),
            time,
        )
        .unwrap()
}

#[test]
fn inference_observations_distinguish_request_backoff_and_new_attempt_without_heartbeat_progress() {
    let f = Fixture::new(FakeBackend::default());
    let time = now();
    let request = f.infer();
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, time)
        .unwrap();
    let activity = observe(&f, time + 1);
    assert_eq!(activity.phase, Phase::Inference);
    assert_eq!(activity.provider_wait, Some(ProviderWait::Request));
    assert_eq!(activity.last_inference_at_ms, Some(time));
    assert_eq!(activity.last_inference_completed_at_ms, None);
    assert_eq!(activity.active_tool, None);
    f.proxy
        .journal
        .heartbeat(&f.assignment.runner_id, context, time + 100)
        .unwrap();
    let after_heartbeat = observe(&f, time + 101);
    assert_eq!(
        after_heartbeat.last_progress_at_ms,
        activity.last_progress_at_ms
    );
    assert_eq!(
        after_heartbeat.last_inference_at_ms,
        activity.last_inference_at_ms
    );
    assert_eq!(after_heartbeat.phase, activity.phase);
    let timing = after_heartbeat.wait_timings.unwrap();
    assert_eq!(
        timing.current_phase,
        Some(beale_contracts::timing::Phase::ProviderInference)
    );
    assert_eq!(
        timing.elapsed_ms[&beale_contracts::timing::Phase::ProviderInference],
        101
    );
    f.proxy
        .journal
        .commit(
            &f.assignment.runner_id,
            context,
            0,
            &Response::Inference(InferenceResult::Failed {
                retryable: true,
                message: "Example overload".into(),
            }),
            time + 200,
        )
        .unwrap();
    let activity = observe(&f, time + 201);
    assert_eq!(activity.phase, Phase::ProviderBackoff);
    assert_eq!(activity.provider_wait, Some(ProviderWait::RetryBackoff));
    assert_eq!(activity.last_inference_completed_at_ms, Some(time + 200));
    assert_eq!(activity.last_progress_at_ms, Some(time + 200));
    let mut retry = request.clone();
    if let Request::Infer(op) = &mut retry {
        op.payload.attempt = 1;
    }
    f.proxy
        .journal
        .begin(&f.principal, context, &retry, time + 300)
        .unwrap();
    let activity = observe(&f, time + 301);
    assert_eq!(activity.phase, Phase::Inference);
    assert_eq!(activity.last_inference_at_ms, Some(time + 300));
    assert_eq!(activity.last_inference_completed_at_ms, Some(time + 200));
    f.cleanup();
}

#[test]
fn review_stages_execution_and_completion_clear_waits_without_exposing_arguments() {
    let f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, now())
        .unwrap();
    assert_eq!(observe(&f, now()).phase, Phase::ToolExecution);
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, "tool-example", true).unwrap();
    for (stage, expected) in [
        (
            beale_contracts::v1::ReviewStage::AutoReview,
            ReviewWait::AutoReview,
        ),
        (
            beale_contracts::v1::ReviewStage::Guardian,
            ReviewWait::Guardian,
        ),
        (
            beale_contracts::v1::ReviewStage::Unspecified,
            ReviewWait::Pending,
        ),
    ] {
        Journal::review_stage(&f.proxy.journal.db, &f.assignment, "tool-example", stage).unwrap();
        let activity = observe(&f, now());
        assert_eq!(activity.phase, Phase::Review);
        assert_eq!(activity.review_wait, Some(expected));
        assert_eq!(activity.active_tool.as_deref(), Some("bash"));
        assert_eq!(activity.provider_wait, None);
        assert!(
            !serde_json::to_string(&activity)
                .unwrap()
                .contains("echo example")
        );
    }
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, "tool-example", false).unwrap();
    assert_eq!(observe(&f, now()).review_wait, None);
    f.proxy
        .journal
        .execute(
            &f.assignment.runner_id,
            context,
            GuestTask::Tool {
                call: if let Request::CallTool(op) = &request {
                    op.payload.call.clone()
                } else {
                    unreachable!()
                },
            },
            "example-scope",
            now(),
        )
        .unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::ToolExecution);
    assert_eq!(activity.active_tool.as_deref(), Some("bash"));
    let mut terminal = agent(&f);
    terminal.status = AgentStatus::Completed;
    let activity = f
        .proxy
        .journal
        .worker_activity(
            &f.assignment.workspace_id,
            &f.assignment.session_id,
            &terminal,
            now(),
        )
        .unwrap();
    assert_eq!(activity.phase, Phase::Completed);
    assert_eq!(activity.active_tool, None);
    assert_eq!(activity.review_wait, None);
    assert_eq!(activity.provider_wait, None);
    f.cleanup();
}

#[test]
fn accepted_progress_is_host_timestamped_and_replay_does_not_refresh_it() {
    let f = Fixture::new(FakeBackend::default());
    let time = now();
    let request = Request::Progress(Operation {
        context: f.context("progress-example"),
        payload: ProgressUpdate {
            sequence: 1,
            event: Progress::Commentary {
                text: "Example progress".into(),
            },
        },
    });
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, time)
        .unwrap();
    let Request::Progress(operation) = &request else {
        unreachable!()
    };
    f.proxy
        .journal
        .progress(
            &f.assignment.runner_id,
            context,
            &operation.payload,
            time + 1,
        )
        .unwrap();
    assert_eq!(observe(&f, time + 2).last_progress_at_ms, Some(time + 1));
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, context, &request, time + 200)
            .unwrap(),
        Begin::Replay(_)
    ));
    assert_eq!(observe(&f, time + 201).last_progress_at_ms, Some(time + 1));
    f.cleanup();
}

#[test]
fn scope_checks_and_expired_leases_never_expose_another_agents_activity_or_live_waits() {
    let f = Fixture::new(FakeBackend::default());
    let time = now();
    let request = f.tool();
    f.proxy
        .journal
        .begin(&f.principal, context(&request).unwrap(), &request, time)
        .unwrap();
    for (workspace, session, id) in [
        (
            "other-workspace-example",
            "session-example",
            "agent-example",
        ),
        (
            "workspace-example",
            "other-session-example",
            "agent-example",
        ),
        (
            "workspace-example",
            "session-example",
            "other-agent-example",
        ),
    ] {
        let mut subject = agent(&f);
        subject.id = id.into();
        assert!(
            f.proxy
                .journal
                .worker_activity(workspace, session, &subject, time)
                .is_err()
        );
    }
    let expired = observe(&f, f.assignment.lease_expires_at_ms + 1);
    assert_eq!(expired.phase, Phase::Recovering);
    assert!(expired.stale);
    assert_eq!(expired.active_tool, None);
    assert_eq!(expired.review_wait, None);
    assert_eq!(expired.provider_wait, None);
    assert_eq!(expired.last_progress_at_ms, Some(time));
    f.cleanup();
}

#[test]
fn replacement_leases_reject_late_review_observers_and_keep_historical_times() {
    let f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    f.proxy
        .journal
        .begin(&f.principal, context(&request).unwrap(), &request, now())
        .unwrap();
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, "tool-example", true).unwrap();
    Journal::review_stage(
        &f.proxy.journal.db,
        &f.assignment,
        "tool-example",
        beale_contracts::v1::ReviewStage::AutoReview,
    )
    .unwrap();
    let before = observe(&f, now());
    f.proxy.journal.fence(&f.assignment.lease, now()).unwrap();
    Journal::timing_phase(
        &f.proxy.journal.db,
        &f.assignment,
        "tool-example",
        Some(beale_contracts::timing::Phase::Guardian),
    )
    .unwrap();
    Journal::review_stage(
        &f.proxy.journal.db,
        &f.assignment,
        "tool-example",
        beale_contracts::v1::ReviewStage::Guardian,
    )
    .unwrap();
    let after = observe(&f, now());
    assert_eq!(after.phase, Phase::Recovering);
    assert!(after.stale);
    assert_eq!(after.review_wait, None);
    assert_eq!(after.last_progress_at_ms, before.last_progress_at_ms);
    let timing = after.wait_timings.unwrap();
    assert!(timing.interrupted);
    assert!(timing.current_phase.is_none());
    assert!(
        !timing
            .elapsed_ms
            .contains_key(&beale_contracts::timing::Phase::Guardian)
    );
    f.cleanup();
}

#[test]
fn queued_missing_and_legacy_observations_keep_unknown_timestamps_explicit() {
    let f = Fixture::new(FakeBackend::default());
    let mut queued = agent(&f);
    queued.assignment_id = "not-dispatched-example".into();
    queued.status = AgentStatus::Queued;
    let activity = f
        .proxy
        .journal
        .worker_activity(
            &f.assignment.workspace_id,
            &f.assignment.session_id,
            &queued,
            now(),
        )
        .unwrap();
    assert_eq!(activity.phase, Phase::Queued);
    assert_eq!(activity.last_progress_at_ms, None);
    assert!(!activity.stale);
    queued.status = AgentStatus::Running;
    let activity = f
        .proxy
        .journal
        .worker_activity(
            &f.assignment.workspace_id,
            &f.assignment.session_id,
            &queued,
            now(),
        )
        .unwrap();
    assert_eq!(activity.phase, Phase::Unknown);
    assert!(activity.stale);
    assert_eq!(observe(&f, now()).last_progress_at_ms, None);
    f.cleanup();
}

#[test]
fn restart_recovery_clears_live_provider_wait_without_inventing_a_completion_time() {
    let f = Fixture::new(FakeBackend::default());
    let request = f.infer();
    let time = now();
    f.proxy
        .journal
        .begin(&f.principal, context(&request).unwrap(), &request, time)
        .unwrap();
    Journal::open(f.proxy.journal.db.clone()).unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::Recovering);
    assert!(activity.stale);
    assert_eq!(activity.provider_wait, None);
    assert_eq!(activity.last_inference_completed_at_ms, None);
    assert_eq!(activity.last_inference_at_ms, Some(time));
    f.cleanup();
}

#[test]
fn waiting_for_operator_is_distinct_from_review_and_clears_when_the_tool_finishes() {
    let f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, now())
        .unwrap();
    f.proxy.journal.db.with_connection(|db| {
        db.execute("UPDATE runner_operations SET state='waiting_user' WHERE assignment_id=?1 AND id=?2", beale_storage::rusqlite::params![f.assignment.lease.assignment_id,context.operation_id])?;
        Ok(())
    }).unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::WaitingUser);
    assert_eq!(activity.review_wait, Some(ReviewWait::Operator));
    assert_eq!(activity.active_tool.as_deref(), Some("bash"));
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_operations SET state='running' WHERE assignment_id=?1 AND id=?2",
                beale_storage::rusqlite::params![
                    f.assignment.lease.assignment_id,
                    context.operation_id
                ],
            )?;
            Ok(())
        })
        .unwrap();
    f.proxy
        .journal
        .commit(
            &f.assignment.runner_id,
            context,
            0,
            &Response::ToolResult(ToolResult {
                model_output: "Example result".into(),
                is_error: false,
                review_unavailable: false,
                committed_operations: vec![],
            }),
            now(),
        )
        .unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::Ready);
    assert_eq!(activity.review_wait, None);
    assert_eq!(activity.active_tool, None);
    f.cleanup();
}

#[test]
fn review_questions_override_reviewer_metadata_without_changing_receipt_state() {
    let f = Fixture::new(FakeBackend::default());
    crate::questions::migrate(&f.proxy.journal.db).unwrap();
    let request = f.tool();
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, now())
        .unwrap();
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, "tool-example", true).unwrap();
    Journal::review_stage(
        &f.proxy.journal.db,
        &f.assignment,
        "tool-example",
        beale_contracts::v1::ReviewStage::Guardian,
    )
    .unwrap();
    let time = now();
    f.proxy.journal.db.with_connection(|db| {
        let document = json!({"question":{"id":"question-example","session_id":f.assignment.session_id,"agent_role":"worker","kind":"review","draft":{"question":"Example approval?","options":["Allow","Deny"]},"action":"Example action"},"assignment_id":f.assignment.lease.assignment_id,"turn_id":null}).to_string();
        db.execute("INSERT INTO session_questions(id,session_id,workspace_id,operation_id,assignment_id,document,created_ms) VALUES('question-example',?1,?2,?3,?4,?5,?6)", beale_storage::rusqlite::params![f.assignment.session_id,f.assignment.workspace_id,context.operation_id,f.assignment.lease.assignment_id,document,i64::try_from(time)?])?;
        Ok(())
    }).unwrap();
    let activity = observe(&f, time);
    assert_eq!(activity.phase, Phase::WaitingUser);
    assert_eq!(activity.review_wait, Some(ReviewWait::Operator));
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_questions SET delegated_at_ms=?1 WHERE id='question-example'",
                [i64::try_from(time + 1)?],
            )?;
            Ok(())
        })
        .unwrap();
    let activity = observe(&f, time + 2);
    assert_eq!(activity.phase, Phase::Review);
    assert_eq!(activity.review_wait, Some(ReviewWait::Guardian));
    assert_eq!(activity.last_progress_at_ms, Some(time + 1));
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_questions SET answer='{}' WHERE id='question-example'",
                [],
            )?;
            let receipt: String = db.query_row(
                "SELECT state FROM runner_operations WHERE assignment_id=?1 AND id=?2",
                beale_storage::rusqlite::params![
                    f.assignment.lease.assignment_id,
                    context.operation_id
                ],
                |row| row.get(0),
            )?;
            assert_eq!(receipt, "reviewing");
            Ok(())
        })
        .unwrap();
    assert_eq!(observe(&f, now()).phase, Phase::Review);
    assert_eq!(observe(&f, now()).review_wait, Some(ReviewWait::Guardian));
    f.cleanup();
}

#[test]
fn multi_step_artifact_transfer_remains_an_active_tool_until_its_result_commits() {
    let f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    let context = context(&request).unwrap();
    f.proxy
        .journal
        .begin(&f.principal, context, &request, now())
        .unwrap();
    let response = Response::ArtifactTransfer(beale_contracts::swarm::artifacts::Transfer {
        id: "transfer-example".into(),
        operation_id: context.operation_id.clone(),
        upload: true,
        path: "artifacts/example.txt".into(),
    });
    f.proxy
        .journal
        .commit(&f.assignment.runner_id, context, 0, &response, now())
        .unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::ToolExecution);
    assert_eq!(activity.active_tool.as_deref(), Some("bash"));
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            super::super::journal::put_response(
                db,
                context,
                0,
                &Response::ToolResult(ToolResult {
                    model_output: "Example artifact accepted".into(),
                    is_error: false,
                    review_unavailable: false,
                    committed_operations: vec![],
                }),
                "committed",
                now(),
            )
        })
        .unwrap();
    let activity = observe(&f, now());
    assert_eq!(activity.phase, Phase::Ready);
    assert_eq!(activity.active_tool, None);
    f.cleanup();
}
