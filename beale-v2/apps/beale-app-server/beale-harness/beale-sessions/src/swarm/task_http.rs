use crate::SessionState;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use beale_contracts::swarm::execution;
use beale_contracts::swarm::tasks::client;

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

pub(crate) async fn submit(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::operator::Submit>,
) -> Result<Json<client::operator::Submitted>, (StatusCode, Json<client::operator::Rejected>)> {
    let reject = |code, uncommitted| {
        (
            code,
            Json(client::operator::Rejected {
                version: client::VERSION,
                operation_id: request.operation_id.clone(),
                uncommitted,
            }),
        )
    };
    authorize_workspace(&state, &headers, &request.workspace_id)
        .map_err(|code| reject(code, false))?;
    request
        .validate()
        .map_err(|_| reject(StatusCode::BAD_REQUEST, false))?;
    let service = state
        .swarm
        .get()
        .ok_or_else(|| reject(StatusCode::SERVICE_UNAVAILABLE, false))?;
    let _guard = service
        .dispatch
        .lock()
        .map_err(|_| reject(StatusCode::INTERNAL_SERVER_ERROR, false))?;
    service.store.submit_task(&request).map(Json).map_err(|_| {
        let uncommitted = matches!(
            service
                .store
                .task_submission_exists(&request.workspace_id, &request.operation_id),
            Ok(false)
        );
        reject(StatusCode::CONFLICT, uncommitted)
    })
}

pub(crate) async fn sidebar(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::sidebar::Request>,
) -> Result<Json<client::sidebar::Response>, StatusCode> {
    if !crate::http::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    if !state
        .db
        .feature_enabled(beale_swarm::FEATURE_ID)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let scope = state
        .db
        .extension_scope("feature", beale_swarm::FEATURE_ID)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let workspaces: Vec<_> = state
        .db
        .workspaces()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .filter(|workspace| scope.all_workspaces || scope.workspace_ids.contains(&workspace.id))
        .map(|workspace| workspace.id)
        .collect();
    state
        .swarm
        .get()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .store
        .task_sidebar(&workspaces, &request)
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn query(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::Request>,
) -> Result<Json<client::Response>, StatusCode> {
    if !crate::http::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    request.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    // Registry removal hides the workspace without deleting its durable tasks.
    state.workspaces.directory(&request.workspace_id)?;
    if !crate::features::applies(&state.db, beale_swarm::FEATURE_ID, &request.workspace_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if !request.query.task_id.is_empty() {
        let exists: bool = state.db.with_connection(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM swarm_task_records WHERE workspace_id=?1 AND id=?2)",
            beale_storage::rusqlite::params![request.workspace_id,request.query.task_id], |row|row.get(0))?))
            .map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
        if !exists {
            return Err(StatusCode::NOT_FOUND);
        }
    }
    let service = state.swarm.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = service
        .task_query(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response
        .validate(&request)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(response))
}

pub(crate) async fn change_compute(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::compute::Change>,
) -> Result<Json<client::compute::Changed>, (StatusCode, Json<client::operator::Rejected>)> {
    let reject = |code, uncommitted| {
        (
            code,
            Json(client::operator::Rejected {
                version: client::VERSION,
                operation_id: request.operation_id.clone(),
                uncommitted,
            }),
        )
    };
    authorize_workspace(&state, &headers, &request.workspace_id)
        .map_err(|code| reject(code, false))?;
    request
        .validate()
        .map_err(|_| reject(StatusCode::BAD_REQUEST, false))?;
    let service = state
        .swarm
        .get()
        .ok_or_else(|| reject(StatusCode::SERVICE_UNAVAILABLE, false))?;
    service
        .change_task_compute(&request)
        .await
        .map(Json)
        .map_err(|_| {
            reject(
                StatusCode::CONFLICT,
                matches!(
                    service.compute_change_exists(&request.workspace_id, &request.operation_id),
                    Ok(false)
                ),
            )
        })
}

pub(crate) async fn cancel(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::cancel::Request>,
) -> Result<Json<client::cancel::Cancelled>, (StatusCode, Json<client::operator::Rejected>)> {
    let reject = |code, uncommitted| {
        (
            code,
            Json(client::operator::Rejected {
                version: client::VERSION,
                operation_id: request.operation_id.clone(),
                uncommitted,
            }),
        )
    };
    authorize_workspace(&state, &headers, &request.workspace_id)
        .map_err(|code| reject(code, false))?;
    request
        .validate()
        .map_err(|_| reject(StatusCode::BAD_REQUEST, false))?;
    let service = state
        .swarm
        .get()
        .ok_or_else(|| reject(StatusCode::SERVICE_UNAVAILABLE, false))?;
    service.cancel_task(&request).await.map(Json).map_err(|_| {
        reject(
            StatusCode::CONFLICT,
            matches!(
                service.task_cancellation_exists(&request.workspace_id, &request.operation_id),
                Ok(false)
            ),
        )
    })
}

pub(crate) async fn abandon(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::abandon::Request>,
) -> Result<Json<client::abandon::Abandoned>, (StatusCode, Json<client::operator::Rejected>)> {
    let reject = |code, uncommitted| {
        (
            code,
            Json(client::operator::Rejected {
                version: client::VERSION,
                operation_id: request.operation_id.clone(),
                uncommitted,
            }),
        )
    };
    authorize_workspace(&state, &headers, &request.workspace_id)
        .map_err(|code| reject(code, false))?;
    request
        .validate()
        .map_err(|_| reject(StatusCode::BAD_REQUEST, false))?;
    let service = state
        .swarm
        .get()
        .ok_or_else(|| reject(StatusCode::SERVICE_UNAVAILABLE, false))?;
    service.abandon_task(&request).await.map(Json).map_err(|_| {
        reject(
            StatusCode::CONFLICT,
            matches!(
                service.task_abandonment_exists(&request.workspace_id, &request.operation_id),
                Ok(false)
            ),
        )
    })
}

pub(crate) async fn requeue(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<client::requeue::Request>,
) -> Result<Json<client::requeue::Requeued>, (StatusCode, Json<client::operator::Rejected>)> {
    let reject = |code, uncommitted| {
        (
            code,
            Json(client::operator::Rejected {
                version: client::VERSION,
                operation_id: request.operation_id.clone(),
                uncommitted,
            }),
        )
    };
    authorize_workspace(&state, &headers, &request.workspace_id)
        .map_err(|code| reject(code, false))?;
    request
        .validate()
        .map_err(|_| reject(StatusCode::BAD_REQUEST, false))?;
    let service = state
        .swarm
        .get()
        .ok_or_else(|| reject(StatusCode::SERVICE_UNAVAILABLE, false))?;
    service.requeue_task(&request).await.map(Json).map_err(|_| {
        reject(
            StatusCode::CONFLICT,
            matches!(
                service.task_requeue_exists(&request.workspace_id, &request.operation_id),
                Ok(false)
            ),
        )
    })
}
