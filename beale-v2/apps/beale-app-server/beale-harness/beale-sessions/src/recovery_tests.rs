use super::*;
use beale_agent_loop::{Ending, InferOutcome, LoopState, ModelStep, PendingCall};
use beale_contracts::inference::{InferenceCall, MessageFormat};
use beale_storage::{SessionRow, TurnMetadata, TurnRow};
use tower::ServiceExt;

#[cfg(feature = "swarm")]
#[path = "recovery_tests/local_swarm.rs"]
mod local_swarm;

#[tokio::test]
async fn operator_acknowledgement_closes_unknown_effect_without_replaying_and_survives_retry() {
    let (root, state, recovery) = registered_fixture().await;
    let call = pending();
    let mut saved = snapshot();
    saved.state.phase = beale_agent_loop::Phase::Tools {
        calls: vec![call.clone()],
        batch: vec![],
        prior_input_len: Some(1),
    };
    recovery.save(&saved).unwrap();
    recovery.begin_tool(&call).unwrap();
    assert!(
        recovery
            .acknowledge_tools(std::slice::from_ref(&call.publish_id))
            .is_err()
    );
    assert_eq!(
        engine::run_recoverable(state.clone(), None, None, &recovery)
            .await
            .err(),
        Some(TurnError::Uncertain)
    );
    recovery
        .append_status(
            &SessionStreamEvent {
                kind: SessionStreamKind::Failed as i32,
                text: "Unknown synthetic tool outcome".into(),
                ..Default::default()
            },
            true,
            412,
        )
        .unwrap();
    let app = session_router(state.clone());
    let path = beale_contracts::SESSION_RECOVERY_ACKNOWLEDGE_PATH.replace("{id}", &recovery.id);
    let request = |auth: bool, ids: Vec<String>| {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri(&path)
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE);
        if auth {
            builder = builder.header("authorization", "Bearer example-token");
        }
        builder
            .body(Body::from(
                beale_contracts::v1::AcknowledgeSessionRecoveryRequest { tool_ids: ids }
                    .encode_to_vec(),
            ))
            .unwrap()
    };
    let ids = vec![call.publish_id.clone()];
    assert_eq!(
        app.clone()
            .oneshot(request(false, ids.clone()))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.clone()
            .oneshot(request(true, vec!["wrong-example-tool".into()]))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    let before = acknowledgement::view(&state, &recovery.id).unwrap();
    assert_eq!(before.unresolved_tools.len(), 1);
    let turn_id = Uuid::parse_str(&recovery.id).unwrap();
    let (stop, _receiver) = watch::channel(false);
    state.turn_stops.lock().await.insert(turn_id, stop);
    assert_eq!(
        app.clone()
            .oneshot(request(true, ids.clone()))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    state.turn_stops.lock().await.remove(&turn_id);
    let reply = app
        .clone()
        .oneshot(request(true, ids.clone()))
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    let resumed = beale_contracts::v1::SessionRecovery::decode(
        axum::body::to_bytes(reply.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(resumed.unresolved_tools.is_empty());
    assert_eq!(resumed.after_event, 1);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !recovery.events(resumed.after_event).unwrap().1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let session = recovery.committed().unwrap().unwrap();
    let turns = state.db.session(&session).unwrap().unwrap();
    assert_eq!(turns.turns.len(), 1);
    let tool = state
        .db
        .tool_call(&session, &call.publish_id)
        .unwrap()
        .unwrap();
    assert!(tool.is_error && tool.output.contains("Outcome unknown"));
    let events = recovery.events(resumed.after_event).unwrap().0;
    assert!(
        events
            .iter()
            .any(|e| e.kind == SessionStreamKind::Completed as i32)
    );
    assert!(
        !events
            .iter()
            .any(|e| e.kind == SessionStreamKind::Failed as i32)
    );
    assert_eq!(
        app.oneshot(request(true, ids)).await.unwrap().status(),
        StatusCode::OK
    );
    let reopened = Recovery {
        db: HostDatabase::open(state.workspaces.root()).unwrap(),
        id: recovery.id.clone(),
    };
    reopened
        .acknowledge_tools(std::slice::from_ref(&call.publish_id))
        .unwrap();
    assert!(
        reopened
            .acknowledge_tools(&["changed-example-tool".into()])
            .is_err()
    );
    let mut next = recovery.current().unwrap().0;
    next.session_id = session.clone();
    assert!(Recovery::admit(&state.db, &Uuid::new_v4().to_string(), &next).is_ok());
    AgentFiles::remove_session(&session).unwrap();
    drop(reopened);
    drop(turns);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn tool_reviews_reload_scope_and_retry_changes_during_review() {
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let before = tool_runtime::live_review_context(&state, &workspace).unwrap();
    assert!(before.contains("Only inspect synthetic fixtures"));
    let app = beale_workspaces::router("example-token".into(), state.workspaces.clone());
    let path = beale_contracts::WORKSPACE_RULES_PATH.replace("{id}", &workspace);
    let decision = tool_runtime::review_current_scope(
        &state,
        &workspace,
        "session-example",
        None,
        |_, context| {
            let app = app.clone();
            let path = path.clone();
            async move {
                if !context.contains("Only inspect synthetic fixtures") {
                    assert!(context.contains("now out of scope"));
                    return beale_safety::ReviewDecision {
                        failure: None,
                        user_question: None,
                        approved: false,
                        reviewed: true,
                        reason: "Synthetic current-scope denial".into(),
                    };
                }
                let reply = app
                    .oneshot(
                        axum::http::Request::builder()
                            .method("PUT")
                            .uri(path)
                            .header("authorization", "Bearer example-token")
                            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                            .body(Body::from(
                                beale_contracts::v1::UpdateWorkspaceRulesRequest {
                                    expected_revision: 1,
                                    rules: vec![
                                        "All example.test target operations are now out of scope."
                                            .into(),
                                    ],
                                }
                                .encode_to_vec(),
                            ))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(reply.status(), StatusCode::OK);
                beale_safety::ReviewDecision {
                    failure: None,
                    user_question: None,
                    approved: true,
                    reviewed: true,
                    reason: "Synthetic initial approval".into(),
                }
            }
        },
    )
    .await
    .unwrap();
    assert!(!decision.approved && decision.reviewed);
    assert_eq!(decision.reason, "Synthetic current-scope denial");
    let decision = tool_runtime::review_current_scope(
        &state,
        &workspace,
        "session-example",
        None,
        |_, context| async move {
            assert!(context.contains("now out of scope"));
            beale_safety::ReviewDecision {
                failure: None,
                user_question: None,
                approved: false,
                reviewed: true,
                reason: "Synthetic current-scope denial".into(),
            }
        },
    )
    .await
    .unwrap();
    assert!(!decision.approved && decision.reviewed);
    // An approval obtained before waiting for another tool must not run after
    // a scope edit, even when the current model would otherwise have permission.
    let directory = state.workspaces.directory(&workspace).unwrap();
    let definitions = beale_tools::definitions();
    let plugins = HashSet::new();
    let redactor = tool_runtime::host_redactor(&state);
    let runtime = tool_runtime::ToolRuntime {
        #[cfg(feature = "surfaces")]
        surface_assignment: None,
        question_assignment: None,
        state: &state,
        workspace_id: &workspace,
        session_id: "session-example",
        current_user_prompt: None,
        agent_id: "main",
        agent_role: "main",
        workspace: &directory,
        review: tool_runtime::ReviewTarget {
            provider: Provider::OpenAi,
            mode: AuthMode::ApiKey,
            model: "model-example",
        },
        review_history: &[],
        definitions: &definitions,
        callable_plugins: &plugins,
        redactor: &redactor,
        mutation_lock: None,
        progress: None,
    };
    let result = runtime
        .execute(
            "call-example",
            "write",
            Ok(json!({"path":"example-output.txt","content":"Synthetic result"})),
            tool_runtime::Approval {
                reviewed: true,
                context: Some(before),
            },
            &[],
            &mut None,
        )
        .await;
    assert!(result.is_error && !result.review_unavailable);
    assert!(result.output.contains("Retry this tool"));
    assert!(!directory.join("example-output.txt").exists());
    assert!(tool_runtime::live_review_context(&state, &Uuid::new_v4().to_string()).is_err());
    drop(app);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn cipher_review_still_stops_if_scope_disappears_during_review() {
    let (root, state, recovery) =
        registered_fixture_for_mode(beale_contracts::workspace_mode::WorkspaceMode::Ciphers).await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let manifest = root.join("workspace/workspace.json");
    let blocked = tool_runtime::review_current_scope(
        &state,
        &workspace,
        "session-example",
        None,
        |_, _| async {
            std::fs::rename(&manifest, manifest.with_extension("unavailable")).unwrap();
            beale_safety::ReviewDecision {
                failure: None,
                user_question: None,
                approved: false,
                reviewed: false,
                reason: "Synthetic reviewer outage".into(),
            }
        },
    )
    .await
    .unwrap_err();
    assert!(blocked.is_error && blocked.review_unavailable);
    assert!(blocked.output.contains("workspace scope"));
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn repeated_scope_edits_stop_only_the_reviewed_tool() {
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let app = beale_workspaces::router("example-token".into(), state.workspaces.clone());
    let path = beale_contracts::WORKSPACE_RULES_PATH.replace("{id}", &workspace);
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let decision = tool_runtime::review_current_scope(
        &state,
        &workspace,
        "session-example",
        None,
        |_, context| {
            let app = app.clone();
            let path = path.clone();
            let attempt = attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            async move {
                assert!(context.contains("Guidance:"));
                let reply = app
                    .oneshot(
                        axum::http::Request::builder()
                            .method("PUT")
                            .uri(path)
                            .header("authorization", "Bearer example-token")
                            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                            .body(Body::from(
                                beale_contracts::v1::UpdateWorkspaceRulesRequest {
                                    expected_revision: attempt as u64,
                                    rules: vec![format!("Synthetic scope revision {attempt}.")],
                                }
                                .encode_to_vec(),
                            ))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(reply.status(), StatusCode::OK);
                beale_safety::ReviewDecision {
                    failure: None,
                    user_question: None,
                    approved: true,
                    reviewed: true,
                    reason: "Synthetic approval".into(),
                }
            }
        },
    )
    .await
    .unwrap();
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert!(!decision.approved && decision.reviewed);
    assert!(decision.reason.contains("Retry this tool"));
    drop(app);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn tool_review_includes_workspace_and_user_permission_but_not_automatic_prompts() {
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let pending = tool_runtime::operator_review_context(
        &state,
        &workspace,
        "new-session-example",
        Some("I allow installing research CLI tools for this session. Read relevant prior research from ../example-prior-notes."),
    )
    .unwrap();
    assert!(pending.contains("I allow installing research CLI tools"));
    assert!(pending.contains("Read relevant prior research from ../example-prior-notes."));
    let session_id = commit(&recovery);
    let stored = state.db.session(&session_id).unwrap().unwrap().session;
    state
        .db
        .append_turn(
            &stored,
            &TurnRow {
                number: 2,
                provider: 1,
                method: 2,
                model: "example-model".into(),
                prompt: "Automatic continuation must not authorize tool installation".into(),
                answer: "Synthetic answer".into(),
                duration_ms: 1,
                internal_prompt: true,
            },
            false,
        )
        .unwrap();
    for number in 3..=8 {
        state
            .db
            .append_turn(
                &stored,
                &TurnRow {
                    number,
                    provider: 1,
                    method: 2,
                    model: "example-model".into(),
                    prompt: format!("Later operator note {number}"),
                    answer: "Synthetic answer".into(),
                    duration_ms: 1,
                    internal_prompt: false,
                },
                false,
            )
            .unwrap();
    }
    let context = tool_runtime::operator_review_context(
        &state,
        &workspace,
        &session_id,
        Some("I allow installing research CLI tools for this session."),
    )
    .unwrap();
    assert!(context.contains("Inspect synthetic fixtures only."));
    assert!(context.contains("The operator permits CLI tool installation"));
    assert!(context.contains("Inspect the synthetic fixture"));
    assert!(context.contains("I allow installing research CLI tools"));
    assert!(!context.contains("Automatic continuation must not authorize"));
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

fn request() -> SubmitSessionTurnRequest {
    SubmitSessionTurnRequest {
        workspace_id: Uuid::new_v4().to_string(),
        provider: 1,
        method: 2,
        model: "example-model".into(),
        prompt: "Inspect the synthetic fixture".into(),
        ..Default::default()
    }
}
fn fixture() -> (std::path::PathBuf, Recovery) {
    let root = std::env::temp_dir().join(format!("beale-recovery-example-{}", Uuid::new_v4()));
    let db = HostDatabase::open(&root).unwrap();
    migrate(&db).unwrap();
    let recovery = Recovery::admit(&db, &Uuid::new_v4().to_string(), &request()).unwrap();
    (root, recovery)
}

#[tokio::test]
async fn generated_title_updates_pending_session_list() {
    let (root, state, recovery) = registered_fixture().await;
    let (request, _) = recovery.current().unwrap();
    let session = StoredSession {
        id: Uuid::new_v4().to_string(),
        workspace_id: request.workspace_id,
        title: "Inspect the synthetic fixture".into(),
        agent_name: "ExampleAgent".into(),
        created_at_ms: 1,
        last_message_at_ms: 1,
    };
    recovery.seed(&session).unwrap();
    assert!(
        recovery
            .update_seed_title("other-example-session", "Wrong title")
            .is_err()
    );
    recovery
        .update_seed_title(&session.id, "Example Fixture Boundaries")
        .unwrap();
    assert_eq!(
        recovery.seed(&session).unwrap().title,
        "Example Fixture Boundaries"
    );
    let mut summaries = Vec::new();
    pending_summaries(&state, &mut summaries).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].title, "Example Fixture Boundaries");
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}
fn snapshot() -> Snapshot {
    Snapshot {
        state: LoopState::new(
            MessageFormat::Responses,
            vec![json!({"role":"user","content":"Example task"})],
        ),
        tools: vec![],
        reasoning: vec![],
        commentary: vec![],
        usage: vec![],
        segment: 17,
        elapsed_ms: 123,
        goal: Some("continue".into()),
    }
}
fn pending() -> PendingCall {
    PendingCall::new(InferenceCall {
        id: "call-example".into(),
        name: "example_tool".into(),
        arguments: "{}".into(),
    })
}

async fn registered_fixture() -> (std::path::PathBuf, SessionState, Recovery) {
    registered_fixture_for_mode(beale_contracts::workspace_mode::WorkspaceMode::Security).await
}

pub(crate) async fn registered_fixture_for_mode(
    mode: beale_contracts::workspace_mode::WorkspaceMode,
) -> (std::path::PathBuf, SessionState, Recovery) {
    let root =
        std::env::temp_dir().join(format!("beale-recovery-engine-example-{}", Uuid::new_v4()));
    let workspaces = WorkspaceStore::at(root.join("host")).unwrap();
    let app = beale_workspaces::router("example-token".into(), workspaces.clone());
    let request = beale_contracts::v1::CreateWorkspaceRequest {
        mode: mode as i32,
        name: "Example Workspace".into(),
        directory: root.join("workspace").to_string_lossy().into(),
        guidance: "Inspect synthetic fixtures only. The operator permits CLI tool installation for this workspace.".into(),
        rules: vec!["Only inspect synthetic fixtures.".into()],
        ..Default::default()
    };
    let reply = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(beale_contracts::WORKSPACES_PATH)
                .header("authorization", "Bearer example-token")
                .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                .body(Body::from(request.encode_to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::CREATED);
    let workspace = beale_contracts::v1::WorkspaceSummary::decode(
        axum::body::to_bytes(reply.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    let state = build_state("example-token".into(), workspaces).unwrap();
    let mut request = self::request();
    request.workspace_id = workspace.id;
    let recovery = Recovery::admit(&state.db, &Uuid::new_v4().to_string(), &request).unwrap();
    (root, state, recovery)
}

#[tokio::test]
async fn review_outage_notice_survives_reconnect_and_stays_on_the_active_session() {
    let (root, state, recovery) = registered_fixture().await;
    let session = StoredSession {
        id: Uuid::new_v4().to_string(),
        workspace_id: recovery.current().unwrap().0.workspace_id,
        title: "Synthetic fixture".into(),
        agent_name: "ExampleAgent".into(),
        created_at_ms: 1,
        last_message_at_ms: 1,
    };
    recovery.seed(&session).unwrap();
    Recovery::review_notice(&state.db, "session-other").unwrap();
    assert!(recovery.events(0).unwrap().0.is_empty());
    Recovery::review_notice(&state.db, &session.id).unwrap();
    Recovery::review_notice(&state.db, &session.id).unwrap();
    let reopened = Recovery {
        db: HostDatabase::open(state.workspaces.root()).unwrap(),
        id: recovery.id.clone(),
    };
    let (events, done) = reopened.events(0).unwrap();
    assert!(!done);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, SessionStreamKind::Recovering as i32);
    assert!(events[0].text.contains("Auto-Review"));
    assert!(events[0].text.contains("has not run"));
    drop(reopened);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn transient_host_failure_notice_is_durable_deduplicated_and_nonterminal() {
    let (root, state, recovery) = registered_fixture().await;
    recovery.recovering_notice().unwrap();
    recovery.recovering_notice().unwrap();
    let (events, done) = recovery.events(0).unwrap();
    assert!(!done);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, SessionStreamKind::Recovering as i32);
    assert!(events[0].text.starts_with("Recovery:"));
    let reopened = Recovery {
        db: state.db.clone(),
        id: recovery.id.clone(),
    };
    assert_eq!(reopened.events(0).unwrap(), (events, false));
    recovery
        .append(
            &SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                text: "Example progress".into(),
                segment_index: 1,
                ..Default::default()
            },
            false,
        )
        .unwrap();
    recovery.recovering_notice().unwrap();
    assert_eq!(recovery.events(0).unwrap().0.len(), 3);
    drop(reopened);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn engine_resumes_final_checkpoint_and_publishes_exactly_one_turn() {
    let (root, state, recovery) = registered_fixture().await;
    let mut saved = snapshot();
    saved
        .state
        .finish(Ending::Answer, "Recovered final answer".into());
    recovery.save(&saved).unwrap();
    let detail = engine::run_recoverable(state.clone(), None, None, &recovery)
        .await
        .unwrap();
    assert_eq!(
        detail.messages.last().unwrap().text,
        "Recovered final answer"
    );
    let second = engine::run_recoverable(state.clone(), None, None, &recovery)
        .await
        .unwrap();
    assert_eq!(second, detail);
    let id = &detail.summary.unwrap().id;
    assert_eq!(state.db.session(id).unwrap().unwrap().turns.len(), 1);
    AgentFiles::remove_session(id).unwrap();
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn repeated_provider_safeguard_receipt_survives_restart_and_commits_paused_turn() {
    let (root, state, recovery) = registered_fixture().await;
    let mut saved = snapshot();
    saved.state.safeguard_recoveries = 1;
    recovery.save(&saved).unwrap();
    let beale_contracts::agent_state::Phase::Infer { operation_id } = &saved.state.phase else {
        panic!("expected inference");
    };
    recovery
        .save_inference(operation_id, &InferOutcome::Safeguard)
        .unwrap();
    let id = recovery.id.clone();
    drop(recovery);
    let recovery = Recovery {
        db: state.db.clone(),
        id,
    };
    // No provider is configured: recovery must consume the durable outcome.
    let (tx, mut rx) = mpsc::channel(32);
    let detail = engine::run_recoverable(state.clone(), Some(tx), None, &recovery)
        .await
        .unwrap();
    let mut recovering = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if event.kind == SessionStreamKind::Recovering as i32 {
            recovering.push(event);
        }
    }
    assert_eq!(recovering.len(), 1);
    assert_eq!(recovering[0].segment_index, 34);
    assert!(recovering[0].text.starts_with("Provider safeguard:"));
    assert!(
        detail
            .messages
            .last()
            .unwrap()
            .text
            .contains("provider safeguard repeated")
    );
    let saved = recovery.load().unwrap().unwrap();
    assert_eq!(saved.state.safeguard_recoveries, 1);
    assert!(matches!(
        saved.state.phase,
        beale_contracts::agent_state::Phase::Done {
            ending: Ending::Interrupted,
            ..
        }
    ));
    let second = engine::run_recoverable(state.clone(), None, None, &recovery)
        .await
        .unwrap();
    assert_eq!(second, detail);
    let session_id = &detail.summary.unwrap().id;
    assert_eq!(
        state.db.session(session_id).unwrap().unwrap().turns.len(),
        1
    );
    AgentFiles::remove_session(session_id).unwrap();
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn engine_refuses_unknown_execution_and_keeps_first_turn_discoverable() {
    let (root, state, recovery) = registered_fixture().await;
    let call = pending();
    let mut saved = snapshot();
    saved.state.phase = beale_agent_loop::Phase::Tools {
        calls: vec![call.clone()],
        batch: vec![],
        prior_input_len: Some(1),
    };
    recovery.save(&saved).unwrap();
    recovery.begin_tool(&call).unwrap();
    assert_eq!(
        engine::run_recoverable(state.clone(), None, None, &recovery)
            .await
            .err(),
        Some(TurnError::Uncertain)
    );
    let mut summaries = vec![];
    pending_summaries(&state, &mut summaries).unwrap();
    assert_eq!(summaries.len(), 1);
    assert!(recovery.committed().unwrap().is_none());
    assert_eq!(recovery.load().unwrap().unwrap().state, saved.state);
    let app = session_router(state.clone());
    let reply = app
        .oneshot(
            axum::http::Request::builder()
                .uri(beale_contracts::SESSION_RECOVERY_PATH.replace("{id}", &summaries[0].id))
                .header("authorization", "Bearer example-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let loaded = beale_contracts::v1::SessionRecovery::decode(
        axum::body::to_bytes(reply.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(loaded.turn_id, recovery.id);
    assert_eq!(loaded.request.unwrap(), recovery.current().unwrap().0);
    AgentFiles::remove_session(&summaries[0].id).unwrap();
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn recovery_lookup_does_not_restore_superseded_failures_but_keeps_unknown_effects() {
    let (root, state, old) = registered_fixture().await;
    let session_id = Uuid::new_v4().to_string();
    let (mut request, _) = old.current().unwrap();
    request.session_id = session_id.clone();
    state
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET session_key=?2,done=1,error_status=400 WHERE id=?1",
                params![old.id, session_id],
            )?;
            Ok(())
        })
        .unwrap();
    let app = session_router(state.clone());
    let load = || async {
        let reply = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri(beale_contracts::SESSION_RECOVERY_PATH.replace("{id}", &session_id))
                    .header("authorization", "Bearer example-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        beale_contracts::v1::SessionRecovery::decode(
            axum::body::to_bytes(reply.into_body(), 65536)
                .await
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(load().await.turn_id, old.id);
    let newer = Recovery::admit(&state.db, &Uuid::new_v4().to_string(), &request).unwrap();
    assert_eq!(load().await.turn_id, newer.id);
    state
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET done=1,committed=?2 WHERE id=?1",
                params![newer.id, session_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(load().await.request.is_none());
    // Even an older receipt with an unknown tool effect must remain visible.
    old.begin_tool(&pending()).unwrap();
    state
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET error_status=412 WHERE id=?1",
                [&old.id],
            )?;
            Ok(())
        })
        .unwrap();
    let unresolved = load().await;
    assert_eq!(unresolved.turn_id, old.id);
    assert_eq!(unresolved.unresolved_tools.len(), 1);
    drop(newer);
    drop(old);
    drop(state);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn recovery_lookup_reports_a_durable_pending_stop() {
    let (root, state, recovery) = registered_fixture().await;
    assert!(!recovery::view(&state, &recovery.id).unwrap().stop_requested);
    state
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET stopped=1 WHERE id=?1",
                [&recovery.id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(recovery::view(&state, &recovery.id).unwrap().stop_requested);
    drop(recovery);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn stop_after_result_before_checkpoint_retains_completed_tool_output() {
    let (root, state, recovery) = registered_fixture().await;
    let call = pending();
    let mut saved = snapshot();
    saved.state.phase = beale_agent_loop::Phase::Tools {
        calls: vec![call.clone()],
        batch: vec![],
        prior_input_len: Some(1),
    };
    recovery.save(&saved).unwrap();
    recovery.begin_tool(&call).unwrap();
    recovery
        .finish_tool(
            &call,
            &ToolReceipt {
                row: ToolCallRow {
                    id: call.publish_id.clone(),
                    turn_number: 1,
                    ordinal: 0,
                    name: call.call.name.clone(),
                    summary: "Example completed tool".into(),
                    arguments: "{}".into(),
                    output: "Retained completed example output".into(),
                    is_error: false,
                    agent_role: "main".into(),
                    created_at_ms: 1,
                },
                elapsed_ms: 456,
                goal: None,
                output: "Retained completed example output".into(),
                review_unavailable: false,
            },
        )
        .unwrap();
    let (_stop, receiver) = watch::channel(true);
    let detail = engine::run_recoverable(state.clone(), None, Some(receiver), &recovery)
        .await
        .unwrap();
    let id = &detail.summary.unwrap().id;
    assert_eq!(detail.messages.last().unwrap().tools.len(), 1);
    assert_eq!(
        state
            .db
            .tool_call(id, &call.publish_id)
            .unwrap()
            .unwrap()
            .output,
        "Retained completed example output"
    );
    assert!(detail.total_duration_ms >= 456);
    assert_eq!(recovery.load().unwrap().unwrap().state.executed_calls, 1);
    AgentFiles::remove_session(id).unwrap();
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn identity_checkpoint_and_result_receipts_survive_reopening() {
    let (root, recovery) = fixture();
    let (original, _) = recovery.current().unwrap();
    Recovery::admit(&recovery.db, &recovery.id, &original).unwrap();
    let mut changed = original;
    changed.prompt = "Different synthetic task".into();
    assert!(Recovery::admit(&recovery.db, &recovery.id, &changed).is_err());
    let saved = snapshot();
    recovery.save(&saved).unwrap();
    let call = pending();
    assert!(recovery.begin_tool(&call).unwrap().is_none());
    let result = ToolReceipt {
        row: ToolCallRow {
            id: call.publish_id.clone(),
            turn_number: 1,
            ordinal: 0,
            name: "example_tool".into(),
            summary: "Example tool".into(),
            arguments: "{}".into(),
            output: "Example result".into(),
            is_error: false,
            agent_role: "main".into(),
            created_at_ms: 1,
        },
        goal: saved.goal.clone(),
        elapsed_ms: 123,
        output: "Retained example result".into(),
        review_unavailable: false,
    };
    recovery.finish_tool(&call, &result).unwrap();
    let inference = InferOutcome::Completed(ModelStep {
        text: "Example final answer".into(),
        ..Default::default()
    });
    recovery
        .save_inference("infer-example", &inference)
        .unwrap();
    let id = recovery.id.clone();
    drop(recovery);
    let db = HostDatabase::open(&root).unwrap();
    migrate(&db).unwrap();
    let reopened = Recovery { db, id };
    assert_eq!(reopened.load().unwrap().unwrap().state, saved.state);
    assert_eq!(
        reopened.begin_tool(&call).unwrap().unwrap().output,
        result.output
    );
    assert_eq!(
        reopened.inference("infer-example").unwrap(),
        Some(inference)
    );
    let mut changed = call;
    changed.call.arguments = "{\"changed\":true}".into();
    assert!(reopened.begin_tool(&changed).is_err());
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interrupted_tool_remains_uncertain_and_is_never_dispatched_again() {
    let (root, recovery) = fixture();
    let call = pending();
    assert!(recovery.tool_receipt(&call).unwrap().is_none());
    assert!(recovery.begin_tool(&call).unwrap().is_none());
    let reopened = Recovery {
        db: HostDatabase::open(&root).unwrap(),
        id: recovery.id.clone(),
    };
    for _ in 0..3 {
        let error = reopened.begin_tool(&call).err().unwrap();
        assert!(error.downcast_ref::<Uncertain>().is_some());
    }
    drop(reopened);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

fn commit(recovery: &Recovery) -> String {
    let (request, _) = recovery.current().unwrap();
    let id = Uuid::new_v4().to_string();
    let session = SessionRow {
        id: id.clone(),
        workspace_id: request.workspace_id,
        title: "Example session".into(),
        agent_name: String::new(),
        created_at_ms: 1,
        last_message_at_ms: 1,
    };
    let turn = TurnRow {
        number: 1,
        provider: 1,
        method: 2,
        model: request.model,
        prompt: request.prompt,
        answer: "Retained example answer".into(),
        duration_ms: 1,
        internal_prompt: false,
    };
    recovery
        .db
        .append_turn_with_metadata(
            &session,
            &turn,
            true,
            TurnActivity {
                tools: &[],
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                extensions: &[recovery],
                ..Default::default()
            },
        )
        .unwrap();
    id
}

#[tokio::test]
async fn crash_after_atomic_turn_commit_returns_existing_turn_without_inference() {
    let (root, recovery) = fixture();
    let id = commit(&recovery);
    let state = build_state(
        "example-token".into(),
        WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    let detail = engine::run_recoverable(state, None, None, &recovery)
        .await
        .unwrap();
    assert_eq!(detail.summary.unwrap().id, id);
    assert_eq!(recovery.db.session(&id).unwrap().unwrap().turns.len(), 1);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn reconnect_replays_only_events_after_cursor_and_rejects_changed_request() {
    let (root, recovery) = fixture();
    let (request, _) = recovery.current().unwrap();
    recovery
        .append(
            &SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                text: "Retained partial answer".into(),
                ..Default::default()
            },
            false,
        )
        .unwrap();
    let completed = SessionStreamEvent {
        kind: SessionStreamKind::Completed as i32,
        detail: Some(SessionDetail::default()),
        ..Default::default()
    };
    recovery.append(&completed, true).unwrap();
    let state = build_state(
        "example-token".into(),
        WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    let app = session_router(state);
    let make = |request: &SubmitSessionTurnRequest, cursor: &str| {
        axum::http::Request::builder()
            .method("POST")
            .uri(SESSION_TURN_STREAM_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .header(SESSION_TURN_ID_HEADER, &recovery.id)
            .header(beale_contracts::SESSION_EVENT_CURSOR_HEADER, cursor)
            .body(Body::from(request.encode_to_vec()))
            .unwrap()
    };
    let response = app.clone().oneshot(make(&request, "1")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[beale_contracts::SESSION_RECOVERY_HEADER],
        "1"
    );
    let bytes = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), session_stream_frame(&completed).unwrap());
    let mut changed = request;
    changed.prompt = "Different task".into();
    assert_eq!(
        app.clone()
            .oneshot(make(&changed, "0"))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        app.oneshot(make(&changed, "-1")).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn final_checkpoint_and_goal_continuation_are_independently_recoverable() {
    let (root, recovery) = fixture();
    let mut saved = snapshot();
    saved.state.finish(Ending::Answer, "Example answer".into());
    recovery.save(&saved).unwrap();
    let id = commit(&recovery);
    assert_eq!(recovery.committed().unwrap(), Some(id.clone()));
    let (mut next, _) = recovery.current().unwrap();
    next.session_id = id;
    next.prompt = "Continue the example goal".into();
    recovery.next(&next).unwrap();
    assert!(recovery.committed().unwrap().is_none());
    assert!(recovery.load().unwrap().is_none());
    let (current, automatic) = recovery.current().unwrap();
    assert_eq!(current, next);
    assert!(automatic);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn durable_session_owner_blocks_competing_turns_across_restarts() {
    let (root, recovery) = fixture();
    let mut request = request();
    request.session_id = Uuid::new_v4().to_string();
    let owner = Recovery::admit(&recovery.db, &Uuid::new_v4().to_string(), &request).unwrap();
    let reopened = HostDatabase::open(&root).unwrap();
    assert!(Recovery::admit(&reopened, &Uuid::new_v4().to_string(), &request).is_err());
    Recovery::admit(&reopened, &owner.id, &request).unwrap();
    owner.begin_tool(&pending()).unwrap();
    owner
        .append(
            &SessionStreamEvent {
                kind: SessionStreamKind::Failed as i32,
                text: "Uncertain example execution".into(),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    assert!(Recovery::admit(&reopened, &Uuid::new_v4().to_string(), &request).is_err());
    drop(reopened);
    drop(owner);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn automation_reclaims_its_durable_turn_and_reconciles_lost_completion() {
    let (root, recovery) = fixture();
    let session = commit(&recovery);
    let row = recovery.db.session(&session).unwrap().unwrap().session;
    recovery.db.add_automation_job(&row, "minute").unwrap();
    let now = tool_runtime::unix_ms();
    let claim = recovery.db.claim_due_automation(now).unwrap().unwrap();
    let job = Recovery::admit(&recovery.db, &claim.run_id, &request()).unwrap();
    recovery
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE automation_runs SET lease_expires_at_ms=0 WHERE id=?1",
                [&claim.run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let state = build_state(
        "example-token".into(),
        WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    sync_automations(&state).await.unwrap();
    assert_eq!(state.db.interrupt_automation_runs(now).unwrap(), 0);
    job.append(
        &SessionStreamEvent {
            kind: SessionStreamKind::Completed as i32,
            detail: Some(SessionDetail {
                summary: Some(SessionSummary {
                    id: session.clone(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        true,
    )
    .unwrap();
    sync_automations(&state).await.unwrap();
    let (status, saved): (i32, String) = state
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT status,session_id FROM automation_runs WHERE id=?1",
                [&claim.run_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(status, 2);
    assert_eq!(saved, session);
    drop(state);
    drop(job);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn stop_survives_client_disconnect_and_host_reopen() {
    let (root, recovery) = fixture();
    let state = build_state(
        "example-token".into(),
        WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    let app = session_router(state);
    let reply = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(SESSION_TURN_STOP_PATH.replace("{id}", &recovery.id))
                .header("authorization", "Bearer example-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::NO_CONTENT);
    let reopened = HostDatabase::open(&root).unwrap();
    assert!(
        reopened
            .with_connection(|db| Ok(db.query_row(
                "SELECT stopped FROM session_recovery WHERE id=?1",
                [&recovery.id],
                |r| r.get::<_, bool>(0)
            )?))
            .unwrap()
    );
    drop(reopened);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn user_questions_are_session_scoped_durable_and_only_wait_for_their_own_answer() {
    use beale_contracts::questions::{
        self as contract, Answer, AnswerRequest, ListRequest, ListResponse,
    };
    let (root, state, recovery) = registered_fixture().await;
    let (request, _) = recovery.current().unwrap();
    let session = StoredSession {
        id: Uuid::new_v4().to_string(),
        workspace_id: request.workspace_id,
        title: "Example questions".into(),
        agent_name: "ExampleAgent".into(),
        created_at_ms: 1,
        last_message_at_ms: 1,
    };
    recovery.seed(&session).unwrap();
    // No session row exists yet: first-turn questions must still be reachable.
    assert!(state.db.session(&session.id).unwrap().is_none());
    let spawn = |operation: &'static str| {
        let state = state.clone();
        let session_id = session.id.clone();
        let workspace_id = session.workspace_id.clone();
        tokio::spawn(async move {
            crate::questions::ask(
                &state,
                &crate::questions::Owner {
                    workspace: &workspace_id,
                    session: &session_id,
                    agent: operation,
                    role: "Example agent",
                    operation,
                    assignment: None,
                },
                json!({"question":"Choose an example format.","options":["Table","Text"]}),
            )
            .await
        })
    };
    let app = session_router(state.clone());
    let http_request = |path: &str, body: serde_json::Value, auth: bool| {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json");
        if auth {
            builder = builder.header("authorization", "Bearer example-token");
        }
        builder.body(Body::from(body.to_string())).unwrap()
    };
    let list = serde_json::to_value(ListRequest {
        session_id: session.id.clone(),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(http_request(contract::LIST_PATH, list.clone(), false))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let first = spawn("first-example");
    let second = spawn("second-example");
    let pending = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let response = app
                .clone()
                .oneshot(http_request(contract::LIST_PATH, list.clone(), true))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let pending: ListResponse = serde_json::from_slice(
                &axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap(),
            )
            .unwrap();
            if pending.questions.len() == 2 {
                break pending;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!first.is_finished() && !second.is_finished());
    // Dropping a waiter and reopening the same operation reuses its durable card.
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    let first = spawn("first-example");
    let id = state
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT id FROM session_questions WHERE operation_id='first-example'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    let answer = AnswerRequest {
        session_id: session.id.clone(),
        question_id: id,
        answer: Answer::Other {
            text: "Example diagram".into(),
        },
    };
    let mut wrong = answer.clone();
    wrong.session_id = Uuid::new_v4().to_string();
    assert_eq!(
        app.clone()
            .oneshot(http_request(
                contract::ANSWER_PATH,
                serde_json::to_value(wrong).unwrap(),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    for _ in 0..2 {
        assert_eq!(
            app.clone()
                .oneshot(http_request(
                    contract::ANSWER_PATH,
                    serde_json::to_value(&answer).unwrap(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
    }
    let output = tokio::time::timeout(std::time::Duration::from_secs(5), first)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(output.contains("Example diagram"));
    assert!(!second.is_finished());
    let mut conflict = answer.clone();
    conflict.answer = Answer::Option { index: 0 };
    assert_eq!(
        app.clone()
            .oneshot(http_request(
                contract::ANSWER_PATH,
                serde_json::to_value(conflict).unwrap(),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    state
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET stopped=1 WHERE id=?1",
                [&recovery.id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(5), second)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    let other = pending
        .questions
        .iter()
        .find(|q| q.id != answer.question_id)
        .unwrap();
    let stale = AnswerRequest {
        session_id: session.id.clone(),
        question_id: other.id.clone(),
        answer: Answer::Option { index: 0 },
    };
    assert_eq!(
        app.clone()
            .oneshot(http_request(
                contract::ANSWER_PATH,
                serde_json::to_value(stale).unwrap(),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    drop(app);
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn unfinished_question_receipts_are_replayable_but_unknown_effects_are_not() {
    let (root, recovery) = fixture();
    let mut question = pending();
    question.call.name = beale_contracts::questions::TOOL.into();
    assert!(recovery.begin_tool(&question).unwrap().is_none());
    assert!(recovery.tool_receipt(&question).unwrap().is_none());
    assert!(recovery.begin_tool(&question).unwrap().is_none());
    let mut effect = pending();
    effect.publish_id = "effect-example".into();
    assert!(recovery.begin_tool(&effect).unwrap().is_none());
    assert!(recovery.tool_receipt(&effect).is_err());
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn guardian_answer_is_re_reviewed_in_exact_scope_and_replay_keeps_that_answer() {
    use crate::questions::{Owner, review_using};
    use beale_contracts::questions::{Answer, Draft};
    let (root, state, recovery) = registered_fixture().await;
    let workspace = recovery.current().unwrap().0.workspace_id;
    let owner = Owner {
        workspace: &workspace,
        session: "session-example",
        agent: "agent-example",
        role: "Example agent",
        operation: "action-example",
        assignment: None,
    };
    let arguments = json!({"destination":"example.test","report":"synthetic"});
    let request = beale_safety::ReviewRequest {
        agent: None,
        provider: Provider::OpenAi,
        mode: AuthMode::ApiKey,
        model: "example-model",
        research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
        name: "plugin_call",
        arguments: &arguments,
        workspace_context: "Only publish the synthetic report to example.test.",
        recent_tool_calls: &[],
        inspector: None,
    };
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let review = review_using(&state, &owner, &request, |context| {
        let count = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        async move {
            assert!(context.starts_with("Only publish the synthetic report to example.test."));
            if count > 0 {
                assert!(context.contains("Do not publish"));
            }
            beale_safety::ReviewDecision {
                failure: None,
                approved: false,
                reviewed: true,
                reason: "Synthetic user decision".into(),
                user_question: (count == 0).then_some(Draft {
                    question: "Publish the example report?".into(),
                    options: vec!["Approve this action".into(), "Do not publish".into()],
                }),
            }
        }
    });
    let answer = async {
        tokio::time::timeout(std::time::Duration::from_secs(5),async {
            loop {
                let updated = state.db.with_connection(|db| Ok(db.execute("UPDATE session_questions SET answer=?1 WHERE operation_id='action-example'",[serde_json::to_string(&Answer::Option { index:1 })?])?)).unwrap();
                if updated == 1 { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
    };
    let (decision, ()) = tokio::join!(review, answer);
    assert!(!decision.approved);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    // Replay skips the initial review and supplies the exact saved response.
    let replay = review_using(&state, &owner, &request, |context| async move {
        assert!(context.contains("Do not publish"));
        beale_safety::ReviewDecision {
            failure: None,
            approved: false,
            reviewed: true,
            reason: "Declined".into(),
            user_question: None,
        }
    })
    .await;
    assert!(!replay.approved);
    drop(state);
    drop(recovery);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "swarm")]
#[tokio::test]
async fn interrupted_host_agent_questions_survive_restart_and_never_replay_tools() {
    use crate::runner::{Backend, HOST_RUNNER, HostBackend, Journal, Profile};
    use beale_contracts::{
        questions::{self as contract, Answer, AnswerRequest, ListResponse},
        runner::*,
    };
    for answer in [
        Answer::Option { index: 0 },
        Answer::Option { index: 1 },
        Answer::Other {
            text: "Inspected the synthetic output; its outcome remains unknown.".into(),
        },
    ] {
        let (root, state, recovery) = registered_fixture().await;
        let (request, _) = recovery.current().unwrap();
        let session = StoredSession {
            id: Uuid::new_v4().to_string(),
            workspace_id: request.workspace_id,
            title: "Example recovery".into(),
            agent_name: "ExampleAgent".into(),
            created_at_ms: 1,
            last_message_at_ms: 1,
        };
        recovery.seed(&session).unwrap();
        let call = pending();
        let mut loop_state = LoopState::new(
            MessageFormat::Responses,
            vec![json!({"role":"user","content":"Synthetic task"})],
        );
        loop_state.phase = beale_agent_loop::Phase::Tools {
            calls: vec![call.clone()],
            batch: vec![],
            prior_input_len: Some(1),
        };
        let assignment = Assignment {
            lease: Lease {
                assignment_id: "assignment-example".into(),
                epoch: 1,
            },
            runner_id: HOST_RUNNER.into(),
            lease_expires_at_ms: crate::runner::now() + 300_000,
            workspace_id: session.workspace_id.clone(),
            session_id: session.id.clone(),
            agent_id: "agent-example".into(),
            parent_agent_id: None,
            role: "orchestrator".into(),
            turn_number: 1,
            purpose: Purpose::Discovery,
            config_revision: 1,
            inference_profile_id: "profile-example".into(),
            instructions: "Synthetic instructions".into(),
            tools: vec![],
            features: vec![],
            plugins: vec![],
            workspace_revision: "snapshot-example".into(),
            files: vec![],
            required_capabilities: vec![LOOP_CAPABILITY.into()],
            checkpoint: Checkpoint {
                schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
                revision: 0,
                state: loop_state,
            },
        };
        let journal = Journal::open(state.db.clone()).unwrap();
        journal
            .assign_once(
                &assignment,
                &Profile {
                    id: "profile-example".into(),
                    provider: 1,
                    method: 1,
                    model: "model-example".into(),
                    reasoning_effort: 0,
                    custom_provider_id: String::new(),
                },
            )
            .unwrap();
        let operation = Operation {
            context: OperationContext {
                lease: assignment.lease.clone(),
                config_revision: 1,
                operation_id: call.publish_id.clone(),
            },
            payload: call.clone(),
        };
        state.db.with_connection(|db| {
            db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,?2,0,'call_tool','synthetic-fingerprint','indeterminate',?3)", beale_storage::rusqlite::params![assignment.lease.assignment_id,call.publish_id,serde_json::to_string(&Request::CallTool(operation))?])?;
            Ok(())
        }).unwrap();
        let spawn = || {
            let backend = HostBackend(state.clone());
            let assignment = assignment.clone();
            tokio::spawn(async move { backend.recover_host(&assignment).await })
        };
        let waiter = spawn();
        let app = session_router(state.clone());
        let send = |path: &str, body: Value| {
            axum::http::Request::post(path)
                .header("authorization", "Bearer example-token")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let question = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let response = app
                    .clone()
                    .oneshot(send(contract::LIST_PATH, json!({"session_id":session.id})))
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let list: ListResponse = serde_json::from_slice(
                    &axum::body::to_bytes(response.into_body(), 65_536)
                        .await
                        .unwrap(),
                )
                .unwrap();
                if let Some(question) = list.questions.into_iter().next() {
                    break question;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(question.action.contains(&call.call.name));
        waiter.abort();
        let _ = waiter.await;
        let waiter = spawn();
        let response = app
            .oneshot(send(
                contract::ANSWER_PATH,
                serde_json::to_value(AnswerRequest {
                    session_id: session.id.clone(),
                    question_id: question.id,
                    answer: answer.clone(),
                })
                .unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let (status, encoded): (String, String) = state
            .db
            .with_connection(|db| {
                Ok(db.query_row(
                    "SELECT state,response FROM runner_operations WHERE assignment_id=?1 AND id=?2",
                    beale_storage::rusqlite::params![
                        assignment.lease.assignment_id,
                        call.publish_id
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!(status, "committed");
        let Response::ToolResult(result) = serde_json::from_str(&encoded).unwrap() else {
            panic!("expected unknown outcome receipt")
        };
        assert!(result.is_error && result.model_output.contains("Outcome unknown"));
        assert_eq!(result.committed_operations, [call.publish_id]);
        assert_eq!(
            state.db.with_connection(|db| Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM runner_controls WHERE assignment_id=?1 AND command=?2)", beale_storage::rusqlite::params![assignment.lease.assignment_id,serde_json::to_string(&Control::Stop)?], |row| row.get::<_, bool>(0))?)).unwrap(),
            matches!(answer, Answer::Option { index: 1 })
        );
        assert!(!root.join("example.txt").exists());
        drop(state);
        drop(journal);
        drop(recovery);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[path = "recovery_tests/coverage.rs"]
mod coverage_tests;

#[tokio::test]
async fn permanent_review_prompt_rejection_is_a_blocked_call_not_a_dead_worker() {
    use beale_safety::ReviewFailure;
    for mode in [
        beale_contracts::workspace_mode::WorkspaceMode::Security,
        beale_contracts::workspace_mode::WorkspaceMode::Ciphers,
        beale_contracts::workspace_mode::WorkspaceMode::History,
    ] {
        let (root, state, recovery) = registered_fixture_for_mode(mode).await;
        let workspace = recovery.current().unwrap().0.workspace_id;
        for (failure, ends_turn) in [
            (Some(ReviewFailure::PromptRejected), false),
            (Some(ReviewFailure::ProviderSafeguard), true),
            (None, true),
        ] {
            let ends_turn = ends_turn
                && (failure.is_some()
                    || mode != beale_contracts::workspace_mode::WorkspaceMode::Ciphers);
            let calls = std::cell::Cell::new(0);
            let blocked = tool_runtime::review_current_scope(
                &state,
                &workspace,
                "session-example",
                None,
                |_, _| {
                    calls.set(calls.get() + 1);
                    std::future::ready(beale_safety::ReviewDecision {
                        failure,
                        approved: false,
                        reviewed: false,
                        user_question: None,
                        reason: "Synthetic provider rejection; the tool was not run.".into(),
                    })
                },
            )
            .await
            .unwrap_err();
            assert_eq!(calls.get(), 1);
            assert!(blocked.is_error);
            assert_eq!(blocked.review_unavailable, ends_turn);
            if failure == Some(ReviewFailure::PromptRejected) {
                assert!(blocked.output.contains("Do not retry"));
                assert!(blocked.output.contains("independent work"));
            }
        }
        // Independent authorized work still requires and receives a fresh approval.
        let decision = tool_runtime::review_current_scope(
            &state,
            &workspace,
            "session-example",
            None,
            |_, _| {
                std::future::ready(beale_safety::ReviewDecision {
                    failure: None,
                    approved: true,
                    reviewed: true,
                    user_question: None,
                    reason: "Synthetic independent authorized action".into(),
                })
            },
        )
        .await
        .unwrap();
        assert!(decision.approved && decision.reviewed);
        drop(recovery);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
}
