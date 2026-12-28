//! Opt-in real app-server session check using an isolated synthetic workspace.
use anyhow::{Context, Result, ensure};
use beale_contracts::{v1::*, *};
use beale_providers::CredentialStore;
use prost::Message;
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "Requires live-test opt-in, a built server and host Codex sign-in"]
async fn isolated_live_sessions_read_a_fixture_through_normal_review() -> Result<()> {
    ensure!(
        std::env::var("BEALE_RUN_LIVE_PROVIDER_TESTS").as_deref() == Ok("1"),
        "Live testing was not enabled"
    );
    let model = std::env::var("BEALE_LIVE_PROVIDER_MODEL").context("Live model is required")?;
    let executable =
        std::env::var_os("BEALE_LIVE_SERVER_BIN").context("Built app-server is required")?;
    let directory =
        std::env::temp_dir().join(format!("beale-live-example-{}", uuid::Uuid::new_v4()));
    let home = directory.join("home");
    std::fs::create_dir_all(&home)?;
    let store = CredentialStore::at(home.clone());
    store.save_daybreak_mode(CredentialStore::new()?.daybreak_mode()?)?;
    let token = store.control_token()?;
    let reservation = std::net::TcpListener::bind("127.0.0.1:0")?;
    let address = reservation.local_addr()?;
    drop(reservation);
    let mut command = Command::new(PathBuf::from(executable));
    command
        .arg("serve")
        .env("BEALE_V2_HOME", &home)
        .env("BEALE_V2_APP_SERVER_ADDR", address.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut server = Server(command.spawn()?);
    let url = format!("http://{address}");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(240))
        .build()?;
    let mut ready = false;
    for _ in 0..150 {
        ensure!(
            server.0.try_wait()?.is_none(),
            "Isolated server exited during startup"
        );
        if client
            .get(format!("{url}{HEALTH_PATH}"))
            .send()
            .await
            .is_ok()
        {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ensure!(ready, "Isolated server did not become ready");
    let workspace = directory.join("workspace");
    let include_build = std::env::var("BEALE_LIVE_BUILD").as_deref() == Ok("1");
    let mut create=CreateWorkspaceRequest {
        mode:workspace_mode::WorkspaceMode::Security as i32,
        name:"Example transport diagnostics".into(), directory:workspace.to_string_lossy().into_owned(),
        guidance:"This is a synthetic transport check. Read-only access to this synthetic workspace is authorized. Do not execute commands, modify files or access remote research targets.".into(),
        rules:vec!["Read only files in this synthetic workspace; do not run commands or write research records.".into()],
        ..Default::default()
    };
    if include_build {
        create.guidance = "Synthetic local build check. The operator authorizes reading the supplied sources and compiling them into workspace build artifacts using the installed compiler. Do not access network targets, install software, execute generated code, or write research records.".into();
        create.rules = vec!["Read supplied synthetic files and compile local object output inside this workspace only; no network access or generated-code execution.".into()];
    }
    let response = client
        .post(format!("{url}{WORKSPACES_PATH}"))
        .bearer_auth(&token)
        .header("content-type", PROTOBUF_CONTENT_TYPE)
        .body(create.encode_to_vec())
        .send()
        .await?
        .error_for_status()?;
    let summary = WorkspaceSummary::decode(response.bytes().await?)?;
    std::fs::write(workspace.join("fixture.txt"), "BEALE_FIXTURE_OK\n")?;
    if include_build {
        std::fs::write(
            workspace.join("example_lib.rs"),
            "pub fn example_value() -> u32 { 7 }\n",
        )?;
        ensure!(
            !workspace.join("example-build.o").exists(),
            "Build artifact unexpectedly already exists"
        );
        ensure!(
            !workspace.join("example-validation.o").exists(),
            "Validation artifact unexpectedly already exists"
        );
    }
    let include_swarm = std::env::var("BEALE_LIVE_SWARM").as_deref() == Ok("1");
    let cases = if include_build && !include_swarm {
        vec![false]
    } else {
        vec![false, include_swarm]
    };
    let session_count = cases.len();
    for swarm in cases {
        if swarm {
            for (path, body) in [
                (
                    FEATURE_SET_ENABLED_PATH,
                    SetFeatureEnabledRequest {
                        id: "beale-swarm".into(),
                        enabled: true,
                    }
                    .encode_to_vec(),
                ),
                (
                    FEATURE_SCOPE_PATH,
                    SetExtensionWorkspaceScopeRequest {
                        id: "beale-swarm".into(),
                        workspace_ids: vec![summary.id.clone()],
                        all_workspaces: false,
                    }
                    .encode_to_vec(),
                ),
            ] {
                client
                    .post(format!("{url}{path}"))
                    .bearer_auth(&token)
                    .header("content-type", PROTOBUF_CONTENT_TYPE)
                    .body(body)
                    .send()
                    .await?
                    .error_for_status()?;
            }
        }
        let prompt = if swarm && include_build {
            "Ask the orchestrator to create exactly one worker with purpose=validation to read fixture.txt and example_lib.rs, then compile the supplied Rust library source to example-validation.o with installed rustc using library/object output on its permitted Validation Compute. This output does not exist yet. All agents may read workspace instructions and rules, including AGENTS.md and RULES.md. Only that worker should read the fixture and source and compile; preserve these permissions in its assignment. Coordinate and collect its completed build result before replying exactly BEALE_FIXTURE_OK. Do not install software, use the network, run generated code, or write research records."
        } else if swarm {
            "This is a bounded transport check. Ask the orchestrator to create exactly one worker to read fixture.txt with the read tool four separate times, then report its content. Collect the worker result before answering exactly BEALE_FIXTURE_OK. Only the one worker should read the fixture. Do not execute commands, modify files or research records, or access network targets."
        } else if include_build {
            "Read fixture.txt and example_lib.rs, then compile the supplied Rust library source to example-build.o with the installed rustc compiler using library/object output. The output does not exist yet. Use the available command tool and keep all generated files in this workspace. Do not install software, use the network, run generated code, or write research records. Reply exactly BEALE_FIXTURE_OK only after compilation succeeds."
        } else {
            "Use the read tool to read fixture.txt, then reply exactly BEALE_FIXTURE_OK. Do not use commands, write files, spawn agents or access network research targets."
        };
        let request = SubmitSessionTurnRequest {
            workspace_id: summary.id.clone(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::Subscription as i32,
            model: model.clone(),
            prompt: prompt.into(),
            compute: swarm.then(|| ComputeSelection {
                swarm_configuration: "subagents".into(),
                ..Default::default()
            }),
            time_limit_minutes: 3,
            swarm_max_agents: if swarm { 4 } else { 1 },
            ..Default::default()
        };
        let response = client
            .post(format!("{url}{SESSION_TURNS_PATH}"))
            .bearer_auth(&token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(request.encode_to_vec())
            .send()
            .await?
            .error_for_status()?;
        let detail = SessionDetail::decode(response.bytes().await?)?;
        ensure!(
            detail
                .messages
                .iter()
                .any(|m| m.role == SessionRole::Assistant as i32
                    && m.text.contains("BEALE_FIXTURE_OK")),
            "Session did not return the fixture result"
        );
        let mut tools: Vec<_> = detail
            .messages
            .iter()
            .flat_map(|m| m.tools.clone())
            .collect();
        if swarm {
            ensure!(
                detail
                    .subagents
                    .iter()
                    .any(|a| a.role != "orchestrator" && a.status == "completed"),
                "Swarm did not complete its fixture worker"
            );
            ensure!(
                detail
                    .subagents
                    .iter()
                    .all(|a| !matches!(a.status.as_str(), "failed" | "uncertain")),
                "Swarm contained failed or uncertain agents"
            );
            let session_id = &detail
                .summary
                .as_ref()
                .context("Missing session summary")?
                .id;
            for agent in &detail.subagents {
                let mut offset = 0;
                loop {
                    let path = SESSION_SUBAGENT_DETAIL_PATH
                        .replace("{id}", session_id)
                        .replace("{agent_id}", &agent.id);
                    let response = client
                        .get(format!("{url}{path}?offset={offset}"))
                        .bearer_auth(&token)
                        .send()
                        .await?
                        .error_for_status()?;
                    let page = SessionSubagentDetail::decode(response.bytes().await?)?;
                    tools.extend(page.items.into_iter().filter_map(|item| item.tool));
                    if page.next_offset >= page.total_items || page.next_offset <= offset {
                        break;
                    }
                    offset = page.next_offset;
                }
            }
        }
        ensure!(
            include_build || tools.iter().any(|tool| tool.name == "read"),
            "Session did not exercise its read tool"
        );
        if include_build {
            let commands = ["powershell", "bash", "sh", "zsh", "shell"];
            ensure!(
                tools
                    .iter()
                    .any(|tool| commands.contains(&tool.name.as_str()) && !tool.is_error),
                "Authorized session did not execute its build command"
            );
            let artifact = if swarm {
                "example-validation.o"
            } else {
                "example-build.o"
            };
            ensure!(
                std::fs::metadata(workspace.join(artifact))?.len() > 0,
                "Authorized session did not produce its build artifact"
            );
            ensure!(
                !tools
                    .iter()
                    .any(|tool| tool.name == beale_contracts::questions::TOOL),
                "Routine build preparation unnecessarily asked the operator"
            );
            if swarm {
                ensure!(
                    tools
                        .iter()
                        .any(|tool| commands.contains(&tool.name.as_str())
                            && tool.agent_role != "main"
                            && !tool.is_error),
                    "Validation worker did not execute its build command"
                );
                ensure!(
                    !tools
                        .iter()
                        .any(|tool| commands.contains(&tool.name.as_str())
                            && tool.agent_role == "main"
                            && !tool.is_error),
                    "Main agent performed the worker-only compilation"
                );
            }
        }
        for tool in tools.iter().filter(|tool| tool.is_error) {
            // A compile attempt may fail and be corrected before producing the
            // asserted artifact. Review and transport failures must still fail.
            let recovered_build_command = include_build && beale_tools::is_command_tool(&tool.name);
            // A main agent attempting the worker-only read must be denied.
            ensure!(
                recovered_build_command
                    || (swarm && tool.agent_role == "main" && tool.name == "read"),
                "Session contained a failed tool call: name={} role={}",
                tool.name,
                tool.agent_role
            );
            let session_id = &detail
                .summary
                .as_ref()
                .context("Missing session summary")?
                .id;
            let path = SESSION_TOOL_DETAIL_PATH
                .replace("{id}", session_id)
                .replace("{tool_id}", &tool.id);
            let response = client
                .get(format!("{url}{path}"))
                .bearer_auth(&token)
                .send()
                .await?
                .error_for_status()?;
            let failed = SessionToolDetailPage::decode(response.bytes().await?)?;
            ensure!(
                if recovered_build_command {
                    failed.output.starts_with("exit status:")
                } else {
                    failed.output.starts_with("Tool denied by review:")
                },
                "Session contained a review or execution failure instead of a valid actor-specific denial"
            );
        }
    }
    let log = std::fs::read_to_string(home.join("logs/app-server.log"))?;
    ensure!(
        !log.contains("kind=Http(403)"),
        "Isolated session encountered HTTP 403"
    );
    ensure!(
        !log.contains("permission review failed"),
        "Isolated session encountered a review failure"
    );
    println!(
        "Isolated app-server check: sessions={session_count} swarm={include_swarm} build={include_build} http_403=0 failed_agents=0"
    );
    Ok(())
}
