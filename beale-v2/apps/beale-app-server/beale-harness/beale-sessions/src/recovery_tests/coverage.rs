use super::*;
use crate::coverage;
use beale_contracts::v1::{SurfaceDefinition, SurfaceLocator, SurfaceScope, WorkspaceSurfaceInput};
use beale_contracts::{
    coverage::{Command, Outcome, Report},
    runner::*,
    surfaces as wire,
};
fn assignment(workspace: &str, session: &str, id: &str) -> Assignment {
    Assignment {
        lease: Lease {
            assignment_id: id.into(),
            epoch: 1,
        },
        runner_id: crate::runner::HOST_RUNNER.into(),
        lease_expires_at_ms: crate::runner::now() + 300_000,
        workspace_id: workspace.into(),
        session_id: session.into(),
        agent_id: id.into(),
        parent_agent_id: None,
        role: "scout".into(),
        turn_number: 1,
        purpose: Purpose::Discovery,
        config_revision: 1,
        inference_profile_id: "example-profile".into(),
        instructions: "Synthetic fixture".into(),
        tools: vec![],
        features: vec![],
        plugins: vec![],
        workspace_revision: "example-revision".into(),
        files: vec![],
        required_capabilities: vec![LOOP_CAPABILITY.into()],
        checkpoint: Checkpoint {
            schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
            revision: 0,
            state: LoopState::new(MessageFormat::Responses, vec![]),
        },
    }
}
pub(super) fn add(state: &SessionState, workspace: &str, name: &str) -> wire::Record {
    state
        .workspaces
        .mutate_surfaces(
            workspace,
            wire::Mutate {
                operation_id: Uuid::new_v4().to_string(),
                mutations: vec![wire::Mutation {
                    surface: Some(WorkspaceSurfaceInput {
                        definition: Some(SurfaceDefinition {
                            type_id: "binary".into(),
                            name: name.into(),
                            locator: Some(SurfaceLocator {
                                kind: "freeform".into(),
                                value: name.into(),
                            }),
                            scope: SurfaceScope::InScope as i32,
                            scope_state: beale_contracts::v1::SurfaceScopeState::Approved as i32,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
            },
            "operator",
        )
        .unwrap()
        .records
        .remove(0)
}
#[tokio::test]
async fn coverage_freezes_membership_prevents_duplicate_claims_and_preserves_approval() {
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let session = "session-example";
    let original = add(&state, &workspace, "Example parser");
    for n in 0..19 {
        add(&state, &workspace, &format!("Example component {n}"));
    }
    coverage::initialize(&state.db, &state.workspaces, &workspace, session).unwrap();
    add(&state, &workspace, "Example later addition");
    coverage::initialize(&state.db, &state.workspaces, &workspace, session).unwrap();
    assert_eq!(coverage::page(&state.db, session, 0).unwrap().total, 20);
    let a = assignment(&workspace, session, "scout-a");
    let b = assignment(&workspace, session, "scout-b");
    let db_a = state.db.clone();
    let db_b = state.db.clone();
    let a2 = a.clone();
    let b2 = b.clone();
    let one = std::thread::spawn(move || {
        coverage::command(&db_a, &a2, "claim-a", Command::Claim {}).unwrap()
    });
    let two = std::thread::spawn(move || {
        coverage::command(&db_b, &b2, "claim-b", Command::Claim {}).unwrap()
    });
    let one = one.join().unwrap();
    let two = two.join().unwrap();
    assert_eq!(one["items"].as_array().unwrap().len(), 8);
    assert_eq!(two["items"].as_array().unwrap().len(), 8);
    for item in one["items"].as_array().unwrap() {
        assert!(
            !two["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["surface_id"] == item["surface_id"])
        );
    }
    assert_eq!(
        coverage::command(&state.db, &a, "claim-a", Command::Claim {}).unwrap(),
        one
    );
    let item = &one["items"][0];
    let report = Report {
        surface_id: item["surface_id"].as_str().unwrap().into(),
        reviewed_revision: item["observed_revision"].as_u64().unwrap(),
        outcome: Outcome::AuditTarget,
        rationale: "Example privileged parser entry point".into(),
        evidence: vec!["tool-example".into()],
        limitations: "Static triage only".into(),
        unprivileged_reachability: "Example public input path".into(),
    };
    assert!(
        coverage::command(
            &state.db,
            &b,
            "wrong-owner",
            Command::Report {
                report: report.clone()
            }
        )
        .is_err()
    );
    let result = coverage::command(
        &state.db,
        &a,
        "report-a",
        Command::Report {
            report: report.clone(),
        },
    )
    .unwrap();
    assert_eq!(
        result,
        coverage::command(&state.db, &a, "report-a", Command::Report { report }).unwrap()
    );
    assert_eq!(
        coverage::page(&state.db, session, 0).unwrap().audit_targets,
        1
    );
    let current = state
        .workspaces
        .get_surfaces(&workspace, &[original.surface.as_ref().unwrap().id.clone()])
        .unwrap();
    assert_eq!(current.records[0], original);
    coverage::release(&state.db, session, &a.lease.assignment_id, false).unwrap();
    assert_eq!(coverage::page(&state.db, session, 0).unwrap().pending, 11);
    drop(recovery);
    drop(state);
    let store = WorkspaceStore::at(root.join("host")).unwrap();
    let reopened = build_state("example-token".into(), store).unwrap();
    let page = coverage::page(&reopened.db, session, 0).unwrap();
    assert_eq!(page.audit_targets, 1);
    assert_eq!(page.assigned, 8);
    assert_eq!(page.total, 20);
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}
#[tokio::test]
async fn coverage_rejects_stale_reports_and_exhausted_workers_remain_visible() {
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let session = "session-example";
    let record = add(&state, &workspace, "Example executable");
    coverage::initialize(&state.db, &state.workspaces, &workspace, session).unwrap();
    let a = assignment(&workspace, session, "scout-a");
    coverage::command(&state.db, &a, "claim", Command::Claim {}).unwrap();
    let surface = record.surface.unwrap();
    let mut definition = surface.definition.unwrap();
    definition.description = "Example revised documentation".into();
    state
        .workspaces
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: Uuid::new_v4().to_string(),
                mutations: vec![wire::Mutation {
                    surface: Some(WorkspaceSurfaceInput {
                        id: surface.id.clone(),
                        definition: Some(definition),
                        relationships: vec![],
                    }),
                    expected_surface_revision: record.revision,
                    ..Default::default()
                }],
            },
            "operator",
        )
        .unwrap();
    let report = Report {
        surface_id: surface.id,
        reviewed_revision: record.revision,
        outcome: Outcome::Limited,
        rationale: "Unavailable fixture".into(),
        evidence: vec![],
        limitations: "Not installed".into(),
        unprivileged_reachability: "Unknown".into(),
    };
    assert!(coverage::command(&state.db, &a, "stale", Command::Report { report }).is_err());
    for n in 0..3 {
        if n > 0 {
            coverage::command(&state.db, &a, &format!("retry-{n}"), Command::Claim {}).unwrap();
        }
        coverage::release(&state.db, session, &a.lease.assignment_id, true).unwrap();
    }
    let page = coverage::page(&state.db, session, 0).unwrap();
    assert_eq!(page.failed, 1);
    assert_eq!(page.remaining(), 0);
    assert_eq!(page.items[0].attempts, 3);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn coverage_http_is_authenticated_and_retry_does_not_start_a_session() {
    let (root, state, recovery) = registered_fixture().await;
    let _journal = crate::runner::Journal::open(state.db.clone()).unwrap();
    let workspace = recovery.current().unwrap().0.workspace_id;
    let session = "session-example";
    state.db.with_connection(|db|{db.execute("INSERT INTO sessions(id,workspace_id,title,created_at_ms,last_message_at_ms) VALUES(?1,?2,'Example session',1,1)",beale_storage::rusqlite::params![session,workspace])?;Ok(())}).unwrap();
    add(&state, &workspace, "Example HTTP component");
    coverage::initialize(&state.db, &state.workspaces, &workspace, session).unwrap();
    let a = assignment(&workspace, session, "scout-example");
    for n in 0..3 {
        coverage::command(&state.db, &a, &format!("claim-{n}"), Command::Claim {}).unwrap();
        coverage::release(&state.db, session, &a.lease.assignment_id, true).unwrap();
    }
    let app = session_router(state.clone());
    for (token, id, retry, status) in [
        (false, session, false, StatusCode::UNAUTHORIZED),
        (true, "unknown-example", false, StatusCode::NOT_FOUND),
        (true, session, true, StatusCode::OK),
    ] {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri(beale_contracts::coverage::PATH)
            .header("content-type", "application/json");
        if token {
            builder = builder.header("authorization", "Bearer example-token");
        }
        let response = app
            .clone()
            .oneshot(
                builder
                    .body(Body::from(
                        serde_json::json!({"session_id":id,"retry_failed":retry}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        if status == StatusCode::OK {
            let page: beale_contracts::coverage::Page = serde_json::from_slice(
                &axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(page.pending, 1);
            assert_eq!(page.failed, 0);
            assert_eq!(page.items[0].attempts, 3);
        }
    }
    let workers: i64 = state
        .db
        .with_connection(|db| {
            Ok(db.query_row("SELECT count(*) FROM runner_assignments", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(workers, 0);
    drop(app);
    drop(_journal);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}
