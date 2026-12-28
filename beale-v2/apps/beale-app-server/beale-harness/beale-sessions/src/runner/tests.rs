use super::*;
#[cfg(feature = "swarm")]
mod activity;

#[tokio::test]
async fn inspection_replies_require_the_pending_operation_current_lease_and_one_time_challenge() {
    let f = Fixture::new(FakeBackend::default());
    let call = f.tool();
    f.proxy
        .journal
        .begin(&f.principal, context(&call).unwrap(), &call, now())
        .unwrap();
    let broker = f.backend.inspection_broker.clone();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let registration = broker.register(&f.principal, sender).unwrap();
    let redactor = beale_tools::Redactor::new(["example-review-secret-value".to_owned()]);
    let inspector = crate::review_inspection::RemoteInspection {
        broker: &broker,
        assignment: &f.assignment,
        operation: "tool-example",
        redactor: &redactor,
    };
    let range = beale_safety::ReviewFileRead {
        path: "scripts/example.py".into(),
        offset: 0,
        limit: 8192,
    };
    let read = beale_safety::ReviewInspector::read(&inspector, &range);
    let respond = async {
        let challenge_frame = receiver.recv().await.unwrap();
        let Response::ReviewInspection(op) = challenge_frame.body else {
            panic!("expected inspection")
        };
        let reply = Request::ReviewInspection(Operation {
            context: op.context.clone(),
            payload: beale_contracts::review::InspectionReply {
                id: op.payload.id,
                source: Some("print('example-review-secret-value')".into()),
            },
        });
        let mut wrong = reply.clone();
        if let Request::ReviewInspection(op) = &mut wrong {
            op.context.config_revision += 1;
        }
        assert!(matches!(f.call(wrong).await, Response::Error { .. }));
        let mut wrong_principal = f.principal.clone();
        wrong_principal.generation += 1;
        assert!(matches!(
            f.proxy
                .handle(&wrong_principal, frame(reply.clone()))
                .await
                .body,
            Response::Error { .. }
        ));
        let mut wrong = reply.clone();
        if let Request::ReviewInspection(op) = &mut wrong {
            op.context.lease.epoch += 1;
        }
        assert!(matches!(f.call(wrong).await, Response::Error { .. }));
        let mut wrong = reply.clone();
        if let Request::ReviewInspection(op) = &mut wrong {
            op.payload.id = "wrong-challenge".into();
        }
        assert!(matches!(f.call(wrong).await, Response::Error { .. }));
        assert_eq!(f.call(reply.clone()).await, Response::Accepted);
        assert!(matches!(f.call(reply).await, Response::Error { .. }));
    };
    let (source, ()) = tokio::join!(read, respond);
    let source = source.unwrap();
    assert_eq!(source["content"], "print('[redacted host secret]')");
    assert_eq!(source["eof"], true);
    drop(registration);
    assert!(
        broker
            .inspect(&f.assignment, "tool-example", "scripts/example.py")
            .await
            .is_err()
    );
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 0);
    f.cleanup();
}

#[tokio::test]
async fn inspection_drops_disconnected_reads_and_rejects_stopped_operations() {
    let f = Fixture::new(FakeBackend::default());
    let call = f.tool();
    f.proxy
        .journal
        .begin(&f.principal, context(&call).unwrap(), &call, now())
        .unwrap();
    let broker = f.backend.inspection_broker.clone();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let registration = broker.register(&f.principal, sender).unwrap();
    let read = broker.inspect(&f.assignment, "tool-example", "example.py");
    let disconnect = async {
        let Response::ReviewInspection(op) = receiver.recv().await.unwrap().body else {
            panic!("expected inspection")
        };
        f.proxy
            .journal
            .control(&f.assignment.lease, Control::Stop)
            .unwrap();
        assert!(matches!(
            f.call(Request::ReviewInspection(Operation {
                context: op.context,
                payload: beale_contracts::review::InspectionReply {
                    id: op.payload.id,
                    source: Some("example".into())
                }
            }))
            .await,
            Response::Error { .. }
        ));
        drop(registration);
    };
    let (read, ()) = tokio::join!(read, disconnect);
    assert!(read.is_err());
    f.cleanup();
}

#[tokio::test]
async fn failed_empty_unknown_and_legacy_guest_receipts_do_not_become_evidence() {
    for (outcome, legacy) in [
        (
            ExecutionOutcome::Completed {
                output: "Synthetic failure".into(),
                is_error: true,
                exit_code: Some(1),
            },
            false,
        ),
        (
            ExecutionOutcome::Completed {
                output: String::new(),
                is_error: false,
                exit_code: Some(0),
            },
            false,
        ),
        (ExecutionOutcome::Indeterminate, false),
        (
            ExecutionOutcome::Interrupted {
                output: "Synthetic partial output".into(),
            },
            false,
        ),
        (
            ExecutionOutcome::Completed {
                output: "Legacy synthetic output".into(),
                is_error: false,
                exit_code: Some(0),
            },
            true,
        ),
    ] {
        let f = Fixture::new(FakeBackend::default());
        let Response::Execute(execution) = f.call(f.tool()).await else {
            panic!("expected execution");
        };
        f.proxy
            .journal
            .db
            .with_connection(|db| {
                assert!(
                    beale_storage::tool_evidence::lookup(db, "workspace-example", "tool-example")?
                        .is_none()
                );
                if legacy {
                    db.execute("UPDATE runner_operations SET started_at_ms=0", [])?;
                }
                Ok(())
            })
            .unwrap();
        f.call(Request::ExecutionReport(Operation {
            context: f.context("report-example"),
            payload: ExecutionReport {
                execution_id: execution.payload.execution_id,
                outcome,
            },
        }))
        .await;
        f.proxy
            .journal
            .db
            .with_connection(|db| {
                assert!(
                    beale_storage::tool_evidence::lookup(db, "workspace-example", "tool-example")?
                        .is_none()
                );
                Ok(())
            })
            .unwrap();
        f.cleanup();
    }
}

#[tokio::test]
async fn safeguard_receipt_replays_after_restart_but_cannot_retry_unchanged_input() {
    let mut f = Fixture::new(FakeBackend {
        safeguard: true,
        ..Default::default()
    });
    let inference = f.infer();
    assert_eq!(
        f.call(inference.clone()).await,
        Response::Inference(InferenceResult::Safeguard)
    );
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(
        f.call(inference.clone()).await,
        Response::Inference(InferenceResult::Safeguard)
    );
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    let mut retry = inference;
    if let Request::Infer(operation) = &mut retry {
        operation.payload.attempt += 1;
    }
    assert!(matches!(f.call(retry).await, Response::Error { .. }));
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[tokio::test]
async fn compaction_receipt_replays_after_restart_and_authorizes_exact_context_replacement() {
    let mut f = Fixture::new(FakeBackend {
        compact: true,
        ..Default::default()
    });
    let inference = f.infer();
    let response = f.call(inference.clone()).await;
    let Response::Inference(InferenceResult::Compacted { input, .. }) = &response else {
        panic!("expected backend compaction");
    };
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.input = input.clone();
    checkpoint.state.context_compactions = 1;
    let request = Request::Checkpoint(Operation {
        context: f.context("compaction-checkpoint-example"),
        payload: SaveCheckpoint {
            expected_revision: 0,
            checkpoint: checkpoint.clone(),
            incorporated_operations: vec![],
        },
    });
    error(&f.call(request.clone()).await, ErrorCode::OperationConflict);
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(f.call(inference).await, response);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    let mut authorized = request;
    let Request::Checkpoint(op) = &mut authorized else {
        unreachable!()
    };
    op.context.operation_id = "compaction-checkpoint-authorized".into();
    op.payload.incorporated_operations = vec!["infer-example".into()];
    op.payload
        .checkpoint
        .state
        .input
        .push(json!({"role":"user","content":"Forged example context"}));
    error(
        &f.call(authorized.clone()).await,
        ErrorCode::OperationConflict,
    );
    let Request::Checkpoint(op) = &mut authorized else {
        unreachable!()
    };
    op.context.operation_id = "compaction-checkpoint-exact".into();
    op.payload.checkpoint = checkpoint;
    assert_eq!(
        f.call(authorized.clone()).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    assert_eq!(
        f.call(authorized).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    f.cleanup();
}

#[tokio::test]
async fn host_restart_recovers_interrupted_inference_without_replaying_tools() {
    let mut f = Fixture::new(FakeBackend::default());
    let inference = f.infer();
    assert!(matches!(
        f.proxy
            .journal
            .begin(
                &f.principal,
                context(&inference).unwrap(),
                &inference,
                now()
            )
            .unwrap(),
        Begin::New(..)
    ));
    let Response::Execute(execution) = f.call(f.tool()).await else {
        panic!("expected dispatch");
    };
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert!(matches!(
        f.call(inference.clone()).await,
        Response::Inference(InferenceResult::Failed {
            retryable: true,
            ..
        })
    ));
    let mut next = inference;
    if let Request::Infer(operation) = &mut next {
        operation.context.operation_id = "infer-recovered".into();
    }
    assert!(matches!(
        f.call(next).await,
        Response::Inference(InferenceResult::Completed { .. })
    ));
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    error(&f.call(f.tool()).await, ErrorCode::Indeterminate);
    assert!(!execution.payload.execution_id.is_empty());
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[test]
fn reconnect_renews_expiry_and_retains_retryable_scoped_credential() {
    let f = Fixture::new(FakeBackend::default());
    let old_expiry = f.principal.expires;
    let renewed_at = old_expiry - 60_000;
    let (renewed, token) = f.proxy.journal.connect(&f.reconnect, renewed_at).unwrap();
    assert_eq!(token, f.reconnect);
    assert!(renewed.expires > old_expiry);
    assert!(f.proxy.journal.principal(&f.principal, renewed_at).is_err());
    f.proxy.journal.principal(&renewed, old_expiry + 1).unwrap();
    f.cleanup();
}

#[test]
fn replacement_that_dies_before_hello_can_be_replaced_again() {
    let f = Fixture::new(FakeBackend::default());
    let first = f
        .proxy
        .journal
        .replace_process(
            ProcessReplacement {
                runner_id: &f.principal.runner_id,
                resource_id: "resource-example",
                previous_instance: "instance-example",
                replacement_instance: "instance-pending",
                endpoint: "ws://runner.example.test/v1/runners/connect",
            },
            now(),
        )
        .unwrap();
    let second = f
        .proxy
        .journal
        .replace_process(
            ProcessReplacement {
                runner_id: &f.principal.runner_id,
                resource_id: "resource-example",
                previous_instance: "instance-pending",
                replacement_instance: "instance-next",
                endpoint: "ws://runner.example.test/v1/runners/connect",
            },
            now(),
        )
        .unwrap();
    assert!(
        f.proxy
            .journal
            .connect(&first.enrollment_token, now())
            .is_err()
    );
    let (principal, _) = f
        .proxy
        .journal
        .connect(&second.enrollment_token, now())
        .unwrap();
    let mut hello = hello();
    hello.instance_id = "instance-next".into();
    f.proxy.journal.hello(&principal, &hello).unwrap();
    assert_eq!(
        f.proxy
            .journal
            .assignments(&principal.runner_id, now())
            .unwrap()[0]
            .lease
            .epoch,
        3
    );
    f.cleanup();
}

#[tokio::test]
async fn lost_execute_response_replays_instruction_without_creating_an_execution() {
    let f = Fixture::new(FakeBackend::default());
    let first = f.call(f.tool()).await;
    assert!(matches!(first, Response::Execute(_)));
    assert_eq!(f.call(f.tool()).await, first);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[test]
fn host_controls_survive_restart_and_do_not_cross_lease_fences() {
    let mut f = Fixture::new(FakeBackend::default());
    f.proxy
        .journal
        .control(&f.assignment.lease, Control::Stop)
        .unwrap();
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(
        f.proxy.journal.controls(&f.principal.runner_id).unwrap(),
        vec![(f.assignment.lease.clone(), Control::Stop)]
    );
    f.proxy.journal.fence(&f.assignment.lease, now()).unwrap();
    assert!(
        f.proxy
            .journal
            .controls(&f.principal.runner_id)
            .unwrap()
            .is_empty()
    );
    assert!(
        f.proxy
            .journal
            .control(&f.assignment.lease, Control::Continue)
            .is_err()
    );
    f.cleanup();
}

#[test]
fn stopped_assignment_heartbeats_cannot_extend_its_lease() {
    let mut f = Fixture::new(FakeBackend::default());
    let first_expiry = f.assignment.lease_expires_at_ms;
    let heartbeat_at = first_expiry - 1_000;
    let Response::LeaseRenewed { expires_at_ms, .. } = f
        .proxy
        .journal
        .heartbeat(
            &f.principal.runner_id,
            &f.context("heartbeat-before-stop"),
            heartbeat_at,
        )
        .unwrap()
    else {
        panic!("expected lease renewal");
    };
    assert_eq!(expires_at_ms, heartbeat_at + LEASE_MS);
    f.proxy
        .journal
        .control(&f.assignment.lease, Control::Stop)
        .unwrap();
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    let Response::LeaseRenewed {
        expires_at_ms: stopped_expiry,
        ..
    } = f
        .proxy
        .journal
        .heartbeat(
            &f.principal.runner_id,
            &f.context("heartbeat-after-stop"),
            heartbeat_at + 1_000,
        )
        .unwrap()
    else {
        panic!("expected stopped lease response");
    };
    assert_eq!(stopped_expiry, expires_at_ms);
    assert!(
        f.proxy
            .journal
            .db
            .with_connection(|db| {
                Journal::unfinished_on(db, &f.assignment.lease.assignment_id, stopped_expiry + 1)
            })
            .unwrap()
            .unwrap()
    );
    f.cleanup();
}

#[test]
fn replacing_runner_settles_stopped_assignment_without_restarting_it() {
    let f = Fixture::new(FakeBackend::default());
    f.proxy
        .journal
        .control(&f.assignment.lease, Control::Stop)
        .unwrap();
    f.proxy
        .journal
        .replace_process(
            ProcessReplacement {
                runner_id: &f.principal.runner_id,
                resource_id: "resource-example",
                previous_instance: "instance-example",
                replacement_instance: "instance-next",
                endpoint: "ws://runner.example.test/v1/runners/connect",
            },
            now(),
        )
        .unwrap();
    let observation = f
        .proxy
        .journal
        .observation(&f.assignment.lease.assignment_id, now())
        .unwrap()
        .unwrap();
    assert!(observation.completed);
    assert!(matches!(
        observation.assignment.checkpoint.state.phase,
        Phase::Done {
            ending: beale_contracts::agent_state::Ending::Interrupted,
            ..
        }
    ));
    assert!(
        f.proxy
            .journal
            .assignments(&f.principal.runner_id, now())
            .unwrap()
            .is_empty()
    );
    f.cleanup();
}

#[tokio::test]
async fn checkpoint_intent_interrupted_before_commit_can_be_reconciled() {
    let mut f = Fixture::new(FakeBackend::default());
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.finish(
        beale_contracts::agent_state::Ending::Stopped,
        "Example stopped".into(),
    );
    let request = Request::Checkpoint(Operation {
        context: f.context("checkpoint-interrupted"),
        payload: SaveCheckpoint {
            expected_revision: 0,
            checkpoint,
            incorporated_operations: vec![],
        },
    });
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, context(&request).unwrap(), &request, now())
            .unwrap(),
        Begin::New(..)
    ));
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(
        f.call(request.clone()).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    assert_eq!(
        f.call(request).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    f.cleanup();
}
#[path = "resources_tests.rs"]
mod resource_tests;

#[cfg(feature = "swarm")]
#[tokio::test]
async fn interrupted_swarm_proxy_intent_resumes_then_replays_its_receipt() {
    for name in beale_swarm::FEATURE.tool_names {
        if *name == beale_contracts::swarm::sleep::TOOL {
            continue;
        }
        let mut f = Fixture::new(FakeBackend {
            host_reply: true,
            ..Default::default()
        });
        let mut request = f.tool();
        if let Request::CallTool(op) = &mut request {
            op.payload.call.name = (*name).into();
            // The fake backend exercises journal recovery; typed tool arguments
            // are covered at the Swarm service boundary.
            op.payload.call.arguments = "{}".into();
        }
        assert!(matches!(
            f.proxy
                .journal
                .begin(&f.principal, context(&request).unwrap(), &request, now())
                .unwrap(),
            Begin::New(..)
        ));
        f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
        let response = f.call(request.clone()).await;
        assert!(matches!(response, Response::ToolResult(_)));
        assert_eq!(f.call(request).await, response);
        assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
        f.cleanup();
    }
}
#[cfg(feature = "swarm")]
#[tokio::test]
async fn interrupted_sleep_never_redispatches_commands() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let mut request = f.tool();
    if let Request::CallTool(operation) = &mut request {
        operation.payload.call.name = beale_contracts::swarm::sleep::TOOL.into();
        operation.payload.call.arguments = serde_json::json!({"reason":"Example wait","duration_seconds":1,"pending_commands":[{"command":"echo example"}]}).to_string();
    }
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, context(&request).unwrap(), &request, now())
            .unwrap(),
        Begin::New(..)
    ));
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert!(matches!(
        f.call(request).await,
        Response::Error {
            code: ErrorCode::Indeterminate,
            ..
        }
    ));
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 0);
    f.cleanup();
}
#[cfg(feature = "swarm")]
#[tokio::test]
async fn host_owned_waits_observe_stop_for_a_guest_assignment() {
    let f = Fixture::new(FakeBackend::default());
    assert_ne!(f.assignment.runner_id, HOST_RUNNER);
    let mut monitor =
        super::local::monitor_operation_stop(f.proxy.journal.db.clone(), &f.assignment);
    f.proxy
        .journal
        .control(&f.assignment.lease, Control::Stop)
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        monitor.receiver.wait_for(|stop| *stop),
    )
    .await
    .unwrap()
    .unwrap();
    monitor.close().await;
    f.cleanup();
}
use beale_contracts::{
    agent_state::{LoopState, PendingCall, Phase},
    inference::{InferenceCall, MessageFormat},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

#[derive(Default)]
struct FakeBackend {
    inspection_broker: Arc<InspectionBroker>,
    compact: bool,
    safeguard: bool,
    policy_revision: AtomicUsize,
    execution_blocked: AtomicUsize,
    inference: AtomicUsize,
    tools: AtomicUsize,
    release: tokio::sync::Notify,
    hold: bool,
    fail: bool,
    retryable: bool,
    host_reply: bool,
}
impl Backend for FakeBackend {
    fn review_inspections(&self) -> Option<Arc<InspectionBroker>> {
        Some(self.inspection_broker.clone())
    }
    fn execution_ready(&self, _: &Assignment) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.execution_blocked.load(Ordering::SeqCst) == 0,
            "Synthetic coordination pause"
        );
        Ok(())
    }
    fn execution_scope(&self, _: &Assignment) -> anyhow::Result<String> {
        Ok(format!(
            "synthetic-policy-{}",
            self.policy_revision.load(Ordering::SeqCst)
        ))
    }

    fn infer<'a>(
        &'a self,
        _: &'a Assignment,
        _: &'a Profile,
        _: &'a Infer,
    ) -> BoxFuture<'a, anyhow::Result<Response>> {
        Box::pin(async move {
            self.inference.fetch_add(1, Ordering::SeqCst);
            if self.hold {
                self.release.notified().await;
            }
            if self.fail {
                anyhow::bail!("synthetic interrupted provider operation");
            }
            if self.safeguard {
                return Ok(Response::Inference(InferenceResult::Safeguard));
            }
            if self.compact {
                return Ok(Response::Inference(InferenceResult::Compacted {
                    input: vec![json!({"type":"compaction","encrypted_content":"opaque-example"})],
                    usage: None,
                }));
            }
            if self.retryable {
                return Ok(Response::Inference(InferenceResult::Failed {
                    retryable: true,
                    message: "Example retryable response".into(),
                }));
            }
            Ok(Response::Inference(InferenceResult::Completed {
                continue_after_answer: None,
                text: "Example answer".into(),
                calls: Vec::new(),
                continuation: Vec::new(),
                reasoning_summaries: Vec::new(),
                usage: Some(beale_contracts::inference::InferenceUsage {
                    input_tokens: 3,
                    output_tokens: 2,
                    cache_read_tokens: None,
                }),
            }))
        })
    }
    fn tool<'a>(
        &'a self,
        _: &'a Assignment,
        _: &'a Profile,
        call: &'a PendingCall,
    ) -> BoxFuture<'a, anyhow::Result<Action>> {
        Box::pin(async move {
            self.tools.fetch_add(1, Ordering::SeqCst);
            if self.host_reply {
                return Ok(Action::Reply(Response::ToolResult(ToolResult {
                    model_output: "Example host result".into(),
                    is_error: false,
                    review_unavailable: false,
                    committed_operations: vec![],
                })));
            }
            Ok(Action::Execute(GuestTask::Tool {
                call: call.call.clone(),
            }))
        })
    }
    fn output(&self, report: &ExecutionReport) -> Response {
        let (output, is_error) = match &report.outcome {
            ExecutionOutcome::Completed {
                output, is_error, ..
            } => (output.clone(), *is_error),
            ExecutionOutcome::Interrupted { output } => (output.clone(), true),
            ExecutionOutcome::Indeterminate
            | ExecutionOutcome::Process { .. }
            | ExecutionOutcome::VerificationBatch { .. } => {
                return error_response(ErrorCode::Indeterminate);
            }
        };
        Response::ToolResult(ToolResult {
            model_output: output,
            is_error,
            review_unavailable: false,
            committed_operations: vec![],
        })
    }
}
struct Fixture {
    root: std::path::PathBuf,
    proxy: Proxy,
    backend: Arc<FakeBackend>,
    principal: Principal,
    reconnect: String,
    assignment: Assignment,
}
impl Fixture {
    fn new(backend: FakeBackend) -> Self {
        let root = std::env::temp_dir().join(format!("beale-runner-example-{}", Uuid::new_v4()));
        let backend = Arc::new(backend);
        let proxy = Proxy::new(HostDatabase::open(&root).unwrap(), backend.clone()).unwrap();
        let (runner, bootstrap) = proxy
            .journal
            .enroll(
                "resource-example",
                "ws://runner.example.test/v1/runners/connect",
                now(),
            )
            .unwrap();
        let (principal, reconnect) = proxy
            .journal
            .connect(&bootstrap.enrollment_token, now())
            .unwrap();
        proxy.journal.hello(&principal, &hello()).unwrap();
        let assignment = assignment(runner);
        proxy.journal.assign(&assignment, &profile()).unwrap();
        Self {
            root,
            proxy,
            backend,
            principal,
            reconnect,
            assignment,
        }
    }
    fn context(&self, id: &str) -> OperationContext {
        OperationContext {
            lease: self.assignment.lease.clone(),
            config_revision: 1,
            operation_id: id.into(),
        }
    }
    fn infer(&self) -> Request {
        Request::Infer(Operation {
            context: self.context("infer-example"),
            payload: Infer {
                context_usage: None,
                input: vec![json!({"role":"user","content":"Example task"})],
                attempt: 0,
            },
        })
    }
    fn tool(&self) -> Request {
        Request::CallTool(Operation {
            context: self.context("tool-example"),
            payload: PendingCall {
                call: InferenceCall {
                    id: "call-example".into(),
                    name: "bash".into(),
                    arguments: "{\"command\":\"echo example\"}".into(),
                },
                review_id: "review-example".into(),
                publish_id: "tool-example".into(),
            },
        })
    }
    async fn call(&self, request: Request) -> Response {
        self.proxy
            .handle(&self.principal, frame(request))
            .await
            .body
    }
    fn cleanup(self) {
        let root = self.root.clone();
        drop(self);
        std::fs::remove_dir_all(root).unwrap();
    }
}
fn hello() -> Hello {
    Hello {
        instance_id: "instance-example".into(),
        os: GuestOs::Linux,
        architecture: Architecture::X86_64,
        environment: Environment::Container,
        capabilities: vec![LOOP_CAPABILITY.into(), TOOLS_CAPABILITY.into()],
    }
}
fn profile() -> Profile {
    Profile {
        id: "profile-example".into(),
        provider: 1,
        method: 1,
        model: "model-example".into(),
        reasoning_effort: 0,
        custom_provider_id: String::new(),
    }
}
pub(super) fn assignment(runner_id: String) -> Assignment {
    Assignment {
        lease: Lease {
            assignment_id: Uuid::new_v4().to_string(),
            epoch: 1,
        },
        runner_id,
        lease_expires_at_ms: now() + LEASE_MS,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        agent_id: "agent-example".into(),
        parent_agent_id: None,
        role: "main".into(),
        turn_number: 1,
        purpose: Purpose::Validation,
        config_revision: 1,
        inference_profile_id: "profile-example".into(),
        instructions: "Synthetic assignment".into(),
        tools: vec![ToolBinding {
            name: "bash".into(),
            owner: ToolOwner::Base,
            definition: json!({"name":"bash","type":"function","parameters":{"type":"object"}}),
            location: ToolLocation::Guest,
            review: Review::Required,
        }],
        features: vec![],
        plugins: vec![],
        workspace_revision: "snapshot-example".into(),
        files: vec![],
        required_capabilities: vec![LOOP_CAPABILITY.into(), TOOLS_CAPABILITY.into()],
        checkpoint: Checkpoint {
            schema_version: 1,
            revision: 0,
            state: LoopState::new(MessageFormat::Responses, vec![]),
        },
    }
}
fn frame(body: Request) -> Frame<Request> {
    Frame {
        version: VERSION,
        message_id: Uuid::new_v4().to_string(),
        body,
    }
}
fn error(response: &Response, expected: ErrorCode) {
    assert!(
        matches!(response,Response::Error {code,..} if *code == expected),
        "{response:?}"
    );
}

#[test]
fn stale_lease_fault_is_identified_without_matching_unrelated_errors() {
    assert!(is_stale_lease(&fault(ErrorCode::StaleLease)));
    assert!(is_stale_lease(
        &fault(ErrorCode::StaleLease).context("host recovery fence")
    ));
    assert!(!is_stale_lease(&fault(ErrorCode::ConfigChanged)));
    assert!(!is_stale_lease(&anyhow::anyhow!(
        "runner operation: StaleLease"
    )));
}

#[test]
fn guest_assignment_accepts_bounded_human_readable_swarm_role() {
    let mut child = assignment("guest-example".into());
    child.parent_agent_id = Some("parent-example".into());
    child.role = "Example review helper".into();
    assert!(child.validate(&hello()).is_ok());
    child.role = " ".into();
    assert!(child.validate(&hello()).is_err());
    child.role = "x".repeat(81);
    assert!(child.validate(&hello()).is_err());
}

#[tokio::test]
async fn reconnect_replays_inference_without_billing_or_dispatching_twice() {
    let mut f = Fixture::new(FakeBackend::default());
    let reply = f.call(f.infer()).await;
    assert!(matches!(
        reply,
        Response::Inference(InferenceResult::Completed { .. })
    ));
    let old = f.principal.clone();
    f.principal = f.proxy.journal.connect(&f.reconnect, now()).unwrap().0;
    f.proxy.journal.hello(&f.principal, &hello()).unwrap();
    error(
        &f.proxy.handle(&old, frame(f.infer())).await.body,
        ErrorCode::StaleLease,
    );
    assert_eq!(f.call(f.infer()).await, reply);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    let mut different = f.infer();
    if let Request::Infer(op) = &mut different {
        op.payload
            .input
            .push(json!({"role":"user","content":"Different task"}));
    }
    error(&f.call(different).await, ErrorCode::OperationConflict);
    let resume = f
        .call(Request::Resume(Operation {
            context: f.context("resume-example"),
            payload: Resume {
                checkpoint_revision: 0,
                outstanding_operations: vec!["infer-example".into()],
            },
        }))
        .await;
    assert!(
        matches!(resume,Response::Resumed {operations,..} if operations[0].status == OperationStatus::Committed)
    );
    f.cleanup();
}

#[tokio::test]
async fn restart_marks_dispatched_execution_uncertain_until_matching_report() {
    let mut f = Fixture::new(FakeBackend::default());
    let Response::Execute(execute) = f.call(f.tool()).await else {
        panic!("expected guest dispatch");
    };
    // Reopening a host service simulates a crash after dispatch, before acknowledgement.
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    f.principal = f.proxy.journal.connect(&f.reconnect, now()).unwrap().0;
    let resume = f
        .call(Request::Resume(Operation {
            context: f.context("resume-example"),
            payload: Resume {
                checkpoint_revision: 0,
                outstanding_operations: vec!["tool-example".into()],
            },
        }))
        .await;
    assert!(
        matches!(resume,Response::Resumed {operations,..} if operations[0].status == OperationStatus::Indeterminate)
    );
    error(&f.call(f.tool()).await, ErrorCode::Indeterminate);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    let report = Request::ExecutionReport(Operation {
        context: f.context("report-example"),
        payload: ExecutionReport {
            execution_id: execute.payload.execution_id,
            outcome: ExecutionOutcome::Completed {
                output: "Example command result".into(),
                is_error: false,
                exit_code: Some(0),
            },
        },
    });
    let reply = f.call(report.clone()).await;
    assert!(
        matches!(&reply,Response::ToolResult(result) if result.model_output.ends_with("Example command result") && result.model_output.contains("\"reference\":\"tool-example\""))
    );
    assert_eq!(f.call(report.clone()).await, reply);
    assert_eq!(f.call(f.tool()).await, reply);
    let source = f
        .proxy
        .journal
        .db
        .with_connection(|db| {
            assert!(
                beale_storage::tool_evidence::lookup(db, "workspace-other", "tool-example")?
                    .is_none()
            );
            Ok(
                beale_storage::tool_evidence::lookup(db, "workspace-example", "tool-example")?
                    .unwrap(),
            )
        })
        .unwrap();
    assert_eq!(
        source.output_sha256,
        beale_storage::tool_evidence::digest("Example command result")
    );
    assert_eq!(source.session_id, f.assignment.session_id);
    assert_eq!(source.assignment_id, f.assignment.lease.assignment_id);
    assert_eq!(source.agent_role, f.assignment.role);
    #[cfg(feature = "findings")]
    {
        use beale_findings::{EvidenceBinding, FindingStore};
        beale_findings::migrate(&f.proxy.journal.db).unwrap();
        let binding = EvidenceBinding {
            not_before_ms: source.started_at_ms,
            agent_role: Some(&source.agent_role),
        };
        let ids = vec![source.id.clone()];
        let evidence = f
            .proxy
            .journal
            .db
            .finding_validate_tool_evidence(&source.workspace_id, &ids, &binding)
            .unwrap();
        assert_eq!(evidence[0].sha256, source.output_sha256);
        assert!(
            f.proxy
                .journal
                .db
                .finding_validate_tool_evidence("workspace-other", &ids, &binding)
                .is_err()
        );
        assert!(
            f.proxy
                .journal
                .db
                .finding_validate_tool_evidence(
                    &source.workspace_id,
                    &ids,
                    &EvidenceBinding {
                        not_before_ms: source.started_at_ms + 1,
                        agent_role: None
                    }
                )
                .is_err()
        );
        assert!(
            f.proxy
                .journal
                .db
                .finding_validate_tool_evidence(
                    &source.workspace_id,
                    &ids,
                    &EvidenceBinding {
                        not_before_ms: 0,
                        agent_role: Some("other-role")
                    }
                )
                .is_err()
        );
    }
    let mut changed = report;
    if let Request::ExecutionReport(op) = &mut changed {
        op.context.operation_id = "conflicting-report".into();
        op.payload.outcome = ExecutionOutcome::Interrupted {
            output: "Different outcome".into(),
        };
    }
    error(&f.call(changed).await, ErrorCode::OperationConflict);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[tokio::test]
async fn interrupted_guest_result_is_durable_and_uncertain_host_calls_do_not_retry() {
    let f = Fixture::new(FakeBackend {
        fail: true,
        ..Default::default()
    });
    error(&f.call(f.infer()).await, ErrorCode::Unavailable);
    error(&f.call(f.infer()).await, ErrorCode::Indeterminate);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    let Response::Execute(execute) = f.call(f.tool()).await else {
        panic!("expected guest dispatch");
    };
    let response = f
        .call(Request::ExecutionReport(Operation {
            context: f.context("report-example"),
            payload: ExecutionReport {
                execution_id: execute.payload.execution_id,
                outcome: ExecutionOutcome::Interrupted {
                    output: "Stopped after partial output".into(),
                },
            },
        }))
        .await;
    assert!(matches!(
        response,
        Response::ToolResult(ToolResult { is_error: true, .. })
    ));
    assert_eq!(f.call(f.tool()).await, response);
    f.cleanup();
}

#[tokio::test]
async fn checkpoint_cas_receipts_and_completion_survive_lost_acknowledgements() {
    let f = Fixture::new(FakeBackend::default());
    let inferred = f.call(f.infer()).await;
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.phase = Phase::Done {
        operation_id: "finish-example".into(),
        answer: "Example answer".into(),
        ending: beale_contracts::agent_state::Ending::Answer,
    };
    let request = Request::Checkpoint(Operation {
        context: f.context("checkpoint-example"),
        payload: SaveCheckpoint {
            expected_revision: 0,
            checkpoint: checkpoint.clone(),
            incorporated_operations: vec!["infer-example".into()],
        },
    });
    assert_eq!(
        f.call(request.clone()).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    assert_eq!(
        f.call(request).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    // The checkpoint supersedes the request bodies it incorporated. Replay
    // and conflict detection continue from the retained fingerprint.
    let retained: i64 = f
        .proxy
        .journal
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT coalesce(sum(length(request)),0) FROM runner_operations WHERE kind IN ('infer','checkpoint')",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(retained, 0);
    assert_eq!(f.call(f.infer()).await, inferred);
    let mut changed = f.infer();
    if let Request::Infer(op) = &mut changed {
        op.payload.input = vec![json!({"role":"user","content":"Changed task"})];
    }
    error(&f.call(changed).await, ErrorCode::OperationConflict);
    let conflict = Request::Checkpoint(Operation {
        context: f.context("checkpoint-conflict"),
        payload: SaveCheckpoint {
            expected_revision: 0,
            checkpoint,
            incorporated_operations: vec!["infer-example".into()],
        },
    });
    error(&f.call(conflict).await, ErrorCode::RevisionConflict);
    let finish = Request::Complete(Operation {
        context: f.context("complete-example"),
        payload: 1,
    });
    assert_eq!(f.call(finish.clone()).await, Response::Accepted);
    assert_eq!(f.call(finish).await, Response::Accepted);
    let resume = f
        .proxy
        .journal
        .resume(
            &f.principal.runner_id,
            &f.context("resume-completed"),
            &Resume {
                checkpoint_revision: 1,
                outstanding_operations: vec!["complete-example".into()],
            },
            f.assignment.lease_expires_at_ms + 1,
        )
        .unwrap();
    assert!(
        matches!(resume,Response::Resumed{completion:CompletionStatus::RunnerCompleted{checkpoint_revision:1},operations,..} if operations[0].status==OperationStatus::Committed)
    );

    assert!(
        f.proxy
            .journal
            .assignments(&f.principal.runner_id, now())
            .unwrap()
            .is_empty()
    );
    f.cleanup();
}

#[tokio::test]
async fn coordinator_continuation_receipt_cannot_justify_answer_completion() {
    let f = Fixture::new(FakeBackend::default());
    let mut reply = f.call(f.infer()).await;
    if let Response::Inference(InferenceResult::Completed {
        continue_after_answer,
        ..
    }) = &mut reply
    {
        *continue_after_answer = Some("Continue the synthetic objective.".into());
    }
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_operations SET response=?1 WHERE id='infer-example'",
                [serde_json::to_string(&reply)?],
            )?;
            Ok(())
        })
        .unwrap();
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.finish(
        beale_contracts::agent_state::Ending::Answer,
        "Example answer".into(),
    );
    error(
        &f.call(Request::Checkpoint(Operation {
            context: f.context("checkpoint-example"),
            payload: SaveCheckpoint {
                expected_revision: 0,
                checkpoint,
                incorporated_operations: vec!["infer-example".into()],
            },
        }))
        .await,
        ErrorCode::OperationConflict,
    );
    f.cleanup();
}

#[tokio::test]
async fn tokens_are_single_use_scoped_hashed_and_expiring() {
    let f = Fixture::new(FakeBackend::default());
    let (_, bootstrap) = f
        .proxy
        .journal
        .enroll(
            "resource-other",
            "ws://runner.example.test/v1/runners/connect",
            now(),
        )
        .unwrap();
    assert!(
        f.proxy
            .journal
            .connect(&bootstrap.enrollment_token, bootstrap.expires_at_ms)
            .is_err()
    );
    let (other, _) = f
        .proxy
        .journal
        .connect(&bootstrap.enrollment_token, now())
        .unwrap();
    assert!(
        f.proxy
            .journal
            .connect(&bootstrap.enrollment_token, now())
            .is_err()
    );
    error(
        &f.proxy.handle(&other, frame(f.infer())).await.body,
        ErrorCode::StaleLease,
    );
    let tokens = f
        .proxy
        .journal
        .db
        .with_connection(|db| {
            Ok(db
                .prepare("SELECT digest FROM runner_tokens")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    assert!(!tokens.contains(&f.reconnect));
    assert!(!tokens.contains(&bootstrap.enrollment_token));
    assert!(
        f.proxy
            .journal
            .principal(&f.principal, f.principal.expires)
            .is_err()
    );
    f.cleanup();
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
async fn connect(endpoint: &str, token: &str) -> (Socket, String) {
    let mut request = endpoint.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    request
        .headers_mut()
        .insert("sec-websocket-protocol", SUBPROTOCOL.parse().unwrap());
    let (socket, response) = connect_async(request).await.unwrap();
    (
        socket,
        response.headers()[RECONNECT_TOKEN_HEADER]
            .to_str()
            .unwrap()
            .to_owned(),
    )
}
async fn send(socket: &mut Socket, request: Request) -> String {
    let frame = frame(request);
    let id = frame.message_id.clone();
    socket
        .send(Message::Text(serde_json::to_string(&frame).unwrap().into()))
        .await
        .unwrap();
    id
}
async fn receive(socket: &mut Socket, id: &str) -> Response {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let message = socket.next().await.unwrap().unwrap();
            if let Message::Text(text) = message {
                let frame: Frame<Response> = decode(text.as_bytes()).unwrap();
                if frame.message_id == id {
                    return frame.body;
                }
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn websocket_disconnect_keeps_host_inference_alive_and_reconnects_to_receipt() {
    let f = Fixture::new(FakeBackend {
        hold: true,
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
    let app = f.proxy.router();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let (mut socket, reconnect) = connect(&endpoint, &f.reconnect).await;
    let id = send(&mut socket, Request::Hello(hello())).await;
    assert!(matches!(
        receive(&mut socket, &id).await,
        Response::Welcome { .. }
    ));
    send(&mut socket, f.infer()).await;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while f.backend.inference.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    socket.close(None).await.unwrap();
    drop(socket);
    let (mut socket, _) = connect(&endpoint, &reconnect).await;
    let id = send(&mut socket, Request::Hello(hello())).await;
    receive(&mut socket, &id).await;
    let id = send(&mut socket, f.infer()).await;
    error(&receive(&mut socket, &id).await, ErrorCode::Indeterminate);
    f.backend.release.notify_one();
    let committed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let id = send(&mut socket, f.infer()).await;
            let result = receive(&mut socket, &id).await;
            if matches!(result, Response::Inference(_)) {
                break result;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        committed,
        Response::Inference(InferenceResult::Completed { .. })
    ));
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    socket.close(None).await.unwrap();
    drop(socket);
    server.abort();
    let _ = server.await;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while Arc::strong_count(&f.backend) > 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    f.cleanup();
}

#[tokio::test]
async fn busy_runner_requests_wait_for_a_slot_without_closing_the_socket() {
    let f = Fixture::new(FakeBackend {
        hold: true,
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}{CONNECT_PATH}", listener.local_addr().unwrap());
    let app = f.proxy.router();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let (mut socket, _) = connect(&endpoint, &f.reconnect).await;
    let id = send(&mut socket, Request::Hello(hello())).await;
    receive(&mut socket, &id).await;
    let total = RUNNER_EFFECTS + 4;
    let mut pending = Vec::new();
    for index in 0..total {
        let mut request = f.infer();
        if let Request::Infer(op) = &mut request {
            op.context.operation_id = format!("infer-example-{index}");
        }
        pending.push(send(&mut socket, request).await);
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while f.backend.inference.load(Ordering::SeqCst) < RUNNER_EFFECTS {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    // Brief journal work is answered while every effect slot is occupied.
    let id = send(
        &mut socket,
        Request::Heartbeat(Operation {
            context: f.context("heartbeat-example"),
            payload: (),
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket, &id).await,
        Response::LeaseRenewed { .. }
    ));
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), RUNNER_EFFECTS);
    let backend = f.backend.clone();
    let release = tokio::spawn(async move {
        loop {
            backend.release.notify_waiters();
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    });
    for id in pending {
        assert!(matches!(
            receive(&mut socket, &id).await,
            Response::Inference(InferenceResult::Completed { .. })
        ));
    }
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), total);
    release.abort();
    let _ = release.await;
    socket.close(None).await.unwrap();
    drop(socket);
    server.abort();
    let _ = server.await;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while Arc::strong_count(&f.backend) > 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    f.cleanup();
}

#[tokio::test]
async fn epoch_fence_preserves_receipts_and_rejects_late_commits() {
    let mut f = Fixture::new(FakeBackend::default());
    let committed = f.call(f.infer()).await;
    let old_request = f.infer();
    let old_tool = f.tool();
    f.proxy
        .journal
        .begin(&f.principal, context(&old_tool).unwrap(), &old_tool, now())
        .unwrap();
    f.assignment = f.proxy.journal.fence(&f.assignment.lease, now()).unwrap();
    error(&f.call(old_request).await, ErrorCode::StaleLease);
    assert_eq!(f.call(f.infer()).await, committed);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    assert!(
        f.proxy
            .journal
            .commit(
                &f.principal.runner_id,
                context(&old_tool).unwrap(),
                0,
                &Response::Accepted,
                now()
            )
            .is_err()
    );
    error(&f.call(f.tool()).await, ErrorCode::Indeterminate);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 0);
    f.cleanup();
}

#[tokio::test]
async fn explicit_provider_retry_requires_same_payload_and_next_attempt() {
    let f = Fixture::new(FakeBackend {
        retryable: true,
        ..Default::default()
    });
    let result = f.call(f.infer()).await;
    assert_eq!(f.call(f.infer()).await, result);
    let mut retry = f.infer();
    if let Request::Infer(op) = &mut retry {
        op.payload.attempt = 1;
    }
    let mut changed = retry.clone();
    if let Request::Infer(op) = &mut changed {
        op.payload.input = vec![json!({"role":"user","content":"Changed input"})];
    }
    error(&f.call(changed).await, ErrorCode::OperationConflict);
    let mut skipped = retry.clone();
    if let Request::Infer(op) = &mut skipped {
        op.payload.attempt = 2;
    }
    error(&f.call(skipped).await, ErrorCode::OperationConflict);
    assert_eq!(f.call(retry.clone()).await, result);
    assert_eq!(f.call(retry).await, result);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 2);
    f.cleanup();
}

#[tokio::test]
async fn host_tool_receipt_is_identical_before_and_after_restart() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let result = f.call(f.tool()).await;
    assert!(
        matches!(&result,Response::ToolResult(r) if r.committed_operations == ["tool-example"])
    );
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(f.call(f.tool()).await, result);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[tokio::test]
async fn unknown_execution_can_be_reconciled_but_known_outcome_is_immutable() {
    let f = Fixture::new(FakeBackend::default());
    let Response::Execute(execution) = f.call(f.tool()).await else {
        panic!("expected execution");
    };
    let report = |id: &str, outcome| {
        Request::ExecutionReport(Operation {
            context: f.context(id),
            payload: ExecutionReport {
                execution_id: execution.payload.execution_id.clone(),
                outcome,
            },
        })
    };
    error(
        &f.call(report("report-unknown", ExecutionOutcome::Indeterminate))
            .await,
        ErrorCode::Indeterminate,
    );
    error(&f.call(f.tool()).await, ErrorCode::Indeterminate);
    let outcome = ExecutionOutcome::Interrupted {
        output: "Example partial result".into(),
    };
    let result = f.call(report("report-known", outcome.clone())).await;
    assert!(matches!(&result,Response::ToolResult(r) if r.is_error));
    assert_eq!(f.call(report("report-duplicate", outcome)).await, result);
    assert_eq!(f.call(f.tool()).await, result);
    error(
        &f.call(report(
            "report-conflicting",
            ExecutionOutcome::Completed {
                output: "Changed result".into(),
                is_error: false,
                exit_code: Some(0),
            },
        ))
        .await,
        ErrorCode::OperationConflict,
    );
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[tokio::test]
async fn checkpoint_rejects_fabricated_results_and_unresolved_effects() {
    let f = Fixture::new(FakeBackend::default());
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.finish(
        beale_contracts::agent_state::Ending::Answer,
        "Fabricated answer".into(),
    );
    let save = |id: &str, checkpoint: Checkpoint, receipts: Vec<String>| {
        Request::Checkpoint(Operation {
            context: f.context(id),
            payload: SaveCheckpoint {
                expected_revision: 0,
                checkpoint,
                incorporated_operations: receipts,
            },
        })
    };
    error(
        &f.call(save(
            "missing-receipt",
            checkpoint.clone(),
            vec!["missing-operation".into()],
        ))
        .await,
        ErrorCode::OperationConflict,
    );
    f.call(f.infer()).await;
    error(
        &f.call(save(
            "fake-answer",
            checkpoint.clone(),
            vec!["infer-example".into()],
        ))
        .await,
        ErrorCode::OperationConflict,
    );
    checkpoint.state.finish(
        beale_contracts::agent_state::Ending::Answer,
        "Example answer".into(),
    );
    checkpoint.state.completed.insert(
        "invented-call".into(),
        beale_contracts::agent_state::CompletedCall {
            name: "bash".into(),
            arguments: "{}".into(),
            output: "Invented output".into(),
        },
    );
    error(
        &f.call(save(
            "fake-tool",
            checkpoint.clone(),
            vec!["infer-example".into()],
        ))
        .await,
        ErrorCode::OperationConflict,
    );
    checkpoint.state.completed.clear();
    f.call(f.tool()).await;
    error(
        &f.call(save("unresolved", checkpoint, vec!["infer-example".into()]))
            .await,
        ErrorCode::Indeterminate,
    );
    f.cleanup();
}

#[tokio::test]
async fn checkpoint_requires_safeguard_receipt_and_never_resets_reassessment() {
    let f = Fixture::new(FakeBackend {
        safeguard: true,
        ..Default::default()
    });
    let save = |id: &str, revision: u64, recoveries, receipts| {
        let mut checkpoint = f.assignment.checkpoint.clone();
        checkpoint.revision = revision + 1;
        checkpoint.state.safeguard_recoveries = recoveries;
        Request::Checkpoint(Operation {
            context: f.context(id),
            payload: SaveCheckpoint {
                expected_revision: revision,
                checkpoint,
                incorporated_operations: receipts,
            },
        })
    };
    error(
        &f.call(save("missing-safeguard", 0, 1, vec![])).await,
        ErrorCode::OperationConflict,
    );
    assert_eq!(
        f.call(f.infer()).await,
        Response::Inference(InferenceResult::Safeguard)
    );
    let checkpoint = save("save-safeguard", 0, 1, vec!["infer-example".into()]);
    assert_eq!(
        f.call(checkpoint.clone()).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    assert_eq!(
        f.call(checkpoint).await,
        Response::CheckpointCommitted { revision: 1 }
    );
    error(
        &f.call(save("reset-safeguard", 1, 0, vec![])).await,
        ErrorCode::OperationConflict,
    );
    error(
        &f.call(save("extra-reassessment", 1, 2, vec![])).await,
        ErrorCode::OperationConflict,
    );
    f.cleanup();
}

#[tokio::test]
async fn progress_is_atomic_replayable_and_execution_scoped() {
    let f = Fixture::new(FakeBackend::default());
    let request = Request::Progress(Operation {
        context: f.context("progress-example"),
        payload: ProgressUpdate {
            sequence: 1,
            event: Progress::Commentary {
                text: "Example progress".into(),
            },
        },
    });
    assert_eq!(f.call(request.clone()).await, Response::Accepted);
    assert_eq!(f.call(request).await, Response::Accepted);
    let bad = Request::Progress(Operation {
        context: f.context("progress-unowned"),
        payload: ProgressUpdate {
            sequence: 2,
            event: Progress::ExecutionOutput {
                execution_id: "unknown-execution".into(),
                text: "Example output".into(),
            },
        },
    });
    error(&f.call(bad).await, ErrorCode::OperationConflict);
    let count: i64 = f
        .proxy
        .journal
        .db
        .with_connection(|db| {
            Ok(db.query_row("SELECT count(*) FROM runner_progress", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(count, 1);
    f.cleanup();
}

#[tokio::test]
async fn unavailable_review_blocks_host_and_guest_writes_but_only_ciphers_continues() {
    use beale_contracts::{
        v1::{AuthMethod, ProviderId},
        workspace_mode::WorkspaceMode,
    };

    // Missing from the temporary store, so review fails without a provider call.
    let profile = Profile {
        provider: ProviderId::Custom as i32,
        method: AuthMethod::ApiKey as i32,
        custom_provider_id: "custom-example-unavailable".into(),
        ..profile()
    };
    for mode in [
        WorkspaceMode::Ciphers,
        WorkspaceMode::Security,
        WorkspaceMode::Puzzles,
    ] {
        let (root, state, recovery) = crate::recovery::registered_fixture_for_mode(mode).await;
        let proxy = Proxy::new(state.db.clone(), Arc::new(HostBackend(state))).unwrap();
        let (runner, bootstrap) = proxy
            .journal
            .enroll(
                "resource-example",
                "ws://runner.example.test/v1/runners/connect",
                now(),
            )
            .unwrap();
        let (principal, _) = proxy
            .journal
            .connect(&bootstrap.enrollment_token, now())
            .unwrap();
        proxy.journal.hello(&principal, &hello()).unwrap();
        for location in [ToolLocation::AppServer, ToolLocation::Guest] {
            let mut assigned = assignment(runner.clone());
            assigned.workspace_id = recovery.current().unwrap().0.workspace_id;
            assigned.tools = vec![ToolBinding {
                name: "write".into(),
                owner: ToolOwner::Base,
                definition: json!({"name":"write","type":"function","parameters":{"type":"object"}}),
                location,
                review: Review::Required,
            }];
            let pending = PendingCall::new(InferenceCall {
                id: "call-example".into(),
                name: "write".into(),
                arguments: json!({"path":"blocked-example.txt","content":"Synthetic output"})
                    .to_string(),
            });
            proxy.journal.assign(&assigned, &profile).unwrap();
            let request = Request::CallTool(Operation {
                context: OperationContext {
                    lease: assigned.lease,
                    operation_id: pending.publish_id.clone(),
                    config_revision: assigned.config_revision,
                },
                payload: pending,
            });
            let Response::ToolResult(receipt) = proxy.dispatch(&principal, &request).await.unwrap()
            else {
                panic!("an unreviewed call must never be dispatched to a guest");
            };
            assert!(receipt.is_error);
            assert!(receipt.model_output.contains("The tool was not run."));
            assert_eq!(receipt.review_unavailable, mode != WorkspaceMode::Ciphers);
            assert_eq!(
                receipt.model_output.contains("Continue independent work"),
                mode == WorkspaceMode::Ciphers
            );
            assert!(!root.join("workspace/blocked-example.txt").exists());
        }
        drop(proxy);
        drop(recovery);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn host_adapter_redacts_guest_output_and_rejects_unavailable_tools() {
    let root = std::env::temp_dir().join(format!("beale-runner-host-example-{}", Uuid::new_v4()));
    let state = crate::build_state(
        "example-control-secret".into(),
        beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    let backend = HostBackend(state);
    let output = backend.output(&ExecutionReport {
        execution_id: "execution-example".into(),
        outcome: ExecutionOutcome::Interrupted {
            output: "partial example-control-secret output".into(),
        },
    });
    assert!(
        matches!(output,Response::ToolResult(r) if r.is_error && !r.model_output.contains("example-control-secret"))
    );
    let assignment = assignment("runner-example".into());
    let pending = PendingCall {
        call: InferenceCall {
            id: "call-example".into(),
            name: "unknown-tool".into(),
            arguments: "{}".into(),
        },
        review_id: "review-example".into(),
        publish_id: "publish-example".into(),
    };
    // A name outside the assignment is answered to the model. A protocol
    // fault here would be journaled as the call's permanent, fatal result.
    let reply = backend
        .tool(&assignment, &profile(), &pending)
        .await
        .unwrap();
    assert!(matches!(
        reply,
        Action::Reply(Response::ToolResult(r))
            if r.is_error && r.model_output == "Tool error: unavailable to this agent"
    ));
    #[cfg(feature = "findings")]
    {
        let mut assignment = assignment.clone();
        let mut pending = pending;
        pending.call.name = beale_findings::VERIFY.into();
        assignment.tools.push(ToolBinding {
            name: pending.call.name.clone(),
            owner: ToolOwner::Feature("findings".into()),
            definition: json!({"name":pending.call.name}),
            location: ToolLocation::AppServer,
            review: Review::Required,
        });
        let failure = backend
            .tool(&assignment, &profile(), &pending)
            .await
            .err()
            .unwrap();
        assert_eq!(
            failure.downcast_ref::<Fault>().unwrap().0,
            ErrorCode::UnsupportedCapability
        );
    }
    // Also exercise construction and route merging with the real session service.
    // Structural errors must be correctable even before workspace lookup,
    // review, or a write can be attempted.
    let mut malformed_assignment = assignment.clone();
    malformed_assignment.tools.push(ToolBinding {
        name: "write".into(),
        owner: ToolOwner::Base,
        definition: beale_tools::definitions()
            .into_iter()
            .find(|definition| definition["name"] == "write")
            .unwrap(),
        location: ToolLocation::AppServer,
        review: Review::Required,
    });
    let malformed = PendingCall::new(InferenceCall {
        id: "malformed-example".into(),
        name: "write".into(),
        arguments: json!({"elided":"example placeholder"}).to_string(),
    });
    assert!(
        matches!(backend.tool(&malformed_assignment, &profile(), &malformed).await.unwrap(),
        Action::Reply(Response::ToolResult(result)) if result.is_error && !result.review_unavailable && result.model_output.contains("required"))
    );
    let proxy = Proxy::new(
        backend.0.db.clone(),
        Arc::new(HostBackend(backend.0.clone())),
    )
    .unwrap();
    let app = crate::session_router(backend.0.clone()).merge(proxy.router());
    let (_, bootstrap) = proxy
        .journal
        .enroll(
            "resource-example",
            "ws://runner.example.test/v1/runners/connect",
            now(),
        )
        .unwrap();
    use tower::ServiceExt;
    let request = axum::http::Request::builder()
        .uri(beale_contracts::SESSIONS_PATH)
        .header(
            "authorization",
            format!("Bearer {}", bootstrap.enrollment_token),
        )
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap().status(),
        axum::http::StatusCode::UNAUTHORIZED
    );
    drop(app);
    drop(proxy);
    drop(backend);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn cancelled_host_task_stays_indeterminate_without_redispatch() {
    let f = Fixture::new(FakeBackend {
        hold: true,
        ..Default::default()
    });
    let proxy = f.proxy.clone();
    let principal = f.principal.clone();
    let request = frame(f.infer());
    let task = tokio::spawn(async move { proxy.handle(&principal, request).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while f.backend.inference.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    error(&f.call(f.infer()).await, ErrorCode::Indeterminate);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[test]
fn expired_host_worker_recovers_only_inference_receipts() {
    let f = Fixture::new(FakeBackend::default());
    let mut assignment = f.assignment.clone();
    assignment.runner_id = HOST_RUNNER.into();
    assignment.lease_expires_at_ms = now() + LEASE_MS;
    let id = &assignment.lease.assignment_id;
    f.proxy.journal.db.with_connection(|db| {
        db.execute("UPDATE runner_assignments SET runner_id=?2,document=?3 WHERE id=?1",
            beale_storage::rusqlite::params![id, HOST_RUNNER, serde_json::to_string(&assignment)?])?;
        for (operation, kind, state) in [("infer-example", "infer", "indeterminate"),
            ("infer-running-example", "infer", "running"),
            ("tool-example", "call_tool", "executing")] {
            db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,?2,0,?3,'example',?4,'{}')",
                beale_storage::rusqlite::params![id, operation, kind, state])?;
        }
        Ok(())
    }).unwrap();
    assert_eq!(
        f.proxy.journal.uncertain_operation_counts(id).unwrap(),
        (2, 1)
    );
    assert_eq!(
        f.proxy.journal.recover_host_inference(id, now()).unwrap(),
        0
    );
    assignment.lease_expires_at_ms = now() - 1;
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                beale_storage::rusqlite::params![id, serde_json::to_string(&assignment)?],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        f.proxy.journal.recover_host_inference(id, now()).unwrap(),
        2
    );
    assert_eq!(
        f.proxy.journal.recover_host_inference(id, now()).unwrap(),
        0
    );
    assert_eq!(
        f.proxy.journal.uncertain_operation_counts(id).unwrap(),
        (0, 1)
    );
    let (state, response): (String, String) = f.proxy.journal.db.with_connection(|db| {
        Ok(db.query_row("SELECT state,response FROM runner_operations WHERE assignment_id=?1 AND id='infer-example'",
            [id], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }).unwrap();
    assert_eq!(state, "committed");
    assert!(matches!(
        serde_json::from_str::<Response>(&response).unwrap(),
        Response::Inference(InferenceResult::Failed {
            retryable: true,
            ..
        })
    ));
    f.cleanup();
}

#[test]
fn expired_host_checkpoint_commits_once_before_recovery_fence() {
    let f = Fixture::new(FakeBackend::default());
    let mut assignment = f.assignment.clone();
    assignment.runner_id = HOST_RUNNER.into();
    assignment.lease_expires_at_ms = now() - 1;
    let request = Request::Checkpoint(Operation {
        context: f.context("checkpoint-example"),
        payload: SaveCheckpoint {
            expected_revision: assignment.checkpoint.revision,
            checkpoint: Checkpoint {
                revision: assignment.checkpoint.revision + 1,
                ..assignment.checkpoint.clone()
            },
            incorporated_operations: vec![],
        },
    });
    let mut fingerprint_payload = serde_json::to_value(&request).unwrap();
    fingerprint_payload["payload"]["context"]["lease"]["epoch"] = json!(0);
    let fingerprint = super::journal::digest(&serde_json::to_vec(&fingerprint_payload).unwrap());
    f.proxy.journal.db.with_connection(|db| {
        db.execute("UPDATE runner_assignments SET runner_id=?2,document=?3 WHERE id=?1",
            beale_storage::rusqlite::params![assignment.lease.assignment_id, HOST_RUNNER, serde_json::to_string(&assignment)?])?;
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'checkpoint-example',0,'checkpoint',?2,'indeterminate',?3)",
            beale_storage::rusqlite::params![assignment.lease.assignment_id,fingerprint,serde_json::to_string(&request)?])?;
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'unknown-example',0,'call_tool','example','indeterminate','{}')",
            [&assignment.lease.assignment_id])?;
        Ok(())
    }).unwrap();
    assert!(
        !f.proxy
            .journal
            .reconcile_host_checkpoint(&assignment.lease.assignment_id, now())
            .unwrap()
    );
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "DELETE FROM runner_operations WHERE assignment_id=?1 AND id='unknown-example'",
                [&assignment.lease.assignment_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.proxy
            .journal
            .reconcile_host_checkpoint(&assignment.lease.assignment_id, now())
            .unwrap()
    );
    assert!(
        !f.proxy
            .journal
            .reconcile_host_checkpoint(&assignment.lease.assignment_id, now())
            .unwrap()
    );
    let observed = f
        .proxy
        .journal
        .observation(&assignment.lease.assignment_id, now())
        .unwrap()
        .unwrap();
    assert_eq!(observed.assignment.checkpoint.revision, 1);
    let fenced = f
        .proxy
        .journal
        .fence(&observed.assignment.lease, now())
        .unwrap();
    assert_eq!(fenced.lease.epoch, assignment.lease.epoch + 1);
    assert!(
        !f.proxy
            .journal
            .observation(&assignment.lease.assignment_id, now())
            .unwrap()
            .unwrap()
            .uncertain
    );
    f.cleanup();
}

#[cfg(feature = "swarm")]
#[tokio::test]
async fn stopped_host_with_unknown_effect_does_not_restart_question_waiter() {
    let f = Fixture::new(FakeBackend::default());
    let mut assignment = f.assignment.clone();
    assignment.runner_id = HOST_RUNNER.into();
    f.proxy.journal.db.with_connection(|db| {
        db.execute("UPDATE runner_assignments SET runner_id=?2,document=?3 WHERE id=?1", beale_storage::rusqlite::params![assignment.lease.assignment_id, HOST_RUNNER, serde_json::to_string(&assignment)?])?;
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request) VALUES(?1,'unknown-example',0,'call_tool','example','indeterminate','{}')", [&assignment.lease.assignment_id])?;
        Ok(())
    }).unwrap();
    f.proxy
        .journal
        .control(&assignment.lease, Control::Stop)
        .unwrap();
    let executor = super::local::Executor::new(f.proxy.clone());
    executor.start(&assignment.lease.assignment_id).unwrap();
    assert!(executor.running_guard().unwrap().is_empty());
    drop(executor);
    f.cleanup();
}

#[test]
fn cancelled_guest_settlement_requires_expired_lease_and_fences_late_writes() {
    let f = Fixture::new(FakeBackend::default());
    let lease = f.assignment.lease.clone();
    assert!(
        !f.proxy
            .journal
            .abandon_expired_guest(&lease, now(), "Synthetic cancellation")
            .unwrap()
    );
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            let mut assignment = f.assignment.clone();
            assignment.lease_expires_at_ms = now() - 1;
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                beale_storage::rusqlite::params![
                    lease.assignment_id,
                    serde_json::to_string(&assignment)?
                ],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.proxy
            .journal
            .abandon_expired_guest(&lease, now(), "Synthetic cancellation")
            .unwrap()
    );
    assert!(
        !f.proxy
            .journal
            .abandon_expired_guest(&lease, now(), "Synthetic cancellation")
            .unwrap()
    );
    let observed = f
        .proxy
        .journal
        .observation(&lease.assignment_id, now())
        .unwrap()
        .unwrap();
    assert!(observed.completed && !observed.uncertain);
    assert_eq!(observed.assignment.lease.epoch, lease.epoch + 1);
    assert!(matches!(
        observed.assignment.checkpoint.state.phase,
        beale_contracts::agent_state::Phase::Done {
            ending: beale_contracts::agent_state::Ending::Interrupted,
            ..
        }
    ));
    f.cleanup();
}

#[tokio::test]
async fn guest_execution_receipt_redacts_reconnect_credential_before_commit() {
    let f = Fixture::new(FakeBackend::default());
    let Response::Execute(execution) = f.call(f.tool()).await else {
        panic!("expected execution");
    };
    let report = Request::ExecutionReport(Operation {
        context: f.context("report-example"),
        payload: ExecutionReport {
            execution_id: execution.payload.execution_id,
            outcome: ExecutionOutcome::Completed {
                output: format!("Example {} output", f.reconnect),
                is_error: false,
                exit_code: Some(0),
            },
        },
    });
    let reply = f.call(report.clone()).await;
    assert!(
        matches!(&reply,Response::ToolResult(r) if !r.model_output.contains(&f.reconnect) && r.model_output.contains("[REDACTED]"))
    );
    assert_eq!(f.call(report).await, reply);
    assert_eq!(f.call(f.tool()).await, reply);
    f.cleanup();
}

#[tokio::test]
async fn checkpoint_accepts_recorded_tool_result_and_preserves_it_on_resume() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let mut request = f.tool();
    let Request::CallTool(source) = &mut request else {
        unreachable!()
    };
    source.payload.call.arguments = "{ \"command\" : \"echo example\" }".into();
    let Request::CallTool(call) = &request else {
        unreachable!()
    };
    let Response::ToolResult(result) = f.call(request.clone()).await else {
        panic!("expected receipt");
    };
    let mut checkpoint = f.assignment.checkpoint.clone();
    checkpoint.revision = 1;
    checkpoint.state.executed_calls = 1;
    checkpoint.state.completed.insert(
        call.payload.call.id.clone(),
        beale_contracts::agent_state::CompletedCall {
            name: call.payload.call.name.clone(),
            arguments: beale_agent_loop::canonical_arguments(&call.payload.call.arguments).1,
            output: result.model_output,
        },
    );
    assert_eq!(
        f.call(Request::Checkpoint(Operation {
            context: f.context("checkpoint-example"),
            payload: SaveCheckpoint {
                expected_revision: 0,
                checkpoint: checkpoint.clone(),
                incorporated_operations: vec!["tool-example".into()],
            }
        }))
        .await,
        Response::CheckpointCommitted { revision: 1 }
    );
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    let reply = f
        .call(Request::Resume(Operation {
            context: f.context("resume-example"),
            payload: Resume {
                checkpoint_revision: 0,
                outstanding_operations: vec!["tool-example".into()],
            },
        }))
        .await;
    assert!(
        matches!(reply,Response::Resumed {checkpoint: saved,operations,..} if saved == checkpoint && operations[0].status == OperationStatus::Committed)
    );
    f.cleanup();
}

#[tokio::test]
async fn replacement_process_preserves_history_and_revokes_old_identity() {
    let mut f = Fixture::new(FakeBackend::default());
    let reply = f.call(f.infer()).await;
    let Response::Execute(task) = f.call(f.tool()).await else {
        panic!("expected execution");
    };
    let old = f.principal.clone();
    let old_lease = f.assignment.lease.clone();
    let replacement = |resource| ProcessReplacement {
        runner_id: &f.assignment.runner_id,
        resource_id: resource,
        previous_instance: "instance-example",
        replacement_instance: "replacement-example",
        endpoint: "ws://runner.example.test/v1/runners/connect",
    };
    assert!(
        f.proxy
            .journal
            .replace_process(replacement("wrong-resource"), now())
            .is_err()
    );
    let bootstrap = f
        .proxy
        .journal
        .replace_process(replacement("resource-example"), now())
        .unwrap();
    assert!(f.proxy.journal.connect(&f.reconnect, now()).is_err());
    assert!(f.proxy.journal.principal(&old, now()).is_err());
    let previous_bootstrap = bootstrap;
    let bootstrap = f
        .proxy
        .journal
        .renew_enrollment(
            &f.assignment.runner_id,
            "resource-example",
            "replacement-example",
            "ws://runner.example.test/v1/runners/connect",
            now(),
        )
        .unwrap();
    assert!(
        f.proxy
            .journal
            .connect(&previous_bootstrap.enrollment_token, now())
            .is_err()
    );
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    let (principal, credential) = f
        .proxy
        .journal
        .connect(&bootstrap.enrollment_token, now())
        .unwrap();
    assert!(f.proxy.journal.hello(&principal, &hello()).is_err());
    let mut next_hello = hello();
    next_hello.instance_id = "replacement-example".into();
    f.proxy.journal.hello(&principal, &next_hello).unwrap();
    f.principal = principal;
    f.reconnect = credential;
    f.assignment = f
        .proxy
        .journal
        .assignments(&f.principal.runner_id, now())
        .unwrap()
        .remove(0);
    assert_eq!(f.assignment.lease.epoch, old_lease.epoch + 1);
    assert_eq!(f.call(f.infer()).await, reply);
    let result = f
        .call(Request::ReconcileExecutions(Operation {
            context: f.context("reconcile-example"),
            payload: ExecutionQuery {
                execution_ids: vec![task.payload.execution_id.clone()],
            },
        }))
        .await;
    assert!(
        matches!(result,Response::Executions {records} if records[0].status==OperationStatus::Indeterminate && records[0].outcome.is_none())
    );
    error(
        &f.call(Request::ReconcileExecutions(Operation {
            context: f.context("reconcile-unowned"),
            payload: ExecutionQuery {
                execution_ids: vec!["unowned-execution".into()],
            },
        }))
        .await,
        ErrorCode::OperationConflict,
    );
    error(&f.call(f.tool()).await, ErrorCode::Indeterminate);
    let report = Request::ExecutionReport(Operation {
        context: f.context("reconciled-result"),
        payload: ExecutionReport {
            execution_id: task.payload.execution_id,
            outcome: ExecutionOutcome::Interrupted {
                output: "Recovered partial output".into(),
            },
        },
    });
    assert!(matches!(f.call(report).await,Response::ToolResult(r) if r.is_error));
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    assert_eq!(f.backend.inference.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[tokio::test]
async fn progress_sequences_survive_restart_and_reject_gaps_or_reuse() {
    let mut f = Fixture::new(FakeBackend::default());
    let event = |id: &str, sequence| {
        Request::Progress(Operation {
            context: f.context(id),
            payload: ProgressUpdate {
                sequence,
                event: Progress::Commentary {
                    text: "Example progress".into(),
                },
            },
        })
    };
    let first = event("progress-first", 1);
    let second = event("progress-second", 2);
    error(&f.call(second.clone()).await, ErrorCode::OperationConflict);
    assert_eq!(f.call(first.clone()).await, Response::Accepted);
    assert_eq!(f.call(first).await, Response::Accepted);
    error(
        &f.call(event("duplicate-sequence", 1)).await,
        ErrorCode::OperationConflict,
    );
    // The rejected operation identity stays rejected; a corrected request uses a new identity.
    let second = event("progress-next", 2);
    assert_eq!(f.call(second).await, Response::Accepted);
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    let reply = f
        .call(Request::Resume(Operation {
            context: f.context("resume-progress"),
            payload: Resume {
                checkpoint_revision: 0,
                outstanding_operations: vec![],
            },
        }))
        .await;
    assert!(matches!(
        reply,
        Response::Resumed {
            progress_sequence: 2,
            completion: CompletionStatus::Active,
            ..
        }
    ));
    f.cleanup();
}

#[tokio::test]
async fn turn_lock_does_not_block_tool_mutation_lock_and_mutations_still_serialize() {
    let root = std::env::temp_dir().join(format!("beale-lock-example-{}", Uuid::new_v4()));
    let state = crate::build_state(
        "example-token".into(),
        beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
    )
    .unwrap();
    let turn = crate::session_lock(&state, "session-example").await;
    let _turn = turn.lock().await;
    let mutation = crate::mutation_lock(&state, "session-example").await;
    let guard = tokio::time::timeout(std::time::Duration::from_secs(1), mutation.lock())
        .await
        .unwrap();
    let other = crate::mutation_lock(&state, "session-example").await;
    assert!(Arc::ptr_eq(&mutation, &other));
    assert!(other.try_lock().is_err());
    drop(guard);
    assert!(other.try_lock().is_ok());
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "surfaces")]
#[test]
fn surface_activity_tracks_worker_lifecycle_without_assigning_surfaces() {
    let f = Fixture::new(FakeBackend::default());
    let activity = crate::surface_activity::Activity::new(f.proxy.journal.clone());
    let a = &f.assignment;
    let ids = std::collections::HashSet::from(["S1"]);
    activity.touch(&a.workspace_id, &a.session_id, &a.agent_id, Some(a), "S1");
    activity.touch(&a.workspace_id, &a.session_id, &a.agent_id, Some(a), "S1");
    let counts = activity.counts(&a.workspace_id, &ids, now());
    assert_eq!(counts[0].active_agents, 1);
    assert_eq!(counts[0].active_subagents, 1);
    assert!(activity.counts("workspace-other", &ids, now()).is_empty());
    f.proxy
        .journal
        .control(&a.lease, Control::Continue)
        .unwrap();
    assert_eq!(activity.counts(&a.workspace_id, &ids, now()).len(), 1);
    f.proxy.journal.control(&a.lease, Control::Stop).unwrap();
    assert!(activity.counts(&a.workspace_id, &ids, now()).is_empty());
    f.proxy
        .journal
        .control(&a.lease, Control::Continue)
        .unwrap();
    assert!(activity.counts(&a.workspace_id, &ids, now()).is_empty());
    activity.touch(&a.workspace_id, &a.session_id, &a.agent_id, Some(a), "S1");
    assert!(
        activity
            .counts(&a.workspace_id, &ids, a.lease_expires_at_ms)
            .is_empty()
    );
    activity.touch(&a.workspace_id, &a.session_id, &a.agent_id, Some(a), "S1");
    let mut wrong_lease = a.lease.clone();
    wrong_lease.epoch += 1;
    assert!(
        !f.proxy
            .journal
            .surface_actor_active(&wrong_lease, &a.workspace_id, now())
            .unwrap()
    );
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET completed=1 WHERE id=?1",
                [&a.lease.assignment_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(activity.counts(&a.workspace_id, &ids, now()).is_empty());
    drop(activity);
    f.cleanup();
}

#[tokio::test]
async fn execution_authorization_is_fresh_and_bound_to_its_operation_and_policy() {
    let f = Fixture::new(FakeBackend::default());
    let Response::Execute(execution) = f.call(f.tool()).await else {
        panic!("expected execution");
    };
    let request = Request::AuthorizeExecution(Operation {
        context: execution.context.clone(),
        payload: ExecutionAuthorization {
            execution_id: execution.payload.execution_id.clone(),
        },
    });
    assert_eq!(f.call(request.clone()).await, Response::Accepted);
    f.backend.execution_blocked.store(1, Ordering::SeqCst);
    error(&f.call(request.clone()).await, ErrorCode::Unavailable);
    f.backend.execution_blocked.store(0, Ordering::SeqCst);
    assert_eq!(f.call(request.clone()).await, Response::Accepted);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.backend.policy_revision.store(1, Ordering::SeqCst);
    // Identical request IDs do not replay a prior authorization acknowledgement.
    error(&f.call(request.clone()).await, ErrorCode::ConfigChanged);
    f.backend.policy_revision.store(0, Ordering::SeqCst);
    assert_eq!(f.call(request.clone()).await, Response::Accepted);
    let mut foreign = request.clone();
    if let Request::AuthorizeExecution(ref mut op) = foreign {
        op.context.operation_id = "foreign-example".into();
    }
    error(&f.call(foreign).await, ErrorCode::OperationConflict);
    let mut foreign = request.clone();
    if let Request::AuthorizeExecution(ref mut op) = foreign {
        op.payload.execution_id = "foreign-example".into();
    }
    error(&f.call(foreign).await, ErrorCode::OperationConflict);
    let mut stale = request.clone();
    if let Request::AuthorizeExecution(ref mut op) = stale {
        op.context.lease.epoch += 1;
    }
    error(&f.call(stale).await, ErrorCode::StaleLease);
    // A migrated execution without a recorded approval scope is never authorized.
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute("UPDATE runner_executions SET approved_scope=NULL", [])?;
            Ok(())
        })
        .unwrap();
    error(&f.call(request).await, ErrorCode::ConfigChanged);
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 1);
    f.cleanup();
}

#[test]
fn pending_review_recovers_only_before_execution_and_only_for_the_same_request() {
    let mut f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    let context = f.context("tool-example");
    let id = context.operation_id.as_str();
    let resume = |f: &Fixture| {
        let Response::Resumed { operations, .. } = f
            .proxy
            .journal
            .resume(
                &f.assignment.runner_id,
                &context,
                &Resume {
                    checkpoint_revision: 0,
                    outstanding_operations: vec![id.into()],
                },
                now(),
            )
            .unwrap()
        else {
            panic!("missing review status")
        };
        operations[0].status
    };
    let begin = |f: &Fixture| {
        f.proxy
            .journal
            .begin(&f.principal, &context, &request, now())
            .unwrap()
    };
    assert!(matches!(begin(&f), Begin::New(..)));
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, id, true).unwrap();
    assert_eq!(resume(&f), OperationStatus::Running);
    assert!(matches!(begin(&f), Begin::Replay(Response::Error { .. })));

    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(resume(&f), OperationStatus::NotStarted);
    let mut changed = request.clone();
    if let Request::CallTool(op) = &mut changed {
        op.payload.call.arguments = "{}".into();
    }
    assert!(
        f.proxy
            .journal
            .begin(&f.principal, &context, &changed, now())
            .is_err()
    );
    assert!(matches!(begin(&f), Begin::New(..)));
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, id, true).unwrap();
    Journal::set_reviewing(&f.proxy.journal.db, &f.assignment, id, false).unwrap();
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert_eq!(resume(&f), OperationStatus::Indeterminate);
    assert!(matches!(begin(&f), Begin::Replay(Response::Error { .. })));
    f.cleanup();
}

#[test]
fn cancelling_review_can_commit_only_a_failed_tool_receipt() {
    let f = Fixture::new(FakeBackend::default());
    let journal = &f.proxy.journal;
    let context = f.context("tool-example");
    journal
        .begin(&f.principal, &context, &f.tool(), now())
        .unwrap();
    Journal::set_reviewing(&journal.db, &f.assignment, &context.operation_id, true).unwrap();
    let commit = |is_error| {
        journal.commit(
            &f.assignment.runner_id,
            &context,
            0,
            &Response::ToolResult(ToolResult {
                model_output: "Stopped by user".into(),
                is_error,
                review_unavailable: false,
                committed_operations: vec![context.operation_id.clone()],
            }),
            now(),
        )
    };
    assert!(commit(false).is_err());
    let stopped = commit(true).unwrap();
    assert!(matches!(
        journal.begin(&f.principal, &context, &f.tool(), now()).unwrap(),
        Begin::Replay(reply) if reply == stopped
    ));
    assert_eq!(f.backend.tools.load(Ordering::SeqCst), 0);
    f.cleanup();
}

#[test]
fn stale_review_cannot_release_or_cancel_the_replacement_operation() {
    let f = Fixture::new(FakeBackend::default());
    let mut request = f.tool();
    let old = f.context("tool-example");
    let id = &old.operation_id;
    let journal = &f.proxy.journal;
    journal.begin(&f.principal, &old, &request, now()).unwrap();
    Journal::set_reviewing(&journal.db, &f.assignment, id, true).unwrap();
    let replacement = journal.fence(&old.lease, now()).unwrap();
    let Request::CallTool(op) = &mut request else {
        unreachable!()
    };
    op.context.lease = replacement.lease.clone();
    assert!(matches!(
        journal
            .begin(&f.principal, context(&request).unwrap(), &request, now())
            .unwrap(),
        Begin::New(..)
    ));
    Journal::set_reviewing(&journal.db, &replacement, id, true).unwrap();
    assert!(Journal::set_reviewing(&journal.db, &f.assignment, id, false).is_err());
    journal.uncertain(&old, 0);
    Journal::set_reviewing(&journal.db, &replacement, id, false).unwrap();
    f.cleanup();
}

#[test]
fn pending_user_decisions_resume_after_restart_but_started_effects_do_not() {
    use super::journal::Begin;
    let mut f = Fixture::new(FakeBackend::default());
    let request = f.tool();
    let context = f.context("tool-example");
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, &context, &request, now())
            .unwrap(),
        Begin::New(..)
    ));
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_operations SET state='waiting_user' WHERE id='tool-example'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    // A concurrent call cannot run while the original waiter is still alive.
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, &context, &request, now())
            .unwrap(),
        Begin::Replay(Response::Error { .. })
    ));
    f.proxy.journal.uncertain(&context, 0);
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, &context, &request, now())
            .unwrap(),
        Begin::New(..)
    ));
    // The retried operation is now executing; another restart must not replay it.
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    assert!(matches!(
        f.proxy
            .journal
            .begin(&f.principal, &context, &request, now())
            .unwrap(),
        Begin::Replay(Response::Error { .. })
    ));
    f.cleanup();
}
