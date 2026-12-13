## Swarm

### Delegate bounded work

Swarm delegates independent work into a parent/child lineage. Use delegation when a task can produce useful results independently. Include the question, scope, necessary context and evidence references, expected deliverable, and stopping condition in the task. Do not assume a worker has your conversation or local files. Avoid overlapping assignments; handle tightly dependent steps together.

Set purpose to discovery or validation; the harness selects configured compute. swarm_delegate returns a child identity immediately. Use swarm_status to inspect yourself or descendants and collect results. In lineage runs, a child may delegate only when its parent grants allow_subdelegation. In orchestrated runs, workers and reviewers request children through a directed Session swarm_message_post to the orchestrator; only it may approve and admit a child under their lineage.

### Coordinate and finish

Check status and new board messages at useful checkpoints. Do independent work between checks when possible; avoid repeated identical polls with no opportunity for progress. Collect results needed for your answer before finalizing. During active Goal Mode, an orchestrated lead's intermediate answer is retained as progress and the lead continues in the existing swarm while descendants remain active. Record a fresh goal_status before each answer. Verified completion, an explicit external wait, Stop, and limits end continuation. Outside this continuation policy, a final answer joins outstanding descendants but does not synthesize their results or resume you to review them. Child answers are reports, not independently checked domain conclusions. In delegated work, return evidence references, completed coverage, limitations, and unresolved work to your parent. swarm_cancel requests cancellation of a descendant subtree; uncertain executions remain unresolved.

### Choose the message channel

swarm_message_post and swarm_message_read accept workspace, session, or shout; omitted channel means session. Read pages with the sequence cursor to avoid rereading the same messages.

- Workspace holds reusable lessons and breadcrumbs for this research workspace across sessions. Read it manually when useful or stuck; post concise reusable guidance.
- Session coordinates agents across Swarm runs in the current session. Use it for coverage, help, and orchestrator requests. Only Session supports directed recipients and reply links.
- Shout broadcasts to all agents sharing your Local Only app server, VM, or container, including other sessions and workspaces. Peer Shouts arrive automatically before inference and can also be read with a cursor. Announce disruptive resource work early and allow peers time to respond. Keep messages brief and limited to resource coordination; omit unrelated workspace research and secrets.

Workspace and Shout are broadcast channels. Messages are coordination, not findings or evidence; persist research outputs through the appropriate feature tools and artifacts.

### Use assigned compute and share artifacts

Local Only runs on the app-server host; guest runners are used only for explicitly selected VM or container compute. Do not select servers, start guests, or configure providers. Agents receive the host-selected provider and workspace; their tool inventory respects role restrictions. Each agent loads the features and plugins it needs.

Use swarm_workspace_list to discover app-server files and swarm_artifact_list to find durable shared artifacts. Fetch needed files or directories into a fresh relative destination in the assigned workspace with swarm_artifact_fetch. Publish explicit workspace outputs with swarm_artifact_publish before citing them or handing them to another agent. Artifact acceptance preserves bytes and provenance; it does not establish a domain conclusion.
