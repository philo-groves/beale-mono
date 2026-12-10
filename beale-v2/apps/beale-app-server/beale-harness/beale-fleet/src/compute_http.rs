use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use beale_contracts::compute::{
    self, Container, DockerfileValidationResponse, Edit, Mutation, Snapshot,
};
use beale_storage::{
    HostDatabase, fleet_coordination::FleetCoordinationStore, fleet_pairing::FleetPairingStore,
};
#[derive(Clone)]
struct Service {
    token: String,
    db: HostDatabase,
}
pub(super) fn router(token: String, db: HostDatabase) -> Router {
    Router::new()
        .route(compute::INVENTORY_PATH, get(read))
        .route(compute::INVENTORY_EDIT_PATH, post(edit))
        .route(compute::PEER_CONTAINER_SYNC_PATH, post(sync_container))
        .route(compute::PEER_CONTAINER_LIST_PATH, get(list_peer_containers))
        .route(compute::DOCKERFILE_VALIDATE_PATH, post(validate_dockerfile))
        .route(
            compute::PEER_DOCKERFILE_VALIDATE_PATH,
            post(validate_peer_dockerfile),
        )
        .layer(DefaultBodyLimit::max(compute::MAX_INVENTORY_BYTES))
        .with_state(Service { token, db })
}
fn authorize(s: &Service, h: &HeaderMap) -> Result<(), StatusCode> {
    super::http::operator(h, &s.token, &s.db)
}
async fn read(State(s): State<Service>, headers: HeaderMap) -> Result<Json<Snapshot>, StatusCode> {
    authorize(&s, &headers)?;
    s.db.compute_inventory()
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
async fn list_peer_containers(
    State(s): State<Service>,
    headers: HeaderMap,
) -> Result<Json<Vec<Container>>, StatusCode> {
    authorize_peer(&s, &headers)?;
    s.db.compute_inventory()
        .map(|snapshot| {
            Json(
                snapshot
                    .inventory
                    .containers
                    .into_iter()
                    .filter(|container| container.host_ids().contains(&compute::LOCAL_HOST))
                    .collect(),
            )
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
async fn edit(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(request): Json<Mutation>,
) -> Result<Json<Snapshot>, StatusCode> {
    authorize(&s, &headers)?;
    if let Edit::SaveContainer(container) = &request.edit
        && container.dockerfile.is_some()
        && container.host_ids().contains(&compute::LOCAL_HOST)
    {
        build_dockerfile(container)
            .await
            .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    }
    s.db.edit_compute_inventory(request).map(Json).map_err(|e| {
        if e.is::<beale_storage::compute::RevisionConflict>() {
            StatusCode::CONFLICT
        } else if e
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::InvalidInput)
        {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })
}

async fn sync_container(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(edit): Json<Edit>,
) -> Result<Json<Snapshot>, StatusCode> {
    let peer_id = authorize_peer(&s, &headers)?;
    match &edit {
        Edit::SaveContainer(container)
            if container.host == compute::LOCAL_HOST && container.hosts.is_empty() =>
        {
            if container.dockerfile.is_some() {
                build_dockerfile(container)
                    .await
                    .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
            }
        }
        Edit::RemoveContainer(_) => {}
        _ => return Err(StatusCode::FORBIDDEN),
    }
    s.db.sync_peer_container(&peer_id, edit)
        .map(Json)
        .map_err(|error| {
            match error
                .downcast_ref::<std::io::Error>()
                .map(std::io::Error::kind)
            {
                Some(std::io::ErrorKind::PermissionDenied) => StatusCode::FORBIDDEN,
                Some(std::io::ErrorKind::InvalidInput) => StatusCode::BAD_REQUEST,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        })
}

fn authorize_peer(s: &Service, headers: &HeaderMap) -> Result<String, StatusCode> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let label = FleetPairingStore::open(s.db.clone())
        .and_then(|store| store.label(token))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let peer_id = label.strip_prefix("peer:").ok_or(StatusCode::FORBIDDEN)?;
    let enabled = FleetCoordinationStore::open(s.db.clone())
        .and_then(|store| store.peer(peer_id))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .is_some_and(|peer| peer.enabled);
    if !enabled {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(peer_id.to_owned())
}

async fn build_dockerfile(container: &Container) -> Result<(), crate::DockerfileBuildError> {
    let context = std::env::temp_dir().join(format!(
        "beale-dockerfile-validation-{}",
        uuid::Uuid::new_v4()
    ));
    let result = crate::build_dockerfile(container, &context).await;
    let _ = std::fs::remove_dir_all(&context);
    result
}

async fn build_dockerfile_detailed(
    container: &Container,
) -> Result<(), crate::DockerfileBuildFailure> {
    let context = std::env::temp_dir().join(format!(
        "beale-dockerfile-validation-{}",
        uuid::Uuid::new_v4()
    ));
    let result = crate::build_dockerfile_detailed(container, &context).await;
    let _ = std::fs::remove_dir_all(&context);
    result
}

async fn validation_response(
    container: Container,
) -> (StatusCode, Json<DockerfileValidationResponse>) {
    match build_dockerfile_detailed(&container).await {
        Ok(()) => (
            StatusCode::OK,
            Json(DockerfileValidationResponse {
                valid: true,
                message: String::new(),
                diagnostic: String::new(),
                repairable: false,
            }),
        ),
        Err(error) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(DockerfileValidationResponse {
                valid: false,
                message: error.diagnostic.clone(),
                diagnostic: error.diagnostic,
                repairable: repairable_build_error(error.kind),
            }),
        ),
    }
}

fn repairable_build_error(error: crate::DockerfileBuildError) -> bool {
    matches!(
        error,
        crate::DockerfileBuildError::PythonPackage
            | crate::DockerfileBuildError::OsPackage
            | crate::DockerfileBuildError::ImageAccess
            | crate::DockerfileBuildError::DownloadHttp
            | crate::DockerfileBuildError::MissingContextFile
            | crate::DockerfileBuildError::MissingCommand
            | crate::DockerfileBuildError::Permission
            | crate::DockerfileBuildError::Failed
    )
}

async fn validate_dockerfile(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(container): Json<Container>,
) -> Result<(StatusCode, Json<DockerfileValidationResponse>), StatusCode> {
    authorize(&s, &headers)?;
    Ok(validation_response(container).await)
}

async fn validate_peer_dockerfile(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(container): Json<Container>,
) -> Result<(StatusCode, Json<DockerfileValidationResponse>), StatusCode> {
    authorize_peer(&s, &headers)?;
    Ok(validation_response(container).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use beale_contracts::compute::{
        Cluster, Container, Edit, LOCAL_HOST, Member, MemberId, WorkspaceScope,
    };
    use tower::ServiceExt;
    #[test]
    fn inaccessible_generated_image_can_be_repaired() {
        assert!(repairable_build_error(
            crate::DockerfileBuildError::ImageAccess
        ));
        assert!(repairable_build_error(
            crate::DockerfileBuildError::DownloadHttp
        ));
        assert!(!repairable_build_error(
            crate::DockerfileBuildError::Network
        ));
    }
    #[tokio::test]
    async fn hive_peer_syncs_only_its_containers() {
        use beale_contracts::compute::ContainerEngine;
        use beale_storage::fleet_coordination::{FleetCoordinationStore, FleetPeer};
        let root = std::env::temp_dir().join(format!(
            "beale-peer-container-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let peer_token = "a".repeat(64);
        let other_token = "b".repeat(64);
        let pairing = beale_storage::fleet_pairing::FleetPairingStore::open(db.clone()).unwrap();
        for (token, host) in [
            (&peer_token, "host-example"),
            (&other_token, "other-example"),
        ] {
            pairing
                .issue(token, &format!("peer:{host}"), true, 1)
                .unwrap();
            FleetCoordinationStore::open(db.clone())
                .unwrap()
                .save_peer(&FleetPeer {
                    id: host.into(),
                    endpoint: format!("https://{host}.example.ts.net:43832"),
                    control_token: "c".repeat(64),
                    enabled: true,
                    protocol_major: beale_contracts::PROTOCOL_MAJOR,
                })
                .unwrap();
        }
        drop(pairing);
        let app = router("example-control-token".into(), db.clone());
        let id = uuid::Uuid::new_v4();
        let container = Container {
            id,
            name: "Example worker".into(),
            engine: ContainerEngine::Docker,
            host: LOCAL_HOST.into(),
            hosts: Vec::new(),
            image: "docker.io/library/alpine:latest".into(),
            dockerfile: None,
            allow_auto_scaling: true,
            max_concurrent_agents: 2,
        };
        let send = |token: &str, edit: Edit| {
            Request::builder()
                .method("POST")
                .uri(compute::PEER_CONTAINER_SYNC_PATH)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&edit).unwrap()))
                .unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(send(&peer_token, Edit::SaveContainer(container.clone())))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            db.compute_inventory().unwrap().inventory.containers,
            vec![container.clone()]
        );
        let list = |token: &str| {
            Request::builder()
                .uri(compute::PEER_CONTAINER_LIST_PATH)
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        let listed = app.clone().oneshot(list(&peer_token)).await.unwrap();
        assert_eq!(listed.status(), StatusCode::OK);
        let listed: Vec<Container> =
            serde_json::from_slice(&to_bytes(listed.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(listed, vec![container.clone()]);
        assert_eq!(
            app.clone()
                .oneshot(list("invalid-token"))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let mut invalid = db.compute_inventory().unwrap().inventory.containers[0].clone();
        let source = "RUN echo example";
        invalid.image = compute::dockerfile_image(id, source);
        invalid.dockerfile = Some(source.into());
        let validation = Request::builder()
            .method("POST")
            .uri(compute::PEER_DOCKERFILE_VALIDATE_PATH)
            .header("authorization", format!("Bearer {peer_token}"))
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&invalid).unwrap()))
            .unwrap();
        let response = app.clone().oneshot(validation).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let result: DockerfileValidationResponse = serde_json::from_slice(&body).unwrap();
        assert!(!result.valid);
        assert!(!result.message.contains(source));
        assert_eq!(
            app.clone()
                .oneshot(send(&peer_token, Edit::SaveContainer(invalid)))
                .await
                .unwrap()
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            db.compute_inventory().unwrap().inventory.containers.len(),
            1
        );
        assert_eq!(
            app.clone()
                .oneshot(send(&other_token, Edit::RemoveContainer(id)))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            app.clone()
                .oneshot(send(&peer_token, Edit::RemoveCluster(id)))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            app.clone()
                .oneshot(send(&peer_token, Edit::RemoveContainer(id)))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert!(
            db.compute_inventory()
                .unwrap()
                .inventory
                .containers
                .is_empty()
        );
        drop(app);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn inventory_routes_require_control_auth_and_enforce_revision_checks() {
        let root = std::env::temp_dir().join(format!(
            "beale-inventory-api-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let app = router("example-control-token".into(), db.clone());
        let request = Request::builder()
            .uri(compute::INVENTORY_PATH)
            .header("authorization", "Bearer example-runner-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        // Another Hive app server is recognized but may not read or edit
        // this host's inventory; a paired client may.
        let pairing = beale_storage::fleet_pairing::FleetPairingStore::open(db.clone()).unwrap();
        let member = "a".repeat(64);
        let client = "b".repeat(64);
        pairing
            .issue(&member, "peer:host-example", true, 1)
            .unwrap();
        pairing
            .issue(
                &client,
                beale_storage::fleet_pairing::PAIRED_CLIENT_LABEL,
                false,
                2,
            )
            .unwrap();
        drop(pairing);
        for (token, expected) in [(&member, StatusCode::FORBIDDEN), (&client, StatusCode::OK)] {
            let request = Request::builder()
                .uri(compute::INVENTORY_PATH)
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                expected
            );
            let request = Request::builder()
                .method("POST")
                .uri(compute::INVENTORY_EDIT_PATH)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::to_vec(&Mutation {
                        expected_revision: u64::MAX,
                        edit: Edit::RemoveCluster(uuid::Uuid::new_v4()),
                    })
                    .unwrap(),
                ))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                if expected == StatusCode::OK {
                    StatusCode::CONFLICT
                } else {
                    expected
                }
            );
        }
        let request = Request::builder()
            .uri(compute::INVENTORY_PATH)
            .header("authorization", "Bearer example-control-token")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let snapshot: Snapshot = serde_json::from_slice(
            &to_bytes(response.into_body(), compute::MAX_INVENTORY_BYTES)
                .await
                .unwrap(),
        )
        .unwrap();
        let cluster = Cluster {
            id: uuid::Uuid::new_v4(),
            name: "Example cluster".into(),
            members: vec![Member {
                id: MemberId::Server {
                    id: LOCAL_HOST.into(),
                },
                label: "Local app server".into(),
            }],
            workspace_scope: WorkspaceScope::default(),
        };
        let body = serde_json::to_vec(&Mutation {
            expected_revision: snapshot.revision,
            edit: Edit::SaveCluster(cluster.clone()),
        })
        .unwrap();
        for expected in [StatusCode::OK, StatusCode::CONFLICT] {
            let request = Request::builder()
                .method("POST")
                .uri(compute::INVENTORY_EDIT_PATH)
                .header("authorization", "Bearer example-control-token")
                .header("content-type", "application/json")
                .body(Body::from(body.clone()))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                expected
            );
        }
        assert_eq!(
            db.compute_inventory().unwrap().inventory.clusters,
            vec![cluster]
        );
        drop(app);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn invalid_dockerfile_is_rejected_before_local_inventory_write() {
        let root = std::env::temp_dir().join(format!(
            "beale-dockerfile-validation-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let app = router("example-control-token".into(), db.clone());
        let source = "RUN echo example";
        let id = uuid::Uuid::new_v4();
        let container = Container {
            id,
            name: "Example worker".into(),
            engine: compute::ContainerEngine::Docker,
            host: compute::LOCAL_HOST.into(),
            hosts: Vec::new(),
            image: compute::dockerfile_image(id, source),
            dockerfile: Some(source.into()),
            allow_auto_scaling: false,
            max_concurrent_agents: 1,
        };
        let request = |path: &str, body: Vec<u8>| {
            Request::builder()
                .method("POST")
                .uri(path)
                .header("authorization", "Bearer example-control-token")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap()
        };
        let validation = app
            .clone()
            .oneshot(request(
                compute::DOCKERFILE_VALIDATE_PATH,
                serde_json::to_vec(&container).unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(validation.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let saved = app
            .oneshot(request(
                compute::INVENTORY_EDIT_PATH,
                serde_json::to_vec(&Mutation {
                    expected_revision: db.compute_inventory().unwrap().revision,
                    edit: Edit::SaveContainer(container),
                })
                .unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(saved.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            db.compute_inventory()
                .unwrap()
                .inventory
                .containers
                .is_empty()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    #[ignore = "requires a local Docker engine"]
    async fn valid_dockerfile_builds_before_local_inventory_write() {
        let root = std::env::temp_dir().join(format!(
            "beale-dockerfile-validation-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let app = router("example-control-token".into(), db.clone());
        let source = "FROM alpine:3.21\nRUN echo example\n";
        let id = uuid::Uuid::new_v4();
        let container = Container {
            id,
            name: "Example worker".into(),
            engine: compute::ContainerEngine::Docker,
            host: compute::LOCAL_HOST.into(),
            hosts: Vec::new(),
            image: compute::dockerfile_image(id, source),
            dockerfile: Some(source.into()),
            allow_auto_scaling: false,
            max_concurrent_agents: 1,
        };
        let request = |path: &str, body: Vec<u8>| {
            Request::builder()
                .method("POST")
                .uri(path)
                .header("authorization", "Bearer example-control-token")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap()
        };
        let mut failing = container.clone();
        let failing_source =
            "FROM alpine:3.21\nRUN apk add --no-cache beale-example-missing-package\n";
        failing.image = compute::dockerfile_image(id, failing_source);
        failing.dockerfile = Some(failing_source.into());
        let failed = app
            .clone()
            .oneshot(request(
                compute::DOCKERFILE_VALIDATE_PATH,
                serde_json::to_vec(&failing).unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(failed.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = to_bytes(failed.into_body(), 4096).await.unwrap();
        let failure: DockerfileValidationResponse = serde_json::from_slice(&body).unwrap();
        assert!(!failure.valid);
        assert!(failure.repairable);
        assert!(failure.diagnostic.contains("Dockerfile line 2"));
        assert!(
            failure
                .diagnostic
                .contains("Unavailable packages in Dockerfile: beale-example-missing-package.")
        );
        assert!(!failure.diagnostic.contains("RUN apk add"));
        let failed = app
            .clone()
            .oneshot(request(
                compute::INVENTORY_EDIT_PATH,
                serde_json::to_vec(&Mutation {
                    expected_revision: db.compute_inventory().unwrap().revision,
                    edit: Edit::SaveContainer(failing),
                })
                .unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(failed.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            db.compute_inventory()
                .unwrap()
                .inventory
                .containers
                .is_empty()
        );
        let response = app
            .clone()
            .oneshot(request(
                compute::DOCKERFILE_VALIDATE_PATH,
                serde_json::to_vec(&container).unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(
            serde_json::from_slice::<DockerfileValidationResponse>(&body)
                .unwrap()
                .valid
        );
        let response = app
            .oneshot(request(
                compute::INVENTORY_EDIT_PATH,
                serde_json::to_vec(&Mutation {
                    expected_revision: db.compute_inventory().unwrap().revision,
                    edit: Edit::SaveContainer(container.clone()),
                })
                .unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            db.compute_inventory().unwrap().inventory.containers,
            vec![container.clone()]
        );
        let mut cleanup = beale_tools::process::contained_command("docker");
        cleanup.args(["image", "rm", &container.image]);
        let _ = cleanup.output().await;
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
