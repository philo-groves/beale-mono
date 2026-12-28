//! Subscription context budgets and Responses compaction-trigger planning.
use super::*;
use beale_contracts::inference::estimate_context_tokens;

#[cfg(test)]
mod tests;

pub(super) fn context_limit(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<ProviderFailure>()
        .is_some_and(|failure| failure.issue == recovery::RequestIssue::ContextLimit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Budget {
    pub window: u64,
    pub compact_at: u64,
    pub usable: u64,
}

pub(super) fn budget(model: &str) -> Budget {
    // Official Codex models.json and ModelInfo defaults, revision acf9ff28.
    // Unknown models use Codex's 272K fallback rather than an API maximum.
    let window = if ["gpt-6.1-sol", "gpt-6.1-terra", "gpt-6.2-sol"]
        .iter()
        .any(|name| {
            model == *name
                || model
                    .strip_prefix(name)
                    .is_some_and(|suffix| suffix.starts_with('-'))
        }) {
        500_000
    } else {
        272_000
    };
    Budget {
        window,
        compact_at: window * 9 / 10,
        usable: window * 95 / 100,
    }
}

fn overhead(request: &ToolStepRequest<'_>) -> u64 {
    estimate_context_tokens(&request.tools)
        .saturating_add(estimate_context_tokens(&request.instructions))
}

pub(super) fn estimated_tokens(request: &ToolStepRequest<'_>) -> u64 {
    let current = estimate_context_tokens(&request.input);
    let history = request.context_usage.map_or(current, |usage| {
        usage
            .tokens
            .saturating_add(current.saturating_sub(usage.estimated_tokens))
    });
    // Recount current instructions and schemas even when a previous response
    // supplied usage, so newly loaded tools cannot consume unreserved headroom.
    history.saturating_add(overhead(request))
}

/// Never split a function-call/result group. A suffix omitted from the backend
/// compaction request is retained verbatim in the replacement window.
pub(super) fn prefix_end(request: &ToolStepRequest<'_>, limit: u64) -> Result<usize> {
    let allowance = limit.saturating_sub(overhead(request));
    let mut tokens = 2u64;
    let mut pending = HashSet::new();
    let mut end = None;
    let mut meaningful = false;
    for (index, item) in request.input.iter().enumerate() {
        tokens = tokens
            .saturating_add(estimate_context_tokens(item))
            .saturating_add(1);
        if tokens > allowance {
            break;
        }
        match item["type"].as_str() {
            Some("function_call") => {
                let id = item["call_id"]
                    .as_str()
                    .context("Compaction history has an invalid tool call.")?;
                pending.insert(id);
            }
            Some("function_call_output") => {
                let id = item["call_id"]
                    .as_str()
                    .context("Compaction history has an invalid tool result.")?;
                ensure!(
                    pending.remove(id),
                    "Compaction history has an unmatched tool result."
                );
            }
            _ => {}
        }
        meaningful |=
            item["role"] == "user" || item["role"] == "assistant" || item["type"] == "compaction";
        if pending.is_empty() && meaningful {
            end = Some(index + 1);
        }
    }
    end.context("No complete conversation prefix fits the compaction budget.")
}

pub(super) fn replacement(input: &[Value], end: usize, step: &ProviderStep) -> Result<Vec<Value>> {
    let summaries: Vec<_> = step
        .continuation
        .iter()
        .filter(|item| item["type"] == "compaction")
        .collect();
    ensure!(
        summaries.len() == 1,
        "Backend compaction must return exactly one compaction item."
    );
    let summary = summaries[0];
    ensure!(
        summary["encrypted_content"]
            .as_str()
            .is_some_and(|value| !value.is_empty()),
        "Backend compaction returned an empty summary."
    );
    ensure!(end > 0 && end <= input.len(), "Invalid compaction prefix.");
    let mut output = vec![summary.clone()];
    // Keep the latest user request explicit, as well as the backend's opaque
    // summary. Current host instructions and tools are resent on inference.
    if let Some(index) = input.iter().rposition(|item| item["role"] == "user")
        && index < end
    {
        output.push(input[index].clone());
    }
    output.extend_from_slice(&input[end..]);
    ensure!(
        serde_json::to_vec(&output)?.len() <= MAX_RESPONSE_OUTPUT_BYTES,
        "Compacted context exceeds the inference receipt bound."
    );
    Ok(output)
}

pub(super) fn validate_progress(request: &ToolStepRequest<'_>, input: &[Value]) -> Result<()> {
    let after = estimate_context_tokens(&input).saturating_add(overhead(request));
    let before = estimate_context_tokens(&request.input).saturating_add(overhead(request));
    ensure!(
        after < budget(request.model).compact_at || after < before,
        "Backend context compaction made no progress; retained context still exceeds the model budget."
    );
    Ok(())
}
