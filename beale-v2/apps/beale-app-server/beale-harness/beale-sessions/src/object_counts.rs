use super::*;
use axum::Json;
use beale_contracts::swarm::objects::{self, Request, Response};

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
    Ok(Json(Response {
        version: objects::VERSION,
        workspace_id: request.workspace_id,
        findings,
        memories,
        surfaces,
        runbooks,
        artifacts,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as HttpRequest};
    use tower::ServiceExt;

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
