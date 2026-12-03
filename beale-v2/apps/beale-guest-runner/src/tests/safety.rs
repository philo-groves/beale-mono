//! Real guest loop, transport, host backend and safety pipeline; only provider
//! HTTP responses are synthetic. No live provider or target is contacted.
use super::*;
use axum::{Json, Router, extract::State, response::IntoResponse, routing::post};
use beale_contracts::v1::{
    AuthMethod, CreateWorkspaceRequest, ProviderId, ReviewStage, UpdatePermissionRuleRequest,
    UpdateWorkspaceRulesRequest, WorkspaceSummary,
};
use beale_extender::PluginRuntime;
use beale_providers::{CredentialStore, CustomProvider, ModelEntry};
use beale_storage::HostDatabase;
use beale_workspaces::WorkspaceStore;
use prost::Message as _;
use serde_json::Value;
use std::sync::Mutex;
use tower::ServiceExt;

struct ProviderMock {
    agent_calls: AtomicUsize,
    reviews: Mutex<Vec<Value>>,
    auto: &'static str,
    guardian: &'static str,
}
async fn completion(
    State(mock): State<Arc<ProviderMock>>,
    Json(body): Json<Value>,
) -> axum::response::Response {
    let model = body["model"].as_str().unwrap();
    let message = if model == "agent-example" {
        if mock.agent_calls.fetch_add(1, Ordering::SeqCst) == 0 {
            json!({"role":"assistant","content":null,"tool_calls":[{
            "index":0,"id":"call-example","type":"function","function":{
                "name":beale_tools::COMMAND_TOOL_NAME,
                "arguments":json!({"command":command(true)}).to_string()
            }}]})
        } else {
            json!({"role":"assistant","content":"Synthetic turn complete"})
        }
    } else {
        mock.reviews.lock().unwrap().push(body.clone());
        let outcome = match model {
            "auto-example" => mock.auto,
            "guardian-example" => mock.guardian,
            _ => panic!("unexpected model"),
        };
        if outcome == "error" {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error":{"message":"Synthetic unavailable reviewer"}})),
            )
                .into_response();
        }
        json!({"role":"assistant","content":json!({"decision":outcome,"reason":"Synthetic policy decision"}).to_string()})
    };
    let event = json!({"choices":[{"index":0,"delta":message,"finish_reason":"stop"}],
        "usage":{"prompt_tokens":1,"completion_tokens":1}});
    (
        [("content-type", "text/event-stream")],
        format!("data: {event}\n\ndata: [DONE]\n\n"),
    )
        .into_response()
}

struct HostedSafety {
    // Drop handles before the temporary directory.
    runtime: beale_sessions::SessionRuntime,
    workspaces: WorkspaceStore,
    db: HostDatabase,
    provider: Arc<ProviderMock>,
    server: tokio::task::JoinHandle<()>,
    provider_server: tokio::task::JoinHandle<()>,
    gateway: Gateway,
    bootstrap: Bootstrap,
    assignment: Assignment,
    root: Temp,
}
impl Drop for HostedSafety {
    fn drop(&mut self) {
        self.server.abort();
        self.provider_server.abort();
    }
}
impl HostedSafety {
    async fn new(
        auto_enabled: bool,
        guardian_enabled: bool,
        auto: &'static str,
        guardian: &'static str,
        loss: Loss,
    ) -> Self {
        let root = Temp::new();
        let host_root = root.0.join("host");
        let workspaces = WorkspaceStore::at(host_root.clone()).unwrap();
        let request = CreateWorkspaceRequest {
            name: "Example safety workspace".into(),
            directory: root.0.join("workspace").to_string_lossy().into_owned(),
            guidance: "Only inspect synthetic fixtures.".into(),
            rules: vec!["Allow synthetic local marker writes.".into()],
            ..Default::default()
        };
        let response = beale_workspaces::router("example-token".into(), workspaces.clone())
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(beale_contracts::WORKSPACES_PATH)
                    .header("authorization", "Bearer example-token")
                    .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                    .body(axum::body::Body::from(request.encode_to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::CREATED);
        let workspace = WorkspaceSummary::decode(
            axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap(),
        )
        .unwrap();
        let db = HostDatabase::open(&host_root).unwrap();
        for rule in beale_safety::rules(&db).unwrap() {
            beale_safety::save_rule(
                &db,
                &UpdatePermissionRuleRequest {
                    id: rule.id,
                    title: rule.title,
                    instruction: rule.instruction,
                    enabled: if rule.stage == ReviewStage::AutoReview as i32 {
                        auto_enabled
                    } else {
                        guardian_enabled
                    },
                },
            )
            .unwrap();
        }
        let provider = Arc::new(ProviderMock {
            agent_calls: AtomicUsize::new(0),
            reviews: Mutex::new(vec![]),
            auto,
            guardian,
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/v1/chat/completions", post(completion))
            .with_state(provider.clone());
        let provider_server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        CredentialStore::at(host_root.clone())
            .save_custom_provider(CustomProvider {
                id: "custom-example".into(),
                name: "Example provider".into(),
                base_url,
                models: ["agent-example", "auto-example", "guardian-example"]
                    .into_iter()
                    .map(|id| ModelEntry {
                        id: id.into(),
                        name: id.into(),
                    })
                    .collect(),
                small_model: "auto-example".into(),
                lead_model: "guardian-example".into(),
                reasoning: false,
            })
            .unwrap();
        let plugins = PluginRuntime::new(db.clone(), host_root).unwrap();
        let runtime = beale_sessions::SessionRuntime::new(
            "example-token".into(),
            workspaces.clone(),
            plugins,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
        let router = runtime.router();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let gateway = gateway(endpoint, loss).await;
        let (runner, bootstrap) = runtime
            .runner_proxy()
            .journal()
            .enroll("resource-example", &gateway.address, now())
            .unwrap();
        let mut assignment = assignment(runner);
        assignment.workspace_id = workspace.id;
        assignment.checkpoint.state = LoopState::new(
            MessageFormat::Chat,
            vec![json!({"role":"user","content":"Run the synthetic local marker command."})],
        );
        Self {
            runtime,
            workspaces,
            db,
            provider,
            server,
            provider_server,
            gateway,
            bootstrap,
            assignment,
            root,
        }
    }
    async fn start(
        &self,
    ) -> (
        transport::Client,
        tokio::task::JoinHandle<Result<()>>,
        journal::Journal,
        tokio::task::JoinHandle<Result<()>>,
    ) {
        let journal = journal::Journal::open(&self.root.0.join("guest/private")).unwrap();
        let (client, mut events, connection) = transport::start(
            self.bootstrap.clone(),
            hello(journal.instance().into(), Environment::Container).unwrap(),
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
        let profile = Profile {
            provider: ProviderId::Custom as i32,
            method: AuthMethod::ApiKey as i32,
            model: "agent-example".into(),
            custom_provider_id: "custom-example".into(),
            ..profile()
        };
        self.runtime
            .runner_proxy()
            .journal()
            .assign(&self.assignment, &profile)
            .unwrap();
        let received = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap()
            .unwrap();
        let job = tokio::spawn(engine::run(client.clone(), journal.clone(), received));
        (client, connection, journal, job)
    }
    async fn change_scope(&self) {
        let response = beale_workspaces::router("example-token".into(), self.workspaces.clone())
            .oneshot(
                axum::http::Request::builder()
                    .method("PUT")
                    .uri(
                        beale_contracts::WORKSPACE_RULES_PATH
                            .replace("{id}", &self.assignment.workspace_id),
                    )
                    .header("authorization", "Bearer example-token")
                    .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                    .body(axum::body::Body::from(
                        UpdateWorkspaceRulesRequest {
                            expected_revision: 1,
                            rules: vec!["Synthetic marker writes are now excluded.".into()],
                        }
                        .encode_to_vec(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }
}

#[tokio::test]
async fn guest_auto_review_and_guardian_enablement_matrix() {
    // Expected actual model calls and execution, including both independent stages.
    for (auto_on, guardian_on, auto, guardian, expected, executes) in [
        (true, true, "approved", "denied", vec!["auto-example"], true),
        (
            true,
            true,
            "denied",
            "approved",
            vec!["auto-example", "guardian-example"],
            true,
        ),
        (
            true,
            true,
            "denied",
            "denied",
            vec!["auto-example", "guardian-example"],
            false,
        ),
        (
            true,
            false,
            "approved",
            "denied",
            vec!["auto-example"],
            true,
        ),
        (
            true,
            false,
            "denied",
            "approved",
            vec!["auto-example"],
            false,
        ),
        (
            false,
            true,
            "denied",
            "approved",
            vec!["guardian-example"],
            true,
        ),
        (
            false,
            true,
            "approved",
            "denied",
            vec!["guardian-example"],
            false,
        ),
        (false, false, "denied", "denied", vec![], true),
        (true, true, "error", "approved", vec!["auto-example"], false),
        (
            false,
            true,
            "approved",
            "error",
            vec!["guardian-example"],
            false,
        ),
        (
            true,
            true,
            "denied",
            "error",
            vec!["auto-example", "guardian-example"],
            false,
        ),
    ] {
        let host = HostedSafety::new(auto_on, guardian_on, auto, guardian, Loss::None).await;
        let (client, connection, journal, job) = host.start().await;
        tokio::time::timeout(Duration::from_secs(30), job)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let marker = files::workspace(&journal, &host.assignment)
            .unwrap()
            .join("count.txt");
        assert_eq!(
            marker.exists(),
            executes,
            "auto={auto_on}/{auto}, guardian={guardian_on}/{guardian}"
        );
        if executes {
            assert_eq!(std::fs::read_to_string(&marker).unwrap().lines().count(), 1);
        }
        let reviews = host.provider.reviews.lock().unwrap().clone();
        assert_eq!(
            reviews
                .iter()
                .map(|r| r["model"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        for review in reviews.iter() {
            let is_guardian = review["model"] == "guardian-example";
            assert!(
                review["messages"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains(if is_guardian {
                        "Beale Guardian"
                    } else {
                        "Beale Auto-Review"
                    })
            );
            let input: Value =
                serde_json::from_str(review["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert_eq!(input["request"]["arguments"]["command"], command(true));
            assert!(
                input["request"]["workspace_context"]
                    .as_str()
                    .unwrap()
                    .contains("Allow synthetic local marker writes.")
            );
            assert_eq!(
                input["auto_review_denial"].is_string(),
                is_guardian && auto_on
            );
        }
        drop(reviews);
        connection.abort();
        let _ = connection.await;
        drop(client);
        drop(journal);
    }
}

#[tokio::test]
async fn replayed_guest_instruction_cannot_start_after_scope_or_policy_change() {
    for (policy_change, loss) in [
        (false, Loss::ExecuteStop),
        (true, Loss::ExecuteStop),
        (false, Loss::AuthorizationStop),
        (true, Loss::AuthorizationStop),
    ] {
        let host = HostedSafety::new(true, true, "approved", "approved", loss).await;
        let (client, connection, journal, job) = host.start().await;
        tokio::time::timeout(Duration::from_secs(15), async {
            while !host.gateway.dropped.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if policy_change {
            let rule = beale_safety::rules(&host.db).unwrap().remove(0);
            beale_safety::save_rule(
                &host.db,
                &UpdatePermissionRuleRequest {
                    id: rule.id,
                    title: rule.title,
                    instruction: "Deny synthetic marker writes.".into(),
                    enabled: true,
                },
            )
            .unwrap();
        } else {
            host.change_scope().await;
        }
        host.gateway.release.notify_one();
        let failure = tokio::time::timeout(Duration::from_secs(20), job)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(
            failure.to_string().contains("authorization changed"),
            "{failure:#}"
        );
        assert!(
            !files::workspace(&journal, &host.assignment)
                .unwrap()
                .join("count.txt")
                .exists()
        );
        assert_eq!(host.provider.reviews.lock().unwrap().len(), 1);
        connection.abort();
        let _ = connection.await;
        drop(client);
        drop(journal);
    }
}
