use super::task_http::authorize_workspace;
use crate::SessionState;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use beale_contracts::swarm::artifacts::client as wire;

fn authorize(
    state: &SessionState,
    headers: &HeaderMap,
    workspace: &str,
    task: &str,
) -> Result<(), StatusCode> {
    authorize_workspace(state, headers, workspace)?;
    let exists = state
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_task_records WHERE workspace_id=?1 AND id=?2)",
                beale_storage::rusqlite::params![workspace, task],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !exists {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(())
}
pub(crate) async fn list(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(q): Json<wire::List>,
) -> Result<Json<wire::Listed>, StatusCode> {
    q.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize(&state, &headers, &q.workspace_id, &q.task_id)?;
    tokio::task::spawn_blocking(move || {
        beale_swarm::artifacts::Store::open(state.db)?.task_artifacts(&q)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map(Json)
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
pub(crate) async fn manifest(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(q): Json<wire::Manifest>,
) -> Result<Json<wire::ManifestPage>, StatusCode> {
    q.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize(
        &state,
        &headers,
        &q.selection.workspace_id,
        &q.selection.task_id,
    )?;
    tokio::task::spawn_blocking(move || {
        beale_swarm::artifacts::Store::open(state.db)?.task_manifest(&q)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map(Json)
    .map_err(|_| StatusCode::NOT_FOUND)
}
pub(crate) async fn read(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(q): Json<wire::Read>,
) -> Result<Response, StatusCode> {
    q.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize(
        &state,
        &headers,
        &q.selection.workspace_id,
        &q.selection.task_id,
    )?;
    let bytes = tokio::task::spawn_blocking(move || {
        beale_swarm::artifacts::Store::open(state.db)?.task_bytes(&q)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}
