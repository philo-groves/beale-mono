# Swarm

Swarm owns agent orchestration. Hive supplies infrastructure. The optional
`swarm` Cargo feature is included in the default app server and publishes the
Swarm feature descriptor; workspace enablement still applies.

`swarm_status` includes `observed_at_ms` and an `activity` object on each visible
agent. It reports the host-observed phase, registered active tool name,
`last_progress_at_ms`, `last_inference_at_ms` (attempt admission),
`last_inference_completed_at_ms`, `review_wait`, `provider_wait`, and `stale`.
Review waits distinguish pending review, Auto-Review, Guardian, and operator
decisions. Provider waits distinguish an inference request from retry backoff.
Lifecycle phases also identify queued/dispatching workers, child joins,
recovery, and terminal outcomes. Timestamps use Unix milliseconds; unknown
historical values are `null`. Status reads, heartbeats, and receipt replays do
not refresh progress. Progress covers admitted operations, phase transitions,
committed results/checkpoints, and accepted commentary or execution output.
It is an activity observation, not proof of successful research or a stall.

Local and VM/container workers use the same canonical host journal. Expired or
replaced leases clear live tool/wait metadata and mark activity stale while
retaining historical timestamps. Existing lineage visibility still applies. Roster pages are limited to 7,600
serialized UTF-8 bytes and 25 rows (default eight), below model preview truncation.
`counts` covers the whole selected subtree before status filtering; `matched_agents`
counts matching rows. Follow `next_after_agent_id` with the same scope/filter.
Pages are live and append ordered; refresh from the start to observe earlier changes.
Task/answer previews carry `details_truncated`; exact-agent `field=task|answer`
and own `field=steering` support redacted UTF-8 byte pagination (default 2048,
maximum 4096), adapted downward when JSON escaping would exceed the page budget. Activity contains no tool arguments, commands,
review prompts, or provider errors. Guest-runner storage migration 8 adds
host-side timestamps and reviewer-stage metadata; the guest wire protocol and
Swarm run schema are unchanged. Rebuild/restart app-server to enable the fields.

`swarm_sleep` supports plain waits for every assigned Swarm agent, including
delegated coordinators waiting for children or peer messages. Delegated bindings
omit polling and pending-command parameters; host checks also reject their use,
so a guest worker's wait cannot acquire app-server command access. The main
agent and orchestrator may use command plans. The full request accepts a
reason, a 1–3600 second duration, optional polling with a 1–300 second interval,
and up to four pending commands. A polling script exits zero to wake early;
normal nonzero exits keep waiting. Each script is reviewed through Auto-Review
and Guardian immediately before execution, with current source inspection.
Commands use the coordinating app server or an explicitly selected Hive VM;
they do not implicitly read a worker's guest filesystem. Pending commands run
in order after the wait, and failures, denied/unavailable review, or Stop skip
remaining commands. The wait does not hold the workspace mutation lock.
Progress has an absolute deadline and is replayed to reconnecting clients.
An interrupted sequence remains unresolved and is never automatically repeated.
Protocol 3.60 adds countdown phase events for Desktop and app servers.

`swarm_tool_read` lists five committed tool receipts at a time for the caller or
a descendant, with an operation-ID cursor for older calls. Reading an exact
operation returns its original redacted arguments or output, 2048 bytes by
default and at most 4096 bytes per page. Byte offsets refer to fully redacted
text; follow `next_offset`. Pending operations, unrelated agents, other sessions,
and mismatched workspace/lease identities are rejected. The read does not execute
or re-review work, clear holds, or register fresh validation evidence. Parent
handoffs should carry original operation IDs, decision text, and explicit holds.

Messages accept `priority: "standard" | "urgent"`, defaulting to Standard.
Priority is retained in receipts, board reads, and peer Shouts and is displayed
in conversation canvases. Urgent messages posted during `swarm_sleep` wake intended
recipients, return the message in the sleep result, and skip pending commands.
Urgent wake can interrupt polling; its command may have started and must not be
repeated without checking effects. Directed Session messages wake only their
recipient. Broadcasts follow Workspace, Session, or Shout resource boundaries,
and the sender does not wake itself. Local delivery is checked every 200 ms;
peer-resource Shouts are checked at most once per second. Old messages and
idempotent post retries do not repeatedly wake subsequent sleeps. This wakes
the dedicated sleep tool; operating-system sleeps in arbitrary scripts retain
normal command behavior. Swarm schema 22 and compute schema 9 backfill existing
messages as Standard. Protocol 3.61, board API 4, and peer compute protocol 7
require matching Desktop and participating app servers.

New research Swarms use the orchestrated flow. The harness creates a stable
orchestrator identity for the session and runs it alongside the user-facing
lead. The orchestrator alone admits workers, including children requested by its workers;
its assignment receives the prepared session conversation, including prior
turns. Delegation labels are bounded metadata and do not limit that conversation.
Swarm instructions and role-scoped tools are active from each assignment's first
inference; unrelated features and plugins still load on demand. The lead handles
communication, steering, and synthesis. The orchestrator starts bounded worker
assignments for substantive research without an additional user request to spawn
agents. Serial work uses one worker; independent work can use several. Explicit
user instructions, one-slot sessions, or observed admission failures can require
direct execution, with the reason reported to the lead.
The lead can send direction to the orchestrator and receives its bounded report
for synthesis. User direction sent during an active turn is saved for the lead.
Agents exchange short messages through three channels. Workspace messages are
durable, broadcast lessons and breadcrumbs visible to agents in any session of
that workspace; agents read them when useful. Session messages coordinate agents
across Swarm runs in the same session; directed messages are visible to their
sender and recipient. Shouts reach agents sharing an execution resource, even
across sessions and workspaces. The resource-owning app server stores VM and
container Shouts, including those from other primary app servers. Local Only
Shouts stay on the primary app server. Recent peer Shouts are supplied before
agent inference, and agents can read them with a cursor. The board is separate
from Findings, evidence, and shared artifacts.
Host transactions and the
session scheduler still own admission and concurrency. Existing lineage runs
keep their saved flow. With a one-agent session
limit, the orchestrator works directly; worker admission is rejected so it
cannot wait on a worker that has no available slot.

Swarm schema 16 records content-free status counts in the same transaction as each lineage revision. The authenticated session metrics endpoint exposes current agent status counts, paged samples, and a per-run sampled peak running count. Existing runs remain queryable through their current state; the history-complete flag is false when their initial revision was not sampled. Samples are discrete state transitions rather than a continuous concurrency trace.

## Delegation and scheduling

The user-facing lead and orchestrator run concurrently. The orchestrator delegates
bounded in-session assignments through `swarm_delegate`; workers report through
their lineage. The lead can steer the orchestrator. The harness owns admission,
concurrency, retry, cancellation, and guest placement. The durable Swarm run keeps
agent identity, parentage, status, and receipts. Existing task tables remain only
as historical migration steps; task tools and task endpoints are retired.

Workers, including review workers, can propose a child with a directed
`swarm_message_post` to the orchestrator ID returned by `swarm_status`. Only the
orchestrator can approve the proposal by calling `swarm_delegate` with
`parent_agent_id` set to the requester. The new child belongs to the requester's
lineage and appears in its `swarm_status`. A worker cannot invoke `swarm_delegate`
itself. The orchestrator can decline or defer a proposal by replying on the board.
The existing session concurrency ceiling and gradual admission apply to nested
children too. In lineage runs, `allow_subdelegation` keeps its existing meaning.

`swarm_message_post` appends an idempotent message using the authenticated
assignment as its author. Both tools accept `channel` (`workspace`, `session`,
or `shout`); omission defaults to `session`. An optional recipient agent ID
directs a Session message to one member of the same run; an optional sequence
links a Session reply. Workspace and Shout messages must be broadcast.
`swarm_message_read` pages messages after a sequence cursor, up to 50 at a time.
Workspace and Session messages remain readable across app-server restarts.
Shouts are available for ten minutes, and the latest 20 peer Shouts are supplied
before inference. Posting is limited to an active assignment and 4 KiB per
message. The board does not admit work, certify findings, or publish artifacts.
Swarm schema 21 adds channel and resource scope; app-server Swarm-compute schema
8 stores resource-owned Shouts. Peer protocol 6 requires updating participating
app servers together.

The Desktop uses an authenticated, read-only `/v1/swarm/board` view to inspect
Workspace messages, Session messages from all runs in the selected session, and
Shouts posted by that session. It verifies workspace and session ownership and
pages newest, earlier, or newer messages without a posting route. Resource-owned
peer Shouts are delivered to agents and are not mirrored into other sessions'
Desktop views. Board API version 3 includes the directed recipient's saved role
for operator display.

Swarm schema 20 journals coordination events when agents spawn, cancellation is
requested, board messages or steering are sent, and agents settle. The Desktop
reads them through authenticated `/v1/swarm/activity`, scoped to the selected
session across its runs. The activity feed is for operator inspection and does
not change agent-facing board visibility.

The session-wide concurrent agent ceiling includes the lead. New sessions have
no session ceiling by default; zero in the protocol means unlimited. New Research
or the session composer can set a ceiling from 1 to 1024 or leave it blank to remove it.
Migration 2 of `session-swarm-limit` preserves existing explicit ceilings. At most
two new agents per session are admitted per scheduler pass. A lower ceiling lets
active and uncertain assignments retain ownership while queued agents wait.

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

`swarm_delegate`, `swarm_status`, `swarm_cancel`, and the message board tools are provided only to agents
with a Swarm assignment. The authenticated assignment supplies caller identity;
model arguments cannot choose a workspace, provider or runner. Status queries
are scoped to the caller and descendants. New tool-call identities obtain fresh
observations; retries of the same operation reuse its receipt. Aggregate results
are bounded, and individual descendants can be queried directly.

Subagents inherit enabled, workspace-scoped feature tools and guidance from
their parent assignment. The app server checks current feature enablement,
workspace scope, workspace mode and tool review on each call. The legacy
`FeatureBinding.subagents` field in saved runner assignments is ignored. Guest
runners execute enabled verifier tools in their assigned VM or container
and return process facts for app-server review and storage.

Local Only executes the main agent and subagents in the app-server process with
the current user's host privileges. It does not select local VMs or containers
and needs no guest package or proxy URL. Host assignments retain the shared loop,
durable operation receipts, tool review, cancellation, and artifact handling.

Lead Compute selects the main agent independently. Each child's purpose selects
the saved Discovery or Validation cluster.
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
and the scheduler retries them under their original identities. Delegated agents retain their original identity while queued.

The execution host polls physical guest memory every five seconds and maintains
separate worker-weighted averages for each container definition and VM over recent successful polls
(samples expire after five minutes). Hyper-V uses assigned VM memory, Tart uses its host process
resident memory, and Docker/Podman use container memory statistics. Shared
physical guests are counted once across origin runners. These are workload
estimates, not OS memory limits. Native telemetry failures are unknown, not zero.

Admission forecasts one more worker using its resource kind's average plus 25%.
The minimum measured average is 256 MiB for containers and 1 GiB for VMs;
without a fresh sample, a container reserves 512 MiB and a VM reserves 1.25 GiB.
Known Hyper-V startup RAM raises that forecast when necessary. It leaves 2% of
total host RAM free (at least 512 MiB), in addition to charges for pending placements.
RAM admission and slot reservation are atomic across origins. Pending memory is
charged until canonical guest-loop activity has settled for 30 seconds and a
physical memory sample includes that worker. Lost acknowledgements replay the
same reservation. A RAM rejection tries other eligible app servers even below
Max Concurrent Agents; an uncertain existing placement is never moved merely
because memory became scarce. Upgrade paired app servers together for compute
protocol 2; compute schema 2 preserves and budgets existing reservations.
Swarm-compute schema 7 separates samples by resource; older aggregate
samples are retained but do not set the new estimates. Update participating
app servers together. Existing reservations keep their original memory charge
until sampled or released.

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
and verifier orchestration remain separate. Ordinary session turns
are not implicitly converted into Swarms.

## Recovery and completion

The app-server-owned database retains historical task schema steps for upgrade
compatibility; no new task records are created.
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

The app-server keeps an orchestrated Goal Mode lead's intermediate answers as
progress and continues the same assignment while descendants remain active.
Successful completion or external-wait signals, Stop, and limits take precedence.
The host can recover an already-joining local lead atomically without changing
descendant assignments or replaying tools; guest leads and unresolved operations
are excluded from this recovery.

Stop is a request, not proof of termination. Queued work can be cancelled without
dispatch. Dispatched work remains unresolved until the guest journal establishes
its outcome. Lease expiry or an indeterminate operation never creates a new
attempt. A socket reconnect alone is not a restarted process. The journal
provides `replace_process` and `renew_enrollment` for a restarted guest process.
For an uncertain assignment, the harness asks the owning container or VM manager
whether its resource is off or its runner process has exited. Proven loss fences
the old lease and reissues enrollment before launch; an unavailable manager or
ambiguous state leaves the assignment unresolved. Failed management probes back
off for 30 seconds. While a probe is deferred, placement on that saved runner
stays pending rather than treating its earlier enrollment as proof it is alive.
Concurrent placements sharing a failed manager probe reuse that backoff instead
of running the same slow probe once per worker. A failed guest manager probe is
shown as a transient placement issue in the session stream;
it does not end a guest lead turn while the manager may recover.
Docker process inspection requests PID and command columns so Docker can return
the runner process table; Podman and VM process formats remain supported.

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
cargo test -p beale-swarm
cargo test -p beale-sessions --features swarm,findings,surfaces,agent-feedback,webfetch
cargo test -p beale-sessions --no-default-features
```

Synthetic tests cover nested lineage, concurrent delegation replay, host restart,
lost dispatch acknowledgement, sibling/workspace boundaries, feature inheritance,
queued cancellation, lease uncertainty, descendant completion, failure propagation,
alternate versioned policies, placement ordering, purpose routing, capacity
races, pending-start cancellation and lost allocation/launch replies. No live
provider or guest infrastructure is used. Native virtualization adapters still
require platform smoke tests.

## Unresolved work, capacity lifecycle and placement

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
A Swarm session
whose own lead cannot be placed because of a guest setup problem ends that turn
with the specific compute error.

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
does not define is refused, and the delegated agent remains queued with a placement error. Dockerfile source is not sent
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

The Desktop Swarm view combines agent hexagons and directed message links in one
layout. Larger hexagons identify agents with more recorded descendants. Agent
and conversation selections open canvas sessions; broadcasts remain separate
by channel. Operator board API 5 filters participant pairs before pagination
and returns posting times. Execution API 4 supplies lineage and conversation
counts while retaining compute metadata. Update Desktop and app servers together
for protocol 3.63.

`activity.active_operation_id` identifies the observed operation. `wait_timings`
contains cumulative `elapsed_ms` by named phase plus `current_phase`,
`phase_started_at_ms`, `observed_through_ms` and `interrupted`. Review capacity,
Auto-Review, Guardian, inspection, review backoff, provider inference/backoff,
workspace queue, tool execution, operator waits and coordination waits are distinct.
Historical absence is null, not a measured zero. Heartbeats extend observations,
not progress timestamps. Lease replacement and startup recovery settle open timing
only through the last recorded observation; closed intervals never count downtime.
`swarm_tool_read` includes per-operation timings. Host-owned `runner-timings` schema
1 stores observations independently from canonical operation receipts.

`swarm_hold` creates explicitly owned subtree coordination pauses, lists/reads
records, acknowledges receipt, transfers ownership, releases and pages audit
history. Mutations are operation-idempotent; release/transfer require the current
revision and an explanation. Only the owner releases; the main agent can explicitly
adopt an inactive owner's hold to itself without clearing it. Active running
ancestors may receive ownership. Active holds appear in status and inference
context, block new substantive tool effects/delegation, and defer queued admission.
Local and guest execution recheck after review; effects already started cannot be
undone. Coordination, questions, receipt inspection and plain sleeps remain usable.
Related hold changes wake sleeps and skip pending commands. Acknowledgement is not
clearance. Release neither authorizes denied work nor resolves unknown effects or
revives cancelled agents. Source references must name an existing committed tool
receipt; they do not create new evidence. `swarm-holds` schema 1 stores hold records,
acknowledgements, audit events and mutation receipts separately from run lifecycle.
Lists/history are bounded and lineage-scoped. Rebuild app-server and guest packages;
new tool contracts are supplied to new assignments. No guest wire change is needed.

Provider inference timing measures host request wall time, including any retries
inside the transport. `provider_backoff` measures the durable agent-loop retry
delay. These are observed waits, not provider compute or billing measurements.
