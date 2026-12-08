use beale_contracts::swarm::activity;
use beale_contracts::swarm::board;
use beale_contracts::swarm::execution;
use beale_contracts::swarm::objects;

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

pub(crate) async fn board(request: &board::Request) -> Result<board::Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", board::PATH))
        .bearer_auth(token)
        .json(request)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not refresh Swarm messages".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some("application/json")
    {
        return Err("Swarm messages are unavailable".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, board::MAX_BYTES).await?;
    let page: board::Response =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Swarm messages response".to_owned())?;
    page.validate(request).map_err(str::to_owned)?;
    Ok(page)
}

pub(crate) async fn activity(request: &activity::Request) -> Result<activity::Response, String> {
    request.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = http
        .post(format!("{base}{}", activity::PATH))
        .bearer_auth(token)
        .json(request)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not refresh orchestrator activity".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some("application/json")
    {
        return Err("Orchestrator activity is unavailable".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, activity::MAX_BYTES).await?;
    let page: activity::Response = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid orchestrator activity response".to_owned())?;
    page.validate(request).map_err(str::to_owned)?;
    Ok(page)
}
