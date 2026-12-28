use super::*;
use beale_agent_loop::{
    AgentPorts, Checkpoint, InferOutcome, LoopState, ModelStep, PendingCall, ToolOutcome,
};
use beale_contracts::inference::{InferenceCall, InferenceUsage};
use beale_tools::Redactor;
use std::path::Path;

pub(super) struct EnginePorts<'a> {
    pub recovery: &'a recovery::Recovery,
    pub state: &'a SessionState,
    pub workspace_id: &'a str,
    pub session_id: &'a str,
    pub current_user_prompt: Option<&'a str>,
    pub provider: Provider,
    pub mode: AuthMode,
    pub active_model: &'a SessionModel,
    pub definitions: &'a [Value],
    pub catalog: &'a crate::catalog::Catalog,
    pub system: &'a str,
    pub reasoning_effort: Option<&'static str>,
    pub workspace: &'a Path,
    pub callable_plugins: &'a HashSet<String>,
    pub redactor: &'a Redactor,
    pub agent_files: &'a AgentFiles,
    pub progress: Option<mpsc::Sender<SessionStreamEvent>>,
    pub stop: Option<watch::Receiver<bool>>,
    pub goal_active: bool,
    pub next_turn_number: i64,
    pub started: Instant,
    pub elapsed_before_ms: u64,
    pub openai_connection: OpenAiConnection,
    pub goal_signal: Option<beale_goals::Signal>,
    pub tool_rows: Vec<ToolCallRow>,
    pub reasoning_rows: Vec<ReasoningSummaryRow>,
    pub commentary_rows: Vec<CommentaryRow>,
    pub model_usage: Vec<ModelUsageRow>,
    pub segment_index: u32,
    pub call_started: Instant,
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(i64::MAX as u128) as i64
        })
}

fn elapsed_ms(since: Instant) -> i64 {
    since.elapsed().as_millis().min(i64::MAX as u128) as i64
}

impl EnginePorts<'_> {
    async fn provider_safeguard_progress(&self) {
        if let Some(tx) = &self.progress {
            let mut event = self.event(SessionStreamKind::Recovering);
            event.text = "Provider safeguard: reassessing context and authorized scope; a repeated safeguard pauses this turn.".into();
            event.segment_index = self.segment_index;
            let _ = tx.send(event).await;
        }
    }
    pub(super) fn snapshot(&self, state: &LoopState) -> recovery::Snapshot {
        recovery::Snapshot {
            state: state.clone(),
            tools: self.tool_rows.clone(),
            reasoning: self.reasoning_rows.clone(),
            commentary: self.commentary_rows.clone(),
            usage: self.model_usage.clone(),
            segment: self.segment_index,
            elapsed_ms: self
                .elapsed_before_ms
                .saturating_add(elapsed_ms(self.started) as u64),
            goal: self.encoded_goal(),
        }
    }
    fn encoded_goal(&self) -> Option<String> {
        self.goal_signal.as_ref().map(|signal| match signal {
            beale_goals::Signal::Achieved => "achieved".into(),
            beale_goals::Signal::Continue => "continue".into(),
            beale_goals::Signal::Waiting(reason) => format!("waiting:{reason}"),
        })
    }
    pub(super) fn restore(&mut self, snapshot: recovery::Snapshot) {
        self.tool_rows = snapshot.tools;
        self.reasoning_rows = snapshot.reasoning;
        self.commentary_rows = snapshot.commentary;
        self.model_usage = snapshot.usage;
        self.segment_index = snapshot.segment;
        self.elapsed_before_ms = snapshot.elapsed_ms;
        self.started = Instant::now();
        self.goal_signal = snapshot.goal.and_then(|signal| match signal.as_str() {
            "achieved" => Some(beale_goals::Signal::Achieved),
            "continue" => Some(beale_goals::Signal::Continue),
            value => value
                .strip_prefix("waiting:")
                .map(|v| beale_goals::Signal::Waiting(v.into())),
        });
    }

    /// Records one completed provider call's usage and streams the update.
    async fn record_usage(&mut self, step: &ModelStep) {
        let node = self.active_model.node_id.clone();
        self.model_usage.push(ModelUsageRow {
            agent_id: node.clone(),
            role: node.clone(),
            provider: self.active_model.provider,
            method: self.active_model.method,
            model: self.active_model.model.clone(),
            input_tokens: step.usage.as_ref().map(|usage| usage.input_tokens as i64),
            output_tokens: step.usage.as_ref().map(|usage| usage.output_tokens as i64),
            cache_read_tokens: step
                .usage
                .as_ref()
                .and_then(|usage| usage.cache_read_tokens.map(|count| count as i64)),
            work_elapsed_ms: Some(
                elapsed_ms(self.started)
                    .saturating_add(self.elapsed_before_ms.min(i64::MAX as u64) as i64)
                    .min(86_400_000),
            ),
            duration_ms: elapsed_ms(self.call_started),
            observed_at_ms: unix_now_ms(),
        });
        if let Some(tx) = &self.progress
            && let Some(item) = self.model_usage.last()
        {
            let mut event = usage_update(item, &node);
            event.turn_number = self.next_turn_number as u64;
            let _ = tx.send(event).await;
        }
    }

    fn event(&self, kind: SessionStreamKind) -> SessionStreamEvent {
        SessionStreamEvent {
            sleep: None,
            finding_score: None,
            turn_number: self.next_turn_number as u64,
            kind: kind as i32,
            text: String::new(),
            tool: None,
            detail: None,
            segment_index: 0,
            agent_role: self.active_model.node_id.clone(),
            tool_detail: None,
            usage_delta: None,
            subagent_id: String::new(),
            subagent: None,
        }
    }

    fn summary(&self, name: &str, args: &Value) -> String {
        tool_summary(self.state, self.workspace_id, self.session_id, name, args)
    }
}

impl AgentPorts for EnginePorts<'_> {
    async fn infer(
        &mut self,
        input: &[Value],
        context_usage: Option<beale_contracts::inference::ContextUsage>,
        operation_id: &str,
        retry: bool,
    ) -> anyhow::Result<InferOutcome> {
        let limit = crate::time_limit::get(&self.state.db, self.session_id)?;
        if limit.is_some_and(|limit| limit.hard(crate::time_limit::now_ms())) {
            return Ok(InferOutcome::Stopped);
        }
        if let Some(saved) = self.recovery.inference(operation_id)? {
            self.segment_index = self.segment_index.saturating_add(17);
            if matches!(saved, InferOutcome::Safeguard) {
                self.provider_safeguard_progress().await;
            }
            return Ok(saved);
        }
        if retry && let Some(tx) = &self.progress {
            let mut event = self.event(SessionStreamKind::Recovering);
            event.text = "Recovery: waiting for the provider; saved work is retained.".into();
            event.segment_index = self.segment_index;
            let _ = tx.send(event).await;
        }
        // An abandoned partial response must never be concatenated with a
        // later attempt's answer or reasoning.
        self.segment_index = self.segment_index.saturating_add(17);
        let segment_index = self.segment_index;
        let (provider_tx, forward) = if let Some(client_tx) = self.progress.clone() {
            let (provider_tx, mut provider_rx) = mpsc::channel::<ProviderProgress>(32);
            let stream_role = self.active_model.node_id.clone();
            let turn_number = self.next_turn_number as u64;
            let forward = tokio::spawn(async move {
                let mut reasoning_segments = std::collections::BTreeMap::new();
                while let Some(update) = provider_rx.recv().await {
                    let (kind, text, item_segment) = match update {
                        ProviderProgress::MessageDelta(text) => {
                            (SessionStreamKind::MessageDelta, text, segment_index)
                        }
                        ProviderProgress::ReasoningDelta(text, key) => {
                            let next = reasoning_segments.len() as u32 + 1;
                            let part = *reasoning_segments.entry(key).or_insert(next);
                            (
                                SessionStreamKind::ReasoningDelta,
                                text,
                                segment_index.saturating_add(part),
                            )
                        }
                    };
                    if client_tx
                        .send(SessionStreamEvent {
                            sleep: None,
                            finding_score: None,
                            turn_number,
                            kind: kind as i32,
                            text,
                            tool: None,
                            detail: None,
                            segment_index: item_segment,
                            agent_role: stream_role.clone(),
                            tool_detail: None,
                            usage_delta: None,
                            subagent_id: String::new(),
                            subagent: None,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
            (Some(provider_tx), Some(forward))
        } else {
            (None, None)
        };
        self.call_started = Instant::now();
        let state = self.state;
        let provider = self.provider;
        let mode = self.mode;

        let soft_limit = limit.is_some_and(|limit| limit.soft(crate::time_limit::now_ms()));
        // Retained loop state may contain an older system prompt. Always send
        // current host guidance instead of letting recovery restore its authority.
        let instructions = if soft_limit && provider != Provider::OpenAi {
            format!("{}\n\n{}", self.system, crate::time_limit::SOFT_NOTICE)
        } else {
            self.system.to_owned()
        };
        let updated_input = crate::system_prompt::inference_input(
            input,
            provider == Provider::OpenAi,
            &instructions,
        );
        let loaded = crate::catalog::loaded(
            self.tool_rows
                .iter()
                .filter(|row| !row.is_error)
                .map(|row| (row.name.as_str(), row.output.as_str())),
        );
        let definitions = self.catalog.visible(self.definitions, &loaded);
        let step_request = ToolStepRequest {
            response_schema: None,
            context_usage,
            model: &self.active_model.model,
            input: &updated_input,
            tools: &definitions,
            instructions: (provider == Provider::OpenAi && soft_limit)
                .then_some(crate::time_limit::SOFT_NOTICE),
            reasoning_effort: self.reasoning_effort,
            workspace_root: Some(self.workspace),
            research_mode: state.db.registered_workspace_mode(self.workspace_id)?,
        };
        let connection = &mut self.openai_connection;
        let call = async {
            if provider == Provider::OpenAi {
                state
                    .provider
                    .openai_tool_step(
                        mode,
                        step_request,
                        &state.credentials,
                        provider_tx.as_ref(),
                        connection,
                    )
                    .await
            } else {
                state
                    .provider
                    .tool_step(
                        provider,
                        mode,
                        step_request,
                        &state.credentials,
                        provider_tx.as_ref(),
                    )
                    .await
            }
        };

        let step = until_stopped(call, &mut self.stop).await;
        drop(provider_tx);
        if let Some(forward) = forward {
            let _ = forward.await;
        }
        let outcome = match step {
            None => InferOutcome::Stopped,
            Some(Err(error)) if beale_providers::provider_error_safeguard(&error) => {
                InferOutcome::Safeguard
            }
            Some(Err(error)) => {
                beale_host_log::error!("session provider turn failed: {error:#}");
                InferOutcome::Failed {
                    retryable: provider_error_retryable(&error),
                    message: provider_error_message(provider, mode, &error),
                }
            }
            Some(Ok(step)) if step.compacted_input.is_some() => InferOutcome::Compacted {
                input: step.compacted_input.unwrap_or_default(),
                usage: step
                    .usage
                    .map(|usage| beale_contracts::inference::InferenceUsage {
                        input_tokens: usage.input_tokens,
                        output_tokens: usage.output_tokens,
                        cache_read_tokens: usage.cache_read_tokens,
                    }),
            },
            Some(Ok(step)) => InferOutcome::Completed(ModelStep {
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
            }),
        };
        self.recovery.save_inference(operation_id, &outcome)?;
        if matches!(outcome, InferOutcome::Safeguard) {
            self.provider_safeguard_progress().await;
        }
        Ok(outcome)
    }

    async fn observe_step(&mut self, _state: &LoopState, step: &ModelStep) -> anyhow::Result<()> {
        self.record_usage(step).await;
        let node = self.active_model.node_id.clone();
        for summary in &step.reasoning_summaries {
            if summary.trim().is_empty() {
                continue;
            }
            self.reasoning_rows.push(ReasoningSummaryRow {
                turn_number: self.next_turn_number,
                ordinal: self.reasoning_rows.len() as i64,
                after_tool_count: self.tool_rows.len() as i64,
                text: summary.clone(),
                agent_role: node.clone(),
            });
        }
        // Text alongside tool calls is commentary; without calls it is the answer.
        if !step.calls.is_empty() && !step.text.trim().is_empty() {
            self.commentary_rows.push(CommentaryRow {
                turn_number: self.next_turn_number,
                ordinal: self.commentary_rows.len() as i64,
                after_tool_count: self.tool_rows.len() as i64,
                text: step.text.clone(),
                agent_role: node,
            });
        }
        Ok(())
    }

    async fn observe_discarded_step(
        &mut self,
        _state: &LoopState,
        step: &ModelStep,
    ) -> anyhow::Result<()> {
        // The step's text and calls are discarded, but the call was billed.
        self.record_usage(step).await;
        Ok(())
    }

    async fn recover_tool(
        &mut self,
        state: &LoopState,
        pending: &PendingCall,
    ) -> anyhow::Result<Option<ToolOutcome>> {
        let Some(receipt) = self.recovery.tool_receipt(pending)? else {
            return Ok(None);
        };
        let mut saved = self.snapshot(state);
        saved.tools.push(receipt.row);
        saved.goal = receipt.goal;
        saved.elapsed_ms = receipt.elapsed_ms;
        self.restore(saved);
        Ok(Some(ToolOutcome {
            model_output: receipt.output,
            review_unavailable: receipt.review_unavailable,
            operations: Vec::new(),
        }))
    }

    async fn run_tool(
        &mut self,
        state: &LoopState,
        pending: &PendingCall,
        _arguments: Option<&Value>,
    ) -> anyhow::Result<ToolOutcome> {
        if let Some(receipt) = self.recovery.tool_receipt(pending)? {
            let mut saved = self.snapshot(state);
            saved.tools.push(receipt.row);
            saved.goal = receipt.goal;
            saved.elapsed_ms = receipt.elapsed_ms;
            self.restore(saved);
            return Ok(ToolOutcome {
                model_output: receipt.output,
                review_unavailable: receipt.review_unavailable,
                operations: Vec::new(),
            });
        }
        let call = &pending.call;
        let args: Result<Value, serde_json::Error> = serde_json::from_str(&call.arguments);
        let id = pending.publish_id.clone();
        let summary = self.summary(&call.name, args.as_ref().unwrap_or(&Value::Null));
        if let Some(tx) = &self.progress {
            let mut event = self.event(SessionStreamKind::ToolStarted);
            event.tool = Some(SessionToolSummary {
                id: id.clone(),
                name: call.name.clone(),
                summary: summary.clone(),
                is_error: false,
                agent_role: self.active_model.node_id.clone(),
            });
            event.tool_detail = Some(SessionToolDetailPage {
                id: id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                output: String::new(),
                offset: 0,
                next_offset: 0,
                total_bytes: 0,
                is_error: false,
            });
            let _ = tx.send(event).await;
        }
        let mutation_lock = crate::mutation_lock(self.state, self.session_id).await;
        let runtime = tool_runtime::ToolRuntime {
            #[cfg(feature = "surfaces")]
            surface_assignment: None,
            question_assignment: None,
            state: self.state,
            workspace_id: self.workspace_id,
            session_id: self.session_id,
            current_user_prompt: self.current_user_prompt,
            agent_id: self.active_model.node_id.as_str(),
            agent_role: &self.active_model.node_id,
            workspace: self.workspace,
            review: tool_runtime::ReviewTarget {
                provider: self.provider,
                mode: self.mode,
                model: &self.active_model.model,
            },
            review_history: &self.tool_rows,
            definitions: self.definitions,
            callable_plugins: self.callable_plugins,
            redactor: self.redactor,
            mutation_lock: Some(&mutation_lock),
            progress: self.progress.as_ref(),
        };
        let gate = runtime
            .gate(&id, &call.name, args.as_ref().ok(), &mut self.stop)
            .await;
        // Human questions are replayable reads of a durable answer, not effects.
        // Keep the effect-intent boundary after the wait so restart can resume it.
        let question = if matches!(&gate, tool_runtime::Gate::Run(_))
            && call.name == beale_contracts::questions::TOOL
        {
            match args.as_ref() {
                Ok(arguments) => Some(
                    crate::questions::ask(
                        self.state,
                        &crate::questions::Owner {
                            workspace: self.workspace_id,
                            session: self.session_id,
                            agent: &self.active_model.node_id,
                            role: &self.active_model.node_id,
                            operation: &id,
                            assignment: None,
                        },
                        arguments.clone(),
                    )
                    .await,
                ),
                Err(_) => None,
            }
        } else {
            None
        };
        anyhow::ensure!(
            self.recovery.begin_tool(pending)?.is_none(),
            "tool execution ownership changed"
        );
        let mut review_unavailable = false;
        let (output, is_error) = match gate {
            tool_runtime::Gate::Run(approval) => match (args, question) {
                (_, Some(Ok(output))) => (output, false),
                (_, Some(Err(error))) => (format!("User question unavailable: {error}"), true),
                (Ok(args), _) if call.name == crate::catalog::LOAD => {
                    match self.catalog.load(self.state, self.workspace_id, self.session_id, false, args).await {
                        Ok(output) => (output, false),
                        Err(_) => ("Unable to load the selected plugin or feature. Check the catalog ID and availability.".into(), true),
                    }
                }
                (Ok(args), _) if call.name == beale_goals::TOOL_NAME && self.goal_active => {
                    if self.goal_signal.is_some() {
                        (
                            "Goal status was already recorded for this turn.".to_owned(),
                            true,
                        )
                    } else {
                        match beale_goals::parse_signal(&args) {
                            Ok(signal) => {
                                self.goal_signal = Some(signal);
                                ("Goal status recorded.".to_owned(), false)
                            }
                            Err(error) => (format!("Invalid goal status: {error}"), true),
                        }
                    }
                }
                (args, _) => {
                    let result = runtime
                        .execute(
                            &id,
                            &call.name,
                            args,
                            approval,
                            &self.tool_rows,
                            &mut self.stop,
                        )
                        .await;
                    review_unavailable = result.review_unavailable;
                    (result.output, result.is_error)
                }
            },
            blocked => {
                let result = blocked.blocked().unwrap_or_else(|| {
                    tool_runtime::ToolResult::error("Tool was not run.".to_owned())
                });
                review_unavailable = result.review_unavailable;
                (result.output, result.is_error)
            }
        };
        self.tool_rows.push(ToolCallRow {
            id: id.clone(),
            turn_number: self.next_turn_number,
            ordinal: self.tool_rows.len() as i64,
            name: call.name.clone(),
            summary,
            arguments: call.arguments.clone(),
            output: output.clone(),
            is_error,
            agent_role: self.active_model.node_id.clone(),
            created_at_ms: tool_runtime::unix_ms(),
        });
        let outcome = ToolOutcome {
            model_output: model_tool_preview(&call.name, &id, &output, is_error, self.agent_files),
            review_unavailable,
            operations: Vec::new(),
        };
        self.recovery.finish_tool(
            pending,
            &recovery::ToolReceipt {
                row: self
                    .tool_rows
                    .last()
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("missing tool row"))?,
                goal: self.encoded_goal(),
                elapsed_ms: self
                    .elapsed_before_ms
                    .saturating_add(elapsed_ms(self.started) as u64),
                output: outcome.model_output.clone(),
                review_unavailable,
            },
        )?;
        if let Some(tx) = &self.progress {
            let mut event = self.event(SessionStreamKind::ToolFinished);
            event.tool = Some(SessionToolSummary {
                id: id.clone(),
                name: call.name.clone(),
                summary: self
                    .tool_rows
                    .last()
                    .map_or_else(String::new, |row| row.summary.clone()),
                is_error,
                agent_role: self.active_model.node_id.clone(),
            });
            let first_page = page(&output, 0, TOOL_PAGE_BYTES);
            event.tool_detail = Some(SessionToolDetailPage {
                id: id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                output: first_page
                    .as_ref()
                    .map_or_else(|_| String::new(), |(first, _)| first.clone()),
                offset: 0,
                next_offset: first_page.as_ref().map_or(0, |(_, next)| *next as u64),
                total_bytes: output.len() as u64,
                is_error,
            });
            let _ = tx.send(event).await;
        }
        Ok(outcome)
    }

    async fn checkpoint(
        &mut self,
        state: &LoopState,
        _point: Checkpoint<'_>,
    ) -> anyhow::Result<()> {
        self.recovery.save(&self.snapshot(state))
    }

    fn stop_requested(&mut self) -> bool {
        stop_requested(&self.stop)
    }

    fn yield_requested(&mut self) -> anyhow::Result<bool> {
        Ok(false)
    }
}
