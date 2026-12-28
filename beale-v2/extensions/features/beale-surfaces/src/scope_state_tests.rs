use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use beale_contracts::v1::SurfaceScopeState;
use beale_contracts::{
    WORKSPACES_PATH,
    v1::{CreateWorkspaceRequest, WorkspaceSummary},
};
use prost::Message;
use tower::ServiceExt;
use uuid::Uuid;

async fn workspace() -> (std::path::PathBuf, WorkspaceStore, String) {
    let base = std::env::temp_dir().join(format!("beale-scope-example-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    let store = WorkspaceStore::at(base.join("host")).unwrap();
    let token = "ab".repeat(32);
    let response = beale_workspaces::router(token.clone(), store.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(WORKSPACES_PATH)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/x-protobuf")
                .body(Body::from(
                    CreateWorkspaceRequest {
                        name: "Example Workspace".into(),
                        directory: base.join("workspace").to_string_lossy().into_owned(),
                        rules: vec!["Synthetic research only".into()],
                        ..Default::default()
                    }
                    .encode_to_vec(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::CREATED);
    let workspace =
        WorkspaceSummary::decode(to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    (base, store, workspace.id)
}

fn add(store: &WorkspaceStore, workspace: &str, reviewed: bool) -> Value {
    serde_json::from_str(
        &execute(
            store,
            workspace,
            ADD,
            &json!({
                "definition": {"type_id":"repository", "scope":"in_scope",
                    "locator":{"kind":"freeform", "value":format!("example repository {}", Uuid::new_v4())}}
            }),
            reviewed,
        )
        .unwrap(),
    )
    .unwrap()
}

fn edit(
    store: &WorkspaceStore,
    workspace: &str,
    id: &str,
    mut args: Value,
    reviewed: bool,
) -> Value {
    let read: Value =
        serde_json::from_str(&execute(store, workspace, GET, &json!({"id":id}), false).unwrap())
            .unwrap();
    args["id"] = json!(id);
    args["expected_revision"] = read["workspace_surfaces_revision"].clone();
    serde_json::from_str(&execute(store, workspace, EDIT, &args, reviewed).unwrap()).unwrap()
}

#[tokio::test]
async fn history_name_snapshot_includes_retired_surfaces_without_reopening_manifest() {
    let (base, store, workspace) = workspace().await;
    let retired = add(&store, &workspace, true);
    let active = add(&store, &workspace, true);
    let current = store.surfaces_for_host(&workspace).unwrap();
    store
        .update_surfaces_for_agent(
            &workspace,
            current.revision,
            current
                .surfaces
                .into_iter()
                .filter(|s| s.id != retired["id"].as_str().unwrap())
                .map(input_from_surface)
                .collect(),
        )
        .unwrap();
    let names = store.surface_names_for_host(&workspace).unwrap();
    assert_eq!(names.len(), 2);
    std::fs::remove_file(base.join("workspace/workspace.json")).unwrap();
    for record in [&retired, &active] {
        for _ in 0..128 {
            assert_eq!(
                summary_with_lookup(GET, &json!({"id":record["id"]}), &|id| names
                    .get(id)
                    .cloned()),
                format!(
                    "Surface name: {}",
                    record["definition"]["name"].as_str().unwrap()
                )
            );
        }
    }
    assert_eq!(
        summary_with_lookup(
            EDIT,
            &json!({"id":active["id"],"definition":{"name":"New example label"}}),
            &|_| panic!("supplied names do not need a lookup")
        ),
        "Surface name: New example label"
    );
    assert_eq!(
        summary_with_lookup(GET, &json!({"id":"S99999"}), &|id| names.get(id).cloned()),
        "Surface"
    );
    drop(store);
    std::fs::remove_dir_all(base).unwrap();
}

#[tokio::test]
async fn edits_preserve_legacy_metadata_without_exposing_an_approval_gate() {
    let (base, store, workspace) = workspace().await;
    let parent = add(&store, &workspace, false);
    for approved in [false, true] {
        let added = add(&store, &workspace, approved);
        let id = added["id"].as_str().unwrap();
        let expected = if approved {
            SurfaceScopeState::Approved
        } else {
            SurfaceScopeState::Candidate
        } as i32;
        let mut current = store.surfaces_for_host(&workspace).unwrap();
        current
            .surfaces
            .iter_mut()
            .find(|record| record.id == id)
            .unwrap()
            .definition
            .as_mut()
            .unwrap()
            .scope_state = expected;
        store
            .update_surfaces_for_agent(
                &workspace,
                current.revision,
                current
                    .surfaces
                    .into_iter()
                    .map(input_from_surface)
                    .collect(),
            )
            .unwrap();
        for reviewed in [true, false] {
            for args in [
                json!({"definition":{"description":format!("Example audit note {reviewed}")}}),
                json!({"definition":{"name":format!("Example name {reviewed}"), "scope":"in_scope",
                    "type_id":"repository", "locator":added["definition"]["locator"],
                    "evidence_refs":[{"kind":"artifact","reference":"artifact-example"}]}}),
                json!({"relationships":[{"target_id":parent["id"],"label":format!("Example link {reviewed}"),"type_id":"related_to"}]}),
                json!({"parent_id":parent["id"]}),
                json!({"parent_id":""}),
            ] {
                let edited = edit(&store, &workspace, id, args, reviewed);
                assert!(edited["definition"].get("scope_state").is_none());
                let read: Value = serde_json::from_str(
                    &execute(&store, &workspace, GET, &json!({"id":id}), false).unwrap(),
                )
                .unwrap();
                assert!(read["surface"]["definition"].get("scope_state").is_none());
                assert_eq!(
                    store
                        .surface_for_host(&workspace, id)
                        .unwrap()
                        .unwrap()
                        .0
                        .definition
                        .unwrap()
                        .scope_state,
                    expected
                );
                assert_eq!(read["surface"]["definition"]["scope"], "in_scope");
            }
        }
    }
    drop(store);
    std::fs::remove_dir_all(base).unwrap();
}

#[tokio::test]
async fn target_and_scope_changes_do_not_create_an_approval_requirement() {
    let (base, store, workspace) = workspace().await;
    for reviewed in [false, true] {
        for change in [
            json!({"scope":"out_of_scope", "out_of_scope_reason":"Excluded example"}),
            json!({"locator":{"kind":"freeform", "value":format!("different example repository {}", Uuid::new_v4())}}),
            json!({"type_id":"other"}),
        ] {
            let added = add(&store, &workspace, !reviewed);
            let edited = edit(
                &store,
                &workspace,
                added["id"].as_str().unwrap(),
                json!({"definition":change}),
                reviewed,
            );
            assert!(edited["definition"].get("scope_state").is_none());
            for (field, value) in change.as_object().unwrap() {
                assert_eq!(edited["definition"][field], *value);
            }
        }
    }
    drop(store);
    std::fs::remove_dir_all(base).unwrap();
}
