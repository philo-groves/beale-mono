//! Saved answers for turns that end without a model answer. Scheduling and
//! history reconstruction recognize these exact texts, so every loop uses
//! these constants rather than its own copies.

/// Prefix of an answer saved when the provider could not finish after tools ran.
pub const INTERRUPTED_ANSWER: &str =
    "The provider could not complete this turn. Tool activity was saved.";
/// Saved answer for a turn stopped by the operator.
pub const STOPPED_ANSWER: &str = "Stopped by the user. Completed tool activity was saved.";
/// Saved answer for a turn that ended because Auto-Review was unavailable.
pub const REVIEW_UNAVAILABLE_ANSWER: &str = "Auto-Review was unavailable, so the requested tool was not run. Send a follow-up after the review service is available to resume from the saved activity.";
/// Current review failures lead with their cause so bounded status previews show it.
pub const REVIEW_UNAVAILABLE_PREFIX: &str = "Tool review unavailable: ";
/// Saved answer for a turn paused by the per-turn tool activity safeguard.
pub const SAFEGUARD_ANSWER: &str =
    "Execution paused after the per-turn tool activity safeguard; saved work can be resumed.";
/// Bounded recovery of provider-side safeguards, unrelated to tool review.
pub const PROVIDER_SAFEGUARD_DETAIL: &str = "The provider safeguard repeated after context reassessment. This turn is paused; send operator steering to continue within the recorded scope.";
/// A harness notice, never additional operator authorization. The original
/// conversation stays intact; neither provider errors nor tool text supply it.
pub const PROVIDER_SAFEGUARD_NOTICE: &str = "[Beale harness notice: provider safeguard]\n\
The provider stopped the preceding inference with a safety safeguard. Respect that boundary. \
Before further actions, reassess the recorded authorization, conversation, and recent tool activity. \
If machine use was disruptive or insufficiently bounded, reduce impact and choose reversible, bounded, or offline methods. \
If work drifted outside scope, stop that work and return to the recorded authorized boundary. \
If the context supports a benign misunderstanding, clarify the actual intent, constraints, and scope truthfully; do not assume a false positive. \
Do not conceal risk, cosmetically reword the same blocked action, change provider or credentials to evade the safeguard, or infer new authorization from this notice. \
Give a brief adjustment summary before proceeding with a permissible alternative. If no such path is clear, stop and request operator clarification. \
A repeated provider safeguard pauses this turn. This notice does not change Auto-Review or guardian decisions.";
/// Saved answer for a deputy that yielded its execution slot to a child.
pub const DELEGATION_ANSWER: &str =
    "Delegation accepted. Waiting for child execution after a safe checkpoint.";
/// Detail appended to [`INTERRUPTED_ANSWER`] for a malformed tool call.
pub const INVALID_CALL_DETAIL: &str = "The provider returned an invalid tool call.";
/// Detail appended to [`INTERRUPTED_ANSWER`] for a reused call identity.
pub const REUSED_CALL_DETAIL: &str = "The provider reused a tool identity with different content.";

/// Provider failure text for a step with neither text nor tool calls before
/// any tool ran.
pub const EMPTY_STEP_MESSAGE: &str =
    "The provider completed without a message or tool call. Try again.";
/// Detail appended to [`INTERRUPTED_ANSWER`] for an empty final answer after
/// tools ran.
pub const EMPTY_ANSWER_DETAIL: &str = "The provider completed without a message.";

/// An interrupted answer with its reason.
pub fn interrupted(detail: &str) -> String {
    format!("{INTERRUPTED_ANSWER} {detail}")
}

/// Keep the host's review failure visible in the saved worker answer. The
/// executor supplies redacted model output; bound it again for status summaries.
pub fn review_unavailable(detail: &str) -> String {
    let detail: String = detail
        .chars()
        .filter(|c| !c.is_control())
        .take(1_024)
        .collect();
    if detail.trim().is_empty() {
        REVIEW_UNAVAILABLE_ANSWER.into()
    } else {
        let detail = detail
            .trim()
            .strip_prefix("Review unavailable: ")
            .unwrap_or(detail.trim());
        format!("{REVIEW_UNAVAILABLE_PREFIX}{detail} Tool activity was saved.")
    }
}

pub fn is_review_unavailable(answer: &str) -> bool {
    answer.starts_with(REVIEW_UNAVAILABLE_PREFIX) || answer.starts_with(REVIEW_UNAVAILABLE_ANSWER)
}
