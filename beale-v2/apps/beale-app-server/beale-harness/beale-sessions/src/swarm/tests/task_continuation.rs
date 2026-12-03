use super::*;
use beale_swarm::tasks::TaskStore;

async fn completed_worker(f: &Fixture) -> (Task, beale_swarm::store::ManualTask) {
    let _app = router(f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            f,
            "continuation-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    settle_worker(f, &job.run_id, &job.agent_id, &job.run_id);
    assert_eq!(
        task_store(f)
            .get(&task.workspace_id, &task.id)
            .unwrap()
            .status,
        TaskStatus::Blocked
    );
    (task, job)
}

fn settle_worker(f: &Fixture, run_id: &str, agent_id: &str, assignment_id: &str) {
    f.complete(assignment_id, Ending::Answer);
    f.service
        .store
        .observe(
            run_id,
            agent_id,
            Some(Outcome {
                ending: Ending::Answer,
                answer: "Synthetic result".into(),
            }),
            false,
        )
        .unwrap();
    f.service.store.plan(run_id).unwrap();
}

fn task_store(f: &Fixture) -> TaskStore {
    TaskStore::open(f.service.db.clone()).unwrap()
}

#[tokio::test]
async fn continuation_survives_restart_and_reuses_the_same_task_attempt_and_conversation() {
    let f = Fixture::new().await;
    let (task, job) = completed_worker(&f).await;
    let source = f.assignment(&job.run_id);
    let before = f.service.get(&job.run_id).unwrap();
    let feedback = "Inspect the synthetic fixture again and record the missing evidence.";
    let handoff = f
        .service
        .continue_task_worker(
            &job.run_id,
            &job.agent_id,
            &source.lease.assignment_id,
            before.revision,
            feedback,
        )
        .unwrap();
    assert_eq!(handoff.attempt_id, job.attempt_id);
    assert_eq!(handoff.source_assignment_id, source.lease.assignment_id);
    assert_ne!(handoff.next_assignment_id, source.lease.assignment_id);
    assert_eq!(
        f.service
            .get(&job.run_id)
            .unwrap()
            .agent(&job.agent_id)
            .unwrap()
            .status,
        AgentStatus::Queued
    );
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .len(),
        1
    );

    let restarted = restart_manual(&f);
    assert_eq!(
        restarted
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &source.lease.assignment_id,
                before.revision,
                feedback
            )
            .unwrap(),
        handoff
    );
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    let next = f.assignment(&handoff.next_assignment_id);
    assert_eq!(next.agent_id, source.agent_id);
    assert_eq!(next.session_id, source.session_id);
    assert_eq!(next.workspace_id, source.workspace_id);
    assert_eq!(next.turn_number, source.turn_number + 1);
    assert_eq!(next.checkpoint.revision, 0);
    assert_eq!(
        next.checkpoint.state.input[..source.checkpoint.state.input.len()],
        source.checkpoint.state.input
    );
    assert_eq!(
        next.checkpoint.state.input[next.checkpoint.state.input.len() - 2],
        json!({"role":"assistant","content":"Synthetic result"})
    );
    assert_eq!(
        next.checkpoint.state.input.last().unwrap(),
        &json!({"role":"user","content":feedback})
    );
    assert_eq!(f.assignment(&source.lease.assignment_id), source);
    let attempts = task_store(&f)
        .attempts(&task.workspace_id, &task.id)
        .unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].id, job.attempt_id);
    assert_eq!(attempts[0].assignment_id, handoff.next_assignment_id);
    assert_eq!(
        task_store(&f)
            .get(&task.workspace_id, &task.id)
            .unwrap()
            .status,
        TaskStatus::Running
    );
    assert_eq!(
        restarted
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &source.lease.assignment_id,
                before.revision,
                feedback
            )
            .unwrap(),
        handoff
    );
    assert!(
        restarted
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &source.lease.assignment_id,
                before.revision,
                "Different feedback"
            )
            .is_err()
    );
    settle_worker(&f, &job.run_id, &job.agent_id, &handoff.next_assignment_id);
    let second = restarted
        .continue_task_worker(
            &job.run_id,
            &job.agent_id,
            &handoff.next_assignment_id,
            restarted.get(&job.run_id).unwrap().revision,
            "Record the final synthetic check.",
        )
        .unwrap();
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    let resumed = f.assignment(&second.next_assignment_id);
    assert_eq!(resumed.turn_number, next.turn_number + 1);
    assert_eq!(
        resumed.checkpoint.state.input[..next.checkpoint.state.input.len()],
        next.checkpoint.state.input
    );
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn continuation_failure_rolls_back_entire_handoff_and_can_retry() {
    let f = Fixture::new().await;
    let (task, job) = completed_worker(&f).await;
    let before = f.service.get(&job.run_id).unwrap();
    f.service.db.with_connection(|db| {
        db.execute_batch("CREATE TRIGGER fail_example_continuation BEFORE INSERT ON swarm_task_continuations BEGIN SELECT RAISE(ABORT,'synthetic interruption'); END;")?;
        Ok(())
    }).unwrap();
    assert!(
        f.service
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &job.run_id,
                before.revision,
                "Continue synthetic work."
            )
            .is_err()
    );
    assert_eq!(f.service.get(&job.run_id).unwrap(), before);
    let attempts = task_store(&f)
        .attempts(&task.workspace_id, &task.id)
        .unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].assignment_id, job.run_id);
    assert_eq!(
        task_store(&f)
            .get(&task.workspace_id, &task.id)
            .unwrap()
            .status,
        TaskStatus::Blocked
    );
    f.service
        .db
        .with_connection(|db| {
            db.execute_batch("DROP TRIGGER fail_example_continuation;")?;
            Ok(())
        })
        .unwrap();
    let restarted = restart_manual(&f);
    restarted
        .continue_task_worker(
            &job.run_id,
            &job.agent_id,
            &job.run_id,
            before.revision,
            "Continue synthetic work.",
        )
        .unwrap();
}

#[tokio::test]
async fn continuation_requires_an_enabled_feature() {
    let f = Fixture::new().await;
    let (task, job) = completed_worker(&f).await;
    let revision = f.service.get(&job.run_id).unwrap().revision;
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert!(
        f.service
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &job.run_id,
                revision,
                "Continue synthetic work."
            )
            .is_err()
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    f.service
        .continue_task_worker(
            &job.run_id,
            &job.agent_id,
            &job.run_id,
            revision,
            "Continue synthetic work.",
        )
        .unwrap();
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn continuation_rejects_running_work_and_stale_run_revision() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "running-continuation-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let running_revision = f.service.get(&job.run_id).unwrap().revision;
    assert!(
        f.service
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &job.run_id,
                running_revision,
                "Continue synthetic work."
            )
            .is_err()
    );
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .continue_task_worker(
                &job.run_id,
                &job.agent_id,
                &job.run_id,
                running_revision,
                "Continue synthetic work."
            )
            .is_err()
    );
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .len(),
        1
    );
}
