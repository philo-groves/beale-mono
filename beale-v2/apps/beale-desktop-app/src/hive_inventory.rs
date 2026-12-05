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
    let build = mutation.as_ref().is_some_and(|mutation| {
        matches!(
            &mutation.edit,
            Edit::SaveContainer(container) if container.dockerfile.is_some()
        )
    });
    let request = match mutation {
        Some(mutation) => client
            .post(format!("{base}{INVENTORY_EDIT_PATH}"))
            .json(&mutation),
        None => client.get(format!("{base}{INVENTORY_PATH}")),
    };
    let request = if build {
        request.timeout(std::time::Duration::from_secs(620))
    } else {
        request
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

/// Build the exact submitted Dockerfile on every selected owner before any
/// inventory copy is changed. Each owner repeats this check at its write route.
pub(crate) async fn validate_dockerfile_hosts(container: &Container) -> Result<(), String> {
    use beale_contracts::compute::{
        DOCKERFILE_VALIDATE_PATH, DockerfileValidationResponse, PEER_DOCKERFILE_VALIDATE_PATH,
    };
    if container.dockerfile.is_none() {
        return Ok(());
    }
    for host in container.host_ids() {
        let (client, base, token, peer) = if host == LOCAL_HOST {
            let (client, base, token) = crate::fleet_connection::local_fleet_client().await?;
            (client, base, token, false)
        } else {
            crate::fleet_connection::container_sync_client(host).await?
        };
        let path = if peer {
            PEER_DOCKERFILE_VALIDATE_PATH
        } else {
            DOCKERFILE_VALIDATE_PATH
        };
        let response = client
            .post(format!("{base}{path}"))
            .bearer_auth(token)
            .timeout(std::time::Duration::from_secs(620))
            .json(container)
            .send()
            .await
            .map_err(|_| {
                format!("Could not complete the Dockerfile build check on app server {host}.")
            })?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(format!(
                "App server {host} needs the current Beale version to test Dockerfiles."
            ));
        }
        let status = response.status();
        if status != reqwest::StatusCode::OK && status != reqwest::StatusCode::UNPROCESSABLE_ENTITY
        {
            return Err(format!("App server {host} could not test the Dockerfile."));
        }
        let result: DockerfileValidationResponse =
            serde_json::from_slice(&crate::fleet_connection::read_limited(response, 4096).await?)
                .map_err(|_| {
                format!("App server {host} returned an invalid Dockerfile build result.")
            })?;
        if !result.valid || status != reqwest::StatusCode::OK {
            return Err(format!(
                "Dockerfile build failed on app server {host}: {}",
                result.message
            ));
        }
    }
    Ok(())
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
            .find(|container| container.id == id)
            .map(|container| {
                container
                    .host_ids()
                    .into_iter()
                    .filter(|host| *host != LOCAL_HOST)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    match edit {
        Edit::SaveContainer(container) => {
            let mut steps = Vec::new();
            let selected = container.host_ids();
            for host in selected.iter().copied().filter(|host| *host != LOCAL_HOST) {
                steps.push(OwnerStep {
                    host: host.to_owned(),
                    edit: Edit::SaveContainer(Container {
                        host: LOCAL_HOST.to_owned(),
                        hosts: Vec::new(),
                        ..container.clone()
                    }),
                    required: true,
                });
            }
            for host in previous(container.id)
                .into_iter()
                .filter(|host| !selected.contains(&host.as_str()))
            {
                steps.push(OwnerStep {
                    host,
                    edit: Edit::RemoveContainer(container.id),
                    required: false,
                });
            }
            steps
        }
        Edit::RemoveContainer(id) => previous(*id)
            .into_iter()
            .map(|host| OwnerStep {
                host,
                edit: Edit::RemoveContainer(*id),
                required: false,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Applies one edit to another app server's inventory at its current revision.
pub(crate) async fn apply_on_owner(step: &OwnerStep) -> Result<(), String> {
    use beale_contracts::compute::*;
    const FAILED: &str = "Could not save the container on its app server.";
    let build =
        matches!(&step.edit, Edit::SaveContainer(container) if container.dockerfile.is_some());
    let (mut client, mut base, mut token, peer_sync) =
        crate::fleet_connection::container_sync_client(&step.host)
            .await
            .map_err(|error| {
                if error == crate::fleet_connection::NEEDS_PAIRING {
                    error
                } else {
                    "The container's app server is unavailable.".to_owned()
                }
            })?;
    if peer_sync {
        let response = client
            .post(format!("{base}{PEER_CONTAINER_SYNC_PATH}"))
            .bearer_auth(&token)
            .timeout(if build {
                std::time::Duration::from_secs(620)
            } else {
                std::time::Duration::from_secs(5)
            })
            .json(&step.edit)
            .send()
            .await
            .map_err(|_| FAILED.to_owned())?;
        match response.status() {
            reqwest::StatusCode::OK => return Ok(()),
            reqwest::StatusCode::BAD_REQUEST => {
                return Err("The container's app server rejected this definition.".into());
            }
            reqwest::StatusCode::FORBIDDEN => {
                // An older operator-managed copy can still be updated with
                // its paired Desktop connection.
                (client, base, token) = crate::fleet_connection::fleet_client(&step.host).await?;
            }
            _ => return Err(FAILED.into()),
        }
    }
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
            .timeout(if build {
                std::time::Duration::from_secs(620)
            } else {
                std::time::Duration::from_secs(5)
            })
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
            hosts: Vec::new(),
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
        // Save the new owner before retiring the old one.
        let moved = container(1, "server-other");
        let steps = owner_steps(&inventory, &Edit::SaveContainer(moved));
        assert_eq!(steps.len(), 2);
        assert_eq!(
            (steps[0].host.as_str(), steps[0].required),
            ("server-other", true)
        );
        assert_eq!(
            (steps[1].host.as_str(), steps[1].required),
            ("server-example", false)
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

    #[test]
    fn custom_dockerfile_is_sent_to_every_selected_app_server() {
        let source = "FROM example.test/research:1\nRUN echo example";
        let mut shared = container(3, LOCAL_HOST);
        shared.hosts = vec![LOCAL_HOST.into(), "server-a".into(), "server-b".into()];
        shared.image = beale_contracts::compute::dockerfile_image(shared.id, source);
        shared.dockerfile = Some(source.into());
        let steps = owner_steps(&Inventory::default(), &Edit::SaveContainer(shared.clone()));
        assert_eq!(steps.len(), 2);
        for (step, host) in steps.iter().zip(["server-a", "server-b"]) {
            assert_eq!(step.host, host);
            assert!(step.required);
            let Edit::SaveContainer(replica) = &step.edit else {
                panic!("expected replica")
            };
            assert_eq!(replica.id, shared.id);
            assert_eq!(replica.host, LOCAL_HOST);
            assert!(replica.hosts.is_empty());
            assert_eq!(replica.dockerfile.as_deref(), Some(source));
            assert_eq!(replica.image, shared.image);
        }
    }
}
