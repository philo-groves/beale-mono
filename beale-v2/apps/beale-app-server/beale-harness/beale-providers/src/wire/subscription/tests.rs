use super::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::http::HeaderMap;

enum Exchange {
    Socket(Vec<Vec<Value>>),
    Http(u16, String),
}

#[derive(Clone)]
struct Captured {
    method: String,
    headers: HeaderMap,
    body: Option<Value>,
}

struct Server {
    endpoint: String,
    captured: Arc<Mutex<Vec<Captured>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[allow(
    clippy::result_large_err,
    reason = "Tungstenite fixes the handshake callback error type."
)]
async fn server(exchanges: Vec<Exchange>) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/responses", listener.local_addr().unwrap());
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = captured.clone();
    let task = tokio::spawn(async move {
        for exchange in exchanges {
            let (mut stream, _) = listener.accept().await.unwrap();
            match exchange {
                Exchange::Socket(turns) => {
                    let records = records.clone();
                    let handshake = records.clone();
                    let mut socket = tokio_tungstenite::accept_hdr_async(stream, move |request: &tokio_tungstenite::tungstenite::handshake::server::Request, mut response: tokio_tungstenite::tungstenite::handshake::server::Response| {
                        handshake.lock().unwrap().push(Captured { method:"GET".into(), headers:request.headers().clone(), body:None });
                        response.headers_mut().insert("x-request-id", HeaderValue::from_static("upgrade-example"));
                        Ok(response)
                    }).await.unwrap();
                    for events in turns {
                        let message = socket.next().await.unwrap().unwrap();
                        let body: Value = serde_json::from_slice(&message.into_data()).unwrap();
                        records.lock().unwrap().push(Captured {
                            method: "WS".into(),
                            headers: HeaderMap::new(),
                            body: Some(body),
                        });
                        if events.is_empty() {
                            socket.close(None).await.unwrap();
                            break;
                        }
                        for event in events {
                            socket
                                .send(Message::Text(event.to_string().into()))
                                .await
                                .unwrap();
                        }
                    }
                }
                Exchange::Http(status, body) => {
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        head.push(stream.read_u8().await.unwrap());
                        assert!(head.len() < 16_384);
                    }
                    let head = String::from_utf8(head).unwrap();
                    let method = head.split_whitespace().next().unwrap().to_owned();
                    let mut headers = HeaderMap::new();
                    for line in head.split("\r\n").skip(1).filter(|line| !line.is_empty()) {
                        let (name, value) = line.split_once(':').unwrap();
                        headers.insert(
                            tokio_tungstenite::tungstenite::http::header::HeaderName::from_bytes(
                                name.as_bytes(),
                            )
                            .unwrap(),
                            HeaderValue::from_str(value.trim()).unwrap(),
                        );
                    }
                    let len = headers
                        .get("content-length")
                        .map_or(0, |value| value.to_str().unwrap().parse::<usize>().unwrap());
                    let mut input = vec![0; len];
                    stream.read_exact(&mut input).await.unwrap();
                    records.lock().unwrap().push(Captured {
                        method,
                        headers,
                        body: (!input.is_empty()).then(|| serde_json::from_slice(&input).unwrap()),
                    });
                    stream.write_all(format!("HTTP/1.1 {status} Example\r\nContent-Type: text/event-stream\r\nX-Request-Id: req-http-example\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                }
            }
        }
    });
    Server {
        endpoint,
        captured,
        task,
    }
}

fn completed(id: &str, output: Vec<Value>) -> Value {
    json!({"type":"response.completed","response":{"id":id,"output":output,"usage":{"input_tokens":12,"output_tokens":3}}})
}

fn failure(code: &str) -> Value {
    json!({"type":"response.failed","response":{"id":"response-failed-example","error":{"code":code,"message":"Example upstream detail"}}})
}

#[tokio::test]
async fn forbidden_handshake_and_sse_keep_metadata_without_retry_or_fallback() {
    for sse in [false, true] {
        let rejection = Exchange::Http(403, json!({"error":{"code":"model_access_denied","message":"example-private-upstream-marker"}}).to_string());
        // A fresh connection resets its cooldown with its scope. Enter SSE
        // through an allowed upgrade rejection, never by retrying a 403.
        let exchanges = if sse {
            vec![Exchange::Http(426, String::new()), rejection]
        } else {
            vec![rejection]
        };
        let server = server(exchanges).await;
        let mut connection = OpenAiConnection::default();
        let error = infer(
            &server,
            &[json!({"role":"user","content":"Example request"})],
            &mut connection,
        )
        .await
        .unwrap_err();
        assert!(!provider_error_retryable(&error));
        let detail = error
            .downcast_ref::<ProviderFailure>()
            .unwrap()
            .http
            .as_ref()
            .unwrap();
        assert_eq!(detail.status, 403);
        assert!(detail.to_string().contains(if sse {
            "rejection_phase=http_response"
        } else {
            "rejection_phase=websocket_upgrade"
        }));
        assert!(detail.to_string().contains(if sse {
            "inference_payload_sent=unknown"
        } else {
            "inference_payload_sent=false"
        }));
        assert_eq!(
            detail.upstream_request_id.as_deref(),
            Some("req-http-example")
        );
        assert!(detail.to_string().contains("rejection_body=json"));
        assert!(!format!("{error:#}").contains("private-upstream-marker"));
        assert!(
            provider_error_message(Provider::OpenAi, AuthMode::Subscription, &error)
                .contains("access-permission")
        );
        let records = server.captured.lock().unwrap();
        assert_eq!(records.len(), if sse { 2 } else { 1 });
        assert_eq!(
            records.last().unwrap().method,
            if sse { "POST" } else { "GET" }
        );
    }
}

#[tokio::test]
async fn empty_upgrade_403_keeps_the_prepared_inference_local() {
    let server = server(vec![Exchange::Http(403, String::new())]).await;
    let error = infer(
        &server,
        &[json!({"role":"user","content":"example-private-prepared-prompt"})],
        &mut OpenAiConnection::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(fallback_reason(&error), None);
    assert!(!provider_error_retryable(&error));
    let message = provider_error_message(Provider::OpenAi, AuthMode::Subscription, &error);
    assert!(message.contains("before this inference payload was sent"));
    let metadata = error
        .downcast_ref::<ProviderFailure>()
        .unwrap()
        .http
        .as_ref()
        .unwrap()
        .to_string();
    assert!(metadata.contains("rejection_phase=websocket_upgrade"));
    assert!(metadata.contains("inference_payload_sent=false"));
    assert!(!format!("{error:#}").contains("private-prepared-prompt"));
    let captured = server.captured.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].method, "GET");
    assert!(captured[0].body.is_none());
    assert_eq!(captured[0].headers["originator"], "beale");
    assert_eq!(captured[0].headers["user-agent"], BEALE_USER_AGENT);
}

#[tokio::test]
async fn independent_review_calls_reuse_transport_without_previous_conversation() {
    let server = server(vec![Exchange::Socket(vec![
        vec![completed("review-one-example", vec![])],
        vec![completed("review-two-example", vec![])],
        vec![completed("review-three-example", vec![])],
    ])])
    .await;
    let client = ProviderClient::new().unwrap();
    let credential = credential();
    let input = vec![json!({"role":"user","content":"Example independent review"})];
    for _ in 0..3 {
        client
            .pooled_codex_step_at(request(&input), &credential, None, None, &server.endpoint)
            .await
            .unwrap();
    }
    let captured = server.captured.lock().unwrap();
    assert_eq!(
        captured.iter().filter(|item| item.method == "GET").count(),
        1
    );
    let requests: Vec<_> = captured
        .iter()
        .filter_map(|item| item.body.as_ref())
        .collect();
    assert_eq!(requests.len(), 3);
    for body in requests {
        assert_eq!(body["input"], json!(input));
        assert!(body.get("previous_response_id").is_none());
    }
}

#[tokio::test]
async fn structured_output_contract_survives_websocket_and_sse_fallback() {
    let output = vec![
        json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"{\"decision\":\"denied\"}"}]}),
    ];
    for sse in [false, true] {
        let event = completed("structured-example", output.clone());
        let exchanges = if sse {
            vec![
                Exchange::Http(405, String::new()),
                Exchange::Http(200, format!("data: {event}\n\n")),
            ]
        } else {
            vec![Exchange::Socket(vec![vec![event]])]
        };
        let server = server(exchanges).await;
        let schema = json!({"type":"object","properties":{"decision":{"type":"string","enum":["approved","denied"]}},"required":["decision"],"additionalProperties":false});
        let input = vec![json!({"role":"user","content":"Review the synthetic operation."})];
        let mut req = request(&input);
        req.response_schema = Some(ResponseSchema {
            name: "example_review",
            schema: &schema,
        });
        let step = ProviderClient::new()
            .unwrap()
            .pooled_codex_step_at(req, &credential(), None, None, &server.endpoint)
            .await
            .unwrap();
        assert_eq!(step.text, "{\"decision\":\"denied\"}");
        let captured = server.captured.lock().unwrap();
        let body = captured.last().unwrap().body.as_ref().unwrap();
        assert_eq!(body["text"]["format"]["schema"], schema);
        assert_eq!(body["text"]["format"]["strict"], true);
        assert!(body.get("previous_response_id").is_none());
    }
}

#[tokio::test]
async fn structured_reviews_use_the_finished_final_message_instead_of_concatenated_deltas() {
    let progress = "Checking the synthetic operation. ";
    let decision = r#"{"decision":"denied","reason":"Excluded example directory."}"#;
    let commentary = json!({"type":"message","role":"assistant","phase":"commentary","status":"completed","content":[{"type":"output_text","text":progress}]});
    let final_answer = json!({"type":"message","role":"assistant","phase":"final_answer","status":"completed","content":[{"type":"output_text","text":decision}]});
    for sse in [false, true] {
        for empty_completed in [false, true] {
            let events = vec![
                json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":progress}),
                json!({"type":"response.output_item.done","output_index":0,"item":commentary}),
                json!({"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":decision}),
                json!({"type":"response.output_item.done","output_index":1,"item":final_answer}),
                completed(
                    "phased-example",
                    if empty_completed {
                        vec![]
                    } else {
                        vec![commentary.clone(), final_answer.clone()]
                    },
                ),
            ];
            let exchanges = if sse {
                vec![
                    Exchange::Http(405, String::new()),
                    Exchange::Http(
                        200,
                        events
                            .iter()
                            .map(|event| format!("data: {event}\n\n"))
                            .collect(),
                    ),
                ]
            } else {
                vec![Exchange::Socket(vec![events])]
            };
            let server = server(exchanges).await;
            let input = vec![json!({"role":"user","content":"Review the synthetic operation."})];
            let step = ProviderClient::new()
                .unwrap()
                .pooled_codex_step_at(request(&input), &credential(), None, None, &server.endpoint)
                .await
                .unwrap();
            assert_eq!(step.text, format!("{progress}{decision}"));
            assert!(serde_json::from_str::<Value>(&step.text).is_err());
            assert_eq!(structured::text(&step).unwrap(), decision);
            assert_eq!(step.continuation[0]["phase"], "commentary");
            assert_eq!(step.continuation[1]["phase"], "final_answer");
        }
    }
}

#[tokio::test]
async fn explicit_structured_refusal_is_not_a_format_retry_or_an_approval() {
    let output = vec![
        json!({"type":"message","role":"assistant","content":[{"type":"refusal","refusal":"example-private-refusal"}]}),
    ];
    let server = server(vec![Exchange::Socket(vec![vec![completed(
        "refused-example",
        output,
    )]])])
    .await;
    let input = vec![json!({"role":"user","content":"Synthetic request"})];
    let step = ProviderClient::new()
        .unwrap()
        .pooled_codex_step_at(request(&input), &credential(), None, None, &server.endpoint)
        .await
        .unwrap();
    let error = check_structured_response(&step, true).unwrap_err();
    assert!(provider_error_safeguard(&error));
    assert!(!provider_error_retryable(&error));
    assert!(!format!("{error:#}").contains("example-private-refusal"));
    assert!(fallback_reason(&error).is_none());
    assert!(check_structured_response(&step, false).is_ok());
}

#[test]
fn invalid_generated_responses_use_bounded_provider_recovery_without_transport_fallback() {
    let error: anyhow::Error =
        terminal_failure(&failure("invalid_response"), FailureKind::Failed).into();
    assert!(provider_error_retryable(&error));
    assert!(fallback_reason(&error).is_none());
    for status in [401, 403] {
        let error: anyhow::Error =
            rejected_failure(status, br#"{"error":{"code":"invalid_response"}}"#).into();
        assert!(!provider_error_retryable(&error));
    }
    let mut blocked = failure("invalid_response");
    blocked["response"]["error"]["message"] =
        json!("Your prompt was flagged as potentially violating our usage policy");
    let error: anyhow::Error = terminal_failure(&blocked, FailureKind::Failed).into();
    assert!(provider_error_safeguard(&error));
    assert!(!provider_error_retryable(&error));
}

#[tokio::test]
async fn changed_options_resend_full_input_without_reopening_subscription_socket() {
    let server = server(vec![Exchange::Socket(vec![
        vec![completed("options-one-example", vec![])],
        vec![completed("options-two-example", vec![])],
    ])])
    .await;
    let client = ProviderClient::new().unwrap();
    let credential = credential();
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut connection = OpenAiConnection::default();
    client
        .codex_step_at(
            request(&input),
            &credential,
            None,
            None,
            &server.endpoint,
            &mut connection,
        )
        .await
        .unwrap();
    let mut changed = request(&input);
    changed.instructions = Some("Changed example instructions");
    changed.reasoning_effort = Some("medium");
    client
        .codex_step_at(
            changed,
            &credential,
            None,
            None,
            &server.endpoint,
            &mut connection,
        )
        .await
        .unwrap();
    let captured = server.captured.lock().unwrap();
    assert_eq!(
        captured.iter().filter(|item| item.method == "GET").count(),
        1
    );
    let body = captured.last().unwrap().body.as_ref().unwrap();
    assert_eq!(body["input"], json!(input));
    assert_eq!(body["instructions"], "Changed example instructions");
    assert!(body.get("previous_response_id").is_none());
}

#[tokio::test]
async fn cancelled_inference_never_returns_an_unread_socket_to_the_pool() {
    let pool = super::pool::Pool::default();
    let key = [7; 32];
    {
        let mut lease = pool.lease(key);
        lease.known_input = vec![json!({"role":"user","content":"Example partial turn"})];
        // In-flight read owns the socket, so cancellation leaves no reusable socket.
        lease.previous_response_id = Some("uncommitted-example".into());
    }
    assert!(pool.lease(key).previous_response_id.is_none());
}

fn credential() -> crate::codex::CodexCredential {
    crate::codex::CodexCredential {
        access_token: "example-token".into(),
        account_id: "example-account".into(),
    }
}

fn request(input: &[Value]) -> ToolStepRequest<'_> {
    ToolStepRequest {
        response_schema: None,
        model: "gpt-6.1-sol",
        input,
        tools: &[],
        instructions: Some("Example instructions"),
        reasoning_effort: Some("high"),
        context_usage: None,
        workspace_root: None,
        research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
    }
}

async fn infer(
    server: &Server,
    input: &[Value],
    connection: &mut OpenAiConnection,
) -> Result<ProviderStep> {
    tokio::time::timeout(
        Duration::from_secs(5),
        ProviderClient::new().unwrap().codex_step_at(
            request(input),
            &credential(),
            None,
            None,
            &server.endpoint,
            connection,
        ),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn subscription_reuses_socket_and_replays_full_input_when_continuation_is_missing() {
    let call = json!({"type":"function_call","call_id":"call-example","name":"example_read","arguments":"{}"});
    let server = server(vec![
        Exchange::Socket(vec![
            vec![completed("response-one-example", vec![call.clone()])],
            vec![failure("previous_response_not_found")],
        ]),
        Exchange::Socket(vec![vec![completed("response-two-example", vec![])]]),
    ])
    .await;
    let mut connection = OpenAiConnection::default();
    let mut input = vec![
        json!({"role":"developer","content":"Example agent instructions"}),
        json!({"role":"user","content":"Example request"}),
    ];
    let first = infer(&server, &input, &mut connection).await.unwrap();
    assert_eq!(first.calls.len(), 1);
    input.extend(first.continuation);
    input.push(
        json!({"type":"function_call_output","call_id":"call-example","output":"Example result"}),
    );
    infer(&server, &input, &mut connection).await.unwrap();
    let records = server.captured.lock().unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|record| record.method == "GET")
            .count(),
        2
    );
    let headers = &records[0].headers;
    assert_eq!(headers["authorization"], "Bearer example-token");
    assert_eq!(headers["chatgpt-account-id"], "example-account");
    assert_eq!(headers["originator"], "beale");
    assert_eq!(headers["user-agent"], BEALE_USER_AGENT);
    assert_eq!(headers["openai-beta"], "responses_websockets=2026-02-06");
    let payloads: Vec<_> = records
        .iter()
        .filter_map(|record| record.body.as_ref())
        .collect();
    assert_eq!(payloads[0]["type"], "response.create");
    assert!(payloads[0].get("stream").is_none());
    assert_eq!(
        headers["session-id"],
        payloads[0]["prompt_cache_key"].as_str().unwrap()
    );
    assert_eq!(payloads[1]["previous_response_id"], "response-one-example");
    assert_eq!(payloads[1]["input"], json!([input.last().unwrap()]));
    assert!(payloads[2].get("previous_response_id").is_none());
    assert_eq!(payloads[2]["input"], json!(input));
}

#[tokio::test]
async fn unsupported_upgrade_falls_back_with_cooldown_and_full_sse_input() {
    let answer = format!("data: {}\n\n", completed("response-sse-example", vec![]));
    let server = server(vec![
        Exchange::Http(426, String::new()),
        Exchange::Http(200, answer.clone()),
        Exchange::Http(200, answer),
    ])
    .await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut connection = OpenAiConnection::default();
    infer(&server, &input, &mut connection).await.unwrap();
    infer(&server, &input, &mut connection).await.unwrap();
    assert!(connection.sse_until.unwrap() > tokio::time::Instant::now());
    let records = server.captured.lock().unwrap();
    assert_eq!(
        records
            .iter()
            .map(|record| record.method.as_str())
            .collect::<Vec<_>>(),
        ["GET", "POST", "POST"]
    );
    for record in records.iter() {
        assert_eq!(record.headers["originator"], "beale");
        assert_eq!(record.headers["user-agent"], BEALE_USER_AGENT);
    }
    assert_eq!(records[1].body.as_ref().unwrap()["input"], json!(input));
    assert_eq!(records[1].body, records[2].body);
    assert_ne!(
        records[1].headers["x-client-request-id"],
        records[2].headers["x-client-request-id"]
    );
}

#[tokio::test]
async fn disconnect_discards_partial_calls_before_sse_replay() {
    let partial = json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"discard-example","name":"example_read","arguments":"{}"}});
    // No completed event: the socket closes after returning a partial tool call.
    let server = server(vec![
        Exchange::Socket(vec![vec![partial]]),
        Exchange::Http(
            200,
            format!("data: {}\n\n", completed("response-sse-example", vec![])),
        ),
    ])
    .await;
    let step = infer(
        &server,
        &[json!({"role":"user","content":"Example request"})],
        &mut OpenAiConnection::default(),
    )
    .await
    .unwrap();
    assert!(step.calls.is_empty());
    assert_eq!(step.response_id.as_deref(), Some("response-sse-example"));
}

#[tokio::test]
async fn overload_preserves_session_retry_and_does_not_select_sse() {
    for exchange in [
        Exchange::Socket(vec![vec![failure("server_is_overloaded")]]),
        Exchange::Http(
            503,
            json!({"error":{"code":"server_is_overloaded"}}).to_string(),
        ),
    ] {
        let server = server(vec![exchange]).await;
        let mut connection = OpenAiConnection::default();
        let error = infer(
            &server,
            &[json!({"role":"user","content":"Example request"})],
            &mut connection,
        )
        .await
        .unwrap_err();
        assert!(provider_error_retryable(&error));
        assert_eq!(
            error
                .downcast_ref::<ProviderFailure>()
                .unwrap()
                .code
                .as_deref(),
            Some("server_is_overloaded")
        );
        assert!(connection.sse_until.is_none());
        assert!(
            !server
                .captured
                .lock()
                .unwrap()
                .iter()
                .any(|record| record.method == "POST")
        );
    }
}

#[tokio::test]
async fn ambiguous_invalid_request_retries_once_on_websocket() {
    let server = server(vec![
        Exchange::Socket(vec![vec![failure("invalid_request_error")]]),
        Exchange::Socket(vec![vec![completed("response-recovered-example", vec![])]]),
    ])
    .await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    infer(&server, &input, &mut OpenAiConnection::default())
        .await
        .unwrap();
    let records = server.captured.lock().unwrap();
    let payloads: Vec<_> = records
        .iter()
        .filter_map(|record| record.body.as_ref())
        .collect();
    assert_eq!(payloads.len(), 2);
    assert_eq!(payloads[0], payloads[1]);
    assert_ne!(
        records[0].headers["x-client-request-id"],
        records[2].headers["x-client-request-id"]
    );
}

#[tokio::test]
async fn invalid_request_retry_budget_spans_websocket_and_sse_fallback() {
    let server = server(vec![
        Exchange::Socket(vec![vec![failure("invalid_request_error")]]),
        Exchange::Socket(vec![vec![]]),
        Exchange::Http(
            200,
            format!("data: {}\n\n", failure("invalid_request_error")),
        ),
    ])
    .await;
    let error = infer(
        &server,
        &[json!({"role":"user","content":"Example request"})],
        &mut OpenAiConnection::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<ProviderFailure>()
            .unwrap()
            .code
            .as_deref(),
        Some("invalid_request_error")
    );
    assert!(!provider_error_retryable(&error));
    assert_eq!(
        server
            .captured
            .lock()
            .unwrap()
            .iter()
            .filter(|record| record.method == "POST")
            .count(),
        1
    );
}

#[tokio::test]
async fn repeated_websocket_invalid_request_remains_terminal() {
    let server = server(vec![
        Exchange::Socket(vec![vec![failure("invalid_request_error")]]),
        Exchange::Socket(vec![vec![failure("invalid_request_error")]]),
    ])
    .await;
    let error = infer(
        &server,
        &[json!({"role":"user","content":"Example request"})],
        &mut OpenAiConnection::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<ProviderFailure>()
            .unwrap()
            .code
            .as_deref(),
        Some("invalid_request_error")
    );
    assert!(!provider_error_retryable(&error));
    assert!(
        !server
            .captured
            .lock()
            .unwrap()
            .iter()
            .any(|record| record.method == "POST")
    );
}

#[tokio::test]
async fn expired_cooldown_retries_websocket_with_full_input() {
    let server = server(vec![
        Exchange::Http(405, String::new()),
        Exchange::Http(
            200,
            format!("data: {}\n\n", completed("response-sse-example", vec![])),
        ),
        Exchange::Socket(vec![vec![completed("response-ws-example", vec![])]]),
    ])
    .await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut connection = OpenAiConnection::default();
    infer(&server, &input, &mut connection).await.unwrap();
    connection.sse_until = Some(tokio::time::Instant::now() - Duration::from_secs(1));
    infer(&server, &input, &mut connection).await.unwrap();
    assert!(connection.sse_until.is_none());
    let records = server.captured.lock().unwrap();
    let payload = records.last().unwrap().body.as_ref().unwrap();
    assert_eq!(payload["input"], json!(input));
    assert!(payload.get("previous_response_id").is_none());
}

#[tokio::test]
async fn websocket_compaction_preserves_program_and_clears_continuation() {
    let mut event = completed(
        "response-compacted-example",
        vec![json!({"type":"compaction","encrypted_content":"opaque-example-summary"})],
    );
    event["response"]["access_programs"] = json!({"cyber":"daybreak_blue"});
    let server = server(vec![Exchange::Socket(vec![vec![event]])]).await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut req = request(&input);
    req.context_usage = Some(beale_contracts::inference::ContextUsage {
        tokens: 450_000,
        estimated_tokens: beale_contracts::inference::estimate_context_tokens(&input),
    });
    let mut connection = OpenAiConnection::default();
    let step = ProviderClient::new()
        .unwrap()
        .codex_step_at(
            req,
            &credential(),
            Some("daybreak_blue"),
            None,
            &server.endpoint,
            &mut connection,
        )
        .await
        .unwrap();
    assert!(step.compacted_input.is_some());
    assert!(step.calls.is_empty());
    assert!(connection.socket.is_none());
    assert!(connection.previous_response_id.is_none());
    let records = server.captured.lock().unwrap();
    let payload = records.last().unwrap().body.as_ref().unwrap();
    assert_eq!(payload["access_programs"]["cyber"], "daybreak_blue");
    assert_eq!(
        payload["input"].as_array().unwrap().last().unwrap()["type"],
        "compaction_trigger"
    );
    assert!(payload.get("previous_response_id").is_none());
}

#[tokio::test]
async fn daybreak_mismatch_does_not_fall_back_or_return_tools() {
    let mut event = completed("response-mismatched-example", vec![]);
    event["response"]["access_programs"] = json!({"cyber":"daybreak_red"});
    let server = server(vec![Exchange::Socket(vec![vec![event]])]).await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut connection = OpenAiConnection::default();
    let error = ProviderClient::new()
        .unwrap()
        .codex_step_at(
            request(&input),
            &credential(),
            Some("daybreak_blue"),
            None,
            &server.endpoint,
            &mut connection,
        )
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<DaybreakSelectionError>().is_some());
    assert!(!provider_error_retryable(&error));
    assert!(connection.sse_until.is_none());
    assert_eq!(server.captured.lock().unwrap().len(), 2);
}

#[test]
fn fallback_excludes_auth_quota_context_limits_and_safeguards() {
    for code in [
        "invalid_api_key",
        "insufficient_quota",
        "context_length_exceeded",
        "content_filter",
        "invalid_request_error",
        "server_is_overloaded",
    ] {
        let error = anyhow::Error::new(terminal_failure(&failure(code), FailureKind::Failed));
        assert!(fallback_reason(&error).is_none(), "{code}");
    }
    for status in [401, 403, 429, 500, 503] {
        assert!(fallback_reason(&rejected_failure(status, b"").into()).is_none());
    }
}

#[test]
fn credential_route_and_configuration_changes_discard_continuation_and_cooldown() {
    let body = json!({"model":"model-example","instructions":"Example instructions","input":[],"access_programs":{"cyber":"daybreak_blue"}});
    let scope = connection_scope(
        "https://example.test/responses",
        "token-example",
        "account-example",
        &body,
    );
    let mut connection = OpenAiConnection::default();
    connection.bind_scope(scope);
    connection.previous_response_id = Some("response-example".into());
    connection.sse_until = Some(tokio::time::Instant::now() + SSE_COOLDOWN);
    let mut grown = body.clone();
    grown["input"] = json!([{"role":"user","content":"Example followup"}]);
    connection.bind_scope(connection_scope(
        "https://example.test/responses",
        "token-example",
        "account-example",
        &grown,
    ));
    assert!(connection.previous_response_id.is_some());
    let mut other_program = body.clone();
    other_program["access_programs"]["cyber"] = json!("daybreak_red");
    for changed in [
        connection_scope(
            "https://other.example.test/responses",
            "token-example",
            "account-example",
            &body,
        ),
        connection_scope(
            "https://example.test/responses",
            "rotated-example",
            "account-example",
            &body,
        ),
        connection_scope(
            "https://example.test/responses",
            "token-example",
            "other-account-example",
            &body,
        ),
        connection_scope(
            "https://example.test/responses",
            "token-example",
            "account-example",
            &other_program,
        ),
    ] {
        assert_ne!(scope, changed);
        connection.bind_scope(changed);
        assert!(connection.previous_response_id.is_none());
        assert!(connection.sse_until.is_none());
    }
}

#[tokio::test]
async fn cancellation_drops_unfinished_socket_and_continuation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/responses", listener.local_addr().unwrap());
    let (sent, received) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket.next().await.unwrap().unwrap();
        socket
            .send(Message::Text(
                completed("response-one-example", vec![]).to_string().into(),
            ))
            .await
            .unwrap();
        socket.next().await.unwrap().unwrap();
        sent.send(()).unwrap();
        let _ = socket.next().await;
    });
    let client = ProviderClient::new().unwrap();
    let credential = credential();
    let subscription = Subscription {
        credential: &credential,
        endpoint: &endpoint,
        cyber_program: None,
    };
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut connection = OpenAiConnection::default();
    client
        .codex_infer(request(&input), subscription, None, &mut connection)
        .await
        .unwrap();
    assert!(connection.previous_response_id.is_some());
    {
        let call = client.codex_infer(request(&input), subscription, None, &mut connection);
        tokio::pin!(call);
        tokio::select! {
            result = &mut call => panic!("unfinished response returned: {result:?}"),
            result = received => result.unwrap(),
        }
    }
    assert!(connection.socket.is_none());
    assert!(connection.previous_response_id.is_none());
    assert!(connection.known_input.is_empty());
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn invalid_prompt_does_not_retry_fallback_or_return_a_partial_call() {
    for policy in [false, true] {
        let mut rejection = failure("invalid_prompt");
        rejection["response"]["error"]["message"] = json!(if policy {
            "Your prompt was flagged as potentially violating our usage policy"
        } else {
            "Synthetic prompt rejection"
        });
        let partial = json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"blocked-example","name":"example_read","arguments":"{}"}});
        let server = server(vec![Exchange::Socket(vec![vec![partial, rejection]])]).await;
        let mut connection = OpenAiConnection::default();
        let error = infer(
            &server,
            &[json!({"role":"user","content":"Synthetic authorized request"})],
            &mut connection,
        )
        .await
        .unwrap_err();
        assert_eq!(provider_error_safeguard(&error), policy);
        assert!(!provider_error_retryable(&error));
        assert!(connection.sse_until.is_none());
        assert!(connection.socket.is_none());
        let captured = server.captured.lock().unwrap();
        assert_eq!(captured.iter().filter(|r| r.method == "WS").count(), 1);
        assert!(!captured.iter().any(|r| r.method == "POST"));
    }
}

#[tokio::test]
#[ignore = "Requires explicit live-test opt-in, host Codex sign-in and model names"]
async fn live_independent_worker_and_review_calls_reuse_subscription_connections() -> Result<()> {
    ensure!(
        std::env::var("BEALE_RUN_LIVE_PROVIDER_TESTS").as_deref() == Ok("1"),
        "Live provider testing was not enabled"
    );
    let worker =
        std::env::var("BEALE_LIVE_PROVIDER_MODEL").context("A live worker model is required")?;
    let reviewer =
        std::env::var("BEALE_LIVE_REVIEW_MODEL").context("A live reviewer model is required")?;
    let client = ProviderClient::new()?;
    let credentials = CredentialStore::new()?;
    for model in [&worker, &reviewer] {
        for _ in 0..3 {
            let request = InferenceRequest {
                model: model.clone(),
                research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
                messages: vec![
                    TextMessage {
                        role: TextRole::System,
                        text: "This is a basic transport check. Do not use tools.".into(),
                    },
                    TextMessage {
                        role: TextRole::User,
                        text: "Reply exactly BEALE_LIVE_OK.".into(),
                    },
                ],
            };
            let output = client
                .infer(
                    Provider::OpenAi,
                    AuthMode::Subscription,
                    &request,
                    &credentials,
                )
                .await?;
            ensure!(
                output.trim() == "BEALE_LIVE_OK",
                "Unexpected basic live-check answer"
            );
        }
    }
    let (upgrades, reuses) = client.subscription_connections.counts();
    println!("Live subscription check: calls=6 upgrades={upgrades} reused_sockets={reuses}");
    ensure!(
        upgrades == 2 && reuses == 4,
        "Live requests did not preserve their per-model socket reuse"
    );
    Ok(())
}
