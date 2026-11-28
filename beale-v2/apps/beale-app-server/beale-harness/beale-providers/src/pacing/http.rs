//! Trusted host control endpoint; worker credentials cannot call this router.
use super::*;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};

#[derive(Clone)]
struct HttpState {
    db: HostDatabase,
    token: String,
}
pub fn router(token: String, db: HostDatabase) -> Router {
    Router::new()
        .route(PATH, post(handle))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .with_state(HttpState { db, token })
}
async fn handle(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> std::result::Result<Json<AccountingReply>, StatusCode> {
    // Master token or a paired-peer Fleet token; accounting participants call
    // this authority with the token their host registered for it.
    if !beale_storage::fleet_pairing::authorize_bearer(
        &state.db,
        &state.token,
        headers.get("authorization").and_then(|s| s.to_str().ok()),
    ) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: AccountingRequest =
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if let AccountingRequest::Drain {
        group_id,
        generation,
        participant_id,
    } = &request
    {
        let store = AccountingStore::open(state.db.clone()).map_err(|e| status(&e))?;
        if store.host_id().map_err(|e| status(&e))? == *participant_id {
            super::drain(&state.db, group_id, *generation)
                .await
                .map_err(|e| status(&e))?;
            return Ok(Json(AccountingReply::Saved));
        }
    }
    execute(&state.db, request)
        .map(Json)
        .map_err(|e| status(&e))
}

/// A busy or locked authority database is a temporary outage (503), which
/// participants treat as degraded pacing. Everything else is a rejection of
/// stale or invalid coordination (409).
fn status(error: &anyhow::Error) -> StatusCode {
    use beale_storage::rusqlite::{Error, ErrorCode};
    let transient = error.chain().any(|cause| {
        cause.downcast_ref::<Error>().is_some_and(|e| {
            matches!(
                e.sqlite_error_code(),
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
            )
        })
    });
    if transient {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::CONFLICT
    }
}
pub(super) fn execute(db: &HostDatabase, request: AccountingRequest) -> Result<AccountingReply> {
    let store = AccountingStore::open(db.clone())?;
    match request {
        AccountingRequest::Drain {
            group_id,
            generation,
            participant_id,
        } => store.drain(&group_id, generation, &participant_id)?,
        AccountingRequest::Resolve {
            provider,
            subscription,
            model,
        } => {
            let provider = match provider {
                1 => Provider::OpenAi,
                2 => Provider::Xai,
                3 => Provider::Anthropic,
                4 => Provider::Zai,
                5 => Provider::OpenRouter,
                6 => Provider::Custom,
                _ => anyhow::bail!("invalid provider"),
            };
            ensure!(model.len() <= 512, "invalid model");
            return Ok(AccountingReply::Binding(resolve(
                db,
                provider,
                if subscription {
                    AuthMode::Subscription
                } else {
                    AuthMode::ApiKey
                },
                &model,
            )?));
        }
        AccountingRequest::Bind { route, binding } => store.bind(&route, binding)?,
        AccountingRequest::Status { group_id } => {
            return Ok(AccountingReply::Status(Box::new(
                beale_storage::provider_accounting::bounded_snapshot(store.snapshot(&group_id)?),
            )));
        }
        AccountingRequest::Admit { request } => {
            return Ok(AccountingReply::Admission(store.admit(&request, now_ms())?));
        }
        AccountingRequest::Settle { request, charge } => store.settle(&request, &charge)?,
        AccountingRequest::Reconcile { request, charge } => {
            store.reconcile(&request, &charge, now_ms())?
        }
        AccountingRequest::Cancel { request } => store.cancel(&request)?,
        AccountingRequest::Observe {
            group_id,
            generation,
            observation,
        } => store.observe(&group_id, generation, observation, now_ms())?,
        AccountingRequest::Price { group_id, price } => store.price(&group_id, price)?,
        AccountingRequest::Freeze {
            group_id,
            generation,
        } => {
            return Ok(AccountingReply::Status(Box::new(
                store.freeze(&group_id, generation)?,
            )));
        }
        AccountingRequest::Import {
            snapshot,
            owner_host_id,
        } => store.import(*snapshot, &owner_host_id)?,
    }
    Ok(AccountingReply::Saved)
}

#[cfg(test)]
mod auth_tests {
    use super::*;
    use beale_storage::fleet_pairing::{FleetPairingStore, PAIRED_CLIENT_LABEL};

    #[tokio::test]
    async fn accounting_authority_accepts_master_and_unrevoked_peer_tokens() {
        let root = std::env::temp_dir().join(format!(
            "beale-accounting-auth-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        let master = "a".repeat(64);
        let peer = "b".repeat(64);
        let pairing = FleetPairingStore::open(db.clone()).unwrap();
        let issued = pairing.issue(&peer, PAIRED_CLIENT_LABEL, false, 1).unwrap();
        let call = |bearer: Option<String>| {
            let mut headers = HeaderMap::new();
            if let Some(bearer) = bearer {
                headers.insert("authorization", format!("Bearer {bearer}").parse().unwrap());
            }
            handle(
                State(HttpState {
                    db: db.clone(),
                    token: master.clone(),
                }),
                headers,
                Bytes::from_static(b"not json"),
            )
        };
        // Authenticated callers reach request decoding; others stop at auth.
        assert_eq!(
            call(Some(master.clone())).await.err(),
            Some(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            call(Some(peer.clone())).await.err(),
            Some(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            call(Some("c".repeat(64))).await.err(),
            Some(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(call(None).await.err(), Some(StatusCode::UNAUTHORIZED));
        assert!(pairing.revoke(&issued.id).unwrap());
        assert_eq!(call(Some(peer)).await.err(), Some(StatusCode::UNAUTHORIZED));
        drop(pairing);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
