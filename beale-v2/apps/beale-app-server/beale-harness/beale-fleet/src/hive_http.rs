//! Pairwise Hive membership. A redeemed authenticator token can join one
//! verified host; only registered host tokens can introduce further peers.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use beale_contracts::{
    hive::{self, GrantRequest, GrantResponse, JoinRequest, JoinResponse, Peer, PeersResponse},
    hive::{HOST_IDENTITY_PATH, HOST_IDENTITY_VERSION, HostIdentityDescriptor},
    valid_id,
};
use beale_storage::{
    HostDatabase,
    fleet_coordination::{FleetCoordinationStore, FleetPeer},
    fleet_pairing::FleetPairingStore,
};
use reqwest::Client;
use std::time::Duration;

#[derive(Clone)]
struct HiveState {
    master: String,
    db: HostDatabase,
}

pub(super) fn router(master: String, db: HostDatabase) -> Router {
    Router::new()
        .route(HOST_IDENTITY_PATH, get(identity))
        .route(hive::PEERS_PATH, get(peers).post(register))
        .route(hive::PEER_PATH, axum::routing::delete(remove))
        .route(hive::JOIN_PATH, post(join))
        .route(hive::GRANT_PATH, post(grant))
        .layer(DefaultBodyLimit::max(4_096))
        .with_state(HiveState { master, db })
}

fn authorized(state: &HiveState, headers: &HeaderMap) -> bool {
    crate::http::fleet_authorized(headers, &state.master, &state.db)
}

fn member_id(state: &HiveState, headers: &HeaderMap) -> Option<String> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))?;
    FleetPairingStore::open(state.db.clone())
        .and_then(|store| store.label(token))
        .ok()
        .flatten()
        .and_then(|label| label.strip_prefix("peer:").map(str::to_owned))
        .filter(|id| {
            FleetCoordinationStore::open(state.db.clone())
                .and_then(|store| store.peer(id))
                .ok()
                .flatten()
                .is_some_and(|peer| peer.enabled)
        })
}

fn host_member_authorized(state: &HiveState, headers: &HeaderMap) -> bool {
    crate::http::authorized(headers, &state.master) || member_id(state, headers).is_some()
}

fn local_host_id(state: &HiveState) -> Result<String, StatusCode> {
    FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.host_id())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn stored_peer(peer: Peer) -> FleetPeer {
    FleetPeer {
        id: peer.host_id,
        endpoint: peer.endpoint,
        control_token: peer.control_token,
        enabled: peer.enabled,
        protocol_major: peer.protocol_major,
    }
}

async fn verify_peer(peer: &FleetPeer) -> Result<(), StatusCode> {
    FleetCoordinationStore::validate_peer(peer).map_err(|_| StatusCode::BAD_REQUEST)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut response = client
        .get(format!(
            "{}{}",
            peer.endpoint.trim_end_matches('/'),
            HOST_IDENTITY_PATH
        ))
        .bearer_auth(&peer.control_token)
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if response.status() != StatusCode::OK {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?
    {
        if bytes.len() + chunk.len() > 4_096 {
            return Err(StatusCode::BAD_GATEWAY);
        }
        bytes.extend_from_slice(&chunk);
    }
    let descriptor: HostIdentityDescriptor =
        serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_GATEWAY)?;
    if descriptor.version != HOST_IDENTITY_VERSION || descriptor.host_id != peer.id {
        return Err(StatusCode::BAD_GATEWAY);
    }
    Ok(())
}

async fn peers(
    State(state): State<HiveState>,
    headers: HeaderMap,
) -> Result<Json<PeersResponse>, StatusCode> {
    if !authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let disclose_tokens = crate::http::authorized(&headers, &state.master);
    let self_id = local_host_id(&state)?;
    let store =
        FleetCoordinationStore::open(state.db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let peers = store
        .peers()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .filter(|peer| peer.id != self_id)
        .map(|peer| Peer {
            host_id: peer.id,
            endpoint: peer.endpoint,
            control_token: if disclose_tokens {
                peer.control_token
            } else {
                String::new()
            },
            enabled: peer.enabled,
            protocol_major: peer.protocol_major,
        })
        .collect();
    Ok(Json(PeersResponse { peers }))
}

async fn register(
    State(state): State<HiveState>,
    headers: HeaderMap,
    Json(peer): Json<Peer>,
) -> Result<StatusCode, StatusCode> {
    if !host_member_authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let peer = stored_peer(peer);
    if peer.id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    let store =
        FleetCoordinationStore::open(state.db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let unchanged_disabled_peer = !peer.enabled
        && store
            .peer(&peer.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .is_some_and(|saved| {
                saved.endpoint == peer.endpoint && saved.control_token == peer.control_token
            });
    if !unchanged_disabled_peer {
        verify_peer(&peer).await?;
    }
    store
        .save_peer(&peer)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(state): State<HiveState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    if !valid_id(&id) || id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    if !crate::http::authorized(&headers, &state.master)
        && member_id(&state, &headers).as_deref() != Some(&id)
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.remove_peer(&id))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    FleetPairingStore::open(state.db)
        .and_then(|store| store.revoke_label(&format!("peer:{id}")))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn join(
    State(state): State<HiveState>,
    headers: HeaderMap,
    Json(request): Json<JoinRequest>,
) -> Result<Json<JoinResponse>, StatusCode> {
    if !authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let peer = stored_peer(request.peer);
    if !peer.enabled || peer.id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    verify_peer(&peer).await?;
    FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.save_peer(&peer))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let control_token = issue_host_token(&state.db, &peer.id)?;
    Ok(Json(JoinResponse { control_token }))
}

fn issue_host_token(db: &HostDatabase, host_id: &str) -> Result<String, StatusCode> {
    if !valid_id(host_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = crate::http::random_hex_token()?;
    FleetPairingStore::open(db.clone())
        .and_then(|store| {
            store.issue(
                &token,
                &format!("peer:{host_id}"),
                true,
                crate::http::unix_ms(),
            )
        })
        .map_err(|_| StatusCode::CONFLICT)?;
    Ok(token)
}

async fn grant(
    State(state): State<HiveState>,
    headers: HeaderMap,
    Json(request): Json<GrantRequest>,
) -> Result<Json<GrantResponse>, StatusCode> {
    if !host_member_authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if request.host_id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(Json(GrantResponse {
        control_token: issue_host_token(&state.db, &request.host_id)?,
    }))
}

async fn identity(
    State(state): State<HiveState>,
    headers: HeaderMap,
) -> Result<Json<HostIdentityDescriptor>, StatusCode> {
    if !authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(Json(HostIdentityDescriptor {
        version: HOST_IDENTITY_VERSION,
        host_id: local_host_id(&state)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn bearer(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        headers
    }

    #[tokio::test]
    async fn identity_route_requires_control_proof_and_preserves_host_identity() {
        use axum::{
            body::{Body, to_bytes},
            http::Request,
        };
        use tower::ServiceExt;

        let root = std::env::temp_dir().join(format!(
            "beale-hive-identity-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let master = "a".repeat(64);
        let store = FleetCoordinationStore::open(db.clone()).unwrap();
        let expected = store.host_id().unwrap();
        let app = router(master.clone(), db.clone());
        let denied = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(HOST_IDENTITY_PATH)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        let response = app
            .oneshot(
                Request::builder()
                    .uri(HOST_IDENTITY_PATH)
                    .header(header::AUTHORIZATION, format!("Bearer {master}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let identity: HostIdentityDescriptor = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(identity.version, HOST_IDENTITY_VERSION);
        assert_eq!(identity.host_id, expected);
        drop(store);
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        assert_eq!(
            FleetCoordinationStore::open(reopened.clone())
                .unwrap()
                .host_id()
                .unwrap(),
            expected
        );
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn roster_secrets_stay_local_and_only_host_members_can_grant_or_leave() {
        let root =
            std::env::temp_dir().join(format!("beale-hive-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let master = "a".repeat(64);
        let host_token = "b".repeat(64);
        let client_token = "c".repeat(64);
        let peer_id = uuid::Uuid::new_v4().to_string();
        let store = FleetCoordinationStore::open(db.clone()).unwrap();

        store
            .save_peer(&FleetPeer {
                id: peer_id.clone(),
                endpoint: "https://node.example.ts.net:43832".to_owned(),
                control_token: "d".repeat(64),
                enabled: true,
                protocol_major: beale_contracts::PROTOCOL_MAJOR,
            })
            .unwrap();
        let pairing = FleetPairingStore::open(db.clone()).unwrap();
        pairing
            .issue(&host_token, &format!("peer:{peer_id}"), false, 1)
            .unwrap();
        pairing
            .issue(&client_token, "paired-client", false, 1)
            .unwrap();
        let state = HiveState {
            master: master.clone(),
            db: db.clone(),
        };
        let local = peers(State(state.clone()), bearer(&master))
            .await
            .unwrap()
            .0;
        assert_eq!(local.peers.len(), 1);
        assert_eq!(local.peers[0].control_token, "d".repeat(64));
        let remote = peers(State(state.clone()), bearer(&host_token))
            .await
            .unwrap()
            .0;
        assert_eq!(remote.peers.len(), 1);
        assert!(remote.peers[0].control_token.is_empty());
        assert_eq!(
            grant(
                State(state.clone()),
                bearer(&client_token),
                Json(GrantRequest {
                    host_id: uuid::Uuid::new_v4().to_string()
                })
            )
            .await
            .err(),
            Some(StatusCode::UNAUTHORIZED),
        );
        let candidate_id = uuid::Uuid::new_v4().to_string();
        let granted = grant(
            State(state.clone()),
            bearer(&host_token),
            Json(GrantRequest {
                host_id: candidate_id,
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(pairing.authorize(&granted.control_token).unwrap());
        assert_eq!(
            remove(
                State(state.clone()),
                Path(peer_id.clone()),
                bearer(&client_token)
            )
            .await
            .err(),
            Some(StatusCode::UNAUTHORIZED),
        );
        assert_eq!(
            remove(State(state), Path(peer_id.clone()), bearer(&host_token))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT,
        );
        assert!(store.peer(&peer_id).unwrap().is_none());
        assert!(!pairing.authorize(&host_token).unwrap());
        drop(pairing);
        drop(store);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
