mod artifacts;
mod safety;
use super::*;
use anyhow::Result;
use beale_contracts::{
    agent_state::LoopState,
    inference::{InferenceCall, MessageFormat},
};
use beale_sessions::runner::{Action, Backend, Profile, Proxy};
use futures_util::{SinkExt, StreamExt, future::BoxFuture};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Notify, watch},
};
use tokio_tungstenite::{
    accept_hdr_async, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("beale-guest-example-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("Could not remove guest-runner test fixture: {error}");
        }
    }
}
fn assignment(runner: String) -> Assignment {
    Assignment {
        lease: Lease {
            assignment_id: uuid::Uuid::new_v4().to_string(),
            epoch: 1,
        },
        runner_id: runner,
        lease_expires_at_ms: now() + 300_000,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        agent_id: "agent-example".into(),
        parent_agent_id: None,
        role: "main".into(),
        turn_number: 1,
        purpose: Purpose::Validation,
        config_revision: 1,
        inference_profile_id: "profile-example".into(),
        instructions: "Synthetic runner test".into(),
        tools: vec![ToolBinding {
            name: beale_tools::COMMAND_TOOL_NAME.into(),
            owner: ToolOwner::Base,
            definition: json!({"name":beale_tools::COMMAND_TOOL_NAME,"type":"function","parameters":{"type":"object"}}),
            location: ToolLocation::Guest,
            review: Review::Required,
        }],
        features: vec![],
        plugins: vec![],
        workspace_revision: "snapshot-example".into(),
        files: vec![],
        required_capabilities: vec![LOOP_CAPABILITY.into(), TOOLS_CAPABILITY.into()],
        checkpoint: Checkpoint {
            schema_version: 1,
            revision: 0,
            state: LoopState::new(MessageFormat::Responses, vec![]),
        },
    }
}
fn profile() -> Profile {
    Profile {
        id: "profile-example".into(),
        provider: 1,
        method: 1,
        model: "model-example".into(),
        reasoning_effort: 1,
        custom_provider_id: String::new(),
    }
}
fn command(short: bool) -> String {
    if cfg!(windows) {
        if short {
            "Add-Content -LiteralPath count.txt -Value effect; Write-Output example".into()
        } else {
            "Add-Content -LiteralPath count.txt -Value effect; Start-Sleep -Seconds 20".into()
        }
    } else if short {
        "printf 'effect\\n' >> count.txt; printf example".into()
    } else {
        "printf 'effect\\n' >> count.txt; sleep 20".into()
    }
}

#[tokio::test]
async fn guest_verification_runs_twice_and_returns_process_facts() {
    let root = Temp::new();
    let assignment = assignment("runner-example".into());
    let (_state, receiver) = live(&assignment);
    let outcome = executor::execute(
        &GuestTask::VerificationBatch {
            command: command(true),
            timeout_seconds: 10,
        },
        &root.0,
        &root.0,
        &assignment,
        receiver,
    )
    .await;
    let ExecutionOutcome::VerificationBatch { runs } = outcome else {
        panic!("expected verifier process facts");
    };
    assert_eq!(runs.len(), 2);
    assert!(
        runs.iter()
            .all(|run| run.termination == Termination::Exited && run.exit_code == Some(0))
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("count.txt"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

struct Fake {
    inspection: AtomicBool,
    inspection_ready: tokio::sync::Notify,
    inspection_broker: Arc<beale_sessions::runner::InspectionBroker>,
    infer: AtomicUsize,
    compact: AtomicBool,
    large_output: AtomicBool,
    tools: AtomicUsize,
    script: String,
}
impl Fake {
    fn new(short: bool) -> Self {
        Self {
            inspection: AtomicBool::new(false),
            inspection_ready: tokio::sync::Notify::new(),
            inspection_broker: Arc::new(beale_sessions::runner::InspectionBroker::default()),
            infer: AtomicUsize::new(0),
            compact: AtomicBool::new(false),
            large_output: AtomicBool::new(false),
            tools: AtomicUsize::new(0),
            script: command(short),
        }
    }
}
impl Backend for Fake {
    fn review_inspections(&self) -> Option<Arc<beale_sessions::runner::InspectionBroker>> {
        Some(self.inspection_broker.clone())
    }
    fn execution_scope(&self, _: &Assignment) -> anyhow::Result<String> {
        Ok("synthetic-policy".into())
    }

    fn infer<'a>(
        &'a self,
        _: &'a Assignment,
        _: &'a Profile,
        request: &'a Infer,
    ) -> BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            let index = self.infer.fetch_add(1, Ordering::SeqCst);
            let first = index == 0;
            if !first && self.large_output.load(Ordering::SeqCst) {
                for item in request
                    .input
                    .iter()
                    .filter(|item| item["type"] == "function_call_output")
                {
                    assert!(
                        item["output"].as_str().unwrap().len()
                            <= beale_contracts::inference::MAX_MODEL_TOOL_OUTPUT_BYTES
                    );
                }
            }
            if self.compact.load(Ordering::SeqCst) && index == 1 {
                return Ok(Response::Inference(InferenceResult::Compacted {
                    input: vec![json!({"type":"compaction","encrypted_content":"opaque-example"})],
                    usage: None,
                }));
            }
            if self.compact.load(Ordering::SeqCst) && index == 2 {
                assert_eq!(request.input[0]["type"], "compaction");
                assert_eq!(request.context_usage, None);
            }
            Ok(Response::Inference(InferenceResult::Completed {
                continue_after_answer: None,
                text: if first {
                    String::new()
                } else {
                    "Example complete".into()
                },
                calls: if first {
                    vec![InferenceCall {
                        id: "call-example".into(),
                        name: beale_tools::COMMAND_TOOL_NAME.into(),
                        arguments: json!({"command":self.script}).to_string(),
                    }]
                } else {
                    vec![]
                },
                continuation: vec![],
                reasoning_summaries: vec![],
                usage: None,
            }))
        })
    }
    fn tool<'a>(
        &'a self,
        assignment: &'a Assignment,
        _: &'a Profile,
        call: &'a beale_contracts::agent_state::PendingCall,
    ) -> BoxFuture<'a, Result<Action>> {
        Box::pin(async move {
            self.tools.fetch_add(1, Ordering::SeqCst);
            if self.inspection.load(Ordering::SeqCst) {
                self.inspection_ready.notified().await;
                let source = self
                    .inspection_broker
                    .inspect(assignment, &call.publish_id, "inspection-example.ps1")
                    .await?;
                assert_eq!(source, "Write-Output 'guest source only'");
                assert!(
                    self.inspection_broker
                        .inspect(assignment, &call.publish_id, "../private/recovery.sqlite")
                        .await
                        .is_err()
                );
                return Ok(Action::Reply(Response::ToolResult(ToolResult {
                    model_output: "Denied after inspecting the actual guest source.".into(),
                    is_error: true,
                    review_unavailable: false,
                    committed_operations: vec![],
                })));
            }
            Ok(Action::Execute(GuestTask::Tool {
                call: call.call.clone(),
            }))
        })
    }
    fn output(&self, report: &ExecutionReport) -> Response {
        if matches!(report.outcome, ExecutionOutcome::Indeterminate) {
            return Response::Error {
                code: ErrorCode::Indeterminate,
                message: "unknown".into(),
            };
        }
        Response::ToolResult(ToolResult {
            model_output: if self.large_output.load(Ordering::SeqCst) {
                "Host-redacted example output. ".repeat(120_000)
            } else {
                "Host-redacted example output".into()
            },
            is_error: matches!(&report.outcome,ExecutionOutcome::Process {result} if result.termination!=Termination::Exited),
            review_unavailable: false,
            committed_operations: vec![],
        })
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Loss {
    None,
    Execute,
    ExecuteStop,
    AuthorizationStop,
    Report,
    Renew,
    ArtifactChunk,
    ArtifactCommit,
    ArtifactDirective,
}
struct Gateway {
    address: String,
    task: tokio::task::JoinHandle<()>,
    connections: Arc<AtomicUsize>,
    dropped: Arc<AtomicBool>,
    disconnect: Arc<Notify>,
    release: Arc<Notify>,
}
impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}
// Tungstenite's handshake callback requires its unboxed HTTP error response.
#[allow(clippy::result_large_err)]
async fn gateway(upstream: String, loss: Loss) -> Gateway {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
    let connections = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let disconnect = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let (count, once, signal) = (connections.clone(), dropped.clone(), disconnect.clone());
    let task = tokio::spawn(async move {
        let mut children = tokio::task::JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let upstream = upstream.clone();
            let count = count.clone();
            let once = once.clone();
            let signal = signal.clone();
            let gate = gate.clone();
            children.spawn(async move {
                if matches!(loss,Loss::ExecuteStop|Loss::AuthorizationStop) && once.load(Ordering::SeqCst) {gate.notified().await;}
                // Peek at the upgrade to forward its runner-scoped token, then
                // relay frames while injecting one deterministic lost response.
                let mut bytes=[0u8;8192];
                let mut size=0;
                for _ in 0..100 {
                    size=stream.peek(&mut bytes).await.unwrap();
                    if bytes[..size].windows(4).any(|v|v==b"\r\n\r\n") {break;}
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let headers=String::from_utf8_lossy(&bytes[..size]);
                let auth=headers.lines().find_map(|line|line.split_once(':').filter(|(name,_)|name.eq_ignore_ascii_case("authorization")).map(|(_,value)|value.trim())).unwrap().to_owned();
                let mut request=upstream.into_client_request().unwrap();request.headers_mut().insert("authorization",auth.parse().unwrap());request.headers_mut().insert("sec-websocket-protocol",SUBPROTOCOL.parse().unwrap());
                let (mut host,response)=connect_async(request).await.unwrap();
                let token=response.headers()[RECONNECT_TOKEN_HEADER].clone();
                let mut guest=accept_hdr_async(stream,move |_:&tokio_tungstenite::tungstenite::handshake::server::Request,mut response:tokio_tungstenite::tungstenite::handshake::server::Response|{
                    response.headers_mut().insert(RECONNECT_TOKEN_HEADER,token);response.headers_mut().insert("sec-websocket-protocol",SUBPROTOCOL.parse().unwrap());Ok(response)
                }).await.unwrap();
                count.fetch_add(1,Ordering::SeqCst);
                let mut reports=std::collections::HashSet::new();
                let mut authorizations=std::collections::HashSet::new();
                loop {
                    tokio::select! {
                        input=guest.next()=> {
                            let Some(Ok(message))=input else {break;};
                            if let Message::Text(text)=&message && let Ok(frame)=decode_request(text.as_bytes()) && matches!(frame.body,Request::ExecutionReport(_)) {reports.insert(frame.message_id);}
                            if let Message::Text(text)=&message && let Ok(frame)=decode_request(text.as_bytes()) && matches!(frame.body,Request::AuthorizeExecution(_)) {authorizations.insert(frame.message_id);}
                            if host.send(message).await.is_err(){break;}
                        }
                        input=host.next()=> {
                            let Some(Ok(mut message))=input else {break;};
                            if let Message::Text(text)=&message && let Ok(mut frame)=decode::<Response>(text.as_bytes()) {
                                let lose=(loss==Loss::AuthorizationStop && authorizations.contains(&frame.message_id)) || (loss==Loss::ArtifactChunk && matches!(frame.body,Response::ArtifactTransferReply(beale_contracts::swarm::artifacts::Reply::Status{received}) if received>0)) || (loss==Loss::ArtifactCommit && matches!(frame.body,Response::ToolResult(_))) || (loss==Loss::ArtifactDirective && matches!(frame.body,Response::ArtifactTransfer(_))) || (matches!(loss,Loss::Execute|Loss::ExecuteStop) && matches!(frame.body,Response::Execute(_))) || (loss==Loss::Report && reports.contains(&frame.message_id));
                                if lose && !once.swap(true,Ordering::SeqCst) {break;}
                                if loss==Loss::Renew && let Response::Welcome {credential_expires_at_ms,..}=&mut frame.body && !once.swap(true,Ordering::SeqCst) {
                                    *credential_expires_at_ms=now()+50_000;message=Message::Text(serde_json::to_string(&frame).unwrap().into());
                                }
                            }
                            if guest.send(message).await.is_err(){break;}
                        }
                        _=signal.notified()=>{break;}
                    }
                }
                let _=guest.close(None).await;let _=host.close(None).await;
            });
        }
    });
    Gateway {
        address,
        task,
        connections,
        dropped,
        disconnect,
        release,
    }
}
struct Hosted {
    root: Temp,
    proxy: Proxy,
    backend: Arc<Fake>,
    server: tokio::task::JoinHandle<()>,
    gateway: Gateway,
    bootstrap: Bootstrap,
    runner: String,
}
impl Drop for Hosted {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Hosted {
    async fn new(loss: Loss, short: bool) -> Self {
        let root = Temp::new();
        let backend = Arc::new(Fake::new(short));
        let proxy = Proxy::new(
            beale_storage::HostDatabase::open(&root.0.join("host")).unwrap(),
            backend.clone(),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
        let router = proxy.router();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let gateway = gateway(upstream, loss).await;
        let (runner, bootstrap) = proxy
            .journal()
            .enroll("resource-example", &gateway.address, now())
            .unwrap();
        Self {
            root,
            proxy,
            backend,
            server,
            gateway,
            bootstrap,
            runner,
        }
    }
    async fn start(
        &self,
        journal: &journal::Journal,
        bootstrap: Bootstrap,
    ) -> (
        transport::Client,
        tokio::task::JoinHandle<Result<()>>,
        Assignment,
        tokio::task::JoinHandle<Result<()>>,
    ) {
        self.start_environment(journal, bootstrap, Environment::Container)
            .await
    }
    async fn start_environment(
        &self,
        journal: &journal::Journal,
        bootstrap: Bootstrap,
        environment: Environment,
    ) -> (
        transport::Client,
        tokio::task::JoinHandle<Result<()>>,
        Assignment,
        tokio::task::JoinHandle<Result<()>>,
    ) {
        let (client, mut events, connection) = transport::start(
            bootstrap,
            hello(journal.instance().into(), environment).unwrap(),
            journal.clone(),
        );
        let mut state = client.state.clone();
        tokio::time::timeout(Duration::from_secs(15), async {
            while !state.borrow().connected {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        let assignment = assignment(self.runner.clone());
        self.proxy
            .journal()
            .assign(&assignment, &profile())
            .unwrap();
        let received = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap()
            .unwrap();
        let job = tokio::spawn(engine::run(client.clone(), journal.clone(), received));
        // Reconnects do not announce a different epoch in these tests.
        drop(events);
        (client, connection, assignment, job)
    }
}
async fn wait_marker(path: &std::path::Path) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}
fn task(script: String) -> GuestTask {
    GuestTask::Tool {
        call: InferenceCall {
            id: "call-example".into(),
            name: beale_tools::COMMAND_TOOL_NAME.into(),
            arguments: json!({"command":script}).to_string(),
        },
    }
}
fn live(
    a: &Assignment,
) -> (
    watch::Sender<transport::LiveState>,
    watch::Receiver<transport::LiveState>,
) {
    watch::channel(transport::LiveState {
        connected: true,
        connection_generation: 1,
        confirmed: std::collections::BTreeSet::from([a.lease.assignment_id.clone()]),
        assignments: std::collections::BTreeMap::from([(a.lease.assignment_id.clone(), a.clone())]),
        controls: Default::default(),
    })
}

#[tokio::test]
async fn shell_tool_uses_only_advertised_interpreters() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let mut assignment = assignment("runner-example".into());
    let shell = if cfg!(windows) { "cmd" } else { "sh" };
    assignment.tools = vec![ToolBinding {
        name: "shell".into(),
        owner: ToolOwner::Base,
        location: ToolLocation::Guest,
        review: Review::Required,
        definition: beale_tools::shell_tool_definition(&[shell]),
    }];
    assignment
        .required_capabilities
        .push(SHELL_CAPABILITY.into());
    let workspace = files::workspace(&journal, &assignment).unwrap();
    let (_sender, receiver) = live(&assignment);
    let call = |selected: &str| {
        GuestTask::Tool { call: InferenceCall {
        id: "call-example".into(), name: "shell".into(),
        arguments: json!({"shell":selected,"command":if cfg!(windows) {"echo shell-ok"} else {"printf shell-ok"}}).to_string(),
    }}
    };
    let result = executor::execute(
        &call(shell),
        &workspace,
        journal.root(),
        &assignment,
        receiver.clone(),
    )
    .await;
    assert!(
        matches!(&result, ExecutionOutcome::Process { result } if result.exit_code == Some(0) && result.stdout.contains("shell-ok")),
        "{result:?}"
    );
    let wrong = if cfg!(windows) { "powershell" } else { "bash" };
    let result = executor::execute(
        &call(wrong),
        &workspace,
        journal.root(),
        &assignment,
        receiver,
    )
    .await;
    assert!(matches!(
        result,
        ExecutionOutcome::Completed { is_error: true, .. }
    ));
}

#[tokio::test]
async fn lost_execution_instruction_and_result_acknowledgement_do_not_repeat_processes() {
    for loss in [Loss::Execute, Loss::Report, Loss::Renew] {
        let host = Hosted::new(loss, true).await;
        let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
        let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
        tokio::time::timeout(Duration::from_secs(25), job)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let workspace = files::workspace(&journal, &a).unwrap();
        assert_eq!(
            std::fs::read_to_string(workspace.join("count.txt"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
        assert!(host.gateway.connections.load(Ordering::SeqCst) >= 2);
        assert!(host.gateway.dropped.load(Ordering::SeqCst));
        connection.abort();
        let _ = connection.await;
        drop(client);
        drop(journal);
    }
}

#[tokio::test]
async fn review_inspection_reads_vm_and_container_source_without_executing_the_pending_command() {
    for environment in [Environment::VirtualMachine, Environment::Container] {
        let host = Hosted::new(Loss::None, true).await;
        host.backend.inspection.store(true, Ordering::SeqCst);
        std::fs::write(
            host.root.0.join("host/inspection-example.ps1"),
            "host source must not be inspected",
        )
        .unwrap();
        let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
        let (client, connection, a, job) = host
            .start_environment(&journal, host.bootstrap.clone(), environment)
            .await;
        let workspace = files::workspace(&journal, &a).unwrap();
        std::fs::write(
            workspace.join("inspection-example.ps1"),
            "Write-Output 'guest source only'",
        )
        .unwrap();
        host.backend.inspection_ready.notify_one();
        tokio::time::timeout(Duration::from_secs(25), job)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
        assert!(!workspace.join("count.txt").exists());
        assert_eq!(
            std::fs::read_to_string(workspace.join("inspection-example.ps1")).unwrap(),
            "Write-Output 'guest source only'"
        );
        connection.abort();
        let _ = connection.await;
        drop(client);
        drop(journal);
    }
}

#[tokio::test]
async fn backend_compaction_checkpoints_in_guest_without_repeating_execution() {
    let host = Hosted::new(Loss::None, true).await;
    host.backend.compact.store(true, Ordering::SeqCst);
    host.backend.large_output.store(true, Ordering::SeqCst);
    let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
    let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
    tokio::time::timeout(Duration::from_secs(25), job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let observed = host
        .proxy
        .journal()
        .observation(&a.lease.assignment_id, now())
        .unwrap()
        .unwrap();
    assert!(observed.completed);
    assert_eq!(observed.assignment.checkpoint.state.executed_calls, 1);
    assert_eq!(observed.assignment.checkpoint.state.completed.len(), 1);
    let preview = &observed
        .assignment
        .checkpoint
        .state
        .completed
        .values()
        .next()
        .unwrap()
        .output;
    let full = "Host-redacted example output. ".repeat(120_000);
    let encoded_path = preview
        .split("Full output: ")
        .nth(1)
        .unwrap()
        .split(". Read it with read")
        .next()
        .unwrap();
    let retained: PathBuf = serde_json::from_str(encoded_path).unwrap();
    let retained_output = std::fs::read_to_string(&retained).unwrap();
    // Canonical evidence provenance may precede the redacted output.
    assert!(retained_output.ends_with(&full));
    assert!(beale_tools::is_model_preview(&retained_output, preview));
    std::fs::remove_file(retained).unwrap();
    assert_eq!(
        observed.assignment.checkpoint.state.input[0]["type"],
        "compaction"
    );
    assert_eq!(host.backend.infer.load(Ordering::SeqCst), 3);
    assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
    let workspace = files::workspace(&journal, &a).unwrap();
    assert_eq!(
        std::fs::read_to_string(workspace.join("count.txt"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    connection.abort();
    let _ = connection.await;
    drop(client);
    drop(journal);
}

#[tokio::test]
async fn disconnected_before_dispatch_does_not_start_a_process() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let a = assignment("runner-example".into());
    let workspace = files::workspace(&journal, &a).unwrap();
    let (state, receiver) = live(&a);
    state.send_modify(|s| s.connected = false);
    let result = executor::execute(
        &task(command(true)),
        &workspace,
        journal.root(),
        &a,
        receiver,
    )
    .await;
    assert!(matches!(result, ExecutionOutcome::Interrupted { .. }));
    assert!(!workspace.join("count.txt").exists());
}

#[tokio::test]
async fn reconnect_observes_stop_before_dispatching_an_offline_instruction() {
    let host = Hosted::new(Loss::ExecuteStop, true).await;
    let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
    let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !host.gateway.dropped.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    host.proxy
        .journal()
        .control(&a.lease, Control::Stop)
        .unwrap();
    host.gateway.release.notify_one();
    tokio::time::timeout(Duration::from_secs(15), job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        !files::workspace(&journal, &a)
            .unwrap()
            .join("count.txt")
            .exists()
    );
    assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
    connection.abort();
    let _ = connection.await;
    drop(client);
    drop(journal);
}

#[tokio::test]
async fn disconnect_interrupts_a_running_process_and_persists_its_result() {
    let host = Hosted::new(Loss::None, false).await;
    let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
    let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
    let marker = files::workspace(&journal, &a).unwrap().join("count.txt");
    wait_marker(&marker).await;
    host.gateway.disconnect.notify_one();
    tokio::time::timeout(Duration::from_secs(15), job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read_to_string(&marker).unwrap().lines().count(), 1);
    assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
    let db = rusqlite::Connection::open(journal.root().join("recovery.sqlite")).unwrap();
    let result: String = db
        .query_row("SELECT outcome FROM executions", [], |r| r.get(0))
        .unwrap();
    assert!(
        matches!(serde_json::from_str::<ExecutionOutcome>(&result).unwrap(),ExecutionOutcome::Process {result} if result.termination==Termination::Cancelled)
    );
    drop(db);
    connection.abort();
    let _ = connection.await;
    drop(client);
    drop(journal);
}

#[tokio::test]
async fn lease_expiry_cancels_execution_without_renewal() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let mut a = assignment("runner-example".into());
    a.lease_expires_at_ms = now() + 400;
    let workspace = files::workspace(&journal, &a).unwrap();
    let (_state, receiver) = live(&a);
    let result = executor::execute(
        &task(command(false)),
        &workspace,
        journal.root(),
        &a,
        receiver,
    )
    .await;
    assert!(
        matches!(result,ExecutionOutcome::Process {result} if result.termination==Termination::Cancelled)
    );
}

#[tokio::test]
async fn guest_output_limit_is_bounded_and_reported_even_at_process_exit() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let a = assignment("runner-example".into());
    let workspace = files::workspace(&journal, &a).unwrap();
    let (_state, receiver) = live(&a);
    let script = if cfg!(windows) {
        "[Console]::Out.Write(('x' * 8000001))"
    } else {
        "printf '%08000001d' 0"
    };
    let result = executor::execute(
        &task(script.into()),
        &workspace,
        journal.root(),
        &a,
        receiver,
    )
    .await;
    let ExecutionOutcome::Process { result } = result else {
        panic!("process result required")
    };
    assert_eq!(result.termination, Termination::OutputLimit);
    assert!(result.stdout.len() + result.stderr.len() <= beale_tools::MAX_RESULT_BYTES);
}

#[test]
fn restart_distinguishes_prepared_known_and_uncertain_executions() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let instance = journal.instance().to_owned();
    let prepared = Execute {
        execution_id: "prepared-example".into(),
        task: task(command(true)),
    };
    journal
        .receive_execution("assignment-example", "prepared-op", &prepared)
        .unwrap();
    let uncertain = Execute {
        execution_id: "uncertain-example".into(),
        task: task(command(true)),
    };
    assert!(matches!(
        journal
            .dispatch("assignment-example", "uncertain-op", &uncertain)
            .unwrap(),
        journal::Dispatch::Start
    ));
    let known = Execute {
        execution_id: "known-example".into(),
        task: task(command(true)),
    };
    journal
        .dispatch("assignment-example", "known-op", &known)
        .unwrap();
    let result = ExecutionOutcome::Completed {
        output: "example".into(),
        is_error: false,
        exit_code: Some(0),
    };
    journal.result(&known.execution_id, &result).unwrap();
    assert!(journal::Journal::open(journal.root()).is_err());
    drop(journal);
    let restarted = journal::Journal::open(&root.0.join("private")).unwrap();
    assert_ne!(restarted.instance(), instance);
    assert_eq!(restarted.previous_instance(), Some(instance.as_str()));
    assert!(matches!(
        restarted
            .execution_for("assignment-example", "prepared-op")
            .unwrap()
            .unwrap()
            .1,
        ExecutionOutcome::Interrupted { .. }
    ));
    assert!(matches!(
        restarted
            .dispatch("assignment-example", "uncertain-op", &uncertain)
            .unwrap(),
        journal::Dispatch::Recorded(ExecutionOutcome::Indeterminate)
    ));
    assert!(
        matches!(restarted.dispatch("assignment-example","known-op",&known).unwrap(),journal::Dispatch::Recorded(value) if value==result)
    );
}

#[test]
fn replacement_process_uses_host_fenced_identity() {
    let root = Temp::new();
    let private = root.0.join("private");
    let first = journal::Journal::open(&private).unwrap();
    let previous = first.instance().to_owned();
    drop(first);
    let expected = uuid::Uuid::new_v4().to_string();
    let replacement = journal::Journal::open_with_instance(&private, Some(&expected)).unwrap();
    assert_eq!(replacement.instance(), expected);
    assert_eq!(replacement.previous_instance(), Some(previous.as_str()));
    drop(replacement);
    assert!(journal::Journal::open_with_instance(&private, Some("invalid identity!")).is_err());
}

#[tokio::test]
async fn restarted_runner_reconciles_uncertainty_without_redispatch() {
    let host = Hosted::new(Loss::None, false).await;
    let private = host.root.0.join("guest/private");
    let journal = journal::Journal::open(&private).unwrap();
    let instance = journal.instance().to_owned();
    let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
    let marker = files::workspace(&journal, &a).unwrap().join("count.txt");
    wait_marker(&marker).await;
    job.abort();
    let _ = job.await;
    connection.abort();
    let _ = connection.await;
    drop(client);
    drop(journal);
    let journal = journal::Journal::open(&private).unwrap();
    assert_ne!(journal.instance(), instance);
    let bootstrap = host
        .proxy
        .journal()
        .replace_process(
            beale_sessions::runner::ProcessReplacement {
                runner_id: &host.runner,
                resource_id: "resource-example",
                previous_instance: &instance,
                replacement_instance: journal.instance(),
                endpoint: &host.gateway.address,
            },
            now(),
        )
        .unwrap();
    let (client, mut assignments, connection) = transport::start(
        bootstrap,
        hello(journal.instance().into(), Environment::Container).unwrap(),
        journal.clone(),
    );
    let next = tokio::time::timeout(Duration::from_secs(10), assignments.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(next.lease.epoch > a.lease.epoch);
    let operation = match &next.checkpoint.state.phase {
        beale_contracts::agent_state::Phase::Tools { calls, .. } => calls[0].publish_id.clone(),
        _ => panic!("pending tool checkpoint required"),
    };
    assert!(
        tokio::time::timeout(
            Duration::from_secs(10),
            engine::run(client.clone(), journal.clone(), next.clone())
        )
        .await
        .unwrap()
        .is_err()
    );
    assert!(matches!(
        journal
            .execution_for(&a.lease.assignment_id, &operation)
            .unwrap()
            .unwrap()
            .1,
        ExecutionOutcome::Indeterminate
    ));
    assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_to_string(&marker).unwrap().lines().count(), 1);
    let resumed = client
        .call(Request::Resume(Operation {
            context: context(&next, "resume-example".into()),
            payload: Resume {
                checkpoint_revision: next.checkpoint.revision,
                outstanding_operations: vec![operation.clone()],
            },
        }))
        .await
        .unwrap();
    assert!(
        matches!(resumed,Response::Resumed {operations,..} if operations[0].status==OperationStatus::Indeterminate)
    );
    // A synthetic supervisor supplies a known outcome. The next fenced run
    // adopts the canonical result and continues without starting the task again.
    let execution = journal
        .execution_for(&a.lease.assignment_id, &operation)
        .unwrap()
        .unwrap()
        .0;
    let known = ExecutionOutcome::Interrupted {
        output: "Synthetic supervisor confirmed interruption.".into(),
    };
    let accepted = client
        .call(Request::ExecutionReport(Operation {
            context: context(&next, "supervisor-result".into()),
            payload: ExecutionReport {
                execution_id: execution,
                outcome: known.clone(),
            },
        }))
        .await
        .unwrap();
    assert!(matches!(accepted, Response::ToolResult(_)));
    host.proxy.journal().fence(&next.lease, now()).unwrap();
    let next = tokio::time::timeout(Duration::from_secs(10), assignments.recv())
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(
        Duration::from_secs(10),
        engine::run(client.clone(), journal.clone(), next),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        journal
            .execution_for(&a.lease.assignment_id, &operation)
            .unwrap()
            .unwrap()
            .1,
        known
    );
    assert_eq!(host.backend.tools.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_to_string(&marker).unwrap().lines().count(), 1);
    connection.abort();
    let _ = connection.await;
    drop(client);
    drop(journal);
}

#[tokio::test]
async fn stop_yield_and_reconfigure_control_the_guest_loop() {
    for control in [Control::Stop, Control::Yield, Control::Reconfigure] {
        let host = Hosted::new(Loss::None, false).await;
        let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
        let (client, connection, a, job) = host.start(&journal, host.bootstrap.clone()).await;
        wait_marker(&files::workspace(&journal, &a).unwrap().join("count.txt")).await;
        host.proxy.journal().control(&a.lease, control).unwrap();
        if control == Control::Reconfigure {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let db =
                        rusqlite::Connection::open(journal.root().join("recovery.sqlite")).unwrap();
                    let acknowledged: i64 = db
                        .query_row(
                            "SELECT coalesce(sum(acknowledged),0) FROM executions",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap();
                    drop(db);
                    if acknowledged == 1 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
            })
            .await
            .unwrap();
            assert!(!job.is_finished());
            assert_eq!(host.backend.infer.load(Ordering::SeqCst), 1);
            host.proxy
                .journal()
                .control(&a.lease, Control::Continue)
                .unwrap();
        }
        tokio::time::timeout(Duration::from_secs(15), job)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let response = client
            .call(Request::Resume(Operation {
                context: context(&a, "resume-control".into()),
                payload: Resume {
                    checkpoint_revision: 0,
                    outstanding_operations: vec![],
                },
            }))
            .await
            .unwrap();
        let Response::Resumed { checkpoint, .. } = response else {
            panic!("checkpoint required")
        };
        let beale_contracts::agent_state::Phase::Done { ending, .. } = checkpoint.state.phase
        else {
            panic!("done required")
        };
        assert_eq!(
            ending,
            match control {
                Control::Stop => beale_contracts::agent_state::Ending::Stopped,
                Control::Yield => beale_contracts::agent_state::Ending::Yielded,
                _ => beale_contracts::agent_state::Ending::Answer,
            }
        );
        connection.abort();
        let _ = connection.await;
        drop(client);
        drop(journal);
    }
}

#[tokio::test]
async fn cancellation_terminates_descendants_before_they_write_late_results() {
    let root = Temp::new();
    let journal = journal::Journal::open(&root.0.join("private")).unwrap();
    let a = assignment("runner-example".into());
    let workspace = files::workspace(&journal, &a).unwrap();
    let script = if cfg!(windows) {
        r#"$child = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList '-NoProfile -NonInteractive -Command "Start-Sleep -Seconds 3; Set-Content -LiteralPath child.done -Value effect"' -WorkingDirectory (Get-Location).Path -WindowStyle Hidden -PassThru; Set-Content -LiteralPath child.pid -Value $child.Id; Start-Sleep -Seconds 20"#
    } else {
        "sh -c 'sleep 3; printf effect > child.done' & printf '%s' $! > child.pid; sleep 20"
    };
    let (state, receiver) = live(&a);
    let task = task(script.into());
    let execution = executor::execute(&task, &workspace, journal.root(), &a, receiver);
    tokio::pin!(execution);
    let marker = workspace.join("child.pid");
    tokio::select! {result=&mut execution=>panic!("process ended early: {result:?}"),_=wait_marker(&marker)=>{}}
    state.send_modify(|s| s.connected = false);
    assert!(
        matches!(execution.await,ExecutionOutcome::Process {result} if result.termination==Termination::Cancelled)
    );
    tokio::time::sleep(Duration::from_millis(3300)).await;
    assert!(!workspace.join("child.done").exists());
}
