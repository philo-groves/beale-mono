use super::*;
use beale_contracts::swarm::tasks::*;
use beale_swarm::tasks::TaskStore;
#[path = "task_tools.rs"]
mod tools;

fn task_store(f: &Fixture) -> TaskStore {
    TaskStore::open(f.service.db.clone()).unwrap()
}
pub(super) fn create(
    f: &Fixture,
    operation: &str,
    priority: Priority,
    dependencies: Vec<String>,
) -> Task {
    task_store(f)
        .create(
            &f.root.workspace_id,
            operation,
            Origin::Operator,
            TaskSpec {
                description: "Inspect synthetic fixture".into(),
                instructions: "Inspect local example input.".into(),
                invalidation_condition: "The fixture is removed.".into(),
                completion_criteria: "Record the fixture inspection result.".into(),
                priority,
                purpose: Purpose::Validation,
                depends_on: dependencies,
            },
        )
        .unwrap()
}
fn request(task: &Task) -> QueueTask {
    QueueTask {
        task_id: task.id.clone(),
        expected_revision: task.revision,
        role: "worker".into(),
    }
}
pub(super) fn enqueue(f: &Fixture, task: &Task, operation: &str) -> Admission {
    f.service
        .queue_task(
            &f.root.lease.assignment_id,
            &f.root.agent_id,
            operation,
            &request(task),
        )
        .unwrap()
}
fn current(f: &Fixture, task: &Task) -> Task {
    task_store(f).get(&task.workspace_id, &task.id).unwrap()
}
fn observed(f: &Fixture, admission: &Admission) -> bool {
    f.service
        .journal
        .observation(&admission.agent.assignment_id, crate::runner::now())
        .unwrap()
        .is_some()
}
fn restart(f: &Fixture) -> Service {
    Service::new(
        HostDatabase::open(&f.path).unwrap(),
        Journal::open(HostDatabase::open(&f.path).unwrap()).unwrap(),
        Registry::default(),
        f.service.allocator.hosts.clone(),
    )
    .unwrap()
}

#[tokio::test]
async fn full_capacity_keeps_tasks_queued_and_restart_dispatches_priority_without_agent_retry() {
    let f = Fixture::with_limit(1).await;
    let low = create(&f, "low", Priority::Low, vec![]);
    let high = create(&f, "high", Priority::High, vec![]);
    let low_queue = enqueue(&f, &low, "queue-low");
    let high_queue = enqueue(&f, &high, "queue-high");
    f.service.tick().await.unwrap();
    assert!(!observed(&f, &low_queue) && !observed(&f, &high_queue));
    assert_eq!(current(&f, &high).status, TaskStatus::Queued);
    assert_eq!(
        task_store(&f)
            .attempts(&high.workspace_id, &high.id)
            .unwrap()[0]
            .status,
        AttemptStatus::Queued
    );
    let reopened = restart(&f);
    let replay = reopened
        .queue_task(
            &f.root.lease.assignment_id,
            &f.root.agent_id,
            "queue-high",
            &request(&high),
        )
        .unwrap();
    assert_eq!(replay.attempt.id, high_queue.attempt.id);
    assert_eq!(replay.agent.assignment_id, high_queue.agent.assignment_id);
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    assert!(observed(&f, &high_queue));
    assert!(!observed(&f, &low_queue));
    assert_eq!(
        f.assignment(&high_queue.agent.assignment_id).purpose,
        Purpose::Validation
    );
    assert_eq!(current(&f, &high).status, TaskStatus::Running);
    f.complete(&high_queue.agent.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    assert!(observed(&f, &low_queue));
    assert_eq!(current(&f, &high).status, TaskStatus::Blocked);
    assert_eq!(
        task_store(&f)
            .attempts(&high.workspace_id, &high.id)
            .unwrap()
            .len(),
        1
    );
    let slots: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(slots, 1);
}

#[tokio::test]
async fn priority_is_global_across_runs_and_dependency_wait_does_not_block_ready_work() {
    let f = Fixture::with_limit(3).await;
    let mut root = f.root.clone();
    root.lease.assignment_id = "z-assignment-example".into();
    root.agent_id = "z-root-example".into();
    root.checkpoint.revision = 0;
    f.service
        .start(
            root.clone(),
            profile(),
            FlowId::lineage(),
            "Other example run".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let dependency = create(&f, "dependency", Priority::Low, vec![]);
    let waiting = create(&f, "waiting", Priority::Urgent, vec![dependency.id.clone()]);
    let low = create(&f, "low", Priority::Low, vec![]);
    let high = create(&f, "high", Priority::High, vec![]);
    let waiting_queue = enqueue(&f, &waiting, "waiting");
    let low_queue = enqueue(&f, &low, "low");
    let high_queue = f
        .service
        .queue_task(
            &root.lease.assignment_id,
            &root.agent_id,
            "high",
            &request(&high),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    assert!(observed(&f, &high_queue));
    assert!(!observed(&f, &low_queue) && !observed(&f, &waiting_queue));
    assert_eq!(current(&f, &waiting).status, TaskStatus::Blocked);
}

#[tokio::test]
async fn dependency_completion_requires_assessment_and_then_dispatches_automatically() {
    let f = Fixture::with_limit(2).await;
    let prerequisite = create(&f, "prerequisite", Priority::Normal, vec![]);
    let dependent = create(
        &f,
        "dependent",
        Priority::Urgent,
        vec![prerequisite.id.clone()],
    );
    let first = enqueue(&f, &prerequisite, "first");
    let second = enqueue(&f, &dependent, "second");
    f.service.tick().await.unwrap();
    f.complete(&first.agent.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert!(!observed(&f, &second));
    let saved = current(&f, &prerequisite);
    task_store(&f)
        .complete(
            &saved.workspace_id,
            &saved.id,
            saved.revision,
            "Synthetic result meets the recorded criteria.",
        )
        .unwrap();
    restart(&f).tick().await.unwrap();
    assert!(observed(&f, &second));
}

#[tokio::test]
async fn unknown_execution_retains_task_ownership_and_capacity_after_restart() {
    let f = Fixture::with_limit(2).await;
    let task = create(&f, "uncertain", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "uncertain");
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
    restart(&f).tick().await.unwrap();
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()[0]
            .status,
        AttemptStatus::Uncertain
    );
    let saved = current(&f, &task);
    assert!(
        f.service
            .queue_task(
                &f.root.lease.assignment_id,
                &f.root.agent_id,
                "replacement",
                &request(&saved)
            )
            .is_err()
    );
    let next = create(&f, "next", Priority::Urgent, vec![]);
    let next = enqueue(&f, &next, "next");
    f.service.tick().await.unwrap();
    assert!(!observed(&f, &next));
}

#[tokio::test]
async fn lost_dispatch_ack_reconciles_task_without_overwriting_advanced_guest() {
    let f = Fixture::with_limit(2).await;
    let task = create(&f, "lost-dispatch", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "lost-dispatch");
    f.service.store.plan(&f.root.lease.assignment_id).unwrap();
    let template: Template = serde_json::from_value(
        f.service
            .store
            .host_config(&f.root.lease.assignment_id)
            .unwrap(),
    )
    .unwrap();
    let mut intent = assignment(&template.root, &admitted.agent, None);
    intent.runner_id = f.root.runner_id.clone();
    f.service.journal.assign_once(&intent, &profile()).unwrap();
    f.complete(&admitted.agent.assignment_id, Ending::Answer);
    let reopened = restart(&f);
    reopened.tick().await.unwrap();
    let attempts = task_store(&f)
        .attempts(&task.workspace_id, &task.id)
        .unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, AttemptStatus::Completed);
    let replay = reopened
        .queue_task(
            &f.root.lease.assignment_id,
            &f.root.agent_id,
            "lost-dispatch",
            &request(&task),
        )
        .unwrap();
    assert_eq!(replay.agent.id, admitted.agent.id);
    assert_eq!(current(&f, &task).status, TaskStatus::Blocked);
}

#[tokio::test]
async fn queued_task_cancellation_does_not_launch_and_preserves_attempt_history() {
    let f = Fixture::with_limit(1).await;
    let task = create(&f, "cancel", Priority::Normal, vec![]);
    let admitted = enqueue(&f, &task, "cancel");
    f.service.tick().await.unwrap();
    f.service.cancel(&f.root.lease.assignment_id).unwrap();
    for _ in 0..2 {
        f.service.tick().await.unwrap();
    }
    assert!(!observed(&f, &admitted));
    assert_eq!(current(&f, &task).status, TaskStatus::Cancelled);
    assert_eq!(
        task_store(&f)
            .attempts(&task.workspace_id, &task.id)
            .unwrap()[0]
            .status,
        AttemptStatus::Cancelled
    );
}

#[tokio::test]
async fn equal_priority_preserves_admission_order_after_restart() {
    let f = Fixture::with_limit(1).await;
    let first = create(&f, "first", Priority::Normal, vec![]);
    let first = enqueue(&f, &first, "first");
    let second = create(&f, "second", Priority::Normal, vec![]);
    let second = enqueue(&f, &second, "second");
    assert!(first.attempt.queued_at_ms < second.attempt.queued_at_ms);
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    restart(&f).tick().await.unwrap();
    assert!(observed(&f, &first) && !observed(&f, &second));
}

#[tokio::test]
async fn known_failure_can_be_admitted_to_another_run_without_rewriting_history() {
    let f = Fixture::with_limit(3).await;
    let task = create(&f, "retry", Priority::Normal, vec![]);
    let first = enqueue(&f, &task, "first");
    f.service.tick().await.unwrap();
    f.complete(&first.agent.assignment_id, Ending::Interrupted);
    f.service.tick().await.unwrap();
    let failed = current(&f, &task);
    assert_eq!(failed.status, TaskStatus::Failed);
    let mut root = f.root.clone();
    root.lease.assignment_id = "retry-run-example".into();
    root.agent_id = "retry-root-example".into();
    root.checkpoint.revision = 0;
    f.service
        .start(
            root.clone(),
            profile(),
            FlowId::lineage(),
            "Example retry run".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let second = f
        .service
        .queue_task(
            &root.lease.assignment_id,
            &root.agent_id,
            "retry",
            &request(&failed),
        )
        .unwrap();
    assert_ne!(first.attempt.id, second.attempt.id);
    f.service.tick().await.unwrap();
    assert!(observed(&f, &second));
    // Old operation replay returns the original attempt, not another execution.
    let replay = enqueue(&f, &task, "first");
    assert_eq!(replay.attempt.id, first.attempt.id);
    assert_eq!(current(&f, &task).status, TaskStatus::Running);
    let history = task_store(&f)
        .attempts(&task.workspace_id, &task.id)
        .unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, AttemptStatus::Failed);
    assert_eq!(history[0].spec, first.attempt.spec);
    let mut query = TaskQuery {
        task_id: task.id.clone(),
        after_id: String::new(),
        limit: 1,
    };
    let mut ids = std::collections::BTreeSet::new();
    loop {
        let page = f
            .service
            .store
            .task_status(&task.workspace_id, &query)
            .unwrap();
        let TaskObservation::Detail {
            attempts,
            next_after_id,
            ..
        } = page
        else {
            panic!("expected detail")
        };
        assert_eq!(attempts.len(), 1);
        assert!(ids.insert(attempts[0].attempt.id.clone()));
        if attempts[0].attempt.id == first.attempt.id {
            assert!(attempts[0].outcome.is_some());
        }
        if let Some(cursor) = next_after_id {
            query.after_id = cursor;
        } else {
            break;
        }
    }
    assert_eq!(ids.len(), 2);
}
