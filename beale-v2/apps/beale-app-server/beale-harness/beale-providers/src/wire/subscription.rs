//! Subscription Responses transport. Credentials and routing state stay host-only.
use super::*;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio_tungstenite::{connect_async_with_config, tungstenite::protocol::WebSocketConfig};

const SSE_COOLDOWN: Duration = Duration::from_secs(300);
pub(in crate::wire) mod pool;

#[derive(Clone, Copy)]
pub(super) struct Subscription<'a> {
    pub credential: &'a crate::codex::CodexCredential,
    pub cyber_program: Option<&'a str>,
    pub endpoint: &'a str,
}

/// Partition sockets by credentials, endpoint and request configuration without
/// retaining another plaintext token or exposing identity in diagnostics.
pub(super) fn connection_scope(
    endpoint: &str,
    token: &str,
    account: &str,
    body: &Value,
) -> [u8; 32] {
    // Changes to inference options require a full response.create, not a new
    // TCP/TLS connection. Account, model, program and affinity remain isolated.
    let config = if endpoint == "api_websocket" {
        body.clone()
    } else {
        json!({"model":body["model"],"access_programs":body["access_programs"],"cyber_program":body["cyber_program"],"prompt_cache_key":body["prompt_cache_key"]})
    };
    let mut digest = Sha256::new();
    for part in [endpoint, token, account, &config.to_string()] {
        digest.update(part.len().to_be_bytes());
        digest.update(part.as_bytes());
    }
    digest.finalize().into()
}

pub(super) fn request_scope(body: &Value) -> [u8; 32] {
    let mut config = body.clone();
    if let Some(fields) = config.as_object_mut() {
        fields.remove("input");
    }
    Sha256::digest(config.to_string().as_bytes()).into()
}

impl OpenAiConnection {
    pub(super) fn reset_stream(&mut self) {
        self.socket = None;
        self.previous_response_id = None;
        self.known_input.clear();
        self.known_tools.clear();
        self.socket_request_id = None;
        self.upstream_request_id = None;
        self.known_options = None;
    }

    pub(super) fn discard_continuation(&mut self) {
        self.previous_response_id = None;
        self.known_input.clear();
        self.known_tools.clear();
        self.known_options = None;
    }

    pub(super) fn bind_scope(&mut self, scope: [u8; 32]) {
        if self.scope != Some(scope) {
            *self = Self {
                scope: Some(scope),
                ..Self::default()
            };
        }
    }
}

fn socket_request(
    subscription: Subscription<'_>,
    body: &Value,
    client_request_id: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>> {
    let mut endpoint = url::Url::parse(subscription.endpoint)?;
    let scheme = match endpoint.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => bail!("Invalid subscription endpoint scheme"),
    };
    endpoint
        .set_scheme(scheme)
        .map_err(|_| anyhow::anyhow!("Invalid subscription endpoint"))?;
    let mut request = endpoint.as_str().into_client_request()?;
    for (name, value) in [
        (
            "authorization",
            format!("Bearer {}", subscription.credential.access_token),
        ),
        (
            "chatgpt-account-id",
            subscription.credential.account_id.clone(),
        ),
        ("originator", CODEX_ORIGINATOR.to_owned()),
        ("user-agent", BEALE_USER_AGENT.to_owned()),
        ("x-client-request-id", client_request_id.to_owned()),
        ("openai-beta", "responses_websockets=2026-02-06".to_owned()),
    ] {
        request
            .headers_mut()
            .insert(name, HeaderValue::from_str(&value)?);
    }
    request.headers_mut().extend(cache::codex_headers(body));
    Ok(request)
}

/// Only transport failures select SSE. Provider rejections, output limits,
/// safeguards and access-program mismatches keep their ordinary semantics.
fn fallback_reason(error: &anyhow::Error) -> Option<&'static str> {
    if provider_error_safeguard(error) || error.downcast_ref::<DaybreakSelectionError>().is_some() {
        return None;
    }
    if let Some(failure) = error.downcast_ref::<ProviderFailure>() {
        if failure.code.as_deref() == Some("websocket_connection_limit_reached") {
            return Some("connection_lifetime_limit");
        }
        return match failure.kind {
            FailureKind::StreamEnded => Some("stream_disconnected"),
            FailureKind::Http(404 | 405 | 426 | 501)
                if failure.code.is_none()
                    && failure.issue == recovery::RequestIssue::Unspecified =>
            {
                Some("upgrade_unsupported")
            }
            _ => None,
        };
    }
    if error
        .downcast_ref::<tokio::time::error::Elapsed>()
        .is_some()
    {
        return Some("transport_timeout");
    }
    use tokio_tungstenite::tungstenite::Error;
    match error.downcast_ref::<Error>() {
        Some(
            Error::Io(_)
            | Error::Tls(_)
            | Error::ConnectionClosed
            | Error::AlreadyClosed
            | Error::Protocol(_),
        ) => Some("connection_failed"),
        _ => None,
    }
}

impl ProviderClient {
    pub(super) async fn codex_infer(
        &self,
        request: ToolStepRequest<'_>,
        subscription: Subscription<'_>,
        progress: Option<&mpsc::Sender<ProviderProgress>>,
        connection: &mut OpenAiConnection,
    ) -> Result<ProviderStep> {
        let body = codex_request_body(request, subscription.cyber_program);
        connection.bind_scope(connection_scope(
            subscription.endpoint,
            &subscription.credential.access_token,
            &subscription.credential.account_id,
            &body,
        ));
        let mut local_attempt = 0;
        if !connection
            .sse_until
            .is_some_and(|until| tokio::time::Instant::now() < until)
        {
            // One retry for an ambiguous invalid request, independently of the
            // session's overload backoff. A lost continuation gets one full replay.
            let mut replayed = false;
            loop {
                let client_request_id = connection
                    .socket_request_id
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let result = self
                    .codex_socket_send(
                        &body,
                        subscription,
                        progress,
                        connection,
                        &client_request_id,
                    )
                    .await;
                match result {
                    Ok(step) => return Ok(step),
                    Err(error) => {
                        let upstream_request_id = connection.upstream_request_id.clone();
                        connection.reset_stream();
                        recovery::log_failure(
                            &error,
                            "codex_websocket",
                            local_attempt,
                            &client_request_id,
                            upstream_request_id.as_deref(),
                            &body,
                        );
                        log_daybreak_mismatch(
                            &error,
                            "codex_websocket",
                            request.model,
                            Some(&client_request_id),
                            upstream_request_id.as_deref(),
                        );
                        if !replayed
                            && error
                                .downcast_ref::<ProviderFailure>()
                                .is_some_and(|failure| {
                                    failure.code.as_deref() == Some("previous_response_not_found")
                                })
                        {
                            replayed = true;
                            beale_host_log::info!(
                                "Subscription transport recovery transport=codex_websocket action=replay_full_input reason=previous_response_not_found"
                            );
                            continue;
                        }
                        if local_attempt == 0 && recovery::ambiguous_stream_rejection(&error) {
                            local_attempt = 1;
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                        let Some(reason) = fallback_reason(&error) else {
                            return Err(error);
                        };
                        connection.sse_until = Some(tokio::time::Instant::now() + SSE_COOLDOWN);
                        beale_host_log::info!(
                            "Subscription transport fallback from=codex_websocket to=codex_sse reason={} cooldown_seconds={} replay=full_input",
                            reason,
                            SSE_COOLDOWN.as_secs()
                        );
                        break;
                    }
                }
            }
        }
        // The SSE request always carries the complete prepared conversation;
        // partial streamed tool calls never reach the executor.
        self.codex_send(
            request,
            subscription.credential,
            subscription.cyber_program,
            progress,
            subscription.endpoint,
            local_attempt,
        )
        .await
    }

    async fn codex_socket_send(
        &self,
        body: &Value,
        subscription: Subscription<'_>,
        progress: Option<&mpsc::Sender<ProviderProgress>>,
        connection: &mut OpenAiConnection,
        client_request_id: &str,
    ) -> Result<ProviderStep> {
        if connection.socket.is_none() {
            let handshake = socket_request(subscription, body, client_request_id)?;
            let config = WebSocketConfig::default()
                .max_message_size(Some(MAX_EVENT_BYTES))
                .max_frame_size(Some(MAX_EVENT_BYTES));
            connection.reset_stream();
            // Bound upgrade bursts without retrying rejected handshakes.
            let _upgrade = self.subscription_connections.upgrade().await?;
            let (socket, response) = tokio::time::timeout(
                Duration::from_secs(15),
                connect_async_with_config(handshake, Some(config), false),
            )
            .await?
            .map_err(|error| match error {
                tokio_tungstenite::tungstenite::Error::Http(response) => {
                    connection.upstream_request_id = response
                        .headers()
                        .get("x-request-id")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| safe_diagnostic_id(Some(value)))
                        .map(str::to_owned);
                    anyhow::Error::new(rejected_handshake(&response))
                }
                other => other.into(),
            })?;
            connection.socket_request_id = Some(client_request_id.to_owned());
            connection.upstream_request_id = response
                .headers()
                .get("x-request-id")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| safe_diagnostic_id(Some(value)))
                .map(str::to_owned);
            connection.socket = Some(socket);
            beale_host_log::info!("Subscription WebSocket connected transport=codex_websocket");
        }
        let input = body["input"]
            .as_array()
            .context("Missing subscription input")?;
        let tools = body["tools"]
            .as_array()
            .context("Missing subscription tools")?;
        let options = request_scope(body);
        let incremental =
            connection.can_continue(input, tools) && connection.known_options == Some(options);
        let payload = websocket_body(
            body.clone(),
            if incremental {
                &input[connection.known_input.len()..]
            } else {
                input
            },
            if incremental {
                connection.previous_response_id.as_deref()
            } else {
                None
            },
        );
        // Take ownership before awaiting: cancellation must discard a socket
        // that may still have unread events from an unfinished response.
        let mut socket = connection
            .socket
            .take()
            .context("OpenAI WebSocket is unavailable")?;
        connection.previous_response_id = None;
        connection.known_input.clear();
        connection.known_tools.clear();
        let step = tokio::time::timeout(Duration::from_secs(120), async {
            socket
                .send(Message::Text(payload.to_string().into()))
                .await?;
            read_openai_socket(&mut socket, progress, subscription.cyber_program).await
        })
        .await??;
        connection.known_input = input.clone();
        connection.known_input.extend(step.continuation.clone());
        connection.known_tools = tools.clone();
        connection.previous_response_id = step.response_id.clone();
        connection.known_options = Some(options);
        connection.socket = Some(socket);
        connection.sse_until = None;
        Ok(step)
    }
}

#[cfg(test)]
mod tests;
