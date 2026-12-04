use super::*;
use client::cancel::{Cancelled, Request as Cancel};
fn current(f: &Fixture, id: &str) -> Task {
    beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}
fn request(task: &Task) -> Cancel {
    Cancel {
        version: client::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id.clone(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        expected_revision: task.revision,
    }
}
#[tokio::test]
async fn cancel_task_removes_manual_queue_preserves_history_and_replays_after_restart() {
    let f = Fixture::with_limit(1).await;
    let app = router(&f);
    let create = operator_request(&f, "cancel-manual", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    let request = request(&saved.task);
    let body = serde_json::to_value(&request).unwrap();
    assert!(read(&app, &query(&f, &saved.task.id)).await.can_cancel);
    let response = send_to(
        &app,
        client::cancel::PATH,
        body.clone(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let receipt: Cancelled = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_REQUEST_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    receipt.validate(&request).unwrap();
    let detail = read(&app, &query(&f, &saved.task.id)).await;
    assert!(!detail.can_cancel);
    let TaskObservation::Detail { task, attempts, .. } = detail.observation else {
        panic!("detail")
    };
    assert_eq!(task.status, TaskStatus::Cancelled);
    assert!(attempts.is_empty());
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    assert_eq!(restarted.cancel_task(&request).await.unwrap(), receipt);
    assert!(restarted.db.session(&job.session_id).unwrap().is_none());
    assert!(restarted.get(&job.run_id).is_err());
    assert!(
        restarted
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .is_empty()
    );
    let replay = restarted.store.submit_task(&create).unwrap();
    replay.validate(&create).unwrap();
    assert_eq!(replay.task.id, saved.task.id);
    let summary = restarted
        .store
        .task_sidebar(
            std::slice::from_ref(&f.root.workspace_id),
            &client::sidebar::Request {
                version: client::VERSION,
                filter: client::sidebar::Filter::Done,
                after: None,
                limit: 10,
            },
        )
        .unwrap();
    assert_eq!(summary.counts.queued, 0);
    assert_eq!(summary.counts.done, 1);
    assert_eq!(summary.tasks[0].id, saved.task.id);
}
#[tokio::test]
async fn cancel_task_updates_queued_attempt_and_lineage_without_stopping_parent() {
    let f = Fixture::with_limit(1).await;
    let _app = router(&f);
    let task = tasks::create(&f, "cancel-child", Priority::Normal, vec![]);
    let admission = tasks::enqueue(&f, &task, "queue-cancel-child");
    f.service.tick().await.unwrap();
    f.service
        .cancel_task(&request(&current(&f, &task.id)))
        .await
        .unwrap();
    let run = f.service.get(&f.root.lease.assignment_id).unwrap();
    assert_eq!(
        run.agent(&admission.agent.id).unwrap().status,
        AgentStatus::Cancelled
    );
    assert_eq!(
        run.agent(&f.root.agent_id).unwrap().status,
        AgentStatus::Running
    );
    let attempts = beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .attempts(&task.workspace_id, &task.id)
        .unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, AttemptStatus::Cancelled);
    assert!(attempts[0].started_at_ms.is_none());
    assert!(attempts[0].finished_at_ms.is_some());
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert!(
        reopened
            .journal
            .observation(&admission.agent.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    assert_eq!(current(&f, &task.id).status, TaskStatus::Cancelled);
}
#[tokio::test]
async fn cancel_task_rejects_stale_scope_auth_and_dispatched_execution() {
    let f = Fixture::new().await;
    let app = router(&f);
    let create = operator_request(&f, "cancel-started", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    let original = request(&saved.task);
    let body = serde_json::to_value(&original).unwrap();
    assert_eq!(
        send_to(
            &app,
            client::cancel::PATH,
            body.clone(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let mut foreign = original.clone();
    foreign.workspace_id = "workspace-foreign".into();
    assert_eq!(
        send_to(
            &app,
            client::cancel::PATH,
            serde_json::to_value(&foreign).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let mut stale = original.clone();
    stale.expected_revision += 1;
    assert!(f.service.cancel_task(&stale).await.is_err());
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(&app, client::cancel::PATH, body, "example-control-token")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_some()
    );
    // Crash window: journal dispatch exists, but the displayed status lags.
    f.service.db.with_connection(|db| {
        db.execute("UPDATE swarm_task_records SET document=json_set(document,'$.status','queued') WHERE id=?1",[&saved.task.id])?;
        db.execute("UPDATE swarm_task_attempts SET status='queued',document=json_set(document,'$.status','queued','$.started_at_ms',NULL) WHERE task_id=?1",[&saved.task.id])?;Ok(())
    }).unwrap();
    assert!(!read(&app, &query(&f, &saved.task.id)).await.can_cancel);
    let request = request(&current(&f, &saved.task.id));
    let response = send_to(
        &app,
        client::cancel::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let error: client::operator::Rejected = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_REQUEST_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(error.uncommitted);
    assert!(
        !f.service
            .task_cancellation_exists(&request.workspace_id, &request.operation_id)
            .unwrap()
    );
}
struct LoseRelease {
    inner: Arc<dyn allocation::Hosts>,
}
impl allocation::Hosts for LoseRelease {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: beale_contracts::swarm_compute::Request,
    ) -> futures_util::future::BoxFuture<'a, Result<beale_contracts::swarm_compute::Response>> {
        Box::pin(async move {
            let release = matches!(
                request,
                beale_contracts::swarm_compute::Request::Release { .. }
            );
            let response = self.inner.call(host, request).await?;
            if release {
                anyhow::bail!("synthetic release acknowledgement loss")
            }
            Ok(response)
        })
    }
    fn endpoint(
        &self,
        host: &str,
        resource: &beale_contracts::swarm_compute::Resource,
    ) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}
#[tokio::test]
async fn cancel_task_recovers_release_after_compute_edit_and_prevents_replacement() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut create = operator_request(&f, "cancel-reserved", Priority::Normal);
    create.spec.purpose = Purpose::Validation;
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap(); // Ready guest and run, no dispatched assignment.
    let task = current(&f, &saved.task.id);
    f.service
        .change_task_compute(&client::compute::Change {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "compute-before-cancel".into(),
            expected_revision: task.revision,
            cluster_id: Some(cluster.id),
        })
        .await
        .unwrap();
    let request = request(&current(&f, &task.id));
    let receipt = f.service.cancel_task(&request).await.unwrap();
    assert!(f.service.get(&job.run_id).unwrap().finished());
    let service = Service::new(
        f.service.db.clone(),
        f.service.journal.clone(),
        Registry::default(),
        Arc::new(LoseRelease {
            inner: f.service.allocator.hosts.clone(),
        }),
    )
    .unwrap();
    assert!(service.tick().await.is_err());
    assert_eq!(current(&f, &task.id).status, TaskStatus::Cancelled);
    assert!(
        service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert_eq!(reopened.cancel_task(&request).await.unwrap(), receipt);
    reopened
        .db
        .with_connection(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM swarm_compute_cancellations",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM swarm_compute_replacements", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert!(db.query_row(
                "SELECT released FROM swarm_compute_placements WHERE assignment_id=?1",
                [&job.run_id],
                |r| r.get::<_, bool>(0)
            )?);
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
}
#[tokio::test]
async fn cancel_task_rolls_back_state_and_cleanup_if_receipt_commit_fails() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let create = operator_request(&f, "cancel-rollback", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap();
    let task = current(&f, &saved.task.id);
    let run = f.service.get(&job.run_id).unwrap();
    let request = request(&task);
    f.service.db.with_connection(|db|{db.execute_batch("CREATE TRIGGER fail_example_cancel BEFORE INSERT ON swarm_task_cancel_receipts BEGIN SELECT RAISE(ABORT,'synthetic commit failure'); END;")?;Ok(())}).unwrap();
    assert!(f.service.cancel_task(&request).await.is_err());
    assert_eq!(current(&f, &task.id), task);
    assert_eq!(f.service.get(&job.run_id).unwrap(), run);
    f.service
        .db
        .with_connection(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM swarm_compute_cancellations",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            db.execute_batch("DROP TRIGGER fail_example_cancel")?;
            Ok(())
        })
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.cancel_task(&request).await.unwrap();
    let mut conflict = request.clone();
    conflict.expected_revision += 1;
    assert!(reopened.cancel_task(&conflict).await.is_err());
    reopened.tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Cancelled);
}

#[tokio::test]
async fn cancel_task_reconciles_unknown_reservation_without_creating_run() {
    struct LoseReserve {
        inner: Arc<dyn allocation::Hosts>,
    }
    impl allocation::Hosts for LoseReserve {
        fn call<'a>(
            &'a self,
            host: &'a str,
            request: beale_contracts::swarm_compute::Request,
        ) -> futures_util::future::BoxFuture<'a, Result<beale_contracts::swarm_compute::Response>>
        {
            Box::pin(async move {
                let reserve = matches!(
                    request,
                    beale_contracts::swarm_compute::Request::Reserve { .. }
                );
                let response = self.inner.call(host, request).await?;
                if reserve {
                    anyhow::bail!("synthetic reservation response loss")
                }
                Ok(response)
            })
        }
        fn endpoint(
            &self,
            host: &str,
            resource: &beale_contracts::swarm_compute::Resource,
        ) -> Result<String> {
            self.inner.endpoint(host, resource)
        }
    }
    let f = Fixture::new().await;
    let _app = router(&f);
    let saved = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "cancel-unknown-reservation",
            Priority::Normal,
        ))
        .unwrap();
    let job = prepare_manual(&f, &saved.task);
    let service = Service::new(
        f.service.db.clone(),
        f.service.journal.clone(),
        Registry::default(),
        Arc::new(LoseReserve {
            inner: f.service.allocator.hosts.clone(),
        }),
    )
    .unwrap();
    assert!(service.tick().await.is_err());
    assert!(service.db.session(&job.session_id).unwrap().is_none());
    service
        .cancel_task(&request(&current(&f, &saved.task.id)))
        .await
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert!(reopened.db.session(&job.session_id).unwrap().is_none());
    assert!(reopened.get(&job.run_id).is_err());
    reopened
        .db
        .with_connection(|db| {
            assert!(db.query_row(
                "SELECT released FROM swarm_compute_slots WHERE assignment_id=?1",
                [&job.run_id],
                |r| r.get::<_, bool>(0)
            )?);
            Ok(())
        })
        .unwrap();
}
#[tokio::test]
async fn task_waiting_on_an_invalidated_dependency_says_so_and_can_be_cancelled() {
    let f = Fixture::new().await;
    let app = router(&f);
    let dependency = tasks::create(&f, "dead-dependency", Priority::Normal, vec![]);
    let dependent = tasks::create(
        &f,
        "dead-dependent",
        Priority::Normal,
        vec![dependency.id.clone()],
    );
    let admission = tasks::enqueue(&f, &dependent, "dead-dependent-queue");
    f.service.tick().await.unwrap();
    let waiting = current(&f, &dependent.id);
    assert_eq!(waiting.status, TaskStatus::Blocked);
    assert_eq!(
        waiting.status_reason.as_deref(),
        Some("Waiting for task dependencies.")
    );
    f.service
        .tool(
            &f.root,
            "dead-dependency-invalidate",
            beale_swarm::TASK_INVALIDATE,
            json!({"task_id":dependency.id,"expected_revision":dependency.revision,
                "reason":"Synthetic prerequisite was removed.","evidence_refs":[]}),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let dead = current(&f, &dependent.id);
    assert_eq!(dead.status, TaskStatus::Blocked);
    assert!(
        dead.status_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("invalidated"))
    );
    // The dependent never started, so the operator can still cancel it.
    assert!(read(&app, &query(&f, &dependent.id)).await.can_cancel);
    f.service.cancel_task(&request(&dead)).await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(current(&f, &dependent.id).status, TaskStatus::Cancelled);
    assert!(
        f.service
            .journal
            .observation(&admission.agent.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
}
