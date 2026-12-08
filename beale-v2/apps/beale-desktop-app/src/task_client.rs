use beale_contracts::swarm::execution;
use beale_contracts::swarm::objects;
use beale_contracts::swarm::tasks::client::{self, Request, Response};

pub(crate) async fn execution(request: &execution::Request) -> Result<execution::Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client_with_timeout(
        std::time::Duration::from_secs(45),
    )
    .await?;
    let response = http
        .post(format!("{base}{}", execution::PATH))
        .bearer_auth(token)
        .json(request)
        .timeout(std::time::Duration::from_secs(45))
        .send()
        .await
        .map_err(|_| "Could not refresh Swarm execution".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some("application/json")
    {
        return Err("Swarm execution is unavailable".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, execution::MAX_BYTES).await?;
    let snapshot: execution::Response = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid Swarm execution response".to_owned())?;
    snapshot.validate(request).map_err(str::to_owned)?;
    Ok(snapshot)
}

pub(crate) async fn object_counts(request: &objects::Request) -> Result<objects::Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", objects::PATH))
        .bearer_auth(token)
        .json(request)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not refresh Swarm object counts".to_owned())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("Swarm object counts are unavailable".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, objects::MAX_BYTES).await?;
    let counts: objects::Response =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Swarm object counts".to_owned())?;
    counts.validate(request).map_err(str::to_owned)?;
    Ok(counts)
}

pub(crate) struct SubmitError {
    pub message: String,
    pub uncommitted: bool,
}
impl From<String> for SubmitError {
    fn from(message: String) -> Self {
        Self {
            message,
            uncommitted: false,
        }
    }
}
pub(crate) async fn submit(
    request: &client::operator::Submit,
) -> Result<client::operator::Submitted, SubmitError> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::operator::SUBMIT_PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| "Connection interrupted. Retry uses the same task request.".to_owned())?;
    let status = response.status();
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err("Unexpected response. Retry the same task request."
            .to_owned()
            .into());
    }
    let bytes =
        crate::fleet_connection::read_limited(response, client::operator::MAX_BYTES).await?;
    if status != reqwest::StatusCode::OK {
        let uncommitted = serde_json::from_slice::<client::operator::Rejected>(&bytes)
            .ok()
            .is_some_and(|error| {
                error.version == client::VERSION
                    && error.operation_id == request.operation_id
                    && error.uncommitted
            });
        return Err(SubmitError {
            uncommitted,
            message: if uncommitted {
                "Task was not saved. Check the plan and retry."
            } else {
                "Could not confirm task creation. Retry to reconcile the same request."
            }
            .into(),
        });
    }
    let response: client::operator::Submitted = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid task response. Retry the same request.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}

pub(crate) async fn sidebar(
    request: &client::sidebar::Request,
) -> Result<client::sidebar::Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::sidebar::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| "Could not refresh tasks.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some("application/json")
    {
        return Err("Tasks are unavailable. Retry to refresh.".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::sidebar::MAX_BYTES).await?;
    let response: client::sidebar::Response =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid task summary response.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}

pub(crate) async fn fetch(request: &Request) -> Result<Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| "Could not reach the app server. Retry to refresh tasks.".to_owned())?;
    match response.status() {
        reqwest::StatusCode::OK => {}
        reqwest::StatusCode::FORBIDDEN => {
            return Err("Swarm is not enabled for this workspace.".into());
        }
        reqwest::StatusCode::NOT_FOUND => {
            return Err("The workspace or task is no longer available.".into());
        }
        _ => return Err("Could not load tasks. Retry to refresh.".into()),
    }
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some("application/json")
    {
        return Err("Invalid task response format.".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::MAX_RESPONSE_BYTES).await?;
    decode(&bytes, request)
}

pub(crate) fn decode(bytes: &[u8], request: &Request) -> Result<Response, String> {
    if bytes.len() > client::MAX_RESPONSE_BYTES {
        return Err("Task response is too large.".into());
    }
    let response: Response =
        serde_json::from_slice(bytes).map_err(|_| "Invalid task response.".to_owned())?;
    response
        .validate(request)
        .map_err(|_| "Invalid task response ownership or page.".to_owned())?;
    Ok(response)
}

pub(crate) async fn change_compute(
    request: &client::compute::Change,
) -> Result<client::compute::Changed, SubmitError> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::compute::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| {
            "Connection interrupted. Retry to confirm the same compute change.".to_owned()
        })?;
    let status = response.status();
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err("Could not confirm compute change. Retry the same request."
            .to_owned()
            .into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::MAX_REQUEST_BYTES).await?;
    if status != reqwest::StatusCode::OK {
        let uncommitted = serde_json::from_slice::<client::operator::Rejected>(&bytes)
            .ok()
            .is_some_and(|r| {
                r.version == client::VERSION
                    && r.operation_id == request.operation_id
                    && r.uncommitted
            });
        return Err(SubmitError {uncommitted,message:if uncommitted {"Compute was not changed. Refresh: the task may have started or the cluster may no longer be eligible."} else {"Could not confirm compute change. Retry the same request."}.into()});
    }
    let response: client::compute::Changed = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid compute change response.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}

pub(crate) async fn cancel(
    request: &client::cancel::Request,
) -> Result<client::cancel::Cancelled, SubmitError> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::cancel::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| {
            "Connection interrupted. Retry to confirm the same cancellation.".to_owned()
        })?;
    let status = response.status();
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err("Could not confirm cancellation. Retry the same request."
            .to_owned()
            .into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::MAX_REQUEST_BYTES).await?;
    if status != reqwest::StatusCode::OK {
        let uncommitted = serde_json::from_slice::<client::operator::Rejected>(&bytes)
            .ok()
            .is_some_and(|r| {
                r.version == client::VERSION
                    && r.operation_id == request.operation_id
                    && r.uncommitted
            });
        return Err(SubmitError {
            uncommitted,
            message: if uncommitted {
                "Task was not cancelled. Refresh: it may have changed or started execution."
            } else {
                "Could not confirm cancellation. Retry the same request."
            }
            .into(),
        });
    }
    let response: client::cancel::Cancelled = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid cancellation response. Retry the same request.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}

pub(crate) async fn requeue(
    request: &client::requeue::Request,
) -> Result<client::requeue::Requeued, SubmitError> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::requeue::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| "Connection interrupted. Retry to confirm the same requeue.".to_owned())?;
    let status = response.status();
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err("Could not confirm requeue. Retry the same request."
            .to_owned()
            .into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::MAX_REQUEST_BYTES).await?;
    if status != reqwest::StatusCode::OK {
        let uncommitted = serde_json::from_slice::<client::operator::Rejected>(&bytes)
            .ok()
            .is_some_and(|r| {
                r.version == client::VERSION
                    && r.operation_id == request.operation_id
                    && r.uncommitted
            });
        return Err(SubmitError {
            uncommitted,
            message: if uncommitted {
                "Task was not requeued. Refresh: it may have changed or previous execution may still need reconciliation."
            } else {
                "Could not confirm requeue. Retry the same request."
            }
            .into(),
        });
    }
    let response: client::requeue::Requeued = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid requeue response. Retry the same request.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}

pub(crate) async fn abandon(
    request: &client::abandon::Request,
) -> Result<client::abandon::Abandoned, SubmitError> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", client::abandon::PATH))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| "Connection interrupted. Retry to confirm the same abandon.".to_owned())?;
    let status = response.status();
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err("Could not confirm abandon. Retry the same request."
            .to_owned()
            .into());
    }
    let bytes = crate::fleet_connection::read_limited(response, client::MAX_REQUEST_BYTES).await?;
    if status != reqwest::StatusCode::OK {
        let uncommitted = serde_json::from_slice::<client::operator::Rejected>(&bytes)
            .ok()
            .is_some_and(|r| {
                r.version == client::VERSION
                    && r.operation_id == request.operation_id
                    && r.uncommitted
            });
        return Err(SubmitError {
            uncommitted,
            message: if uncommitted {
                "Execution was not abandoned. Refresh: it may have finished or resumed."
            } else {
                "Could not confirm abandon. Retry the same request."
            }
            .into(),
        });
    }
    let response: client::abandon::Abandoned = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid abandon response. Retry the same request.".to_owned())?;
    response.validate(request).map_err(str::to_owned)?;
    Ok(response)
}
