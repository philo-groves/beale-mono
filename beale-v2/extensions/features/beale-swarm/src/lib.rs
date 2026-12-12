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
pub const GUIDANCE: &str = "Swarm delegates independent work into a parent/child lineage. swarm_delegate returns a child identity; it does not wait for completion. Use swarm_status to inspect yourself or descendants and collect their results before answering. In lineage runs, a child may delegate only when its parent explicitly grants allow_subdelegation. In orchestrated runs, workers and reviewers request children through a directed Session swarm_message_post to the orchestrator; only the orchestrator may approve and admit a child under their lineage. A final answer joins outstanding descendants without synthesizing their results. swarm_cancel requests cancellation of a descendant subtree; uncertain executions remain unresolved. Child answers are reports, not independently checked domain conclusions. swarm_message_post and swarm_message_read accept channel workspace, session, or shout; omitted channel means session. Workspace holds durable lessons and breadcrumbs for this research workspace across sessions. Read it manually when useful or stuck, and post concise reusable guidance. Session reaches agents in the current session across Swarm runs; use it for task coordination, requests for help, and directed orchestrator requests. Read it with the sequence cursor at useful checkpoints. Shout reaches all agents sharing your Local Only app server, VM, or container even in other sessions or workspaces. Shouts from peers are supplied automatically before inference and can also be read with a cursor. Announce disruptive resource work early, allow peers time to object or finish, and keep Shouts brief. Workspace and Shout messages are broadcast; only Session supports directed recipients and reply links. Messages are not findings or evidence; persist research outputs through the appropriate feature tools and artifacts. Set purpose to discovery or validation when delegating; the harness selects the configured compute. The harness uses the session compute selection. Local Only runs on the app-server host; guest runners are used only for explicitly selected VM or container compute. Do not select servers, start guests, or configure providers. Agents receive the host-selected provider and workspace; their assigned tool inventory respects role restrictions. Each agent loads the features and plugins it needs. Use swarm_workspace_list to discover app-server files and swarm_artifact_list to find durable shared artifacts. Fetch only needed files or directories into a fresh relative destination in the assigned workspace with swarm_artifact_fetch. Publish explicit workspace outputs with swarm_artifact_publish before citing them or handing them to another agent. Artifact acceptance preserves bytes and provenance; it does not establish a domain conclusion.";
pub const ORCHESTRATED_LEAD_GUIDANCE: &str = "You are the user-facing lead throughout this Swarm session. The orchestrator runs concurrently and alone admits workers. Use swarm_status to inspect its progress and read new user steering in the steering field. Relay relevant direction with swarm_steer, and use swarm_cancel if the orchestrator must stop. Read the Swarm message board at useful checkpoints and post concise coordination when needed. Keep the user informed while work runs. Do not delegate agents. Wait for the orchestrator's settled report, inspect recorded evidence when needed, and give the user a grounded synthesis with explicit coverage gaps. Do not treat worker claims as verified conclusions.";
pub const ORCHESTRATOR_GUIDANCE: &str = "You are the sole model-driven coordinator for this Swarm run. The main agent runs concurrently, mediates with the user, and can send direction. Check the steering field in swarm_status for new guidance while coordinating. Use the full session conversation and preserve every user constraint when assigning workers. Break the user request into independent, bounded in-session assignments through swarm_delegate. Read new Swarm board messages at useful checkpoints, including directed child and subreview requests from workers. Approve a useful request by calling swarm_delegate with parent_agent_id set to the requesting worker and a bounded task; deny or defer it with a directed message. Do not approve duplicate or unbounded work. Use directed messages to clarify coverage with workers and public messages only when several agents need the same coordination. The app server owns admission, concurrency, retries, and cancellation. Inspect worker outcomes, report completed coverage and gaps concisely to the lead, and never claim that unattempted work was done. Finish once useful work is settled or explain what remains unresolved.";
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
        json!({"type":"function","name":DELEGATE,"description":"Start an independent child task. Returns immediately with its identity; use swarm_status to retrieve results. In orchestrated runs, only the orchestrator may call this tool, and parent_agent_id can place an approved child under a requesting worker.","parameters":{"type":"object","properties":{"purpose":{"type":"string","enum":["discovery","validation"]},"role":{"type":"string","minLength":1,"maxLength":80},"task":{"type":"string","minLength":1,"maxLength":16384},"allow_subdelegation":{"type":"boolean","description":"Allow direct delegation in lineage runs. Defaults to false; unavailable in orchestrated runs."},"parent_agent_id":{"type":"string","minLength":1,"maxLength":128,"description":"Orchestrated runs only: the requesting worker whose child this will be. Omit for a direct child of the orchestrator."}},"required":["role","task","purpose"],"additionalProperties":false}}),
        json!({"type":"function","name":STATUS,"description":"Read your own or a descendant's lineage, known results, and current session concurrency maximum. An empty agent_id selects yourself. This is a fresh observation.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","maxLength":128}},"required":["agent_id"],"additionalProperties":false}}),
        json!({"type":"function","name":CANCEL,"description":"Request cancellation of a descendant and its children. Cancellation is complete only after execution is reconciled.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128}},"required":["agent_id"],"additionalProperties":false}}),
        json!({"type":"function","name":STEER,"description":"Send direction from the user-facing main agent to the session orchestrator. The orchestrator receives it in the steering field of swarm_status.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128},"message":{"type":"string","minLength":1,"maxLength":4096}},"required":["agent_id","message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_POST,"description":"Post to Workspace (durable lessons for this workspace), Session (task coordination across this session), or Shout (urgent notice to agents on this execution resource). Session is the default. Only Session allows a direct recipient or reply link. Shouts are delivered automatically at peers' next inference step.","parameters":{"type":"object","properties":{"channel":{"type":"string","enum":["workspace","session","shout"]},"message":{"type":"string","minLength":1,"maxLength":4096},"recipient_agent_id":{"type":"string","minLength":1,"maxLength":128},"reply_to_sequence":{"type":"integer","minimum":1}},"required":["message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_READ,"description":"Read Workspace, Session, or Shout messages after a sequence cursor. Session is the default. Check Workspace manually when useful or stuck. Shouts are also delivered automatically on the next inference step.","parameters":{"type":"object","properties":{"channel":{"type":"string","enum":["workspace","session","shout"]},"after_sequence":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["after_sequence","limit"],"additionalProperties":false}}),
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
