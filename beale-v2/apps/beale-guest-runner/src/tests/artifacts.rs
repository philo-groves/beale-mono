use super::*;
use beale_contracts::{
    agent_state::PendingCall,
    swarm::{self, artifacts::*},
};
use beale_storage::HostDatabase;
struct ArtifactBackend {
    db: HostDatabase,
    workspace: PathBuf,
    steps: AtomicUsize,
}
impl Backend for ArtifactBackend {
    fn execution_scope(&self, _: &Assignment) -> anyhow::Result<String> {
        Ok("synthetic-policy".into())
    }

    fn infer<'a>(
        &'a self,
        a: &'a Assignment,
        _: &'a Profile,
        _: &'a Infer,
    ) -> BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            let step = self.steps.fetch_add(1, Ordering::SeqCst);
            let calls=match step {
                0=>vec![InferenceCall{id:"publish-call".into(),name:PUBLISH.into(),arguments:json!({"path":"output","name":"Example output","description":"Synthetic directory"}).to_string()}],
                1=>{
                    let list=beale_swarm::artifacts::Store::open(self.db.clone())?.list(&a.workspace_id,Query{cursor:String::new()})?;
                    vec![InferenceCall{id:"fetch-call".into(),name:FETCH.into(),arguments:json!({"source":"artifact","reference":list["artifacts"][0]["id"],"destination":"shared"}).to_string()}]
                }
                _=>vec![],
            };
            Ok(Response::Inference(InferenceResult::Completed {
                continue_after_answer: None,
                text: if calls.is_empty() {
                    "Example complete".into()
                } else {
                    String::new()
                },
                calls,
                continuation: vec![],
                reasoning_summaries: vec![],
                usage: None,
            }))
        })
    }
    fn tool<'a>(
        &'a self,
        a: &'a Assignment,
        _: &'a Profile,
        pending: &'a PendingCall,
    ) -> BoxFuture<'a, Result<Action>> {
        Box::pin(async move {
            let store = beale_swarm::artifacts::Store::open(self.db.clone())?;
            let actor = store.provenance(a, &pending.publish_id)?;
            let response = match store.start(
                actor,
                &pending.call.name,
                serde_json::from_str(&pending.call.arguments)?,
                &self.workspace,
                now(),
            )? {
                beale_swarm::artifacts::Started::Transfer(t) => Response::ArtifactTransfer(t),
                beale_swarm::artifacts::Started::Result(value) => {
                    Response::ToolResult(ToolResult {
                        model_output: value.to_string(),
                        is_error: false,
                        review_unavailable: false,
                        committed_operations: vec![pending.publish_id.clone()],
                    })
                }
            };
            Ok(Action::Reply(response))
        })
    }
    fn output(&self, _: &ExecutionReport) -> Response {
        unreachable!()
    }
}
struct ArtifactHost {
    root: Temp,
    db: HostDatabase,
    proxy: Proxy,
    server: tokio::task::JoinHandle<()>,
    gateway: Gateway,
    bootstrap: Bootstrap,
    runner: String,
}
impl Drop for ArtifactHost {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl ArtifactHost {
    async fn new(loss: Loss) -> Self {
        let root = Temp::new();
        let db = HostDatabase::open(&root.0.join("host")).unwrap();
        beale_swarm::migrate(&db).unwrap();
        db.set_feature_enabled(beale_swarm::FEATURE_ID, true)
            .unwrap();
        let proxy = Proxy::new(
            db.clone(),
            Arc::new(ArtifactBackend {
                db: db.clone(),
                workspace: root.0.clone(),
                steps: AtomicUsize::new(0),
            }),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let router = proxy.router();
        let upstream = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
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
            db,
            proxy,
            server,
            gateway,
            bootstrap,
            runner,
        }
    }
    async fn connect(
        &self,
        journal: &journal::Journal,
    ) -> (
        transport::Client,
        tokio::task::JoinHandle<Result<()>>,
        tokio::sync::mpsc::Receiver<Assignment>,
    ) {
        let (client, events, connection) = transport::start(
            self.bootstrap.clone(),
            hello(journal.instance().into(), Environment::Container).unwrap(),
            journal.clone(),
        );
        let mut live = client.state.clone();
        tokio::time::timeout(Duration::from_secs(15), async {
            while !live.borrow().connected {
                live.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        (client, connection, events)
    }
    async fn assign(&self, events: &mut tokio::sync::mpsc::Receiver<Assignment>) -> Assignment {
        let mut a = assignment(self.runner.clone());
        a.required_capabilities.push(CAPABILITY.into());
        a.features.push(FeatureBinding {
            id: beale_swarm::FEATURE_ID.into(),
            guidance: beale_swarm::GUIDANCE.into(),
            subagents: true,
        });
        a.tools = beale_swarm::artifacts::definitions()
            .into_iter()
            .map(|definition| {
                let name = definition["name"].as_str().unwrap().to_owned();
                ToolBinding {
                    location: if transfer_tool(&name) {
                        ToolLocation::AppServerWithGuestExecution
                    } else {
                        ToolLocation::AppServer
                    },
                    name,
                    owner: ToolOwner::Feature(beale_swarm::FEATURE_ID.into()),
                    definition,
                    review: Review::Exempt,
                }
            })
            .collect();
        beale_swarm::Store::open(self.db.clone(), Default::default())
            .unwrap()
            .start(
                swarm::Run {
                    schema_version: swarm::SCHEMA_VERSION,
                    id: "run-example".into(),
                    workspace_id: a.workspace_id.clone(),
                    session_id: a.session_id.clone(),
                    flow: swarm::FlowId::lineage(),
                    revision: 0,
                    root_agent_id: a.agent_id.clone(),
                    agents: vec![swarm::Agent {
                        id: a.agent_id.clone(),
                        assignment_id: a.lease.assignment_id.clone(),
                        parent_id: None,
                        role: "example".into(),
                        task: "Synthetic artifact test".into(),
                        purpose: a.purpose,
                        allow_subdelegation: true,
                        status: swarm::AgentStatus::Queued,
                        cancel_requested: false,
                        outcome: None,
                    }],
                },
                &json!({}),
            )
            .unwrap();
        self.proxy.journal().assign(&a, &profile()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}
#[tokio::test]
async fn artifact_guest_loop_streams_large_directory_and_recovers_lost_chunk_and_receipts() {
    for loss in [
        Loss::ArtifactChunk,
        Loss::ArtifactCommit,
        Loss::ArtifactDirective,
    ] {
        let host = ArtifactHost::new(loss).await;
        let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
        let (client, connection, mut events) = host.connect(&journal).await;
        let a = host.assign(&mut events).await;
        let workspace = files::workspace(&journal, &a).unwrap();
        std::fs::create_dir(workspace.join("output")).unwrap();
        std::fs::create_dir(workspace.join("output/empty")).unwrap();
        let bytes = vec![
            0x41;
            if loss == Loss::ArtifactChunk {
                34 * CHUNK_BYTES
            } else {
                2 * CHUNK_BYTES + 7
            }
        ];
        std::fs::write(workspace.join("output/example.bin"), &bytes).unwrap();
        drop(bytes);
        tokio::time::timeout(
            Duration::from_secs(90),
            engine::run(client.clone(), journal.clone(), a.clone()),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(host.gateway.dropped.load(Ordering::SeqCst));
        assert!(host.gateway.connections.load(Ordering::SeqCst) >= 2);
        assert_eq!(
            beale_artifact_io::digest(&workspace.join("output/example.bin")).unwrap(),
            beale_artifact_io::digest(&workspace.join("shared/example.bin")).unwrap()
        );
        assert!(workspace.join("shared/empty").is_dir());
        let catalog = beale_swarm::artifacts::Store::open(host.db.clone())
            .unwrap()
            .list(
                &a.workspace_id,
                Query {
                    cursor: String::new(),
                },
            )
            .unwrap();
        assert_eq!(catalog["artifacts"].as_array().unwrap().len(), 1);
        let checkpoint = host
            .proxy
            .journal()
            .observation(&a.lease.assignment_id, now())
            .unwrap()
            .unwrap();
        assert!(checkpoint.completed);
        let wire = serde_json::to_string(&checkpoint.assignment.checkpoint).unwrap();
        assert!(wire.contains("artifact:"));
        assert!(!wire.contains(&"A".repeat(256)));
        connection.abort();
    }
}
#[tokio::test]
async fn artifact_runner_restart_resumes_partial_upload_and_expired_lease_cannot_publish() {
    let host = ArtifactHost::new(Loss::None).await;
    let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
    let (client, connection, mut events) = host.connect(&journal).await;
    let a = host.assign(&mut events).await;
    let workspace = files::workspace(&journal, &a).unwrap();
    std::fs::write(workspace.join("output"), b"example").unwrap();
    let pending = PendingCall {
        review_id: "review-example".into(),
        call: InferenceCall {
            id: "example-call".into(),
            name: PUBLISH.into(),
            arguments: json!({"path":"output","name":"Example","description":""}).to_string(),
        },
        publish_id: "example-publication".into(),
    };
    let request = Request::CallTool(Operation {
        context: context(&a, pending.publish_id.clone()),
        payload: pending.clone(),
    });
    let Response::ArtifactTransfer(transfer) = client.call(request.clone()).await.unwrap() else {
        panic!()
    };
    let root = journal.root().join("artifact-transfers");
    beale_artifact_io::directory(&root).unwrap();
    let spool = root.join(&transfer.id);
    let entries = beale_artifact_io::capture(&workspace.join("output"), &spool).unwrap();
    for command in [
        Command::Entry {
            index: 0,
            entry: entries[0].clone(),
        },
        Command::Seal { count: 1 },
        Command::Write {
            index: 0,
            offset: 0,
            bytes: b"exam".to_vec(),
        },
    ] {
        let response = client
            .call(Request::SwarmArtifact(Operation {
                context: context(&a, uuid::Uuid::new_v4().to_string()),
                payload: Rpc {
                    transfer_id: transfer.id.clone(),
                    command,
                },
            }))
            .await
            .unwrap();
        assert!(matches!(response, Response::ArtifactTransferReply(_)));
    }
    // A restarted process opens the same durable recovery cache; no execution
    // record is synthesized and no process uncertainty is cleared by a transfer.
    connection.abort();
    let _ = connection.await;
    drop(client);
    let instance = journal.instance().to_owned();
    drop(journal);
    let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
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
    let (client, mut events, connection) = transport::start(
        bootstrap,
        hello(journal.instance().into(), Environment::Container).unwrap(),
        journal.clone(),
    );
    let a = tokio::time::timeout(Duration::from_secs(15), events.recv())
        .await
        .unwrap()
        .unwrap();
    let mut request = request;
    if let Request::CallTool(op) = &mut request {
        op.context.lease = a.lease.clone();
    }
    let response = tokio::time::timeout(
        Duration::from_secs(20),
        crate::artifacts::run(&client, &journal, &a, &workspace, &transfer),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(response, Response::ToolResult(_)));
    assert_eq!(client.call(request).await.unwrap(), response);
    host.db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    let unavailable = client
        .call(Request::SwarmArtifact(Operation {
            context: context(&a, "disabled".into()),
            payload: Rpc {
                transfer_id: transfer.id.clone(),
                command: Command::Probe,
            },
        }))
        .await
        .unwrap();
    assert!(matches!(unavailable, Response::Error { .. }));
    host.db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    host.db.with_connection(|db|{db.execute("UPDATE runner_assignments SET document=json_set(document,'$.lease_expires_at_ms',1) WHERE id=?1",[&a.lease.assignment_id])?;Ok(())}).unwrap();
    let response = client
        .call(Request::SwarmArtifact(Operation {
            context: context(&a, "expired".into()),
            payload: Rpc {
                transfer_id: transfer.id,
                command: Command::Probe,
            },
        }))
        .await
        .unwrap();
    assert!(matches!(response, Response::Error { .. }));
    connection.abort();
}

#[tokio::test]
async fn artifact_stop_and_missing_source_have_durable_failure_receipts() {
    for stop in [false, true] {
        let host = ArtifactHost::new(Loss::None).await;
        let journal = journal::Journal::open(&host.root.0.join("guest/private")).unwrap();
        let (client, connection, mut events) = host.connect(&journal).await;
        let a = host.assign(&mut events).await;
        let workspace = files::workspace(&journal, &a).unwrap();
        let pending = PendingCall {
            review_id: "review-example".into(),
            publish_id: "publication-example".into(),
            call: InferenceCall {
                id: "call-example".into(),
                name: PUBLISH.into(),
                arguments: json!({"path":"missing","name":"Example","description":""}).to_string(),
            },
        };
        let request = Request::CallTool(Operation {
            context: context(&a, pending.publish_id.clone()),
            payload: pending,
        });
        let Response::ArtifactTransfer(transfer) = client.call(request.clone()).await.unwrap()
        else {
            panic!()
        };
        if stop {
            host.proxy
                .journal()
                .control(&a.lease, Control::Stop)
                .unwrap();
            let mut live = client.state.clone();
            tokio::time::timeout(Duration::from_secs(10), async {
                while live.borrow().control(&a) != Control::Stop {
                    live.changed().await.unwrap();
                }
            })
            .await
            .unwrap();
        }
        let response = crate::artifacts::run(&client, &journal, &a, &workspace, &transfer)
            .await
            .unwrap();
        assert!(matches!(&response,Response::ToolResult(result) if result.is_error));
        assert_eq!(client.call(request).await.unwrap(), response);
        assert_eq!(
            beale_swarm::artifacts::Store::open(host.db.clone())
                .unwrap()
                .list(
                    &a.workspace_id,
                    Query {
                        cursor: String::new()
                    }
                )
                .unwrap()["artifacts"],
            json!([])
        );
        connection.abort();
    }
}
