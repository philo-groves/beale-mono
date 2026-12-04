//! App-server-owned Hive inventory contracts.
pub(crate) use beale_contracts::compute::{
    Cluster, Container, ContainerEngine, Edit, Inventory, LOCAL_HOST, LOCAL_ONLY, Member, MemberId,
    WorkspaceScope,
};

pub(crate) async fn request(
    mutation: Option<beale_contracts::compute::Mutation>,
) -> Result<beale_contracts::compute::Snapshot, String> {
    use beale_contracts::compute::*;
    let (client, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let request = match mutation {
        Some(mutation) => client
            .post(format!("{base}{INVENTORY_EDIT_PATH}"))
            .json(&mutation),
        None => client.get(format!("{base}{INVENTORY_PATH}")),
    };
    let response = request
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach the app server.".to_owned())?;
    if response.status() == reqwest::StatusCode::CONFLICT {
        return Err("Inventory changed. Reopen this view before saving again.".into());
    }
    if response.status() == reqwest::StatusCode::BAD_REQUEST {
        return Err("The app server rejected this inventory edit.".into());
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err("Could not load or save Hive inventory.".into());
    }
    serde_json::from_slice(
        &crate::fleet_connection::read_limited(response, MAX_INVENTORY_BYTES + 1024).await?,
    )
    .map_err(|_| "Invalid Hive inventory response.".into())
}

/// A step taken on another app server before the local inventory edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnerStep {
    pub(crate) host: String,
    pub(crate) edit: Edit,
    /// A removal is attempted but never blocks the local edit: the host may
    /// be gone for good.
    pub(crate) required: bool,
}

/// An app server runs only the containers in its own inventory. A container
/// that names another host is therefore defined there first; the local copy
/// only refers to it for cluster membership.
pub(crate) fn owner_steps(inventory: &Inventory, edit: &Edit) -> Vec<OwnerStep> {
    let previous = |id| {
        inventory
            .containers
            .iter()
            .find(|container| container.id == id && container.host != LOCAL_HOST)
            .map(|container| container.host.clone())
    };
    match edit {
        Edit::SaveContainer(container) => {
            let mut steps = Vec::new();
            if let Some(host) = previous(container.id).filter(|host| *host != container.host) {
                steps.push(OwnerStep {
                    host,
                    edit: Edit::RemoveContainer(container.id),
                    required: false,
                });
            }
            if container.host != LOCAL_HOST {
                steps.push(OwnerStep {
                    host: container.host.clone(),
                    edit: Edit::SaveContainer(Container {
                        host: LOCAL_HOST.to_owned(),
                        ..container.clone()
                    }),
                    required: true,
                });
            }
            steps
        }
        Edit::RemoveContainer(id) => previous(*id)
            .map(|host| OwnerStep {
                host,
                edit: Edit::RemoveContainer(*id),
                required: false,
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Applies one edit to another app server's inventory at its current revision.
pub(crate) async fn apply_on_owner(step: &OwnerStep) -> Result<(), String> {
    use beale_contracts::compute::*;
    const FAILED: &str = "Could not save the container on its app server.";
    let (client, base, token) = crate::fleet_connection::fleet_client(&step.host)
        .await
        .map_err(|error| {
            if error == crate::fleet_connection::NEEDS_PAIRING {
                error
            } else {
                "The container's app server is unavailable.".to_owned()
            }
        })?;
    // A concurrent edit there only moves the revision; read it again once.
    for _ in 0..2 {
        let response = client
            .get(format!("{base}{INVENTORY_PATH}"))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|_| FAILED.to_owned())?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(FAILED.into());
        }
        let current: Snapshot = serde_json::from_slice(
            &crate::fleet_connection::read_limited(response, MAX_INVENTORY_BYTES + 1024).await?,
        )
        .map_err(|_| FAILED.to_owned())?;
        let response = client
            .post(format!("{base}{INVENTORY_EDIT_PATH}"))
            .bearer_auth(&token)
            .json(&Mutation {
                expected_revision: current.revision,
                edit: step.edit.clone(),
            })
            .send()
            .await
            .map_err(|_| FAILED.to_owned())?;
        match response.status() {
            reqwest::StatusCode::OK => return Ok(()),
            reqwest::StatusCode::CONFLICT => continue,
            reqwest::StatusCode::BAD_REQUEST => {
                return Err("The container's app server rejected this definition.".into());
            }
            _ => return Err(FAILED.into()),
        }
    }
    Err(FAILED.into())
}

pub(crate) async fn draft_dockerfile_stream(
    instructions: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    mut progress: impl FnMut(beale_contracts::compute::DockerfileDraftEvent),
) -> Result<String, String> {
    use beale_contracts::compute::{
        DOCKERFILE_DRAFT_STREAM_CONTENT_TYPE, DOCKERFILE_DRAFT_STREAM_PATH, DockerfileDraftEvent,
        DockerfileDraftRequest,
    };
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address.".to_owned())?;
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(2))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize Dockerfile draft connection.".to_owned())?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let mut response = tokio::select! {
        response = client
            .post(format!("http://{addr}{DOCKERFILE_DRAFT_STREAM_PATH}"))
            .bearer_auth(token)
            .json(&DockerfileDraftRequest { instructions })
            .send() => response.map_err(|_| "Could not reach the app server.".to_owned())?,
        _ = &mut cancel => return Err("Dockerfile generation canceled.".into()),
    };
    if response.status() != reqwest::StatusCode::OK {
        return Err(
            "Could not draft a Dockerfile. Check the default model and instructions.".into(),
        );
    }
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some(DOCKERFILE_DRAFT_STREAM_CONTENT_TYPE)
    {
        return Err("Invalid Dockerfile draft stream.".into());
    }
    let mut pending = Vec::new();
    let mut received = 0usize;
    loop {
        let chunk = tokio::select! {
            chunk = response.chunk() => chunk.map_err(|_| "Dockerfile generation was interrupted.".to_owned())?,
            _ = &mut cancel => return Err("Dockerfile generation canceled.".into()),
        };
        let Some(chunk) = chunk else {
            break;
        };
        received += chunk.len();
        if received > 1024 * 1024 {
            return Err("Dockerfile draft stream is too large.".into());
        }
        pending.extend_from_slice(&chunk);
        while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            if end > beale_contracts::compute::MAX_DOCKERFILE_DRAFT_EVENT_BYTES {
                return Err("Dockerfile draft event is too large.".into());
            }
            let event: DockerfileDraftEvent = serde_json::from_slice(&pending[..end])
                .map_err(|_| "Invalid Dockerfile draft event.".to_owned())?;
            pending.drain(..=end);
            match event {
                DockerfileDraftEvent::Completed { dockerfile } => {
                    beale_contracts::compute::validate_dockerfile(&dockerfile)
                        .map_err(|_| "Invalid Dockerfile draft response.".to_owned())?;
                    return Ok(dockerfile);
                }
                DockerfileDraftEvent::Failed { message } => return Err(message),
                event => progress(event),
            }
        }
        if pending.len() > beale_contracts::compute::MAX_DOCKERFILE_DRAFT_EVENT_BYTES {
            return Err("Dockerfile draft event is too large.".into());
        }
    }
    Err("Dockerfile generation ended before completion.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn container(id: u128, host: &str) -> Container {
        Container {
            id: uuid::Uuid::from_u128(id),
            name: "Example container".into(),
            engine: ContainerEngine::Docker,
            host: host.into(),
            image: "example.test/research:1".into(),
            dockerfile: None,
            allow_auto_scaling: false,
            max_concurrent_agents: 1,
        }
    }
    #[test]
    fn remote_container_edits_go_to_the_owning_app_server_first() {
        let remote = container(1, "server-example");
        let local = container(2, LOCAL_HOST);
        let inventory = Inventory {
            clusters: vec![],
            containers: vec![remote.clone(), local.clone()],
        };
        // Local containers and clusters are edited only here.
        assert!(owner_steps(&inventory, &Edit::SaveContainer(local.clone())).is_empty());
        assert!(owner_steps(&inventory, &Edit::RemoveContainer(local.id)).is_empty());
        // The owner stores the definition as its own.
        let steps = owner_steps(&inventory, &Edit::SaveContainer(remote.clone()));
        assert_eq!(
            steps,
            [OwnerStep {
                host: "server-example".into(),
                edit: Edit::SaveContainer(container(1, LOCAL_HOST)),
                required: true,
            }]
        );
        // Moving a container retires it on the previous host without
        // depending on that host being reachable.
        let moved = container(1, "server-other");
        let steps = owner_steps(&inventory, &Edit::SaveContainer(moved));
        assert_eq!(steps.len(), 2);
        assert_eq!(
            (steps[0].host.as_str(), steps[0].required),
            ("server-example", false)
        );
        assert_eq!(
            (steps[1].host.as_str(), steps[1].required),
            ("server-other", true)
        );
        let steps = owner_steps(&inventory, &Edit::RemoveContainer(remote.id));
        assert_eq!(
            steps,
            [OwnerStep {
                host: "server-example".into(),
                edit: Edit::RemoveContainer(remote.id),
                required: false,
            }]
        );
    }
}
