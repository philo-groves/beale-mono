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
    children: usize,
    record_candidate: bool,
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
        inference: &'a Infer,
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
            if self.record_candidate && step > 0 && lead {
                assert!(
                    inference
                        .input
                        .iter()
                        .filter(|item| item["type"] == "function_call_output")
                        .all(|item| item["output"].as_str().is_none_or(|text| text.len()
                            <= beale_contracts::inference::MAX_MODEL_TOOL_OUTPUT_BYTES))
                );
            }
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
            if self.record_candidate {
                assert!(
                    catalog
                        .prompt()
                        .contains("Candidate records capture specific, unvalidated hypotheses")
                );
                assert!(visible.iter().any(|tool| tool["name"] == "findings_create"));
            }
            if step == 0 {
                assert!(catalog.prompt().contains("### Active Swarm instructions"));
                assert!(loaded.is_empty());
                assert!(
                    visible
                        .iter()
                        .any(|tool| tool["name"] == beale_swarm::STATUS)
                );
                assert!(
                    visible
                        .iter()
                        .any(|tool| tool["name"] == crate::catalog::LOAD)
                );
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
            let orchestrator = assignment.role == "orchestrator";
            assert_eq!(
                visible
                    .iter()
                    .any(|tool| tool["name"] == beale_swarm::STEER),
                assignment
                    .tools
                    .iter()
                    .any(|tool| tool.name == beale_swarm::STEER)
            );
            let worker = !lead && !orchestrator;
            let calls = if (self.hold_command && lead && step == 0)
                || (self.hold_after_delegate && (orchestrator || lead) && step >= 1)
            {
                vec![InferenceCall { id: "command-example".into(), name: beale_tools::COMMAND_TOOL_NAME.into(),
                    arguments: json!({"command":if cfg!(windows) { "Start-Sleep -Seconds 60" } else { "sleep 60" }}).to_string() }]
            } else if orchestrator && self.delegate && step == 0 {
                (0..self.children).map(|index| InferenceCall {
                    id: format!("delegate-example-{index}"), name: beale_swarm::DELEGATE.into(),
                    arguments: json!({"purpose":"discovery","role":"worker","task":"Write a synthetic fixture on the selected compute."}).to_string()
                }).collect()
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
                    let wait_seconds = if self.children > 1 { 90 } else { 10 };
                    tokio::time::timeout(std::time::Duration::from_secs(wait_seconds), async {
                        loop {
                            let run = self.host.0.swarm.get().unwrap().get(&run_id).unwrap();
                            if run
                                .agents
                                .iter()
                                .filter(|agent| {
                                    agent.parent_id.as_deref() == Some(&assignment.agent_id)
                                        && agent.status.terminal()
                                })
                                .count()
                                == self.children
                            {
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
                    arguments: serde_json::to_string_pretty(&json!({"path":if worker && self.children > 1 { format!("child-example-{}.txt", assignment.agent_id) } else if worker { "child-example.txt".into() } else { "main-example.txt".into() },"content":"Synthetic host output"})).unwrap() }]
            } else if self.record_candidate && lead && step == 1 {
                vec![InferenceCall {id:"candidate-example".into(),name:"findings_create".into(),arguments:json!({
                    "title":"Example resource-bound hypothesis","summary":"Synthetic source-only observation; runtime remains untested.",
                    "hypothesis":"An example input may exceed a documented resource bound; applicability and impact are unknown.",
                    "impact_score":10,"reachability_score":20
                }).to_string()}]
            } else if !self.record_candidate
                && !self.delegate
                && !self.hold_command
                && lead
                && step == 1
            {
                vec![InferenceCall { id: "publish-example".into(), name: beale_contracts::swarm::artifacts::PUBLISH.into(),
                    arguments: json!({"path":"main-example.txt","name":"Example host artifact","description":"Synthetic fixture"}).to_string() }]
            } else if !self.record_candidate
                && !self.delegate
                && !self.hold_command
                && lead
                && step == 2
            {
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
            let mut action = self.host.tool(assignment, profile, call).await?;
            if self.record_candidate
                && call.call.name == "write"
                && let Action::Reply(Response::ToolResult(result)) = &mut action
            {
                result
                    .model_output
                    .push_str(&"Synthetic retained output. ".repeat(120_000));
            }
            Ok(action)
        })
    }
    fn output(&self, report: &beale_contracts::runner::ExecutionReport) -> Response {
        self.host.output(report)
    }
}

fn scripted_swarm(state: &SessionState, delegate: bool) -> Proxy {
    scripted_swarm_with_children(state, delegate, 1)
}

fn scripted_swarm_with_children(state: &SessionState, delegate: bool, children: usize) -> Proxy {
    scripted_research_swarm(state, delegate, children, false)
}

fn scripted_research_swarm(
    state: &SessionState,
    delegate: bool,
    children: usize,
    record_candidate: bool,
) -> Proxy {
    let proxy = Proxy::new(
        state.db.clone(),
        Arc::new(Scripted {
            host: HostBackend(state.clone()),
            steps: StdMutex::new(HashMap::new()),
            delegate,
            children,
            record_candidate,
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
    proxy
}

#[tokio::test]
async fn cipher_goal_and_swarm_continue_after_unavailable_review() {
    let (root, state, recovery) =
        registered_fixture_for_mode(beale_contracts::workspace_mode::WorkspaceMode::Ciphers).await;
    let (mut request, _) = recovery.current().unwrap();
    // Inference is scripted. The reviewer has no configured provider in this fixture.
    request.provider = beale_contracts::v1::ProviderId::Custom as i32;
    request.model = "custom-example-unavailable::model-example".into();
    request.goal_mode = true;
    request.goal_max_turns = 2;
    request.compute = Some(
        beale_contracts::compute::Selection {
            swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Subagents),
            ..Default::default()
        }
        .into(),
    );
    let proxy = scripted_swarm(&state, true);
    let detail = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        engine::run_turn_named(state.clone(), request, None, None, Uuid::new_v4()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(detail.goal.unwrap().turns_used, 2);
    assert_eq!(
        detail.messages.last().unwrap().text,
        "Synthetic task complete."
    );
    assert!(
        detail
            .messages
            .iter()
            .flat_map(|message| &message.tools)
            .any(|tool| tool.name == "write" && tool.is_error)
    );
    assert!(!root.join("workspace/main-example.txt").exists());
    assert!(!root.join("workspace/child-example.txt").exists());
    drop(proxy);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn local_only_first_swarm_turn_and_child_execute_host_tools_without_guests() {
    for delegate in [false, true] {
        let (root, state, recovery) = registered_fixture().await;
        // A valid host manifest can exceed the runner's blob limit. Startup
        // must not transfer its retained history to either lead or children.
        if !delegate {
            use std::io::Write;
            let mut manifest = std::fs::OpenOptions::new()
                .append(true)
                .open(root.join("workspace/workspace.json"))
                .unwrap();
            manifest
                .write_all(&vec![
                    b' ';
                    beale_contracts::runner::MAX_BLOB_BYTES as usize + 1
                ])
                .unwrap();
        }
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
        let proxy = scripted_swarm(&state, delegate);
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
            assert!(
                observed
                    .assignment
                    .files
                    .iter()
                    .all(|f| f.path != "workspace.json")
            );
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
        assert!(
            topology
                .completed
                .iter()
                .any(|item| { item.agent.id == run.agents[1].id && item.server_id == "local" })
        );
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

#[test]
fn eighty_agent_local_swarm_completes_on_server_sized_worker_stacks() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_stack_size(8 * 1024 * 1024)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // Run the whole turn on a worker rather than the test caller's stack.
        tokio::spawn(async {
            let (root, state, recovery) = registered_fixture().await;
            let (mut request, _) = recovery.current().unwrap();
            request.swarm_max_agents = 80;
            request.compute = Some(
                beale_contracts::compute::Selection {
                    swarm_configuration: Some(
                        beale_contracts::compute::SwarmConfiguration::Subagents,
                    ),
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
            let proxy = scripted_swarm_with_children(&state, true, 78);
            let id = Uuid::new_v4();
            let detail = tokio::time::timeout(
                std::time::Duration::from_secs(120),
                engine::run_turn_named(state.clone(), request, None, None, id),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                detail.messages.last().unwrap().text,
                "Synthetic task complete."
            );
            let swarm = state.swarm.get().unwrap();
            let run = swarm.get(&format!("{id}.1")).unwrap();
            assert_eq!(run.agents.len(), 80);
            for agent in run.agents {
                let observed = proxy
                    .journal()
                    .observation(&agent.assignment_id, crate::runner::now())
                    .unwrap()
                    .unwrap();
                assert!(
                    observed.completed,
                    "unfinished synthetic agent: {}",
                    agent.id
                );
                assert_eq!(observed.assignment.runner_id, crate::runner::HOST_RUNNER);
            }
            assert_eq!(
                std::fs::read_dir(root.join("workspace"))
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter(|file| file
                        .file_name()
                        .to_string_lossy()
                        .starts_with("child-example-"))
                    .count(),
                78
            );
            drop(proxy);
            drop(recovery);
            drop(state);
            std::fs::remove_dir_all(root).unwrap();
        })
        .await
        .unwrap();
    });
}

#[tokio::test]
#[cfg(feature = "findings")]
async fn source_only_swarm_records_a_candidate_and_keeps_full_large_tool_evidence() {
    let (root, state, recovery) = registered_fixture().await;
    let (mut request, _) = recovery.current().unwrap();
    request.prompt="Inspect synthetic source only. Runtime validation is unavailable; defer screening and reporting.".into();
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
    let proxy = scripted_research_swarm(&state, false, 1, true);
    let id = Uuid::new_v4();
    let detail = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        engine::run_turn_named(state.clone(), request, None, None, id),
    )
    .await
    .unwrap()
    .unwrap();
    let session = &detail.summary.as_ref().unwrap().id;
    let (record,full_output):(String,String)=state.db.with_connection(|db|Ok((
        db.query_row("SELECT record_json FROM findings WHERE workspace_id=?1",[&detail.summary.as_ref().unwrap().workspace_id],|r|r.get(0))?,
        db.query_row("SELECT output FROM session_tool_calls WHERE session_id=?1 AND name='write' AND agent_role='main'",[session],|r|r.get(0))?
    ))).unwrap();
    let finding: Value = serde_json::from_str(&record).unwrap();
    assert!(finding["state"]["candidate"].is_object());
    assert!(finding["state"]["validated"].is_null());
    assert!(full_output.len() > 3_000_000);
    let run = state.swarm.get().unwrap().get(&format!("{id}.1")).unwrap();
    let progress = state
        .swarm
        .get()
        .unwrap()
        .research_progress(&run)
        .unwrap()
        .unwrap();
    assert_eq!(progress.candidates_created, 1);
    assert!(!progress.disposition_check_required);
    // Reports/completions in another session must not inherit this candidate.
    let mut other = run.clone();
    other.session_id = "session-other-example".into();
    let mut completed = other.agents.last().unwrap().clone();
    completed.parent_id = Some(other.root_agent_id.clone());
    completed.status = beale_contracts::swarm::AgentStatus::Completed;
    other
        .agents
        .extend([completed.clone(), completed.clone(), completed]);
    let empty = state
        .swarm
        .get()
        .unwrap()
        .research_progress(&other)
        .unwrap()
        .unwrap();
    assert_eq!(empty.candidates_created, 0);
    assert!(empty.disposition_check_required);
    state
        .db
        .set_feature_enabled(beale_findings::FEATURE_ID, false)
        .unwrap();
    assert!(
        state
            .swarm
            .get()
            .unwrap()
            .research_progress(&run)
            .unwrap()
            .is_none()
    );
    drop(proxy);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn startup_staging_failure_is_terminal_and_replayable_without_guest_dispatch() {
    let (root, state, original) = registered_fixture().await;
    let (mut request, _) = original.current().unwrap();
    request.compute = Some(
        beale_contracts::compute::Selection {
            swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Subagents),
            ..Default::default()
        }
        .into(),
    );
    let proxy = Proxy::new(state.db.clone(), Arc::new(HostBackend(state.clone()))).unwrap();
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
    std::fs::File::create(root.join("workspace/AGENTS.md"))
        .unwrap()
        .set_len(beale_contracts::runner::MAX_BLOB_BYTES + 1)
        .unwrap();
    let recovery = Recovery::admit(&state.db, &Uuid::new_v4().to_string(), &request).unwrap();
    super::start(&state, recovery.clone()).await.unwrap();
    let events = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let (events, done) = recovery.events(0).unwrap();
            if done {
                break events;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let failed = events.last().unwrap();
    assert_eq!(failed.kind, SessionStreamKind::Failed as i32);
    assert_eq!(failed.text, TurnError::StartupWorkspace.message());
    assert!(!failed.text.contains(&root.to_string_lossy().to_string()));
    assert_eq!(
        TurnError::StartupWorkspace.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert!(
        !events
            .iter()
            .any(|e| e.kind == SessionStreamKind::ToolStarted as i32)
    );
    super::start(&state, recovery.clone()).await.unwrap();
    assert_eq!(recovery.events(0).unwrap(), (events, true));
    assert!(state.turn_stops.lock().await.is_empty());
    drop(recovery);
    drop(original);
    drop(proxy);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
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
            children: 1,
            record_candidate: false,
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
            children: 1,
            record_candidate: false,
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

struct CoverageScript(HostBackend);
impl Backend for CoverageScript {
    fn host_paths(
        &self,
        a: &Assignment,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        self.0.host_paths(a)
    }
    fn execution_scope(&self, a: &Assignment) -> anyhow::Result<String> {
        self.0.execution_scope(a)
    }
    fn output(&self, r: &beale_contracts::runner::ExecutionReport) -> Response {
        self.0.output(r)
    }
    fn tool<'a>(
        &'a self,
        a: &'a Assignment,
        p: &'a Profile,
        c: &'a PendingCall,
    ) -> BoxFuture<'a, anyhow::Result<Action>> {
        self.0.tool(a, p, c)
    }
    fn infer<'a>(
        &'a self,
        a: &'a Assignment,
        _: &'a Profile,
        _: &'a Infer,
    ) -> BoxFuture<'a, anyhow::Result<Response>> {
        Box::pin(async move {
            assert_eq!(a.runner_id, crate::runner::HOST_RUNNER);
            assert!(!a.tools.iter().any(|t| t.name == beale_swarm::DELEGATE));
            assert!(a.instructions.contains("Find Audit Targets"));
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let mut calls = vec![];
            let mut call = |name: &str, arguments: Value| {
                calls.push(InferenceCall {
                    id: format!("coverage-example-{}", a.checkpoint.state.completed.len()),
                    name: name.into(),
                    arguments: arguments.to_string(),
                })
            };
            if a.role != "main" {
                if !a
                    .checkpoint
                    .state
                    .completed
                    .values()
                    .any(|c| c.name == crate::catalog::LOAD)
                {
                    call(
                        crate::catalog::LOAD,
                        json!({"kind":"feature","id":beale_swarm::FEATURE_ID}),
                    );
                } else {
                    let page = crate::coverage::page(&self.0.0.db, &a.session_id, 0)?;
                    if let Some(item) = page
                        .items
                        .iter()
                        .find(|i| i.state == "assigned" && i.agent_id == a.agent_id)
                    {
                        call(
                            beale_contracts::coverage::TOOL,
                            json!({"action":"report","report":{"surface_id":item.surface_id,"reviewed_revision":item.observed_revision,"outcome":"audit_target","rationale":"Synthetic boundary merits review","evidence":["synthetic-fixture-observation"],"limitations":"Initial triage only","unprivileged_reachability":"Synthetic public input"}}),
                        );
                    } else if page.pending > 0 {
                        call(beale_contracts::coverage::TOOL, json!({"action":"claim"}));
                    }
                }
            }
            self.0.finish_inference(
                a,
                InferenceResult::Completed {
                    continue_after_answer: None,
                    text: if calls.is_empty() {
                        "Synthetic phase report".into()
                    } else {
                        String::new()
                    },
                    calls,
                    continuation: vec![],
                    reasoning_summaries: vec![],
                    usage: None,
                },
            )
        })
    }
}
#[tokio::test]
async fn oai948_local_only_covers_frozen_map_with_one_or_many_slots() {
    for capacity in [1, 4] {
        let (root, state, recovery) = registered_fixture().await;
        let (mut request, _) = recovery.current().unwrap();
        for n in 0..24 {
            super::coverage_tests::add(
                &state,
                &request.workspace_id,
                &format!("Example coverage component {n}"),
            );
        }
        request.swarm_max_agents = capacity;
        request.compute = Some(
            beale_contracts::compute::Selection {
                swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::Oai948),
                phase: Some(beale_contracts::coverage::Phase::FindAuditTargets),
                ..Default::default()
            }
            .into(),
        );
        let proxy = Proxy::new(
            state.db.clone(),
            Arc::new(CoverageScript(HostBackend(state.clone()))),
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
        let detail = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            engine::run_turn_named(state.clone(), request, None, None, Uuid::new_v4()),
        )
        .await
        .unwrap()
        .unwrap();
        let session = detail.summary.unwrap().id;
        let page = crate::coverage::page(&state.db, &session, 0).unwrap();
        assert_eq!(page.total, 24);
        assert_eq!(page.audit_targets, 24);
        assert_eq!(page.remaining(), 0);
        assert_eq!(page.failed, 0);
        assert!(state.db.session_compute(&session).unwrap().is_oai948());
        let workers:i64=state.db.with_connection(|db|Ok(db.query_row("SELECT count(*) FROM runner_assignments WHERE json_extract(document,'$.session_id')=?1 AND json_extract(document,'$.role')='scout'",[&session],|r|r.get(0))?)).unwrap();
        if capacity == 1 {
            assert_eq!(workers, 0);
        } else {
            assert!(workers > 0);
        }
        drop(recovery);
        drop(proxy);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
}
