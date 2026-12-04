use super::*;
use beale_contracts::compute::*;
use client::compute::{Change, Changed};
fn current(f: &Fixture, id: &str) -> Task {
    beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}
fn change(task: &Task, cluster_id: Option<uuid::Uuid>) -> Change {
    Change {
        version: client::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id.clone(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        expected_revision: task.revision,
        cluster_id,
    }
}
#[tokio::test]
async fn task_compute_edit_roundtrip_replays_after_start_and_preserves_creation_receipt() {
    let f = Fixture::new().await;
    let app = router(&f);
    let cluster = remote_cluster(&f);
    let mut create = operator_request(&f, "compute-detail", Priority::Normal);
    create.cluster_id = Some(cluster.id);
    create.spec.purpose = Purpose::Validation;
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    let detail = read(&app, &query(&f, &saved.task.id)).await;
    let compute = detail.compute.unwrap();
    assert_eq!(compute.label, cluster.name);
    assert!(compute.editable);
    assert!(!compute.inherited);
    let request = change(&saved.task, Some(uuid::Uuid::from_u128(2)));
    let body = serde_json::to_value(&request).unwrap();
    assert_eq!(
        send_to(
            &app,
            client::compute::PATH,
            body.clone(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let response = send_to(
        &app,
        client::compute::PATH,
        body.clone(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let changed: Changed = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_REQUEST_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    changed.validate(&request).unwrap();
    assert_eq!(
        read(&app, &query(&f, &saved.task.id))
            .await
            .compute
            .unwrap()
            .label,
        "Example cluster"
    );
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(placed_host(&f, &job.run_id), LOCAL_HOST);
    assert_eq!(
        reopened.change_task_compute(&request).await.unwrap(),
        changed
    );
    assert!(
        !reopened
            .task_compute(&saved.task.workspace_id, &saved.task.id)
            .unwrap()
            .editable
    );
    let replay = reopened.store.submit_task(&create).unwrap();
    replay.validate(&create).unwrap();
    assert_eq!(replay.task.id, saved.task.id);
    assert_eq!(replay.cluster_id, Some(cluster.id));
    assert!(
        reopened
            .change_task_compute(&change(&current(&f, &saved.task.id), Some(cluster.id)))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn task_compute_edit_rejects_stale_foreign_missing_and_nonqueued_requests() {
    let f = Fixture::new().await;
    let app = router(&f);
    let cluster = remote_cluster(&f);
    let create = operator_request(&f, "compute-validation", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let mut request = change(&saved.task, Some(cluster.id));
    request.cluster_id = Some(uuid::Uuid::from_u128(999));
    assert!(f.service.change_task_compute(&request).await.is_err());
    request.cluster_id = None;
    request.expected_revision += 1;
    assert!(f.service.change_task_compute(&request).await.is_err());
    request.expected_revision = saved.task.revision;
    request.workspace_id = "workspace-foreign".into();
    assert_eq!(
        send_to(
            &app,
            client::compute::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    request.workspace_id = saved.task.workspace_id.clone();
    let response = f.service.change_task_compute(&request).await.unwrap();
    let mut conflict = request.clone();
    conflict.cluster_id = Some(cluster.id);
    assert!(f.service.change_task_compute(&conflict).await.is_err());
    assert_eq!(
        f.service.change_task_compute(&request).await.unwrap(),
        response
    );
    let mut plan = create.clone();
    plan.operation_id = "compute-plan".into();
    plan.queue = false;
    let plan = f.service.store.submit_task(&plan).unwrap().task;
    assert!(
        !f.service
            .task_compute(&plan.workspace_id, &plan.id)
            .unwrap()
            .editable
    );
    assert!(
        f.service
            .change_task_compute(&change(&plan, None))
            .await
            .is_err()
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(
            &app,
            client::compute::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn task_compute_edit_fences_dispatched_assignment_before_status_acknowledgement() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let create = operator_request(&f, "compute-dispatched", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    // Model a crash after durable dispatch but before task/attempt acknowledgement.
    f.service.db.with_connection(|db| {
        db.execute("UPDATE swarm_task_records SET document=json_set(document,'$.status','queued') WHERE id=?1",[&saved.task.id])?;
        db.execute("UPDATE swarm_task_attempts SET status='queued',document=json_set(document,'$.status','queued','$.started_at_ms',NULL) WHERE task_id=?1",[&saved.task.id])?;
        Ok(())
    }).unwrap();
    assert!(
        f.service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_some()
    );
    assert!(
        !f.service
            .task_compute(&saved.task.workspace_id, &saved.task.id)
            .unwrap()
            .editable
    );
    assert!(
        f.service
            .change_task_compute(&change(&current(&f, &saved.task.id), None))
            .await
            .is_err()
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
async fn task_compute_edit_recovers_reserved_work_after_lost_release_and_same_host_switch() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let container = Container {
        id: uuid::Uuid::from_u128(20),
        name: "Example alternate container".into(),
        ..test_container()
    };
    save_compute(&f, Edit::SaveContainer(container.clone()));
    let cluster = Cluster {
        id: uuid::Uuid::from_u128(21),
        name: "Example alternate compute".into(),
        workspace_scope: WorkspaceScope::default(),
        members: vec![Member {
            id: MemberId::Container { id: container.id },
            label: container.name.clone(),
        }],
    };
    save_compute(&f, Edit::SaveCluster(cluster.clone()));
    let create = operator_request(&f, "compute-reserved", Priority::Normal);
    let saved = f.service.store.submit_task(&create).unwrap();
    let job = prepare_manual(&f, &saved.task);
    f.service.tick().await.unwrap(); // Run exists and guest ready, but no execution dispatched.
    assert!(f.service.db.session(&job.session_id).unwrap().is_some());
    assert!(
        f.service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let request = change(&current(&f, &saved.task.id), Some(cluster.id));
    f.service.change_task_compute(&request).await.unwrap();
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
    assert!(
        service
            .journal
            .observation(&job.run_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .task_compute(&saved.task.workspace_id, &saved.task.id)
            .unwrap()
            .editable
    );
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.get(&job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert_eq!(
        reopened
            .db
            .session_compute(&job.session_id)
            .unwrap()
            .discovery,
        Some(cluster.id)
    );
    f.service.db.with_connection(|db| {
        let candidate:String=db.query_row("SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1",[&job.run_id],|r|r.get(0))?;
        let candidate:allocation::Candidate=serde_json::from_str(&candidate)?;
        assert!(matches!(candidate.resource,beale_contracts::swarm_compute::Resource::Container {definition} if definition.id==container.id));
        let old_released:bool=db.query_row("SELECT released FROM swarm_compute_slots WHERE assignment_id=?1",[&job.run_id],|r|r.get(0))?;
        assert!(old_released);
        let reservation:String=db.query_row("SELECT reservation_id FROM swarm_compute_reservation_ids WHERE assignment_id=?1",[&job.run_id],|r|r.get(0))?;
        assert_ne!(reservation,job.run_id);
        let active:bool=db.query_row("SELECT released=0 FROM swarm_compute_slots WHERE assignment_id=?1",[reservation],|r|r.get(0))?;
        assert!(active);Ok(())
    }).unwrap();
    assert_eq!(
        reopened
            .change_task_compute(&request)
            .await
            .unwrap()
            .request,
        request
    );
    f.complete(&job.run_id, Ending::Answer);
    reopened.tick().await.unwrap();
    let active: i64 = f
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
    assert_eq!(active, 1); // Only the fixture's original root remains.
}

#[tokio::test]
async fn task_compute_edit_overrides_inherited_run_without_changing_other_agents() {
    let f = Fixture::new().await;
    let app = router(&f);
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
                &Selection {
                    discovery: Some(uuid::Uuid::from_u128(2)),
                    validation: Some(cluster.id),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    let task = tasks::create(&f, "compute-inherited", Priority::Normal, vec![]);
    let admission = tasks::enqueue(&f, &task, "queue-compute-inherited");
    let detail = read(&app, &query(&f, &task.id)).await.compute.unwrap();
    assert!(detail.inherited && detail.editable);
    assert_eq!(detail.cluster_id, Some(cluster.id));
    let request = change(&current(&f, &task.id), Some(uuid::Uuid::from_u128(2)));
    f.service.change_task_compute(&request).await.unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(placed_host(&f, &admission.agent.assignment_id), LOCAL_HOST);
    assert_eq!(
        f.service
            .db
            .session_compute(&f.root.session_id)
            .unwrap()
            .validation,
        Some(cluster.id)
    );
    assert!(
        !read(&app, &query(&f, &task.id))
            .await
            .compute
            .unwrap()
            .inherited
    );
}

#[tokio::test]
async fn task_compute_edit_after_unknown_reservation_restarts_on_new_cluster() {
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
                let reserved = matches!(
                    request,
                    beale_contracts::swarm_compute::Request::Reserve { .. }
                );
                let response = self.inner.call(host, request).await?;
                if reserved {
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
    let cluster = remote_cluster(&f);
    let mut create = operator_request(&f, "compute-unknown-reservation", Priority::Normal);
    create.spec.purpose = Purpose::Validation;
    let saved = f.service.store.submit_task(&create).unwrap();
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
        .change_task_compute(&change(&current(&f, &saved.task.id), Some(cluster.id)))
        .await
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(placed_host(&f, &job.run_id), "remote-example");
    assert_eq!(
        reopened.get(&job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
}
