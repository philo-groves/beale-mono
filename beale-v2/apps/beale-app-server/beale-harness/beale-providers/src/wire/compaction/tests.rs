use super::*;
use beale_contracts::inference::ContextUsage;
use std::sync::{Arc, Mutex};

fn request(input: &[Value]) -> ToolStepRequest<'_> {
    ToolStepRequest {
        response_schema: None,
        model: "gpt-6.1-sol",
        input,
        context_usage: None,
        tools: &[],
        instructions: Some("Synthetic agent guidance"),
        reasoning_effort: Some("high"),
        workspace_root: None,
        research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
    }
}

fn summary() -> Value {
    json!({"type":"compaction","encrypted_content":"opaque-example-summary"})
}

#[test]
fn codex_defaults_and_measured_growth_are_model_aware() {
    for model in [
        "gpt-6.1-sol",
        "gpt-6.1-sol-2026-01-01",
        "gpt-6.1-terra",
        "gpt-6.2-sol",
    ] {
        assert_eq!(
            budget(model),
            Budget {
                window: 500_000,
                compact_at: 450_000,
                usable: 475_000
            }
        );
    }
    for model in [
        "gpt-6-astra",
        "gpt-6.3-astra",
        "gpt-6-sol",
        "example-unknown",
    ] {
        assert_eq!(
            budget(model),
            Budget {
                window: 272_000,
                compact_at: 244_800,
                usable: 258_400
            }
        );
    }
    let mut input = vec![json!({"role":"user","content":"Example request"})];
    let baseline = estimate_context_tokens(&input);
    input.push(json!({"role":"assistant","content":"x".repeat(400)}));
    let mut req = request(&input);
    req.context_usage = Some(ContextUsage {
        tokens: 449_950,
        estimated_tokens: baseline,
    });
    assert!(estimated_tokens(&req) >= budget(req.model).compact_at);
    req.context_usage = None;
    assert!(estimated_tokens(&req) < budget(req.model).compact_at);
    let tools = vec![json!({"description":"x".repeat(1_800_000)})];
    req.tools = &tools;
    assert!(estimated_tokens(&req) >= budget(req.model).compact_at);
}

#[test]
fn prefix_never_splits_parallel_calls_or_loses_uncompacted_suffix() {
    let input = vec![
        json!({"role":"user","content":"Example request"}),
        json!({"type":"function_call","call_id":"a"}),
        json!({"type":"function_call","call_id":"b"}),
        json!({"type":"function_call_output","call_id":"a","output":"example"}),
        json!({"type":"function_call_output","call_id":"b","output":"x".repeat(4000)}),
        json!({"role":"user","content":"Example follow-up"}),
    ];
    let req = request(&input);
    let end = prefix_end(&req, 500).unwrap();
    assert_eq!(end, 1);
    let step = ProviderStep {
        compacted_input: None,
        text: String::new(),
        calls: vec![],
        reasoning_summaries: vec![],
        usage: None,
        continuation: vec![summary()],
        response_id: None,
    };
    let replacement = replacement(&input, end, &step).unwrap();
    assert_eq!(replacement[0], summary());
    assert_eq!(replacement[1..], input[1..]);
    let end = prefix_end(&req, 5_000).unwrap();
    let replacement = super::replacement(&input, end, &step).unwrap();
    assert_eq!(replacement, vec![summary(), input.last().unwrap().clone()]);
}

#[test]
fn invalid_summaries_and_incomplete_conversations_fail_without_replacement() {
    let input = vec![json!({"role":"user","content":"Example request"})];
    let mut step = ProviderStep {
        compacted_input: None,
        text: String::new(),
        calls: vec![],
        reasoning_summaries: vec![],
        usage: None,
        continuation: vec![],
        response_id: None,
    };
    for items in [
        vec![],
        vec![summary(), summary()],
        vec![json!({"type":"compaction","encrypted_content":""})],
    ] {
        step.continuation = items;
        assert!(replacement(&input, 1, &step).is_err());
    }
    assert!(prefix_end(&request(&input), 1).is_err());
    let unmatched =
        vec![json!({"type":"function_call_output","call_id":"example","output":"example"})];
    assert!(prefix_end(&request(&unmatched), 5_000).is_err());
}

#[test]
fn unchanged_oversized_compaction_is_rejected_instead_of_looping() {
    let input = vec![json!({"role":"user","content":"x".repeat(2_000_000)})];
    assert!(validate_progress(&request(&input), &input).is_err());
    assert!(validate_progress(&request(&input), &[summary()]).is_ok());
}

#[tokio::test]
async fn oversized_retained_tool_result_compacts_once_and_returns_to_inference() {
    let (endpoint,captured,task)=server(vec![
        (200,sse(vec![summary()],None)),
        (200,sse(vec![json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Example recovered answer"}]})],None)),
    ]).await;
    let input = vec![
        json!({"role":"user","content":"Example task"}),
        json!({"role":"assistant","content":"h".repeat(1_800_000)}),
        json!({"type":"function_call","name":"example","call_id":"call-example","arguments":"{}"}),
        json!({"type":"function_call_output","call_id":"call-example","output":"x".repeat(3_000_000)}),
    ];
    let client = ProviderClient::new().unwrap();
    let mut connection = OpenAiConnection::default();
    let step = client
        .codex_step_at(
            request(&input),
            &credential(),
            None,
            None,
            &endpoint,
            &mut connection,
        )
        .await
        .unwrap();
    let compacted = step.compacted_input.unwrap();
    assert!(estimated_tokens(&request(&compacted)) < budget("gpt-6.1-sol").compact_at);
    let step = client
        .codex_step_at(
            request(&compacted),
            &credential(),
            None,
            None,
            &endpoint,
            &mut connection,
        )
        .await
        .unwrap();
    assert_eq!(step.text, "Example recovered answer");
    assert_eq!(input[3]["output"].as_str().unwrap().len(), 3_000_000);
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let supplied = requests[0].1["input"].as_array().unwrap();
    assert!(
        supplied
            .iter()
            .filter_map(|item| item["output"].as_str())
            .all(|output| output.len() <= beale_contracts::inference::MAX_MODEL_TOOL_OUTPUT_BYTES)
    );
    task.abort();
}

fn sse(output: Vec<Value>, program: Option<&str>) -> String {
    let mut response = json!({"id":"response-example","status":"completed","output":output,
        "usage":{"input_tokens":123,"output_tokens":7}});
    if let Some(program) = program {
        response["access_programs"] = json!({"cyber":program});
    }
    format!(
        "data: {}\n\n",
        json!({"type":"response.completed","response":response})
    )
}

async fn server(
    responses: Vec<(u16, String)>,
) -> (
    String,
    Arc<Mutex<Vec<(axum::http::HeaderMap, Value)>>>,
    tokio::task::JoinHandle<()>,
) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let responses = Arc::new(Mutex::new(std::collections::VecDeque::from(responses)));
    let app = axum::Router::new().route(
        "/responses",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
                let captured = captured.clone();
                let responses = responses.clone();
                async move {
                    captured.lock().unwrap().push((headers, body));
                    let (status, body) = responses
                        .lock()
                        .unwrap()
                        .pop_front()
                        .expect("unexpected request");
                    (
                        axum::http::StatusCode::from_u16(status).unwrap(),
                        [("content-type", "text/event-stream")],
                        body,
                    )
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/responses", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (endpoint, requests, task)
}

fn credential() -> crate::codex::CodexCredential {
    crate::codex::CodexCredential {
        access_token: "example-test-token".into(),
        account_id: "example-test-account".into(),
    }
}

#[tokio::test]
async fn subscription_preflight_compacts_then_replays_with_daybreak_and_tools() {
    let (endpoint, captured, task) = server(vec![
        (200, sse(vec![summary(), json!({"type":"function_call","call_id":"ignored","name":"example","arguments":"{}"})], Some("daybreak_blue"))),
        (200, sse(vec![json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Example answer"}]})], Some("daybreak_blue"))),
    ]).await;
    let input = vec![json!({"role":"user","content":"Example request"})];
    let tools = vec![
        json!({"type":"function","name":"example","parameters":{"type":"object","properties":{}}}),
    ];
    let mut req = request(&input);
    req.tools = &tools;
    req.context_usage = Some(ContextUsage {
        tokens: 450_000,
        estimated_tokens: estimate_context_tokens(&input),
    });
    let client = ProviderClient::new().unwrap();
    let step = client
        .codex_step_at(
            req,
            &credential(),
            Some("daybreak_blue"),
            None,
            &endpoint,
            &mut OpenAiConnection::default(),
        )
        .await
        .unwrap();
    assert!(step.text.is_empty() && step.calls.is_empty() && step.continuation.is_empty());
    assert_eq!(step.usage.unwrap().input_tokens, 123);
    let mut compacted = step.compacted_input.unwrap();
    assert_eq!(compacted, vec![summary(), input[0].clone()]);
    // Hosts re-inject current guidance before an opaque summary.
    let guidance = json!({"role":"developer","content":"Current example instructions"});
    compacted.insert(0, guidance.clone());
    let step = client
        .codex_step_at(
            ToolStepRequest {
                input: &compacted,
                context_usage: None,
                ..req
            },
            &credential(),
            Some("daybreak_blue"),
            None,
            &endpoint,
            &mut OpenAiConnection::default(),
        )
        .await
        .unwrap();
    assert_eq!(step.text, "Example answer");
    assert!(step.compacted_input.is_none());
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].1["input"].as_array().unwrap().last().unwrap()["type"],
        "compaction_trigger"
    );
    assert_eq!(requests[1].1["input"][0], guidance);
    assert_eq!(requests[1].1["input"][1], summary());
    for (headers, body) in requests.iter() {
        assert_eq!(headers["authorization"], "Bearer example-test-token");
        assert_eq!(headers["chatgpt-account-id"], "example-test-account");
        assert_eq!(body["model"], "gpt-6.1-sol");
        assert_eq!(body["access_programs"]["cyber"], "daybreak_blue");
        assert_eq!(body["reasoning"]["effort"], "high");
        assert_eq!(body["store"], false);
        assert_eq!(body["tools"][0]["name"], "example");
        assert!(body.get("context_management").is_none());
    }
    task.abort();
}

#[tokio::test]
async fn context_rejection_uses_bounded_prefix_recovery_and_preserves_tail() {
    let rejection = || {
        (
            400,
            json!({"error":{"code":"context_length_exceeded","message":"input is too long"}})
                .to_string(),
        )
    };
    let (endpoint, captured, task) = server(vec![
        rejection(),
        rejection(),
        (200, sse(vec![summary()], None)),
    ])
    .await;
    let input = vec![
        json!({"role":"user","content":"Example initial request"}),
        json!({"role":"assistant","content":"x".repeat(1_000_000)}),
        json!({"role":"user","content":"Example follow-up"}),
    ];
    let req = request(&input);
    let step = ProviderClient::new()
        .unwrap()
        .codex_step_at(
            req,
            &credential(),
            None,
            None,
            &endpoint,
            &mut OpenAiConnection::default(),
        )
        .await
        .unwrap();
    let replacement = step.compacted_input.unwrap();
    assert_eq!(replacement[0], summary());
    assert_eq!(replacement[1..], input[1..]);
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_ne!(
        requests[0].1["input"].as_array().unwrap().last().unwrap()["type"],
        "compaction_trigger"
    );
    assert_eq!(requests[1].1["input"].as_array().unwrap().len(), 4);
    assert_eq!(requests[2].1["input"].as_array().unwrap().len(), 2);
    task.abort();
}

#[tokio::test]
async fn compaction_rejects_missing_summary_and_daybreak_downgrade() {
    for (items, program) in [
        (vec![], Some("daybreak_blue")),
        (vec![summary()], Some("daybreak_red")),
    ] {
        let (endpoint, _, task) = server(vec![(200, sse(items, program))]).await;
        let input = vec![json!({"role":"user","content":"Example request"})];
        let mut req = request(&input);
        req.context_usage = Some(ContextUsage {
            tokens: 450_000,
            estimated_tokens: estimate_context_tokens(&input),
        });
        assert!(
            ProviderClient::new()
                .unwrap()
                .codex_step_at(
                    req,
                    &credential(),
                    Some("daybreak_blue"),
                    None,
                    &endpoint,
                    &mut OpenAiConnection::default()
                )
                .await
                .is_err()
        );
        assert_eq!(input[0]["content"], "Example request");
        task.abort();
    }
}
