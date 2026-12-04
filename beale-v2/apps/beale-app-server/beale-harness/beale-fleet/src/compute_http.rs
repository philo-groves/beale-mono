use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use beale_contracts::compute::{self, Mutation, Snapshot};
use beale_storage::HostDatabase;
#[derive(Clone)]
struct Service {
    token: String,
    db: HostDatabase,
}
pub(super) fn router(token: String, db: HostDatabase) -> Router {
    Router::new()
        .route(compute::INVENTORY_PATH, get(read))
        .route(compute::INVENTORY_EDIT_PATH, post(edit))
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
async fn edit(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(request): Json<Mutation>,
) -> Result<Json<Snapshot>, StatusCode> {
    authorize(&s, &headers)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use beale_contracts::compute::{Cluster, Edit, LOCAL_HOST, Member, MemberId, WorkspaceScope};
    use tower::ServiceExt;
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
}
