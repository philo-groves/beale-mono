use super::*;
use client::abandon::{Abandoned, Request as Abandon};
fn current(f: &Fixture, id: &str) -> Task {
    beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}
fn request(task: &Task) -> Abandon {
    Abandon {
        version: client::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id.clone(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        expected_revision: task.revision,
    }
}
fn expire_lease(f: &Fixture, assignment: &str) {
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=json_set(document,'$.lease_expires_at_ms',1) WHERE id=?1",
                [assignment],
            )?;
            Ok(())
        })
        .unwrap();
}
#[tokio::test]
async fn abandoning_a_lost_execution_fails_the_attempt_and_allows_requeue() {
    let f = Fixture::new().await;
    let app = router(&f);
    let saved = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "abandon-lost-example",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &saved);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    // Healthy dispatched work cannot be abandoned.
    assert!(!read(&app, &query(&f, &saved.id)).await.can_abandon);
    let healthy = request(&current(&f, &saved.id));
    let refused = send_to(
        &app,
        client::abandon::PATH,
        serde_json::to_value(&healthy).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);

    let before = f.assignment(&job.run_id);
    expire_lease(&f, &job.run_id);
    f.service.tick().await.unwrap();
    assert!(read(&app, &query(&f, &saved.id)).await.can_abandon);
    let request = request(&current(&f, &saved.id));
    let body = serde_json::to_value(&request).unwrap();
    let response = send_to(
        &app,
        client::abandon::PATH,
        body.clone(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let receipt: Abandoned = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_REQUEST_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    receipt.validate(&request).unwrap();
    assert_eq!(receipt.assignment_id, job.run_id);
    // The old lease is fenced and the assignment is settled as interrupted.
    let observed = f
        .service
        .journal
        .observation(&job.run_id, crate::runner::now())
        .unwrap()
        .unwrap();
    assert!(observed.completed && !observed.uncertain);
    assert_eq!(observed.assignment.lease.epoch, before.lease.epoch + 1);
    assert!(matches!(
        observed.assignment.checkpoint.state.phase,
        Phase::Done {
            ending: Ending::Interrupted,
            ..
        }
    ));
    // The receipt replays after restart without settling anything twice.
    let restarted = restart_manual(&f);
    assert_eq!(restarted.abandon_task(&request).await.unwrap(), receipt);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    let failed = current(&f, &saved.id);
    assert_eq!(failed.status, TaskStatus::Failed);
    let detail = read(&app, &query(&f, &saved.id)).await;
    assert!(!detail.can_abandon && detail.can_requeue);
    // Capacity held by the lost execution is released by reconciliation.
    assert!(!restarted.allocator.reserved(&job.run_id).unwrap());
    restarted
        .requeue_task(&client::requeue::Request {
            version: client::VERSION,
            workspace_id: failed.workspace_id.clone(),
            task_id: failed.id.clone(),
            operation_id: "abandon-requeue-example".into(),
            expected_revision: failed.revision,
        })
        .await
        .unwrap();
    assert_eq!(current(&f, &saved.id).status, TaskStatus::Queued);
}
