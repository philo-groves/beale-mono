use super::*;

fn interrupt(f: &Fixture, coordinator: &Assignment, ending: Ending) {
    let mut saved = f.assignment(&coordinator.lease.assignment_id);
    saved.runner_id = crate::runner::HOST_RUNNER.into();
    saved.checkpoint.revision += 1;
    saved.checkpoint.state.context_compactions = 8;
    saved
        .checkpoint
        .state
        .finish(ending, "Synthetic provider failure".into());
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET runner_id=?2,document=?3,completed=1 WHERE id=?1",
                params![
                    saved.lease.assignment_id,
                    saved.runner_id,
                    serde_json::to_string(&saved)?
                ],
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn coordinator_recovery_keeps_identity_and_cancelled_children_and_wakes_lead_once() {
    let (f, root, coordinator) = super::goal::fixture().await;
    let child: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator,
                "child-recovery-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Synthetic independent task"}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service
        .store
        .cancel(&root.lease.assignment_id, &coordinator.agent_id, &child.id)
        .unwrap();
    interrupt(&f, &coordinator, Ending::Interrupted);
    assert!(
        f.service
            .recover_coordinator(&root.lease.assignment_id)
            .unwrap()
    );
    let restored = f.assignment(&coordinator.lease.assignment_id);
    assert_eq!(restored.agent_id, coordinator.agent_id);
    assert_eq!(restored.lease.epoch, coordinator.lease.epoch + 1);
    assert!(matches!(
        restored.checkpoint.state.phase,
        Phase::Infer { .. }
    ));
    assert_eq!(restored.checkpoint.state.context_compactions, 0);
    assert!(
        f.service
            .store
            .get(&root.lease.assignment_id)
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .cancel_requested
    );
    assert!(
        !f.service
            .recover_coordinator(&root.lease.assignment_id)
            .unwrap()
    );
    let event = f.service.coordination_event(&root).unwrap().unwrap();
    assert_eq!(event["event"], "coordinator_recovered");
    assert!(f.service.coordination_event(&root).unwrap().is_none());
}

#[tokio::test]
async fn coordinator_recovery_never_reopens_review_holds_user_stops_or_unknown_effects() {
    for ending in [
        Ending::Stopped,
        Ending::Safeguard,
        Ending::ReviewUnavailable,
        Ending::Interrupted,
    ] {
        let (f, root, coordinator) = super::goal::fixture().await;
        interrupt(&f, &coordinator, ending);
        if ending == Ending::Interrupted {
            f.service.db.with_connection(|db| {
                db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'pending-effect-example',0,'call_tool','example','reviewing','{}')",[&coordinator.lease.assignment_id])?;
                Ok(())
            }).unwrap();
        }
        assert!(
            !f.service
                .recover_coordinator(&root.lease.assignment_id)
                .unwrap()
        );
        assert!(matches!(
            f.assignment(&coordinator.lease.assignment_id)
                .checkpoint
                .state
                .phase,
            Phase::Done { .. }
        ));
    }
    let (f, root, coordinator) = super::goal::fixture().await;
    interrupt(&f, &coordinator, Ending::Interrupted);
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET stopped=1 WHERE session_key=?1",
                [&root.session_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        !f.service
            .recover_coordinator(&root.lease.assignment_id)
            .unwrap()
    );
}

#[tokio::test]
async fn coordinator_is_not_recovered_after_lead_finishes_and_cancellation_keeps_actor() {
    let (f, root, coordinator) = super::goal::fixture().await;
    let run_id = &root.lease.assignment_id;
    interrupt(&f, &coordinator, Ending::Interrupted);
    f.complete(&root.lease.assignment_id, Ending::Answer);
    assert!(!f.service.recover_coordinator(run_id).unwrap());
    f.service
        .store
        .observe(
            run_id,
            &root.agent_id,
            Some(Outcome {
                ending: Ending::Answer,
                answer: "Synthetic wrap-up".into(),
            }),
            false,
        )
        .unwrap();
    assert!(!f.service.recover_coordinator(run_id).unwrap());
    f.service
        .store
        .cancel(run_id, &root.agent_id, &coordinator.agent_id)
        .unwrap();
    let run = f.service.store.get(run_id).unwrap();
    let answer = f
        .service
        .cancellation_answer(
            &run,
            run.agent(&coordinator.agent_id).unwrap(),
            "Stopped by user".into(),
        )
        .unwrap();
    assert!(answer.contains("agent main"));
    assert!(!answer.contains("Stopped by user"));
}

#[tokio::test]
async fn coordinator_recovery_budget_survives_repeated_failures() {
    let (f, root, coordinator) = super::goal::fixture().await;
    for _ in 0..3 {
        interrupt(&f, &coordinator, Ending::Interrupted);
        assert!(
            f.service
                .recover_coordinator(&root.lease.assignment_id)
                .unwrap()
        );
    }
    interrupt(&f, &coordinator, Ending::Interrupted);
    assert!(
        !f.service
            .recover_coordinator(&root.lease.assignment_id)
            .unwrap()
    );
}

#[tokio::test]
async fn uncertain_coordinator_wakes_lead_without_clearing_unknown_effects() {
    let (f, root, coordinator) = super::goal::fixture().await;
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'unknown-effect-example',0,'call_tool','example','indeterminate','{}')",[&coordinator.lease.assignment_id])?;
        Ok(())
    }).unwrap();
    f.service
        .store
        .observe(&root.lease.assignment_id, &coordinator.agent_id, None, true)
        .unwrap();
    assert!(
        !f.service
            .recover_coordinator(&root.lease.assignment_id)
            .unwrap()
    );
    let event = f.service.coordination_event(&root).unwrap().unwrap();
    assert_eq!(event["event"], "coordinator_blocked");
    assert_eq!(event["recovery_attempted"], false);
    assert!(f.service.coordination_event(&root).unwrap().is_none());
    let state: String = f.service.db.with_connection(|db| Ok(db.query_row("SELECT state FROM runner_operations WHERE assignment_id=?1 AND id='unknown-effect-example'",[&coordinator.lease.assignment_id],|r|r.get(0))?)).unwrap();
    assert_eq!(state, "indeterminate");
}
