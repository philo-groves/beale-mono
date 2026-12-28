use super::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use beale_contracts::{
    WORKSPACES_PATH,
    v1::{CreateWorkspaceRequest, WorkspaceSummary},
    workspace_mode::WorkspaceMode,
};
use prost::Message;
use std::path::PathBuf;
use tower::ServiceExt;
#[cfg(feature = "findings")]
#[path = "tests/findings.rs"]
mod findings;
#[path = "tests/global.rs"]
mod global;
#[path = "tests/workspace_app.rs"]
mod workspace_app;

const TOKEN: &str = "synthetic-mcp-control-token-example";

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[cfg_attr(not(any(feature = "surfaces", feature = "findings")), allow(dead_code))]
struct Fixture {
    server: Server,
    db: HostDatabase,
    workspace: String,
    other: String,
    // Dropped after database handles, including the server's handles.
    directory: Directory,
}
impl Fixture {
    async fn new(mode: WorkspaceMode) -> Self {
        let root = std::env::temp_dir().join(format!(
            "beale-research-mcp-example-{}",
            uuid::Uuid::new_v4()
        ));
        let workspaces = WorkspaceStore::at(root.join("host")).unwrap();
        let db = HostDatabase::open(workspaces.root()).unwrap();
        #[cfg(feature = "findings")]
        {
            beale_findings::migrate(&db).unwrap();
            // Existing tests isolate the Surfaces module. Findings cases opt in.
            db.set_feature_enabled(beale_findings::FEATURE_ID, false)
                .unwrap();
        }
        let mut ids = Vec::new();
        for name in ["example", "other"] {
            let body = CreateWorkspaceRequest {
                name: format!("Example {name}"),
                directory: root.join(name).to_string_lossy().into_owned(),
                mode: mode as i32,
                rules: vec!["Inspect synthetic example records only.".into()],
                ..Default::default()
            };
            let response = beale_workspaces::router(TOKEN.into(), workspaces.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(WORKSPACES_PATH)
                        .header("authorization", format!("Bearer {TOKEN}"))
                        .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                        .body(Body::from(body.encode_to_vec()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::CREATED);
            ids.push(
                WorkspaceSummary::decode(to_bytes(response.into_body(), 4096).await.unwrap())
                    .unwrap()
                    .id,
            );
        }
        let server = Server::new(
            TOKEN.into(),
            db.clone(),
            workspaces,
            Arc::new(beale_feature_api::UnavailableReferences),
            Redactor::new([TOKEN.into()]),
        );
        Self {
            server,
            db,
            workspace: ids[0].clone(),
            other: ids[1].clone(),
            directory: Directory(root),
        }
    }
    async fn rpc(&self, workspace: &str, method: &str, params: Value) -> Value {
        rpc(self.server.router(), workspace, method, params).await
    }
    #[cfg(any(feature = "surfaces", feature = "findings"))]
    async fn call(&self, workspace: &str, name: &str, arguments: Value) -> Value {
        self.rpc(
            workspace,
            "tools/call",
            json!({"name":name,"arguments":arguments}),
        )
        .await
    }
}

async fn rpc(router: Router, workspace: &str, method: &str, params: Value) -> Value {
    rpc_at(router, &format!("/mcp/{workspace}"), method, params).await
}

async fn rpc_at(router: Router, endpoint: &str, method: &str, params: Value) -> Value {
    let request = Request::builder()
        .method("POST")
        .uri(endpoint)
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":"request-example","method":method,"params":params})
                .to_string(),
        ))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value = serde_json::from_slice(
        &to_bytes(response.into_body(), MAX_RESPONSE_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(value["id"], "request-example");
    value
}

#[cfg(feature = "surfaces")]
fn create() -> Value {
    json!({"operation_id":"operation-example-create","definition":{"type_id":"repository","name":"Example repository","locator":{"kind":"git_url","value":"https://github.com/example-org/example-repository"},"scope":"in_scope"}})
}
#[cfg(feature = "surfaces")]
fn output(response: &Value) -> Value {
    assert_eq!(response["result"]["isError"], false, "{response}");
    let value: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(response["result"]["structuredContent"], value);
    value
}

#[tokio::test]
async fn streamable_http_lifecycle_and_discovery_work_over_tcp() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/mcp/{}",
        listener.local_addr().unwrap(),
        f.workspace
    );
    let router = f.server.router();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = reqwest::Client::new();
    let request = |method: &str, id: Option<u64>, params: Value| {
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            message["id"] = json!(id);
        }
        client
            .post(&url)
            .bearer_auth(TOKEN)
            .header("accept", "application/json, text/event-stream")
            .json(&message)
    };
    let response: Value = request("initialize", Some(1), json!({"protocolVersion":PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":"example-client","version":"1"}})).send().await.unwrap().json().await.unwrap();
    assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);
    assert_eq!(
        response["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    assert_eq!(
        request("notifications/initialized", None, json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::ACCEPTED
    );
    let response: Value = request("tools/list", Some(2), json!({}))
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tools = response["result"]["tools"].as_array().unwrap();
    #[cfg(feature = "surfaces")]
    assert!(tools.iter().any(|tool| tool["name"] == "surface_query"));
    #[cfg(not(feature = "surfaces"))]
    assert!(tools.is_empty());
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    #[cfg(feature = "surfaces")]
    {
        let result: Value = request(
            "tools/call",
            Some(3),
            json!({"name":"surface_add","arguments":create()}),
        )
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(output(&result)["id"], "S1");
        let read: Value = request(
            "resources/read",
            Some(4),
            json!({"uri":"beale://research/surfaces/S1"}),
        )
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert!(
            read["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Example repository")
        );
    }
    #[cfg(feature = "findings")]
    {
        f.db.set_feature_enabled(beale_findings::FEATURE_ID, true)
            .unwrap();
        let result: Value = request("tools/call",Some(5),json!({"name":"findings_create","arguments":{"title":"Example finding","summary":"Synthetic observation","hypothesis":"Synthetic boundary","impact_score":50,"reachability_score":50}}))
            .header("mcp-protocol-version",PROTOCOL_VERSION).send().await.unwrap().json().await.unwrap();
        assert_eq!(result["result"]["isError"], false);
        assert_eq!(result["result"]["structuredContent"]["record"]["id"], "F1");
    }
    task.abort();
    let _ = task.await;
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn external_writes_are_durable_revisioned_and_workspace_scoped() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    let added = output(&f.call(&f.workspace, "surface_add", create()).await);
    assert_eq!(added["id"], "S1");
    let retry = output(&f.call(&f.workspace, "surface_add", create()).await);
    assert_eq!(retry["id"], "S1");
    let read = output(
        &f.call(&f.workspace, "surface_get", json!({"id":"S1"}))
            .await,
    );
    assert!(read["surface"]["definition"].get("scope_state").is_none());
    let revision = read["surface_revision"].clone();
    let query = output(
        &f.call(&f.workspace, "surface_query", json!({"text":"Example"}))
            .await,
    );
    assert_eq!(query["surfaces"].as_array().unwrap().len(), 1);
    let edited = f.call(&f.workspace, "surface_edit", json!({"id":"S1","expected_surface_revision":revision,"definition":{"description":"Synthetic research context"}})).await;
    output(&edited);
    let conflict = f.call(&f.workspace, "surface_edit", json!({"id":"S1","expected_surface_revision":revision,"definition":{"description":"Stale synthetic context"}})).await;
    assert_eq!(conflict["result"]["isError"], true);
    assert!(conflict.to_string().contains("conflict"));
    output(
        &f.call(
            &f.workspace,
            "surface_history",
            json!({"id":"S1","limit":1}),
        )
        .await,
    );
    output(
        &f.call(
            &f.workspace,
            "surface_workset",
            json!({"workset_id":"workset-example","action":"create"}),
        )
        .await,
    );
    output(
        &f.call(
            &f.workspace,
            "surface_workset",
            json!({"workset_id":"workset-example","action":"page"}),
        )
        .await,
    );
    assert_eq!(
        f.call(&f.other, "surface_get", json!({"id":"S1"})).await["result"]["isError"],
        true
    );
    assert_eq!(
        f.call(
            &f.other,
            "surface_get",
            json!({"id":"S1","workspace_id":f.workspace})
        )
        .await["result"]["isError"],
        true
    );
    let resource = f
        .rpc(
            &f.workspace,
            "resources/read",
            json!({"uri":"beale://research/surfaces/S1"}),
        )
        .await;
    assert!(
        resource["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Synthetic research context")
    );
    assert!(
        f.rpc(
            &f.other,
            "resources/read",
            json!({"uri":"beale://research/surfaces/S1"})
        )
        .await
        .get("error")
        .is_some()
    );
    let reopened = Server::new(
        TOKEN.into(),
        HostDatabase::open(&f.directory.0.join("host")).unwrap(),
        WorkspaceStore::at(f.directory.0.join("host")).unwrap(),
        Arc::new(beale_feature_api::UnavailableReferences),
        Redactor::default(),
    );
    let read = reopened
        .client(&f.workspace)
        .unwrap()
        .call_tool("surface_get", json!({"id":"S1"}), false)
        .await
        .unwrap();
    assert!(!read.is_error);
    assert!(read.text.contains("Synthetic research context"));
    drop(reopened);
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn server_toggles_remove_all_exposure_and_reject_stale_calls() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    let client = f.server.client(&f.workspace).unwrap();
    assert!(!client.definitions().await.unwrap().is_empty());
    assert!(!client.guidance().await.unwrap().is_empty());
    f.db.set_feature_enabled("surfaces", false).unwrap();
    assert!(client.definitions().await.unwrap().is_empty());
    assert!(client.guidance().await.is_err());
    assert!(
        client
            .call_tool("surface_add", create(), true)
            .await
            .unwrap()
            .is_error
    );
    for (method, field) in [
        ("resources/list", "resources"),
        ("resources/templates/list", "resourceTemplates"),
        ("prompts/list", "prompts"),
    ] {
        assert!(
            f.rpc(&f.workspace, method, json!({})).await["result"][field]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    f.db.set_feature_enabled("surfaces", true).unwrap();
    f.db.set_extension_scope("feature", "surfaces", false, std::slice::from_ref(&f.other))
        .unwrap();
    assert!(client.definitions().await.unwrap().is_empty());
    assert!(
        client
            .call_tool("surface_query", json!({}), false)
            .await
            .unwrap()
            .is_error
    );
    assert!(
        !f.server
            .client(&f.other)
            .unwrap()
            .definitions()
            .await
            .unwrap()
            .is_empty()
    );
    drop(client);
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn review_markers_cannot_be_forged_and_do_not_gate_surface_scope() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    let forged = f
        .call(&f.workspace, "surface_add", {
            let mut args = create();
            args["reviewed"] = json!(true);
            args
        })
        .await;
    assert_eq!(forged["result"]["isError"], true);
    let value = f
        .server
        .client(&f.workspace)
        .unwrap()
        .call_tool("surface_add", create(), true)
        .await
        .unwrap();
    assert!(!value.is_error);
    let read = output(
        &f.call(&f.workspace, "surface_get", json!({"id":"S1"}))
            .await,
    );
    assert!(read["surface"]["definition"].get("scope_state").is_none());
    let mut forged = create();
    forged["operation_id"] = json!("operation-example-external");
    forged["definition"]["locator"]["value"] =
        json!("https://github.com/example-org/other-repository");
    let result = f
        .rpc(
            &f.workspace,
            "tools/call",
            json!({"name":"surface_add","arguments":forged,"reviewed":true}),
        )
        .await;
    let id = output(&result)["id"].clone();
    let read = output(&f.call(&f.workspace, "surface_get", json!({"id":id})).await);
    assert!(read["surface"]["definition"].get("scope_state").is_none());
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn research_modes_share_mcp_schemas_and_guidance_without_security_tools() {
    let f = Fixture::new(WorkspaceMode::History).await;
    let client = f.server.client(&f.workspace).unwrap();
    let definitions = client.definitions().await.unwrap();
    assert_eq!(definitions, {
        let mut expected = beale_surfaces::for_mode(WorkspaceMode::History).definitions;
        expected.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        expected
    });
    assert!(
        definitions
            .iter()
            .all(|tool| tool["name"].as_str().unwrap().starts_with("research_map_"))
    );
    assert!(client.guidance().await.unwrap().contains("evidence"));
    assert!(f.call(&f.workspace, "surface_query", json!({})).await["result"]["isError"] == true);
    let prompt = f
        .rpc(&f.workspace, "prompts/get", json!({"name":"research-map"}))
        .await;
    assert_eq!(
        prompt["result"]["messages"][0]["content"]["text"],
        client.guidance().await.unwrap()
    );
    drop(client);
}

#[tokio::test]
async fn transport_rejects_unauthorized_browser_malformed_and_oversized_requests() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    for (auth, origin, body, status) in [
        (false, false, "{}".into(), StatusCode::UNAUTHORIZED),
        (true, true, "{}".into(), StatusCode::FORBIDDEN),
        (
            true,
            false,
            " ".repeat(MAX_MESSAGE_BYTES + 1),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("/mcp/{}", f.workspace))
            .header("content-type", "application/json");
        if auth {
            request = request.header("authorization", format!("Bearer {TOKEN}"));
        }
        if origin {
            request = request.header("origin", "https://example.test");
        }
        let response = f
            .server
            .router()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    for value in [
        json!([]),
        json!({"jsonrpc":"1.0","id":1,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":[]}),
    ] {
        let response = f
            .server
            .router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/mcp/{}", f.workspace))
                    .header("authorization", format!("Bearer {TOKEN}"))
                    .header("content-type", "application/json")
                    .body(Body::from(value.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], -32600);
    }
    assert_eq!(
        f.rpc(&f.workspace, "example/unknown", json!({})).await["error"]["code"],
        -32601
    );
    assert_eq!(
        f.rpc(
            &f.workspace,
            "tools/list",
            json!({"cursor":"invalid-example"})
        )
        .await["error"]["code"],
        -32602
    );
    assert!(f.server.client("../example").is_err());
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn tool_and_resource_outputs_redact_credentials_inside_nested_json() {
    let mut f = Fixture::new(WorkspaceMode::Security).await;
    let secret = "example-credential\"with\\escapes";
    f.server = Server::new(
        TOKEN.into(),
        f.db.clone(),
        f.server.inner.workspaces.clone(),
        Arc::new(beale_feature_api::UnavailableReferences),
        Redactor::new([TOKEN.into(), secret.into()]),
    );
    let mut arguments = create();
    arguments["definition"]["description"] = json!(secret);
    let result = f.call(&f.workspace, "surface_add", arguments).await;
    assert!(!output(&result).to_string().contains("example-credential"));
    let read = f
        .rpc(
            &f.workspace,
            "resources/read",
            json!({"uri":"beale://research/surfaces/S1"}),
        )
        .await;
    assert!(!read.to_string().contains("example-credential"));
    assert!(read.to_string().contains("redacted host secret"));
}
