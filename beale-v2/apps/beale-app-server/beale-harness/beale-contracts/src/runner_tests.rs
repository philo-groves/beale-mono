use super::*;
use serde_json::json;

#[test]
fn review_inspection_contract_is_bounded_and_preserves_the_pending_operation_identity() {
    let request = frame(Request::ReviewInspection(Operation {
        context: context(),
        payload: crate::review::InspectionReply {
            id: "inspection-example".into(),
            source: Some("print('example')".into()),
        },
    }));
    assert_eq!(
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        request
    );
    for source in [
        Some("\0".into()),
        Some("x".repeat(crate::review::MAX_SOURCE_BYTES + 1)),
    ] {
        let mut invalid = request.clone();
        if let Request::ReviewInspection(op) = &mut invalid.body {
            op.payload.source = source;
        }
        assert!(decode_request(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    let response = frame(Response::ReviewInspection(Operation {
        context: context(),
        payload: crate::review::Inspection {
            id: "inspection-example".into(),
            path: "scripts/example.py".into(),
        },
    }));
    assert_eq!(
        decode::<Response>(&serde_json::to_vec(&response).unwrap()).unwrap(),
        response
    );
    let mut invalid = serde_json::to_value(&request).unwrap();
    invalid["body"]["payload"]["payload"]["unexpected_execution"] = json!("example");
    assert!(decode_request(&serde_json::to_vec(&invalid).unwrap()).is_err());
}
#[test]
fn compaction_contract_round_trips_and_old_checkpoints_default_token_state() {
    let usage = inference::ContextUsage {
        tokens: 450_000,
        estimated_tokens: 440_000,
    };
    let request = frame(Request::Infer(Operation {
        context: context(),
        payload: Infer {
            input: vec![json!({"role":"user","content":"Example request"})],
            context_usage: Some(usage),
            attempt: 0,
        },
    }));
    assert_eq!(
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        request
    );
    let mut invalid = request.clone();
    let Request::Infer(op) = &mut invalid.body else {
        unreachable!()
    };
    op.payload.context_usage.as_mut().unwrap().tokens = u64::MAX;
    assert!(decode_request(&serde_json::to_vec(&invalid).unwrap()).is_err());
    let response = Frame {
        version: VERSION,
        message_id: "compaction-receipt-example".into(),
        body: Response::Inference(InferenceResult::Compacted {
            input: vec![json!({"type":"compaction","encrypted_content":"opaque-example"})],
            usage: Some(inference::InferenceUsage {
                input_tokens: 450_000,
                output_tokens: 100,
                cache_read_tokens: None,
            }),
        }),
    };
    let bytes = serde_json::to_vec(&response).unwrap();
    assert_eq!(decode::<Response>(&bytes).unwrap(), response);
    let mut previous: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    previous["version"]["minor"] = json!(VERSION.minor - 1);
    assert!(decode::<Response>(&serde_json::to_vec(&previous).unwrap()).is_err());
    let mut saved = serde_json::to_value(assignment().checkpoint.state).unwrap();
    saved.as_object_mut().unwrap().remove("context_usage");
    saved.as_object_mut().unwrap().remove("context_compactions");
    let state: agent_state::LoopState = serde_json::from_value(saved).unwrap();
    assert_eq!(state.context_usage, None);
    assert_eq!(state.context_compactions, 0);
}

#[test]
fn workspace_paths_support_source_files_but_reject_aliases_and_collisions() {
    let file = |path: &str| WorkspaceFile {
        path: path.into(),
        blob: Blob {
            sha256: "a".repeat(64),
            size: 1,
        },
        executable: false,
    };
    let mut value = assignment();
    value.files = vec![file("src/example.rs"), file("results/report.txt")];
    value.validate(&hello()).unwrap();
    assert!(!plugins::resource_path("src/example.rs"));
    for path in [
        "../escape",
        "src/NUL.txt",
        "src/file.",
        "a\\b",
        ".beale/state.sqlite",
        ".git/config",
        "a/.BEALE/token",
        "src/name:stream",
    ] {
        assert!(!workspace_path(path), "{path}");
    }
    for paths in [
        ["src", "src/file"],
        ["src/file", "SRC/other"],
        ["src/file", "src/FILE"],
    ] {
        assert!(validate_workspace_files(&paths.map(file)).is_err());
    }
    let oversized = Blob {
        sha256: "b".repeat(64),
        size: MAX_BLOB_BYTES + 1,
    };
    assert!(oversized.validate().is_err());
}

#[test]
fn resource_transfer_contract_round_trips_receipts_and_empty_files() {
    let empty = Blob {
        sha256: "a".repeat(64),
        size: 0,
    };
    let request = frame(Request::ReadBlob(Operation {
        context: context(),
        payload: BlobRange {
            blob: empty.clone(),
            offset: 0,
            length: 0,
        },
    }));
    assert_eq!(
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        request
    );
    let response = Frame {
        version: VERSION,
        message_id: "receipt-example".into(),
        body: Response::BlobStored {
            blob: empty,
            received_bytes: 0,
            complete: true,
        },
    };
    assert_eq!(
        decode::<Response>(&serde_json::to_vec(&response).unwrap()).unwrap(),
        response
    );
    let mut old = serde_json::to_value(request).unwrap();
    old["version"]["minor"] = json!(1);
    assert!(decode_request(&serde_json::to_vec(&old).unwrap()).is_err());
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
fn assignment() -> Assignment {
    Assignment {
        lease: Lease {
            assignment_id: "assignment-example".into(),
            epoch: 1,
        },
        runner_id: "runner-example".into(),
        lease_expires_at_ms: 60_000,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        agent_id: "agent-example".into(),
        parent_agent_id: None,
        role: "main".into(),
        turn_number: 1,
        purpose: Purpose::Validation,
        config_revision: 1,
        inference_profile_id: "profile-example".into(),
        instructions: "Use the synthetic workspace.".into(),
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
            schema_version: agent_state::SCHEMA_VERSION,
            revision: 0,
            state: agent_state::LoopState::new(inference::MessageFormat::Responses, vec![]),
        },
    }
}
fn context() -> OperationContext {
    OperationContext {
        lease: assignment().lease,
        operation_id: "operation-example".into(),
        config_revision: 1,
    }
}
fn frame<T>(body: T) -> Frame<T> {
    Frame {
        version: VERSION,
        message_id: "message-example".into(),
        body,
    }
}

#[test]
fn wire_round_trip_preserves_canonical_loop_state_and_formats() {
    for format in [
        inference::MessageFormat::Responses,
        inference::MessageFormat::Chat,
        inference::MessageFormat::Anthropic,
    ] {
        let mut assignment = assignment();
        assignment.checkpoint.state.format = format;
        let call = agent_state::PendingCall::new(inference::InferenceCall {
            id: "call-example".into(),
            name: "read".into(),
            arguments: "{\"path\":\"example.txt\"}".into(),
        });
        assignment.checkpoint.state.phase = agent_state::Phase::Tools {
            calls: vec![call],
            batch: vec![json!({"type":"tool_result","content":"Example"})],
            prior_input_len: Some(0),
        };
        assignment.checkpoint.state.completed.insert(
            "call-prior".into(),
            agent_state::CompletedCall {
                name: "read".into(),
                arguments: "{}".into(),
                output: "Example output".into(),
            },
        );
        assignment.validate(&hello()).unwrap();
        let response = Frame {
            version: VERSION,
            message_id: "message-example".into(),
            body: Response::Assignment(Box::new(assignment)),
        };
        let bytes = serde_json::to_vec(&response).unwrap();
        assert_eq!(decode::<Response>(&bytes).unwrap(), response);
    }
}

#[test]
fn rejects_unknown_fields_versions_and_invalid_operation_envelopes() {
    let request = frame(Request::Hello(hello()));
    let bytes = serde_json::to_vec(&request).unwrap();
    assert_eq!(decode_request(&bytes).unwrap(), request);
    let mut wire = serde_json::to_value(&request).unwrap();
    wire["version"]["major"] = json!(2);
    assert!(decode_request(&serde_json::to_vec(&wire).unwrap()).is_err());
    wire["version"]["major"] = json!(1);
    wire["body"]["payload"]["provider_api_key"] = json!("synthetic-placeholder");
    assert!(decode_request(&serde_json::to_vec(&wire).unwrap()).is_err());
    let mut context = context();
    context.lease.epoch = 0;
    assert!(
        frame(Request::Heartbeat(Operation {
            context,
            payload: ()
        }))
        .body
        .validate()
        .is_err()
    );
    assert!(decode_request(&vec![b' '; MAX_FRAME_BYTES + 1]).is_err());
    assert!(decode_request(br#"{"version":{"major":1,"minor":0},"message_id":"m","body":{"kind":"future_operation","payload":{}}}"#).is_err());
}

#[test]
fn capabilities_platform_routes_and_fencing_are_explicit() {
    let mut assignment = assignment();
    assignment.validate(&hello()).unwrap();
    assert!(context().matches(&assignment));
    assignment.lease.epoch += 1;
    assert!(!context().matches(&assignment));
    assignment.lease.epoch -= 1;
    assignment.config_revision += 1;
    assert!(!context().matches(&assignment));
    let mut windows = hello();
    windows.os = GuestOs::Windows;
    assert!(assignment.validate(&windows).is_err());
    assignment
        .required_capabilities
        .push("example-unsupported.v1".into());
    assert!(assignment.validate(&hello()).is_err());
    assignment.required_capabilities.pop();
    assignment.tools[0].owner = ToolOwner::Feature("example-feature".into());
    assert!(assignment.validate(&hello()).is_err());
}

#[test]
fn host_managed_guest_execution_requires_a_supported_tool_and_capability() {
    let mut assignment = assignment();
    assignment.features.push(FeatureBinding {
        id: "example-feature".into(),
        guidance: String::new(),
        subagents: true,
    });
    assignment.tools[0].owner = ToolOwner::Feature("example-feature".into());
    assignment.tools[0].location = ToolLocation::AppServerWithGuestExecution;
    let mut executor = hello();
    for (name, capability) in [
        ("findings_verify", VERIFIER_CAPABILITY),
        (
            crate::swarm::artifacts::FETCH,
            crate::swarm::artifacts::CAPABILITY,
        ),
    ] {
        assignment.tools[0].name = name.into();
        assignment.tools[0].definition["name"] = json!(name);
        assert_eq!(
            assignment.validate(&executor),
            Err("guest execution capability missing")
        );
        assignment.required_capabilities.push(capability.into());
        assert_eq!(
            assignment.validate(&executor),
            Err("unsupported runner capability")
        );
        executor.capabilities.push(capability.into());
        assignment.validate(&executor).unwrap();
        assignment.tools[0].name = "example_unsupported".into();
        assignment.tools[0].definition["name"] = json!("example_unsupported");
        assert_eq!(
            assignment.validate(&executor),
            Err("guest execution capability missing")
        );
        assignment.required_capabilities.pop();
        executor.capabilities.pop();
    }
}

#[test]
fn checkpoint_compare_and_swap_and_artifact_bounds_are_checked() {
    let mut saved = assignment().checkpoint;
    saved.revision = 1;
    let mut op = Operation {
        context: context(),
        payload: SaveCheckpoint {
            expected_revision: 0,
            checkpoint: saved,
            incorporated_operations: vec!["operation-prior".into()],
        },
    };
    Request::Checkpoint(op.clone()).validate().unwrap();
    op.payload.expected_revision = u64::MAX;
    assert!(Request::Checkpoint(op).validate().is_err());
    let blob = Blob {
        sha256: "a".repeat(64),
        size: 2,
    };
    let mut chunk = BlobChunk {
        blob: blob.clone(),
        offset: 0,
        bytes: vec![0, 255],
    };
    chunk.validate().unwrap();
    chunk.offset = u64::MAX;
    assert!(chunk.validate().is_err());
    for path in [
        "../example.txt",
        "/example.txt",
        "C:\\example.txt",
        "examples/../example.txt",
    ] {
        let request = Request::PublishArtifact(Operation {
            context: context(),
            payload: ArtifactCandidate {
                blob: blob.clone(),
                workspace_revision: "snapshot-example".into(),
                path: path.into(),
                media_type: "text/plain".into(),
                producing_operation_id: "operation-example".into(),
            },
        });
        assert!(request.validate().is_err());
    }
}

#[test]
fn interrupted_execution_is_not_a_success_or_an_automatic_retry() {
    let request = frame(Request::ExecutionReport(Operation {
        context: context(),
        payload: ExecutionReport {
            execution_id: "execution-example".into(),
            outcome: ExecutionOutcome::Indeterminate,
        },
    }));
    assert_eq!(
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        request
    );
    let response = Frame {
        version: VERSION,
        message_id: "message-example".into(),
        body: Response::Resumed {
            completion: CompletionStatus::Active,
            progress_sequence: 0,
            checkpoint: assignment().checkpoint,
            operations: vec![OperationResolution {
                operation_id: "operation-example".into(),
                status: OperationStatus::Indeterminate,
            }],
        },
    };
    assert_eq!(
        decode::<Response>(&serde_json::to_vec(&response).unwrap()).unwrap(),
        response
    );
}

#[test]
fn bootstrap_debug_never_exposes_endpoint_or_enrollment_secret() {
    let bootstrap = Bootstrap {
        endpoint: "wss://runner.example.test/v1/runners/connect".into(),
        enrollment_token: "synthetic-enrollment-secret".into(),
        expires_at_ms: 60_000,
        replacement_instance: None,
    };
    let debug = format!("{bootstrap:?}");
    assert!(!debug.contains(&bootstrap.endpoint));
    assert!(!debug.contains(&bootstrap.enrollment_token));
}

#[test]
fn process_reports_and_sequenced_progress_have_strict_versioned_contracts() {
    let result = ProcessResult {
        stdout: "Example stdout".into(),
        stderr: "Example stderr".into(),
        exit_code: Some(1),
        duration_ms: 15,
        termination: Termination::Exited,
    };
    let request = frame(Request::ExecutionReport(Operation {
        context: context(),
        payload: ExecutionReport {
            execution_id: "execution-example".into(),
            outcome: ExecutionOutcome::Process {
                result: result.clone(),
            },
        },
    }));
    assert_eq!(
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        request
    );
    let mut invalid = result;
    invalid.exit_code = None;
    assert!(invalid.validate().is_err());
    invalid.termination = Termination::TimedOut;
    invalid.validate().unwrap();
    let mut value = serde_json::to_value(&request).unwrap();
    value["version"]["minor"] = json!(0);
    assert!(decode_request(&serde_json::to_vec(&value).unwrap()).is_err());
    let bad = frame(Request::Progress(Operation {
        context: context(),
        payload: ProgressUpdate {
            sequence: 0,
            event: Progress::Commentary {
                text: "Example".into(),
            },
        },
    }));
    assert!(decode_request(&serde_json::to_vec(&bad).unwrap()).is_err());
    let task = GuestTask::VerificationRun {
        verification_id: "verification-example".into(),
        run_number: 1,
        command: "echo example".into(),
        timeout_seconds: 30,
    };
    task.validate().unwrap();
    let mut invalid_task = task.clone();
    if let GuestTask::VerificationRun { run_number, .. } = &mut invalid_task {
        *run_number = 0;
    }
    assert!(invalid_task.validate().is_err());
    assert_eq!(
        serde_json::from_slice::<GuestTask>(&serde_json::to_vec(&task).unwrap()).unwrap(),
        task
    );
}

#[test]
fn feature_execution_reports_require_bounded_structured_results() {
    let task = GuestTask::VerificationBatch {
        command: "printf example".into(),
        timeout_seconds: 10,
    };
    task.validate().unwrap();
    let run = ProcessResult {
        stdout: "example".into(),
        stderr: String::new(),
        exit_code: Some(0),
        duration_ms: 5,
        termination: Termination::Exited,
    };
    let request = frame(Request::ExecutionReport(Operation {
        context: context(),
        payload: ExecutionReport {
            execution_id: "execution-example".into(),
            outcome: ExecutionOutcome::VerificationBatch {
                runs: vec![run.clone(), run],
            },
        },
    }));
    assert!(decode_request(&serde_json::to_vec(&request).unwrap()).is_ok());
    let mut invalid = request;
    if let Request::ExecutionReport(op) = &mut invalid.body {
        op.payload.outcome = ExecutionOutcome::VerificationBatch { runs: vec![] };
    }
    assert!(decode_request(&serde_json::to_vec(&invalid).unwrap()).is_err());
}
