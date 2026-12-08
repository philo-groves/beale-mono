pub mod artifacts;
// Durable orchestration policy. No provider, guest launcher or Hive dependency.
pub mod flow;
pub mod store;
mod task_definitions;
pub use task_definitions::{task_assessment, task_list};
pub mod tasks;
use beale_feature_api::{Feature, ToolReview};
use serde_json::{Value, json};
pub use store::Store;
pub use store::migrate;

pub use beale_contracts::swarm::FEATURE_ID;
pub const DELEGATE: &str = "swarm_delegate";
pub const STATUS: &str = "swarm_status";
pub const CANCEL: &str = "swarm_cancel";
pub const TASK_CREATE: &str = "swarm_task_create";
pub const TASK_QUEUE: &str = "swarm_task_queue";
pub const TASK_STATUS: &str = "swarm_task_status";
pub const TASK_LIST: &str = "swarm_task_list";
pub const TASK_COMPLETE: &str = "swarm_task_complete";
pub const TASK_INVALIDATE: &str = "swarm_task_invalidate";
pub const TASK_DECIDE: &str = "swarm_task_decide";
pub const GUIDANCE: &str = "Swarm delegates independent tasks into a parent/child lineage. swarm_delegate returns a child identity; it does not wait for completion. Use swarm_status to inspect yourself or descendants and collect their results before answering. A child may delegate only when its parent explicitly grants allow_subdelegation. Grant it only when the child must coordinate independent work. Review assignments should examine evidence and report directly; do not grant them subdelegation or ask them to start subreviews. A final answer joins outstanding descendants without synthesizing their results. swarm_cancel requests cancellation of a descendant subtree; uncertain executions remain unresolved. Child answers are reports, not independently checked domain conclusions. Name discovery or validation compute when delegating. The harness uses the session compute selection (or the task's saved cluster when set). Local Only runs on the app-server host; guest runners are used only for explicitly selected VM or container compute. Do not select servers, start guests, or configure providers. Agents inherit the host-selected provider, workspace and tools. For durable planned work, use swarm_task_create then swarm_task_queue. Tasks belong to the workspace and may span runs. Queue once; the harness dispatches by priority when dependencies and capacity permit. Never poll capacity and manually spawn a replacement. Use swarm_task_list to browse planned work and swarm_task_status for fresh revisions, paginated attempts, reports and decisions. After a completed task work segment, the harness schedules an independent assessor subagent in the same run. It decides the original task when evidence supports a decision, or gives feedback so the same worker can continue with its prior conversation. Do not create an assessment task manually. An answer alone does not complete ordinary work. Invalidate only after considering the recorded invalidation condition and context, with a reason and supporting references where available. Active invalidations request harness cancellation and remain blocked until reconciled. Task decisions are assessments, not independently checked domain conclusions or changes to authorized scope. Use swarm_workspace_list to discover app-server files and swarm_artifact_list to find durable shared artifacts. Fetch only needed files or directories into a fresh relative destination in the assigned workspace with swarm_artifact_fetch. Publish explicit workspace outputs with swarm_artifact_publish before citing them or handing them to another agent. These tools stream large content outside model responses and resume interrupted transfers. Artifact acceptance preserves bytes and provenance; it does not establish a domain conclusion.";
pub const TASK_WORKER_GUIDANCE: &str = "You are executing one admitted Swarm task in its existing session. Use swarm_status and swarm_task_status to inspect your lineage and the task's current plan and revision. You may delegate independent work and inspect descendants before answering. Use swarm_task_invalidate only when its recorded condition is supported; active invalidations remain blocked until execution is reconciled. Publish explicit workspace outputs before citing them. The harness schedules an independent assessor subagent after your answer. If it needs more evidence, you resume in this same task and session with your prior conversation.";
pub const TASK_ASSESSOR_GUIDANCE: &str = "You independently assess one completed task worker segment. Your assignment starts without the worker's conversation. Use swarm_task_status to inspect the task plan, exact attempt, report and evidence. Record completion or invalidation only when its stated criteria are supported; otherwise answer with specific missing evidence and next checks. The harness returns your feedback to the same worker. Do not create tasks or delegate agents.";
pub const FEATURE: Feature = Feature {
    profile: None,
    id: FEATURE_ID,
    name: "Swarm",
    description: "Coordinate durable agent lineages through replaceable orchestration flows.",
    prompt_extension: GUIDANCE,
    use_case: "Delegate independent work and collect descendant results within a Swarm run.",
    tool_names: &[
        DELEGATE,
        STATUS,
        CANCEL,
        TASK_CREATE,
        TASK_QUEUE,
        TASK_STATUS,
        TASK_LIST,
        TASK_COMPLETE,
        TASK_INVALIDATE,
        beale_contracts::swarm::artifacts::LIST,
        beale_contracts::swarm::artifacts::BROWSE,
        beale_contracts::swarm::artifacts::FETCH,
        beale_contracts::swarm::artifacts::PUBLISH,
    ],
    definitions: Some(definitions),
    review: ToolReview::Exempt,
    migrations: store::MIGRATIONS,
    startup: &[],
};
pub fn definitions() -> Vec<Value> {
    let mut definitions = vec![
        json!({"type":"function","name":DELEGATE,"description":"Start an independent child task. Returns immediately with its identity; use swarm_status to retrieve results. Reviewers should report directly without delegating subreviews.","parameters":{"type":"object","properties":{"purpose":{"type":"string","enum":["discovery","validation"]},"role":{"type":"string","minLength":1,"maxLength":80},"task":{"type":"string","minLength":1,"maxLength":16384},"allow_subdelegation":{"type":"boolean","description":"Allow this child to delegate independent work. Defaults to false. Do not grant for review assignments."}},"required":["role","task","purpose"],"additionalProperties":false}}),
        json!({"type":"function","name":STATUS,"description":"Read your own or a descendant's lineage, known results, and current session concurrency maximum. An empty agent_id selects yourself. This is a fresh observation.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","maxLength":128}},"required":["agent_id"],"additionalProperties":false}}),
        json!({"type":"function","name":CANCEL,"description":"Request cancellation of a descendant and its children. Cancellation is complete only after execution is reconciled.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128}},"required":["agent_id"],"additionalProperties":false}}),
    ];
    definitions.extend(task_definitions::definitions());
    definitions.extend(artifacts::definitions());
    definitions
}

pub fn summary(name: &str) -> Option<&'static str> {
    Some(match name {
        DELEGATE => "Delegate agent",
        STATUS => "Check Swarm status",
        CANCEL => "Cancel agent",
        TASK_CREATE => "Create Swarm task",
        TASK_QUEUE => "Queue Swarm task",
        TASK_STATUS => "Inspect Swarm task",
        TASK_LIST => "List Swarm tasks",
        TASK_COMPLETE => "Complete Swarm task",
        TASK_INVALIDATE => "Invalidate Swarm task",
        TASK_DECIDE => "Decide Swarm task",
        beale_contracts::swarm::artifacts::LIST => "List shared artifacts",
        beale_contracts::swarm::artifacts::BROWSE => "Browse workspace files",
        beale_contracts::swarm::artifacts::FETCH => "Fetch shared artifact",
        beale_contracts::swarm::artifacts::PUBLISH => "Publish shared artifact",
        _ => return None,
    })
}

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn every_swarm_tool_has_a_specific_summary() {
        for definition in definitions() {
            let name = definition["name"].as_str().unwrap();
            assert!(summary(name).is_some(), "missing summary for {name}");
        }
        assert_eq!(summary(TASK_DECIDE), Some("Decide Swarm task"));
    }
}
