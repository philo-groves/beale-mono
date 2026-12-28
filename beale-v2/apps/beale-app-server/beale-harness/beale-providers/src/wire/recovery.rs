//! Bounded recovery for ambiguous subscription stream rejections. Never retain
//! upstream messages: they may echo conversation content or credentials.
use super::{FailureKind, ProviderFailure, ProviderStep, safe_diagnostic_id};
use anyhow::Result;
use serde_json::Value;
use std::future::Future;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RequestIssue {
    #[default]
    Unspecified,
    ContextLimit,
    InvalidPrompt,
    Conversation,
    ToolSchema,
    EncryptedState,
    Parameter,
    Access,
    ProgramUnsupported,
    Quota,
}

impl RequestIssue {
    pub(super) fn classify(detail: &Value, code: Option<&str>) -> Self {
        if !matches!(
            code,
            None | Some(
                "invalid_request_error"
                    | "invalid_prompt"
                    | "bad_request"
                    | "context_length_exceeded"
                    | "context_window_exceeded"
                    | "invalid_encrypted_content"
                    | "insufficient_quota"
                    | "billing_hard_limit_reached"
                    | "billing_not_active"
                    | "invalid_api_key"
                    | "invalid_token"
                    | "token_expired"
                    | "authentication_error"
                    | "permission_denied"
                    | "model_access_denied"
                    | "model_not_found"
                    | "access_program_not_enabled"
            )
        ) {
            return Self::Unspecified;
        }
        let message = detail
            .pointer("/response/error/message")
            .or_else(|| detail.pointer("/error/message"))
            .or_else(|| detail.get("message"))
            .or_else(|| detail.get("detail"))
            .and_then(Value::as_str)
            .filter(|message| message.len() <= 8_192)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let contains = |phrases: &[&str]| phrases.iter().any(|phrase| message.contains(phrase));
        if message.contains("daybreak")
            && contains(&[
                "isn't available for this model",
                "is not available for this model",
                "not supported by this model",
            ])
        {
            Self::ProgramUnsupported
        } else if matches!(
            code,
            Some("context_length_exceeded" | "context_window_exceeded")
        ) || contains(&[
            "context length",
            "context window",
            "too many tokens",
            "input is too long",
        ]) {
            Self::ContextLimit
        } else if matches!(code, Some("invalid_encrypted_content"))
            || contains(&["encrypted content", "encrypted_content"])
        {
            Self::EncryptedState
        } else if contains(&[
            "tool output",
            "tool result",
            "function_call",
            "call_id",
            "reasoning item",
        ]) {
            Self::Conversation
        } else if contains(&[
            "tool schema",
            "function schema",
            "invalid schema",
            "invalid tool",
        ]) {
            Self::ToolSchema
        } else if matches!(
            code,
            Some("insufficient_quota" | "billing_hard_limit_reached" | "billing_not_active")
        ) || contains(&["quota", "billing", "usage limit", "spend limit"])
        {
            Self::Quota
        } else if matches!(
            code,
            Some(
                "invalid_api_key"
                    | "invalid_token"
                    | "token_expired"
                    | "authentication_error"
                    | "permission_denied"
                    | "model_access_denied"
                    | "model_not_found"
                    | "access_program_not_enabled"
            )
        ) || contains(&[
            "api key",
            "authentication",
            "not authorized",
            "permission",
            "access denied",
            "does not have access",
        ]) {
            Self::Access
        } else if detail
            .pointer("/response/error/param")
            .or_else(|| detail.pointer("/error/param"))
            .or_else(|| detail.get("param"))
            .is_some_and(|param| !param.is_null())
            || contains(&[
                "invalid parameter",
                "unsupported parameter",
                "unknown parameter",
                "missing required parameter",
                "invalid argument",
                "invalid value",
                "unsupported value",
                "not supported",
            ])
        {
            Self::Parameter
        } else if code == Some("invalid_prompt") {
            Self::InvalidPrompt
        } else {
            Self::Unspecified
        }
    }

    pub(super) fn message(self) -> Option<&'static str> {
        match self {
            Self::Unspecified => None,
            Self::InvalidPrompt => Some(
                "The provider rejected this prompt (invalid_prompt). Its reason could not be classified; operator investigation is required.",
            ),
            Self::ContextLimit => {
                Some("The provider rejected the conversation because it exceeds its context limit.")
            }
            Self::Conversation => {
                Some("The provider rejected the conversation's tool or reasoning history.")
            }
            Self::ToolSchema => Some("The provider rejected a tool definition."),
            Self::EncryptedState => {
                Some("The provider could not validate the conversation's encrypted state.")
            }
            Self::Parameter => Some("The provider rejected a request parameter."),
            Self::Access => {
                Some("The provider rejected this request's credentials or access permissions.")
            }
            Self::ProgramUnsupported => Some(
                "The selected model does not support the requested Daybreak program. Check the configured model/program combination.",
            ),
            Self::Quota => {
                Some("The provider rejected this request because of a billing or usage limit.")
            }
        }
    }
}

pub(super) fn ambiguous_stream_rejection(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<ProviderFailure>()
        .is_some_and(|failure| {
            matches!(failure.kind, FailureKind::Failed)
                && failure.code.as_deref() == Some("invalid_request_error")
                && failure.issue == RequestIssue::Unspecified
                && failure.param.is_none()
        })
}

/// This retry is local to one inference operation. The ordinary retry policy
/// still treats invalid requests as permanent, so a second rejection cannot
/// become an unbounded loop. Callers must reuse the exact prepared request.
pub(super) async fn subscription_step<F, Fut>(
    initial_attempt: u8,
    mut send: F,
) -> Result<ProviderStep>
where
    F: FnMut(u8) -> Fut,
    Fut: Future<Output = Result<ProviderStep>>,
{
    let first = send(initial_attempt).await;
    if initial_attempt == 0 && first.as_ref().is_err_and(ambiguous_stream_rejection) {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        return send(1).await;
    }
    first
}

pub(super) fn log_failure(
    error: &anyhow::Error,
    transport: &str,
    attempt: u8,
    client_request_id: &str,
    upstream_request_id: Option<&str>,
    body: &Value,
) {
    beale_host_log::error!(
        "{}",
        failure_diagnostic(
            error,
            transport,
            attempt,
            client_request_id,
            upstream_request_id,
            body
        )
    );
}

fn failure_diagnostic(
    error: &anyhow::Error,
    transport: &str,
    attempt: u8,
    client_request_id: &str,
    upstream_request_id: Option<&str>,
    body: &Value,
) -> String {
    let failure = error.downcast_ref::<ProviderFailure>();
    let detail = failure.map_or_else(
        || "kind=TransportOrValidation".to_owned(),
        |failure| {
            format!(
                "kind={:?} code={} param={} issue={:?} response_id={} {}",
                failure.kind,
                failure.code.as_deref().unwrap_or("unavailable"),
                failure.param.as_deref().unwrap_or("unavailable"),
                failure.issue,
                failure.response_id.as_deref().unwrap_or("unavailable"),
                failure
                    .http
                    .as_ref()
                    .map_or_else(|| "http_metadata=unavailable".into(), ToString::to_string),
            )
        },
    );
    let session_retryable = super::provider_error_retryable(error);
    let local_retry = attempt == 0 && ambiguous_stream_rejection(error);
    format!(
        "Provider request failed transport={} model={} invalid_request_attempt={} {} client_request_id={} upstream_request_id={} prepared_input_items={} prepared_request_bytes={} invalid_request_retry={} session_retryable={} retry_eligibility={}",
        transport,
        safe_diagnostic_id(body["model"].as_str()).unwrap_or("unavailable"),
        attempt + 1,
        detail,
        safe_diagnostic_id(Some(client_request_id)).unwrap_or("unavailable"),
        safe_diagnostic_id(upstream_request_id).unwrap_or("unavailable"),
        body["input"].as_array().map_or(0, Vec::len),
        serde_json::to_vec(body).map_or(0, |bytes| bytes.len()),
        local_retry,
        session_retryable,
        if local_retry {
            "local_invalid_request"
        } else if session_retryable {
            "session_backoff"
        } else {
            "none"
        },
    )
}

#[cfg(test)]
mod tests {
    use super::super::{
        AuthMode, Provider, WireShape, provider_error_message, provider_error_retryable,
        read_tool_events, rejected_failure, terminal_failure,
    };
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn detail_envelopes_distinguish_model_program_incompatibility_without_echoing_text() {
        let failure=rejected_failure(403,br#"{"detail":"Daybreak isn't available for this model. example-private-upstream-marker"}"#);
        assert_eq!(failure.issue, RequestIssue::ProgramUnsupported);
        let error: anyhow::Error = failure.into();
        assert!(!provider_error_retryable(&error));
        let message = provider_error_message(Provider::OpenAi, AuthMode::Subscription, &error);
        assert!(message.contains("unsupported model/Daybreak-program"));
        assert!(!format!("{error:#}").contains("private-upstream-marker"));
        assert!(!message.contains("private-upstream-marker"));
    }

    #[test]
    fn forbidden_diagnostics_include_shape_and_model_without_upstream_text() {
        for body in [
            b"<html>example-upstream-secret</html>".as_slice(),
            b"",
            b"{bad-json}",
        ] {
            let error: anyhow::Error = rejected_failure(403, body).into();
            let request = json!({"model":"model-example","input":[{"role":"user","content":"example-prompt-secret"}]});
            let diagnostic = failure_diagnostic(
                &error,
                "codex_websocket",
                0,
                "client-example",
                None,
                &request,
            );
            assert!(diagnostic.contains("http_status=403"));
            assert!(diagnostic.contains("model=model-example"));
            assert!(diagnostic.contains("rejection_body="));
            assert!(diagnostic.contains("retry_eligibility=none"));
            assert!(!diagnostic.contains("secret"));
            assert!(!provider_error_retryable(&error));
        }
    }

    #[test]
    fn overload_diagnostics_distinguish_session_backoff_from_local_recovery() {
        let body = json!({"input":[{"role":"user","content":"example-private-content"}],"tools":[{"name":"example_private_tool"}]});
        let error = terminal_failure(&json!({"response":{"id":"response-example","error":{"code":"server_is_overloaded","message":"example-upstream-secret"}}}), FailureKind::Failed).into();
        let diagnostic = failure_diagnostic(
            &error,
            "codex_websocket",
            0,
            "request-example",
            Some("upstream-example"),
            &body,
        );
        for field in [
            "transport=codex_websocket",
            "invalid_request_attempt=1",
            "invalid_request_retry=false",
            "session_retryable=true",
            "retry_eligibility=session_backoff",
            "upstream_request_id=upstream-example",
        ] {
            assert!(diagnostic.contains(field), "{field}");
        }
        for secret in [
            "example-private-content",
            "example_private_tool",
            "example-upstream-secret",
        ] {
            assert!(!diagnostic.contains(secret));
        }
        let network = anyhow::anyhow!("example-network-secret");
        assert!(
            !failure_diagnostic(&network, "codex_sse", 0, "request-example", None, &body)
                .contains("example-network-secret")
        );
        let invalid = terminal_failure(&rejection(), FailureKind::Failed).into();
        assert!(
            failure_diagnostic(&invalid, "codex_sse", 0, "request-example", None, &body)
                .contains("retry_eligibility=local_invalid_request")
        );
        assert!(
            failure_diagnostic(&invalid, "codex_sse", 1, "request-example", None, &body)
                .contains("retry_eligibility=none")
        );
    }

    fn rejection() -> Value {
        json!({"type":"response.failed","response":{"id":"resp-example","error":{"code":"invalid_request_error","message":"Example request rejected"}}})
    }

    async fn stream(events: Vec<Value>) -> Result<ProviderStep> {
        let frames = events
            .into_iter()
            .map(|event| Ok(format!("data: {event}\n\n").into_bytes()))
            .collect::<Vec<_>>();
        read_tool_events(
            futures_util::stream::iter(frames),
            WireShape::Responses,
            None,
        )
        .await
    }

    #[tokio::test(start_paused = true)]
    async fn ambiguous_rejection_retries_once_without_returning_partial_tool_calls() {
        let attempts = Cell::new(0);
        let started = tokio::time::Instant::now();
        let result = subscription_step(0, |attempt| {
            attempts.set(attempts.get() + 1);
            async move {
                if attempt == 0 {
                    stream(vec![json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"discarded-example","name":"example_read","arguments":"{}"}}), rejection()]).await
                } else {
                    stream(vec![json!({"type":"response.completed","response":{"id":"resp-recovered-example","output":[{"type":"function_call","call_id":"accepted-example","name":"example_read","arguments":"{}"}]}})]).await
                }
            }
        }).await.unwrap();
        assert_eq!(attempts.get(), 2);
        assert!(started.elapsed() >= std::time::Duration::from_secs(1));
        assert_eq!(result.calls.len(), 1);
        assert_eq!(result.calls[0].id, "accepted-example");
        assert_eq!(
            result.response_id.as_deref(),
            Some("resp-recovered-example")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_rejection_remains_permanent_after_one_retry() {
        let attempts = Cell::new(0);
        let error = subscription_step(0, |_| {
            attempts.set(attempts.get() + 1);
            stream(vec![rejection()])
        })
        .await
        .unwrap_err();
        assert_eq!(attempts.get(), 2);
        assert!(!provider_error_retryable(&error));
    }

    #[tokio::test(start_paused = true)]
    async fn known_rejections_and_http_errors_do_not_enter_stream_recovery() {
        let mut cases = vec![];
        for (code, message, param) in [
            (
                "invalid_request_error",
                "Invalid value for a setting",
                Value::Null,
            ),
            (
                "invalid_request_error",
                "Example parameter problem",
                json!("tools[0]"),
            ),
            (
                "invalid_request_error",
                "Example parameter problem",
                json!("private invalid field / value"),
            ),
            (
                "invalid_request_error",
                "Input exceeds the context window",
                Value::Null,
            ),
            (
                "invalid_request_error",
                "Invalid encrypted content",
                Value::Null,
            ),
            (
                "invalid_request_error",
                "Tool output has no matching call_id",
                Value::Null,
            ),
            ("invalid_request_error", "Invalid tool schema", Value::Null),
            (
                "invalid_request_error",
                "Billing limit reached",
                Value::Null,
            ),
            ("invalid_request_error", "Access denied", Value::Null),
            (
                "invalid_request_error",
                "Blocked for safety reasons",
                Value::Null,
            ),
            ("content_filter", "Example refusal", Value::Null),
            ("invalid_api_key", "Example invalid credential", Value::Null),
        ] {
            cases.push(terminal_failure(
                &json!({"error":{"code":code,"message":message,"param":param}}),
                FailureKind::Failed,
            ));
        }
        cases.push(rejected_failure(
            400,
            &serde_json::to_vec(&json!({"error":{"code":"invalid_request_error"}})).unwrap(),
        ));
        for failure in cases {
            let mut failure = Some(failure);
            let attempts = Cell::new(0);
            let error = subscription_step(0, |_| {
                attempts.set(attempts.get() + 1);
                let error = failure
                    .take()
                    .expect("permanent failure must not be retried");
                async { Err(error.into()) }
            })
            .await
            .unwrap_err();
            assert_eq!(attempts.get(), 1);
            assert!(!provider_error_retryable(&error));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn invalid_prompt_preserves_safe_input_or_policy_classification_without_retry() {
        for (message, issue, policy) in [
            (
                "Synthetic rejection: example-private-marker",
                RequestIssue::InvalidPrompt,
                false,
            ),
            (
                "Input exceeds the context window: example-private-marker",
                RequestIssue::ContextLimit,
                false,
            ),
            (
                "Tool output has no matching call_id: example-private-marker",
                RequestIssue::Conversation,
                false,
            ),
            (
                "Invalid tool schema: example-private-marker",
                RequestIssue::ToolSchema,
                false,
            ),
            (
                "Your prompt was flagged as potentially violating our usage policy: example-private-marker",
                RequestIssue::InvalidPrompt,
                true,
            ),
        ] {
            let event = json!({"type":"response.failed","response":{"id":"response-example","error":{"code":"invalid_prompt","message":message}}});
            let error = stream(vec![event.clone()]).await.unwrap_err();
            let failure = error.downcast_ref::<ProviderFailure>().unwrap();
            assert_eq!(failure.issue, issue);
            assert_eq!(super::super::provider_error_safeguard(&error), policy);
            assert_eq!(
                super::super::provider_error_prompt_rejected(&error),
                !policy
            );
            assert!(!provider_error_retryable(&error));
            assert!(!format!("{error:?}").contains("example-private-marker"));
            let visible = provider_error_message(Provider::OpenAi, AuthMode::Subscription, &error);
            assert!(!visible.contains("example-private-marker"));
            assert!(if policy {
                visible.contains("safety safeguard")
            } else {
                visible == issue.message().unwrap()
            });
            let attempts = Cell::new(0);
            let _ = subscription_step(0, |_| {
                attempts.set(attempts.get() + 1);
                stream(vec![event.clone()])
            })
            .await
            .unwrap_err();
            assert_eq!(attempts.get(), 1);
            for status in [400, 429, 500] {
                let error: anyhow::Error =
                    rejected_failure(status, &serde_json::to_vec(&event["response"]).unwrap())
                        .into();
                assert!(!provider_error_retryable(&error));
                assert!(!super::super::provider_error_rate_limited(&error));
            }
        }
    }

    #[test]
    fn classified_diagnostics_retain_no_raw_upstream_message() {
        for (message, issue) in [
            (
                "Maximum context length exceeded",
                RequestIssue::ContextLimit,
            ),
            (
                "Missing tool output for function_call",
                RequestIssue::Conversation,
            ),
            ("Invalid schema for function", RequestIssue::ToolSchema),
            ("Invalid encrypted_content", RequestIssue::EncryptedState),
            ("Unsupported parameter", RequestIssue::Parameter),
            ("Authentication failed", RequestIssue::Access),
            ("Usage limit reached", RequestIssue::Quota),
        ] {
            let error: anyhow::Error = terminal_failure(&json!({"response":{"id":"resp-example","error":{"type":"invalid_request_error","message":format!("{message}: example-secret-marker")}}}), FailureKind::Failed).into();
            let failure = error.downcast_ref::<ProviderFailure>().unwrap();
            assert_eq!(failure.issue, issue);
            assert_eq!(failure.response_id.as_deref(), Some("resp-example"));
            assert!(!format!("{error:?}").contains("example-secret-marker"));
            let visible = provider_error_message(Provider::OpenAi, AuthMode::Subscription, &error);
            assert!(!visible.contains("example-secret-marker"));
            assert_eq!(visible, issue.message().unwrap());
        }
        let failure = terminal_failure(
            &json!({"response":{"id":"private unsafe / identifier","error":{"type":"server_error","message":"Example context window issue"}}}),
            FailureKind::Failed,
        );
        assert_eq!(failure.issue, RequestIssue::Unspecified);
        assert!(failure.response_id.is_none());
    }
}
