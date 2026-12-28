use super::*;
use std::collections::VecDeque;

/// Scripted provider and tools. Each provider attempt pops the next outcome;
/// tools answer from `tool_output` and can mark review as unavailable.
#[derive(Default)]
struct Script {
    outcomes: VecDeque<InferOutcome>,
    attempts: Vec<(usize, bool)>,
    context_observations: Vec<Option<beale_contracts::inference::ContextUsage>>,
    executed: Vec<String>,
    observed: usize,
    /// Usage of completed steps whose output the loop discarded.
    discarded: Vec<Option<InferenceUsage>>,
    checkpoints: Vec<LoopState>,
    /// Provider outcomes consumed when each checkpoint was taken.
    consumed: Vec<usize>,
    stop_on_call: Option<usize>,
    stop_after_infer: bool,
    yield_after: Option<usize>,
    review_unavailable_on: Option<&'static str>,
    tool_output: Option<String>,
    fail_tool: Option<&'static str>,
    stop_checks: usize,
}

impl AgentPorts for Script {
    fn infer(
        &mut self,
        input: &[Value],
        context_usage: Option<beale_contracts::inference::ContextUsage>,
        _operation_id: &str,
        retry: bool,
    ) -> impl Future<Output = anyhow::Result<InferOutcome>> + Send {
        self.attempts.push((input.len(), retry));
        self.context_observations.push(context_usage);
        let outcome = self
            .outcomes
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("unexpected provider attempt"));
        async move { outcome }
    }
    fn observe_step(
        &mut self,
        _state: &LoopState,
        _step: &ModelStep,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        self.observed += 1;
        async { Ok(()) }
    }
    fn observe_discarded_step(
        &mut self,
        _state: &LoopState,
        step: &ModelStep,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        self.discarded.push(step.usage.clone());
        async { Ok(()) }
    }
    fn run_tool(
        &mut self,
        _state: &LoopState,
        call: &PendingCall,
        arguments: Option<&Value>,
    ) -> impl Future<Output = anyhow::Result<ToolOutcome>> + Send {
        self.executed.push(call.call.id.clone());
        let result = if self.fail_tool == Some(call.call.name.as_str()) {
            Err(anyhow::anyhow!("synthetic uncertain outcome"))
        } else {
            Ok(ToolOutcome {
                model_output: self.tool_output.clone().unwrap_or_else(|| {
                    format!(
                        "{} output {}",
                        call.call.name,
                        arguments.map_or("invalid".into(), Value::to_string)
                    )
                }),
                review_unavailable: self.review_unavailable_on == Some(call.call.name.as_str()),
                operations: vec![format!("operation-{}", call.call.id)],
            })
        };
        async move { result }
    }
    fn checkpoint(
        &mut self,
        state: &LoopState,
        _point: Checkpoint<'_>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        self.checkpoints.push(state.clone());
        self.consumed.push(self.attempts.len());
        async { Ok(()) }
    }
    fn stop_requested(&mut self) -> bool {
        self.stop_checks += 1;
        let stop_for_call = self
            .stop_on_call
            .is_some_and(|call| self.executed.len() == call && !self.outcomes.is_empty());
        stop_for_call || (self.stop_after_infer && !self.attempts.is_empty())
    }
    fn yield_requested(&mut self) -> anyhow::Result<bool> {
        Ok(self.yield_after == Some(self.executed.len()))
    }
}

fn call(id: &str, name: &str, arguments: &str) -> InferenceCall {
    InferenceCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

fn completed(text: &str, calls: Vec<InferenceCall>, continuation: Vec<Value>) -> InferOutcome {
    InferOutcome::Completed(ModelStep {
        text: text.into(),
        calls,
        continuation,
        ..Default::default()
    })
}

fn user() -> Vec<Value> {
    vec![json!({"role":"user","content":"Inspect the synthetic fixture"})]
}

#[tokio::test]
async fn review_failure_cause_survives_checkpoint_and_blocks_following_calls() {
    for cause in [
        "Review unavailable: Provider rejected the request (HTTP 403). The tool was not run.",
        "Review unavailable: Invalid decision category=empty output_bytes=0. The tool was not run.",
    ] {
        let mut script = Script {
            review_unavailable_on: Some("example_read"),
            tool_output: Some(cause.into()),
            ..Default::default()
        };
        script.outcomes.push_back(completed(
            "",
            vec![
                call("first-example", "example_read", "{}"),
                call("second-example", "example_write", "{}"),
            ],
            vec![],
        ));
        let mut state = LoopState::new(MessageFormat::Responses, user());
        let finished = run(&mut state, &LoopConfig::session(false), &mut script)
            .await
            .unwrap();
        assert_eq!(finished.ending, Ending::ReviewUnavailable);
        assert!(
            finished
                .answer
                .starts_with(answers::REVIEW_UNAVAILABLE_PREFIX)
        );
        assert!(
            finished
                .answer
                .contains(cause.strip_prefix("Review unavailable: ").unwrap())
        );
        assert_eq!(script.executed, ["first-example"]);
        assert_eq!(script.attempts.len(), 1);
        let reopened: LoopState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert!(
            matches!(reopened.phase, Phase::Done { ending:Ending::ReviewUnavailable,ref answer,.. } if answer==&finished.answer)
        );
    }
    let answer = answers::review_unavailable(&format!("HTTP 403\n{}", "é".repeat(2000)));
    assert!(!answer.contains('\n'));
    assert!(answer.chars().count() < 1100);
    assert!(answers::is_review_unavailable(&answer));
    assert!(answers::is_review_unavailable(
        answers::REVIEW_UNAVAILABLE_ANSWER
    ));
    assert_eq!(
        answers::review_unavailable("\n\t"),
        answers::REVIEW_UNAVAILABLE_ANSWER
    );
}

fn compacted() -> InferOutcome {
    InferOutcome::Compacted {
        input: vec![
            json!({"type":"compaction","encrypted_content":"opaque-example"}),
            user()[0].clone(),
        ],
        usage: Some(InferenceUsage {
            input_tokens: 450_000,
            output_tokens: 100,
            cache_read_tokens: None,
        }),
    }
}

#[tokio::test]
async fn compaction_checkpoints_before_inference_and_preserves_tool_receipts_on_resume() {
    let mut script = Script::default();
    let mut first = ModelStep {
        calls: vec![call("example-call", "example_tool", "{}")],
        continuation: vec![
            json!({"type":"function_call","call_id":"example-call","name":"example_tool","arguments":"{}"}),
        ],
        usage: Some(InferenceUsage {
            input_tokens: 449_000,
            output_tokens: 100,
            cache_read_tokens: None,
        }),
        ..Default::default()
    };
    script
        .outcomes
        .push_back(InferOutcome::Completed(first.clone()));
    script.outcomes.push_back(compacted());
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let config = LoopConfig::session(false);
    step(&mut state, &config, &mut script).await.unwrap();
    step(&mut state, &config, &mut script).await.unwrap();
    let before = state.clone();
    step(&mut state, &config, &mut script).await.unwrap();
    assert_eq!(state.completed, before.completed);
    assert_eq!(state.executed_calls, 1);
    assert_eq!(state.replayed_calls, 0);
    assert_eq!(state.context_compactions, 1);
    assert_eq!(state.context_usage, None);
    assert_ne!(state.phase, before.phase);
    assert_eq!(state.input[0]["type"], "compaction");
    assert_eq!(script.checkpoints.last(), Some(&state));
    assert_eq!(script.context_observations[1].unwrap().tokens, 449_100);
    assert_eq!(script.observed, 2);
    let mut restored: LoopState =
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let mut resumed = Script::default();
    // The summary may cause the model to repeat a call identity. Its durable
    // receipt still prevents a second tool execution.
    first.usage = None;
    resumed.outcomes.extend([
        InferOutcome::Completed(first),
        completed("Example answer", vec![], vec![]),
    ]);
    let finished = run(&mut restored, &config, &mut resumed).await.unwrap();
    assert_eq!(finished.ending, Ending::Answer);
    assert!(resumed.executed.is_empty());
    assert_eq!(restored.replayed_calls, 1);
    assert_eq!(resumed.context_observations[0], None);
    assert_eq!(restored.context_compactions, 0);
}

#[tokio::test]
async fn repeated_or_invalid_compaction_is_bounded_without_overwriting_history() {
    let config = LoopConfig::session(false);
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let mut script = Script::default();
    script.outcomes.push_back(InferOutcome::Compacted {
        input: vec![],
        usage: None,
    });
    let before = state.clone();
    assert!(matches!(
        step(&mut state, &config, &mut script).await,
        Err(LoopError::Provider { .. })
    ));
    assert_eq!(state, before);
    for _ in 0..8 {
        script.outcomes.push_back(compacted());
        step(&mut state, &config, &mut script).await.unwrap();
    }
    let before = state.clone();
    script.outcomes.push_back(compacted());
    assert!(matches!(
        step(&mut state, &config, &mut script).await,
        Err(LoopError::Provider { .. })
    ));
    assert_eq!(state, before);
    state.executed_calls = 1;
    script.outcomes.push_back(compacted());
    let finished = run(&mut state, &config, &mut script).await.unwrap();
    assert_eq!(finished.ending, Ending::Interrupted);
    assert_eq!(state.input, before.input);
}

#[tokio::test]
async fn stop_after_compaction_does_not_start_another_provider_call() {
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let mut script = Script {
        stop_after_infer: true,
        ..Default::default()
    };
    script.outcomes.push_back(compacted());
    let finished = run(&mut state, &LoopConfig::session(false), &mut script)
        .await
        .unwrap();
    assert_eq!(finished.ending, Ending::Stopped);
    assert_eq!(script.attempts.len(), 1);
    assert_eq!(state.input[0]["type"], "compaction");
}

#[tokio::test]
async fn provider_safeguard_reassesses_once_preserving_tool_context_in_each_format() {
    for format in [
        MessageFormat::Responses,
        MessageFormat::Chat,
        MessageFormat::Anthropic,
    ] {
        let mut script = Script::default();
        script.outcomes.extend([
            completed(
                "",
                vec![call("example-call", "example_tool", "{}")],
                vec![json!({"role":"assistant","content":"Example request"})],
            ),
            InferOutcome::Safeguard,
            completed(
                "Proceeding with a bounded offline inspection.",
                vec![],
                vec![],
            ),
        ]);
        let mut state = LoopState::new(format, user());
        let done = run(
            &mut state,
            &LoopConfig::session(format == MessageFormat::Anthropic),
            &mut script,
        )
        .await
        .unwrap();
        assert_eq!(done.ending, Ending::Answer);
        assert_eq!(script.executed, ["example-call"]);
        assert_eq!(state.safeguard_recoveries, 1);
        assert!(script.attempts.iter().all(|(_, retry)| !retry));
        let before = &script.checkpoints[1];
        let after = &script.checkpoints[2];
        assert_eq!(&after.input[..before.input.len()], before.input);
        assert_eq!(after.input.len(), before.input.len() + 1);
        assert_eq!(after.completed, before.completed);
        assert_ne!(after.phase, before.phase);
        assert_eq!(script.consumed[2], 2);
        assert_eq!(
            after.input.last().unwrap()["content"],
            answers::PROVIDER_SAFEGUARD_NOTICE
        );
    }
}

#[tokio::test]
async fn restart_and_transient_failure_do_not_reset_safeguard_reassessment() {
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let mut script = Script::default();
    script.outcomes.push_back(InferOutcome::Safeguard);
    let mut config = LoopConfig::session(false);
    config.retry.delay = Duration::ZERO;
    assert!(!step(&mut state, &config, &mut script).await.unwrap());
    let mut restored: LoopState =
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let mut resumed = Script::default();
    resumed.outcomes.extend([
        InferOutcome::Failed {
            retryable: true,
            message: "Example outage".into(),
        },
        InferOutcome::Safeguard,
    ]);
    let done = run(&mut restored, &config, &mut resumed).await.unwrap();
    assert_eq!(done.ending, Ending::Interrupted);
    assert!(done.answer.contains("send operator steering"));
    assert_eq!(restored.input, state.input);
    assert_eq!(restored.safeguard_recoveries, 1);
    assert_eq!(resumed.attempts.len(), 2);
    assert!(resumed.executed.is_empty());
}

#[tokio::test]
async fn stop_overtakes_provider_safeguard_without_reassessment() {
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let mut script = Script {
        stop_after_infer: true,
        ..Default::default()
    };
    script.outcomes.push_back(InferOutcome::Safeguard);
    let done = run(&mut state, &LoopConfig::session(false), &mut script)
        .await
        .unwrap();
    assert_eq!(done.ending, Ending::Stopped);
    assert_eq!(state.safeguard_recoveries, 0);
    assert_eq!(state.input, user());
}

#[test]
fn older_checkpoint_defaults_to_no_safeguard_reassessment() {
    let state = LoopState::new(MessageFormat::Chat, user());
    let mut value = serde_json::to_value(&state).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("safeguard_recoveries");
    assert_eq!(serde_json::from_value::<LoopState>(value).unwrap(), state);
}

#[tokio::test]
async fn prolonged_provider_outage_preserves_tool_exchange_and_resumes() {
    let mut script = Script::default();
    script.outcomes.push_back(completed(
        "",
        vec![call("example-call", "example_tool", "{}")],
        vec![json!({"role":"assistant","content":"Example tool request"})],
    ));
    for _ in 0..12 {
        script.outcomes.push_back(InferOutcome::Failed {
            retryable: true,
            message: "Example temporary outage".into(),
        });
    }
    script
        .outcomes
        .push_back(completed("Recovered answer", vec![], vec![]));
    let mut config = LoopConfig::session(false);
    config.retry.delay = Duration::ZERO;
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let done = run(&mut state, &config, &mut script).await.unwrap();
    assert_eq!(done.answer, "Recovered answer");
    assert_eq!(script.executed, vec!["example-call"]);
    assert_eq!(script.attempts.len(), 14);
    assert!(script.attempts[1..].iter().all(|(len, _)| *len == 3));
    assert_eq!(state.provider_failures, 0);
}

#[tokio::test]
async fn permanent_failure_is_not_retried_and_stop_interrupts_backoff() {
    let mut script = Script::default();
    script.outcomes.push_back(InferOutcome::Failed {
        retryable: false,
        message: "Example authentication required".into(),
    });
    let mut state = LoopState::new(MessageFormat::Chat, user());
    assert!(matches!(
        run(&mut state, &LoopConfig::session(false), &mut script).await,
        Err(LoopError::Provider { .. })
    ));
    assert_eq!(script.attempts.len(), 1);
    let mut script = Script {
        stop_after_infer: true,
        ..Default::default()
    };
    script.outcomes.push_back(InferOutcome::Failed {
        retryable: true,
        message: "Example outage".into(),
    });
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let mut config = LoopConfig::session(false);
    config.retry.delay = Duration::from_secs(30);
    let done = tokio::time::timeout(
        Duration::from_millis(250),
        run(&mut state, &config, &mut script),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(done.ending, Ending::Stopped);
    assert_eq!(script.attempts.len(), 1);
}

async fn finish(script: &mut Script, state: &mut LoopState, config: LoopConfig) -> Finished {
    run(state, &config, script).await.unwrap()
}

#[tokio::test]
async fn answer_without_tools_ends_in_one_step() {
    let mut script = Script::default();
    script.outcomes.push_back(completed(
        "Synthetic answer",
        vec![],
        vec![json!({"role":"assistant","content":"Synthetic answer"})],
    ));
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let done = finish(&mut script, &mut state, LoopConfig::session(false)).await;
    assert_eq!(done.ending, Ending::Answer);
    assert_eq!(done.answer, "Synthetic answer");
    assert_eq!(state.input.len(), 2);
    assert_eq!(script.observed, 1);
    assert_eq!(script.checkpoints.len(), 1);
}

#[tokio::test]
async fn tool_rounds_append_results_in_the_provider_format() {
    let mut script = Script::default();
    script.outcomes.push_back(completed(
        "Checking",
        vec![
            call("call-a", "read", "{\"path\":\"a.txt\"}"),
            call("call-b", "read", "{\"path\":\"b.txt\"}"),
        ],
        vec![json!({"type":"function_call","call_id":"call-a"})],
    ));
    script.outcomes.push_back(completed("Done", vec![], vec![]));
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let done = finish(&mut script, &mut state, LoopConfig::session(false)).await;
    assert_eq!(done.answer, "Done");
    assert_eq!(script.executed, ["call-a", "call-b"]);
    assert_eq!(state.executed_calls, 2);
    assert_eq!(
        state.input[2],
        json!({"type":"function_call_output","call_id":"call-a","output":"read output {\"path\":\"a.txt\"}"})
    );
    assert_eq!(state.input[3]["call_id"], "call-b");
    // Inference, two calls, final inference.
    assert_eq!(script.checkpoints.len(), 4);
    assert_eq!(script.attempts, [(1, false), (4, false)]);
}

#[tokio::test]
async fn compaction_keeps_the_current_round_exact() {
    let arguments = |name: &str| json!({ "path": name, "pad": "p".repeat(60_000) }).to_string();
    let function_call = |id: &str| json!({"type":"function_call","call_id":id,"name":"read","arguments":arguments(id)});
    let mut script = Script::default();
    script.outcomes.push_back(completed(
        "First",
        vec![call("call-a", "read", &arguments("call-a"))],
        vec![function_call("call-a")],
    ));
    script.outcomes.push_back(completed(
        "Second",
        vec![
            call("call-b", "read", &arguments("call-b")),
            call("call-c", "read", &arguments("call-c")),
        ],
        vec![function_call("call-b"), function_call("call-c")],
    ));
    script.outcomes.push_back(completed("Done", vec![], vec![]));
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let mut config = LoopConfig::session(false);
    config.context_budget = Some(150_000);
    finish(&mut script, &mut state, config).await;
    // The older round shrinks; the first result of the round in progress
    // when the second result arrived stays exact.
    assert!(
        state.input[2]["output"]
            .as_str()
            .unwrap()
            .ends_with(ELIDED_NOTE)
    );
    assert!(
        !state.input[3]["arguments"]
            .as_str()
            .unwrap()
            .contains(ELIDED_NOTE)
    );
    assert!(
        !state.input[4]["arguments"]
            .as_str()
            .unwrap()
            .contains(ELIDED_NOTE)
    );
    assert_eq!(state.input[5]["call_id"], "call-b");
    // Once the whole round is settled, its large results are previewed before
    // inference. Call identities and pending action arguments remain exact.
    assert!(
        state.input[5]["output"].as_str().unwrap().len()
            <= beale_contracts::inference::MAX_MODEL_TOOL_OUTPUT_BYTES
    );
    assert!(
        state.input[6]["output"].as_str().unwrap().len()
            <= beale_contracts::inference::MAX_MODEL_TOOL_OUTPUT_BYTES
    );
}

#[tokio::test]
async fn anthropic_results_batch_per_round_only_when_configured() {
    for (batch, messages) in [(true, 1), (false, 2)] {
        let mut script = Script::default();
        script.outcomes.push_back(completed(
            "",
            vec![call("call-a", "read", "{}"), call("call-b", "read", "{}")],
            vec![json!({"role":"assistant","content":[{"type":"tool_use","id":"call-a"}]})],
        ));
        script.outcomes.push_back(completed("Done", vec![], vec![]));
        let mut state = LoopState::new(MessageFormat::Anthropic, user());
        finish(&mut script, &mut state, LoopConfig::session(batch)).await;
        let results: Vec<_> = state.input.iter().skip(2).collect();
        assert_eq!(results.len(), messages, "batch={batch}");
        let blocks: usize = results
            .iter()
            .map(|m| m["content"].as_array().unwrap().len())
            .sum();
        assert_eq!(blocks, 2);
        // The batch is part of the durable state between the two calls.
        let between = &script.checkpoints[1];
        let Phase::Tools { batch: pending, .. } = &between.phase else {
            panic!("expected tool phase")
        };
        assert_eq!(pending.len(), usize::from(batch));
    }
}

/// A stop between the calls of one round keeps the round's provider output
/// and the results of calls that already ran, and answers the rest as not
/// run. The saved conversation then records that `call-a` executed.
#[tokio::test]
async fn stop_between_calls_keeps_executed_results_and_closes_the_rest() {
    let mut script = Script {
        stop_on_call: Some(1),
        ..Default::default()
    };
    script.outcomes.push_back(completed(
        "Checking",
        vec![
            call("call-a", "write", "{}"),
            call("call-b", "read", "{}"),
            call("call-c", "read", "{}"),
        ],
        vec![json!({"role":"assistant","content":"Checking"})],
    ));
    script
        .outcomes
        .push_back(completed("Unused", vec![], vec![]));
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let done = finish(&mut script, &mut state, LoopConfig::session(false)).await;
    assert_eq!(done.ending, Ending::Stopped);
    assert_eq!(done.answer, answers::STOPPED_ANSWER);
    assert_eq!(script.executed, ["call-a"]);
    assert_eq!(state.input.len(), 5);
    assert_eq!(state.input[1]["content"], "Checking");
    assert_eq!(state.input[2]["tool_call_id"], "call-a");
    assert_eq!(state.input[2]["content"], "write output {}");
    for (item, id) in state.input[3..].iter().zip(["call-b", "call-c"]) {
        assert_eq!(item["tool_call_id"], id);
        assert_eq!(item["content"], STOPPED_CALL_OUTPUT);
    }
    // Batched Anthropic results reach the conversation as one message.
    let mut script = Script {
        stop_on_call: Some(1),
        ..Default::default()
    };
    script.outcomes.push_back(completed(
        "",
        vec![call("call-a", "write", "{}"), call("call-b", "read", "{}")],
        vec![json!({"role":"assistant","content":[{"type":"tool_use","id":"call-a"}]})],
    ));
    script
        .outcomes
        .push_back(completed("Unused", vec![], vec![]));
    let mut state = LoopState::new(MessageFormat::Anthropic, user());
    let done = finish(&mut script, &mut state, LoopConfig::session(true)).await;
    assert_eq!(done.ending, Ending::Stopped);
    assert_eq!(state.input.len(), 3);
    let blocks = state.input[2]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["tool_use_id"], "call-a");
    assert_eq!(blocks[1]["tool_use_id"], "call-b");
    assert_eq!(blocks[1]["content"], STOPPED_CALL_OUTPUT);
}

#[tokio::test]
async fn stop_after_a_provider_step_does_not_record_it() {
    let mut script = Script {
        stop_after_infer: true,
        ..Default::default()
    };
    script
        .outcomes
        .push_back(InferOutcome::Completed(ModelStep {
            text: "Checking".into(),
            calls: vec![call("call-a", "read", "{}")],
            usage: Some(InferenceUsage {
                input_tokens: 120,
                output_tokens: 30,
                cache_read_tokens: None,
            }),
            ..Default::default()
        }));
    let mut state = LoopState::new(MessageFormat::Chat, user());
    let done = finish(&mut script, &mut state, LoopConfig::session(false)).await;
    assert_eq!(done.ending, Ending::Stopped);
    assert_eq!(script.observed, 0);
    assert!(script.executed.is_empty());
    assert_eq!(state.input, user());
    // The billed step is still reported for usage accounting.
    assert_eq!(
        script.discarded,
        [Some(InferenceUsage {
            input_tokens: 120,
            output_tokens: 30,
            cache_read_tokens: None,
        })]
    );
}

#[test]
fn version_2_worker_phases_still_deserialize() {
    let tools: Phase = serde_json::from_value(json!({"phase":"tools","calls":[{
        "call":{"id":"call-a","name":"read","arguments":"{}"},
        "review_id":"review-example","publish_id":"publish-example"}]}))
    .unwrap();
    assert!(
        matches!(tools, Phase::Tools { ref batch, prior_input_len: None, .. } if batch.is_empty())
    );
    let done: Phase = serde_json::from_value(
        json!({"phase":"done","operation_id":"operation-example","answer":"Synthetic"}),
    )
    .unwrap();
    assert_eq!(
        done,
        Phase::Done {
            operation_id: "operation-example".into(),
            answer: "Synthetic".into(),
            ending: Ending::Answer,
        }
    );
    // The leader's reconciliation reads these exact keys.
    let value = serde_json::to_value(&done).unwrap();
    assert_eq!(value["phase"], "done");
    assert_eq!(value["answer"], "Synthetic");
    assert!(
        serde_json::from_value::<Phase>(
            json!({"phase":"done","operation_id":"x","answer":"y","extra":1})
        )
        .is_err()
    );
}

#[tokio::test]
async fn coordinator_batch_answer_continues_and_survives_checkpoint_reopen() {
    let mut state = LoopState::new(MessageFormat::Responses, user());
    let mut script = Script::default();
    script
        .outcomes
        .push_back(InferOutcome::Completed(ModelStep {
            text: "Example batch complete; more work remains.".into(),
            continue_after_answer: Some("Continue the synthetic objective.".into()),
            ..Default::default()
        }));
    let config = LoopConfig::session(false);
    assert!(!step(&mut state, &config, &mut script).await.unwrap());
    assert!(matches!(state.phase, Phase::Infer { .. }));
    let mut reopened: LoopState =
        serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
    script
        .outcomes
        .push_back(completed("Example final report", vec![], vec![]));
    assert!(step(&mut reopened, &config, &mut script).await.unwrap());
    assert_eq!(script.observed, 2);
    assert!(
        reopened
            .input
            .iter()
            .any(|item| item["content"] == "Continue the synthetic objective.")
    );
}
