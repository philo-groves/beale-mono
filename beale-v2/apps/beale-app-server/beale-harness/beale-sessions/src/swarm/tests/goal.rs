use super::*;

pub(super) async fn fixture() -> (Fixture, Assignment, Assignment) {
    let f = Fixture::new().await;
    crate::recovery::migrate(&f.service.db).unwrap();
    beale_goals::migrate(&f.service.db).unwrap();
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service.db.with_connection(|db| {
        db.execute("UPDATE session_compute SET document=?2 WHERE session_id=?1",
            params![f.root.session_id, serde_json::to_string(&compute)?])?;
        let request = beale_contracts::v1::SubmitSessionTurnRequest {
            goal_mode: true, prompt: "Complete the synthetic objective.".into(), ..Default::default()
        }.encode_to_vec();
        db.execute("INSERT INTO session_recovery(id,session_key,request,current) VALUES('goal-example',?1,?2,?2)",
            params![f.root.session_id, request])?;
        Ok(())
    }).unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "goal-example.1".into();
    root.agent_id = "main-goal-example".into();
    root.role = "main".into();
    root.checkpoint.revision = 0;
    root.features.push(FeatureBinding {
        id: beale_goals::FEATURE_ID.into(),
        guidance: beale_goals::PROMPT_EXTENSION.into(),
        subagents: false,
    });
    let run = f
        .service
        .start(
            root.clone(),
            profile(),
            FlowId::orchestrated(),
            "Example goal".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    root = f.assignment(&root.lease.assignment_id);
    root.runner_id = crate::runner::HOST_RUNNER.into();
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET runner_id=?2,document=?3 WHERE id=?1",
                params![
                    root.lease.assignment_id,
                    root.runner_id,
                    serde_json::to_string(&root)?
                ],
            )?;
            Ok(())
        })
        .unwrap();
    let coordinator = f.assignment(&run.agents[1].assignment_id);
    (f, root, coordinator)
}

fn receipt(f: &Fixture, root: &Assignment, id: &str, state: &str, error: bool) {
    let request = Request::CallTool(Operation {
        context: OperationContext {
            lease: root.lease.clone(),
            operation_id: id.into(),
            config_revision: root.config_revision,
        },
        payload: beale_contracts::agent_state::PendingCall::new(
            beale_contracts::inference::InferenceCall {
                id: id.into(),
                name: beale_goals::TOOL_NAME.into(),
                arguments: if state == "waiting_on_external_state" {
                    json!({"state":state,"required_state":"Example external input"}).to_string()
                } else {
                    json!({"state":state}).to_string()
                },
            },
        ),
    });
    let response = Response::ToolResult(ToolResult {
        model_output: "Example receipt".into(),
        is_error: error,
        review_unavailable: false,
        committed_operations: vec![id.into()],
    });
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request,response,started_at_ms)
            VALUES(?1,?2,0,'call_tool','example','committed',?3,?4,?5)",
            params![root.lease.assignment_id, id, serde_json::to_string(&request)?, serde_json::to_string(&response)?, crate::time_limit::now_ms()])?;
        Ok(())
    }).unwrap();
}

fn join(f: &Fixture, root: &Assignment) {
    f.complete(&root.lease.assignment_id, Ending::Answer);
    f.service
        .store
        .observe(
            &root.lease.assignment_id,
            &root.agent_id,
            Some(Outcome {
                ending: Ending::Answer,
                answer: "Synthetic result".into(),
            }),
            false,
        )
        .unwrap();
}

#[tokio::test]
async fn lead_goal_continuation_honors_successful_signals_and_fresh_boundaries() {
    let (f, root, _) = fixture().await;
    assert!(f.service.answer_continuation(&root).unwrap().is_some());
    receipt(&f, &root, "invalid-example", "achieved", true);
    assert!(f.service.answer_continuation(&root).unwrap().is_some());
    receipt(&f, &root, "continue-example", "continue", false);
    assert!(f.service.answer_continuation(&root).unwrap().is_some());
    receipt(
        &f,
        &root,
        "wait-example",
        "waiting_on_external_state",
        false,
    );
    assert!(f.service.answer_continuation(&root).unwrap().is_none());
    receipt(&f, &root, "achieved-example", "achieved", false);
    assert!(f.service.answer_continuation(&root).unwrap().is_none());
    join(&f, &root);
    assert!(!recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap());
}

#[tokio::test]
async fn joining_lead_recovery_is_atomic_idempotent_and_preserves_descendants() {
    let (f, root, coordinator) = fixture().await;
    let child: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator,
                "child-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Independent example task"}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service.tick().await.unwrap();
    receipt(&f, &root, "continue-example", "continue", false);
    join(&f, &root);
    let before = f.service.get(&root.lease.assignment_id).unwrap();
    let prior = f.assignment(&root.lease.assignment_id);
    let worker = f.assignment(&child.assignment_id);
    assert!(recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap());
    assert!(!recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap());
    let after = f.service.get(&root.lease.assignment_id).unwrap();
    assert_eq!(&before.agents[1..], &after.agents[1..]);
    assert_eq!(worker, f.assignment(&child.assignment_id));
    assert_eq!(coordinator, f.assignment(&coordinator.lease.assignment_id));
    let recovered = f.assignment(&root.lease.assignment_id);
    assert_eq!(recovered.lease.epoch, prior.lease.epoch + 1);
    assert_eq!(recovered.checkpoint.revision, prior.checkpoint.revision + 1);
    assert_eq!(
        recovered.checkpoint.state.completed,
        prior.checkpoint.state.completed
    );
    assert_eq!(
        recovered.checkpoint.state.input[..prior.checkpoint.state.input.len()],
        prior.checkpoint.state.input
    );
    assert!(matches!(
        recovered.checkpoint.state.phase,
        Phase::Infer { .. }
    ));
    assert_eq!(after.agents[0].status, AgentStatus::Running);
    assert!(
        f.service
            .tool(&root, "stale-example", beale_swarm::STATUS, json!({}))
            .is_err()
    );
    assert!(after.agents[0].outcome.is_none());
    assert_eq!(
        f.service
            .db
            .with_connection(|db| super::super::goal::boundaries(db, &root.lease.assignment_id))
            .unwrap()
            .0,
        1
    );
    // A stale observation from the pre-upgrade host repairs lineage only.
    f.service
        .store
        .observe(
            &root.lease.assignment_id,
            &root.agent_id,
            before.agents[0].outcome.clone(),
            false,
        )
        .unwrap();
    assert!(recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap());
    assert_eq!(recovered, f.assignment(&root.lease.assignment_id));
    // A later final signal must not be hidden by the earlier continue receipt.
    receipt(&f, &recovered, "finish-example", "achieved", false);
    assert!(f.service.answer_continuation(&recovered).unwrap().is_none());
}

#[tokio::test]
async fn continued_answers_and_recovery_share_the_goal_budget() {
    let (f, root, _) = fixture().await;
    f.service.db.with_connection(|db| {
        let request = beale_contracts::v1::SubmitSessionTurnRequest {
            goal_mode: true, goal_max_turns: 3, ..Default::default()
        }.encode_to_vec();
        db.execute("UPDATE session_recovery SET current=?1", [request])?;
        let response = Response::Inference(InferenceResult::Completed {
            continue_after_answer: Some("Continue the synthetic objective.".into()),
            text: "Example progress".into(), calls: vec![], continuation: vec![],
            reasoning_summaries: vec![], usage: None,
        });
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request,response)
            VALUES(?1,'progress-example',0,'infer','example','committed','',?2)",
            params![root.lease.assignment_id, serde_json::to_string(&response)?])?;
        Ok(())
    }).unwrap();
    assert!(f.service.answer_continuation(&root).unwrap().is_some());
    join(&f, &root);
    // Recovery is also part of the normal scheduler, without an operator action.
    f.service.tick().await.unwrap();
    let recovered = f.assignment(&root.lease.assignment_id);
    assert!(matches!(
        recovered.checkpoint.state.phase,
        Phase::Infer { .. }
    ));
    assert!(f.service.answer_continuation(&recovered).unwrap().is_none());
    assert_eq!(
        f.service
            .db
            .with_connection(|db| super::super::goal::boundaries(db, &root.lease.assignment_id))
            .unwrap()
            .0,
        2
    );
    join(&f, &root);
    assert!(!recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap());
    // An unregistered single-agent assignment must not enter swarm policy.
    let mut unrelated = root.clone();
    unrelated.lease.assignment_id = "unregistered-example".into();
    assert!(f.service.answer_continuation(&unrelated).unwrap().is_none());
}

#[tokio::test]
async fn resumed_user_goal_can_continue_before_its_status_is_committed() {
    let (f, root, _) = fixture().await;
    for status in [
        beale_contracts::v1::GoalStatus::Paused,
        beale_contracts::v1::GoalStatus::Waiting,
    ] {
        f.service.db.with_connection(|db| {
            db.execute("INSERT OR REPLACE INTO session_goals(session_id,objective,status,turns_used,required_state,max_turns,max_duration_minutes,active_ms)
                VALUES(?1,'Example objective',?2,1,'',0,0,1)", params![root.session_id, status as i32])?;
            db.execute("UPDATE session_recovery SET automatic=0", [])?;
            Ok(())
        }).unwrap();
        assert!(f.service.answer_continuation(&root).unwrap().is_some());
        f.service
            .db
            .with_connection(|db| {
                db.execute("UPDATE session_recovery SET automatic=1", [])?;
                Ok(())
            })
            .unwrap();
        assert!(f.service.answer_continuation(&root).unwrap().is_none());
    }
}

#[tokio::test]
async fn joining_lead_recovery_refuses_stopped_limited_uncertain_and_guest_work() {
    for condition in [
        "stopped",
        "deadline",
        "turn_limit",
        "duration_limit",
        "unresolved",
        "guest",
        "interrupted",
        "archived",
        "disabled",
    ] {
        let (f, root, _) = fixture().await;
        join(&f, &root);
        f.service.db.with_connection(|db| {
            match condition {
                "stopped" => { db.execute("UPDATE session_recovery SET stopped=1", [])?; }
                "deadline" => { db.execute("INSERT INTO session_time_limits VALUES(?1,1,2)", [&root.session_id])?; }
                "turn_limit" | "duration_limit" => {
                    let request = beale_contracts::v1::SubmitSessionTurnRequest {
                        goal_mode: true, goal_max_turns: u64::from(condition == "turn_limit"),
                        goal_max_duration_minutes: u64::from(condition == "duration_limit"), ..Default::default()
                    }.encode_to_vec();
                    db.execute("UPDATE session_recovery SET current=?1", [request])?;
                }
                "unresolved" => { db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'pending-example',0,'call_tool','example','indeterminate','')", [&root.lease.assignment_id])?; }
                "guest" => { db.execute("UPDATE runner_assignments SET document=json_set(document,'$.runner_id','runner-example') WHERE id=?1", [&root.lease.assignment_id])?; }
                "interrupted" => { db.execute("UPDATE runner_assignments SET document=json_set(document,'$.checkpoint.state.phase.ending','interrupted') WHERE id=?1", [&root.lease.assignment_id])?; }
                "archived" => { db.execute("UPDATE sessions SET archived_at_ms=1 WHERE id=?1", [&root.session_id])?; }
                _ => {}
            }
            Ok(())
        }).unwrap();
        if condition == "duration_limit" {
            receipt(&f, &root, "old-example", "continue", false);
            f.service
                .db
                .with_connection(|db| {
                    db.execute(
                        "UPDATE runner_operations SET started_at_ms=1 WHERE assignment_id=?1",
                        [&root.lease.assignment_id],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        if condition == "disabled" {
            f.service
                .db
                .set_feature_enabled(beale_swarm::FEATURE_ID, false)
                .unwrap();
        }
        let prior = f.assignment(&root.lease.assignment_id);
        assert!(
            !recover_joining_lead(&f.service.db, &root.lease.assignment_id).unwrap(),
            "{condition}"
        );
        assert_eq!(prior, f.assignment(&root.lease.assignment_id));
    }
}
