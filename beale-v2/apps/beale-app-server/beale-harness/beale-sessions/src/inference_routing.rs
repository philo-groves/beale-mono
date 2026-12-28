//! Routes model calls across selected app servers without sharing credentials.
use crate::{SessionState, runner::Profile, tool_runtime::host_redactor};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use beale_contracts::{
    compute::{LOCAL_HOST, MemberId, Selection},
    inference::{InferenceCall, InferenceUsage},
    inference_route::{
        CHECK_PATH, ModelAvailability, ModelCheck, STEP_PATH, StepRequest, StepResponse,
    },
    runner::{Assignment, InferenceResult, Purpose},
    v1::{AuthMethod, ProviderId},
};
use beale_fleet::FleetCoordinationStore;
use beale_providers::{AuthMode, Provider, ToolStepRequest};
use beale_storage::fleet_pairing::FleetPairingStore;
use std::{collections::HashSet, time::Duration};

const MAX_BYTES: usize = 8 * 1024 * 1024;

fn route(check: &ModelCheck) -> Option<(Provider, AuthMode)> {
    let provider = match ProviderId::try_from(check.provider).ok()? {
        ProviderId::Openai => Provider::OpenAi,
        ProviderId::Anthropic => Provider::Anthropic,
        ProviderId::Xai => Provider::Xai,
        ProviderId::Zai => Provider::Zai,
        ProviderId::Openrouter => Provider::OpenRouter,
        ProviderId::Custom => Provider::Custom,
        _ => return None,
    };
    let mode = match AuthMethod::try_from(check.method).ok()? {
        AuthMethod::Subscription => AuthMode::Subscription,
        AuthMethod::ApiKey => AuthMode::ApiKey,
        _ => return None,
    };
    Some((provider, mode))
}

async fn available(state: &SessionState, check: &ModelCheck) -> bool {
    let Some((provider, mode)) = route(check) else {
        return false;
    };
    if check.model.is_empty() || check.model.len() > 200 {
        return false;
    }
    if provider == Provider::Custom {
        if mode != AuthMode::ApiKey {
            return false;
        }
        let Ok((id, model)) = beale_providers::split_qualified_model(&check.model) else {
            return false;
        };
        return state
            .credentials
            .custom_provider(id)
            .ok()
            .flatten()
            .is_some_and(|definition| definition.models.iter().any(|entry| entry.id == model))
            && state.credentials.api_key_configured(id).unwrap_or(false);
    }
    if provider == Provider::OpenAi
        && mode == AuthMode::Subscription
        && !beale_providers::codex_configured()
    {
        return false;
    }
    state
        .provider
        .list_models_for(provider, mode, &state.credentials, check.research_mode)
        .await
        .is_ok_and(|catalog| catalog.models.iter().any(|entry| entry.id == check.model))
}

fn authenticated(state: &SessionState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let token = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let label = FleetPairingStore::open(state.db.clone())
        .and_then(|store| store.label(token))
        .map_err(|_| StatusCode::UNAUTHORIZED)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let id = label
        .strip_prefix("peer:")
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let peer = FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.peer(id))
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    if !peer.is_some_and(|peer| peer.enabled) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn check_handler(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(check): Json<ModelCheck>,
) -> Result<Json<ModelAvailability>, StatusCode> {
    authenticated(&state, &headers)?;
    Ok(Json(ModelAvailability {
        available: available(&state, &check).await,
    }))
}

async fn step_handler(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<StepRequest>,
) -> Result<Json<StepResponse>, StatusCode> {
    authenticated(&state, &headers)?;
    let (provider, mode) = route(&request.model).ok_or(StatusCode::BAD_REQUEST)?;
    if let Some(usage) = request.context_usage {
        usage.validate().map_err(|_| StatusCode::BAD_REQUEST)?;
    }
    if request.model.model.is_empty() || request.model.model.len() > 200 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let step = state
        .provider
        .tool_step(
            provider,
            mode,
            ToolStepRequest {
                response_schema: None,
                context_usage: request.context_usage,
                model: &request.model.model,
                input: &request.input,
                tools: &request.tools,
                instructions: Some(&request.instructions),
                reasoning_effort: request.reasoning_effort.as_deref(),
                workspace_root: None,
                research_mode: request.model.research_mode,
            },
            &state.credentials,
            None,
        )
        .await;
    let result = match step {
        Ok(step) if step.compacted_input.is_some() => InferenceResult::Compacted {
            input: step.compacted_input.unwrap_or_default(),
            usage: step
                .usage
                .map(|usage| beale_contracts::inference::InferenceUsage {
                    input_tokens: usage.input_tokens,
                    output_tokens: usage.output_tokens,
                    cache_read_tokens: usage.cache_read_tokens,
                }),
        },
        Ok(step) => InferenceResult::Completed {
            continue_after_answer: None,
            text: step.text,
            calls: step
                .calls
                .into_iter()
                .map(|call| InferenceCall {
                    id: call.id,
                    name: call.name,
                    arguments: call.arguments,
                })
                .collect(),
            continuation: step.continuation,
            reasoning_summaries: step.reasoning_summaries,
            usage: step.usage.map(|usage| InferenceUsage {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                cache_read_tokens: usage.cache_read_tokens,
            }),
        },
        Err(error) if beale_providers::provider_error_safeguard(&error) => {
            InferenceResult::Safeguard
        }
        Err(error) => InferenceResult::Failed {
            retryable: beale_providers::provider_error_retryable(&error),
            message: host_redactor(&state)
                .redact(&beale_providers::provider_error_message(
                    provider, mode, &error,
                ))
                .into_owned(),
        },
    };
    Ok(Json(StepResponse { result }))
}

pub(super) fn router(state: SessionState) -> Router {
    Router::new()
        .route(CHECK_PATH, post(check_handler))
        .route(STEP_PATH, post(step_handler))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BYTES))
        .with_state(state)
}

fn server_ids(inventory: &beale_contracts::compute::Inventory, cluster: uuid::Uuid) -> Vec<String> {
    inventory
        .clusters
        .iter()
        .find(|item| item.id == cluster)
        .into_iter()
        .flat_map(|item| &item.members)
        .filter_map(|member| match &member.id {
            MemberId::Server { id } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

fn selected_cluster(selection: &Selection, assignment: &Assignment) -> Option<uuid::Uuid> {
    if let Some(id) = selection.agent {
        return Some(id);
    }
    if matches!(assignment.role.as_str(), "main" | "orchestrator") {
        return selection.lead;
    }
    match assignment.purpose {
        Purpose::Discovery => selection.discovery,
        Purpose::Validation => selection.validation,
    }
}

fn peer(state: &SessionState, id: &str) -> Option<beale_storage::fleet_coordination::FleetPeer> {
    FleetCoordinationStore::open(state.db.clone())
        .ok()?
        .peer(id)
        .ok()
        .flatten()
        .filter(|peer| peer.enabled)
}

async fn post_json<T: serde::de::DeserializeOwned, U: serde::Serialize>(
    endpoint: &str,
    token: &str,
    path: &str,
    body: &U,
    timeout: Duration,
) -> anyhow::Result<T> {
    use anyhow::ensure;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client
        .post(format!("{}{}", endpoint.trim_end_matches('/'), path))
        .bearer_auth(token)
        .timeout(timeout)
        .json(body)
        .send()
        .await?
        .error_for_status()?;
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= MAX_BYTES,
            "inference response exceeds limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) async fn preflight(
    state: &SessionState,
    selection: &Selection,
    check: &ModelCheck,
) -> Result<(), ()> {
    let inventory = state.db.compute_inventory().map_err(|_| ())?.inventory;
    let mut ids = HashSet::new();
    for cluster in [
        selection.agent,
        selection.lead,
        selection.discovery,
        selection.validation,
    ]
    .into_iter()
    .flatten()
    {
        ids.extend(server_ids(&inventory, cluster));
    }
    if ids.is_empty() {
        return Ok(());
    }
    let local_id = FleetCoordinationStore::open(state.db.clone())
        .and_then(|store| store.host_id())
        .map_err(|_| ())?;
    for id in ids {
        let ok = if id == local_id || id == LOCAL_HOST {
            available(state, check).await
        } else if let Some(peer) = peer(state, &id) {
            post_json::<ModelAvailability, _>(
                &peer.endpoint,
                &peer.control_token,
                CHECK_PATH,
                check,
                Duration::from_secs(25),
            )
            .await
            .is_ok_and(|response| response.available)
        } else {
            false
        };
        if !ok {
            return Err(());
        }
    }
    Ok(())
}

pub(super) struct StepOptions<'a> {
    pub model: &'a str,
    pub tools: Vec<serde_json::Value>,
    pub instructions: String,
    pub reasoning_effort: Option<&'a str>,
}

pub(super) async fn remote_step(
    state: &SessionState,
    assignment: &Assignment,
    profile: &Profile,
    request: &beale_contracts::runner::Infer,
    options: StepOptions<'_>,
) -> Option<InferenceResult> {
    let StepOptions {
        model,
        tools,
        instructions,
        reasoning_effort,
    } = options;
    let selection = state.db.session_compute(&assignment.session_id).ok()?;
    let inventory = state.db.compute_inventory().ok()?.inventory;
    let cluster = selected_cluster(&selection, assignment)?;
    let mut ids = server_ids(&inventory, cluster);
    if ids.is_empty() {
        return None;
    }
    ids.sort();
    let offset = assignment
        .agent_id
        .bytes()
        .fold(0usize, |sum, byte| sum.wrapping_add(byte as usize))
        % ids.len();
    ids.rotate_left(offset);
    let local_id = FleetCoordinationStore::open(state.db.clone())
        .ok()?
        .host_id()
        .ok()?;
    let step = StepRequest {
        model: ModelCheck {
            provider: profile.provider,
            method: profile.method,
            model: model.to_owned(),
            research_mode: state
                .db
                .registered_workspace_mode(&assignment.workspace_id)
                .ok()?,
        },
        input: request.input.clone(),
        context_usage: request.context_usage,
        tools,
        instructions,
        reasoning_effort: reasoning_effort.map(str::to_owned),
    };
    for id in ids {
        if id == local_id || id == LOCAL_HOST {
            continue;
        }
        let Some(peer) = peer(state, &id) else {
            continue;
        };
        let response = post_json::<StepResponse, _>(
            &peer.endpoint,
            &peer.control_token,
            STEP_PATH,
            &step,
            Duration::from_secs(300),
        )
        .await;
        match response {
            Ok(StepResponse {
                result: InferenceResult::Failed { .. },
            }) => continue,
            Ok(StepResponse { result }) => return Some(result),
            Err(error) => beale_host_log::error!("Inference peer unavailable: {error:#}"),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use beale_contracts::compute::{Cluster, Inventory, Member, WorkspaceScope};
    use tower::ServiceExt;

    #[test]
    fn only_server_members_route_inference() {
        let id = uuid::Uuid::new_v4();
        let inventory = Inventory {
            clusters: vec![Cluster {
                id,
                name: "Example cluster".into(),
                members: vec![
                    Member {
                        id: MemberId::Server {
                            id: "server-example".into(),
                        },
                        label: "Example server".into(),
                    },
                    Member {
                        id: MemberId::Vm {
                            host: "compute-example".into(),
                            id: "vm-example".into(),
                        },
                        label: "Example VM".into(),
                    },
                ],
                workspace_scope: WorkspaceScope::default(),
            }],
            containers: vec![],
        };
        assert_eq!(server_ids(&inventory, id), ["server-example"]);
    }

    #[tokio::test]
    async fn inference_peer_routes_reject_client_and_missing_tokens() {
        let root =
            std::env::temp_dir().join(format!("beale-inference-example-{}", uuid::Uuid::new_v4()));
        let app = crate::router(
            "example-client-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        for path in [CHECK_PATH, STEP_PATH] {
            let body = if path == CHECK_PATH {
                r#"{"provider":1,"method":1,"model":"model-example"}"#
            } else {
                r#"{"model":{"provider":1,"method":1,"model":"model-example"},"input":[],"tools":[],"instructions":"Example","reasoning_effort":null}"#
            };
            for token in [None, Some("example-client-token")] {
                let mut request = Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("content-type", "application/json");
                if let Some(token) = token {
                    request = request.header("authorization", format!("Bearer {token}"));
                }
                let response = app
                    .clone()
                    .oneshot(request.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            }
        }
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
}
