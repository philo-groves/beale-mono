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

async fn remote_containers(host: &str) -> Result<Vec<Container>, String> {
    let (client, base, token, peer) = crate::fleet_connection::container_sync_client(host).await?;
    let containers = match read_remote_containers(&client, &base, &token, peer).await {
        Ok(containers) => containers,
        Err(peer_error) if peer => {
            // A paired Desktop can still read a host whose peer route is unavailable.
            let Ok((client, base, token)) = crate::fleet_connection::fleet_client(host).await
            else {
                return Err(peer_error);
            };
            read_remote_containers(&client, &base, &token, false).await?
        }
        Err(error) => return Err(error),
    };
    Ok(normalize_remote_containers(host, containers))
}

async fn read_remote_containers(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    peer: bool,
) -> Result<Vec<Container>, String> {
    use beale_contracts::compute::{
        INVENTORY_PATH, MAX_INVENTORY_BYTES, PEER_CONTAINER_LIST_PATH, Snapshot,
    };
    let path = if peer {
        PEER_CONTAINER_LIST_PATH
    } else {
        INVENTORY_PATH
    };
    let response = client
        .get(format!("{base}{path}"))
        .bearer_auth(token)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not load remote containers.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("Remote container inventory is unavailable.".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, MAX_INVENTORY_BYTES + 1024).await?;
    let containers: Vec<Container> = if peer {
        serde_json::from_slice(&bytes)
            .map_err(|_| "Invalid remote container inventory.".to_owned())?
    } else {
        serde_json::from_slice::<Snapshot>(&bytes)
            .map_err(|_| "Invalid remote container inventory.".to_owned())?
            .inventory
            .containers
    };
    Ok(containers)
}

fn normalize_remote_containers(host: &str, containers: Vec<Container>) -> Vec<Container> {
    containers
        .into_iter()
        .filter(|container| container.host_ids().contains(&LOCAL_HOST))
        .map(|mut container| {
            container.host = host.to_owned();
            container.hosts.clear();
            container
        })
        .collect()
}

/// Keep the origin's cluster catalog aligned with definitions owned by Hive
/// peers. A failed peer read leaves its last known references in place.
pub(crate) async fn refresh_catalog(
    mut snapshot: beale_contracts::compute::Snapshot,
) -> (beale_contracts::compute::Snapshot, usize) {
    use beale_contracts::compute::Mutation;
    let hosts = crate::fleet_connection::container_host_ids()
        .await
        .unwrap_or_default();
    let reads =
        futures_util::future::join_all(hosts.iter().map(|host| remote_containers(host))).await;
    let mut unavailable_hosts = 0;
    for (host, result) in hosts.iter().zip(reads) {
        let Ok(containers) = result else {
            unavailable_hosts += 1;
            continue;
        };
        let mut host_failed = false;
        for edit in catalog_edits(&snapshot.inventory, host, &containers) {
            let mut applied = false;
            for _ in 0..2 {
                let mutation = Mutation {
                    expected_revision: snapshot.revision,
                    edit: edit.clone(),
                };
                match request(Some(mutation)).await {
                    Ok(updated) => {
                        snapshot = updated;
                        applied = true;
                        break;
                    }
                    Err(_) => {
                        if let Ok(current) = request(None).await {
                            snapshot = current;
                        } else {
                            break;
                        }
                    }
                }
            }
            host_failed |= !applied;
        }
        unavailable_hosts += usize::from(host_failed);
    }
    (snapshot, unavailable_hosts)
}

fn catalog_edits(inventory: &Inventory, host: &str, containers: &[Container]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for container in containers {
        match inventory
            .containers
            .iter()
            .find(|item| item.id == container.id)
        {
            None => edits.push(Edit::SaveContainer(container.clone())),
            Some(existing)
                if existing.host == host && existing.hosts.is_empty() && existing != container =>
            {
                edits.push(Edit::SaveContainer(container.clone()));
            }
            _ => {}
        }
    }
    for existing in &inventory.containers {
        if existing.host == host
            && existing.hosts.is_empty()
            && !containers.iter().any(|item| item.id == existing.id)
        {
            edits.push(Edit::RemoveContainer(existing.id));
        }
    }
    edits
}

/// Build the submitted Dockerfile on its owning app server before saving.
pub(crate) struct DockerfileBuildFailure {
    pub(crate) message: String,
    pub(crate) diagnostic: String,
    pub(crate) repairable: bool,
}

impl From<String> for DockerfileBuildFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            diagnostic: String::new(),
            repairable: false,
        }
    }
}

pub(crate) async fn validate_dockerfile_hosts(
    container: &Container,
) -> Result<(), DockerfileBuildFailure> {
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
            )
            .into());
        }
        let status = response.status();
        if status != reqwest::StatusCode::OK && status != reqwest::StatusCode::UNPROCESSABLE_ENTITY
        {
            return Err(format!("App server {host} could not test the Dockerfile.").into());
        }
        let result: DockerfileValidationResponse =
            serde_json::from_slice(&crate::fleet_connection::read_limited(response, 4096).await?)
                .map_err(|_| {
                format!("App server {host} returned an invalid Dockerfile build result.")
            })?;
        if !result.valid || status != reqwest::StatusCode::OK {
            return Err(DockerfileBuildFailure {
                message: format!(
                    "Dockerfile build failed on app server {host}: {}",
                    result.message
                ),
                diagnostic: result.diagnostic,
                repairable: result.repairable,
            });
        }
    }
    Ok(())
}

pub(crate) async fn repair_dockerfile(
    instructions: &str,
    dockerfile: &str,
    diagnostic: &str,
) -> Result<String, String> {
    use beale_contracts::compute::{
        DOCKERFILE_REPAIR_PATH, DockerfileRepairRequest, DockerfileRepairResponse,
    };
    let (client, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let response = client
        .post(format!("{base}{DOCKERFILE_REPAIR_PATH}"))
        .bearer_auth(token)
        .timeout(std::time::Duration::from_secs(100))
        .json(&DockerfileRepairRequest {
            instructions: instructions.to_owned(),
            dockerfile: dockerfile.to_owned(),
            diagnostic: diagnostic.to_owned(),
        })
        .send()
        .await
        .map_err(|_| "Could not reach the app server for Dockerfile repair.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(
            "Could not repair the Dockerfile. Review the generated source manually.".into(),
        );
    }
    let result: DockerfileRepairResponse = serde_json::from_slice(
        &crate::fleet_connection::read_limited(
            response,
            beale_contracts::compute::MAX_DOCKERFILE_BYTES + 1024,
        )
        .await?,
    )
    .map_err(|_| "Invalid Dockerfile repair response.".to_owned())?;
    beale_contracts::compute::validate_dockerfile(&result.dockerfile)
        .map_err(|_| "Invalid repaired Dockerfile.".to_owned())?;
    Ok(result.dockerfile)
}

/// A generated draft may be revised four times. A successful revision is returned
/// to the editor for review; this function never persists the candidate.
const MAX_AUTOMATIC_DOCKERFILE_REVISIONS: usize = 4;

pub(crate) async fn validate_or_repair<V, VF, R, RF>(
    mut candidate: Container,
    instructions: Option<String>,
    mut validate: V,
    mut repair: R,
) -> Result<Option<String>, (String, Option<String>)>
where
    V: FnMut(Container) -> VF,
    VF: std::future::Future<Output = Result<(), DockerfileBuildFailure>>,
    R: FnMut(String, String, String) -> RF,
    RF: std::future::Future<Output = Result<String, String>>,
{
    let mut repaired = false;
    let mut seen = std::collections::HashSet::new();
    if let Some(source) = candidate.dockerfile.as_deref() {
        seen.insert(source.to_owned());
    }
    for attempt in 0..=MAX_AUTOMATIC_DOCKERFILE_REVISIONS {
        match validate(candidate.clone()).await {
            Ok(()) => return Ok(repaired.then(|| candidate.dockerfile.unwrap_or_default())),
            Err(failure) => {
                let Some(instructions) = instructions
                    .as_deref()
                    .filter(|_| failure.repairable && attempt < MAX_AUTOMATIC_DOCKERFILE_REVISIONS)
                else {
                    let message = if repaired {
                        let unit = if attempt == 1 {
                            "revision"
                        } else {
                            "revisions"
                        };
                        format!(
                            "Automatic Dockerfile repair did not pass after {attempt} {unit}. {}",
                            failure.message
                        )
                    } else {
                        failure.message
                    };
                    return Err((
                        message,
                        repaired.then(|| candidate.dockerfile.unwrap_or_default()),
                    ));
                };
                let source = candidate.dockerfile.as_deref().unwrap_or_default();
                let next = repair(
                    instructions.to_owned(),
                    source.to_owned(),
                    failure.diagnostic,
                )
                .await
                .map_err(|message| {
                    (
                        format!("{} {message}", failure.message),
                        repaired.then(|| source.to_owned()),
                    )
                })?;
                beale_contracts::compute::validate_dockerfile(&next).map_err(|_| {
                    (
                        "The repaired Dockerfile is invalid.".to_owned(),
                        repaired.then(|| source.to_owned()),
                    )
                })?;
                if !seen.insert(next.clone()) {
                    return Err((
                        format!(
                            "Automatic Dockerfile repair repeated an earlier draft. {}",
                            failure.message
                        ),
                        Some(source.to_owned()),
                    ));
                }
                candidate.image = beale_contracts::compute::dockerfile_image(candidate.id, &next);
                candidate.dockerfile = Some(next);
                repaired = true;
            }
        }
    }
    unreachable!("the last validation returns")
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
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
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
    fn remote_catalog_adds_updates_and_prunes_only_that_hosts_references() {
        let mut inventory = Inventory {
            clusters: Vec::new(),
            containers: vec![
                container(1, LOCAL_HOST),
                container(2, "server-example"),
                container(3, "server-example"),
                container(4, "other-example"),
            ],
        };
        let mut updated = container(2, "server-example");
        updated.name = "Updated example container".into();
        let discovered = container(5, "server-example");
        assert_eq!(
            catalog_edits(
                &inventory,
                "server-example",
                &[updated.clone(), discovered.clone()]
            ),
            vec![
                Edit::SaveContainer(updated),
                Edit::SaveContainer(discovered),
                Edit::RemoveContainer(uuid::Uuid::from_u128(3)),
            ]
        );
        inventory.containers[2].hosts = vec!["server-example".into()];
        assert!(
            !catalog_edits(&inventory, "server-example", &[])
                .contains(&Edit::RemoveContainer(uuid::Uuid::from_u128(3)))
        );
    }

    #[test]
    fn remote_owned_containers_use_the_hive_host_id() {
        let owned = container(1, LOCAL_HOST);
        let foreign = container(2, "other-example");
        assert_eq!(
            normalize_remote_containers("server-example", vec![owned, foreign]),
            vec![container(1, "server-example")]
        );
    }

    #[tokio::test]
    async fn generated_dockerfile_is_retested_and_returned_for_review() {
        let original = "FROM example.test/base:1\nRUN false";
        let corrected = "FROM example.test/base:1\nRUN true";
        let mut candidate = container(3, LOCAL_HOST);
        candidate.dockerfile = Some(original.into());
        candidate.image = beale_contracts::compute::dockerfile_image(candidate.id, original);
        let validations = Arc::new(AtomicUsize::new(0));
        let repairs = Arc::new(AtomicUsize::new(0));
        let result = validate_or_repair(
            candidate,
            Some("Use a minimal example image".into()),
            {
                let validations = validations.clone();
                move |candidate| {
                    validations.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(
                            candidate.image,
                            beale_contracts::compute::dockerfile_image(
                                candidate.id,
                                candidate.dockerfile.as_deref().unwrap()
                            )
                        );
                        if candidate.dockerfile.as_deref() == Some(corrected) {
                            Ok(())
                        } else {
                            Err(DockerfileBuildFailure {
                                message: "Build failed".into(),
                                diagnostic: "Dockerfile line 2".into(),
                                repairable: true,
                            })
                        }
                    }
                }
            },
            {
                let repairs = repairs.clone();
                move |instructions, source, diagnostic| {
                    repairs.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(instructions, "Use a minimal example image");
                        assert_eq!(source, original);
                        assert_eq!(diagnostic, "Dockerfile line 2");
                        Ok(corrected.into())
                    }
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(result.as_deref(), Some(corrected));
        assert_eq!(validations.load(Ordering::SeqCst), 2);
        assert_eq!(repairs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn generated_dockerfile_stops_after_four_failed_repairs() {
        let mut candidate = container(4, LOCAL_HOST);
        candidate.dockerfile = Some("FROM example.test/base:1\nRUN false".into());
        let validations = Arc::new(AtomicUsize::new(0));
        let repairs = Arc::new(AtomicUsize::new(0));
        let result = validate_or_repair(
            candidate,
            Some("Use a minimal example image".into()),
            {
                let validations = validations.clone();
                move |_candidate| {
                    validations.fetch_add(1, Ordering::SeqCst);
                    async {
                        Err(DockerfileBuildFailure {
                            message: "Build failed".into(),
                            diagnostic: "Dockerfile line 2".into(),
                            repairable: true,
                        })
                    }
                }
            },
            {
                let repairs = repairs.clone();
                move |_instructions, source, _diagnostic| {
                    let attempt = repairs.fetch_add(1, Ordering::SeqCst);
                    async move { Ok(format!("{source}\nRUN echo attempt-{attempt}")) }
                }
            },
        )
        .await;
        assert_eq!(validations.load(Ordering::SeqCst), 5);
        assert_eq!(repairs.load(Ordering::SeqCst), 4);
        let (message, source) = result.unwrap_err();
        assert!(message.contains("after 4 revisions"));
        assert!(source.unwrap().contains("attempt-3"));
    }

    #[tokio::test]
    async fn generated_dockerfile_stops_when_repair_cycles() {
        let original = "FROM example.test/base:1\nRUN false";
        let alternate = "FROM example.test/base:1\nRUN exit 1";
        let mut candidate = container(5, LOCAL_HOST);
        candidate.dockerfile = Some(original.into());
        let repairs = Arc::new(AtomicUsize::new(0));
        let result = validate_or_repair(
            candidate,
            Some("Use a minimal example image".into()),
            |_candidate| async {
                Err(DockerfileBuildFailure {
                    message: "Build failed".into(),
                    diagnostic: "Dockerfile line 2".into(),
                    repairable: true,
                })
            },
            {
                let repairs = repairs.clone();
                move |_instructions, _source, _diagnostic| {
                    let attempt = repairs.fetch_add(1, Ordering::SeqCst);
                    async move { Ok(if attempt == 0 { alternate } else { original }.to_owned()) }
                }
            },
        )
        .await;
        assert_eq!(repairs.load(Ordering::SeqCst), 2);
        let (message, source) = result.unwrap_err();
        assert!(message.contains("repeated an earlier draft"));
        assert_eq!(source.as_deref(), Some(alternate));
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
