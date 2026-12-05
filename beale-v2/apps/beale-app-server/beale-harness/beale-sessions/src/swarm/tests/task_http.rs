use super::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use beale_contracts::swarm::tasks::{client, *};
use tower::ServiceExt;

fn router(f: &Fixture) -> Router {
    f.service
        .db
        .replace_workspaces(&[beale_storage::WorkspaceRow {
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
            id: f.root.workspace_id.clone(),
            name: "Example workspace".into(),
            directory: "example-workspace".into(),
        }])
        .unwrap();
    let state = crate::build_state(
        "example-control-token".into(),
        beale_workspaces::WorkspaceStore::at(f.path.clone()).unwrap(),
    )
    .unwrap();
    assert!(state.swarm.set(f.service.clone()).is_ok());
    crate::session_router(state)
}
fn query(f: &Fixture, id: &str) -> client::Request {
    client::Request {
        version: client::VERSION,
        workspace_id: f.root.workspace_id.clone(),
        query: TaskQuery {
            task_id: id.into(),
            after_id: String::new(),
            limit: 2,
        },
    }
}

#[tokio::test]
async fn execution_snapshot_tracks_agents_messages_and_empty_started_resources() {
    use beale_contracts::{
        runner::{Progress, ProgressUpdate},
        swarm::execution,
    };
    let f = Fixture::with_limit(2).await;
    let app = router(&f);
    let request = execution::Request {
        version: execution::VERSION,
        workspace_id: f.root.workspace_id.clone(),
        session_id: f.root.session_id.clone(),
    };
    let encoded = serde_json::to_string(&ProgressUpdate {
        sequence: 1,
        event: Progress::Commentary {
            text: "Inspecting synthetic evidence".into(),
        },
    })
    .unwrap();
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_progress(assignment_id,operation_id,document,sequence) VALUES(?1,'progress-example',?2,1)",
            params![f.root.lease.assignment_id, encoded])?;
        Ok(())
    }).unwrap();
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let snapshot: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    snapshot.validate(&request).unwrap();
    assert_eq!(snapshot.servers.len(), 1);
    assert_eq!(snapshot.servers[0].resources.len(), 1);
    let resource = &snapshot.servers[0].resources[0];
    assert_eq!(resource.max_concurrent_agents, 2);
    assert!(resource.prepared);
    assert_eq!(resource.agents.len(), 1);
    assert_eq!(
        resource.agents[0].last_message,
        "Inspecting synthetic evidence"
    );

    let other = execution::Request {
        session_id: "session-other".into(),
        ..request.clone()
    };
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&other).unwrap(),
        "example-control-token",
    )
    .await;
    let isolated: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(isolated.servers.is_empty());

    let update = serde_json::to_string(&ProgressUpdate {
        sequence: 2,
        event: Progress::Commentary {
            text: "Verifying synthetic behavior".into(),
        },
    })
    .unwrap();
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_progress(assignment_id,operation_id,document,sequence) VALUES(?1,'progress-second',?2,2)",
            params![f.root.lease.assignment_id, update])?;
        Ok(())
    }).unwrap();
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    let refreshed: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        refreshed.servers[0].resources[0].agents[0].last_message,
        "Verifying synthetic behavior"
    );

    let long_update = serde_json::to_string(&ProgressUpdate {
        sequence: 3,
        event: Progress::Commentary {
            text: "é".repeat(1500),
        },
    })
    .unwrap();
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_progress(assignment_id,operation_id,document,sequence) VALUES(?1,'progress-third',?2,3)",
            params![f.root.lease.assignment_id, long_update])?;
        Ok(())
    }).unwrap();
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let bounded: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        bounded.servers[0].resources[0].agents[0].last_message.len(),
        2048
    );

    let child = f.child(&f.root, "parallel-example");
    f.service.tick().await.unwrap();
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    let occupied: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(occupied.servers[0].resources[0].max_concurrent_agents, 2);
    assert_eq!(occupied.servers[0].resources[0].agents.len(), 2);
    assert!(
        occupied.servers[0].resources[0]
            .agents
            .iter()
            .any(|agent| agent.id == child.id)
    );

    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE swarm_compute_placements SET released=1 WHERE runtime_id=?1",
                [&occupied.servers[0].resources[0].id],
            )?;
            db.execute("UPDATE swarm_compute_instances SET prepared=0", [])?;
            Ok(())
        })
        .unwrap();
    let response = send_to(
        &app,
        execution::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    let empty: execution::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), execution::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(empty.servers[0].resources[0].agents.len(), 0);
    assert!(!empty.servers[0].resources[0].prepared);

    assert_eq!(
        send_to(
            &app,
            execution::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(
            &app,
            execution::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn sidebar_counts_and_pages_cover_all_registered_scoped_workspaces() {
    use client::sidebar as feed;
    let f = Fixture::new().await;
    let app = router(&f);
    let store = beale_swarm::tasks::TaskStore::open(f.service.db.clone()).unwrap();
    let seed = tasks::create(&f, "seed", Priority::Normal, vec![]);
    f.service
        .db
        .replace_workspaces(&[
            beale_storage::WorkspaceRow {
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
                id: f.root.workspace_id.clone(),
                name: "Example".into(),
                directory: "example-workspace".into(),
            },
            beale_storage::WorkspaceRow {
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
                id: "workspace-second".into(),
                name: "Second example".into(),
                directory: "example-second".into(),
            },
        ])
        .unwrap();
    for (index, status) in [
        TaskStatus::Queued,
        TaskStatus::Running,
        TaskStatus::Blocked,
        TaskStatus::Completed,
        TaskStatus::Failed,
        TaskStatus::Cancelled,
        TaskStatus::Invalidated,
    ]
    .into_iter()
    .enumerate()
    {
        let task = store
            .create(
                "workspace-second",
                &format!("create-{index}"),
                Origin::Operator,
                seed.spec.clone(),
            )
            .unwrap();
        // Synthetic stored states isolate summary classification from scheduling.
        f.service.db.with_connection(|db| {db.execute("UPDATE swarm_task_records SET document=json_set(document,'$.status',?2,'$.created_at_ms',100) WHERE id=?1",params![task.id,serde_json::to_value(status)?.as_str()])?;Ok(())}).unwrap();
    }
    store
        .create(
            "workspace-removed",
            "hidden",
            Origin::Operator,
            seed.spec.clone(),
        )
        .unwrap();
    let mut request = feed::Request {
        version: client::VERSION,
        filter: feed::Filter::Queued,
        after: None,
        limit: 1,
    };
    assert_eq!(
        send_to(
            &app,
            feed::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let mut seen = std::collections::BTreeSet::new();
    for filter in feed::Filter::ALL {
        request.filter = filter;
        request.after = None;
        loop {
            let response = send_to(
                &app,
                feed::PATH,
                serde_json::to_value(&request).unwrap(),
                "example-control-token",
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            let response: feed::Response = serde_json::from_slice(
                &to_bytes(response.into_body(), feed::MAX_BYTES)
                    .await
                    .unwrap(),
            )
            .unwrap();
            response.validate(&request).unwrap();
            assert_eq!(
                response.counts,
                feed::Counts {
                    queued: 2,
                    working: 1,
                    waiting: 1,
                    done: 4
                }
            );
            for task in &response.tasks {
                assert!(seen.insert(task.id.clone()));
                assert_ne!(task.workspace_id, "workspace-removed");
            }
            if let Some(cursor) = response.next {
                request.after = Some(cursor);
            } else {
                break;
            }
        }
    }
    assert_eq!(seen.len(), 8);
    f.service
        .db
        .set_extension_scope(
            "feature",
            beale_swarm::FEATURE_ID,
            false,
            std::slice::from_ref(&f.root.workspace_id),
        )
        .unwrap();
    request.filter = feed::Filter::Queued;
    request.after = None;
    let response = send_to(
        &app,
        feed::PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    let response: feed::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), feed::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        response.counts,
        feed::Counts {
            queued: 1,
            ..Default::default()
        }
    );
    assert_eq!(response.tasks[0].id, seed.id);
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(
            &app,
            feed::PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}
async fn send(app: &Router, body: Value, token: &str) -> axum::response::Response {
    send_to(app, client::PATH, body, token).await
}
async fn send_to(app: &Router, path: &str, body: Value, token: &str) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap()
}
async fn read(app: &Router, request: &client::Request) -> client::Response {
    let response = send(
        app,
        serde_json::to_value(request).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response: client::Response = serde_json::from_slice(
        &to_bytes(response.into_body(), client::MAX_RESPONSE_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    response.validate(request).unwrap();
    response
}
#[tokio::test]
async fn task_http_enforces_control_auth_registry_scope_feature_and_bounds() {
    let f = Fixture::new().await;
    let app = router(&f);
    let request = query(&f, "");
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&request).unwrap(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let mut invalid = request.clone();
    invalid.version += 1;
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&invalid).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    invalid = request.clone();
    invalid.query.limit = 500;
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&invalid).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    let mut body = serde_json::to_value(&request).unwrap();
    body["dispatch"] = true.into();
    assert_eq!(
        send(&app, body, "example-control-token").await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    invalid = request.clone();
    invalid.workspace_id = "workspace-other".into();
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&invalid).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let seed = tasks::create(&f, "seed", Priority::Normal, vec![]);
    let foreign = beale_swarm::tasks::TaskStore::open(f.service.db.clone())
        .unwrap()
        .create("workspace-other", "other", Origin::Operator, seed.spec)
        .unwrap();
    assert_eq!(
        send(
            &app,
            serde_json::to_value(query(&f, &foreign.id)).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let oversized = Value::String("x".repeat(client::MAX_REQUEST_BYTES + 1));
    assert_eq!(
        send(&app, oversized, "example-control-token")
            .await
            .status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    f.service
        .db
        .set_extension_scope("feature", beale_swarm::FEATURE_ID, false, &[])
        .unwrap();
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    f.service
        .db
        .set_extension_scope("feature", beale_swarm::FEATURE_ID, true, &[])
        .unwrap();
    f.service.db.replace_workspaces(&[]).unwrap();
    assert_eq!(
        send(
            &app,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert!(
        beale_swarm::tasks::TaskStore::open(f.service.db.clone())
            .unwrap()
            .get(&seed.workspace_id, &seed.id)
            .is_ok()
    );
}

#[tokio::test]
async fn task_http_pages_plans_and_preserves_attempts_and_decisions_across_runs() {
    let f = Fixture::new().await;
    let app = router(&f);
    let task = tasks::create(&f, "task", Priority::High, vec![]);
    for index in 0..2 {
        tasks::create(&f, &format!("plan-{index}"), Priority::Low, vec![]);
    }
    let mut request = query(&f, "");
    let first = read(&app, &request).await;
    let TaskObservation::List {
        tasks,
        next_after_id,
    } = first.observation
    else {
        panic!("expected list")
    };
    assert_eq!(tasks.len(), 2);
    request.query.after_id = next_after_id.unwrap();
    let TaskObservation::List {
        tasks,
        next_after_id,
    } = read(&app, &request).await.observation
    else {
        panic!("expected list")
    };
    assert_eq!(tasks.len(), 1);
    assert!(next_after_id.is_none());
    let first = tasks::enqueue(&f, &task, "first");
    f.service.tick().await.unwrap();
    f.complete(&first.agent.assignment_id, Ending::Interrupted);
    f.service.tick().await.unwrap();
    let store = beale_swarm::tasks::TaskStore::open(f.service.db.clone()).unwrap();
    let saved = store.get(&task.workspace_id, &task.id).unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "second-run-example".into();
    root.agent_id = "second-root-example".into();
    root.checkpoint.revision = 0;
    f.service
        .start(
            root.clone(),
            profile(),
            FlowId::lineage(),
            "Synthetic retry".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let second = f
        .service
        .queue_task(
            &root.lease.assignment_id,
            &root.agent_id,
            "second",
            &QueueTask {
                task_id: task.id.clone(),
                expected_revision: saved.revision,
                role: "worker".into(),
            },
        )
        .unwrap();
    f.service.tick().await.unwrap();
    f.complete(&second.agent.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let saved = store.get(&task.workspace_id, &task.id).unwrap();
    f.service
        .store
        .decide_task(
            &root.lease.assignment_id,
            &root.agent_id,
            "complete",
            &DecideTask {
                task_id: task.id.clone(),
                expected_revision: saved.revision,
                decision: DecisionKind::Complete,
                reason: "Synthetic criteria satisfied.".into(),
                evidence_refs: vec!["artifact-example".into()],
            },
        )
        .unwrap();
    let before = f.service.get(&root.lease.assignment_id).unwrap();
    let detail = read(&app, &query(&f, &task.id)).await;
    let TaskObservation::Detail {
        task,
        attempts,
        decision,
        ..
    } = detail.observation
    else {
        panic!("expected detail")
    };
    assert_eq!(task.status, TaskStatus::Completed);
    assert_eq!(attempts.len(), 2);
    assert_ne!(attempts[0].attempt.run_id, attempts[1].attempt.run_id);
    assert!(attempts.iter().all(|item| item.outcome.is_some()));
    assert_eq!(
        decision.unwrap().request.evidence_refs,
        vec!["artifact-example"]
    );
    assert_eq!(f.service.get(&root.lease.assignment_id).unwrap(), before);
}

fn operator_request(f: &Fixture, operation: &str, priority: Priority) -> client::operator::Submit {
    client::operator::Submit {
        version: client::VERSION,
        workspace_id: f.root.workspace_id.clone(),
        operation_id: operation.into(),
        queue: true,
        cluster_id: Some(uuid::Uuid::from_u128(2)),
        spec: TaskSpec {
            description: "Inspect example fixture".into(),
            instructions: "Inspect synthetic input.".into(),
            invalidation_condition: "Fixture removed.".into(),
            completion_criteria: "Record evidence.".into(),
            priority,
            purpose: Purpose::Discovery,
            depends_on: vec![],
        },
    }
}
fn prepare_manual(f: &Fixture, task: &Task) -> beale_swarm::store::ManualTask {
    let job = f
        .service
        .store
        .pending_manual_tasks(crate::runner::now())
        .unwrap()
        .into_iter()
        .find(|j| j.task.id == task.id)
        .unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = job.run_id.clone();
    root.session_id = job.session_id.clone();
    root.agent_id = job.agent_id.clone();
    root.parent_agent_id = None;
    root.purpose = task.spec.purpose;
    root.checkpoint = Checkpoint {
        schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
        revision: 0,
        state: LoopState::new(
            MessageFormat::Responses,
            vec![json!({"role":"user","content":"Example manual task"})],
        ),
    };
    f.service
        .store
        .prepare_manual_task(
            &task.id,
            &serde_json::to_value(Template {
                root,
                profile: profile(),
                continuations: std::collections::BTreeMap::new(),
            })
            .unwrap(),
        )
        .unwrap();
    job
}
fn restart_manual(f: &Fixture) -> Service {
    Service::new(
        HostDatabase::open(&f.path).unwrap(),
        Journal::open(HostDatabase::open(&f.path).unwrap()).unwrap(),
        Registry::default(),
        f.service.allocator.hosts.clone(),
    )
    .unwrap()
}
#[tokio::test]
async fn manual_task_without_active_run_is_queued_and_harness_starts_exactly_once() {
    use client::operator::*;
    let f = Fixture::new().await;
    let app = router(&f);
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert!(f.service.store.active().unwrap().is_empty());
    let request = operator_request(&f, "manual-start", Priority::Normal);
    let body = serde_json::to_value(&request).unwrap();
    assert_eq!(
        send_to(&app, SUBMIT_PATH, body.clone(), "example-runner-token")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let response = send_to(&app, SUBMIT_PATH, body.clone(), "example-control-token").await;
    assert_eq!(response.status(), StatusCode::OK);
    let saved: Submitted =
        serde_json::from_slice(&to_bytes(response.into_body(), MAX_BYTES).await.unwrap()).unwrap();
    saved.validate(&request).unwrap();
    assert_eq!(saved.task.status, TaskStatus::Queued);
    assert!(saved.attempt.is_none());
    assert!(f.service.store.active().unwrap().is_empty());
    let job = prepare_manual(&f, &saved.task);
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    let run = reopened.get(&job.run_id).unwrap();
    assert_eq!(run.root_agent_id, job.agent_id);
    assert!(run.agents[0].parent_id.is_none());
    assert_eq!(run.agents[0].status, AgentStatus::Running);
    let replay = reopened.store.submit_task(&request).unwrap();
    assert_eq!(replay.task.id, saved.task.id);
    assert_eq!(replay.attempt.as_ref().unwrap().run_id, job.run_id);
    assert_eq!(replay.attempt.as_ref().unwrap().id, job.attempt_id);
    assert!(
        reopened
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .is_empty()
    );
    assert!(f.service.db.session(&job.session_id).unwrap().is_some());
    reopened.tick().await.unwrap();
    assert_eq!(reopened.get(&job.run_id).unwrap().agents.len(), 1);
    let response = send_to(&app, SUBMIT_PATH, body, "example-control-token").await;
    assert_eq!(response.status(), StatusCode::OK);
    let replay: Submitted =
        serde_json::from_slice(&to_bytes(response.into_body(), MAX_BYTES).await.unwrap()).unwrap();
    replay.validate(&request).unwrap();
    assert_eq!(replay.attempt.unwrap().id, job.attempt_id);
}

#[tokio::test]
async fn manual_capacity_wait_survives_restart_and_dispatches_by_priority() {
    let f = Fixture::with_limit(1).await;
    let _app = router(&f);
    let low = operator_request(&f, "manual-low", Priority::Low);
    let high = operator_request(&f, "manual-high", Priority::High);
    let low_job = prepare_manual(&f, &f.service.store.submit_task(&low).unwrap().task);
    let high_job = prepare_manual(&f, &f.service.store.submit_task(&high).unwrap().task);
    f.service.tick().await.unwrap();
    assert!(f.service.get(&low_job.run_id).is_err() && f.service.get(&high_job.run_id).is_err());
    assert!(
        f.service
            .db
            .session(&high_job.session_id)
            .unwrap()
            .is_none()
    );
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    assert!(reopened.get(&high_job.run_id).is_err());
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.get(&high_job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert!(reopened.get(&low_job.run_id).is_err());
    f.complete(&high_job.run_id, Ending::Answer);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.get(&low_job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
}

#[tokio::test]
async fn manual_admission_checks_scope_and_does_not_require_provider_configuration() {
    use client::operator::*;
    let f = Fixture::new().await;
    let app = router(&f);
    let mut request = operator_request(&f, "manual-boundary", Priority::Normal);
    request.spec.description.clear();
    assert_eq!(
        send_to(
            &app,
            SUBMIT_PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    request.spec.description = "Example plan".into();
    request.workspace_id = "workspace-removed".into();
    assert_eq!(
        send_to(
            &app,
            SUBMIT_PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    request.workspace_id = f.root.workspace_id.clone();
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        send_to(
            &app,
            SUBMIT_PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    assert_eq!(
        send_to(
            &app,
            SUBMIT_PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token"
        )
        .await
        .status(),
        StatusCode::OK
    );
    let queued = f.service.store.submit_task(&request).unwrap();
    assert_eq!(queued.task.status, TaskStatus::Queued);
    assert!(queued.attempt.is_none());
    request.operation_id = "manual-plan-only".into();
    request.queue = false;
    let plan = f.service.store.submit_task(&request).unwrap();
    assert_eq!(plan.task.status, TaskStatus::Planned);
    assert_eq!(
        f.service
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .len(),
        1
    );
    let mut conflict = request.clone();
    conflict.queue = true;
    assert!(f.service.store.submit_task(&conflict).is_err());
}

#[tokio::test]
async fn manual_reservation_response_loss_recovers_without_replacement_run() {
    struct LostReserve {
        inner: Arc<dyn allocation::Hosts>,
        lost: std::sync::atomic::AtomicBool,
    }
    impl allocation::Hosts for LostReserve {
        fn call<'a>(
            &'a self,
            host: &'a str,
            request: beale_contracts::swarm_compute::Request,
        ) -> futures_util::future::BoxFuture<'a, Result<beale_contracts::swarm_compute::Response>>
        {
            Box::pin(async move {
                let response = self.inner.call(host, request).await?;
                if matches!(
                    response,
                    beale_contracts::swarm_compute::Response::Reserved { .. }
                ) && !self.lost.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    anyhow::bail!("synthetic response loss");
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
    let mut request = operator_request(&f, "manual-disconnect", Priority::Normal);
    request.cluster_id = Some(cluster.id);
    request.spec.purpose = Purpose::Validation;
    let job = prepare_manual(&f, &f.service.store.submit_task(&request).unwrap().task);
    let service = Service::new(
        f.service.db.clone(),
        f.service.journal.clone(),
        Registry::default(),
        Arc::new(LostReserve {
            inner: f.service.allocator.hosts.clone(),
            lost: std::sync::atomic::AtomicBool::new(false),
        }),
    )
    .unwrap();
    assert!(service.tick().await.is_err());
    assert!(service.get(&job.run_id).is_err());
    assert!(service.db.session(&job.session_id).unwrap().is_none());
    service
        .store
        .manual_task_wait(&job, "Retry startup", 0)
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    let run = reopened.get(&job.run_id).unwrap();
    assert_eq!(run.root_agent_id, job.agent_id);
    assert_eq!(run.agents[0].status, AgentStatus::Running);
    assert_eq!(placed_host(&f, &job.run_id), "remote-example");
    let replay = reopened.store.submit_task(&request).unwrap();
    assert_eq!(replay.attempt.unwrap().id, job.attempt_id);
}

#[tokio::test]
async fn manual_run_creation_rolls_back_session_attempt_and_run_together() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "manual-rollback", Priority::Normal);
    request.cluster_id = Some(cluster.id);
    request.spec.purpose = Purpose::Validation;
    let job = prepare_manual(&f, &f.service.store.submit_task(&request).unwrap().task);
    f.service.db.with_connection(|db| { db.execute_batch("CREATE TRIGGER fail_example_manual_attempt BEFORE INSERT ON swarm_task_attempts BEGIN SELECT RAISE(ABORT,'synthetic commit interruption'); END;")?;Ok(()) }).unwrap();
    assert!(f.service.tick().await.is_err());
    assert!(f.service.get(&job.run_id).is_err());
    assert!(f.service.db.session(&job.session_id).unwrap().is_none());
    assert!(
        f.service
            .store
            .submit_task(&request)
            .unwrap()
            .attempt
            .is_none()
    );
    f.service
        .db
        .with_connection(|db| {
            db.execute_batch("DROP TRIGGER fail_example_manual_attempt")?;
            Ok(())
        })
        .unwrap();
    f.service
        .store
        .manual_task_wait(&job, "Retry startup", 0)
        .unwrap();
    let reopened = restart_manual(&f);
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.get(&job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert_eq!(
        reopened
            .store
            .submit_task(&request)
            .unwrap()
            .attempt
            .unwrap()
            .id,
        job.attempt_id
    );
}

#[tokio::test]
async fn manual_invalidation_prevents_run_creation() {
    let f = Fixture::with_limit(1).await;
    let _app = router(&f);
    let request = operator_request(&f, "manual-invalidated", Priority::Normal);
    let task = f.service.store.submit_task(&request).unwrap().task;
    let job = prepare_manual(&f, &task);
    f.service
        .store
        .decide_task(
            &f.root.lease.assignment_id,
            &f.root.agent_id,
            "invalidate-manual",
            &DecideTask {
                task_id: task.id,
                expected_revision: task.revision,
                decision: DecisionKind::Invalidate,
                reason: "Synthetic fixture removed.".into(),
                evidence_refs: vec![],
            },
        )
        .unwrap();
    f.service.tick().await.unwrap();
    assert!(f.service.get(&job.run_id).is_err());
    assert!(
        f.service
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.service.store.submit_task(&request).unwrap().task.status,
        TaskStatus::Invalidated
    );
}

fn save_compute(f: &Fixture, edit: beale_contracts::compute::Edit) {
    f.service
        .db
        .edit_compute_inventory(beale_contracts::compute::Mutation {
            expected_revision: f.service.db.compute_inventory().unwrap().revision,
            edit,
        })
        .unwrap();
}
fn remote_cluster(f: &Fixture) -> beale_contracts::compute::Cluster {
    use beale_contracts::compute::*;
    save_compute(
        f,
        Edit::SaveContainer(Container {
            id: uuid::Uuid::from_u128(2),
            host: "remote-example".into(),
            max_concurrent_agents: 1,
            ..test_container()
        }),
    );
    let cluster = Cluster {
        id: uuid::Uuid::from_u128(3),
        name: "Example validation".into(),
        workspace_scope: WorkspaceScope::default(),
        members: vec![Member {
            id: MemberId::Container {
                id: uuid::Uuid::from_u128(2),
            },
            label: "Example remote host".into(),
        }],
    };
    save_compute(f, Edit::SaveCluster(cluster.clone()));
    cluster
}
fn placed_host(f: &Fixture, assignment: &str) -> String {
    f.service
        .db
        .with_connection(|db| {
            let encoded: String = db.query_row(
                "SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1",
                [assignment],
                |r| r.get(0),
            )?;
            Ok(serde_json::from_str::<allocation::Candidate>(&encoded)?.host)
        })
        .unwrap()
}
#[tokio::test]
async fn manual_cluster_capacity_and_selection_survive_restart_without_local_fallback() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "manual-cluster", Priority::Normal);
    request.spec.purpose = Purpose::Validation;
    request.cluster_id = Some(cluster.id);
    let saved = f.service.store.submit_task(&request).unwrap();
    assert_eq!(saved.cluster_id, Some(cluster.id));
    let job = prepare_manual(&f, &saved.task);
    assert_eq!(job.cluster_id, Some(cluster.id));
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    assert_eq!(
        restarted.db.session_compute(&job.session_id).unwrap(),
        beale_contracts::compute::Selection::for_purpose(Some(cluster.id), Purpose::Validation)
    );
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    assert_eq!(
        restarted.get(&job.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert_eq!(placed_host(&f, &job.run_id), "remote-example");
    request.operation_id = "manual-cluster-next".into();
    let next = prepare_manual(&f, &restarted.store.submit_task(&request).unwrap().task);
    restarted.tick().await.unwrap();
    assert!(restarted.get(&next.run_id).is_err());
    assert!(restarted.db.session(&next.session_id).unwrap().is_none());
    // Local capacity is available, but the selected remote container is full.
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    assert!(restarted.get(&next.run_id).is_err());
    f.complete(&job.run_id, Ending::Answer);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(
        restarted.get(&next.run_id).unwrap().agents[0].status,
        AgentStatus::Running
    );
    assert_eq!(placed_host(&f, &next.run_id), "remote-example");
}

#[tokio::test]
async fn manual_cluster_admission_rejects_wrong_scope_and_missing_cluster() {
    use beale_contracts::compute::*;
    let f = Fixture::new().await;
    let app = router(&f);
    let mut cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "manual-cluster-invalid", Priority::Normal);
    request.cluster_id = Some(cluster.id);
    let valid = send_to(
        &app,
        client::operator::SUBMIT_PATH,
        serde_json::to_value(&request).unwrap(),
        "example-control-token",
    )
    .await;
    assert_eq!(valid.status(), StatusCode::OK);
    request.operation_id = "manual-cluster-rejected".into();
    for case in 0..2 {
        if case == 0 {
            cluster.workspace_scope = WorkspaceScope {
                all_workspaces: false,
                workspace_ids: vec![uuid::Uuid::from_u128(99).to_string()],
            };
            save_compute(&f, Edit::SaveCluster(cluster.clone()));
        } else {
            save_compute(&f, Edit::RemoveCluster(cluster.id));
        }
        let response = send_to(
            &app,
            client::operator::SUBMIT_PATH,
            serde_json::to_value(&request).unwrap(),
            "example-control-token",
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let rejected: client::operator::Rejected = serde_json::from_slice(
            &to_bytes(response.into_body(), client::operator::MAX_BYTES)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(rejected.uncommitted);
        assert!(
            !f.service
                .store
                .task_submission_exists(&request.workspace_id, &request.operation_id)
                .unwrap()
        );
    }
}

#[tokio::test]
async fn manual_removed_cluster_retains_intent_and_replays_receipt_until_restored() {
    use beale_contracts::compute::*;
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "manual-cluster-removed", Priority::Normal);
    request.cluster_id = Some(cluster.id);
    request.spec.purpose = Purpose::Validation;
    let saved = f.service.store.submit_task(&request).unwrap();
    let job = prepare_manual(&f, &saved.task);
    save_compute(&f, Edit::RemoveCluster(cluster.id));
    let reopened = restart_manual(&f);
    assert!(reopened.tick().await.is_err());
    assert!(reopened.db.session(&job.session_id).unwrap().is_none());
    let replay = reopened.store.submit_task(&request).unwrap();
    assert_eq!(replay.task.id, saved.task.id);
    assert_eq!(replay.cluster_id, Some(cluster.id));
    assert_eq!(replay.task.status, TaskStatus::Queued);
    let mut changed = request.clone();
    changed.cluster_id = None;
    assert!(reopened.store.submit_task(&changed).is_err());
    save_compute(&f, Edit::SaveCluster(cluster));
    reopened
        .store
        .manual_task_wait(&job, "Retry restored compute", 0)
        .unwrap();
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();
    assert_eq!(placed_host(&f, &job.run_id), "remote-example");
}

#[tokio::test]
async fn manual_planned_task_keeps_cluster_when_queued_into_existing_run() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "manual-planned-cluster", Priority::Normal);
    request.cluster_id = Some(cluster.id);
    request.spec.purpose = Purpose::Validation;
    request.queue = false;
    let saved = f.service.store.submit_task(&request).unwrap();
    let admission = tasks::enqueue(&f, &saved.task, "queue-manual-plan");
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(
        f.assignment(&admission.agent.assignment_id).purpose,
        Purpose::Validation
    );
    assert_eq!(
        placed_host(&f, &admission.agent.assignment_id),
        "remote-example"
    );
}

#[tokio::test]
async fn manual_schema_seven_upgrade_preserves_local_selection_and_receipts() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let mut request = operator_request(&f, "manual-schema-seven", Priority::Normal);
    request.cluster_id = None;
    let saved = f.service.store.submit_task(&request).unwrap();
    let job = prepare_manual(&f, &saved.task);
    f.service.db.with_connection(|db| {
        db.execute_batch("DROP TABLE swarm_task_compute; UPDATE schema_versions SET version=7 WHERE owner='beale-swarm'; UPDATE swarm_task_create_receipts SET request=json_remove(request,'$.cluster_id') WHERE json_type(request)='object';")?;
        Ok(())
    }).unwrap();
    let reopened = restart_manual(&f);
    assert_eq!(
        reopened.db.schema_version(beale_swarm::FEATURE_ID).unwrap(),
        beale_swarm::store::MIGRATIONS.len() as i64
    );
    let replay = reopened.store.submit_task(&request).unwrap();
    assert_eq!(replay.task.id, saved.task.id);
    assert_eq!(replay.cluster_id, None);
    let mut assignment = f.root.clone();
    assignment.lease.assignment_id = job.run_id;
    assert_eq!(
        reopened
            .allocator
            .allocate_with_selection(&assignment, &beale_contracts::compute::Selection::default())
            .await
            .unwrap(),
        Some(crate::runner::HOST_RUNNER.into())
    );
}

#[path = "task_compute.rs"]
mod compute_edits;

#[path = "task_cancel.rs"]
mod cancellation;

#[path = "task_abandon.rs"]
mod abandonment;

#[path = "task_requeue.rs"]
mod requeues;

#[path = "task_assessments.rs"]
mod assessments;

#[path = "task_continuation.rs"]
mod continuations;

#[path = "task_artifacts.rs"]
mod artifacts;
