use super::*;
use beale_contracts::{agent_state::SCHEMA_VERSION, inference::MessageFormat};
use beale_storage::rusqlite::params;
use prost::Message;
use tower::ServiceExt;
mod artifact_cleanup;
mod compute;
mod coordinator;
mod goal;
mod sleep_state;
mod tool_receipts;

#[tokio::test]
async fn status_exposes_activity_within_the_existing_descendant_view() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-activity-example");
    let status = f
        .service
        .tool(
            &f.root,
            "status-activity-example",
            beale_swarm::STATUS,
            json!({"agent_id":child.id}),
        )
        .unwrap();
    assert!(status["observed_at_ms"].as_u64().is_some());
    let agents = status["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0]["id"], child.id);
    assert_eq!(agents[0]["status"], "queued");
    assert_eq!(agents[0]["activity"]["phase"], "queued");
    for name in [
        "active_tool",
        "last_progress_at_ms",
        "last_inference_at_ms",
        "last_inference_completed_at_ms",
        "review_wait",
        "provider_wait",
    ] {
        assert!(agents[0]["activity"][name].is_null(), "{name}");
    }
    assert_eq!(agents[0]["activity"]["stale"], false);
    let run = f.service.get(&f.root.lease.assignment_id).unwrap();
    assert!(
        serde_json::to_value(run).unwrap()["agents"][0]
            .get("activity")
            .is_none()
    );
}

fn test_container() -> beale_contracts::compute::Container {
    beale_contracts::compute::Container {
        id: uuid::Uuid::from_u128(1),
        name: "Example container".into(),
        engine: beale_contracts::compute::ContainerEngine::Docker,
        host: "local".into(),
        hosts: Vec::new(),
        image: "ubuntu:24.04".into(),
        dockerfile: None,
        allow_auto_scaling: false,
        max_concurrent_agents: 1024,
    }
}

#[tokio::test]
async fn new_research_guest_turn_commits_with_and_without_swarm_enabled() {
    use beale_contracts::compute::{
        Cluster, Edit, Member, MemberId, Mutation, Selection, SwarmConfiguration, WorkspaceScope,
    };
    for (feature_enabled, subagents, goal_limit) in [
        (false, false, 0),
        (true, false, 0),
        (true, true, 0),
        (false, false, 1),
        (true, true, 2),
    ] {
        let goal_mode = goal_limit > 0;
        let path = std::env::temp_dir().join(format!(
            "beale-guest-research-example-{}",
            uuid::Uuid::new_v4()
        ));
        let _cleanup = Cleanup(path.clone());
        let workspaces = beale_workspaces::WorkspaceStore::at(path.join("host")).unwrap();
        let route = beale_workspaces::router("example-token".into(), workspaces.clone());
        let created = route
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(beale_contracts::WORKSPACES_PATH)
                    .header("authorization", "Bearer example-token")
                    .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                    .body(axum::body::Body::from(
                        beale_contracts::v1::CreateWorkspaceRequest {
                            name: "Example workspace".into(),
                            directory: path.join("workspace").to_string_lossy().into(),
                            guidance: "Inspect synthetic fixtures only.".into(),
                            rules: vec!["Only synthetic examples are in scope.".into()],
                            ..Default::default()
                        }
                        .encode_to_vec(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(created.status(), axum::http::StatusCode::CREATED);
        let workspace = beale_contracts::v1::WorkspaceSummary::decode(
            axum::body::to_bytes(created.into_body(), 65536)
                .await
                .unwrap(),
        )
        .unwrap();
        let state = crate::build_state("example-token".into(), workspaces).unwrap();
        state
            .db
            .set_feature_enabled(beale_swarm::FEATURE_ID, feature_enabled)
            .unwrap();
        let container = test_container();
        let inventory = state.db.compute_inventory().unwrap();
        state
            .db
            .edit_compute_inventory(Mutation {
                expected_revision: inventory.revision,
                edit: Edit::SaveContainer(container.clone()),
            })
            .unwrap();
        let inventory = state.db.compute_inventory().unwrap();
        let cluster_id = uuid::Uuid::new_v4();
        state
            .db
            .edit_compute_inventory(Mutation {
                expected_revision: inventory.revision,
                edit: Edit::SaveCluster(Cluster {
                    id: cluster_id,
                    name: "Example compute".into(),
                    workspace_scope: WorkspaceScope::default(),
                    members: vec![Member {
                        id: MemberId::Container { id: container.id },
                        label: "Example container".into(),
                    }],
                }),
            })
            .unwrap();
        let journal = Journal::open(state.db.clone()).unwrap();
        let host = host::Host {
            db: state.db.clone(),
            root: path.join("host"),
            launcher: Arc::new(FakeLauncher(state.db.clone())),
            effects: Default::default(),
            memory_poll: Arc::new(tokio::sync::Mutex::new(())),
        };
        let service = Service::new(
            state.db.clone(),
            journal.clone(),
            Registry::default(),
            Arc::new(FakeHosts(host)),
        )
        .unwrap();
        state
            .swarm
            .set(service)
            .unwrap_or_else(|_| panic!("service already initialized"));
        let id = uuid::Uuid::new_v4();
        let compute = if subagents {
            Selection {
                lead: Some(cluster_id),
                discovery: Some(cluster_id),
                validation: Some(cluster_id),
                swarm_configuration: Some(SwarmConfiguration::Subagents),
                ..Default::default()
            }
        } else {
            Selection {
                agent: Some(cluster_id),
                swarm_configuration: Some(SwarmConfiguration::None),
                ..Default::default()
            }
        };
        let request = beale_contracts::v1::SubmitSessionTurnRequest {
            workspace_id: workspace.id.clone(),
            provider: beale_contracts::v1::ProviderId::Openai as i32,
            method: beale_contracts::v1::AuthMethod::ApiKey as i32,
            model: "model-example".into(),
            prompt: "Inspect the synthetic fixture.".into(),
            goal_mode,
            goal_max_turns: goal_limit,
            repeat_preset: if !feature_enabled && !goal_mode {
                "minute".into()
            } else {
                String::new()
            },
            compute: Some(compute.into()),
            ..Default::default()
        };
        let running = tokio::spawn(crate::engine::run_turn_named(
            state.clone(),
            request.clone(),
            None,
            None,
            id,
        ));
        let mut session_id = String::new();
        let mut child_id = None;
        for turn in 1..=goal_limit.max(1) {
            let assignment_id = format!("{id}.{turn}");
            if subagents {
                let service = state.swarm.get().unwrap();
                let coordinator = tokio::time::timeout(std::time::Duration::from_secs(15), async {
                    loop {
                        if let Ok(run) = service.get(&assignment_id) {
                            break run.agents[1].clone();
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                })
                .await
                .unwrap();
                let mut coordinator_assignment =
                    tokio::time::timeout(std::time::Duration::from_secs(15), async {
                        loop {
                            if let Some(observation) = journal
                                .observation(&coordinator.assignment_id, crate::runner::now())
                                .unwrap()
                            {
                                break observation.assignment;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                        }
                    })
                    .await
                    .unwrap();
                assert!(
                    coordinator_assignment
                        .tools
                        .iter()
                        .any(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
                );
                service.validate_sleep(&coordinator_assignment).unwrap();
                assert!(
                    coordinator_assignment
                        .tools
                        .iter()
                        .any(|tool| tool.name == beale_swarm::DELEGATE)
                );
                if turn == 1 {
                    if coordinator_assignment.runner_id != crate::runner::HOST_RUNNER {
                        let (candidate, _) =
                            service.guest_placement(&coordinator_assignment).unwrap();
                        service
                            .allocator
                            .hosts
                            .call(
                                &candidate.host,
                                beale_contracts::swarm_compute::Request::Dispatched {
                                    assignment_id: service
                                        .allocator
                                        .reservation_id(&coordinator_assignment.lease.assignment_id)
                                        .unwrap(),
                                },
                            )
                            .await
                            .unwrap();
                    }
                    service
                        .sleep_message_cursors(&coordinator_assignment)
                        .await
                        .unwrap();
                    let sleep = beale_contracts::agent_state::PendingCall::new(
                        beale_contracts::inference::InferenceCall {
                            id: "sleep-example".into(),
                            name: beale_contracts::swarm::sleep::TOOL.into(),
                            arguments:
                                json!({"reason":"Waiting for example results","duration_seconds":1})
                                    .to_string(),
                        },
                    );
                    let profile = crate::runner::Profile {
                        id: coordinator_assignment.inference_profile_id.clone(),
                        provider: 1,
                        method: 1,
                        model: "model-example".into(),
                        reasoning_effort: 1,
                        custom_provider_id: String::new(),
                    };
                    let reply = crate::runner::Backend::tool(
                        &crate::runner::HostBackend(state.clone()),
                        &coordinator_assignment,
                        &profile,
                        &sleep,
                    )
                    .await
                    .unwrap();
                    match reply {
                        crate::runner::Action::Reply(
                            beale_contracts::runner::Response::ToolResult(output),
                        ) => assert!(!output.is_error, "{}", output.model_output),
                        _ => panic!("expected sleep receipt"),
                    }
                    let replay = crate::recovery::Recovery {
                        db: state.db.clone(),
                        id: id.to_string(),
                    }
                    .events(0)
                    .unwrap()
                    .0;
                    let progress: Vec<_> = replay
                        .iter()
                        .filter_map(|event| event.sleep.as_ref())
                        .filter(|progress| progress.tool_id == sleep.publish_id)
                        .collect();
                    assert_eq!(progress.len(), 2);
                    assert_eq!(progress[0].phase, "waiting");
                    assert_eq!(progress[1].phase, "finished");
                    assert_eq!(progress[0].deadline_ms, progress[1].deadline_ms);
                    if goal_limit == 0 {
                        let urgent_sleep = beale_contracts::agent_state::PendingCall::new(beale_contracts::inference::InferenceCall {id:"urgent-sleep-example".into(),name:beale_contracts::swarm::sleep::TOOL.into(),arguments:json!({"reason":"Waiting for example coordination","duration_seconds":60,"pending_commands":[{"command":"example-follow-up-must-be-skipped"}]}).to_string()});
                        let root_assignment = journal
                            .observation(&assignment_id, crate::runner::now())
                            .unwrap()
                            .unwrap()
                            .assignment;
                        let finished = std::sync::atomic::AtomicBool::new(false);
                        let waiting = async {
                            let result = crate::runner::Backend::tool(
                                &crate::runner::HostBackend(state.clone()),
                                &coordinator_assignment,
                                &profile,
                                &urgent_sleep,
                            )
                            .await
                            .unwrap();
                            finished.store(true, std::sync::atomic::Ordering::SeqCst);
                            result
                        };
                        let sending = async {
                            loop {
                                let events = crate::recovery::Recovery {
                                    db: state.db.clone(),
                                    id: id.to_string(),
                                }
                                .events(0)
                                .unwrap()
                                .0;
                                if events.iter().any(|event| {
                                    event.sleep.as_ref().is_some_and(|sleep| {
                                        sleep.tool_id == urgent_sleep.publish_id
                                            && sleep.phase == "waiting"
                                    })
                                }) {
                                    break;
                                }
                                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                            }
                            let message = json!({"message":"Synthetic directed coordination","recipient_agent_id":coordinator_assignment.agent_id,"priority":"standard"});
                            service
                                .tool(
                                    &root_assignment,
                                    "standard-wait-example",
                                    beale_swarm::BOARD_POST,
                                    message.clone(),
                                )
                                .unwrap();
                            tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                            assert!(!finished.load(std::sync::atomic::Ordering::SeqCst));
                            let mut message = message;
                            message["priority"] = json!("urgent");
                            service
                                .tool(
                                    &root_assignment,
                                    "urgent-wait-example",
                                    beale_swarm::BOARD_POST,
                                    message,
                                )
                                .unwrap();
                        };
                        let (reply, ()) =
                            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                                tokio::join!(waiting, sending)
                            })
                            .await
                            .unwrap();
                        let crate::runner::Action::Reply(
                            beale_contracts::runner::Response::ToolResult(output),
                        ) = reply
                        else {
                            panic!("expected sleep receipt")
                        };
                        assert!(!output.is_error, "{}", output.model_output);
                        let report: Value = serde_json::from_str(&output.model_output).unwrap();
                        assert_eq!(report["end_reason"], "urgent_message");
                        assert_eq!(report["messages"][0]["note"]["priority"], "urgent");
                        assert_eq!(report["pending_commands_skipped"], true);
                        let events = crate::recovery::Recovery {
                            db: state.db.clone(),
                            id: id.to_string(),
                        }
                        .events(0)
                        .unwrap()
                        .0;
                        assert!(events.iter().any(|event| {
                            event.sleep.as_ref().is_some_and(|sleep| {
                                sleep.tool_id == urgent_sleep.publish_id && sleep.phase == "urgent"
                            })
                        }));
                    }
                    let child: Agent = serde_json::from_value(service.tool(
                        &coordinator_assignment,
                        "delegate-example",
                        beale_swarm::DELEGATE,
                        json!({"purpose":"discovery","role":"worker","task":"Inspect a synthetic example."}),
                    ).unwrap()).unwrap();
                    child_id = Some(child.id.clone());
                    service.tick().await.unwrap();
                    service.tick().await.unwrap();
                    let child_observation = journal
                        .observation(&child.assignment_id, crate::runner::now())
                        .unwrap()
                        .unwrap();
                    let mut child_assignment = child_observation.assignment;
                    assert!(
                        child_assignment
                            .tools
                            .iter()
                            .any(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
                    );
                    assert!(service.validate_sleep(&child_assignment).is_ok());
                    assert!(service.validate_sleep_commands(&child_assignment).is_err());
                    // The fixture has no guest loop to send its activity ack.
                    // Match the coordinator's simulated dispatch above before
                    // exercising resource-channel delivery.
                    if child_assignment.runner_id != crate::runner::HOST_RUNNER {
                        let (candidate, _) = service.guest_placement(&child_assignment).unwrap();
                        service
                            .allocator
                            .hosts
                            .call(
                                &candidate.host,
                                beale_contracts::swarm_compute::Request::Dispatched {
                                    assignment_id: service
                                        .allocator
                                        .reservation_id(&child_assignment.lease.assignment_id)
                                        .unwrap(),
                                },
                            )
                            .await
                            .unwrap();
                    }
                    service
                        .sleep_message_cursors(&child_assignment)
                        .await
                        .unwrap();
                    let sleep = child_assignment
                        .tools
                        .iter()
                        .find(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
                        .unwrap();
                    assert!(
                        beale_contracts::tool_arguments::validate(
                            &sleep.definition,
                            &json!({"reason":"Awaiting example reply","duration_seconds":1})
                        )
                        .is_ok()
                    );
                    assert!(beale_contracts::tool_arguments::validate(&sleep.definition, &json!({"reason":"Awaiting example reply","duration_seconds":1,"pending_commands":[{"command":"example-must-not-run"}]})).is_err());
                    let plain = beale_contracts::agent_state::PendingCall::new(
                        beale_contracts::inference::InferenceCall {
                            id: "worker-wait-example".into(),
                            name: beale_contracts::swarm::sleep::TOOL.into(),
                            arguments:
                                json!({"reason":"Awaiting example reply","duration_seconds":1})
                                    .to_string(),
                        },
                    );
                    let waited = crate::runner::Backend::tool(
                        &crate::runner::HostBackend(state.clone()),
                        &child_assignment,
                        &profile,
                        &plain,
                    )
                    .await
                    .unwrap();
                    match waited {
                        crate::runner::Action::Reply(Response::ToolResult(output)) => {
                            assert!(!output.is_error, "{}", output.model_output)
                        }
                        _ => panic!("expected delegated sleep receipt"),
                    }
                    child_assignment.checkpoint.revision += 1;
                    child_assignment
                        .checkpoint
                        .state
                        .finish(Ending::Answer, "Synthetic child answer".into());
                    state
                        .db
                        .with_connection(|db| {
                            db.execute(
                                "UPDATE runner_assignments SET document=?2,completed=1 WHERE id=?1",
                                params![
                                    child.assignment_id,
                                    serde_json::to_string(&child_assignment)?
                                ],
                            )?;
                            Ok(())
                        })
                        .unwrap();
                    service.tick().await.unwrap();
                }
                coordinator_assignment.checkpoint.revision += 1;
                coordinator_assignment
                    .checkpoint
                    .state
                    .finish(Ending::Answer, "Synthetic coordinator report".into());
                state
                    .db
                    .with_connection(|db| {
                        db.execute(
                            "UPDATE runner_assignments SET document=?2,completed=1 WHERE id=?1",
                            params![
                                coordinator.assignment_id,
                                serde_json::to_string(&coordinator_assignment)?
                            ],
                        )?;
                        Ok(())
                    })
                    .unwrap();
                service.tick().await.unwrap();
                service.tick().await.unwrap();
            }
            let observation = tokio::time::timeout(std::time::Duration::from_secs(15), async {
                loop {
                    if let Some(observation) = journal
                        .observation(&assignment_id, crate::runner::now())
                        .unwrap()
                    {
                        break observation;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            let mut assignment = observation.assignment;
            if subagents {
                assert!(
                    assignment
                        .tools
                        .iter()
                        .any(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
                );
                state
                    .swarm
                    .get()
                    .unwrap()
                    .validate_sleep(&assignment)
                    .unwrap();
            }
            assert!(
                !assignment
                    .tools
                    .iter()
                    .any(|tool| tool.name == beale_swarm::DELEGATE)
            );
            session_id = assignment.session_id.clone();
            if !feature_enabled && !goal_mode {
                let before: i64 = state
                    .db
                    .with_connection(|db| {
                        Ok(db.query_row(
                            "SELECT count(*) FROM automation_jobs WHERE session_id=?1",
                            [&session_id],
                            |row| row.get(0),
                        )?)
                    })
                    .unwrap();
                assert_eq!(before, 0);
            }
            assignment.checkpoint.revision += 1;
            assignment
                .checkpoint
                .state
                .finish(Ending::Answer, "Synthetic answer".into());
            state
                .db
                .with_connection(|db| {
                    db.execute(
                        "INSERT INTO runner_progress(assignment_id,operation_id,document,sequence) VALUES(?1,?2,?3,1)",
                        params![
                            assignment_id,
                            format!("progress-{turn}"),
                            serde_json::to_string(&ProgressUpdate {
                                sequence: 1,
                                event: Progress::Commentary { text: format!("Synthetic progress {turn}") },
                            })?,
                        ],
                    )?;
                    db.execute(
                        "UPDATE runner_assignments SET document=?2,completed=1 WHERE id=?1",
                        params![assignment_id, serde_json::to_string(&assignment)?],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        let detail = tokio::time::timeout(std::time::Duration::from_secs(15), running)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(detail.messages.last().unwrap().text, "Synthetic answer");
        assert_eq!(detail.goal.is_some(), goal_mode);
        if let Some(child_id) = child_id {
            let saved = state
                .db
                .session_child(&session_id, &child_id)
                .unwrap()
                .unwrap();
            assert_eq!(saved.turn.result, "Synthetic child answer");
        }
        let progress_events =
            crate::recovery::Recovery::admit(&state.db, &id.to_string(), &request)
                .unwrap()
                .events(0)
                .unwrap()
                .0
                .into_iter()
                .filter(|event| {
                    event.kind == beale_contracts::v1::SessionStreamKind::MessageDelta as i32
                })
                .count();
        assert_eq!(progress_events, goal_limit.max(1) as usize);
        if !feature_enabled && !goal_mode {
            let after: i64 = state
                .db
                .with_connection(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM automation_jobs WHERE session_id=?1",
                        [&session_id],
                        |row| row.get(0),
                    )?)
                })
                .unwrap();
            assert_eq!(after, 1);
        }
        let replay = crate::engine::run_turn_named(state.clone(), request, None, None, id)
            .await
            .unwrap();
        assert_eq!(replay.messages.len(), detail.messages.len());
        assert_eq!(
            state.db.session(&session_id).unwrap().unwrap().turns.len(),
            goal_limit.max(1) as usize
        );
        assert_eq!(
            state
                .db
                .session_compute(&session_id)
                .unwrap()
                .swarm_configuration,
            Some(if subagents {
                SwarmConfiguration::Subagents
            } else {
                SwarmConfiguration::None
            })
        );
    }
}
struct FakeHosts(host::Host);
impl allocation::Hosts for FakeHosts {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: beale_contracts::swarm_compute::Request,
    ) -> futures_util::future::BoxFuture<'a, Result<beale_contracts::swarm_compute::Response>> {
        Box::pin(async move {
            use beale_contracts::swarm_compute::*;
            if matches!(request, Request::Snapshot) {
                return Ok(Response::Snapshot(Snapshot {
                    warm_resources: vec![],
                    memory_available: 1024,
                    disk_available: 2048,
                    machines: vec![],
                }));
            }
            // One database stands in for every host: each defines the
            // inventory containers that name it.
            self.0
                .call_owning("origin-example", request, &|container| {
                    container.host == host
                })
                .await
        })
    }
    fn endpoint(
        &self,
        _host: &str,
        _resource: &beale_contracts::swarm_compute::Resource,
    ) -> Result<String> {
        Ok("ws://example.test/v1/runners/connect".into())
    }
}
struct FakeLauncher(HostDatabase);
impl host::Launcher for FakeLauncher {
    fn host_memory(&self, _root: &std::path::Path) -> (u64, u64) {
        (128 * memory::GIB, 128 * memory::GIB)
    }
    fn prepare<'a>(
        &'a self,
        _id: &'a str,
        _resource: &'a beale_contracts::swarm_compute::Resource,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn launch<'a>(
        &'a self,
        id: &'a str,
        _resource: &'a beale_contracts::swarm_compute::Resource,
        _bootstrap: Bootstrap,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let hello = Hello {
                instance_id: "process-example".into(),
                os: GuestOs::Linux,
                architecture: Architecture::X86_64,
                environment: Environment::Container,
                capabilities: vec![
                    LOOP_CAPABILITY.into(),
                    TOOLS_CAPABILITY.into(),
                    SHELL_CAPABILITY.into(),
                    VERIFIER_CAPABILITY.into(),
                    beale_contracts::swarm::artifacts::CAPABILITY.into(),
                ],
            };
            self.0.with_connection(|db| {
                db.execute(
                    "UPDATE runner_hosts SET hello=?2 WHERE resource_id=?1",
                    params![id, serde_json::to_string(&hello)?],
                )?;
                Ok(())
            })
        })
    }
}

struct Fixture {
    path: std::path::PathBuf,
    service: Service,
    root: Assignment,
    _cleanup: Cleanup,
}
pub(super) struct Cleanup(pub(super) std::path::PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    async fn new() -> Self {
        Self::with_limit(1024).await
    }
    async fn with_limit(limit: u32) -> Self {
        let path =
            std::env::temp_dir().join(format!("beale-swarm-host-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&path).unwrap();
        crate::features::migrate(&db).unwrap();
        db.set_feature_enabled(beale_swarm::FEATURE_ID, true)
            .unwrap();
        let journal = Journal::open(db.clone()).unwrap();
        let hello = Hello {
            instance_id: "process-example".into(),
            os: GuestOs::Linux,
            architecture: Architecture::X86_64,
            environment: Environment::Container,
            capabilities: vec![
                LOOP_CAPABILITY.into(),
                TOOLS_CAPABILITY.into(),
                SHELL_CAPABILITY.into(),
                VERIFIER_CAPABILITY.into(),
                beale_contracts::swarm::artifacts::CAPABILITY.into(),
            ],
        };
        db.with_connection(|c| {c.execute("INSERT INTO runner_hosts(id,resource_id,hello) VALUES('runner-example','resource-example',?1)",[serde_json::to_string(&hello)?])?;
            c.execute("INSERT INTO sessions(id,workspace_id,title,created_at_ms,last_message_at_ms) VALUES('session-example','workspace-example','Example session',1,1)",[])?;Ok(())}).unwrap();
        let root = Assignment {
            lease: Lease {
                assignment_id: "assignment-example".into(),
                epoch: 1,
            },
            runner_id: "runner-example".into(),
            lease_expires_at_ms: crate::runner::now() + 300_000,
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            agent_id: "root-example".into(),
            parent_agent_id: None,
            role: "lead".into(),
            turn_number: 1,
            purpose: Purpose::Discovery,
            config_revision: 1,
            inference_profile_id: "profile-example".into(),
            instructions: "Synthetic instructions".into(),
            tools: vec![],
            features: vec![],
            plugins: vec![],
            workspace_revision: "snapshot-example".into(),
            files: vec![],
            required_capabilities: vec![LOOP_CAPABILITY.into()],
            checkpoint: Checkpoint {
                schema_version: SCHEMA_VERSION,
                revision: 0,
                state: LoopState::new(
                    MessageFormat::Responses,
                    vec![json!({"role":"user","content":"Example task"})],
                ),
            },
        };
        db.edit_compute_inventory(beale_contracts::compute::Mutation {
            expected_revision: db.compute_inventory().unwrap().revision,
            edit: beale_contracts::compute::Edit::SaveContainer(
                beale_contracts::compute::Container {
                    max_concurrent_agents: limit,
                    ..test_container()
                },
            ),
        })
        .unwrap();
        let cluster = compute::cluster(vec![beale_contracts::compute::MemberId::Container {
            id: test_container().id,
        }]);
        db.edit_compute_inventory(beale_contracts::compute::Mutation {
            expected_revision: db.compute_inventory().unwrap().revision,
            edit: beale_contracts::compute::Edit::SaveCluster(cluster.clone()),
        })
        .unwrap();
        db.with_connection(|db| {
            beale_storage::compute::insert_session_selection(
                db,
                "session-example",
                &beale_contracts::compute::Selection {
                    discovery: Some(cluster.id),
                    validation: Some(cluster.id),
                    ..Default::default()
                },
            )
        })
        .unwrap();
        let service = Service::new(
            db.clone(),
            journal,
            Registry::default(),
            Arc::new(FakeHosts(host::Host {
                db: db.clone(),
                root: path.clone(),
                launcher: Arc::new(FakeLauncher(db)),
                effects: Default::default(),
                memory_poll: Arc::new(tokio::sync::Mutex::new(())),
            })),
        )
        .unwrap();
        service
            .start(
                root.clone(),
                profile(),
                FlowId::lineage(),
                "Example task".into(),
            )
            .unwrap();
        service.tick().await.unwrap();
        service.tick().await.unwrap();
        let root = service
            .journal
            .observation(&root.lease.assignment_id, crate::runner::now())
            .unwrap()
            .unwrap()
            .assignment;
        Self {
            _cleanup: Cleanup(path.clone()),
            path,
            service,
            root,
        }
    }
    fn child(&self, parent: &Assignment, id: &str) -> Agent {
        serde_json::from_value(
            self.service
                .tool(
                    parent,
                    id,
                    beale_swarm::DELEGATE,
                    json!({"purpose":"discovery","role":"worker","task":"Independent example task","allow_subdelegation":true}),
                )
                .unwrap(),
        )
        .unwrap()
    }
    fn assignment(&self, id: &str) -> Assignment {
        self.service
            .journal
            .observation(id, crate::runner::now())
            .unwrap()
            .unwrap()
            .assignment
    }
    fn complete(&self, id: &str, ending: Ending) {
        let mut assignment = self.assignment(id);
        assignment.checkpoint.revision += 1;
        assignment
            .checkpoint
            .state
            .finish(ending, "Synthetic result".into());
        self.service
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE runner_assignments SET document=?2,completed=1 WHERE id=?1",
                    params![id, serde_json::to_string(&assignment)?],
                )?;
                Ok(())
            })
            .unwrap();
    }
}
fn profile() -> Profile {
    Profile {
        id: "profile-example".into(),
        provider: 1,
        method: 1,
        model: "model-example".into(),
        reasoning_effort: 0,
        custom_provider_id: String::new(),
    }
}

#[tokio::test]
async fn execution_snapshot_has_one_session_main_with_current_status_and_historical_children() {
    let f = Fixture::new().await;
    let template = f.service.get("assignment-example").unwrap();
    let roots = ["root-example", "main-middle-example", "main-latest-example"];
    for (index, root_id) in roots.iter().enumerate() {
        let mut run = template.clone();
        run.id = if index == 0 {
            "assignment-example".into()
        } else {
            format!("run-turn-example-{index}")
        };
        run.root_agent_id = (*root_id).into();
        run.agents[0].id = (*root_id).into();
        run.agents[0].assignment_id = format!("assignment-main-example-{index}");
        run.agents[0].role = "main".into();
        run.agents[0].status = if index == 2 {
            AgentStatus::Running
        } else {
            AgentStatus::Completed
        };
        let mut worker = run.agents[0].clone();
        worker.id = format!("worker-turn-example-{index}");
        worker.assignment_id = format!("assignment-worker-example-{index}");
        worker.parent_id = Some((*root_id).into());
        worker.role = "worker".into();
        run.agents.push(worker);
        f.service.db.with_connection(|db| {
            let encoded = serde_json::to_string(&run)?;
            db.execute("INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config) VALUES(?1,?2,?3,?4,?4,'{}') ON CONFLICT(id) DO UPDATE SET document=excluded.document,initial=excluded.initial", params![run.id, run.workspace_id, run.session_id, encoded])?;
            Ok(())
        }).unwrap();
    }
    let request = swarm::execution::Request {
        version: swarm::execution::VERSION,
        workspace_id: f.root.workspace_id.clone(),
        session_id: f.root.session_id.clone(),
    };
    let snapshot = f.service.execution_snapshot(&request).await.unwrap();
    snapshot.validate(&request).unwrap();
    let mains = snapshot
        .lineage
        .iter()
        .filter(|agent| agent.role == "main")
        .collect::<Vec<_>>();
    assert_eq!(mains.len(), 1);
    assert_eq!(mains[0].id, roots[0]);
    assert_eq!(mains[0].status, "running");
    assert_eq!(snapshot.lineage.len(), 4);
    assert!(
        snapshot
            .lineage
            .iter()
            .filter(|agent| agent.role == "worker")
            .all(|agent| agent.parent_agent_id.as_deref() == Some(roots[0]))
    );
}

#[tokio::test]
async fn terminal_turns_are_excluded_from_live_swarm_scheduling() {
    let fixture = Fixture::new().await;
    assert_eq!(
        fixture.service.schedulable_runs().unwrap(),
        ["assignment-example"]
    );
    let old_revision = fixture.service.get("assignment-example").unwrap().revision;
    fixture.service.db.with_connection(|db| {
        db.execute(
            "INSERT INTO session_recovery(id,request,current,session_key,done)
             VALUES('assignment-example',x'00',x'00','session-example',1)",
            [],
        )?;
        db.execute(
            "INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config,finished)
             SELECT 'assignment-example.1',workspace_id,session_id,
                    json_set(document,'$.id','assignment-example.1'),initial,host_config,finished
             FROM swarm_runs WHERE id='assignment-example'",
            [],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(fixture.service.store.active().unwrap().len(), 2);
    assert!(fixture.service.schedulable_runs().unwrap().is_empty());
    fixture.service.tick().await.unwrap();
    assert_eq!(
        fixture.service.get("assignment-example").unwrap().revision,
        old_revision
    );
    fixture
        .service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET done=0 WHERE id='assignment-example'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(fixture.service.schedulable_runs().unwrap().len(), 2);
}

#[tokio::test]
async fn stopped_turn_settlement_requires_expired_guest_leases_and_fences_them() {
    let f = Fixture::new().await;
    crate::recovery::migrate(&f.service.db).unwrap();
    let undispatched = f.child(&f.root, "undispatched-example");
    f.service.cancel("assignment-example").unwrap();
    f.service
        .store
        .not_dispatched("assignment-example", &undispatched.id)
        .unwrap();
    assert!(
        f.service
            .journal
            .observation(&undispatched.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let turn = uuid::Uuid::new_v4().to_string();
    let run_id = format!("{turn}.1");
    f.service.db.with_connection(|db| {
        db.execute(
            "INSERT INTO session_recovery(id,request,current,session_key) VALUES(?1,x'00',x'00',?2)",
            params![turn, "session-example"],
        )?;
        db.execute(
            "INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config,finished)
             SELECT ?1,workspace_id,session_id,json_set(document,'$.id',?1),initial,host_config,finished
             FROM swarm_runs WHERE id='assignment-example'",
            [&run_id],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), None);
    f.service
        .db
        .with_connection(|db| {
            db.execute("UPDATE session_recovery SET stopped=1 WHERE id=?1", [&turn])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), None);
    let old_epoch = f.assignment("assignment-example").lease.epoch;
    f.service.db.with_connection(|db| {
        db.execute(
            "UPDATE runner_assignments SET document=json_set(document,'$.lease_expires_at_ms',1) WHERE id='assignment-example'",
            [],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), Some(1));
    let settled = f
        .service
        .journal
        .observation("assignment-example", crate::runner::now())
        .unwrap()
        .unwrap();
    assert!(settled.completed && !settled.uncertain);
    assert_eq!(settled.assignment.lease.epoch, old_epoch + 1);
    assert!(matches!(
        settled.assignment.checkpoint.state.phase,
        Phase::Done {
            ending: Ending::Interrupted,
            ..
        }
    ));
    assert!(f.service.get(&run_id).unwrap().finished());
    assert_eq!(
        f.service
            .get(&run_id)
            .unwrap()
            .agent(&undispatched.id)
            .unwrap()
            .status,
        AgentStatus::Cancelled
    );
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), None);
}

struct SettleOnlyBackend;
impl crate::runner::Backend for SettleOnlyBackend {
    fn execution_scope(&self, _assignment: &Assignment) -> Result<String> {
        Ok("synthetic-scope".into())
    }
    fn infer<'a>(
        &'a self,
        _assignment: &'a Assignment,
        _profile: &'a Profile,
        _request: &'a Infer,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async { anyhow::bail!("no inference in settlement test") })
    }
    fn tool<'a>(
        &'a self,
        _assignment: &'a Assignment,
        _profile: &'a Profile,
        _call: &'a beale_contracts::agent_state::PendingCall,
    ) -> futures_util::future::BoxFuture<'a, Result<crate::runner::Action>> {
        Box::pin(async { anyhow::bail!("no tool call in settlement test") })
    }
    fn output(&self, _report: &ExecutionReport) -> Response {
        Response::Accepted
    }
}

#[tokio::test]
async fn stopped_turn_settlement_fences_only_idle_expired_host_assignment() {
    let f = Fixture::new().await;
    crate::recovery::migrate(&f.service.db).unwrap();
    let backend = Arc::new(SettleOnlyBackend);
    f.service
        .attach_host_executor(crate::runner::Proxy::new(f.service.db.clone(), backend).unwrap())
        .unwrap();
    f.service.cancel("assignment-example").unwrap();
    let turn = uuid::Uuid::new_v4().to_string();
    let run_id = format!("{turn}.1");
    let mut assignment = f.assignment("assignment-example");
    assignment.runner_id = crate::runner::HOST_RUNNER.into();
    assignment.lease_expires_at_ms = 1;
    f.service.db.with_connection(|db| {
        db.execute(
            "UPDATE runner_assignments SET runner_id=?2,document=?3 WHERE id=?1",
            params![assignment.lease.assignment_id, assignment.runner_id, serde_json::to_string(&assignment)?],
        )?;
        db.execute(
            "INSERT INTO session_recovery(id,request,current,session_key,stopped) VALUES(?1,x'00',x'00',?2,1)",
            params![turn, "session-example"],
        )?;
        db.execute(
            "INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config,finished)
             SELECT ?1,workspace_id,session_id,json_set(document,'$.id',?1),initial,host_config,finished
             FROM swarm_runs WHERE id='assignment-example'",
            [&run_id],
        )?;
        Ok(())
    }).unwrap();
    let local = f.service.local.get().unwrap();
    local
        .running_guard()
        .unwrap()
        .insert(assignment.lease.assignment_id.clone());
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), None);
    local
        .running_guard()
        .unwrap()
        .remove(&assignment.lease.assignment_id);
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), Some(1));
    assert!(f.service.get(&run_id).unwrap().finished());
}

#[tokio::test]
async fn session_time_limit_winds_down_and_then_cancels_swarm() {
    let f = Fixture::new().await;
    let now = crate::time_limit::now_ms();
    crate::time_limit::set(&f.service.db, "session-example", (now - 120_000) as u128, 1).unwrap();
    assert!(
        f.service
            .tool(
                &f.root,
                "late-delegate-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"New example task"}),
            )
            .is_err()
    );
    f.service.tick().await.unwrap();
    let run = f.service.get("assignment-example").unwrap();
    assert!(!run.agent(&run.root_agent_id).unwrap().cancel_requested);
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_time_limits SET soft_ms=?2,hard_ms=?3 WHERE session_id=?1",
                params!["session-example", now - 2, now - 1],
            )?;
            Ok(())
        })
        .unwrap();
    f.service.tick().await.unwrap();
    let run = f.service.get("assignment-example").unwrap();
    assert!(run.agent(&run.root_agent_id).unwrap().cancel_requested);
}

#[tokio::test]
async fn board_tools_use_assignment_identity_and_reach_workers() {
    let fixture = Fixture::new().await;
    for name in [beale_swarm::BOARD_POST, beale_swarm::BOARD_READ] {
        assert!(fixture.root.tools.iter().any(|tool| tool.name == name));
    }
    let worker = fixture.child(&fixture.root, "board-worker-example");
    fixture.service.tick().await.unwrap();
    fixture.service.tick().await.unwrap();
    let worker_assignment = fixture.assignment(&worker.assignment_id);
    for name in [beale_swarm::BOARD_POST, beale_swarm::BOARD_READ] {
        assert!(worker_assignment.tools.iter().any(|tool| tool.name == name));
    }
    let posted = fixture.service.tool(
        &fixture.root,
        "board-post-example",
        beale_swarm::BOARD_POST,
        json!({"message":"Coordinate the synthetic parser review","recipient_agent_id":worker.id}),
    ).unwrap();
    assert_eq!(posted["from_agent_id"], fixture.root.agent_id);
    assert_eq!(posted["recipient_agent_id"], worker.id);
    let read = fixture
        .service
        .tool(
            &worker_assignment,
            "board-read-example",
            beale_swarm::BOARD_READ,
            json!({"after_sequence":0,"limit":10}),
        )
        .unwrap();
    assert_eq!(
        read["messages"][0]["message"],
        "Coordinate the synthetic parser review"
    );
    assert_eq!(read["next_sequence"], posted["sequence"]);
    let mut forged = worker_assignment.clone();
    forged.agent_id = "outside-example".into();
    assert!(
        fixture
            .service
            .tool(
                &forged,
                "board-forged-example",
                beale_swarm::BOARD_POST,
                json!({"message":"Forged example"}),
            )
            .is_err()
    );
}

#[tokio::test]
async fn session_swarm_max_drains_on_decrease_and_admits_queued_work_on_increase() {
    let f = Fixture::new().await;
    crate::swarm_limit::set(&f.service.db, "session-example", 2).unwrap();
    let status = f
        .service
        .tool(
            &f.root,
            "status-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(status["max_concurrent_agents"], 2);
    let children: Vec<_> = (0..4)
        .map(|index| f.child(&f.root, &format!("delegate-example-{index}")))
        .collect();
    let started = || {
        children
            .iter()
            .filter(|agent| {
                f.service
                    .journal
                    .observation(&agent.assignment_id, crate::runner::now())
                    .unwrap()
                    .is_some()
            })
            .count()
    };
    for _ in 0..5 {
        f.service.tick().await.unwrap();
    }
    assert_eq!(started(), 1); // Lead plus one child.
    crate::swarm_limit::set(&f.service.db, "session-example", 1).unwrap();
    let status = f
        .service
        .tool(
            &f.root,
            "status-decreased-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(status["max_concurrent_agents"], 1);
    for _ in 0..3 {
        f.service.tick().await.unwrap();
    }
    assert_eq!(started(), 1);
    assert!(
        !f.service
            .get("assignment-example")
            .unwrap()
            .agent(&children[0].id)
            .unwrap()
            .cancel_requested
    );
    crate::swarm_limit::set(&f.service.db, "session-example", 4).unwrap();
    for _ in 0..5 {
        f.service.tick().await.unwrap();
    }
    assert_eq!(started(), 3); // The fourth child remains queued.
    crate::swarm_limit::set(&f.service.db, "session-example", 0).unwrap();
    for _ in 0..3 {
        f.service.tick().await.unwrap();
    }
    assert_eq!(started(), 4);
}

#[tokio::test]
async fn dispatch_restart_reuses_assignments_and_reconciles_nested_results() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-example");
    f.service.tick().await.unwrap();
    let child_assignment = f.assignment(&child.assignment_id);
    let nested = f.child(&child_assignment, "nested-example");
    f.service.tick().await.unwrap();
    let reopened = Service::new(
        HostDatabase::open(&f.path).unwrap(),
        Journal::open(HostDatabase::open(&f.path).unwrap()).unwrap(),
        Registry::default(),
        f.service.allocator.hosts.clone(),
    )
    .unwrap();
    reopened.tick().await.unwrap();
    let duplicate: Agent = serde_json::from_value(
        reopened
            .tool(
                &f.root,
                "delegate-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Independent example task","allow_subdelegation":true}),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(duplicate.id, child.id);
    assert_eq!(reopened.get("assignment-example").unwrap().agents.len(), 3);
    f.complete("assignment-example", Ending::Answer);
    f.complete(&child.assignment_id, Ending::Answer);
    reopened.tick().await.unwrap();
    assert!(!reopened.get("assignment-example").unwrap().finished());
    f.complete(&nested.assignment_id, Ending::Answer);
    for _ in 0..3 {
        reopened.tick().await.unwrap();
    }
    assert!(reopened.get("assignment-example").unwrap().finished());
    let count: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row("SELECT count(*) FROM runner_assignments", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(count, 3);
}
#[tokio::test]
async fn lost_dispatch_ack_is_safe_after_guest_checkpoint_advances() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-example");
    f.service.store.plan("assignment-example").unwrap();
    let template: Template =
        serde_json::from_value(f.service.store.host_config("assignment-example").unwrap()).unwrap();
    let mut intent = assignment(&template.root, &child, None, false);
    intent.runner_id = f.root.runner_id.clone();
    f.service.journal.assign_once(&intent, &profile()).unwrap();
    f.complete(&child.assignment_id, Ending::Answer);
    f.service.journal.assign_once(&intent, &profile()).unwrap();
    let mut conflict = intent;
    conflict.instructions = "Different instructions".into();
    assert!(
        f.service
            .journal
            .assign_once(&conflict, &profile())
            .is_err()
    );
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Completed
    );
}
#[tokio::test]
async fn lease_loss_does_not_relaunch_and_stop_waits_for_termination() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-example");
    f.service.tick().await.unwrap();
    let mut expired = f.assignment(&child.assignment_id);
    expired.lease_expires_at_ms = 1;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![child.assignment_id, serde_json::to_string(&expired)?],
            )?;
            Ok(())
        })
        .unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Uncertain
    );
    f.service.cancel("assignment-example").unwrap();
    f.service.tick().await.unwrap();
    assert!(!f.service.get("assignment-example").unwrap().finished());
    let command: String = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT command FROM runner_controls WHERE assignment_id=?1",
                [&child.assignment_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Control>(&command).unwrap(),
        Control::Stop
    );
    f.complete("assignment-example", Ending::Stopped);
    f.complete(&child.assignment_id, Ending::Stopped);
    for _ in 0..2 {
        f.service.tick().await.unwrap();
    }
    assert!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.status == AgentStatus::Cancelled)
    );
}
#[tokio::test]
async fn queued_cancellation_and_sibling_scope_do_not_dispatch_work() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-example");
    let sibling = f.child(&f.root, "sibling-example");
    f.service
        .tool(
            &f.root,
            "cancel-example",
            beale_swarm::CANCEL,
            json!({"agent_id":child.id}),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let sibling_assignment = f.assignment(&sibling.assignment_id);
    assert!(
        f.service
            .tool(
                &sibling_assignment,
                "inspect-example",
                beale_swarm::STATUS,
                json!({"agent_id":child.id})
            )
            .is_err()
    );
    let result = f
        .service
        .tool(
            &f.root,
            "inspect-example",
            beale_swarm::STATUS,
            json!({"agent_id":child.id}),
        )
        .unwrap();
    assert_eq!(result["agents"][0]["status"], "cancelled");
    assert!(!result.to_string().contains("profile-example"));
}
#[tokio::test]
async fn children_inherit_scope_and_all_enabled_feature_tools() {
    let f = Fixture::new().await;
    let mut template = f.root.clone();
    template.features.push(FeatureBinding {
        id: beale_goals::FEATURE_ID.into(),
        guidance: beale_goals::system_section(Default::default(), 1, 100),
        subagents: false,
    });
    template.tools.push(ToolBinding {
        name: beale_goals::TOOL_NAME.into(),
        owner: ToolOwner::Feature(beale_goals::FEATURE_ID.into()),
        definition: beale_goals::definition(),
        location: ToolLocation::AppServer,
        review: Review::Required,
    });
    template.features.push(FeatureBinding {
        id: "example-feature".into(),
        guidance: "Example guidance".into(),
        subagents: false,
    });
    template.tools.push(ToolBinding {
        name: "example_tool".into(),
        owner: ToolOwner::Feature("example-feature".into()),
        definition: json!({"name":"example_tool"}),
        location: ToolLocation::AppServer,
        review: Review::Required,
    });
    let child = f.child(&f.root, "delegate-example");
    let assignment = assignment(&template, &child, None, false);
    assert_eq!(assignment.workspace_id, f.root.workspace_id);
    assert_eq!(assignment.session_id, f.root.session_id);
    assert_eq!(assignment.runner_id, f.root.runner_id);
    assert_eq!(assignment.inference_profile_id, f.root.inference_profile_id);
    assert!(assignment.tools.iter().any(|t| t.name == "example_tool"));
    assert!(
        !assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_goals::TOOL_NAME)
    );
    assert!(
        !assignment
            .features
            .iter()
            .any(|feature| feature.id == beale_goals::FEATURE_ID)
    );
    assert!(
        template
            .features
            .iter()
            .any(|feature| feature.id == beale_goals::FEATURE_ID)
    );
    assert!(
        assignment
            .features
            .iter()
            .any(|t| t.id == "example-feature")
    );
    assert_eq!(
        assignment.checkpoint.state.input,
        vec![json!({"role":"user","content":"Independent example task"})]
    );
}

#[tokio::test]
async fn direct_report_children_cannot_delegate() {
    let f = Fixture::new().await;
    let child: Agent = serde_json::from_value(
        f.service
            .tool(
                &f.root,
                "direct-report-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"reviewer","task":"Review example input","allow_subdelegation":false}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.assignment_id);
    assert!(
        !assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::DELEGATE)
    );
    assert!(
        assignment
            .instructions
            .contains("Report proposed follow-up work")
    );
    let mut saved = assignment.clone();
    saved.checkpoint.revision = 7;
    saved.checkpoint.state.input.push(json!({
        "role":"assistant", "content":"Saved synthetic progress"
    }));
    let resumed = super::assignment(&f.root, &child, Some(&saved), false);
    assert_eq!(resumed.checkpoint, saved.checkpoint);
    assert_eq!(
        resumed
            .instructions
            .matches("Report proposed follow-up work")
            .count(),
        1
    );
    assert!(
        f.service
            .tool(
                &assignment,
                "forbidden",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"reviewer","task":"example"})
            )
            .is_err()
    );
}

#[tokio::test]
async fn main_runs_with_orchestrator_and_exclusively_steers_it() {
    let f = Fixture::new().await;
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "orchestrated-run-example".into();
    root.agent_id = "orchestrated-lead-example".into();
    root.role = "main".into();
    root.checkpoint.revision = 0;
    let request = format!(
        "Inspect synthetic coverage in this session. {} Final example constraint.",
        "Review the example repository carefully. ".repeat(12)
    );
    root.checkpoint.state.input = vec![
        json!({"role":"system","content":root.instructions.clone()}),
        json!({"role":"user","content":"Earlier synthetic request"}),
        json!({"role":"assistant","content":"Earlier synthetic context"}),
        json!({"role":"user","content":request.clone()}),
    ];
    let run = f
        .service
        .start(
            root.clone(),
            profile(),
            FlowId::orchestrated(),
            request.clone(),
        )
        .unwrap();
    assert_eq!(run.agents.len(), 2);
    assert!(!run.agents[0].allow_subdelegation);
    let coordinator = run.agents[1].clone();
    assert!(uuid::Uuid::parse_str(&coordinator.id).is_ok());
    assert_eq!(coordinator.role, "orchestrator");
    assert_eq!(
        f.service
            .start(
                root.clone(),
                profile(),
                FlowId::orchestrated(),
                request.clone(),
            )
            .unwrap(),
        run
    );
    let mut competing = root.clone();
    competing.lease.assignment_id = "orchestrated-overlap-example".into();
    assert!(
        f.service
            .start(competing, profile(), FlowId::orchestrated(), request,)
            .unwrap_err()
            .to_string()
            .contains("session orchestrator is already active")
    );
    f.service.tick().await.unwrap();
    let lead = f.assignment(&root.lease.assignment_id);
    for role in [&lead, &f.assignment(&coordinator.assignment_id)] {
        let guidance = &role
            .features
            .iter()
            .find(|feature| feature.id == beale_swarm::FEATURE_ID)
            .unwrap()
            .guidance;
        assert!(guidance.contains(beale_swarm::GUIDANCE));
        assert!(guidance.contains("swarm_artifact_fetch"));
        assert!(!guidance.contains("You are the user-facing lead"));
        assert!(!guidance.contains("You are the sole model-driven coordinator"));
    }
    assert!(
        lead.tools
            .iter()
            .any(|tool| tool.name == beale_swarm::STEER)
    );
    let coordinator_assignment = f.assignment(&coordinator.assignment_id);
    assert!(
        lead.instructions
            .contains(beale_swarm::ORCHESTRATED_LEAD_GUIDANCE)
    );
    assert!(
        coordinator_assignment
            .instructions
            .contains(beale_swarm::ORCHESTRATOR_GUIDANCE)
    );
    assert!(
        !coordinator_assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::STEER)
    );
    assert_eq!(
        coordinator_assignment.checkpoint.state.input[1..],
        root.checkpoint.state.input[1..]
    );
    assert_eq!(
        coordinator_assignment.checkpoint.state.input[0]["content"],
        coordinator_assignment.instructions
    );
    assert!(
        !coordinator_assignment
            .instructions
            .contains("You are the lead agent")
    );
    assert!(
        !coordinator_assignment
            .instructions
            .contains("Main research agent name:")
    );
    assert!(coordinator.task.contains("Final example constraint."));
    assert!(
        coordinator_assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::DELEGATE)
    );
    f.service
        .store
        .steer(
            &run.id,
            "operator",
            &run.root_agent_id,
            "user-example",
            "Inspect the example boundary",
        )
        .unwrap();
    let main_status = f
        .service
        .tool(
            &lead,
            "main-status-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(main_status["steering"][0]["from"], "user");
    let sent = f
        .service
        .tool(
            &lead,
            "steer-example",
            beale_swarm::STEER,
            json!({"agent_id":coordinator.id,"message":"Keep the example boundary in scope"}),
        )
        .unwrap();
    assert_eq!(sent["delivered"], true);
    assert_eq!(
        f.service
            .tool(
                &lead,
                "steer-example",
                beale_swarm::STEER,
                json!({"agent_id":coordinator.id,"message":"Keep the example boundary in scope"})
            )
            .unwrap()["sequence"],
        sent["sequence"]
    );
    assert!(
        f.service
            .tool(
                &coordinator_assignment,
                "invalid-steer-example",
                beale_swarm::STEER,
                json!({"agent_id":coordinator.id,"message":"Example"})
            )
            .is_err()
    );
    let coordinator_status = f
        .service
        .tool(
            &coordinator_assignment,
            "coordinator-status-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(coordinator_status["steering"][0]["from"], "main");
    assert_eq!(
        coordinator_status["steering"][0]["message"],
        "Keep the example boundary in scope"
    );
    let worker: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator_assignment,
                "worker-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"reviewer","task":"Inspect synthetic input"}),
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!worker.allow_subdelegation);
    f.service.tick().await.unwrap();
    let worker_assignment = f.assignment(&worker.assignment_id);
    assert!(
        !worker_assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::DELEGATE)
    );
    let worker_status = f
        .service
        .tool(
            &worker_assignment,
            "worker-status-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(worker_status["orchestrator_agent_id"], coordinator.id);
    assert!(f
        .service
        .tool(
            &worker_assignment,
            "worker-direct-delegate-example",
            beale_swarm::DELEGATE,
            json!({"purpose":"validation","role":"reviewer","task":"Review synthetic evidence"}),
        )
        .unwrap_err()
        .to_string()
        .contains("only the session orchestrator"));
    let proposal = f
        .service
        .tool(
            &worker_assignment,
            "review-proposal-example",
            beale_swarm::BOARD_POST,
            json!({"recipient_agent_id":coordinator.id,"message":"Please approve a reviewer for the synthetic evidence."}),
        )
        .unwrap();
    assert_eq!(proposal["recipient_agent_id"], coordinator.id);
    let request = json!({"purpose":"validation","role":"reviewer","task":"Review synthetic evidence","parent_agent_id":worker.id});
    let reviewer: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator_assignment,
                "approve-review-example",
                beale_swarm::DELEGATE,
                request.clone(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reviewer.parent_id.as_deref(), Some(worker.id.as_str()));
    let topology_request = swarm::execution::Request {
        version: swarm::execution::VERSION,
        workspace_id: f.root.workspace_id.clone(),
        session_id: f.root.session_id.clone(),
    };
    let topology = f
        .service
        .execution_snapshot(&topology_request)
        .await
        .unwrap();
    topology.validate(&topology_request).unwrap();
    assert_eq!(
        topology
            .lineage
            .iter()
            .find(|agent| agent.id == reviewer.id)
            .unwrap()
            .parent_agent_id
            .as_deref(),
        Some(worker.id.as_str())
    );
    assert!(topology.conversations.iter().any(|conversation| {
        (conversation.agent_a == worker.id && conversation.agent_b == coordinator.id)
            || (conversation.agent_b == worker.id && conversation.agent_a == coordinator.id)
    }));
    assert_eq!(
        serde_json::from_value::<Agent>(
            f.service
                .tool(
                    &coordinator_assignment,
                    "approve-review-example",
                    beale_swarm::DELEGATE,
                    request,
                )
                .unwrap()
        )
        .unwrap(),
        reviewer
    );
    assert!(f
        .service
        .tool(
            &coordinator_assignment,
            "approve-review-example",
            beale_swarm::DELEGATE,
            json!({"purpose":"validation","role":"reviewer","task":"Review synthetic evidence"}),
        )
        .unwrap_err()
        .to_string()
        .contains("parent identity conflict"));
    assert!(f
        .service
        .tool(
            &coordinator_assignment,
            "invalid-parent-example",
            beale_swarm::DELEGATE,
            json!({"purpose":"validation","role":"reviewer","task":"Example","parent_agent_id":run.root_agent_id}),
        )
        .is_err());
    let descendants = f
        .service
        .tool(
            &worker_assignment,
            "worker-descendants-example",
            beale_swarm::STATUS,
            json!({"agent_id":""}),
        )
        .unwrap();
    assert_eq!(descendants["agents"][1]["id"], reviewer.id);
    f.service.tick().await.unwrap();
    let reviewer_assignment = f.assignment(&reviewer.assignment_id);
    assert!(
        !reviewer_assignment
            .tools
            .iter()
            .any(|tool| tool.name == beale_swarm::DELEGATE)
    );
    f.complete(&reviewer.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.complete(&worker.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.complete(&coordinator.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let name = beale_swarm::DELEGATE;
    assert!(!lead.tools.iter().any(|tool| tool.name == name));
    assert!(
        f.service
            .tool(&lead, name, name, json!({}))
            .unwrap_err()
            .to_string()
            .contains("only the session orchestrator")
    );
}

#[tokio::test]
async fn expired_cancelled_orchestrator_worker_does_not_hold_the_session_open() {
    let f = Fixture::new().await;
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "cancelled-worker-run-example".into();
    root.agent_id = "cancelled-worker-lead-example".into();
    root.role = "main".into();
    let run = f
        .service
        .start(
            root.clone(),
            profile(),
            FlowId::orchestrated(),
            "Inspect synthetic input".into(),
        )
        .unwrap();
    let coordinator = run
        .agents
        .iter()
        .find(|agent| agent.role == "orchestrator")
        .unwrap();
    f.service.tick().await.unwrap();
    let coordinator_assignment = f.assignment(&coordinator.assignment_id);
    let worker: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator_assignment,
                "worker-cancel-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"reviewer","task":"Inspect synthetic input"}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service.tick().await.unwrap();
    let lease = f.assignment(&worker.assignment_id).lease;
    f.service
        .store
        .cancel(&run.id, &coordinator.id, &worker.id)
        .unwrap();
    f.service.db.with_connection(|db| {
        db.execute("UPDATE runner_assignments SET document=json_set(document,'$.lease_expires_at_ms',1) WHERE id=?1",
            [&worker.assignment_id])?;
        Ok(())
    }).unwrap();
    f.service.tick().await.unwrap();
    let observation = f
        .service
        .journal
        .observation(&worker.assignment_id, crate::runner::now())
        .unwrap()
        .unwrap();
    assert!(observation.completed && !observation.uncertain);
    assert_eq!(observation.assignment.lease.epoch, lease.epoch + 1);
    assert!(matches!(
        observation.assignment.checkpoint.state.phase,
        Phase::Done {
            ending: Ending::Interrupted,
            ..
        }
    ));
    assert!(
        f.service
            .get(&run.id)
            .unwrap()
            .agent(&worker.id)
            .unwrap()
            .status
            .terminal()
    );
    f.complete(&coordinator.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&root.lease.assignment_id, crate::runner::now())
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn orchestrator_keeps_full_request_beyond_task_metadata_limit() {
    let f = Fixture::new().await;
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "long-context-run-example".into();
    root.agent_id = "long-context-lead-example".into();
    root.role = "main".into();
    let request = format!(
        "{}Final synthetic constraint.",
        "Inspect example coverage. ".repeat(750)
    );
    root.checkpoint.state.input = vec![json!({"role":"user","content":request.clone()})];
    let run = f
        .service
        .start(root, profile(), FlowId::orchestrated(), request.clone())
        .unwrap();
    assert!(
        run.agents
            .iter()
            .all(|agent| agent.task.len() <= swarm::MAX_TASK_BYTES)
    );
    f.service.tick().await.unwrap();
    let coordinator = f.assignment(&run.agents[1].assignment_id);
    assert_eq!(coordinator.checkpoint.state.input[0]["content"], request);
}

#[tokio::test]
async fn one_slot_orchestrator_cannot_queue_a_worker_it_would_block() {
    let f = Fixture::new().await;
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    crate::swarm_limit::set(&f.service.db, &f.root.session_id, 1).unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "single-slot-run-example".into();
    root.agent_id = "single-slot-lead-example".into();
    root.role = "main".into();
    let run = f
        .service
        .start(
            root.clone(),
            profile(),
            FlowId::orchestrated(),
            "Inspect synthetic input".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let coordinator = f.assignment(&run.agents[1].assignment_id);
    assert!(
        f.service
            .tool(
                &coordinator,
                "single-slot-delegate-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Inspect synthetic input"}),
            )
            .unwrap_err()
            .to_string()
            .contains("one Swarm slot")
    );
    f.complete(&coordinator.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(f.service.get(&run.id).unwrap().agents.len(), 2);
    assert_eq!(f.assignment(&root.lease.assignment_id).role, "main");
}

#[tokio::test]
async fn reducing_to_one_slot_cancels_a_worker_still_waiting_for_admission() {
    let f = Fixture::new().await;
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    crate::swarm_limit::set(&f.service.db, &f.root.session_id, 2).unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "reduced-slot-run-example".into();
    root.agent_id = "reduced-slot-lead-example".into();
    root.role = "main".into();
    let run = f
        .service
        .start(
            root,
            profile(),
            FlowId::orchestrated(),
            "Inspect synthetic input".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let coordinator = f.assignment(&run.agents[1].assignment_id);
    let worker: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator,
                "reduced-slot-delegate-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Inspect synthetic input"}),
            )
            .unwrap(),
    )
    .unwrap();
    crate::swarm_limit::set(&f.service.db, &run.session_id, 1).unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get(&run.id)
            .unwrap()
            .agent(&worker.id)
            .unwrap()
            .status,
        AgentStatus::Cancelled
    );
}

#[tokio::test]
async fn reducing_to_one_slot_cancels_a_nested_worker_still_waiting_for_admission() {
    let f = Fixture::new().await;
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
    compute.lead = compute.discovery;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                params![f.root.session_id, serde_json::to_string(&compute)?],
            )?;
            Ok(())
        })
        .unwrap();
    crate::swarm_limit::set(&f.service.db, &f.root.session_id, 3).unwrap();
    let mut root = f.root.clone();
    root.lease.assignment_id = "nested-limit-run-example".into();
    root.agent_id = "nested-limit-lead-example".into();
    root.role = "main".into();
    let run = f
        .service
        .start(
            root,
            profile(),
            FlowId::orchestrated(),
            "Inspect synthetic input".into(),
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let coordinator = f.assignment(&run.agents[1].assignment_id);
    let worker: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator,
                "nested-parent-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Inspect synthetic input"}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get(&run.id)
            .unwrap()
            .agent(&worker.id)
            .unwrap()
            .status,
        AgentStatus::Running
    );
    let nested: Agent = serde_json::from_value(
        f.service
            .tool(
                &coordinator,
                "nested-child-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"validation","role":"reviewer","task":"Review synthetic input","parent_agent_id":worker.id}),
            )
            .unwrap(),
    )
    .unwrap();
    crate::swarm_limit::set(&f.service.db, &run.session_id, 1).unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get(&run.id)
            .unwrap()
            .agent(&nested.id)
            .unwrap()
            .status,
        AgentStatus::Cancelled
    );
}

#[tokio::test]
async fn disabling_swarm_cancels_existing_lineage_and_stale_or_foreign_callers_fail() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "delegate-example");
    let mut foreign = f.root.clone();
    foreign.workspace_id = "other-workspace".into();
    assert!(
        f.service
            .tool(
                &foreign,
                "foreign-example",
                beale_swarm::STATUS,
                json!({"agent_id":""})
            )
            .is_err()
    );
    let mut stale = f.root.clone();
    stale.lease.epoch += 1;
    assert!(
        f.service
            .tool(
                &stale,
                "stale-example",
                beale_swarm::DELEGATE,
                json!({"purpose":"discovery","role":"worker","task":"Example task"})
            )
            .is_err()
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.cancel_requested)
    );
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn coordinator_goal_continuation_depends_on_the_root_lifecycle() {
    for goal in [false, true] {
        let f = Fixture::new().await;
        let mut compute = f.service.db.session_compute(&f.root.session_id).unwrap();
        compute.lead = compute.discovery;
        f.service
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE session_compute SET document=?2 WHERE session_id=?1",
                    params![f.root.session_id, serde_json::to_string(&compute)?],
                )?;
                Ok(())
            })
            .unwrap();
        let mut root = f.root.clone();
        root.lease.assignment_id = "goal-run-example".into();
        root.agent_id = "main-goal-example".into();
        root.role = "main".into();
        root.checkpoint.revision = 0;
        if goal {
            root.features.push(FeatureBinding {
                id: beale_goals::FEATURE_ID.into(),
                guidance: beale_goals::PROMPT_EXTENSION.into(),
                subagents: false,
            });
        }
        let run = f
            .service
            .start(
                root.clone(),
                profile(),
                FlowId::orchestrated(),
                "Complete the synthetic objective.".into(),
            )
            .unwrap();
        f.service.tick().await.unwrap();
        let coordinator = f.assignment(&run.agents[1].assignment_id);
        assert_eq!(
            f.service
                .answer_continuation(&coordinator)
                .unwrap()
                .is_some(),
            goal
        );
        f.service
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE runner_assignments SET completed=1 WHERE id=?1",
                    [&root.lease.assignment_id],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(
            f.service
                .answer_continuation(&coordinator)
                .unwrap()
                .is_none()
        );
    }
}

mod status;

mod holds;
