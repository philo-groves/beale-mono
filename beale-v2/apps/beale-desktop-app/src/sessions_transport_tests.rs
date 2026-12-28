use super::*;
use axum::{
    Router,
    body::Body,
    response::IntoResponse,
    routing::{get, post},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn sleep_progress_validates_phases_identity_and_payload() {
    let mut event = SessionStreamEvent {
        kind: SessionStreamKind::SleepUpdated as i32,
        sleep: Some(beale_contracts::v1::SessionSleepState {
            tool_id: uuid::Uuid::new_v4().to_string(),
            deadline_ms: 123_000,
            phase: "waiting".into(),
        }),
        ..Default::default()
    };
    for phase in ["waiting", "polling", "pending", "urgent", "finished"] {
        event.sleep.as_mut().unwrap().phase = phase.into();
        assert!(valid_stream_event(&event), "rejected sleep phase: {phase}");
    }
    let valid = event.clone();
    event.sleep.as_mut().unwrap().phase = "unknown".into();
    assert!(!valid_stream_event(&event));
    event = valid.clone();
    event.sleep.as_mut().unwrap().tool_id = "invalid".into();
    assert!(!valid_stream_event(&event));
    event = valid.clone();
    event.sleep.as_mut().unwrap().deadline_ms = 0;
    assert!(!valid_stream_event(&event));
    event = valid.clone();
    event.sleep = None;
    assert!(!valid_stream_event(&event));
    event = valid.clone();
    event.text = "Unexpected text".into();
    assert!(!valid_stream_event(&event));
    event = valid;
    event.kind = SessionStreamKind::Recovering as i32;
    event.text = "Recovery: example".into();
    assert!(!valid_stream_event(&event));
}

#[tokio::test]
async fn sleep_progress_keeps_the_session_active_and_stop_reachable() {
    let turn = uuid::Uuid::new_v4().to_string();
    let detail = SessionDetail {
        summary: Some(SessionSummary {
            id: uuid::Uuid::new_v4().to_string(),
            workspace_id: uuid::Uuid::new_v4().to_string(),
            title: "Example session".into(),
            last_message_at_ms: 1,
            ..Default::default()
        }),
        provider: 1,
        method: 1,
        model: "example-model".into(),
        first_turn_number: 1,
        committed_turn_number: 1,
        ..Default::default()
    };
    let request = SubmitSessionTurnRequest {
        workspace_id: detail.summary.as_ref().unwrap().workspace_id.clone(),
        prompt: "Example task".into(),
        ..Default::default()
    };
    let tool_id = uuid::Uuid::new_v4().to_string();
    let mut progress = Vec::new();
    for phase in ["waiting", "polling", "pending", "urgent", "finished"] {
        progress.extend(
            beale_contracts::session_stream_frame(&SessionStreamEvent {
                kind: SessionStreamKind::SleepUpdated as i32,
                turn_number: 1,
                sleep: Some(beale_contracts::v1::SessionSleepState {
                    tool_id: tool_id.clone(),
                    deadline_ms: 123_000,
                    phase: phase.into(),
                }),
                ..Default::default()
            })
            .unwrap(),
        );
    }
    let terminal = beale_contracts::session_stream_frame(&SessionStreamEvent {
        kind: SessionStreamKind::Completed as i32,
        detail: Some(detail.clone()),
        ..Default::default()
    })
    .unwrap();
    let stopped = Arc::new(tokio::sync::Semaphore::new(0));
    let stop_calls = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            SESSION_TURN_STREAM_PATH,
            post({
                let stopped = stopped.clone();
                move || {
                    let stopped = stopped.clone();
                    let progress = progress.clone();
                    let terminal = terminal.clone();
                    async move {
                        let first =
                            futures_util::stream::once(
                                async move { Ok::<_, std::io::Error>(progress) },
                            );
                        let last = futures_util::stream::once(async move {
                            stopped.acquire().await.unwrap().forget();
                            Ok::<_, std::io::Error>(terminal)
                        });
                        (
                            [(CONTENT_TYPE, PROTOBUF_STREAM_CONTENT_TYPE)],
                            Body::from_stream(futures_util::StreamExt::chain(first, last)),
                        )
                    }
                }
            }),
        )
        .route(
            &SESSION_TURN_STOP_PATH.replace("{id}", &turn),
            post({
                let stopped = stopped.clone();
                let stop_calls = stop_calls.clone();
                move || {
                    stop_calls.fetch_add(1, Ordering::SeqCst);
                    stopped.add_permits(1);
                    async { StatusCode::NO_CONTENT }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = stream_client().unwrap();
    let control = SubmissionControl::default();
    let mut state = crate::State {
        session_busy: true,
        session_stop_id: Some(turn.clone()),
        session_submission: Some(control.clone()),
        ..Default::default()
    };
    let mut phases = Vec::new();
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        submit_authenticated_stream(
            &client,
            addr,
            request,
            &turn,
            control.clone(),
            "example-token".into(),
            |event| {
                phases.push(event.sleep.as_ref().unwrap().phase.clone());
                state.apply_session_progress(0, event);
                assert!(state.session_busy);
                assert_eq!(state.session_stop_id.as_deref(), Some(turn.as_str()));
                if phases.len() == 1 {
                    assert!(
                        control.cancel(),
                        "turn must be registered before sleep progress"
                    );
                    let client = client.clone();
                    let turn = turn.clone();
                    tokio::spawn(async move {
                        stop_authenticated(&client, addr, &turn, "example-token")
                            .await
                            .unwrap()
                    });
                }
            },
            |_| panic!("Stop unexpectedly failed"),
        ),
    )
    .await
    .unwrap();
    server.abort();
    let _ = server.await;
    assert_eq!(result.unwrap(), detail);
    assert_eq!(
        phases,
        ["waiting", "polling", "pending", "urgent", "finished"]
    );
    assert_eq!(stop_calls.load(Ordering::SeqCst), 1);
    assert_eq!(state.session_live_events.len(), 1);
    state.finish_session_turn(0, Ok(detail));
    assert!(!state.session_busy);
    assert!(state.session_stop_id.is_none());
}

#[tokio::test]
async fn startup_notices_reach_ui_and_terminal_failure_does_not_reconnect() {
    let calls = Arc::new(AtomicUsize::new(0));
    let failure = "Session startup could not stage workspace guidance or plugin files.";
    let mut bytes = beale_contracts::session_stream_frame(&SessionStreamEvent {
        kind: SessionStreamKind::Recovering as i32,
        text: "Recovery: a host operation failed; retrying automatically.".into(),
        ..Default::default()
    })
    .unwrap();
    bytes.extend(
        beale_contracts::session_stream_frame(&SessionStreamEvent {
            kind: SessionStreamKind::Failed as i32,
            text: failure.into(),
            ..Default::default()
        })
        .unwrap(),
    );
    let count = calls.clone();
    let app = Router::new().route(
        SESSION_TURN_STREAM_PATH,
        post(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let bytes = bytes.clone();
            async move {
                (
                    [
                        (CONTENT_TYPE.as_str(), PROTOBUF_STREAM_CONTENT_TYPE),
                        (beale_contracts::SESSION_RECOVERY_HEADER, "1"),
                    ],
                    bytes,
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut notices = Vec::new();
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        submit_authenticated_stream(
            &stream_client().unwrap(),
            addr,
            SubmitSessionTurnRequest {
                workspace_id: uuid::Uuid::new_v4().to_string(),
                prompt: "Example task".into(),
                ..Default::default()
            },
            &uuid::Uuid::new_v4().to_string(),
            SubmissionControl::default(),
            "example-token".into(),
            |event| notices.push(event),
            |_| {},
        ),
    )
    .await
    .unwrap();
    assert_eq!(result.unwrap_err(), failure);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, SessionStreamKind::Recovering as i32);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    server.abort();
}

#[test]
fn legacy_truncated_turn_activity_remains_readable() {
    use beale_contracts::v1::{
        SessionCommentary, SessionMessage, SessionReasoningSummary, SessionToolSummary,
    };
    let mut event = SessionStreamEvent {
        kind: SessionStreamKind::TurnCompleted as i32,
        detail: Some(SessionDetail {
            summary: Some(SessionSummary {
                id: uuid::Uuid::new_v4().to_string(),
                workspace_id: uuid::Uuid::new_v4().to_string(),
                title: "Example session".into(),
                last_message_at_ms: 1,
                ..Default::default()
            }),
            provider: 1,
            method: 1,
            model: "example-model".into(),
            first_turn_number: 1,
            committed_turn_number: 1,
            messages: vec![SessionMessage {
                role: SessionRole::Assistant as i32,
                text: "Example answer".into(),
                tools: vec![
                    SessionToolSummary {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: "example_tool".into(),
                        summary: "Example result".into(),
                        ..Default::default()
                    };
                    SESSION_DETAIL_MAX_TOOL_SUMMARIES
                ],
                commentary: vec![SessionCommentary {
                    text: "Example progress".into(),
                    after_tool_count: (SESSION_DETAIL_MAX_TOOL_SUMMARIES + 4) as u32,
                    ..Default::default()
                }],
                reasoning_summaries: vec![SessionReasoningSummary {
                    text: "Example reasoning".into(),
                    after_tool_count: (SESSION_DETAIL_MAX_TOOL_SUMMARIES + 5) as u32,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(!valid_stream_event(&event));
    normalize_legacy_truncated_activity(&mut event);
    assert!(valid_stream_event(&event));
    let message = &event.detail.as_ref().unwrap().messages[0];
    assert_eq!(message.commentary[0].after_tool_count, 4096);
    assert_eq!(message.reasoning_summaries[0].after_tool_count, 4096);

    event.detail.as_mut().unwrap().messages[0].tools.pop();
    event.detail.as_mut().unwrap().messages[0].commentary[0].after_tool_count = 4096;
    normalize_legacy_truncated_activity(&mut event);
    assert!(!valid_stream_event(&event));
}

#[tokio::test]
async fn reconnect_uses_stable_identity_and_skips_consumed_events() {
    let calls = Arc::new(AtomicUsize::new(0));
    let turn = uuid::Uuid::new_v4().to_string();
    let request = SubmitSessionTurnRequest {
        workspace_id: uuid::Uuid::new_v4().to_string(),
        prompt: "Example task".into(),
        ..Default::default()
    };
    let detail = SessionDetail {
        provider: 1,
        method: 2,
        model: "example-model".into(),
        first_turn_number: 1,
        committed_turn_number: 1,
        time_limit_minutes: 90,
        time_limit_soft_ms: 5_401_000,
        summary: Some(SessionSummary {
            id: uuid::Uuid::new_v4().to_string(),
            workspace_id: request.workspace_id.clone(),
            title: "Example session".into(),
            last_message_at_ms: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    let expected = detail.clone();
    let first = beale_contracts::session_stream_frame(&SessionStreamEvent {
        kind: SessionStreamKind::MessageDelta as i32,
        text: "First".into(),
        segment_index: 17,
        ..Default::default()
    })
    .unwrap();
    let second = beale_contracts::session_stream_frame(&SessionStreamEvent {
        kind: SessionStreamKind::MessageDelta as i32,
        text: "Second".into(),
        segment_index: 17,
        ..Default::default()
    })
    .unwrap();
    let final_frame = beale_contracts::session_stream_frame(&SessionStreamEvent {
        kind: SessionStreamKind::Completed as i32,
        detail: Some(detail),
        ..Default::default()
    })
    .unwrap();
    let app = Router::new().route(
        SESSION_TURN_STREAM_PATH,
        post({
            let calls = calls.clone();
            let turn = turn.clone();
            let request = request.clone();
            move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let attempt = calls.fetch_add(1, Ordering::SeqCst);
                assert_eq!(headers[SESSION_TURN_ID_HEADER], turn);
                assert_eq!(SubmitSessionTurnRequest::decode(body).unwrap(), request);
                assert_eq!(
                    headers[beale_contracts::SESSION_EVENT_CURSOR_HEADER],
                    if attempt == 0 { "0" } else { "1" }
                );
                let mut first = first.clone();
                let second = second.clone();
                let final_frame = final_frame.clone();
                async move {
                    if attempt == 1 {
                        return StatusCode::SERVICE_UNAVAILABLE.into_response();
                    }
                    let bytes = if attempt == 0 {
                        // Lose the connection halfway through the next frame.
                        first.extend_from_slice(&second[..second.len() / 2]);
                        first
                    } else {
                        let mut bytes = second;
                        bytes.extend(final_frame);
                        bytes
                    };
                    (
                        [
                            (CONTENT_TYPE.as_str(), PROTOBUF_STREAM_CONTENT_TYPE),
                            (beale_contracts::SESSION_RECOVERY_HEADER, "1"),
                        ],
                        bytes,
                    )
                        .into_response()
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut seen = vec![];
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        submit_authenticated_stream(
            &stream_client().unwrap(),
            addr,
            request,
            &turn,
            SubmissionControl::default(),
            "example-token".into(),
            |event| {
                if event.kind == SessionStreamKind::MessageDelta as i32 {
                    seen.push(event.text)
                }
            },
            |_| {},
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result, expected);
    assert_eq!(seen, vec!["First", "Second"]);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    server.abort();
    let _ = server.await;
}

// Oversized replies are refused while reading, whether or not they declare a
// length, instead of being buffered whole first.
#[tokio::test]
async fn scan_replies_are_read_within_the_reply_limit() {
    let detail = SessionDetail {
        model: "example-model".into(),
        ..Default::default()
    };
    let small = detail.encode_to_vec();
    let app = Router::new()
        .route(
            "/small",
            get(move || {
                let small = small.clone();
                async move { ([(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)], small) }
            }),
        )
        .route(
            "/declared",
            get(|| async {
                (
                    [(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)],
                    vec![0u8; MAX_REPLY_BYTES + 1],
                )
            }),
        )
        .route(
            "/endless",
            get(|| async {
                let chunks = futures_util::stream::repeat_with(|| {
                    Ok::<_, std::io::Error>(vec![0u8; 64 * 1024])
                });
                (
                    [(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)],
                    Body::from_stream(chunks),
                )
                    .into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = client().unwrap();
    let fetch = |path: &'static str| {
        let client = client.clone();
        async move {
            let response = client.get(url(addr, path)).send().await.unwrap();
            tokio::time::timeout(Duration::from_secs(10), decode::<SessionDetail>(response))
                .await
                .unwrap()
        }
    };
    assert_eq!(fetch("/small").await, Ok(detail));
    for path in ["/declared", "/endless"] {
        assert_eq!(
            fetch(path).await,
            Err("Session response is too large".to_owned()),
            "{path}"
        );
    }
    server.abort();
    let _ = server.await;
}

// Exercise real HTTP submission, delayed terminal frames, Stop retries, and UI retry notification.
#[tokio::test]
async fn replayed_stop_preserves_completion_and_retries_without_dropping_stream() {
    for failures in [0, 1, 3] {
        let control = SubmissionControl::default();
        let ready = Arc::new(tokio::sync::Semaphore::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let warnings = Arc::new(AtomicUsize::new(0));
        let detail = SessionDetail {
            summary: Some(SessionSummary {
                agent_name: String::new(),
                id: uuid::Uuid::new_v4().to_string(),
                workspace_id: uuid::Uuid::new_v4().to_string(),
                title: "Synthetic research".into(),
                last_message_at_ms: 1,
                ..Default::default()
            }),
            provider: 1,
            method: 1,
            model: "example-model".into(),
            first_turn_number: 1,
            committed_turn_number: 1,
            ..Default::default()
        };
        let expected = detail.clone();
        let request = SubmitSessionTurnRequest {
            workspace_id: detail.summary.as_ref().unwrap().workspace_id.clone(),
            prompt: "Synthetic prompt".into(),
            provider: 1,
            method: 1,
            model: "example-model".into(),
            ..Default::default()
        };
        let turn = uuid::Uuid::new_v4().to_string();
        let frame = beale_contracts::session_stream_frame(&SessionStreamEvent {
            kind: SessionStreamKind::Completed as i32,
            detail: Some(detail),
            ..Default::default()
        })
        .unwrap();
        let app = Router::new()
            .route(
                SESSION_TURN_STREAM_PATH,
                post({
                    let ready = ready.clone();
                    let control = control.clone();
                    move || {
                        let ready = ready.clone();
                        let frame = frame.clone();
                        let control = control.clone();
                        async move {
                            assert!(!control.cancel(), "cancel while POST is in flight");
                            let frames = futures_util::stream::once(async move {
                                ready.acquire().await.unwrap().forget();
                                Ok::<_, std::io::Error>(frame)
                            });
                            (
                                [(CONTENT_TYPE, PROTOBUF_STREAM_CONTENT_TYPE)],
                                Body::from_stream(frames),
                            )
                                .into_response()
                        }
                    }
                }),
            )
            .route(
                &SESSION_TURN_STOP_PATH.replace("{id}", &turn),
                post({
                    let ready = ready.clone();
                    let calls = calls.clone();
                    move || {
                        let ready = ready.clone();
                        let calls = calls.clone();
                        async move {
                            let attempt = calls.fetch_add(1, Ordering::SeqCst);
                            if attempt < failures {
                                StatusCode::SERVICE_UNAVAILABLE
                            } else {
                                ready.add_permits(1);
                                if failures == 0 {
                                    StatusCode::NOT_FOUND
                                } else {
                                    StatusCode::NO_CONTENT
                                }
                            }
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = stream_client().unwrap();
        let retry_client = client.clone();
        let retry_turn = turn.clone();
        let warnings_seen = warnings.clone();
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            submit_authenticated_stream(
                &client,
                addr,
                request,
                &turn,
                control,
                "synthetic-token".into(),
                |_| {},
                move |error| {
                    assert!(error.contains("Stop can be retried"));
                    warnings_seen.fetch_add(1, Ordering::SeqCst);
                    let client = retry_client.clone();
                    let turn = retry_turn.clone();
                    tokio::spawn(async move {
                        stop_authenticated(&client, addr, &turn, "synthetic-token")
                            .await
                            .unwrap();
                    });
                },
            ),
        )
        .await
        .unwrap();
        server.abort();
        let _ = server.await;
        assert_eq!(result.unwrap(), expected);
        assert_eq!(calls.load(Ordering::SeqCst), failures + 1);
        assert_eq!(warnings.load(Ordering::SeqCst), usize::from(failures == 3));
    }
}
