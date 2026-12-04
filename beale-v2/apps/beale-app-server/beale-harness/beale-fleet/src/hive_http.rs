//! Pairwise Hive membership. A redeemed authenticator token can join a
//! verified host; only registered host tokens can introduce further peers.
//! Whoever first introduces a host owns that introduction: afterwards only
//! that caller, the host itself or the local operator can replace its saved
//! pairing or inbound token, so one member cannot take over another.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use beale_contracts::{
    hive::{self, GrantRequest, GrantResponse, JoinRequest, JoinResponse, Peer, PeersResponse},
    hive::{HOST_IDENTITY_PATH, HOST_IDENTITY_VERSION, HostIdentityDescriptor, HostNameUpdate},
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
        .route(HOST_IDENTITY_PATH, get(identity).put(update_identity))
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

/// The caller's stable identity, or `None` for an unknown bearer.
fn caller(state: &HiveState, headers: &HeaderMap) -> Option<String> {
    if crate::http::authorized(headers, &state.master) {
        return Some("master".to_owned());
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))?;
    FleetPairingStore::open(state.db.clone())
        .and_then(|store| store.holder(token))
        .ok()
        .flatten()
}

/// Whether the caller may create or replace this host's pairing here. Hosts
/// paired before introducers were recorded belong to the local operator.
fn may_introduce(
    state: &HiveState,
    headers: &HeaderMap,
    host_id: &str,
) -> Result<String, StatusCode> {
    let caller = caller(state, headers).ok_or(StatusCode::UNAUTHORIZED)?;
    // An operator manages membership freely. A member may only renew itself
    // or a host it introduced.
    if caller == "master" || caller.starts_with("client:") || caller == format!("peer:{host_id}") {
        return Ok(caller);
    }
    let introducer = FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.introducer(host_id))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match introducer {
        Some(introducer) if introducer != caller => Err(StatusCode::FORBIDDEN),
        _ => Ok(caller),
    }
}

fn host_member_authorized(state: &HiveState, headers: &HeaderMap) -> bool {
    // An operator, or an enabled Hive member. A paired client could always
    // join a host and act through its token; it is now accepted directly.
    crate::http::operator(headers, &state.master, &state.db).is_ok()
        || member_id(state, headers).is_some()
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
    if !valid_id(&peer.id) || peer.id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    let caller = may_introduce(&state, &headers, &peer.id)?;
    let store = FleetCoordinationStore::open(state.db.clone())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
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
    if !store
        .save_peer_as(&peer, &caller)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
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
    if crate::http::operator(&headers, &state.master, &state.db).is_err()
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
    if !host_member_authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let peer = stored_peer(request.peer);
    if !peer.enabled || !valid_id(&peer.id) || peer.id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    let caller = may_introduce(&state, &headers, &peer.id)?;
    verify_peer(&peer).await?;
    if !FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.save_peer_as(&peer, &caller))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let control_token = issue_host_token(&state.db, &peer.id, &caller)?;
    Ok(Json(JoinResponse { control_token }))
}

fn issue_host_token(db: &HostDatabase, host_id: &str, caller: &str) -> Result<String, StatusCode> {
    if !valid_id(host_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = crate::http::random_hex_token()?;
    FleetPairingStore::open(db.clone())
        .and_then(|store| {
            store.issue_host_token_as(&token, host_id, caller, crate::http::unix_ms())
        })
        .map_err(|_| StatusCode::CONFLICT)?
        .ok_or(StatusCode::FORBIDDEN)?;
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
    if !valid_id(&request.host_id) || request.host_id == local_host_id(&state)? {
        return Err(StatusCode::BAD_REQUEST);
    }
    let caller = may_introduce(&state, &headers, &request.host_id)?;
    let control_token = issue_host_token(&state.db, &request.host_id, &caller)?;
    Ok(Json(GrantResponse { control_token }))
}

async fn identity(
    State(state): State<HiveState>,
    headers: HeaderMap,
) -> Result<Json<HostIdentityDescriptor>, StatusCode> {
    if !authorized(&state, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let store =
        FleetCoordinationStore::open(state.db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(HostIdentityDescriptor {
        version: HOST_IDENTITY_VERSION,
        host_id: store
            .host_id()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        display_name: store
            .host_display_name()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    }))
}

async fn update_identity(
    State(state): State<HiveState>,
    headers: HeaderMap,
    Json(update): Json<HostNameUpdate>,
) -> Result<StatusCode, StatusCode> {
    crate::http::operator(&headers, &state.master, &state.db)?;
    FleetCoordinationStore::open(state.db)
        .and_then(|store| store.set_host_display_name(&update.display_name))
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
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
        let rename = serde_json::to_vec(&HostNameUpdate {
            display_name: "Example app server".into(),
        })
        .unwrap();
        let denied = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(HOST_IDENTITY_PATH)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(rename.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        let updated = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(HOST_IDENTITY_PATH)
                    .header(header::AUTHORIZATION, format!("Bearer {master}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(rename))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(updated.status(), StatusCode::NO_CONTENT);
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
        assert_eq!(identity.display_name, "Example app server");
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
        assert_eq!(
            FleetCoordinationStore::open(reopened.clone())
                .unwrap()
                .host_display_name()
                .unwrap(),
            "Example app server"
        );
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn roster_secrets_stay_local_and_members_can_only_grant_or_leave_for_themselves() {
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
        // A paired client is an operator: it may grant and remove hosts.
        let operator_candidate = uuid::Uuid::new_v4().to_string();
        let operator_grant = grant(
            State(state.clone()),
            bearer(&client_token),
            Json(GrantRequest {
                host_id: operator_candidate.clone(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(pairing.authorize(&operator_grant.control_token).unwrap());
        assert_eq!(
            remove(
                State(state.clone()),
                Path(operator_candidate),
                bearer(&client_token)
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT,
        );
        assert!(!pairing.authorize(&operator_grant.control_token).unwrap());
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
        // A member cannot remove a host other than itself.
        assert_eq!(
            remove(
                State(state.clone()),
                Path(uuid::Uuid::new_v4().to_string()),
                bearer(&host_token)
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

    #[tokio::test]
    async fn a_member_cannot_replace_a_host_another_member_introduced() {
        let root = std::env::temp_dir().join(format!(
            "beale-hive-introducer-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let master = "a".repeat(64);
        let introducer_token = "b".repeat(64);
        let other_token = "c".repeat(64);
        let introducer_id = uuid::Uuid::new_v4().to_string();
        let other_id = uuid::Uuid::new_v4().to_string();
        let victim_id = uuid::Uuid::new_v4().to_string();
        let store = FleetCoordinationStore::open(db.clone()).unwrap();
        let pairing = FleetPairingStore::open(db.clone()).unwrap();
        for (id, token) in [
            (&introducer_id, &introducer_token),
            (&other_id, &other_token),
        ] {
            store
                .save_peer(&FleetPeer {
                    id: id.clone(),
                    endpoint: "https://node.example.ts.net:43832".to_owned(),
                    control_token: "d".repeat(64),
                    enabled: true,
                    protocol_major: beale_contracts::PROTOCOL_MAJOR,
                })
                .unwrap();
            pairing
                .issue(token, &format!("peer:{id}"), false, 1)
                .unwrap();
        }
        let state = HiveState {
            master: master.clone(),
            db: db.clone(),
        };
        let request = || {
            Json(GrantRequest {
                host_id: victim_id.clone(),
            })
        };
        let first = grant(State(state.clone()), bearer(&introducer_token), request())
            .await
            .unwrap()
            .0
            .control_token;
        // Another member can neither take over that host's inbound token nor
        // disable or redirect its saved pairing.
        assert_eq!(
            grant(State(state.clone()), bearer(&other_token), request())
                .await
                .err(),
            Some(StatusCode::FORBIDDEN),
        );
        assert!(pairing.authorize(&first).unwrap());
        assert_eq!(
            register(
                State(state.clone()),
                bearer(&other_token),
                Json(Peer {
                    host_id: victim_id.clone(),
                    endpoint: "https://other.example.ts.net:43832".to_owned(),
                    control_token: "e".repeat(64),
                    enabled: false,
                    protocol_major: beale_contracts::PROTOCOL_MAJOR,
                }),
            )
            .await
            .err(),
            Some(StatusCode::FORBIDDEN),
        );
        // The introducer, the host itself and the operator keep control.
        let second = grant(State(state.clone()), bearer(&introducer_token), request())
            .await
            .unwrap()
            .0
            .control_token;
        assert!(!pairing.authorize(&first).unwrap());
        let _ = grant(State(state.clone()), bearer(&master), request())
            .await
            .unwrap();
        assert!(!pairing.authorize(&second).unwrap());
        // Removing the host forgets its introducer so it can be paired again.
        remove(
            State(state.clone()),
            Path(victim_id.clone()),
            bearer(&master),
        )
        .await
        .unwrap();
        let _ = grant(State(state), bearer(&other_token), request())
            .await
            .unwrap();
        drop(pairing);
        drop(store);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn disabled_member_cannot_join_to_enable_itself() {
        let root = std::env::temp_dir().join(format!(
            "beale-hive-disabled-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let host_id = uuid::Uuid::new_v4().to_string();
        let token = "b".repeat(64);
        let store = FleetCoordinationStore::open(db.clone()).unwrap();
        store
            .save_peer(&FleetPeer {
                id: host_id.clone(),
                endpoint: "https://host.example.ts.net:43832/".into(),
                control_token: "c".repeat(64),
                enabled: false,
                protocol_major: beale_contracts::PROTOCOL_MAJOR,
            })
            .unwrap();
        let pairing = FleetPairingStore::open(db.clone()).unwrap();
        pairing
            .issue(&token, &format!("peer:{host_id}"), false, 1)
            .unwrap();
        let state = HiveState {
            master: "a".repeat(64),
            db: db.clone(),
        };
        assert!(authorized(&state, &bearer(&token)));
        assert_eq!(
            join(
                State(state),
                bearer(&token),
                Json(JoinRequest {
                    peer: Peer {
                        host_id: host_id.clone(),
                        endpoint: "https://host.example.ts.net:43832/".into(),
                        control_token: "c".repeat(64),
                        enabled: true,
                        protocol_major: beale_contracts::PROTOCOL_MAJOR,
                    }
                })
            )
            .await
            .err(),
            Some(StatusCode::UNAUTHORIZED)
        );
        assert!(!store.peer(&host_id).unwrap().unwrap().enabled);
        drop(pairing);
        drop(store);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
