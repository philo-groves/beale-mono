use super::*;

async fn call(f: &Fixture, name: &str, args: Value) -> Value {
    rpc_at(
        f.server.router(),
        GLOBAL_ENDPOINT,
        "tools/call",
        json!({"name":name,"arguments":args}),
    )
    .await
}
fn data(value: Value) -> Value {
    assert_eq!(value["result"]["isError"], false, "{value}");
    value["result"]["structuredContent"].clone()
}

#[tokio::test]
async fn operator_forms_are_app_only_and_unavailable_through_research_helpers() {
    let f = Fixture::new(WorkspaceMode::History).await;
    let catalog = rpc_at(f.server.router(), GLOBAL_ENDPOINT, "tools/list", json!({})).await;
    let names = [
        "beale_workspace_view",
        "beale_workspace_edit",
        "beale_workspace_remove",
    ];
    for name in names {
        let tool = catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap();
        assert_eq!(tool["_meta"]["ui"]["visibility"], json!(["app"]));
        for helper in ["beale_read", "beale_call"] {
            assert_eq!(
                call(
                    &f,
                    helper,
                    json!({"workspace_id":f.workspace,"tool":name,"arguments":{}})
                )
                .await["result"]["isError"],
                true
            );
        }
    }
    let tools = data(call(&f, "beale_tools", json!({"workspace_id":f.workspace})).await);
    assert!(
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tool| !names.contains(&tool["name"].as_str().unwrap()))
    );
    let form = data(
        call(
            &f,
            "beale_workspace_view",
            json!({"workspace_id":f.workspace}),
        )
        .await,
    );
    assert_eq!(form["mode"], "history");
    assert_eq!(form["name"], "Example example");
    assert!(form.get("database").is_none());
    assert!(!form.to_string().contains(TOKEN));
    for args in [
        json!({"workspace_id":f.workspace,"path":"example"}),
        json!({"workspace_id":f.other,"session_id":"session-example"}),
        json!({"workspace_id":"workspace-missing-example"}),
    ] {
        assert_eq!(
            call(&f, "beale_workspace_view", args).await["result"]["isError"],
            true
        );
    }
}

#[tokio::test]
async fn operator_edits_keep_native_revisions_fields_validation_and_removal_semantics() {
    let f = Fixture::new(WorkspaceMode::Security).await;
    let original = data(
        call(
            &f,
            "beale_workspace_view",
            json!({"workspace_id":f.workspace}),
        )
        .await,
    );
    let renamed=data(call(&f,"beale_workspace_edit",json!({"workspace_id":f.workspace,"section":"identity","expected_revision":1,"name":"Example renamed"})).await);
    assert_eq!(renamed["foundation_revision"], 2);
    assert_eq!(renamed["guidance"], original["guidance"]);
    assert_eq!(call(&f,"beale_workspace_edit",json!({"workspace_id":f.workspace,"section":"identity","expected_revision":2,"name":"Example invalid logo","logo_rgba":[1]})).await["result"]["isError"],true);
    let guided=data(call(&f,"beale_workspace_edit",json!({"workspace_id":f.workspace,"section":"guidance","expected_revision":2,"guidance":"Research synthetic examples only."})).await);
    assert_eq!(guided["foundation_revision"], 3);
    assert_eq!(guided["name"], "Example renamed");
    assert_eq!(call(&f,"beale_workspace_edit",json!({"workspace_id":f.workspace,"section":"guidance","expected_revision":2,"guidance":"Stale synthetic update"})).await["result"]["isError"],true);
    let ruled=data(call(&f,"beale_workspace_edit",json!({"workspace_id":f.workspace,"section":"rules","expected_revision":1,"rules":["Inspect example.test only."]})).await);
    assert_eq!(ruled["foundation_revision"], 3);
    assert_eq!(ruled["rules_revision"], 2);
    assert_eq!(ruled["rules"], json!(["Inspect example.test only."]));
    assert_eq!(
        call(
            &f,
            "beale_workspace_edit",
            json!({"workspace_id":f.workspace,"section":"rules","expected_revision":1,"rules":[]})
        )
        .await["result"]["isError"],
        true
    );
    let other = data(call(&f, "beale_workspace_view", json!({"workspace_id":f.other})).await);
    assert_eq!(other["foundation_revision"], 1);
    assert_eq!(other["rules_revision"], 1);
    assert_eq!(
        call(
            &f,
            "beale_workspace_remove",
            json!({"workspace_id":f.workspace,"name":"Wrong example name"})
        )
        .await["result"]["isError"],
        true
    );
    assert_eq!(
        data(
            call(
                &f,
                "beale_workspace_remove",
                json!({"workspace_id":f.workspace,"name":"Example renamed"})
            )
            .await
        )["removed"],
        true
    );
    assert!(f.directory.0.join("example/workspace.json").exists());
    assert!(f.directory.0.join("example/AGENTS.md").exists());
    assert_eq!(
        call(
            &f,
            "beale_workspace_view",
            json!({"workspace_id":f.workspace})
        )
        .await["result"]["isError"],
        true
    );
}
