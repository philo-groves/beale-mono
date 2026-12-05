use super::*;
use client::requeue::{Request as Requeue, Requeued};
fn current(f: &Fixture, id: &str) -> Task {
    beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}
fn request(task: &Task) -> Requeue {
    Requeue {
        version: client::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id.clone(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        expected_revision: task.revision,
    }
}
async fn cancel(f: &Fixture, task: &Task) {
    f.service
        .cancel_task(&client::cancel::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            expected_revision: task.revision,
        })
        .await
        .unwrap();
}
fn attempts(f: &Fixture, id: &str) -> Vec<Attempt> {
    beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .attempts(&f.root.workspace_id, id)
        .unwrap()
}
#[tokio::test]
async fn requeue_task_waits_for_capacity_replays_and_uses_fresh_startup_ids() {
    let f = Fixture::with_limit(1).await;
    let app = router(&f);
    let create = operator_request(&f, "requeue-capacity", Priority::High);
    let saved = f.service.store.submit_task(&create).unwrap();
    let old = prepare_manual(&f, &saved.task);
    cancel(&f, &saved.task).await;
    assert!(read(&app, &query(&f, &saved.task.id)).await.can_requeue);
    let request = request(&current(&f, &saved.task.id));
    let body = serde_json::to_value(&request).unwrap();
    let response = send_to(&app, client::requeue::PATH, body, "example-control-token").await;
    assert_eq!(response.status(), StatusCode::OK);
    let receipt: Requeued = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_REQUEST_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    receipt.validate(&request).unwrap();
    let task = current(&f, &saved.task.id);
    assert_eq!(task.status, TaskStatus::Queued);
    assert_eq!(task.spec, saved.task.spec);
    let pending = f
        .service
        .store
        .pending_manual_tasks(crate::runner::now())
        .unwrap()
        .pop()
        .unwrap();
    assert!(pending.template.is_none());
    assert!(pending.queued_at_ms > old.queued_at_ms);
    let fresh = prepare_manual(&f, &task);
    assert_ne!(old.run_id, fresh.run_id);
    assert_ne!(old.session_id, fresh.session_id);
    assert_ne!(old.agent_id, fresh.agent_id);
    assert_ne!(old.attempt_id, fresh.attempt_id);
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert!(reopened.get(&fresh.run_id).is_err());
    assert!(attempts(&f, &task.id).is_empty());
    assert_eq!(reopened.requeue_task(&request).await.unwrap(), receipt);
    assert!(
        reopened
            .requeue_task(&super::requeues::request(&current(&f, &task.id)))
            .await
            .is_err()
    );
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.get(&fresh.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert_eq!(attempts(&f, &task.id).len(), 1);
    assert_eq!(attempts(&f, &task.id)[0].id, fresh.attempt_id);
    assert_eq!(reopened.requeue_task(&request).await.unwrap(), receipt);
    let replay = reopened.store.submit_task(&create).unwrap();
    replay.validate(&create).unwrap();
    assert!(replay.attempt.is_none());
    reopened
        .db
        .with_connection(|db| {
            let archived: String = db.query_row(
                "SELECT attempt_id FROM swarm_manual_task_history WHERE task_id=?1",
                [&task.id],
                |r| r.get(0),
            )?;
            assert_eq!(archived, old.attempt_id);
            Ok(())
        })
        .unwrap();
}
#[tokio::test]
async fn requeue_task_preserves_failed_attempt_and_compute_without_active_parent() {
    let f = Fixture::new().await;
    let app = router(&f);
    let cluster = remote_cluster(&f);
    let mut create = operator_request(&f, "requeue-failed", Priority::High);
    create.spec.purpose = Purpose::Validation;
    create.cluster_id = Some(cluster.id);
    let saved = f.service.store.submit_task(&create).unwrap();
    let old = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&old.run_id, Ending::Interrupted);
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert_eq!(current(&f, &saved.task.id).status, TaskStatus::Failed);
    assert!(f.service.store.active().unwrap().is_empty());
    let history = attempts(&f, &saved.task.id);
    let old_run = f.service.get(&old.run_id).unwrap();
    let req = request(&current(&f, &saved.task.id));
    f.service.requeue_task(&req).await.unwrap();
    let queued = current(&f, &saved.task.id);
    let fresh = prepare_manual(&f, &queued);
    assert_eq!(fresh.cluster_id, Some(cluster.id));
    let detail = read(&app, &query(&f, &saved.task.id)).await;
    assert!(detail.can_cancel);
    assert!(detail.compute.unwrap().editable);
    assert!(!detail.can_requeue);
    // The old failed execution must not lock the new, undispatched attempt.
    f.service
        .change_task_compute(&client::compute::Change {
            version: client::VERSION,
            workspace_id: queued.workspace_id.clone(),
            task_id: queued.id.clone(),
            operation_id: "requeue-compute".into(),
            expected_revision: queued.revision,
            cluster_id: Some(cluster.id),
        })
        .await
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(placed_host(&f, &fresh.run_id), "remote-example");
    let all = attempts(&f, &saved.task.id);
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.iter().find(|a| a.id == history[0].id).unwrap(),
        &history[0]
    );
    assert_eq!(reopened.get(&old.run_id).unwrap(), old_run);
    assert_eq!(
        reopened
            .store
            .submit_task(&create)
            .unwrap()
            .attempt
            .unwrap()
            .id,
        old.attempt_id
    );
}
#[tokio::test]
async fn requeue_task_from_saved_plan_preserves_inherited_compute_and_creation_receipt() {
    use beale_contracts::compute::Selection;
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "DELETE FROM session_compute WHERE session_id=?1",
                [&f.root.session_id],
            )?;
            beale_storage::compute::insert_session_selection(
                db,
                &f.root.session_id,
                &Selection::for_purpose(Some(cluster.id), Purpose::Validation),
            )
        })
        .unwrap();
    // An agent-created plan has no explicit task-level compute override.
    let task = tasks::create(&f, "requeue-inherited", Priority::Normal, vec![]);
    let first = tasks::enqueue(&f, &task, "queue-inherited");
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&first.agent.assignment_id, Ending::Interrupted);
    f.service.tick().await.unwrap();
    let history = attempts(&f, &task.id);
    f.service
        .requeue_task(&request(&current(&f, &task.id)))
        .await
        .unwrap();
    let fresh = prepare_manual(&f, &current(&f, &task.id));
    assert_eq!(fresh.cluster_id, Some(cluster.id));
    // Cancelling a fresh requeue must not target the previous completed assignment.
    cancel(&f, &current(&f, &task.id)).await;
    assert_eq!(attempts(&f, &task.id), history);
    f.service.tick().await.unwrap();
    assert!(f.service.get(&fresh.run_id).is_err());
    let mut create = operator_request(&f, "requeue-plan-only", Priority::Normal);
    create.queue = false;
    let plan = f.service.store.submit_task(&create).unwrap().task;
    let admission = tasks::enqueue(&f, &plan, "queue-plan-only");
    cancel(&f, &current(&f, &plan.id)).await;
    f.service
        .requeue_task(&request(&current(&f, &plan.id)))
        .await
        .unwrap();
    let fresh = prepare_manual(&f, &current(&f, &plan.id));
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service.get(&fresh.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    let replay = f.service.store.submit_task(&create).unwrap();
    replay.validate(&create).unwrap();
    assert!(replay.attempt.is_none());
    assert_eq!(
        attempts(&f, &plan.id)
            .iter()
            .find(|a| a.id == admission.attempt.id)
            .unwrap()
            .status,
        AttemptStatus::Cancelled
    );
}
#[tokio::test]
async fn requeue_task_rejects_stale_foreign_and_unresolved_execution() {
    let f = Fixture::new().await;
    let app = router(&f);
    let create = operator_request(&f, "requeue-guard", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    let req = request(&saved.task);
    let body = serde_json::to_value(&req).unwrap();
    assert_eq!(
        send_to(
            &app,
            client::requeue::PATH,
            body.clone(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    assert!(f.service.requeue_task(&req).await.is_err());
    let mut foreign = req.clone();
    foreign.workspace_id = "workspace-foreign".into();
    assert_eq!(
        send_to(
            &app,
            client::requeue::PATH,
            serde_json::to_value(&foreign).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    // Terminal display/attempt states cannot override a still-live execution journal.
    f.service.db.with_connection(|db| {
        db.execute("UPDATE swarm_task_records SET document=json_set(document,'$.status','failed') WHERE id=?1",[&saved.task.id])?;
        db.execute("UPDATE swarm_task_attempts SET status='failed',document=json_set(document,'$.status','failed') WHERE task_id=?1",[&saved.task.id])?;Ok(())
    }).unwrap();
    let current = current(&f, &saved.task.id);
    assert!(!read(&app, &query(&f, &saved.task.id)).await.can_requeue);
    assert!(f.service.requeue_task(&request(&current)).await.is_err());
    assert!(
        f.service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_some()
    );
    f.complete(&job.run_id, Ending::Interrupted);
    f.service.tick().await.unwrap();
    let mut stale = request(&current);
    stale.expected_revision += 100;
    assert!(f.service.requeue_task(&stale).await.is_err());
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(&app, client::requeue::PATH, body, "example-control-token")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn requeue_task_rolls_back_archive_and_intent_when_receipt_commit_fails() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let saved = f
        .service
        .store
        .submit_task(&operator_request(&f, "requeue-rollback", Priority::Normal))
        .unwrap();
    let old = prepare_manual(&f, &saved.task);
    cancel(&f, &saved.task).await;
    let task = current(&f, &saved.task.id);
    let req = request(&task);
    f.service.db.with_connection(|db|{db.execute_batch("CREATE TRIGGER fail_example_requeue BEFORE INSERT ON swarm_task_requeue_receipts BEGIN SELECT RAISE(ABORT,'synthetic commit interruption'); END;")?;Ok(())}).unwrap();
    assert!(f.service.requeue_task(&req).await.is_err());
    assert_eq!(current(&f, &task.id), task);
    f.service
        .db
        .with_connection(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM swarm_manual_task_history", [], |r| {
                    r.get::<_, i64>(0)
                })?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT run_id FROM swarm_manual_tasks WHERE task_id=?1",
                    [&task.id],
                    |r| r.get::<_, String>(0)
                )?,
                old.run_id
            );
            db.execute_batch("DROP TRIGGER fail_example_requeue")?;
            Ok(())
        })
        .unwrap();
    let restarted = restart_manual(&f);
    let receipt = restarted.requeue_task(&req).await.unwrap();
    assert_eq!(restarted.requeue_task(&req).await.unwrap(), receipt);
    let mut conflict = req.clone();
    conflict.expected_revision += 1;
    assert!(restarted.requeue_task(&conflict).await.is_err());
    assert_eq!(
        restarted
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .len(),
        1
    );
}
#[tokio::test]
async fn requeue_task_schema_nine_preserves_original_creation_attempt_on_upgrade() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let create = operator_request(&f, "requeue-schema-eight", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let old = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap();
    cancel(&f, &current(&f, &saved.task.id)).await;
    f.service.db.with_connection(|db|{db.execute_batch("DROP TABLE swarm_task_creation_attempts; DROP TABLE swarm_manual_task_history; DROP TABLE swarm_task_requeue_receipts; UPDATE schema_versions SET version=8 WHERE owner='beale-swarm';")?;Ok(())}).unwrap();
    let reopened = restart_manual(&f);
    assert_eq!(
        reopened.db.schema_version(beale_swarm::FEATURE_ID).unwrap(),
        beale_swarm::store::MIGRATIONS.len() as i64
    );
    reopened
        .requeue_task(&request(&current(&f, &saved.task.id)))
        .await
        .unwrap();
    let fresh = prepare_manual(&f, &current(&f, &saved.task.id));
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_ne!(old.attempt_id, fresh.attempt_id);
    assert_eq!(
        reopened
            .store
            .submit_task(&create)
            .unwrap()
            .attempt
            .unwrap()
            .id,
        old.attempt_id
    );
}
