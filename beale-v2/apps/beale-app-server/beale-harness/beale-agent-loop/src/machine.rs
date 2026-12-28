//! The resumable agent round loop. Each [`step`] makes one transition: a
//! provider attempt, a tool call, or ending the turn. Hosts supply provider
//! access, tool execution, persistence, and stop/yield signals through
//! [`AgentPorts`]; the loop owns the shared policy.
use crate::{answers, policy::*};
#[cfg(test)]
use beale_contracts::inference::MessageFormat;
use beale_contracts::inference::{InferenceCall, InferenceUsage};
use serde_json::{Value, json};
use std::{future::Future, time::Duration};
use uuid::Uuid;

pub use beale_contracts::agent_state::{Ending, LoopState, PendingCall, Phase};

/// Behavior that differs between hosts. The presets reproduce each host's
/// established behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopConfig {
    pub retry: RetryPolicy,
    /// Apply the recovering retry limits once tools have run.
    pub recovery_after_activity: bool,
    /// Replay repeated provider call IDs instead of running them again.
    pub dedupe: bool,
    /// Pause the turn after this many executed and replayed calls.
    pub max_tool_activity: Option<u32>,
    /// Send Anthropic tool results as one message per round.
    pub batch_results: bool,
    /// Add the answer text to the conversation when the provider supplies
    /// no continuation items.
    pub assistant_text_fallback: bool,
    /// After tools ran, save an interrupted answer when the provider cannot
    /// finish, rather than failing the turn.
    pub interrupt_after_activity: bool,
    /// Treat a final step with neither text nor tool calls as a provider
    /// failure before tools ran, or as an interrupted answer after.
    pub reject_empty_answer: bool,
    /// Serialized conversation size above which the oldest tool content is
    /// elided after each tool result. Assigned workers ship their whole
    /// conversation in bounded checkpoint and inference documents.
    pub context_budget: Option<usize>,
}

impl LoopConfig {
    pub fn session(batch_results: bool) -> Self {
        Self {
            retry: RetryPolicy {
                attempts: u32::MAX,
                recovering_attempts: u32::MAX,
                retry_any_error_while_recovering: false,
                retry_empty_while_recovering: true,
                delay: Duration::from_millis(500),
            },
            recovery_after_activity: false,
            dedupe: true,
            max_tool_activity: None,
            batch_results,
            assistant_text_fallback: false,
            interrupt_after_activity: true,
            reject_empty_answer: true,
            context_budget: None,
        }
    }
}

/// One provider step.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelStep {
    #[serde(default)]
    pub continue_after_answer: Option<String>,
    pub text: String,
    pub calls: Vec<InferenceCall>,
    pub continuation: Vec<Value>,
    pub reasoning_summaries: Vec<String>,
    pub usage: Option<InferenceUsage>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum InferOutcome {
    Compacted {
        input: Vec<Value>,
        usage: Option<InferenceUsage>,
    },
    Completed(ModelStep),
    /// Explicit provider safeguard, separate from transport failures or review.
    Safeguard,
    Failed {
        retryable: bool,
        message: String,
    },
    Stopped,
}

/// The known result of one tool call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolOutcome {
    /// The result text given back to the model.
    pub model_output: String,
    pub review_unavailable: bool,
    /// Host operation IDs to acknowledge once the result is durable.
    pub operations: Vec<String>,
}

/// The transition a host may persist.
#[derive(Debug)]
pub enum Checkpoint<'a> {
    /// A provider attempt was applied.
    Inference { operation_id: &'a str },
    /// A call was executed (`Some`) or replayed (`None`).
    Call {
        call: &'a PendingCall,
        outcome: Option<&'a ToolOutcome>,
    },
    /// The turn ended without executing a call or provider attempt.
    Transition,
}

/// Host capabilities used by the loop.
pub trait AgentPorts: Send {
    /// One provider attempt. `retry` is set when it repeats a failed or empty
    /// attempt of the same step.
    fn infer(
        &mut self,
        input: &[Value],
        context_usage: Option<beale_contracts::inference::ContextUsage>,
        operation_id: &str,
        retry: bool,
    ) -> impl Future<Output = anyhow::Result<InferOutcome>> + Send;

    /// Observes a completed step before it changes the conversation.
    fn observe_step(
        &mut self,
        state: &LoopState,
        step: &ModelStep,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;

    /// Observes a completed step whose output the loop discards: a step that
    /// a stop overtook, or an empty step that is retried. The provider still
    /// billed it, so hosts that account usage record the step's usage here.
    fn observe_discarded_step(
        &mut self,
        state: &LoopState,
        step: &ModelStep,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = (state, step);
        std::future::ready(Ok(()))
    }

    /// Runs one call. An error means its outcome is uncertain; the loop stops
    /// without recording a result.
    fn run_tool(
        &mut self,
        state: &LoopState,
        call: &PendingCall,
        arguments: Option<&Value>,
    ) -> impl Future<Output = anyhow::Result<ToolOutcome>> + Send;

    /// Recover an already dispatched call before applying Stop. This must not
    /// start a new effect. Unknown dispatched work must return an error, not
    /// `None`; otherwise Stop could incorrectly describe it as never run.
    fn recover_tool(
        &mut self,
        state: &LoopState,
        call: &PendingCall,
    ) -> impl Future<Output = anyhow::Result<Option<ToolOutcome>>> + Send {
        let _ = (state, call);
        std::future::ready(Ok(None))
    }

    /// Called after every transition is applied to `state`.
    fn checkpoint(
        &mut self,
        state: &LoopState,
        point: Checkpoint<'_>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;

    fn stop_requested(&mut self) -> bool;

    /// Whether the agent must end its turn so a child can use its slot.
    fn yield_requested(&mut self) -> anyhow::Result<bool>;
}

#[derive(Debug)]
pub enum LoopError {
    /// The provider failed before any tool ran.
    Provider { message: String },
    /// The provider failed after tools ran, and this host does not save an
    /// interrupted answer.
    ProviderExhausted { message: String },
    /// The provider returned an out-of-bounds tool call before any tool ran.
    InvalidCall,
    /// A host port failed. For a tool call the outcome is uncertain.
    Port(anyhow::Error),
}

impl std::fmt::Display for LoopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Provider { message } => write!(f, "provider step failed: {message}"),
            Self::ProviderExhausted { message } => {
                write!(f, "provider recovery exhausted: {message}")
            }
            Self::InvalidCall => f.write_str("provider returned an invalid tool call"),
            Self::Port(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for LoopError {}

impl From<anyhow::Error> for LoopError {
    fn from(error: anyhow::Error) -> Self {
        Self::Port(error)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub operation_id: String,
    pub answer: String,
    pub ending: Ending,
}

/// Runs steps until the turn is done.
pub async fn run<P: AgentPorts>(
    state: &mut LoopState,
    config: &LoopConfig,
    ports: &mut P,
) -> Result<Finished, LoopError> {
    loop {
        if let Phase::Done {
            operation_id,
            answer,
            ending,
        } = &state.phase
        {
            return Ok(Finished {
                operation_id: operation_id.clone(),
                answer: answer.clone(),
                ending: *ending,
            });
        }
        step(state, config, ports).await?;
    }
}

/// Makes one transition. Returns `true` once the turn is done.
pub async fn step<P: AgentPorts>(
    state: &mut LoopState,
    config: &LoopConfig,
    ports: &mut P,
) -> Result<bool, LoopError> {
    match &state.phase {
        Phase::Done { .. } => Ok(true),
        Phase::Infer { operation_id } => {
            let operation_id = operation_id.clone();
            infer_step(state, config, ports, &operation_id).await
        }
        Phase::Tools { .. } => tool_step(state, config, ports).await,
    }
}

async fn infer_step<P: AgentPorts>(
    state: &mut LoopState,
    config: &LoopConfig,
    ports: &mut P,
    operation_id: &str,
) -> Result<bool, LoopError> {
    if beale_contracts::inference::bound_tool_outputs(&mut state.input) {
        state.context_usage = None;
        ports.checkpoint(state, Checkpoint::Transition).await?;
    }
    if config
        .max_tool_activity
        .is_some_and(|max| state.executed_calls.saturating_add(state.replayed_calls) >= max)
    {
        state.finish(Ending::Safeguard, answers::SAFEGUARD_ANSWER.into());
        ports.checkpoint(state, Checkpoint::Transition).await?;
        return Ok(true);
    }
    if ports.stop_requested() {
        state.finish(Ending::Stopped, answers::STOPPED_ANSWER.into());
        ports.checkpoint(state, Checkpoint::Transition).await?;
        return Ok(true);
    }
    let recovering = config.recovery_after_activity && state.executed_calls > 0;
    let retry = state.provider_failures > 0;
    match ports
        .infer(&state.input, state.context_usage, operation_id, retry)
        .await?
    {
        InferOutcome::Compacted { input, usage } => {
            let valid = state.format == beale_contracts::inference::MessageFormat::Responses
                && input.first().is_some_and(|item| {
                    item["type"] == "compaction"
                        && item["encrypted_content"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty())
                });
            if !valid || state.context_compactions >= 8 {
                let message = "Provider context compaction did not produce a usable conversation.";
                if state.executed_calls == 0 {
                    return Err(LoopError::Provider {
                        message: message.into(),
                    });
                }
                if !config.interrupt_after_activity {
                    return Err(LoopError::ProviderExhausted {
                        message: message.into(),
                    });
                }
                state.finish(Ending::Interrupted, answers::interrupted(message));
            } else {
                ports
                    .observe_step(
                        state,
                        &ModelStep {
                            usage,
                            ..Default::default()
                        },
                    )
                    .await?;
                state.input = input;
                state.context_usage = None;
                state.context_compactions += 1;
                state.provider_failures = 0;
                state.phase = Phase::Infer {
                    operation_id: Uuid::new_v4().to_string(),
                };
            }
        }
        InferOutcome::Stopped => {
            state.finish(Ending::Stopped, answers::STOPPED_ANSWER.into());
        }
        InferOutcome::Safeguard => {
            if ports.stop_requested() {
                state.finish(Ending::Stopped, answers::STOPPED_ANSWER.into());
            } else if state.safeguard_recoveries > 0 {
                state.finish(
                    Ending::Interrupted,
                    answers::interrupted(answers::PROVIDER_SAFEGUARD_DETAIL),
                );
            } else {
                state.safeguard_recoveries = 1;
                state.provider_failures = 0;
                state.input.push(json!({
                    "role": "user",
                    "content": answers::PROVIDER_SAFEGUARD_NOTICE,
                }));
                state.phase = Phase::Infer {
                    operation_id: Uuid::new_v4().to_string(),
                };
            }
        }
        InferOutcome::Failed { retryable, message } => {
            state.provider_failures = state.provider_failures.saturating_add(1);
            if config
                .retry
                .retry_error(state.provider_failures, retryable, recovering)
            {
                return retry_step(state, config, ports, operation_id).await;
            }
            if state.executed_calls == 0 {
                return Err(LoopError::Provider { message });
            }
            if !config.interrupt_after_activity {
                return Err(LoopError::ProviderExhausted { message });
            }
            state.finish(Ending::Interrupted, answers::interrupted(&message));
        }
        InferOutcome::Completed(step) => {
            let empty = step.calls.is_empty() && step.text.trim().is_empty();
            if empty
                && config
                    .retry
                    .retry_empty(state.provider_failures.saturating_add(1), recovering)
            {
                ports.observe_discarded_step(state, &step).await?;
                state.provider_failures = state.provider_failures.saturating_add(1);
                return retry_step(state, config, ports, operation_id).await;
            }
            if ports.stop_requested() {
                ports.observe_discarded_step(state, &step).await?;
                state.finish(Ending::Stopped, answers::STOPPED_ANSWER.into());
            } else {
                state.provider_failures = 0;
                ports.observe_step(state, &step).await?;
                let prior_input_len = state.input.len();
                if config.assistant_text_fallback
                    && step.continuation.is_empty()
                    && !step.text.is_empty()
                {
                    state
                        .input
                        .push(json!({"role":"assistant","content":step.text}));
                } else {
                    state.input.extend(step.continuation);
                }
                state.context_compactions = 0;
                state.context_usage =
                    step.usage
                        .as_ref()
                        .map(|usage| beale_contracts::inference::ContextUsage {
                            tokens: usage.input_tokens.saturating_add(usage.output_tokens),
                            estimated_tokens: beale_contracts::inference::estimate_context_tokens(
                                &state.input,
                            ),
                        });
                if step.calls.is_empty() {
                    if config.reject_empty_answer && step.text.trim().is_empty() {
                        if state.executed_calls == 0 {
                            return Err(LoopError::Provider {
                                message: answers::EMPTY_STEP_MESSAGE.into(),
                            });
                        }
                        if !config.interrupt_after_activity {
                            return Err(LoopError::ProviderExhausted {
                                message: answers::EMPTY_ANSWER_DETAIL.into(),
                            });
                        }
                        state.finish(
                            Ending::Interrupted,
                            answers::interrupted(answers::EMPTY_ANSWER_DETAIL),
                        );
                    } else if let Some(notice) = step.continue_after_answer {
                        state
                            .input
                            .push(json!({"role":if state.format == beale_contracts::inference::MessageFormat::Responses { "developer" } else { "user" },"content":notice}));
                        state.phase = Phase::Infer {
                            operation_id: Uuid::new_v4().to_string(),
                        };
                    } else {
                        state.finish(Ending::Answer, step.text);
                    }
                } else if !step.calls.iter().all(call_within_bounds) {
                    // Reject the round before it is checkpointed. A pending
                    // call outside these bounds cannot be saved by a runner
                    // journal, and replaying the same inference would only
                    // reproduce it.
                    state.input.truncate(prior_input_len);
                    if state.executed_calls == 0 {
                        return Err(LoopError::InvalidCall);
                    }
                    state.finish(
                        Ending::Interrupted,
                        answers::interrupted(answers::INVALID_CALL_DETAIL),
                    );
                } else {
                    state.phase = Phase::Tools {
                        calls: step.calls.into_iter().map(PendingCall::new).collect(),
                        batch: Vec::new(),
                        prior_input_len: Some(prior_input_len),
                    };
                }
            }
        }
    }
    ports
        .checkpoint(state, Checkpoint::Inference { operation_id })
        .await?;
    Ok(matches!(state.phase, Phase::Done { .. }))
}

async fn retry_step<P: AgentPorts>(
    state: &mut LoopState,
    config: &LoopConfig,
    ports: &mut P,
    operation_id: &str,
) -> Result<bool, LoopError> {
    state.phase = Phase::Infer {
        operation_id: Uuid::new_v4().to_string(),
    };
    ports
        .checkpoint(state, Checkpoint::Inference { operation_id })
        .await?;
    if !config.retry.delay.is_zero() {
        // Retain the exact conversation through an outage. Bound the delay,
        // not the number of transient failures, and keep Stop responsive.
        let delay = config
            .retry
            .delay
            .saturating_mul(1u32 << state.provider_failures.saturating_sub(1).min(6))
            .min(Duration::from_secs(30));
        let deadline = tokio::time::Instant::now() + delay;
        while tokio::time::Instant::now() < deadline {
            if ports.stop_requested() {
                break;
            }
            tokio::time::sleep_until(
                deadline.min(tokio::time::Instant::now() + Duration::from_millis(100)),
            )
            .await;
        }
    }
    Ok(false)
}

async fn tool_step<P: AgentPorts>(
    state: &mut LoopState,
    config: &LoopConfig,
    ports: &mut P,
) -> Result<bool, LoopError> {
    let Phase::Tools { calls, .. } = &state.phase else {
        return Err(LoopError::Port(anyhow::anyhow!("not in a tool phase")));
    };
    let pending = calls
        .first()
        .cloned()
        .ok_or_else(|| LoopError::Port(anyhow::anyhow!("tool phase has no pending call")))?;
    let recovered = ports.recover_tool(state, &pending).await?;
    if recovered.is_none() && ports.stop_requested() {
        // Keep the round's provider output and every result already given,
        // and answer the calls that will not run. A saved conversation then
        // records exactly which calls executed before the stop.
        close_remaining_calls(state, config, STOPPED_CALL_OUTPUT);
        end_round(state, Ending::Stopped, answers::STOPPED_ANSWER.into());
        ports.checkpoint(state, Checkpoint::Transition).await?;
        return Ok(true);
    }
    if recovered.is_none() && ports.yield_requested()? {
        close_remaining_calls(state, config, "Tool was not run because the agent yielded.");
        end_round(state, Ending::Yielded, answers::DELEGATION_ANSWER.into());
        ports.checkpoint(state, Checkpoint::Transition).await?;
        return Ok(true);
    }
    if !call_within_bounds(&pending.call) {
        if state.executed_calls == 0 {
            return Err(LoopError::InvalidCall);
        }
        end_round(
            state,
            Ending::Interrupted,
            answers::interrupted(answers::INVALID_CALL_DETAIL),
        );
        ports.checkpoint(state, Checkpoint::Transition).await?;
        return Ok(true);
    }
    let (arguments, canonical) = canonical_arguments(&pending.call.arguments);
    if config.dedupe {
        match replay(&state.completed, &pending.call, &canonical) {
            Replay::Reuse(output) => {
                let output = output.to_owned();
                append_result(state, config, &pending.call.id, &output);
                state.replayed_calls = state.replayed_calls.saturating_add(1);
                advance(state);
                ports
                    .checkpoint(
                        state,
                        Checkpoint::Call {
                            call: &pending,
                            outcome: None,
                        },
                    )
                    .await?;
                return Ok(false);
            }
            Replay::Conflict => {
                end_round(
                    state,
                    Ending::Interrupted,
                    answers::interrupted(answers::REUSED_CALL_DETAIL),
                );
                ports.checkpoint(state, Checkpoint::Transition).await?;
                return Ok(true);
            }
            Replay::Execute => {}
        }
    }
    let outcome = match recovered {
        Some(outcome) => outcome,
        None => ports.run_tool(state, &pending, arguments.as_ref()).await?,
    };
    append_result(state, config, &pending.call.id, &outcome.model_output);
    state.executed_calls = state.executed_calls.saturating_add(1);
    if config.dedupe {
        state.completed.insert(
            pending.call.id.clone(),
            CompletedCall {
                name: pending.call.name.clone(),
                arguments: canonical,
                output: outcome.model_output.clone(),
            },
        );
    }
    if ports.yield_requested()? {
        end_round(state, Ending::Yielded, answers::DELEGATION_ANSWER.into());
    } else if outcome.review_unavailable {
        end_round(
            state,
            Ending::ReviewUnavailable,
            answers::review_unavailable(&outcome.model_output),
        );
    } else {
        advance(state);
    }
    ports
        .checkpoint(
            state,
            Checkpoint::Call {
                call: &pending,
                outcome: Some(&outcome),
            },
        )
        .await?;
    Ok(matches!(state.phase, Phase::Done { .. }))
}

fn append_result(state: &mut LoopState, config: &LoopConfig, call_id: &str, output: &str) {
    let format = state.format;
    if let Phase::Tools { batch, .. } = &mut state.phase {
        append_tool_result(
            format,
            config.batch_results,
            &mut state.input,
            batch,
            call_id,
            output,
        );
    }
    if let Some(budget) = config.context_budget {
        // Keep this round exact (its provider output and every result so
        // far); older rounds shrink first.
        let keep = match &state.phase {
            Phase::Tools {
                prior_input_len: Some(start),
                ..
            } => state.input.len().saturating_sub(*start).max(1),
            _ => 1,
        };
        compact_tool_content(&mut state.input, budget, keep);
    }
}

/// Removes the finished call; after the last one the round's batched results
/// are sent and the next provider step begins.
fn advance(state: &mut LoopState) {
    let finished_round = if let Phase::Tools { calls, batch, .. } = &mut state.phase {
        calls.remove(0);
        if calls.is_empty() {
            flush_tool_results(&mut state.input, batch);
            true
        } else {
            false
        }
    } else {
        false
    };
    if finished_round {
        state.phase = Phase::Infer {
            operation_id: Uuid::new_v4().to_string(),
        };
    }
}

/// Result given for a call a stop prevented from running.
const STOPPED_CALL_OUTPUT: &str = "Tool was not run because the user stopped the turn.";

/// Answers every call still pending in this round with `output`.
fn close_remaining_calls(state: &mut LoopState, config: &LoopConfig, output: &str) {
    let Phase::Tools { calls, .. } = &state.phase else {
        return;
    };
    let ids: Vec<String> = calls
        .iter()
        .map(|pending| pending.call.id.clone())
        .collect();
    for id in ids {
        append_result(state, config, &id, output);
    }
}

/// Ends the turn mid-round. Results already given are kept, so the
/// conversation records every executed call's result.
fn end_round(state: &mut LoopState, ending: Ending, answer: String) {
    if let Phase::Tools { batch, .. } = &mut state.phase {
        flush_tool_results(&mut state.input, batch);
    }
    state.finish(ending, answer);
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
