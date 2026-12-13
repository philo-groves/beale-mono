use super::*;
use crate::runner::{Action, Backend, HostBackend, Profile, Proxy};
use beale_contracts::runner::{Assignment, Infer, InferenceResult, Response};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::sync::Mutex as StdMutex;

struct NoGuests;
impl crate::swarm::allocation::Hosts for NoGuests {
    fn call<'a>(
        &'a self,
        _: &'a str,
        _: beale_contracts::swarm_compute::Request,
    ) -> BoxFuture<'a, anyhow::Result<beale_contracts::swarm_compute::Response>> {
        panic!("Local Only contacted guest infrastructure")
    }
    fn endpoint(
        &self,
        _: &str,
        _: &beale_contracts::swarm_compute::Resource,
    ) -> anyhow::Result<String> {
        panic!("Local Only required a guest proxy URL")
    }
}

struct Scripted {
    host: HostBackend,
    steps: StdMutex<HashMap<String, usize>>,
    delegate: bool,
    hold_command: bool,
    delay_child_tool: bool,
    hold_after_delegate: bool,
}
impl Backend for Scripted {
    fn host_paths(
        &self,
        assignment: &Assignment,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        self.host.host_paths(assignment)
    }

    fn execution_scope(&self, assignment: &Assignment) -> anyhow::Result<String> {
        self.host.execution_scope(assignment)
    }
    fn infer<'a>(
        &'a self,
        assignment: &'a Assignment,
        _: &'a Profile,
        _: &'a Infer,
    ) -> BoxFuture<'a, anyhow::Result<Response>> {
        Box::pin(async move {
            assert_eq!(assignment.runner_id, crate::runner::HOST_RUNNER);
            let step = {
                let mut steps = self.steps.lock().unwrap();
                let count = steps
                    .entry(assignment.lease.assignment_id.clone())
                    .or_default();
                let step = *count;
                *count += 1;
                step
            };
            let lead = assignment.role == "main";
            let catalog = crate::catalog::assigned(&self.host.0, assignment).unwrap();
            let loaded = crate::catalog::loaded(
                assignment
                    .checkpoint
                    .state
                    .completed
                    .values()
                    .map(|call| (call.name.as_str(), call.output.as_str())),
            );
            let definitions: Vec<_> = assignment
                .tools
                .iter()
                .map(|tool| tool.definition.clone())
                .collect();
            let visible = catalog.visible(&definitions, &loaded);
            if step == 0 {
                assert!(
                    !visible
                        .iter()
                        .any(|tool| tool["name"] == beale_swarm::STATUS)
                );
                assert!(
                    visible
                        .iter()
                        .any(|tool| tool["name"] == crate::catalog::LOAD)
                );
                return Ok(Response::Inference(InferenceResult::Completed {
                    continue_after_answer: None,
                    text: String::new(),
                    calls: vec![InferenceCall {
                        id: "load-swarm-example".into(),
                        name: crate::catalog::LOAD.into(),
                        arguments: json!({"kind":"feature","id":beale_swarm::FEATURE_ID})
                            .to_string(),
                    }],
                    continuation: vec![],
                    reasoning_summaries: vec![],
                    usage: None,
                }));
            }
            assert!(
                visible
                    .iter()
                    .any(|tool| tool["name"] == beale_swarm::STATUS)
            );
            assert_eq!(
                visible
                    .iter()
                    .any(|tool| tool["name"] == beale_swarm::DELEGATE),
                assignment
                    .tools
                    .iter()
                    .any(|tool| tool.name == beale_swarm::DELEGATE)
            );
            let step = step - 1;
            let orchestrator = assignment.role == "orchestrator";
            let worker = !lead && !orchestrator;
            let calls = if (self.hold_command && lead && step == 0)
                || (self.hold_after_delegate && (orchestrator || lead) && step >= 1)
            {
                vec![InferenceCall { id: "command-example".into(), name: beale_tools::COMMAND_TOOL_NAME.into(),
                    arguments: json!({"command":if cfg!(windows) { "Start-Sleep -Seconds 60" } else { "sleep 60" }}).to_string() }]
            } else if orchestrator && self.delegate && step == 0 {
                vec![InferenceCall { id: "delegate-example".into(), name: beale_swarm::DELEGATE.into(),
                    arguments: json!({"purpose":"discovery","role":"worker","task":"Write a synthetic fixture on the selected compute."}).to_string() }]
            } else if orchestrator {
                if self.delegate {
                    let run_id: String = self
                        .host
                        .0
                        .db
                        .with_connection(|db| {
                            Ok(db.query_row(
                                "SELECT run_id FROM swarm_members WHERE assignment_id=?1",
                                [&assignment.lease.assignment_id],
                                |row| row.get(0),
                            )?)
                        })
                        .unwrap();
                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        loop {
                            let run = self.host.0.swarm.get().unwrap().get(&run_id).unwrap();
                            if run.agents.iter().any(|agent| {
                                agent.parent_id.as_deref() == Some(&assignment.agent_id)
                                    && agent.status.terminal()
                            }) {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                    })
                    .await
                    .unwrap();
                }
                vec![]
            } else if step == 0 {
                vec![InferenceCall { id: "write-example".into(), name: "write".into(),
                    arguments: serde_json::to_string_pretty(&json!({"path":if worker { "child-example.txt" } else { "main-example.txt" },"content":"Synthetic host output"})).unwrap() }]
            } else if !self.delegate && !self.hold_command && lead && step == 1 {
                vec![InferenceCall { id: "publish-example".into(), name: beale_contracts::swarm::artifacts::PUBLISH.into(),
                    arguments: json!({"path":"main-example.txt","name":"Example host artifact","description":"Synthetic fixture"}).to_string() }]
            } else if !self.delegate && !self.hold_command && lead && step == 2 {
                vec![InferenceCall { id: "fetch-example".into(), name: beale_contracts::swarm::artifacts::FETCH.into(),
                    arguments: json!({"source":"workspace","reference":"main-example.txt","destination":"fetched-example.txt"}).to_string() }]
            } else {
                vec![]
            };
            Ok(Response::Inference(InferenceResult::Completed {
                continue_after_answer: None,
                text: if calls.is_empty() {
                    "Synthetic task complete.".into()
                } else {
                    String::new()
                },
                calls,
                continuation: vec![],
                reasoning_summaries: vec!["Synthetic reasoning summary".into()],
                usage: None,
            }))
        })
    }
    fn tool<'a>(
        &'a self,
        assignment: &'a Assignment,
        profile: &'a Profile,
        call: &'a PendingCall,
    ) -> BoxFuture<'a, anyhow::Result<Action>> {
        Box::pin(async move {
            if self.delay_child_tool && assignment.role == "worker" {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            self.host.tool(assignment, profile, call).await
        })
    }
    fn output(&self, report: &beale_contracts::runner::ExecutionReport) -> Response {
        self.host.output(report)
    }
}

#[tokio::test]
async fn local_only_first_swarm_turn_and_child_execute_host_tools_without_guests() {
    for delegate in [false, true] {
        let (root, state, recovery) = registered_fixture().await;
        let (mut request, _) = recovery.current().unwrap();
        request.prompt = format!(
            "Review synthetic scope. {} Final example constraint.",
            "Inspect the example repository carefully. ".repeat(12)
        );
        request.time_limit_minutes = 20;
        request.compute = Some(
            beale_contracts::compute::Selection {
                swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Subagents),
                ..Default::default()
            }
            .into(),
        );
        for rule in beale_safety::rules(&state.db).unwrap() {
            state
                .db
                .save_permission_rule(&rule.id, &rule.title, &rule.instruction, false)
                .unwrap();
        }
        // Even configured local containers must not attract Local Only work.
        state
            .db
            .edit_compute_inventory(beale_contracts::compute::Mutation {
                expected_revision: state.db.compute_inventory().unwrap().revision,
                edit: beale_contracts::compute::Edit::SaveContainer(
                    beale_contracts::compute::Container {
                        id: Uuid::new_v4(),
                        name: "Example unused container".into(),
                        host: "local".into(),
                        hosts: Vec::new(),
                        engine: beale_contracts::compute::ContainerEngine::Docker,
                        image: "example/image:latest".into(),
                        dockerfile: None,
                        max_concurrent_agents: 1,
                        allow_auto_scaling: false,
                    },
                ),
            })
            .unwrap();
        let proxy = Proxy::new(
            state.db.clone(),
            Arc::new(Scripted {
                host: HostBackend(state.clone()),
                steps: StdMutex::new(HashMap::new()),
                delegate,
                hold_command: false,
                delay_child_tool: false,
                hold_after_delegate: false,
            }),
        )
        .unwrap();
        let service = crate::swarm::Service::new(
            state.db.clone(),
            proxy.journal().clone(),
            beale_swarm::flow::Registry::default(),
            Arc::new(NoGuests),
        )
        .unwrap();
        service.attach_host_executor(proxy.clone()).unwrap();
        state
            .swarm
            .set(service)
            .unwrap_or_else(|_| panic!("already attached"));
        let id = Uuid::new_v4();
        let detail = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            engine::run_turn_named(state.clone(), request.clone(), None, None, id),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            detail.messages.last().unwrap().text,
            "Synthetic task complete."
        );
        assert_eq!(
            std::fs::read_to_string(root.join("workspace/main-example.txt")).unwrap(),
            "Synthetic host output"
        );
        assert_eq!(root.join("workspace/child-example.txt").exists(), delegate);
        if !delegate {
            assert_eq!(
                std::fs::read_to_string(root.join("workspace/fetched-example.txt")).unwrap(),
                "Synthetic host output"
            );
        }
        let run = state.swarm.get().unwrap().get(&format!("{id}.1")).unwrap();
        assert_eq!(run.agents.len(), if delegate { 3 } else { 2 });
        let live = super::Recovery {
            db: state.db.clone(),
            id: id.to_string(),
        };
        let (events, _) = live.events(0).unwrap();
        let saved_deadline = crate::time_limit::get(&state.db, &detail.summary.as_ref().unwrap().id)
            .unwrap()
            .unwrap()
            .soft_ms as u64;
        assert!(events.iter().any(|event| {
            event.kind == SessionStreamKind::SessionStarted as i32
                && event.detail.as_ref().is_some_and(|initial| {
                    initial.summary.is_some() && initial.time_limit_soft_ms == saved_deadline
                })
        }));
        assert!(
            events
                .iter()
                .any(|event| event.kind == SessionStreamKind::ReasoningDelta as i32)
        );
        assert!(
            events
                .iter()
                .any(|event| event.kind == SessionStreamKind::ToolFinished as i32)
        );
        assert!(
            events
                .iter()
                .any(|event| event.kind == SessionStreamKind::SubagentStarted as i32)
        );
        assert!(events.iter().all(|event| {
            event.subagent_id.is_empty() || Uuid::parse_str(&event.subagent_id).is_ok()
        }));
        assert!(events.iter().any(|event| {
            event.kind == SessionStreamKind::SubagentStarted as i32
                && event.subagent_id == run.agents[1].id
                && event.subagent.as_ref().is_some_and(|summary| {
                    summary.task == run.agents[1].task
                        && summary.task.contains("Final example constraint.")
                })
        }));
        if delegate {
            assert!(events.iter().any(|event| {
                event.kind == SessionStreamKind::ToolFinished as i32
                    && !event.subagent_id.is_empty()
            }));
        }
        for agent in &run.agents {
            let observed = state
                .swarm
                .get()
                .unwrap()
                .session_journal()
                .observation(&agent.assignment_id, crate::runner::now())
                .unwrap()
                .unwrap();
            assert_eq!(observed.assignment.runner_id, crate::runner::HOST_RUNNER);
            assert!(observed.completed);
            assert!(
                observed
                    .assignment
                    .tools
                    .iter()
                    .filter(|tool| tool.owner == beale_contracts::runner::ToolOwner::Base)
                    .all(|tool| tool.location == beale_contracts::runner::ToolLocation::AppServer)
            );
        }
        // Reattaching to the same receipt must not repeat inference or tools.
        let replay = engine::run_turn_named(state.clone(), request, None, None, id)
            .await
            .unwrap();
        assert_eq!(detail, replay);
        assert_eq!(events.len(), live.events(0).unwrap().0.len());
        let snapshot_request = beale_contracts::swarm::execution::Request {
            version: beale_contracts::swarm::execution::VERSION,
            workspace_id: run.workspace_id.clone(),
            session_id: detail.summary.as_ref().unwrap().id.clone(),
        };
        let response = session_router(state.clone())
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(beale_contracts::swarm::execution::PATH)
                    .header("authorization", "Bearer example-token")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_vec(&snapshot_request).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let topology: beale_contracts::swarm::execution::Response = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap(),
        )
        .unwrap();
        topology.validate(&snapshot_request).unwrap();
        assert_eq!(topology.servers[0].resources[0].key, "Host machine");
        // Recover a crash after Done was checkpointed but before completion was acknowledged.
        let assignment_id = format!("{id}.1");
        let mut saved = proxy
            .journal()
            .observation(&assignment_id, crate::runner::now())
            .unwrap()
            .unwrap()
            .assignment;
        let epoch = saved.lease.epoch;
        saved.lease_expires_at_ms = 0;
        state
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE runner_assignments SET completed=0,document=?2 WHERE id=?1",
                    beale_storage::rusqlite::params![assignment_id, serde_json::to_string(&saved)?],
                )?;
                Ok(())
            })
            .unwrap();
        state
            .swarm
            .get()
            .unwrap()
            .resume_host_assignment(&assignment_id)
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let observed = proxy
                    .journal()
                    .observation(&assignment_id, crate::runner::now())
                    .unwrap()
                    .unwrap();
                if observed.completed {
                    assert_eq!(observed.assignment.lease.epoch, epoch + 1);
                    assert_eq!(observed.assignment.checkpoint, saved.checkpoint);
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        drop(live);
        drop(recovery);
        drop(proxy);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn local_swarm_stop_interrupts_host_command_and_commits_a_stopped_turn() {
    let (root, state, recovery) = registered_fixture().await;
    let (mut request, _) = recovery.current().unwrap();
    request.compute = Some(
        beale_contracts::compute::Selection {
            swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Subagents),
            ..Default::default()
        }
        .into(),
    );
    for rule in beale_safety::rules(&state.db).unwrap() {
        state
            .db
            .save_permission_rule(&rule.id, &rule.title, &rule.instruction, false)
            .unwrap();
    }
    let proxy = Proxy::new(
        state.db.clone(),
        Arc::new(Scripted {
            host: HostBackend(state.clone()),
            steps: StdMutex::new(HashMap::new()),
            delegate: false,
            hold_command: true,
            delay_child_tool: false,
            hold_after_delegate: false,
        }),
    )
    .unwrap();
    let service = crate::swarm::Service::new(
        state.db.clone(),
        proxy.journal().clone(),
        beale_swarm::flow::Registry::default(),
        Arc::new(NoGuests),
    )
    .unwrap();
    service.attach_host_executor(proxy.clone()).unwrap();
    state
        .swarm
        .set(service)
        .unwrap_or_else(|_| panic!("already attached"));
    let id = Uuid::new_v4();
    let (sender, receiver) = watch::channel(false);
    let task = tokio::spawn(engine::run_turn_named(
        state.clone(),
        request,
        None,
        Some(receiver),
        id,
    ));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let started: bool = state.db.with_connection(|db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runner_operations WHERE kind='call_tool' AND state='running')", [], |row| row.get(0)
            )?)).unwrap();
            if started { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    sender.send_replace(true);
    let detail = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(detail.messages.last().unwrap().text, crate::STOPPED_ANSWER);
    let observed = proxy
        .journal()
        .observation(&format!("{id}.1"), crate::runner::now())
        .unwrap()
        .unwrap();
    assert!(observed.completed && !observed.uncertain);
    drop(recovery);
    drop(proxy);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn stopped_swarm_turn_waits_for_child_to_finish_stopping() {
    let (root, state, recovery) = registered_fixture().await;
    let (mut request, _) = recovery.current().unwrap();
    request.compute = Some(
        beale_contracts::compute::Selection {
            swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Subagents),
            ..Default::default()
        }
        .into(),
    );
    for rule in beale_safety::rules(&state.db).unwrap() {
        state
            .db
            .save_permission_rule(&rule.id, &rule.title, &rule.instruction, false)
            .unwrap();
    }
    let proxy = Proxy::new(
        state.db.clone(),
        Arc::new(Scripted {
            host: HostBackend(state.clone()),
            steps: StdMutex::new(HashMap::new()),
            delegate: true,
            hold_command: false,
            delay_child_tool: true,
            hold_after_delegate: true,
        }),
    )
    .unwrap();
    let service = crate::swarm::Service::new(
        state.db.clone(),
        proxy.journal().clone(),
        beale_swarm::flow::Registry::default(),
        Arc::new(NoGuests),
    )
    .unwrap();
    service.attach_host_executor(proxy.clone()).unwrap();
    state
        .swarm
        .set(service)
        .unwrap_or_else(|_| panic!("already attached"));
    let id = Uuid::new_v4();
    let assignment_id = format!("{id}.1");
    let (sender, receiver) = watch::channel(false);
    let task = tokio::spawn(engine::run_turn_named(
        state.clone(),
        request,
        None,
        Some(receiver),
        id,
    ));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let run = state.swarm.get().unwrap().get(&assignment_id);
            if let Ok(run) = run
                && let (Some(coordinator), Some(worker)) = (
                    run.agents.iter().find(|agent| agent.role == "orchestrator"),
                    run.agents.iter().find(|agent| agent.role == "worker"),
                )
            {
                let running: i64 = state.db.with_connection(|db| Ok(db.query_row(
                    "SELECT COUNT(DISTINCT assignment_id) FROM runner_operations WHERE assignment_id IN (?1,?2) AND kind='call_tool' AND state='running'",
                    beale_storage::rusqlite::params![coordinator.assignment_id, worker.assignment_id], |row| row.get(0)
                )?)).unwrap();
                if running == 2 { break; }
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    sender.send_replace(true);
    let detail = tokio::time::timeout(std::time::Duration::from_secs(10), task)
        .await
        .unwrap_or_else(|_| {
            let run = state.swarm.get().unwrap().get(&assignment_id).unwrap();
            panic!("stop did not settle: {:?}", run.agents);
        })
        .unwrap()
        .unwrap();
    assert_eq!(detail.messages.last().unwrap().text, crate::STOPPED_ANSWER);
    let run = state.swarm.get().unwrap().get(&assignment_id).unwrap();
    assert!(run.finished());
    assert_eq!(detail.subagents.len(), 2);
    assert!(
        detail
            .subagents
            .iter()
            .all(|agent| agent.status == "cancelled")
    );
    let live = super::Recovery {
        db: state.db.clone(),
        id: id.to_string(),
    };
    assert!(live.events(0).unwrap().0.iter().any(|event| {
        event.kind == SessionStreamKind::Recovering as i32
            && event.text.starts_with("Stop requested.")
    }));
    assert!(live.events(0).unwrap().0.iter().any(|event| {
        event.kind == SessionStreamKind::SubagentStarted as i32
            && event
                .subagent
                .as_ref()
                .is_some_and(|item| item.status == "stopping")
    }));
    drop(live);
    drop(recovery);
    drop(proxy);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}
