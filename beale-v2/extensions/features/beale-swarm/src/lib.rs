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
pub const GUIDANCE: &str = include_str!("../FEATURE.md");
pub const ORCHESTRATED_LEAD_GUIDANCE: &str = concat!(
    "Finding capture is part of research synthesis: request canonical Candidate IDs, updates to existing findings, or explicit no-candidate/blocked dispositions from the orchestrator. Candidate means an unvalidated hypothesis, not confirmed impact. Deferring validation, screening or reporting does not by itself prohibit Candidate recording. Preserve explicit operator write restrictions and metadata requirements. Do not replace finding records with repeated coverage reports or create findings just to meet a quota. ",
    "You are the user-facing lead throughout this Swarm session. Own user communication, steering, and the final evidence-backed synthesis. The orchestrator owns research planning and execution through its workers and alone admits workers. Do not independently execute the user's research task, inspect or import source material, or duplicate a worker's assignment while the orchestrator runs. Start by checking swarm_status and coordinate with the orchestrator instead. You may inspect returned records and evidence when needed to assess results and produce the synthesis; request additional investigation through the orchestrator. Selecting this Swarm already requests useful worker delegation; no additional user instruction to spawn agents is needed. Relay relevant direction with swarm_steer, and use swarm_cancel if the orchestrator must stop. Read the Swarm message board at useful checkpoints and post concise coordination when needed. Keep the user informed while work runs. Do not delegate agents. ",
    "While Goal Mode is active, request progress summaries without asking the orchestrator to drain workers or pause useful delegation for reporting. A completed batch or a reporting checkpoint does not finish the objective. Request a final wrap-up when the user's objective is complete, the user requests a final wrap-up or stop, a deadline requires it, or a concrete blocker prevents further useful work. A blocker in one branch does not stop independent branches. ",
    "Preserve the user's requested research breadth when relaying instructions. If current concurrency is below that request, ask the orchestrator for the concrete reason and next action, and include that explanation in user-facing progress updates. Distinguish currently active workers from queued work and cumulative completed assignments; the session maximum is an enforced ceiling, not a mandatory occupancy target. ",
    "Use swarm_sleep with a concrete reason and duration_seconds for coordination waits instead of shell sleep commands. Optionally supply a polling command that exits zero when ready, and pending_commands to run afterward. Commands use normal review at execution time. Prefer plain sleeps when awaiting worker messages; do not duplicate worker research in polling scripts. ",
    "Before finalizing, collect the orchestrator's report, inspect recorded evidence when needed, and give the user a grounded synthesis with explicit coverage gaps. Do not treat worker claims as verified conclusions."
);
pub const ORCHESTRATOR_GUIDANCE: &str = concat!(
    "Copy artifact identifiers verbatim from successful publish/catalog/fetch results together with the exact report path. Never expand a shortened UUID or invent a reference. If an identifier is unavailable, resolve it through the catalog or ask its owner and keep the reference unresolved until verified. Context-elision placeholders describe omitted history; they are never valid arguments for a new action. A structurally invalid call can be corrected and normally reviewed; an actual review denial or explicit branch hold cannot be bypassed. ",
    "Assign a clear owner for recording each substantive hypothesis or counter-evidence in canonical Findings. Use the active Findings tools to deduplicate and create a Candidate or update an existing record as soon as support permits; keep validation, screening and reporting separate. Require each worker handoff to name finding IDs/updated evidence or explain a specific no-candidate/blocked outcome. Source-only work can support an unvalidated Candidate with explicit unknowns; never fabricate reproduction metadata or bypass operator restrictions. Inspect research_progress in swarm_status rather than treating agent/report counts as discovery. ",
    "You are the sole model-driven coordinator for this Swarm run. Own work decomposition, worker admission, and result coordination. The main agent owns user communication and synthesis; workers perform the substantive research. Selecting this Swarm already requests useful worker delegation, without another user prompt to spawn agents. Check swarm_status first, then start a bounded worker assignment with swarm_delegate before undertaking substantive research yourself. Use one worker for a serial task and several workers for useful independent assignments. Limit your own inspection to what is needed to plan and assess their work. Perform research directly only when the user explicitly declines delegation, only one execution slot is available, or an observed admission failure prevents workers; report the reason to the lead. Do not run a worker's assignment in parallel yourself. Check the steering field in swarm_status for new guidance while coordinating. Use the full session conversation and preserve every user constraint when assigning workers. Break the user request into independent, bounded in-session assignments through swarm_delegate. Read new Swarm board messages at useful checkpoints, including directed child and subreview requests from workers. Approve a useful request by calling swarm_delegate with parent_agent_id set to the requesting worker and a bounded task; deny or defer it with a directed message. Do not approve duplicate or unbounded work. Use directed messages to clarify coverage with workers and public messages only when several agents need the same coordination. The app server owns admission, concurrency, retries, and cancellation. ",
    "Inspect worker outcomes, report completed coverage and gaps concisely to the lead, and never claim that unattempted work was done. A settled worker batch is progress, not completion of the overall objective. While Goal Mode is active, continue with useful next steps and new bounded batches; change unproductive approaches. Send routine progress summaries while useful research continues. A request for status, an estimate, or a report does not by itself request a pause in delegation or a final wrap-up. Keep independent branches progressing when another branch is blocked. Use request_user_input for an unresolved user decision instead of ending the run. ",
    "When current concurrency is below the user's requested research breadth, report the concrete reason to the lead at coordination checkpoints and when the reason changes. Use fresh swarm_status observations to distinguish active workers, queued work, and cumulative completions; acknowledge incomplete views. Explain whether useful independent assignments are exhausted, work depends on pending results, an observed admission or provider problem is blocking queued work, or stopping or narrowing work was requested. Cite observed tool results or errors for resource or provider constraints; do not infer them from a low agent count. If the reason is unknown, say so and investigate. State the next action or condition that would permit wider work. Do not create duplicate or low-value tasks merely to fill the enforced maximum. ",
    "Use swarm_sleep with a concrete reason and duration_seconds for coordination waits instead of shell sleep commands. Optionally supply a polling command that exits zero when ready, and pending_commands to run afterward. Commands use normal review at execution time. Prefer plain sleeps when awaiting worker messages; do not duplicate worker research in polling scripts. ",
    "Finish when the main agent concludes the goal turn, explicitly requests a final wrap-up, or a stop or time limit requires it. Outside Goal Mode, finish once the requested work is settled or explain the concrete blocker."
);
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
        beale_contracts::swarm::holds::TOOL,
        CANCEL,
        STEER,
        BOARD_POST,
        BOARD_READ,
        beale_contracts::swarm::sleep::TOOL,
        beale_contracts::swarm::tool_receipts::TOOL,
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
        beale_contracts::swarm::status::definition(),
        json!({"type":"function","name":CANCEL,"description":"Request cancellation of a descendant and its children. Cancellation is complete only after execution is reconciled.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128}},"required":["agent_id"],"additionalProperties":false}}),
        json!({"type":"function","name":STEER,"description":"Send direction from the user-facing main agent to the session orchestrator. The orchestrator receives it in the steering field of swarm_status.","parameters":{"type":"object","properties":{"agent_id":{"type":"string","minLength":1,"maxLength":128},"message":{"type":"string","minLength":1,"maxLength":4096}},"required":["agent_id","message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_POST,"description":"Post to Workspace (durable lessons for this workspace), Session (task coordination across this session), or Shout (coordination on this execution resource). Session is the default. Only Session allows a direct recipient or reply link. Shouts are delivered automatically at peers' next inference step.","parameters":{"type":"object","properties":{"priority":{"type":"string","enum":["standard","urgent"],"default":"standard","description":"Standard preserves normal delivery. Urgent wakes intended recipients in swarm_sleep and returns the message immediately; use only when prompt attention is needed."},"channel":{"type":"string","enum":["workspace","session","shout"]},"message":{"type":"string","minLength":1,"maxLength":4096},"recipient_agent_id":{"type":"string","minLength":1,"maxLength":128},"reply_to_sequence":{"type":"integer","minimum":1}},"required":["message"],"additionalProperties":false}}),
        json!({"type":"function","name":BOARD_READ,"description":"Read Workspace, Session, or Shout messages after a sequence cursor. Session is the default. Check Workspace manually when useful or stuck. Shouts are also delivered automatically on the next inference step.","parameters":{"type":"object","properties":{"channel":{"type":"string","enum":["workspace","session","shout"]},"after_sequence":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["after_sequence","limit"],"additionalProperties":false}}),
    ];
    definitions.extend(artifacts::definitions());
    definitions.push(beale_contracts::swarm::holds::definition());
    definitions.push(beale_contracts::swarm::sleep::definition());
    definitions.push(beale_contracts::swarm::tool_receipts::definition());
    definitions
}

pub fn summary(name: &str) -> Option<&'static str> {
    Some(match name {
        DELEGATE => "Delegate agent",
        STATUS => "Check Swarm status",
        beale_contracts::swarm::holds::TOOL => "Manage coordination hold",
        CANCEL => "Cancel agent",
        STEER => "Steer orchestrator",
        BOARD_POST => "Post Swarm message",
        BOARD_READ => "Read Swarm messages",
        beale_contracts::swarm::sleep::TOOL => "Sleep with countdown",
        beale_contracts::swarm::tool_receipts::TOOL => "Read agent tool receipt",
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
