# Swarm

Swarm owns agent orchestration. Hive supplies infrastructure. The optional
`swarm` Cargo feature is included in the default app server and publishes the
Swarm feature descriptor; workspace enablement still applies.

## Tasks and execution attempts

Tasks are workspace-owned planned actions and can span multiple Swarm runs.
`beale_contracts::swarm::tasks` defines task document schema 1 and separate
execution-attempt records. The optional feature owns their tables in Swarm
database migrations 4 through 7; Hive does not own tasks. Desktop provides
task inspection and operator creation with optional atomic admission.

| Field | Meaning |
| --- | --- |
| Description | Short action label, at most 240 bytes. |
| Instructions | Detailed context and action, at most 16 KiB. |
| Invalidation condition | What would make the task unnecessary; requires an explicit recorded decision. |
| Completion criteria | What must be established before calling the task complete. |
| Priority | Urgent, High, Normal, Low; Normal is the default priority. |
| Purpose | Discovery or Validation compute. |
| Dependencies | Up to 64 distinct tasks in the same workspace; cycles are rejected. |
| Origin | Operator or host-derived creating run/agent identity. |
| Status and reason | Planned, Queued, Running, Blocked, Completed, Failed, Cancelled, or Invalidated, with a reason where needed. |
| Identity and revision | Stable workspace/task IDs, optimistic edit revision, creation/update timestamps. |

`TaskStore` provides idempotent creation, revision-checked plan edits, bounded
workspace-scoped listing, and reads. Creation receipts survive restart and
replay the current task without overwriting later edits. Dependencies are
validated transactionally; a rejected edit leaves the old plan intact.

Each attempt records its task revision and exact plan snapshot, run, agent,
assignment, lifecycle timestamps, status and reason. The database permits one
active attempt per task, including Queued, Dispatching and Uncertain states.
An unresolved attempt retains ownership. Known terminal attempts remain in
history when a later run attempts the same task. Attempt/run/workspace ownership
is constrained in storage. No existing string-only agent task is silently
converted into a planned task with invented invalidation or completion criteria.

### Harness admission and scheduling

After choosing an active run and accepting parent in the task's workspace, call
`Service::queue_task(run_id, parent_id, operation_id, &QueueTask)`. The host checks
feature/session availability, and the feature's transaction checks task revision,
ownership, prior attempts and flow admission. It atomically writes the queued
task, immutable attempt snapshot, queued child agent, and operation receipt.
Replaying the same operation returns those identities even after execution has
advanced; changed input conflicts. Known Failed/Cancelled tasks can be explicitly
admitted to a later run. Uncertain work cannot create a replacement attempt.

The scheduler first reconciles all active runs and known capacity releases, then
orders dispatches globally on the origin host by Urgent, High, Normal, Low,
followed by durable enqueue time and stable ID. Admission times increase
transactionally so equal-millisecond requests and clock adjustments retain FIFO.
Non-task agents use Normal priority and precede Normal task attempts. Stop intents
are processed before dispatch. Priority does not preempt existing reservations.
Capacity or RAM rejection leaves the same task, attempt and agent queued. The
harness polls again and launches when capacity becomes available; no subsequent
model call is needed. Other origins still share atomic owner capacity, but do not
share a global priority queue.

Tasks whose dependencies are not Completed remain Blocked with a queued attempt
and agent; they do not reserve resources. Execution, uncertainty, cancellation
and terminal outcomes update the attempt and task in the same transaction as
lineage state. Lost allocation/dispatch responses replay existing ownership.
Feature disablement or session archival cancels admitted agents through the
existing reconciled cancellation path and retains task history and unadmitted
plans. The home selector becomes a plain Workspaces label while Swarm is disabled.

A successful ordinary task execution completes the attempt and leaves the task Blocked for
completion assessment. The harness queues a separate assessment task as described below. `TaskStore::complete` records a bounded host assessment
against its expected revision after a known completed attempt; only then can
dependencies dispatch. It does not infer that a vulnerability claim is verified.
Free-text invalidation conditions are supplied to the agent as plan context.
The harness does not execute those conditions as predicates or infer new scope.

### Agent task tools

Swarm assignments expose six task tools; ordinary sessions do not expose them:

| Tool | Behavior |
| --- | --- |
| `swarm_task_create` | Creates a planned workspace task with criteria, priority, purpose and dependencies; does not admit or launch work. |
| `swarm_task_queue` | Admits the task as a child of the authenticated caller in its current run, using the observed task revision. The harness handles priority, dependencies, capacity and dispatch. |
| `swarm_task_list` | Lists workspace tasks across runs using `after_id` and `limit`. |
| `swarm_task_status` | A task ID returns its current plan, decision and paginated attempts with recorded agent reports, including prior runs. |
| `swarm_task_complete` | Records a revision-checked completion assessment after a known completed attempt, with reason and supporting references. |
| `swarm_task_invalidate` | Records a revision-checked invalidation; active execution remains blocked until cancellation is reconciled. |

Workspace and actor identity come from the authenticated assignment. Status and
decisions are workspace-scoped across runs; lineage tools retain their descendant
scope. Task queries require `task_id`, `after_id` (empty initially), and `limit`
(1–5). Continue with `next_after_id` until null. Pages use stable ID order, not
chronology, and responses are bounded to 1 MiB including JSON encoding. A new
tool call obtains a fresh observation; proxy retries replay the original result.

Creation, admission and decision receipts survive host restart and lost replies.
Reusing an operation with changed arguments conflicts. Decisions commit with
their task state and any subtree cancellation intent. Completion requires a known
completed attempt and an explicit criteria assessment; it is not a verifier verdict.
Evidence references are recorded as supplied, not independently verified.

Invalidation of unadmitted or settled work immediately marks the task Invalidated.
For active work it records a pending decision, marks the task Blocked, and requests
cancellation of its agent and descendants. Only the harness issues Stop. Queued
work never launches; dispatched or uncertain work retains execution ownership
until reconciled. Only then does the task become Invalidated. Invalidated tasks
cannot be requeued and do not satisfy dependencies. The guest receives its planned
task ID so it can inspect and assess invalidation; it reports execution results
for completion assessment by a harness-scheduled assessment task after its attempt settles.

### Desktop inspection

The Home Workspaces/Tasks selector changes only the sidenav. Tasks are listed
across registered workspaces where Swarm is enabled, newest first. Each row shows
a two-line description, workspace logo/name, and creation time. Four line-separated
filters remain pinned beneath the scrolling list: Queued (Planned/Queued), Working
(Running), Waiting (Blocked), and Done (Completed/Failed/Cancelled/Invalidated).
Their counts cover the full eligible backlog, independently of pagination.
Selecting a task opens its plan and attempt history across runs. Details show
criteria, dependencies, priority, compute purpose, timestamps, immutable admitted
plans, run/agent identities, reports, and assessment provenance and references.
Pending invalidation remains visibly distinct from reconciled Invalidated state.
Pages refresh while the view is open; connection failures retain the loaded data
with an error notice. Filter, scope and task changes discard stale in-flight replies.

Protocol 3.8 adds `POST /v1/swarm/tasks/query`, a read-only JSON query using
`beale_contracts::swarm::tasks::client::{Request, Response}`, envelope version 1.
It accepts a registered workspace ID and the same bounded task/attempt cursor
query as the model status tool. Control authentication and workspace feature scope
are required; guest runner credentials cannot use this endpoint. Requests are
limited to 4 KiB and replies to 1 MiB plus envelope headroom. Removed workspaces
cannot be queried until registered again; their stored tasks are preserved.
Task mutations use the operator endpoints described below; dispatch remains harness-owned.
Rebuild Desktop and app servers together; task documents and guest wire versions remain unchanged.

Protocol 3.9 adds `POST /v1/swarm/tasks/sidebar`, using
`beale_contracts::swarm::tasks::client::sidebar` version 1 JSON contracts. The host
derives eligible workspaces from its registry and Swarm scope. A single read
transaction returns exact bucket counts and up to 50 compact summaries, ordered
by creation time descending and ID ascending. Cursors preserve this order,
including tied timestamps; the response limit is 64 KiB. Desktop loads 30 rows
per page. This endpoint exposes metadata only; full task and attempt reads still
require the selected workspace. Rebuild Desktop and hosts together.

The initial `lineage` flow, version 1, supports a root agent, independent child
tasks, nested delegation, descendant status/results, and subtree cancellation.
Parents specify `discovery` or `validation` on every delegation. Children inherit
the root's workspace snapshot, provider profile and applicable tools. Features marked unavailable to subagents are
removed. Child inputs contain their task, not an implicit copy of the parent's
conversation. Provider credentials and canonical storage stay on the app server.

## Flow boundary

`Flow` defines delegation admission and progression from a durable `Run` to typed
`Directive`s. `Lineage` is the first implementation. `Registry` keys policies by
name and version; every run persists that exact selection. Register another
compiled policy through `SessionRuntime::with_swarm_flows`. Unsupported persisted
versions remain blocked rather than silently running a different policy.

The store validates transitions, owns identities and receipts, and preserves
parentage independently of policy. The session adapter consumes dispatch/control
intents through the guest proxy. Policies do not hold providers, launch processes,
open Hive inventory or write canonical guest checkpoints. This allows a different
flow to reuse persistence and execution without changing the agent loop.

## Host integration

`SessionRuntime::swarm()` exposes the host-only coordinator. Call `start` with a
fresh root assignment, server-private inference profile, selected flow, and task
after creating the session and staging its resources. The harness replaces the
root template runner ID with an allocated runner.
The root assignment ID is also the run's idempotency key. The app server runs
the reconciliation scheduler once per second. `get` reads the canonical lineage;
`cancel` requests cancellation of the entire run.

`swarm_delegate`, `swarm_status`, and `swarm_cancel` are provided only to agents
with a Swarm assignment. The authenticated assignment supplies caller identity;
model arguments cannot choose a workspace, provider or runner. Status queries
are scoped to the caller and descendants. New tool-call identities obtain fresh
observations; retries of the same operation reuse its receipt. Aggregate results
are bounded, and individual descendants can be queried directly.

The harness resolves each agent's purpose against the session's saved Discovery
or Validation cluster. It filters by workspace and cluster membership, ranks
reachable app servers by available RAM, then available disk, with host ID as a
stable tie-breaker. Server members include their virtualization resources; explicit
VM/container members include only those resources. Local Only selects local
virtualization resources. There is no implicit host-execution fallback.

On each host, registered enabled VMs with matching workspace/purpose are preferred
to containers. Within either kind, existing prepared runtimes are preferred. The
resource owner reserves slots atomically against Max Concurrent Agents, across
Swarms and origins. Existing capacity is filled before a container template with
auto-scaling enabled creates another instance. VMs are started and reused, never
cloned. A container template without auto-scaling uses one physical container;
origin runners share its capacity. Workers remain Queued when eligible capacity is full or RAM admission fails,
and the scheduler retries them under their original identities. String-only
delegations retain their existing behavior; admitted planned tasks additionally
retain task and attempt records.

The execution host polls physical guest memory every five seconds and maintains
a worker-weighted average over its latest 12 successful polls (samples expire
after five minutes). Hyper-V uses assigned VM memory, Tart uses its host process
resident memory, and Docker/Podman use container memory statistics. Shared
physical guests are counted once across origin runners. These are workload
estimates, not OS memory limits. Native telemetry failures are unknown, not zero.

Admission forecasts one more worker using the average plus 25%, with a 64 MiB
minimum average or a 1 GiB cold-start average when no recent samples exist. Known
Hyper-V startup RAM raises that forecast when necessary. It leaves 10% of total
host RAM free (at least 512 MiB), in addition to charges for pending placements.
RAM admission and slot reservation are atomic across origins. Pending memory is
charged until canonical guest-loop activity has settled for 30 seconds and a
physical memory sample includes that worker. Lost acknowledgements replay the
same reservation. A RAM rejection tries other eligible app servers even below
Max Concurrent Agents; an uncertain existing placement is never moved merely
because memory became scarce. Upgrade paired app servers together for compute
protocol 2; compute schema 2 preserves and budgets existing reservations.

`swarm-compute` schema 2 stores placement intents, owner reservations, warm runtime
identities and launch receipts. Version 2 of `/v1/swarm/compute` authenticates
paired app servers and derives ownership from their tokens. No peer credentials,
provider configuration or host paths enter model-visible Swarm records.

Native startup supports PowerShell Direct for registered Hyper-V VMs with saved
guest credentials, Tart Guest Agent, Docker and Podman. Install the matching
versioned runner package on each execution app server: extract each archive into
`<app-server-data>/guest-packages/<target>/`, retaining `manifest.json` and its
named binary. `BEALE_GUEST_PACKAGES` overrides that package root. Set
`BEALE_GUEST_PROXY_URL` on the origin to its guest-reachable WebSocket route, for
example `wss://runner.example.test/v1/runners/connect`. This is host-wide setup;
individual agents receive all configuration from the harness. The launcher
checks package hashes, platform, versions, launch protocol 1, and required shells
before dispatch. Rebuild older packages without a `launch_protocol` manifest
field; they are rejected before startup.
Minimal images without Bash or Windows PowerShell require an appropriate image.

Warm guests remain running after slots are released; automatic idle shutdown is
not implemented. Concurrent workers share their virtualization resource; this
does not introduce worker isolation. New Research/session transcript integration
and guest Runbook/verifier orchestration remain separate. Ordinary session turns
are not implicitly converted into Swarms.

## Recovery and completion

The app-server-owned database uses Swarm schema 10. Migration 6 adds durable task
decisions and replay receipts without changing existing plans or attempts.
Migration 5 adds task admission receipts and enqueue-time indexing.
Portable run schema 2 and delegation inputs
include compute purpose; migration preserves the inherited purpose of old runs
and their delegation receipts. Delegation inserts the child
and its operation receipt atomically in `swarm_lineage_receipts`. Upgrading schema
1 renames its receipt table atomically, preserving delegation replay. Tables left
by the removed Swarms implementation are retained unchanged. Dispatch intents are saved before guest
assignment. Guest-runner schema 4 adds atomic dispatch receipts so replay remains
safe after a host crash or after the guest checkpoint advances. Existing guest
wire protocol 1.3 is unchanged.

A parent that has answered waits for descendants to settle; joining does not
rewrite its answer or synthesize a new one. Agents should collect child results
before answering. Failed descendants propagate failure to their parents. A
stopped or interrupted parent requests cancellation of descendants. Feature
disablement or session archival also requests cancellation.

Stop is a request, not proof of termination. Queued work can be cancelled without
dispatch. Dispatched work remains unresolved until the guest journal establishes
its outcome. Lease expiry or an indeterminate operation never creates a new
attempt. Runner process replacement and execution reconciliation continue through
the existing guest protocol. A socket reconnect alone is not a restarted process.

Placement is saved before contacting a remote resource owner. Lost reservation or
launch responses replay the same intent, never allocate elsewhere. Startup
preparation is retryable; a process-launch attempt is durably recorded before
spawning and is not automatically repeated after an ambiguous failure. A guest
must complete enrollment before assignments are dispatched. Known completion
releases capacity, including while its lineage waits for descendants; lease
expiry and unresolved execution keep their reservations. Cancellation during
startup is rechecked before dispatch. Interrupted process replacement still uses
the host reconciliation API; this launcher does not infer a restart from silence.

## Verification

From `beale-v2`:

```text
cargo test -p beale-swarm -p beale-sessions --all-features
cargo test -p beale-sessions --no-default-features
```

Synthetic tests cover nested lineage, concurrent delegation replay, host restart,
lost dispatch acknowledgement, sibling/workspace boundaries, feature inheritance,
queued cancellation, lease uncertainty, descendant completion, failure propagation,
alternate versioned policies, placement ordering, purpose routing, capacity
races, pending-start cancellation and lost allocation/launch replies. No live
provider or guest infrastructure is used. Native virtualization adapters still
require platform smoke tests.

### Operator task entry

Protocol 3.12 uses authenticated JSON `/v1/swarm/tasks/create` with an operation
ID, workspace, task spec, boolean `queue` and nullable `cluster_id` (Local Only).
Cluster admission validates the workspace, Discovery/Validation purpose and membership. Registered workspace and feature
scope checks precede access. No active run, parent agent or configured provider
is required to save the queue intent. The accepting-agent endpoint is removed.

Migration 7 adds `swarm_manual_tasks`: stable run, session, agent and attempt IDs,
queue time, server-private prepared configuration and a retry timestamp. Creation
and the queue intent commit atomically; identical request retries reuse them.
The harness merges manual startup intents into the existing priority/FIFO dispatch
order, reconciles capacity first, and uses the existing RAM and concurrency
allocator. A task has no execution attempt or run while waiting for capacity.
After guest readiness, session/run/root/attempt creation commits in one transaction.
A crash or lost reservation response replays the same intent and placement.

Startup uses the app server's default research model (the shared default lead-model
selection), the saved cluster and the task's Discovery/Validation purpose.
It assembles enabled feature tools/guidance and portable plugin resources, retains
canonical staged files (including publications without host files), refreshes `workspace.json`,
`AGENTS.md` and `RULES.md`, and retains provider configuration on the server. Preparation errors
leave a visible queued reason and retry after 30 seconds; dependency waits retry
after five seconds. Disabled or removed workspaces do not start new runs. Known
invalidations discard undispatched intents and release reservations. Existing
uncertain guest executions retain their normal reconciliation rules.

The form can save a plan without queueing. Once execution finishes, normal task
completion/invalidation assessment rules still apply; a completed agent response
alone is not a completed task. Guest wire and task document schemas are unchanged.

Migration 8 adds `swarm_task_compute`, including choices for plans saved without
queueing. Existing manual tasks retain Local Only. Task creation and compute
selection commit together; the session selection commits with run startup. The
allocator honors the saved task choice even when a later attempt joins another
run. Full, disconnected or no-longer-eligible clusters leave work queued without
redirecting it to Local Only. Identical submission retries remain valid after
inventory changes. Desktop and app servers must be updated together for protocol
3.12; guest wire and model-facing task schemas are unchanged.

Task details show the selected compute cluster, including inherited run selections.
Protocol 3.13 adds authenticated `POST /v1/swarm/tasks/compute` edits with operation
IDs and expected task revisions. Only queued tasks whose current attempt has not started
or dispatched execution can change cluster; choices must match workspace and
Discovery/Validation purpose. Refreshing stale data cannot bypass host validation.
The editor retains an interrupted request for Retry, including after execution starts.

Swarm-compute schema 3 journals edit receipts and reservation replacement intents.
The scheduler fences edits against startup, releases any old reservation before
reallocation, and uses a fresh reservation identity even when returning to the
same host. Lost release acknowledgements keep the task queued until reconciled.
Task and guest wire schemas remain unchanged; rebuild Desktop and hosts together.

Task details provide **Cancel Task** for queued work that has not started execution.
Cancellation retains task and attempt history under Done, removes manual startup
intents from the queue, and cancels the associated queued agent without stopping
its parent. Started or uncertain executions cannot use this action. Interrupted
requests retain their identity for Retry; the host checks task revision and
execution state while holding the scheduler and dispatch locks.

Protocol 3.14 adds authenticated `POST /v1/swarm/tasks/cancel` and cancellation
eligibility in task details. Swarm-compute migration 4 persists cancellation
receipts and capacity cleanup intents. The harness retries lost reservation
release acknowledgements across restarts, including cancellation during a pending
compute change. Rebuild Desktop and app servers together. Task and guest schemas
remain unchanged.


Task details provide **Requeue Task** for cancelled or failed tasks whose prior
execution is reconciled. Requeue preserves the task, plan, priority, compute choice,
and all previous attempts. The harness admits a fresh run and attempt by priority
when capacity is available, without requiring an active parent agent. The current
queued attempt can be cancelled or moved to another eligible cluster even when an
older attempt executed. Unavailable saved clusters leave the task queued.

Protocol 3.15 adds authenticated `POST /v1/swarm/tasks/requeue` and requeue
eligibility in task details. Swarm migration 9 archives replaced startup intents,
retains original creation-to-attempt links, and stores replayable requeue receipts.
An interrupted request retains its exact identity for Retry, including after the
new attempt starts. Task and guest wire schemas and Swarm-compute schema 4 are
unchanged. Rebuild Desktop and app servers together.


The harness automatically queues one assessment task per completed ordinary task
attempt. It inherits the source priority, compute purpose and effective cluster,
starts an independent run through the normal capacity queue, and needs no active
parent. Existing waiting completions are recovered on the next scheduler pass.
Source links and startup intents commit atomically; repeated ticks or restarts
cannot create another assessment for the same attempt.

An assessment reads the source plan, exact attempt and evidence, then records a
revision-checked completion or invalidation decision on the source task. The
source stays Waiting until that decision. A successful assessment execution moves
its own task directly to Completed if the source is resolved; it never schedules
another assessment. Finishing without a decision instead marks the assessment
Failed and leaves the source Waiting. Failed or cancelled assessments can be
requeued with their source link and history intact. Unstarted assessments are
retired if another agent has already resolved the source. Assessment is not a
verifier verdict or independent proof of a vulnerability.

Protocol 3.16 adds harness-derived `Origin::Assessment` provenance with source
task and attempt IDs. Agents cannot request this exemption through task creation.
Swarm migration 10 persists unique assessment links; task document schema 1 and
guest wire versions remain unchanged. Rebuild Desktop and app servers together.

Swarm is enabled by default when compiled, unless a saved toggle disables it.
Protocol 3.19 advertises separate task-list and assessment tools; workspace scoping,
canonical decisions and replay receipts are unchanged.
