use super::*;
use beale_contracts::{agent_state::SCHEMA_VERSION, inference::MessageFormat};
use beale_storage::rusqlite::params;
use prost::Message;
use tower::ServiceExt;
mod artifact_cleanup;
mod compute;
mod task_http;
mod tasks;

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
            assert_eq!(
                assignment
                    .tools
                    .iter()
                    .any(|tool| tool.name == beale_swarm::DELEGATE),
                subagents,
            );
            session_id = assignment.session_id.clone();
            if subagents && turn == 1 {
                let service = state.swarm.get().unwrap();
                let child: Agent = serde_json::from_value(service.tool(
                    &assignment,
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
                    RUNBOOK_CAPABILITY.into(),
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
                RUNBOOK_CAPABILITY.into(),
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
async fn stopped_turn_settlement_requires_expired_guest_leases_and_fences_them() {
    let f = Fixture::new().await;
    crate::recovery::migrate(&f.service.db).unwrap();
    f.service.cancel("assignment-example").unwrap();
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
    assert_eq!(f.service.settle_stopped_turn(&turn).unwrap(), None);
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
    let mut intent = assignment(&template.root, &child, None);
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
    let assignment = assignment(&template, &child, None);
    assert_eq!(assignment.workspace_id, f.root.workspace_id);
    assert_eq!(assignment.session_id, f.root.session_id);
    assert_eq!(assignment.runner_id, f.root.runner_id);
    assert_eq!(assignment.inference_profile_id, f.root.inference_profile_id);
    assert!(assignment.tools.iter().any(|t| t.name == "example_tool"));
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
