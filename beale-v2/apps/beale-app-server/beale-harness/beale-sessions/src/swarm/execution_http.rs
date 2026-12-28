use crate::SessionState;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use beale_contracts::swarm::{activity, board, execution};

pub(crate) async fn activity(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<activity::Request>,
) -> Result<Json<activity::Response>, StatusCode> {
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize_workspace(&state, &headers, &request.workspace_id)?;
    let session = state
        .db
        .session(&request.session_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if session.session.workspace_id != request.workspace_id {
        return Err(StatusCode::NOT_FOUND);
    }
    let service = state.swarm.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = service
        .activity_session_page(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response
        .validate(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(response))
}

pub(crate) async fn execution(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<execution::Request>,
) -> Result<Json<execution::Response>, StatusCode> {
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize_workspace(&state, &headers, &request.workspace_id)?;
    let service = state.swarm.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = service
        .execution_snapshot(&request)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response
        .validate(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(response))
}

pub(crate) async fn board(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<board::Request>,
) -> Result<Json<board::Response>, StatusCode> {
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    authorize_workspace(&state, &headers, &request.workspace_id)?;
    let session = state
        .db
        .session(&request.session_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if session.session.workspace_id != request.workspace_id {
        return Err(StatusCode::NOT_FOUND);
    }
    let service = state.swarm.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = service
        .board_session_page(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response
        .validate(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(response))
}

pub(super) fn authorize_workspace(
    state: &SessionState,
    headers: &HeaderMap,
    workspace: &str,
) -> Result<(), StatusCode> {
    if !crate::http::authorized(headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    state.workspaces.directory(workspace)?;
    if !crate::features::applies(&state.db, beale_swarm::FEATURE_ID, workspace)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, body::Body, http::Request as HttpRequest, routing::post};
    use tower::ServiceExt;

    #[tokio::test]
    async fn activity_view_requires_auth_and_a_registered_workspace() {
        let root = std::env::temp_dir().join(format!(
            "beale-activity-route-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let app = Router::new()
            .route(activity::PATH, post(activity))
            .with_state(state);
        let body = serde_json::to_vec(&activity::Request {
            version: activity::VERSION,
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            after_sequence: None,
            limit: 10,
        })
        .unwrap();
        let request = |authorized: bool| {
            let mut builder = HttpRequest::builder()
                .method("POST")
                .uri(activity::PATH)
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

    #[tokio::test]
    async fn board_view_requires_auth_and_a_registered_workspace() {
        let root = std::env::temp_dir().join(format!(
            "beale-board-route-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let app = Router::new()
            .route(board::PATH, post(board))
            .with_state(state);
        let body = serde_json::to_vec(&board::Request {
            participants: None,
            broadcast_only: false,
            channel: beale_contracts::swarm::MessageChannel::Session,
            version: board::VERSION,
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            before_sequence: None,
            after_sequence: None,
            limit: 10,
        })
        .unwrap();
        let request = |authorized: bool| {
            let mut builder = HttpRequest::builder()
                .method("POST")
                .uri(board::PATH)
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
