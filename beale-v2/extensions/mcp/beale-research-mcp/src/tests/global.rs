use super::*;

impl Fixture {
    async fn global(&self, method: &str, params: Value) -> Value {
        rpc_at(self.server.router(), GLOBAL_ENDPOINT, method, params).await
    }
    async fn global_tool(&self, name: &str, arguments: Value) -> Value {
        self.global("tools/call", json!({"name":name,"arguments":arguments}))
            .await
    }
    #[cfg(any(feature = "surfaces", feature = "findings"))]
    async fn route(&self, workspace: &str, helper: &str, tool: &str, arguments: Value) -> Value {
        self.global_tool(
            helper,
            json!({"workspace_id":workspace,"tool":tool,"arguments":arguments}),
        )
        .await
    }
}
fn data(response: &Value) -> Value {
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["structuredContent"].clone()
}

#[tokio::test]
async fn global_discovery_is_safe_and_never_selects_an_implicit_workspace() {
    let f = Fixture::new(WorkspaceMode::History).await;
    let catalog = data(&f.global_tool("beale_workspaces", json!({})).await);
    let rows = catalog["workspaces"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row.as_object().unwrap().len(), 4);
        assert_eq!(row["mode"], "history");
        assert_eq!(row["map_label"], "Research Map");
        assert!(row.get("directory").is_none());
    }
    assert!(!catalog.to_string().contains(TOKEN));
    assert!(
        !catalog
            .to_string()
            .contains(&f.directory.0.to_string_lossy().to_string())
    );
    let definitions = f.global("tools/list", json!({})).await;
    assert_eq!(definitions["result"]["tools"].as_array().unwrap().len(), 7);
    for args in [
        json!({}),
        json!({"workspace_id":"workspace-missing-example"}),
        json!({"workspace_id":f.workspace,"selected":true}),
    ] {
        assert_eq!(
            f.global_tool("beale_tools", args).await["result"]["isError"],
            true
        );
    }
    assert_eq!(
        f.global_tool("surface_query", json!({})).await["result"]["isError"],
        true
    );
    for (method, field) in [("resources/list", "resources"), ("prompts/list", "prompts")] {
        assert_eq!(
            f.global(method, json!({})).await["result"][field],
            json!([])
        );
    }
    for (auth, origin, status) in [
        (false, false, StatusCode::UNAUTHORIZED),
        (true, true, StatusCode::FORBIDDEN),
    ] {
        let mut request = Request::builder()
            .method("POST")
            .uri(GLOBAL_ENDPOINT)
            .header("content-type", "application/json");
        if auth {
            request = request.header("authorization", format!("Bearer {TOKEN}"));
        }
        if origin {
            request = request.header("origin", "https://example.test");
        }
        assert_eq!(
            f.server
                .router()
                .oneshot(request.body(Body::from("{}")).unwrap())
                .await
                .unwrap()
                .status(),
            status
        );
    }
}

#[cfg(feature = "surfaces")]
#[tokio::test]
async fn global_reads_preserve_workspace_revisions_relationships_and_feature_scopes() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    data(
        &f.route(&f.workspace, "beale_call", "surface_add", create())
            .await,
    );
    let mut child = create();
    child["operation_id"] = json!("operation-example-child");
    child["definition"]["locator"]["value"] =
        json!("https://github.com/example-org/child-repository");
    child["parent_id"] = json!("S1");
    data(
        &f.route(&f.workspace, "beale_call", "surface_add", child)
            .await,
    );
    let summary = data(
        &f.route(&f.workspace, "beale_read", "surface_query", json!({}))
            .await,
    );
    assert_eq!(summary["surfaces"][0]["relationships"], json!([]));
    let graph = data(
        &f.route(
            &f.workspace,
            "beale_read",
            "surface_query",
            json!({"include_relationships":true,"limit":1}),
        )
        .await,
    );
    assert_eq!(graph["surfaces"][0]["relationships"][0]["target_id"], "S2");
    assert_eq!(
        graph["surfaces"][0]["relationships"][0]["type_id"],
        "contains"
    );
    assert_eq!(
        f.route(
            &f.workspace,
            "beale_read",
            "surface_query",
            json!({"include_relationships":"true"})
        )
        .await["result"]["isError"],
        true
    );
    let empty = data(
        &f.route(&f.other, "beale_read", "surface_query", json!({}))
            .await,
    );
    assert_eq!(empty["total_active"], 0);
    assert_eq!(
        f.route(&f.other, "beale_read", "surface_get", json!({"id":"S1"}))
            .await["result"]["isError"],
        true
    );
    for tool in [
        "surface_add",
        "surface_workset",
        "findings_verify",
        "webfetch",
        "swarm",
    ] {
        assert_eq!(
            f.route(&f.workspace, "beale_read", tool, json!({})).await["result"]["isError"],
            true
        );
    }
    assert_eq!(
        f.route(&f.workspace, "beale_call", "webfetch", json!({}))
            .await["result"]["isError"],
        true
    );
    assert_eq!(
        f.route(&f.workspace, "beale_call", "surface_query", json!([]))
            .await["result"]["isError"],
        true
    );
    data(&f.route(&f.workspace,"beale_call","surface_edit",json!({"id":"S2","expected_surface_revision":1,"definition":{"description":"Revised synthetic context"}})).await);
    assert_eq!(
        f.route(
            &f.workspace,
            "beale_read",
            "surface_query",
            json!({"after_id":"S1","map_revision":graph["map_revision"]})
        )
        .await["result"]["isError"],
        true
    );
    assert_eq!(f.route(&f.workspace,"beale_call","surface_edit",json!({"id":"S2","expected_surface_revision":1,"definition":{"description":"Stale synthetic edit"}})).await["result"]["isError"],true);
    f.db.set_extension_scope("feature", "surfaces", false, std::slice::from_ref(&f.other))
        .unwrap();
    assert!(
        data(
            &f.global_tool("beale_tools", json!({"workspace_id":f.workspace}))
                .await
        )["tools"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.route(&f.workspace, "beale_read", "surface_query", json!({}))
            .await["result"]["isError"],
        true
    );
    assert!(
        !data(
            &f.global_tool("beale_tools", json!({"workspace_id":f.other}))
                .await
        )["tools"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    f.db.set_feature_enabled("surfaces", false).unwrap();
    assert_eq!(
        f.route(&f.other, "beale_read", "surface_query", json!({}))
            .await["result"]["isError"],
        true
    );
}

#[cfg(feature = "findings")]
#[tokio::test]
async fn global_findings_keep_attribution_revision_and_evidence_guards() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    f.db.set_feature_enabled(beale_findings::FEATURE_ID, true)
        .unwrap();
    let created=data(&f.route(&f.workspace,"beale_call","findings_create",json!({"title":"Example observation","summary":"Synthetic record","hypothesis":"An example boundary needs evidence","impact_score":50,"reachability_score":50})).await);
    let id = created["record"]["id"].clone();
    assert_eq!(
        f.route(&f.other, "beale_read", "findings_read", json!({"id":id}))
            .await["result"]["isError"],
        true
    );
    assert_eq!(f.route(&f.workspace,"beale_call","findings_update_details",json!({"id":id,"expected_revision":99,"patch":{"summary":"Stale example"},"reason":"Synthetic stale revision"})).await["result"]["isError"],true);
    let completion = data(
        &f.route(
            &f.workspace,
            "beale_call",
            "findings_complete_state",
            json!({"id":id,"expected_revision":1,"state":"validated"}),
        )
        .await,
    );
    assert_eq!(completion["completed"], false);
    assert_eq!(
        data(
            &f.route(&f.workspace, "beale_read", "findings_query", json!({}))
                .await
        )["records"][0]["status"],
        "candidate"
    );
    let history = data(
        &f.route(
            &f.workspace,
            "beale_read",
            "findings_history",
            json!({"id":id,"offset":0}),
        )
        .await,
    );
    assert!(history.to_string().contains("mcp-external"));
    assert_eq!(
        f.route(
            &f.workspace,
            "beale_read",
            "findings_verify",
            json!({"id":id})
        )
        .await["result"]["isError"],
        true
    );
    f.db.set_feature_enabled(beale_findings::FEATURE_ID, false)
        .unwrap();
    assert_eq!(
        f.route(&f.workspace, "beale_read", "findings_query", json!({}))
            .await["result"]["isError"],
        true
    );
}
