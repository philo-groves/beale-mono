pub mod artifacts;
// Durable orchestration policy. No provider, guest launcher or Hive dependency.
pub mod flow;
pub mod store;
use beale_feature_api::{Feature, ToolReview};
use serde_json::{Value, json};
pub use store::Store;
pub use store::migrate;

pub use beale_contracts::swarm::FEATURE_ID;
pub const DELEGATE: &str = "swarm_delegate";
pub const STATUS: &str = "swarm_status";
pub const CANCEL: &str = "swarm_cancel";
pub const STEER: &str = "swarm_steer";
pub const BOARD_POST: &str = "swarm_message_post";
pub const BOARD_READ: &str = "swarm_message_read";
pub const GUIDANCE: &str = "Swarm delegates independent work into a parent/child lineage. swarm_delegate returns a child identity; it does not wait for completion. Use swarm_status to inspect yourself or descendants and collect their results before answering. A child may delegate only when its parent explicitly grants allow_subdelegation. Grant it only when the child must coordinate independent work. Review assignments should examine evidence and report directly; do not grant them subdelegation or ask them to start subreviews. A final answer joins outstanding descendants without synthesizing their results. swarm_cancel requests cancellation of a descendant subtree; uncertain executions remain unresolved. Child answers are reports, not independently checked domain conclusions. Use swarm_message_post for brief coordination with an agent or the whole run, and swarm_message_read with its returned sequence cursor to see new messages before overlapping work and at useful checkpoints. Messages are not findings, evidence, or task assignments; persist research outputs through the appropriate feature tools and artifacts. Name discovery or validation compute when delegating. The harness uses the session compute selection. Local Only runs on the app-server host; guest runners are used only for explicitly selected VM or container compute. Do not select servers, start guests, or configure providers. Agents inherit the host-selected provider, workspace and tools. Use swarm_workspace_list to discover app-server files and swarm_artifact_list to find durable shared artifacts. Fetch only needed files or directories into a fresh relative destination in the assigned workspace with swarm_artifact_fetch. Publish explicit workspace outputs with swarm_artifact_publish before citing them or handing them to another agent. Artifact acceptance preserves bytes and provenance; it does not establish a domain conclusion.";
pub const ORCHESTRATED_LEAD_GUIDANCE: &str = "You are the user-facing lead throughout this Swarm session. The orchestrator runs concurrently and alone admits workers. Use swarm_status to inspect its progress and read new user steering in the steering field. Relay relevant direction with swarm_steer, and use swarm_cancel if the orchestrator must stop. Read the Swarm message board at useful checkpoints and post concise coordination when needed. Keep the user informed while work runs. Do not delegate agents. Wait for the orchestrator's settled report, inspect recorded evidence when needed, and give the user a grounded synthesis with explicit coverage gaps. Do not treat worker claims as verified conclusions.";
pub const ORCHESTRATOR_GUIDANCE: &str = "You are the sole model-driven coordinator for this Swarm run. The main agent runs concurrently, mediates with the user, and can send direction. Check the steering field in swarm_status for new guidance while coordinating. Use the full session conversation and preserve every user constraint when assigning workers. Break the user request into independent, bounded in-session assignments through swarm_delegate. Read new Swarm board messages at useful checkpoints; use directed messages to clarify coverage with workers and public messages only when several agents need the same coordination. Avoid duplicate coverage and recursive subreviews. Workers cannot spawn more agents. The app server owns admission, concurrency, retries, and cancellation. Inspect worker outcomes, report completed coverage and gaps concisely to the lead, and never claim that unattempted work was done. Finish once useful work is settled or explain what remains unresolved.";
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
        STEER,
        BOARD_POST,
        BOARD_READ,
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
        json!({"type":"function","name":STEER,"description":"Send direction from the user-facing main agent to the session orchestrator. The orchestrator receives it in the steering field of swarm_status.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128},"message":{"type":"string","minLength":1,"maxLength":4096}},"required":["agent_id","message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_POST,"description":"Post a brief coordination message to this Swarm run. Omit recipient_agent_id for a public message; include it for a direct message. Your parent ID is available from swarm_status on yourself. This does not create a finding, task, or durable research artifact.","parameters":{"type":"object","properties":{"message":{"type":"string","minLength":1,"maxLength":4096},"recipient_agent_id":{"type":"string","minLength":1,"maxLength":128},"reply_to_sequence":{"type":"integer","minimum":1}},"required":["message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_READ,"description":"Read public and your direct coordination messages after a sequence cursor. Start with after_sequence 0; use next_sequence to page forward. Responses are bounded and do not replace swarm_status or Findings.","parameters":{"type":"object","properties":{"after_sequence":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["after_sequence","limit"],"additionalProperties":false}}),
    ];
    definitions.extend(artifacts::definitions());
    definitions
}

pub fn summary(name: &str) -> Option<&'static str> {
    Some(match name {
        DELEGATE => "Delegate agent",
        STATUS => "Check Swarm status",
        CANCEL => "Cancel agent",
        STEER => "Steer orchestrator",
        BOARD_POST => "Post Swarm message",
        BOARD_READ => "Read Swarm messages",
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
    }

    #[test]
    fn retired_task_tools_are_not_advertised() {
        assert!(
            FEATURE
                .tool_names
                .iter()
                .all(|name| !name.starts_with("swarm_task_"))
        );
        assert!(definitions().iter().all(|definition| {
            !definition["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("swarm_task_"))
        }));
    }
}
