use anyhow::Result;
use beale_contracts::{agent_state::LoopState, inference::MessageFormat, runner::*};
use beale_sessions::runner::{Action, Backend, Profile, Proxy};
use futures_util::future::BoxFuture;
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

struct Answer {
    safeguards: usize,
    attempts: std::sync::atomic::AtomicUsize,
}
impl Backend for Answer {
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
            let attempt = self
                .attempts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if attempt > 0 && self.safeguards > 0 {
                assert_eq!(
                    request.input.last().unwrap()["content"],
                    beale_agent_loop::answers::PROVIDER_SAFEGUARD_NOTICE
                );
            }
            if attempt < self.safeguards {
                return Ok(Response::Inference(InferenceResult::Safeguard));
            }
            Ok(Response::Inference(InferenceResult::Completed {
                continue_after_answer: None,
                text: "Example completed".into(),
                calls: vec![],
                continuation: vec![],
                reasoning_summaries: vec![],
                usage: None,
            }))
        })
    }
    fn tool<'a>(
        &'a self,
        _: &'a Assignment,
        _: &'a Profile,
        _: &'a beale_contracts::agent_state::PendingCall,
    ) -> BoxFuture<'a, Result<Action>> {
        Box::pin(async { anyhow::bail!("no test tool expected") })
    }
    fn output(&self, _: &ExecutionReport) -> Response {
        Response::Error {
            code: ErrorCode::Invalid,
            message: "no execution expected".into(),
        }
    }
}

#[tokio::test]
async fn executable_accepts_host_bootstrap_and_commits_a_shared_loop_turn() {
    launch(false, 0).await;
}
#[tokio::test]
async fn detached_launch_file_is_consumed_and_commits_a_shared_loop_turn() {
    launch(true, 0).await;
}
#[tokio::test]
async fn executable_reassesses_provider_safeguard_and_completes() {
    launch(false, 1).await;
}
#[tokio::test]
async fn executable_pauses_after_repeated_provider_safeguard() {
    launch(false, 2).await;
}
async fn launch(from_file: bool, safeguards: usize) {
    let executable = env!("CARGO_BIN_EXE_beale-guest-runner");
    let probe = tokio::process::Command::new(executable)
        .arg("--probe")
        .output()
        .await
        .unwrap();
    assert!(probe.status.success());
    let probe: beale_contracts::runner_package::RuntimeProbe =
        serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(probe.protocol, VERSION);
    assert_eq!(
        probe.runner_version,
        beale_contracts::runner_package::RUNNER_VERSION
    );
    let root = std::env::temp_dir().join(format!(
        "beale-guest-launch-example-{}",
        uuid::Uuid::new_v4()
    ));
    let db = beale_storage::HostDatabase::open(&root.join("host")).unwrap();
    let backend = Arc::new(Answer {
        safeguards,
        attempts: Default::default(),
    });
    let proxy = Proxy::new(db.clone(), backend.clone()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
    let router = proxy.router();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let (runner, bootstrap) = proxy
        .journal()
        .enroll("resource-example", &endpoint, beale_guest_runner::now())
        .unwrap();
    let launch =
        serde_json::json!({"bootstrap":bootstrap,"environment":"container"}).to_string() + "\n";
    let launch_file = root.join("bootstrap.json");
    let mut command = tokio::process::Command::new(executable);
    command.arg("--state-dir").arg(root.join("guest"));
    if from_file {
        std::fs::write(&launch_file, &launch).unwrap();
        command.arg("--launch-file").arg(&launch_file);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = tokio::io::BufReader::new(child.stdout.take().unwrap());
    let mut ready = String::new();
    tokio::time::timeout(Duration::from_secs(10), output.read_line(&mut ready))
        .await
        .unwrap()
        .unwrap();
    let ready: serde_json::Value = serde_json::from_str(&ready).unwrap();
    assert_eq!(ready["kind"], "ready");
    assert!(ready["previous_instance_id"].is_null());
    if !from_file {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(launch.as_bytes())
            .await
            .unwrap();
    }
    let assignment = Assignment {
        lease: Lease {
            assignment_id: uuid::Uuid::new_v4().to_string(),
            epoch: 1,
        },
        runner_id: runner,
        lease_expires_at_ms: beale_guest_runner::now() + 300_000,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        agent_id: "agent-example".into(),
        parent_agent_id: None,
        role: "main".into(),
        turn_number: 1,
        purpose: Purpose::Validation,
        config_revision: 1,
        inference_profile_id: "profile-example".into(),
        instructions: "Synthetic launch test".into(),
        tools: vec![],
        features: vec![],
        plugins: vec![],
        workspace_revision: "snapshot-example".into(),
        files: vec![],
        required_capabilities: vec![LOOP_CAPABILITY.into()],
        checkpoint: Checkpoint {
            schema_version: 1,
            revision: 0,
            state: LoopState::new(MessageFormat::Responses, vec![]),
        },
    };
    let profile = Profile {
        id: "profile-example".into(),
        provider: 1,
        method: 1,
        model: "model-example".into(),
        reasoning_effort: 1,
        custom_provider_id: String::new(),
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        while proxy.journal().assign(&assignment, &profile).is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let completed: bool = db
                .with_connection(|db| {
                    Ok(db.query_row(
                        "SELECT completed FROM runner_assignments WHERE id=?1",
                        [&assignment.lease.assignment_id],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            if completed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(!launch_file.exists());
    assert_eq!(
        backend.attempts.load(std::sync::atomic::Ordering::SeqCst),
        if safeguards == 0 { 1 } else { 2 }
    );
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    drop(output);
    let recovery = root.join("guest/private/recovery.sqlite");
    let bytes = std::fs::read(&recovery).unwrap();
    assert!(
        !bytes
            .windows(bootstrap.enrollment_token.len())
            .any(|value| value == bootstrap.enrollment_token.as_bytes())
    );
    assert!(
        !bytes
            .windows(endpoint.len())
            .any(|value| value == endpoint.as_bytes())
    );
    server.abort();
    let _ = server.await;
    drop(proxy);
    drop(db);
    // Axum upgrades drain after the child closes its socket.
    for _ in 0..100 {
        if std::fs::remove_dir_all(&root).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("synthetic launch fixture did not close its files");
}
