use super::*;
use axum::Json;
use beale_contracts::runner::{Request as RunnerRequest, Response as RunnerResponse};
use beale_contracts::swarm::objects::{self, Request, Response};
use beale_storage::rusqlite::params;
use std::collections::HashSet;

fn table_count(state: &SessionState, table: &str, workspace_id: &str) -> Result<u64, StatusCode> {
    let statement = match table {
        "findings" => "SELECT COUNT(*) FROM findings WHERE workspace_id=?1",
        "research_findings" => "SELECT COUNT(*) FROM research_findings WHERE workspace_id=?1",
        "runbook_documents" => "SELECT COUNT(*) FROM runbook_documents WHERE workspace_id=?1",
        "swarm_artifact_catalog" => {
            "SELECT COUNT(*) FROM swarm_artifact_catalog WHERE workspace_id=?1"
        }
        _ => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    state
        .db
        .with_connection(|db| {
            let value: i64 = db.query_row(statement, [workspace_id], |row| row.get(0))?;
            Ok(u64::try_from(value)?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn session_table_count(
    state: &SessionState,
    table: &str,
    workspace_id: &str,
    session_id: &str,
) -> Result<u64, StatusCode> {
    let statement = match table {
        "findings" => {
            "SELECT COUNT(*) FROM findings f JOIN finding_revisions r ON r.workspace_id=f.workspace_id AND r.id=f.id AND r.number=1 WHERE f.workspace_id=?1 AND r.session_id=?2"
        }
        "research_findings" => {
            "SELECT COUNT(*) FROM research_findings f JOIN research_finding_revisions r ON r.workspace_id=f.workspace_id AND r.id=f.id AND r.number=1 WHERE f.workspace_id=?1 AND json_extract(r.record_json,'$.session_id')=?2"
        }
        "swarm_artifact_catalog" => {
            "SELECT COUNT(*) FROM swarm_artifact_catalog c JOIN swarm_runs r ON r.id=json_extract(c.document,'$.provenance.run_id') WHERE c.workspace_id=?1 AND r.session_id=?2"
        }
        _ => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    state
        .db
        .with_connection(|db| {
            let value: i64 = db.query_row(statement, params![workspace_id, session_id], |row| {
                row.get(0)
            })?;
            Ok(u64::try_from(value)?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn created_surface_id(name: &str, arguments: &str, output: &str, is_error: bool) -> Option<String> {
    if is_error || (name != "surface_add" && name != "surface_save") {
        return None;
    }
    if name == "surface_save"
        && serde_json::from_str::<serde_json::Value>(arguments)
            .ok()?
            .get("operation")?
            .as_str()?
            != "create"
    {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(output)
        .ok()?
        .get("id")?
        .as_str()
        .map(str::to_owned)
}

fn session_surface_count(
    state: &SessionState,
    workspace_id: &str,
    session_id: &str,
    current: &beale_contracts::v1::WorkspaceSurfaces,
) -> Result<u64, StatusCode> {
    let current_ids = current
        .surfaces
        .iter()
        .map(|surface| surface.id.as_str())
        .collect::<HashSet<_>>();
    state.db.with_connection(|db| {
        let mut created = HashSet::new();
        let mut saved = db.prepare(
            "SELECT name,arguments,output,is_error FROM session_tool_calls \
             WHERE session_id=?1 AND name IN ('surface_add','surface_save')",
        )?;
        let calls = saved.query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?;
        for call in calls {
            let (name, arguments, output, is_error) = call?;
            if let Some(id) = created_surface_id(&name, &arguments, &output, is_error) {
                created.insert(id);
            }
        }
        let journal_ready: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='runner_operations')",
            [],
            |row| row.get(0),
        )?;
        if journal_ready {
            let mut active = db.prepare(
                "SELECT o.request,o.response FROM runner_operations o \
                 JOIN swarm_members m ON m.assignment_id=o.assignment_id \
                 JOIN swarm_runs r ON r.id=m.run_id \
                 WHERE r.workspace_id=?1 AND r.session_id=?2 \
                 AND o.state='committed' AND o.kind='call_tool' \
                 AND json_extract(o.request,'$.payload.payload.call.name') \
                     IN ('surface_add','surface_save')",
            )?;
            let operations = active.query_map(params![workspace_id, session_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?;
            for operation in operations {
                let (request, response) = operation?;
                let (Ok(RunnerRequest::CallTool(call)), Some(Ok(RunnerResponse::ToolResult(result)))) = (
                    serde_json::from_str::<RunnerRequest>(&request),
                    response.as_deref().map(serde_json::from_str::<RunnerResponse>),
                ) else {
                    continue;
                };
                if let Some(id) = created_surface_id(
                    &call.payload.call.name,
                    &call.payload.call.arguments,
                    &result.model_output,
                    result.is_error,
                ) {
                    created.insert(id);
                }
            }
        }
        Ok(created
            .iter()
            .filter(|id| current_ids.contains(id.as_str()))
            .count() as u64)
    })
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(super) async fn get(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> Result<Json<Response>, StatusCode> {
    if !http::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    // Validate workspace ownership before reading any feature store.
    let _surfaces = state.workspaces.surfaces_for_host(&request.workspace_id)?;
    let session_exists = state
        .db
        .with_connection(|db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND workspace_id=?2)",
                params![request.session_id, request.workspace_id],
                |row| row.get(0),
            )?;
            Ok(exists)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !session_exists {
        return Err(StatusCode::NOT_FOUND);
    }
    #[cfg(feature = "findings")]
    let findings = if feature_applies(&state.db, beale_findings::FEATURE_ID, &request.workspace_id)?
    {
        Some(
            table_count(&state, "findings", &request.workspace_id)?
                + table_count(&state, "research_findings", &request.workspace_id)?,
        )
    } else {
        None
    };
    #[cfg(not(feature = "findings"))]
    let findings = None;
    #[cfg(feature = "findings")]
    let session_findings = if findings.is_some() {
        Some(
            session_table_count(
                &state,
                "findings",
                &request.workspace_id,
                &request.session_id,
            )? + session_table_count(
                &state,
                "research_findings",
                &request.workspace_id,
                &request.session_id,
            )?,
        )
    } else {
        None
    };
    #[cfg(not(feature = "findings"))]
    let session_findings = None;
    #[cfg(feature = "memories")]
    let memories = if feature_applies(&state.db, beale_memories::FEATURE_ID, &request.workspace_id)?
    {
        let (entities, assertions, _) = beale_memories::MemoryStore::open(state.workspaces.root())
            .and_then(|store| store.counts(&request.workspace_id))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Some(entities.saturating_add(assertions))
    } else {
        None
    };
    #[cfg(not(feature = "memories"))]
    let memories = None;
    #[cfg(feature = "surfaces")]
    let surfaces = feature_applies(&state.db, beale_surfaces::FEATURE_ID, &request.workspace_id)?
        .then_some(_surfaces.surfaces.len() as u64);
    #[cfg(not(feature = "surfaces"))]
    let surfaces = None;
    #[cfg(feature = "surfaces")]
    let session_surfaces = if surfaces.is_some() {
        Some(session_surface_count(
            &state,
            &request.workspace_id,
            &request.session_id,
            &_surfaces,
        )?)
    } else {
        None
    };
    #[cfg(not(feature = "surfaces"))]
    let session_surfaces = None;
    #[cfg(feature = "runbooks")]
    let runbooks = if feature_applies(&state.db, beale_runbooks::FEATURE_ID, &request.workspace_id)?
    {
        Some(table_count(
            &state,
            "runbook_documents",
            &request.workspace_id,
        )?)
    } else {
        None
    };
    #[cfg(not(feature = "runbooks"))]
    let runbooks = None;
    let artifacts = if feature_applies(
        &state.db,
        beale_contracts::swarm::FEATURE_ID,
        &request.workspace_id,
    )? {
        Some(table_count(
            &state,
            "swarm_artifact_catalog",
            &request.workspace_id,
        )?)
    } else {
        None
    };
    let session_artifacts = if artifacts.is_some() {
        Some(session_table_count(
            &state,
            "swarm_artifact_catalog",
            &request.workspace_id,
            &request.session_id,
        )?)
    } else {
        None
    };
    Ok(Json(Response {
        version: objects::VERSION,
        workspace_id: request.workspace_id,
        session_id: request.session_id,
        findings,
        memories,
        surfaces,
        runbooks,
        artifacts,
        session_findings,
        session_surfaces,
        session_artifacts,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as HttpRequest};
    use tower::ServiceExt;

    #[test]
    fn session_counts_use_creation_provenance_and_distinct_current_surfaces() {
        let root = std::env::temp_dir().join(format!("beale-objects-example-{}", Uuid::new_v4()));
        let state = build_state(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        state.db.with_connection(|db| {
            db.execute("INSERT INTO sessions(id,workspace_id,title,created_at_ms) VALUES('session-example','workspace-example','Example',1)", [])?;
            db.execute("INSERT INTO session_turns(session_id,number,provider,method,model,prompt,answer) VALUES('session-example',1,1,1,'example','example','example')", [])?;
            db.execute("INSERT INTO findings(workspace_id,id,updated_at_ms,revision,record_json) VALUES('workspace-example','finding-example',1,1,'{}')", [])?;
            db.execute("INSERT INTO finding_revisions(workspace_id,id,number,at_ms,session_id,reason,before_json,after_json) VALUES('workspace-example','finding-example',1,1,'session-example','created','{}','{}')", [])?;
            db.execute("INSERT INTO research_findings(workspace_id,id,revision,record_json) VALUES('workspace-example','research-example',1,'{}')", [])?;
            db.execute("INSERT INTO research_finding_revisions(workspace_id,id,number,record_json) VALUES('workspace-example','research-example',1,'{\"session_id\":\"session-other\"}')", [])?;
            db.execute("INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config) VALUES('run-example','workspace-example','session-example','{}','{}','{}')", [])?;
            db.execute("INSERT INTO swarm_artifact_catalog(id,workspace_id,transfer_id,document) VALUES('artifact-example','workspace-example','transfer-example','{\"provenance\":{\"run_id\":\"run-example\"}}')", [])?;
            db.execute("INSERT INTO session_tool_calls(id,session_id,turn_number,ordinal,name,summary,arguments,output,is_error) VALUES('tool-example-1','session-example',1,0,'surface_add','Example','{}','{\"id\":\"surface-example\"}',0)", [])?;
            db.execute("INSERT INTO session_tool_calls(id,session_id,turn_number,ordinal,name,summary,arguments,output,is_error) VALUES('tool-example-2','session-example',1,1,'surface_save','Example','{\"operation\":\"revise\"}','{\"id\":\"surface-other\"}',0)", [])?;
            Ok(())
        }).unwrap();
        let mut current = beale_contracts::v1::WorkspaceSurfaces {
            surfaces: vec![beale_contracts::v1::WorkspaceSurface {
                id: "surface-example".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            session_table_count(&state, "findings", "workspace-example", "session-example"),
            Ok(1)
        );
        assert_eq!(
            session_table_count(
                &state,
                "research_findings",
                "workspace-example",
                "session-example"
            ),
            Ok(0)
        );
        assert_eq!(
            session_table_count(
                &state,
                "swarm_artifact_catalog",
                "workspace-example",
                "session-example"
            ),
            Ok(1)
        );
        assert_eq!(
            session_surface_count(&state, "workspace-example", "session-example", &current),
            Ok(1)
        );
        state.db.with_connection(|db| {
            db.execute("CREATE TABLE runner_operations(assignment_id TEXT,request TEXT,response TEXT,state TEXT,kind TEXT)", [])?;
            db.execute("INSERT INTO swarm_members(assignment_id,run_id,agent_id) VALUES('assignment-example','run-example','agent-example')", [])?;
            let request = serde_json::json!({"kind":"call_tool","payload":{"context":{"lease":{"assignment_id":"assignment-example","epoch":1},"operation_id":"operation-example","config_revision":1},"payload":{"call":{"id":"call-example","name":"surface_add","arguments":"{}"},"review_id":"review-example","publish_id":"publish-example"}}});
            let response = serde_json::json!({"kind":"tool_result","payload":{"model_output":"{\"id\":\"surface-live\"}","is_error":false,"review_unavailable":false,"committed_operations":[]}});
            db.execute("INSERT INTO runner_operations(assignment_id,request,response,state,kind) VALUES(?1,?2,?3,'committed','call_tool')", params!["assignment-example", request.to_string(), response.to_string()])?;
            Ok(())
        }).unwrap();
        current
            .surfaces
            .push(beale_contracts::v1::WorkspaceSurface {
                id: "surface-live".into(),
                ..Default::default()
            });
        assert_eq!(
            session_surface_count(&state, "workspace-example", "session-example", &current),
            Ok(2)
        );
        assert_eq!(
            created_surface_id(
                "surface_save",
                r#"{"operation":"revise"}"#,
                r#"{"id":"surface-example"}"#,
                false
            ),
            None
        );
        assert_eq!(
            created_surface_id("surface_add", "{}", r#"{"id":"surface-example"}"#, true),
            None
        );
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn object_counts_require_auth_and_a_registered_workspace() {
        let root = std::env::temp_dir().join(format!("beale-objects-example-{}", Uuid::new_v4()));
        let state = build_state(
            "example-token".into(),
            WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let app = Router::new()
            .route(objects::PATH, post(get))
            .with_state(state);
        let body = serde_json::to_vec(&objects::Request {
            version: objects::VERSION,
            workspace_id: "00000000-0000-4000-8000-000000000001".into(),
            session_id: "session-example".into(),
        })
        .unwrap();
        let request = |authorized: bool| {
            let mut builder = HttpRequest::builder()
                .method("POST")
                .uri(objects::PATH)
                .header("content-type", "application/json");
            if authorized {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::from(body.clone())).unwrap()
        };
        assert_eq!(
            app.clone().oneshot(request(false)).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.oneshot(request(true)).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
