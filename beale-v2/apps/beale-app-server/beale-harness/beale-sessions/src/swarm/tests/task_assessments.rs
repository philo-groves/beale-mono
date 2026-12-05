use super::*;
use beale_swarm::{store::ManualTask, tasks::TaskStore};

fn current(f: &Fixture, id: &str) -> Task {
    TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}

fn attempts(f: &Fixture, task: &Task) -> Vec<Attempt> {
    TaskStore::open(f.service.db.clone())
        .unwrap()
        .attempts(&task.workspace_id, &task.id)
        .unwrap()
}

fn assessor(f: &Fixture, run_id: &str) -> Agent {
    f.service
        .get(run_id)
        .unwrap()
        .agents
        .into_iter()
        .find(|agent| agent.role == "task-assessor")
        .unwrap()
}

async fn completed_source(f: &Fixture) -> (Task, ManualTask, Agent) {
    let _app = router(f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            f,
            "assessor-source-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert_eq!(current(f, &task.id).status, TaskStatus::Blocked);
    (task, job.clone(), assessor(f, &job.run_id))
}

#[tokio::test]
async fn assessor_is_a_context_isolated_subagent_in_the_same_task_session() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    assert_eq!(review.parent_id.as_deref(), Some(job.agent_id.as_str()));
    assert_eq!(review.status, AgentStatus::Queued);
    assert_eq!(attempts(&f, &task).len(), 1);
    assert!(
        TaskStore::open(f.service.db.clone())
            .unwrap()
            .list(&task.workspace_id, "", 100)
            .unwrap()
            .iter()
            .all(|record| !matches!(record.origin, Origin::Assessment { .. }))
    );
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    let assigned = f.assignment(&review.assignment_id);
    assert_eq!(assigned.session_id, job.session_id);
    assert_eq!(assigned.agent_id, review.id);
    assert_eq!(
        assigned.parent_agent_id.as_deref(),
        Some(job.agent_id.as_str())
    );
    assert_eq!(assigned.checkpoint.state.input.len(), 1);
    assert!(
        !assigned.checkpoint.state.input[0]
            .to_string()
            .contains("Synthetic result")
    );
    let names = assigned
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<Vec<_>>();
    for required in [
        beale_swarm::TASK_STATUS,
        beale_swarm::TASK_COMPLETE,
        beale_swarm::TASK_INVALIDATE,
    ] {
        assert!(names.contains(&required));
    }
    for irrelevant in [
        beale_swarm::TASK_CREATE,
        beale_swarm::TASK_QUEUE,
        beale_swarm::TASK_LIST,
        beale_swarm::DELEGATE,
        beale_swarm::CANCEL,
    ] {
        assert!(!names.contains(&irrelevant));
    }
}

#[tokio::test]
async fn assessor_decision_completes_source_without_another_task_or_attempt() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&review.assignment_id);
    let request = DecideTask {
        task_id: task.id.clone(),
        expected_revision: current(&f, &task.id).revision,
        decision: DecisionKind::Complete,
        reason: "Synthetic evidence satisfies the recorded criteria.".into(),
        evidence_refs: vec!["artifact:example-evidence".into()],
    };
    f.service
        .tool(
            &assignment,
            "assessor-complete-example",
            beale_swarm::TASK_COMPLETE,
            json!({"task_id":request.task_id,"expected_revision":request.expected_revision,
            "reason":request.reason,"evidence_refs":request.evidence_refs}),
        )
        .unwrap();
    f.complete(&review.assignment_id, Ending::Answer);
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Completed);
    assert_eq!(attempts(&f, &task).len(), 1);
    assert_eq!(f.service.get(&job.run_id).unwrap().agents.len(), 2);
    f.service
        .db
        .with_connection(|db| {
            let count: i64 =
                db.query_row("SELECT count(*) FROM swarm_task_continuations", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn assessor_can_invalidate_the_source_without_rescheduling_work() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&review.assignment_id);
    let saved = current(&f, &task.id);
    f.service
        .tool(
            &assignment,
            "assessor-invalidate-example",
            beale_swarm::TASK_INVALIDATE,
            json!({"task_id":task.id,"expected_revision":saved.revision,
            "reason":"The synthetic fixture was removed.",
            "evidence_refs":["artifact:example-evidence"]}),
        )
        .unwrap();
    f.complete(&review.assignment_id, Ending::Answer);
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Invalidated);
    assert_eq!(attempts(&f, &task).len(), 1);
    assert_eq!(f.service.get(&job.run_id).unwrap().agents.len(), 2);
}

#[tokio::test]
async fn assessor_feedback_resumes_the_same_worker_with_prior_conversation_after_restart() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    let worker = f.assignment(&job.run_id);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&review.assignment_id, Ending::Answer);
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    let resumed = restarted.get(&job.run_id).unwrap();
    let active = resumed.agent(&job.agent_id).unwrap();
    assert_eq!(active.status, AgentStatus::Queued);
    assert_ne!(active.assignment_id, job.run_id);
    assert_eq!(attempts(&f, &task).len(), 1);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    let next = f.assignment(&active.assignment_id);
    assert_eq!(next.agent_id, worker.agent_id);
    assert_eq!(next.session_id, worker.session_id);
    assert_eq!(next.turn_number, worker.turn_number + 1);
    assert_eq!(
        next.checkpoint.state.input[..worker.checkpoint.state.input.len()],
        worker.checkpoint.state.input
    );
    assert_eq!(
        next.checkpoint.state.input.last().unwrap(),
        &json!({"role":"user","content":"Synthetic result"})
    );
    assert_eq!(attempts(&f, &task)[0].assignment_id, active.assignment_id);
    assert_eq!(f.service.get(&job.run_id).unwrap().agents.len(), 2);
    restarted.tick().await.unwrap();
    assert_eq!(attempts(&f, &task).len(), 1);

    f.complete(&active.assignment_id, Ending::Answer);
    restarted.tick().await.unwrap();
    let run = restarted.get(&job.run_id).unwrap();
    let assessors = run
        .agents
        .iter()
        .filter(|agent| agent.role == "task-assessor")
        .collect::<Vec<_>>();
    assert_eq!(assessors.len(), 2);
    let final_review = assessors[1];
    restarted.tick().await.unwrap();
    let assigned = f.assignment(&final_review.assignment_id);
    let saved = current(&f, &task.id);
    restarted
        .tool(
            &assigned,
            "assessor-final-decision-example",
            beale_swarm::TASK_COMPLETE,
            json!({"task_id":task.id,"expected_revision":saved.revision,
            "reason":"Synthetic evidence now satisfies the criteria.",
            "evidence_refs":["artifact:example-evidence"]}),
        )
        .unwrap();
    f.complete(&final_review.assignment_id, Ending::Answer);
    restarted.tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Completed);
    assert_eq!(attempts(&f, &task).len(), 1);
}

#[tokio::test]
async fn disabled_swarm_does_not_dispatch_an_assessor_or_resume_the_worker() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&review.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    assert_eq!(attempts(&f, &task).len(), 1);
    f.service
        .db
        .with_connection(|db| {
            let count: i64 =
                db.query_row("SELECT count(*) FROM swarm_task_continuations", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        f.service.get(&job.run_id).unwrap().session_id,
        job.session_id
    );
}

#[tokio::test]
async fn failed_assessors_retry_within_the_run_then_leave_a_requeueable_task() {
    let f = Fixture::new().await;
    let (task, job, first) = completed_source(&f).await;
    let mut review = first;
    for ordinal in 1..=3 {
        f.service.tick().await.unwrap();
        f.service.tick().await.unwrap();
        assert_eq!(
            f.assignment(&review.assignment_id).session_id,
            job.session_id
        );
        f.complete(&review.assignment_id, Ending::Interrupted);
        restart_manual(&f).tick().await.unwrap();
        let run = f.service.get(&job.run_id).unwrap();
        let assessors = run
            .agents
            .iter()
            .filter(|agent| agent.role == "task-assessor")
            .collect::<Vec<_>>();
        if ordinal < 3 {
            assert_eq!(assessors.len(), ordinal + 1);
            review = (*assessors.last().unwrap()).clone();
            assert_eq!(current(&f, &task.id).status, TaskStatus::Blocked);
        } else {
            assert_eq!(assessors.len(), 3);
            assert_eq!(current(&f, &task.id).status, TaskStatus::Failed);
        }
    }
    assert_eq!(attempts(&f, &task).len(), 1);
    let failed = current(&f, &task.id);
    f.service
        .requeue_task(&client::requeue::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "assessor-failure-requeue-example".into(),
            expected_revision: failed.revision,
        })
        .await
        .unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Queued);
}

#[tokio::test]
async fn assessor_cannot_decide_another_task_and_is_retired_after_external_decision() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&review.assignment_id);
    let unrelated = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "unrelated-assessor-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    assert!(
        f.service
            .tool(
                &assignment,
                "wrong-assessor-target",
                beale_swarm::TASK_INVALIDATE,
                json!({"task_id":unrelated.id,"expected_revision":unrelated.revision,
            "reason":"Synthetic condition.","evidence_refs":[]})
            )
            .is_err()
    );
    let saved = current(&f, &task.id);
    f.service
        .tool(
            &f.root,
            "external-task-decision",
            beale_swarm::TASK_COMPLETE,
            json!({"task_id":task.id,"expected_revision":saved.revision,
            "reason":"Synthetic evidence satisfies the recorded criteria.",
            "evidence_refs":["artifact:example-evidence"]}),
        )
        .unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Completed);
    assert!(
        f.service
            .get(&job.run_id)
            .unwrap()
            .agent(&review.id)
            .unwrap()
            .cancel_requested
    );
    f.complete(&review.assignment_id, Ending::Stopped);
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(
        f.service
            .get(&job.run_id)
            .unwrap()
            .agent(&review.id)
            .unwrap()
            .status,
        AgentStatus::Cancelled
    );
    assert_eq!(attempts(&f, &task).len(), 1);
}

#[tokio::test]
async fn interrupted_assessor_scheduling_rolls_back_and_recovers_after_restart() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "assessor-rollback-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.service.db.with_connection(|db| {
        db.execute_batch("CREATE TRIGGER fail_example_assessor BEFORE INSERT ON swarm_task_assessors BEGIN SELECT RAISE(ABORT,'synthetic scheduling interruption'); END;")?;
        Ok(())
    }).unwrap();
    f.complete(&job.run_id, Ending::Answer);
    assert!(f.service.tick().await.is_err());
    assert_eq!(f.service.get(&job.run_id).unwrap().agents.len(), 1);
    assert_eq!(current(&f, &task.id).status, TaskStatus::Blocked);
    f.service
        .db
        .with_connection(|db| {
            db.execute_batch("DROP TRIGGER fail_example_assessor; DROP TABLE swarm_task_assessors; UPDATE schema_versions SET version=13 WHERE owner='beale-swarm';")?;
            Ok(())
        })
        .unwrap();
    let restarted = restart_manual(&f);
    assert_eq!(
        restarted
            .db
            .schema_version(beale_swarm::FEATURE_ID)
            .unwrap(),
        beale_swarm::store::MIGRATIONS.len() as i64
    );
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(restarted.get(&job.run_id).unwrap().agents.len(), 2);
    assert_eq!(attempts(&f, &task).len(), 1);
}

#[tokio::test]
async fn assessor_inherits_the_task_compute_cluster() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "assessor-compute-example", Priority::High);
    request.cluster_id = Some(cluster.id);
    request.spec.purpose = Purpose::Validation;
    let task = f.service.store.submit_task(&request).unwrap().task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let review = assessor(&f, &job.run_id);
    restart_manual(&f).tick().await.unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(placed_host(&f, &review.assignment_id), "remote-example");
    assert_eq!(
        f.assignment(&review.assignment_id).purpose,
        Purpose::Validation
    );
    assert_eq!(attempts(&f, &task).len(), 1);
}

#[tokio::test]
async fn delegated_task_assessor_uses_its_parent_run_and_resumes_that_worker() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let task = tasks::create(&f, "delegated-assessor-example", Priority::Normal, vec![]);
    let admitted = tasks::enqueue(&f, &task, "delegate-assessor-admit");
    f.service.tick().await.unwrap();
    f.complete(&admitted.agent.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let review = assessor(&f, &f.root.lease.assignment_id);
    assert_eq!(
        review.parent_id.as_deref(),
        Some(admitted.agent.id.as_str())
    );
    f.service.tick().await.unwrap();
    let assigned = f.assignment(&review.assignment_id);
    assert_eq!(assigned.session_id, f.root.session_id);
    assert_eq!(assigned.checkpoint.state.input.len(), 1);
    assert!(
        assigned
            .instructions
            .contains(beale_swarm::TASK_ASSESSOR_GUIDANCE)
    );
    assert!(
        !assigned
            .instructions
            .contains(beale_swarm::TASK_WORKER_GUIDANCE)
    );
    f.complete(&review.assignment_id, Ending::Answer);
    restart_manual(&f).tick().await.unwrap();
    let run = f.service.get(&f.root.lease.assignment_id).unwrap();
    let worker = run.agent(&admitted.agent.id).unwrap();
    assert_eq!(worker.status, AgentStatus::Queued);
    assert_ne!(worker.assignment_id, admitted.agent.assignment_id);
    assert_eq!(attempts(&f, &task).len(), 1);
}

#[tokio::test]
async fn cancelled_assessor_is_not_replaced_and_leaves_a_requeueable_task() {
    let f = Fixture::new().await;
    let (task, job, review) = completed_source(&f).await;
    let root = f.service.get(&job.run_id).unwrap().root_agent_id;
    f.service
        .store
        .cancel(&job.run_id, &root, &review.id)
        .unwrap();
    for _ in 0..3 {
        f.service.tick().await.unwrap();
    }
    let run = f.service.get(&job.run_id).unwrap();
    let assessors = run
        .agents
        .iter()
        .filter(|agent| agent.role == "task-assessor")
        .collect::<Vec<_>>();
    assert_eq!(assessors.len(), 1);
    assert_eq!(assessors[0].status, AgentStatus::Cancelled);
    assert_eq!(
        run.agent(&job.agent_id).unwrap().status,
        AgentStatus::Completed
    );
    let cancelled = current(&f, &task.id);
    assert_eq!(cancelled.status, TaskStatus::Cancelled);
    assert_eq!(attempts(&f, &task).len(), 1);
    f.service
        .requeue_task(&client::requeue::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "assessor-cancel-requeue-example".into(),
            expected_revision: cancelled.revision,
        })
        .await
        .unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Queued);
}

#[tokio::test]
async fn artifacts_stay_listed_after_their_worker_is_continued() {
    use beale_contracts::swarm::artifacts::client as wire;
    let f = Fixture::new().await;
    let _app = router(&f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "continued-artifact-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let worker = f.assignment(&job.run_id);
    let artifact =
        super::artifacts::publish(&f, &worker, "continued-artifact-output", true).unwrap();
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let review = assessor(&f, &job.run_id);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&review.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let continued = f.service.get(&job.run_id).unwrap();
    assert_ne!(
        continued.agent(&job.agent_id).unwrap().assignment_id,
        worker.lease.assignment_id
    );
    let listed = beale_swarm::artifacts::Store::open(f.service.db.clone())
        .unwrap()
        .task_artifacts(&wire::List {
            version: wire::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            after: String::new(),
        })
        .unwrap();
    assert_eq!(listed.items.len(), 1);
    assert_eq!(listed.items[0].artifact.id, artifact.id);
}

#[tokio::test]
async fn assessment_that_never_decides_fails_after_bounded_feedback_rounds() {
    let f = Fixture::new().await;
    let (task, job, first) = completed_source(&f).await;
    let mut review = first;
    let mut worker_assignment = job.run_id.clone();
    let rounds = beale_swarm::store::MAX_FEEDBACK_ROUNDS;
    for round in 0..=rounds {
        // The assessor answers without recording a decision.
        f.service.tick().await.unwrap();
        f.service.tick().await.unwrap();
        f.complete(&review.assignment_id, Ending::Answer);
        f.service.tick().await.unwrap();
        if round == rounds {
            break;
        }
        // The same worker continues, finishes again and gets a new assessor.
        let run = f.service.get(&job.run_id).unwrap();
        let worker = run.agent(&job.agent_id).unwrap();
        assert_ne!(worker.assignment_id, worker_assignment);
        worker_assignment = worker.assignment_id.clone();
        f.service.tick().await.unwrap();
        f.service.tick().await.unwrap();
        f.complete(&worker_assignment, Ending::Answer);
        f.service.tick().await.unwrap();
        review = f
            .service
            .get(&job.run_id)
            .unwrap()
            .agents
            .into_iter()
            .rfind(|agent| agent.role == "task-assessor")
            .unwrap();
    }
    let failed = current(&f, &task.id);
    assert_eq!(failed.status, TaskStatus::Failed);
    assert!(
        failed
            .status_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("without a decision"))
    );
    // The worker was not continued again and the single attempt is retained.
    assert_eq!(
        f.service
            .get(&job.run_id)
            .unwrap()
            .agent(&job.agent_id)
            .unwrap()
            .assignment_id,
        worker_assignment
    );
    assert_eq!(attempts(&f, &task).len(), 1);
}
