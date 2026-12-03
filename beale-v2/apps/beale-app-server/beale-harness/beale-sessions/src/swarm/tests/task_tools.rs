use super::*;

fn call<T: serde::de::DeserializeOwned>(
    f: &Fixture,
    operation: &str,
    name: &str,
    input: impl serde::Serialize,
) -> T {
    serde_json::from_value(
        f.service
            .tool(
                &f.root,
                operation,
                name,
                serde_json::to_value(input).unwrap(),
            )
            .unwrap(),
    )
    .unwrap()
}
fn decide(task: &Task, decision: DecisionKind) -> DecideTask {
    DecideTask {
        task_id: task.id.clone(),
        expected_revision: task.revision,
        decision,
        reason: "The recorded synthetic evidence meets the stated condition.".into(),
        evidence_refs: vec!["artifact-example".into()],
    }
}
fn query(task_id: &str) -> TaskQuery {
    TaskQuery {
        task_id: task_id.into(),
        after_id: String::new(),
        limit: 5,
    }
}

#[tokio::test]
async fn split_task_tools_bind_their_action_and_replay_assessments() {
    let f = Fixture::new().await;
    let task = create(&f, "split-tools-example", Priority::Normal, vec![]);
    let request = json!({"task_id":task.id,"expected_revision":task.revision,"reason":"Synthetic prerequisite was removed.","evidence_refs":[]});
    assert!(
        f.service
            .tool(
                &f.root,
                "premature-complete",
                beale_swarm::TASK_COMPLETE,
                request.clone()
            )
            .is_err()
    );
    let mut ambiguous = request.clone();
    ambiguous["decision"] = json!("complete");
    assert!(
        f.service
            .tool(
                &f.root,
                "ambiguous",
                beale_swarm::TASK_INVALIDATE,
                ambiguous
            )
            .is_err()
    );
    let result: DecisionResult = call(
        &f,
        "invalidate-split",
        beale_swarm::TASK_INVALIDATE,
        request.clone(),
    );
    assert_eq!(result.task.status, TaskStatus::Invalidated);
    let replay = restart(&f)
        .tool(
            &f.root,
            "invalidate-split",
            beale_swarm::TASK_INVALIDATE,
            request.clone(),
        )
        .unwrap();
    assert_eq!(serde_json::to_value(&result).unwrap(), replay);
    assert!(
        f.service
            .tool(
                &f.root,
                "invalidate-split",
                beale_swarm::TASK_COMPLETE,
                request
            )
            .is_err()
    );
    assert!(
        f.service
            .tool(
                &f.root,
                "empty-status",
                beale_swarm::TASK_STATUS,
                serde_json::to_value(query("")).unwrap()
            )
            .is_err()
    );
    let list: TaskObservation = call(
        &f,
        "list-split",
        beale_swarm::TASK_LIST,
        json!({"after_id":"","limit":5}),
    );
    assert!(matches!(list, TaskObservation::List { .. }));
    assert!(
        f.service
            .tool(
                &f.root,
                "bad-list",
                beale_swarm::TASK_LIST,
                json!({"task_id":task.id,"after_id":"","limit":5})
            )
            .is_err()
    );
}

#[tokio::test]
async fn tools_create_queue_inspect_and_assess_without_dispatching_in_the_tool() {
    let f = Fixture::with_limit(2).await;
    let seed = create(&f, "seed", Priority::Normal, vec![]);
    let task: Task = call(&f, "create-tool", beale_swarm::TASK_CREATE, &seed.spec);
    assert_eq!(
        task.origin,
        Origin::Agent {
            run_id: f.root.lease.assignment_id.clone(),
            agent_id: f.root.agent_id.clone()
        }
    );
    let replay: Task = call(&f, "create-tool", beale_swarm::TASK_CREATE, &seed.spec);
    assert_eq!(task, replay);
    let admitted: Admission = call(&f, "queue-tool", beale_swarm::TASK_QUEUE, request(&task));
    assert!(!observed(&f, &admitted));
    let premature = decide(&admitted.task, DecisionKind::Complete);
    assert!(
        f.service
            .tool(
                &f.root,
                "premature",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(premature).unwrap()
            )
            .is_err()
    );
    f.service.tick().await.unwrap();
    assert!(observed(&f, &admitted));
    let child = f.assignment(&admitted.agent.assignment_id);
    assert!(
        child
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::TASK_COMPLETE)
    );
    assert!(admitted.agent.task.contains(&task.id));
    let reopened = restart(&f);
    let replay: Admission = serde_json::from_value(
        reopened
            .tool(
                &f.root,
                "queue-tool",
                beale_swarm::TASK_QUEUE,
                serde_json::to_value(request(&task)).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(replay.attempt.id, admitted.attempt.id);
    f.complete(&admitted.agent.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    let observation: TaskObservation =
        call(&f, "status", beale_swarm::TASK_STATUS, query(&task.id));
    let TaskObservation::Detail {
        task: saved,
        attempts,
        decision,
        ..
    } = observation
    else {
        panic!("expected detail")
    };
    assert_eq!(saved.status, TaskStatus::Blocked);
    assert_eq!(attempts[0].attempt.status, AttemptStatus::Completed);
    assert_eq!(
        attempts[0].outcome.as_ref().unwrap().answer,
        "Synthetic result"
    );
    assert!(decision.is_none());
    let assessment = decide(&saved, DecisionKind::Complete);
    let done: DecisionResult = call(&f, "assess", beale_swarm::TASK_DECIDE, &assessment);
    assert_eq!(done.task.status, TaskStatus::Completed);
    assert_eq!(
        done.decision.request.evidence_refs,
        vec!["artifact-example"]
    );
    let replay: DecisionResult = serde_json::from_value(
        restart(&f)
            .tool(
                &f.root,
                "assess",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(&assessment).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(replay, done);
    let mut changed = assessment;
    changed.reason = "A different assessment.".into();
    assert!(
        f.service
            .tool(
                &f.root,
                "assess",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(changed).unwrap()
            )
            .is_err()
    );
}

#[tokio::test]
async fn queued_invalidation_survives_lost_ack_and_never_launches() {
    let f = Fixture::with_limit(1).await;
    let task = create(&f, "queued", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "queued");
    let assessment = decide(&current(&f, &task), DecisionKind::Invalidate);
    let pending: DecisionResult = call(&f, "invalidate", beale_swarm::TASK_DECIDE, &assessment);
    assert_eq!(pending.task.status, TaskStatus::Blocked);
    assert!(!observed(&f, &admitted));
    let reopened = restart(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    let replay: DecisionResult = serde_json::from_value(
        reopened
            .tool(
                &f.root,
                "invalidate",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(&assessment).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(replay.task.status, TaskStatus::Invalidated);
    assert_eq!(replay.decision, pending.decision);
    assert!(!observed(&f, &admitted));
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()[0]
            .status,
        AttemptStatus::Cancelled
    );
    assert!(
        f.service
            .queue_task(
                &f.root.lease.assignment_id,
                &f.root.agent_id,
                "replacement",
                &request(&replay.task)
            )
            .is_err()
    );
}

#[tokio::test]
async fn uncertain_invalidation_keeps_capacity_until_known_stop_after_restart() {
    let f = Fixture::with_limit(2).await;
    let task = create(&f, "active", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "active");
    f.service.tick().await.unwrap();
    let mut expired = f.assignment(&admitted.agent.assignment_id);
    expired.lease_expires_at_ms = 1;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![
                    expired.lease.assignment_id,
                    serde_json::to_string(&expired)?
                ],
            )?;
            Ok(())
        })
        .unwrap();
    f.service.tick().await.unwrap();
    let assessment = decide(&current(&f, &task), DecisionKind::Invalidate);
    let pending: DecisionResult = call(&f, "invalidate", beale_swarm::TASK_DECIDE, &assessment);
    assert_eq!(pending.task.status, TaskStatus::Blocked);
    let next = create(&f, "next", Priority::Urgent, vec![]);
    let next = enqueue(&f, &next, "next");
    let reopened = restart(&f);
    reopened.tick().await.unwrap();
    assert!(!observed(&f, &next));
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()[0]
            .status,
        AttemptStatus::Uncertain
    );
    assert_eq!(current(&f, &task).status, TaskStatus::Blocked);
    f.complete(&admitted.agent.assignment_id, Ending::Stopped);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(current(&f, &task).status, TaskStatus::Invalidated);
    assert!(observed(&f, &next));
}

#[tokio::test]
async fn task_tools_reject_foreign_workspace_stale_revision_and_forged_identity() {
    let f = Fixture::new().await;
    let seed = create(&f, "seed", Priority::Normal, vec![]);
    let foreign = task_store(&f)
        .create(
            "workspace-other",
            "foreign",
            Origin::Operator,
            seed.spec.clone(),
        )
        .unwrap();
    for (name, args) in [
        (
            beale_swarm::TASK_STATUS,
            serde_json::to_value(query(&foreign.id)).unwrap(),
        ),
        (
            beale_swarm::TASK_QUEUE,
            serde_json::to_value(request(&foreign)).unwrap(),
        ),
        (
            beale_swarm::TASK_DECIDE,
            serde_json::to_value(decide(&foreign, DecisionKind::Invalidate)).unwrap(),
        ),
    ] {
        assert!(f.service.tool(&f.root, "foreign", name, args).is_err());
    }
    let mut injected = serde_json::to_value(&seed.spec).unwrap();
    injected["workspace_id"] = "workspace-other".into();
    assert!(
        f.service
            .tool(&f.root, "forged", beale_swarm::TASK_CREATE, injected)
            .is_err()
    );
    let mut stale = decide(&seed, DecisionKind::Invalidate);
    stale.expected_revision += 1;
    assert!(
        f.service
            .tool(
                &f.root,
                "stale",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(stale).unwrap()
            )
            .is_err()
    );
    let invalidated: DecisionResult = call(
        &f,
        "planned",
        beale_swarm::TASK_DECIDE,
        decide(&seed, DecisionKind::Invalidate),
    );
    assert_eq!(invalidated.task.status, TaskStatus::Invalidated);
    assert!(
        task_store(&f)
            .attempts(&seed.workspace_id, &seed.id)
            .unwrap()
            .is_empty()
    );
    let list: TaskObservation = call(
        &f,
        "list",
        beale_swarm::TASK_LIST,
        json!({"after_id":"","limit":5}),
    );
    let TaskObservation::List { tasks, .. } = list else {
        panic!("expected list")
    };
    assert_eq!(tasks.len(), 1);
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert!(
        f.service
            .tool(
                &f.root,
                "disabled",
                beale_swarm::TASK_STATUS,
                serde_json::to_value(query("")).unwrap()
            )
            .is_err()
    );
}

#[tokio::test]
async fn task_list_pages_are_fresh_and_workspace_scoped() {
    let f = Fixture::new().await;
    for index in 0..7 {
        create(&f, &format!("plan-{index}"), Priority::Normal, vec![]);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut after_id = String::new();
    loop {
        let page: TaskObservation = call(
            &f,
            "read",
            beale_swarm::TASK_LIST,
            json!({"after_id":after_id,"limit":2}),
        );
        let TaskObservation::List {
            tasks,
            next_after_id,
        } = page
        else {
            panic!("expected list")
        };
        assert!(tasks.len() <= 2);
        for task in tasks {
            assert!(seen.insert(task.id));
        }
        if let Some(cursor) = next_after_id {
            after_id = cursor;
        } else {
            break;
        }
    }
    assert_eq!(seen.len(), 7);
}

#[tokio::test]
async fn another_run_can_assess_workspace_task_and_harness_stops_its_subtree() {
    let f = Fixture::new().await;
    let task = create(&f, "shared", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "shared");
    f.service.tick().await.unwrap();
    let child = f.assignment(&admitted.agent.assignment_id);
    let grandchild = f.child(&child, "nested");
    let mut root = f.root.clone();
    root.lease.assignment_id = "other-run-example".into();
    root.agent_id = "other-root-example".into();
    root.checkpoint.revision = 0;
    f.service
        .start(
            root.clone(),
            profile(),
            FlowId::lineage(),
            "Other synthetic run".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let root = f.assignment(&root.lease.assignment_id);
    let assessment = decide(&current(&f, &task), DecisionKind::Invalidate);
    let result: DecisionResult = serde_json::from_value(
        f.service
            .tool(
                &root,
                "cross-run",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(assessment).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        result.decision.origin,
        Origin::Agent {
            run_id: root.lease.assignment_id,
            agent_id: root.agent_id
        }
    );
    let run = f.service.get(&f.root.lease.assignment_id).unwrap();
    assert!(run.agent(&admitted.agent.id).unwrap().cancel_requested);
    assert!(run.agent(&grandchild.id).unwrap().cancel_requested);
    assert!(!run.agent(&f.root.agent_id).unwrap().cancel_requested);
    f.complete(&admitted.agent.assignment_id, Ending::Stopped);
    restart(&f).tick().await.unwrap();
    assert_eq!(current(&f, &task).status, TaskStatus::Blocked);
    f.complete(&grandchild.assignment_id, Ending::Stopped);
    let reopened = restart(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(current(&f, &task).status, TaskStatus::Invalidated);
}
