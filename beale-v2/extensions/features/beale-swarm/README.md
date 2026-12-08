# Swarm

Swarm owns agent orchestration. Hive supplies infrastructure. The optional
`swarm` Cargo feature is included in the default app server and publishes the
Swarm feature descriptor; workspace enablement still applies.

Swarm schema 16 records content-free status counts in the same transaction as each lineage revision. The authenticated session metrics endpoint exposes current agent status counts, paged samples, and a per-run sampled peak running count. Existing runs remain queryable through their current state; the history-complete flag is false when their initial revision was not sampled. Samples are discrete state transitions rather than a continuous concurrency trace.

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

The harness enforces a durable session-wide concurrent agent ceiling, including the lead. The default is 20, and New Research or the session composer can adjust it from 1 to 1024. At most two new agents per session are admitted per scheduler pass. A lower ceiling lets active and uncertain assignments retain ownership while queued agents wait. A higher ceiling permits further queued admissions on the next pass. Models receive the initial ceiling in Swarm guidance and can read the current ceiling through `swarm_status`; task creation should follow independent authorized work rather than fill idle slots with invented tasks.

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
completion assessment. The harness schedules an isolated assessor subagent in the same run. `TaskStore::complete` records a bounded host assessment
against its expected revision after a known completed attempt; only then can
dependencies dispatch. It does not infer that a vulnerability claim is verified.
Free-text invalidation conditions are supplied to the agent as plan context.
The harness does not execute those conditions as predicates or infer new scope.

Swarm migration 13 records a host-prepared continuation from a completed worker
assignment to a new assignment within the same run, agent, session and task
attempt. The source checkpoint and runner journal entry remain immutable. The
successor starts with the prior conversation and feedback, and ordinary dispatch
can resume it after restart. A receipt makes repeated handoffs return the same
assignment and rejects changed feedback. Swarm migration 14 stores one assessor
per completed worker segment and retries failed assessors within the run.

### Agent task tools

Direct `swarm_delegate` children cannot delegate again unless their parent sets
`allow_subdelegation: true` when creating them. The default is false, including
for children saved before this field existed. Grant it only to children that must
coordinate independent work. Review assignments should report their own analysis
without spawning subreviews. Planned task workers retain delegation ability;
their harness-created assessors cannot delegate.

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
for completion assessment by a harness-scheduled assessor subagent after its attempt settles.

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

Subagents inherit enabled, workspace-scoped feature tools and guidance from
their parent assignment. Task-worker and assessor role restrictions on Swarm
orchestration tools still apply. The app server checks current feature enablement,
workspace scope, workspace mode and tool review on each call. The legacy
`FeatureBinding.subagents` field in saved runner assignments is ignored. Guest
runners execute `findings_verify` and `runbook_run` in their assigned VM or
container and return process facts for app-server review and storage.

Local Only executes the main agent and subagents in the app-server process with
the current user's host privileges. It does not select local VMs or containers
and needs no guest package or proxy URL. Host assignments retain the shared loop,
durable operation receipts, tool review, cancellation, and artifact handling.

Lead Compute selects the main agent independently. Each child's purpose selects
the saved Discovery or Validation cluster, unless its task has a compute override.
Only explicit VM/container members select guest execution; server membership does
not expand into virtualization resources. A local server member selects the host.
Remote host-process execution is not implemented; select explicit VM/container
members to execute on remote app servers. For guests, the harness filters by
workspace and membership and ranks reachable app servers by available RAM, then
available disk, with host ID as a stable tie-breaker. Unavailable guest capacity
never falls back to host execution.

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

Optional guest startup supports PowerShell Direct for registered Hyper-V VMs with saved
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
Linux images require Bash, `sh`, or zsh; Windows images require PowerShell. Plain Alpine provides `sh`. Container definitions can carry a user-approved Dockerfile; the owning app server builds it without local files in the context before probing and launching the local image. Peer compute protocol 3 carries this source and requires participating app servers to update together.

Warm guests remain running after slots are released; automatic idle shutdown is
not implemented. Concurrent workers share their virtualization resource; this
does not introduce worker isolation. New Research/session transcript integration
and guest Runbook/verifier orchestration remain separate. Ordinary session turns
are not implicitly converted into Swarms.

## Recovery and completion

The app-server-owned database uses Swarm schema 14. Migration 6 adds durable task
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
wire protocol is currently 1.6.

A parent that has answered waits for descendants to settle; joining does not
rewrite its answer or synthesize a new one. Agents should collect child results
before answering. Failed descendants propagate failure to their parents. A
stopped or interrupted parent requests cancellation of descendants. Feature
disablement or session archival also requests cancellation.

Stop is a request, not proof of termination. Queued work can be cancelled without
dispatch. Dispatched work remains unresolved until the guest journal establishes
its outcome. Lease expiry or an indeterminate operation never creates a new
attempt. A socket reconnect alone is not a restarted process. The journal
provides `replace_process` and `renew_enrollment` for a restarted guest process,
but the harness does not call them yet: a guest whose process restarts, or whose
lease expires, stays unresolved until an operator cancels and requeues its work.

Placement is saved before contacting a remote resource owner. Lost reservation or
launch responses replay the same intent, never allocate elsewhere. Startup
preparation is retryable; a process-launch attempt is durably recorded before
spawning and is not automatically repeated after an ambiguous failure. A launch
that fails before any guest process could start is launched again. A guest
must complete enrollment before assignments are dispatched. Known completion
releases capacity, including while its lineage waits for descendants; lease
expiry and unresolved execution keep their reservations. Cancellation during
startup is rechecked before dispatch. This launcher does not infer a restart
from silence.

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
Cluster admission validates the workspace and membership. Registered workspace and feature
scope checks precede access. No active run, parent agent or configured provider
is required to save the queue intent. The accepting-agent endpoint is removed.

Migration 7 adds `swarm_manual_tasks`: stable run, session, agent and attempt IDs,
queue time, server-private prepared configuration and a retry timestamp. Creation
and the queue intent commit atomically; identical request retries reuse them.
The harness merges manual startup intents into the existing priority/FIFO dispatch
order, reconciles capacity first, and uses the existing RAM and concurrency
allocator. A task has no execution attempt or run while waiting for capacity.
After the selected host route or guest is ready, session/run/root/attempt creation commits in one transaction.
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


The harness schedules an isolated assessor subagent in the completed task worker's
run and session. Its prompt contains the task and attempt IDs without the
worker's conversation. It independently inspects the plan, report and evidence,
then records a revision-checked completion or invalidation decision when
supported. If more work is needed, its answer becomes feedback to the same
worker, preserving that worker's conversation and task attempt. Failed
assessors retry in the same run, up to three assessors per worker segment; after
that the task is Failed and eligible for requeue. A cancelled assessor is not
replaced: its task becomes Cancelled and can be requeued. Assessment is not a verifier verdict.

Swarm migration 14 records assessor identities per worker segment. Existing
assessment tasks and migration 10 links remain readable, but no new assessment
tasks are scheduled. Task document schema 1 and guest wire versions are unchanged.

Swarm is enabled by default when compiled, unless a saved toggle disables it.
Protocol 3.19 advertises separate task-list and assessment tools; workspace scoping,
canonical decisions and replay receipts are unchanged.

## Unresolved work, capacity lifecycle and placement

Task details provide **Abandon Execution** when a dispatched execution is stuck:
its lease expired, a host operation was left indeterminate, or a requested stop
was never acknowledged. Abandoning fences the lease so that runner can commit
nothing further and records the assignment as interrupted. The ordinary
reconciliation pass then fails the attempt, releases its capacity and makes the
task eligible for Requeue. It never starts replacement work and does not claim
that a guest process stopped. Healthy running work cannot be abandoned.
Protocol 3.32 adds authenticated `POST /v1/swarm/tasks/abandon` with an
operation ID and expected task revision, plus `can_abandon` and
`placement_issue` in task details. Receipts replay after restart. Non-task
lineage agents have no equivalent operator action yet.

Swarm-compute schema 6 gives reservations a lifetime on the resource owner.
Repeating a reservation renews it: the origin does so on every placement pass
and about once a minute while dispatched work runs. An undispatched reservation
that is not renewed for 10 minutes, or a dispatched one whose origin has been
silent for an hour, is reclaimed, including reservations of removed peers and of
session turns that ended before dispatch. The origin releases placements it no
longer asks for. A guest session releases its reservation when setup fails or
the turn is stopped before dispatch.

A runtime whose launch is known to have stopped before spawning a runner can be
launched again by its next reservation. An attempted launch retains its receipt
after its reservation ends, because an idle connected runner may still exist.
A changed non-scaling
container definition is usable as soon as work on the previous definition has
been released; the previous container remains operator-managed.

Guest setup runs per runtime, so one image build does not delay other guests,
and it completes even when the requesting peer stops waiting. A scheduler pass
waits a quarter of a second for each placement; longer setup continues in the
background while other dispatch, Stop and cancellation proceed. A failed
placement is retried on the next pass once and then backs off up to 30 seconds.
Task details show a fixed description of the placement problem. A Swarm session
whose own lead cannot be placed because of a guest setup problem ends that turn
with the specific compute error.

A task waiting on an invalidated dependency says so, and a task that is Blocked
only by unfinished dependencies can be cancelled. One attempt goes through at
most five assessor feedback rounds; after that the task is Failed and eligible
for requeue. Rebuild Desktop and app servers together; guest wire and task
document schemas are unchanged.

## Storage limits

Artifact admission counts the sizes a manifest declares. One assignment may hold
4 GiB in unfinished transfers, which also bounds one publication or workspace
download. One workspace may hold 64 GiB across published artifacts and transfers
whose staged bytes have not been reclaimed. The entry that would exceed either
limit ends its transfer with a durable failure result; replaying the transfer
returns the same result. Swarm schema 15 keeps a per-transfer total so admission
does not rescan manifests, and removes it when the transfer is reclaimed. A host
capture for a workspace download is copied before its entries are admitted, so
an oversized selection briefly occupies staging space until it is reclaimed.
There is no operator action that deletes a published artifact; a workspace at
its limit accepts no further publications.

## Container ownership

A container definition belongs to the app server that runs it. That server
keeps the definition in its own inventory with the host `local`, and uses its
own image, Dockerfile, Max Concurrent Agents and auto-scaling for every
reservation, whichever copy the requesting host holds. A requested container it
does not define is refused, the task stays queued, and task details say the
container is not defined on its app server. Dockerfile source is not sent
between hosts.

Other app servers hold a reference with the same ID and the owner's host ID so
the container can join clusters. Desktop saves a remote container on its owning
app server before saving the local reference, and removes it there on a
best-effort basis when the container is removed or moved to another host.
References saved before this behavior have no definition on their host until
they are saved again from Desktop.

A host's inventory is read and edited only by an operator: its local control
token or a Desktop paired with it by authenticator code. Another Hive app
server's token is refused, so a member can neither supply a definition through
a reservation nor write one into the owner's inventory. Desktop needs its own
pairing with a remote app server to save containers there.
