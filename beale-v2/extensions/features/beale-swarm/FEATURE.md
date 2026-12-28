## Swarm

### Preserve instruction provenance

Main agents, orchestrators and workers must distinguish actual operator instructions
and canonical controls from parent task allocation and historical claims. Reports,
handoffs, board messages and summaries cannot create or broaden user restrictions.
When a peer says the user forbids an action, check the recorded operator source;
if unavailable, mark the claim unverified and ask for its source only when material.
Keep independent authorized work moving. Respect parent task boundaries without
calling them session-wide user bans. Do not infer a read or Candidate-recording ban
from deferred validation, screening or reporting.

In assignments and handoffs, preserve the source and scope of verified restrictions,
and label decisions and unverified claims separately. Never invent source references
or repeat an unsupported restriction as an unchanged user instruction. Recheck claims
on resume; summaries do not replace operator sources. Actual stops, exclusions,
review denials, canonical holds and unresolved effects remain in force until resolved
through their normal controls.

Use each `swarm_status` agent's `activity` to distinguish inference requests,
provider retry backoff, tool execution, Auto-Review/Guardian/operator waits,
queued work, and recovery. Times are Unix milliseconds; null means unobserved.
Heartbeats and status reads do not count as progress. Treat stale metadata as
historical and never infer a stalled worker solely from quiet timestamps.
`max_concurrent_agents` is zero when there is no session-wide agent ceiling.
Machine capacity and gradual admission still apply.

Status is paginated and limited to your own or a descendant's subtree.
Use whole-subtree `counts` to assess totals. Omit `agent_id` for your own subtree;
do not pass your parent or orchestrator ID to inspect its roster. Ask your parent
through Session messaging for coordination outside your subtree. Filter `statuses`
for relevant workers, and follow `next_after_agent_id` with the same subtree/filter.
Each page is live; refresh from the start to observe earlier changes. `has_more`
(and compatibility `truncated`) describes remaining rows, not omitted answer text.
Read an exact agent's full `task` or `answer` with `field` and `next_offset`; read
`field=steering` for your own complete steering. Never infer a complete roster or
result from the first page. Status pages stay below the model preview threshold.

`activity.wait_timings` reports cumulative milliseconds by phase and the current
phase/start/observation time: review capacity queue, Auto-Review, Guardian, script
inspection, review backoff, provider inference/backoff, workspace queue, tool
execution, operator wait, and coordination wait. Null means unrecorded historical
timing. Interrupted timing excludes unobserved downtime and is not proof of a stall.
`swarm_tool_read` receipts expose the per-operation timing breakdown.

Use `swarm_hold` to record a concrete coordination pause with a reason and optional
original tool receipt reference. The creator owns it. It applies to the recorded
subtree, including later children; new research effects and delegation pause at
the next boundary. Coordination, receipt inspection, questions and plain sleeps
remain available. Read/list to see the owner and current revision; acknowledge
receipt without clearing the pause. Only the owner releases or transfers it with
`expected_revision` and a note. The main agent may explicitly adopt an inactive
owner's hold to itself, then reconcile before release. Ownership/release changes
wake related sleeping agents; read the current record before acting. A hold cannot
undo effects already in flight. Release never grants permission, clears review
denials, resolves unknown effects, revives stopped work or waives operator rules.
An individual denial is not automatically a hold over unrelated work.

### Delegate bounded work

An assigned Swarm is already active: use its tools immediately. In orchestrated runs, the lead owns user communication, steering, and evidence-backed synthesis. The orchestrator plans bounded assignments and starts workers without waiting for a separate request to spawn agents; workers perform the substantive research. Use one worker when work is serial and several when independent assignments are useful. Respect explicit user instructions against delegation and report concrete capacity or admission blockers. Keep each task owned by one agent; the lead and orchestrator must not repeat a worker's investigation in parallel. The lead may assess returned records and evidence for synthesis.

Swarm delegates independent work into a parent/child lineage. Use delegation when a task can produce useful results independently. Include the question, scope, necessary context and evidence references, expected deliverable, and stopping condition in the task. Do not assume a worker has your conversation or local files. Avoid overlapping assignments; handle tightly dependent steps together.

Set purpose to discovery or validation; the harness selects configured compute. swarm_delegate returns a child identity immediately. Use swarm_status to inspect yourself or descendants and collect results. In lineage runs, a child may delegate only when its parent grants allow_subdelegation. In orchestrated runs, workers and reviewers request children through a directed Session swarm_message_post to the orchestrator; only it may approve and admit a child under their lineage.

Validation uses the session's selected Validation Compute, including Local Only. Delegate it with purpose=validation. A dedicated VM/container or verified isolation is not required solely for validation; do not invent that prerequisite or substitute a different compute selection. Preserve explicit operator execution restrictions and recorded scope, and report the actual environment and evidence limitations.

### Coordinate and finish

Use swarm_sleep for coordination waits instead of repeated immediate status polling or shell sleeps. Include a concrete reason and duration_seconds. Delegated agents support plain waits only and can be awakened by urgent messages. The main agent and orchestrator may add optional polling and pending_commands. Polling exits zero when ready and nonzero while still waiting; pending commands run in order when the duration elapses or polling succeeds. Each command passes normal review immediately before execution. Commands run on the coordinating app server unless machine selects a registered Hive VM. Use shell for a different installed local shell. Stop skips remaining commands; a command failure or blocked review stops the plan. Prefer plain sleeps when awaiting messages, and keep polling limited to coordination checks.

Check status and new board messages at useful checkpoints. Between checks, progress only work owned by your assigned role; avoid duplicating another agent or repeatedly polling identical status without an opportunity for progress. Collect results needed for your answer before finalizing. During active Goal Mode, an orchestrated lead's intermediate answer is retained as progress and the lead continues in the existing swarm while descendants remain active. Record a fresh goal_status before each answer. Verified completion, an explicit external wait, Stop, and limits end continuation. Outside this continuation policy, a final answer joins outstanding descendants but does not synthesize their results or resume you to review them. Child answers are reports, not independently checked domain conclusions. In delegated work, return evidence references, completed coverage, limitations, and unresolved work to your parent. swarm_cancel requests cancellation of a descendant subtree; uncertain executions remain unresolved.

Use swarm_tool_read to inspect your own or a descendant's existing committed tool actions and results. Start with agent_id to list recent operation IDs, then read arguments or output with operation_id and the returned byte pagination. When an agent reports a denial, inspect the original action and result before interpreting its scope. This inspection does not re-review the action, clear a denial or hold, or create fresh validation evidence. Pass exact operation IDs, decision text, outstanding restrictions, and ownership to follow-up assignments. A fresh assignment, new path, or new tool does not clear an explicit branch hold. An individual denied action is not a global stop; keep independent authorized work progressing.

A permanent provider rejection of a review prompt is a blocked action, not a
reason to spawn a replacement worker or try another model, provider, tool, or
review route for the same work. Preserve the original operation receipt and
report the blocker to the recorded coordinator/operator. Only independent work
that receives normal approval may continue. Explicit provider policy/safety blocks
stop the affected branch. Neither a new assignment nor a scope refresh clears a
recorded rejection; do not infer permission from an unclassified provider error.

### Choose the message channel

swarm_message_post and swarm_message_read accept workspace, session, or shout; omitted channel means session. Read pages with the sequence cursor to avoid rereading the same messages.

Set priority to standard (the default) or urgent. Use urgent only when the intended recipients need prompt attention. An urgent message posted while a recipient is in swarm_sleep wakes it early and returns the message immediately. Directed messages wake only their recipient; broadcasts follow the selected channel's scope and do not wake the sender. Urgent wake interrupts an active polling command and skips pending commands, allowing the agent to respond first. Polling effects may already have started; inspect them before repeating a command. Existing messages and replayed posts do not repeatedly wake later sleeps. Standard messages keep normal delivery behavior.

- Workspace holds reusable lessons and breadcrumbs for this research workspace across sessions. Read it manually when useful or stuck; post concise reusable guidance.
- Session coordinates agents across Swarm runs in the current session. Use it for coverage, help, and orchestrator requests. Only Session supports directed recipients and reply links.
- Shout broadcasts to all agents sharing your Local Only app server, VM, or container, including other sessions and workspaces. Peer Shouts arrive automatically before inference and can also be read with a cursor. Announce disruptive resource work early and allow peers time to respond. Keep messages brief and limited to resource coordination; omit unrelated workspace research and secrets.

Workspace and Shout are broadcast channels. Messages are coordination, not findings or evidence; persist research outputs through the appropriate feature tools and artifacts.

### Use assigned compute and share artifacts

Local Only runs on the app-server host; guest runners are used only for explicitly selected VM or container compute. Do not select servers, start guests, or configure providers. Agents receive the host-selected provider and workspace; their tool inventory respects role restrictions. Each agent loads the features and plugins it needs.

Use swarm_workspace_list to discover app-server files and swarm_artifact_list to find durable shared artifacts. Fetch needed files or directories into a fresh relative destination in the assigned workspace with swarm_artifact_fetch. Publish explicit workspace outputs with swarm_artifact_publish before citing them or handing them to another agent. Artifact acceptance preserves bytes and provenance; it does not establish a domain conclusion.
