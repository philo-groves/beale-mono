# Beale App Server

Protocol 3.9 adds task sidebar summaries and exact status counts across registered,
Swarm-enabled workspaces through `POST /v1/swarm/tasks/sidebar`, alongside
authenticated, workspace-scoped task inspection through
`POST /v1/swarm/tasks/query` when Swarm is compiled and enabled for the registered
workspace. The read-only version 1 JSON envelope publishes bounded task plans,
cross-run attempt history and recorded assessments. See the
[Swarm documentation](../../extensions/features/beale-swarm/README.md#desktop-inspection).
Update Desktop and app servers together; Swarm database schema is 8.

The app server is Beale's host process. It owns provider credentials, research sessions, workspace records, durable storage, Hive coordination, and research execution. Desktop and other clients connect to it; they do not open its database or run the research engine.

The Rust workspace is rooted at [`beale-v2/`](../../). `beale-core` assembles the server from the crates in `beale-harness/`. The current behavior is defined by the code, contracts, and tests. See the [changelog](../../../CHANGELOG.md) for changes and compatibility notes.

## Run locally

Use Rust 1.99.1, pinned in `beale-v2/rust-toolchain.toml`. From `beale-v2/`:

```sh
cargo run -p beale-core -- serve
```

The server listens on `127.0.0.1:43831` by default. `BEALE_V2_APP_SERVER_ADDR` can select another loopback address and nonzero port. A non-loopback bind is rejected. `GET /v1/health` reports the service and protocol version. Windows provides a notification-area icon with an **Exit** action. The v2 macOS host currently has no menu-bar icon; Ctrl+C stops the terminal process on every platform. The [v2 workspace README](../../README.md) covers running Desktop and the app server together.

The host creates a private control token for local clients. Remote clients use operator-managed Tailscale Serve HTTPS and Hive pairing. The host control API stays on loopback. Pairing issues revocable peer control tokens; provider credentials remain on their original host. Rebuild connected clients and app servers together when their shared protocol changes.

## Data and execution

`BEALE_V2_HOME` selects the private data directory; otherwise the server uses `~/.beale/v2`. It stores host records in `state.sqlite`, extracted Memories in `memories.sqlite`, and diagnostics in `logs/app-server.log`. The log rotates at 5 MiB with three backups. The server prints the active log path at startup. Logs can contain local paths and should be reviewed before sharing.

The server creates `SYSTEM.md` in that directory if absent, preserves operator edits, and rereads it for each session turn. Workspace guidance and authorized scope live in the selected workspace. The app server owns workspace creation, sessions, archives, Quick Chats, feature state, plugin installation, and provider settings. Its storage owners migrate their own schemas; an incompatible database from an earlier v2 development build is left unchanged and requires operator inspection before replacement.

Beale and its tools run with the current user's host privileges. Auto-Review and Guardian review selected tool calls, but they do not provide OS isolation. Run risky target code inside an operator-managed VM or container when isolation is needed. Generated files and verifier output remain candidate artifacts until accepted into durable storage.

Hive VM availability follows registration, enabled state, running state, and workspace scope. Operators provision and start Hyper-V or Tart VMs themselves; Beale does not clone, boot, stop, or delete them. Hyper-V commands use saved Windows guest credentials with PowerShell Direct, or configured OpenSSH when no guest credentials are saved. Tart commands use Tart Guest Agent. Guest commands are invoked once, without automatic retries. The host workspace is not copied into guests.

Hive migrations 7 and 8 remove Can Run and VM Auto-Scaling without changing registration, enabled state, usage, or workspace scope. Legacy clone ownership records are retained for operator reconciliation; existing VMs and partial export files are not removed. Protocol 3.2 retires the run and scaling fields; update connected clients and hosts together. Container scaling preferences are unchanged. Hive migration 9 adds Max Concurrent Agents per VM, defaulting existing registrations to 1. Protocol 3.3 carries the saved value in inventory and accepts optional settings updates; omission preserves the existing value. The positive integer is stored but not enforced.

## Components

| Crate | Responsibility |
| --- | --- |
| `beale-core` | Server startup, route assembly, and host lifecycle |
| `beale-contracts` | Shared protobuf and JSON contracts |
| `beale-storage`, `beale-workspaces` | Host database and workspace registry |
| `beale-sessions`, `beale-agent-loop` | Sessions, turns, and agent execution |
| `beale-providers`, `beale-safety` | Provider access and tool review |
| `beale-fleet` | Peer coordination, host discovery, and virtual-machine settings |
| `beale-extender`, `beale-feature-api` | Plugins and native feature catalog |
| `beale-tools` | Host file and command tools |

The default build includes native features such as Hive, Tracking, Goal Mode, Surfaces, Findings, Runbooks, Memories, Webfetch, and Agent Feedback. Optional features expose tools only when enabled and in scope for the workspace. Their contracts and boundaries live in their crates and tests.

## Checks

From `beale-v2/`:

```sh
cargo fmt --all -- --check
cargo clippy -p beale-core -p beale-fleet --all-targets -- -D warnings
cargo test -p beale-core --bin beale-core
cargo test -p beale-fleet
```

On Linux, `bash scripts/test-runtime-linux.sh` runs the native runtime checks with a temporary home.

Research Tools has been removed, including its catalog, preference endpoints, descriptor metadata, and session prompt guidance. Protocol 3.4 removes those contracts; rebuild Desktop and participating hosts together. Hive migration 10 drops the obsolete settings table. VM guidance and execution remain available.

Workspace registration uses authenticated protobuf `POST /v1/workspaces/register` with an existing directory. It validates `workspace.json` and registers its saved identity without rewriting workspace files. `DELETE /v1/workspaces/{id}` requires the current workspace name and removes only its registry entry; saved sessions and extension settings remain. Protocol 3.5 adds these operations; rebuild Desktop and app-server together.

Guest runner contracts are defined in `beale-contracts::runner`, with shared checkpoint state in `agent_state` and session descriptor projection in `runner_contract`. `SessionRuntime` serves `/v1/runners/connect` using runner-scoped credentials. Its host-only proxy API enrolls runners, assigns work and fences leases; the canonical database stores request fingerprints, cached responses, execution outcomes and checkpoints. Reconnects reuse receipts; interrupted effects remain indeterminate until reconciled. See [Guest runner contract v1](docs/guest-runner.md) for implemented adapters and remaining boundaries. Host-owned workspace/plugin staging, resumable blob transfer and atomic artifact publication are implemented. The [guest executable](../beale-guest-runner/README.md) provides AgentPorts, local base execution and a recovery journal, with reconnect/renewal, heartbeat and lease-scoped controls. The optional [Swarm feature](../../extensions/features/beale-swarm/README.md) coordinates versioned parent/child lineages with durable dispatch, nested delegation, result joins and subtree cancellation. Its harness allocates Discovery/Validation workers from session clusters, enforces Max Concurrent Agents, and starts registered VM guests or selected containers using compatible runner packages. See the Swarm README for host package/proxy setup. Session UI integration and guest Runbook/verifier orchestration remain separate; Hive clusters provide infrastructure.

Hive inventory is stored by app-server compute schema 1. Startup imports `desktop-hive-inventory.json` once, retaining the source file but never using it as a fallback. Authenticated JSON `GET /v1/hive/inventory` and `POST /v1/hive/inventory/edit` expose shared contracts and revision-checked edits. Protocol 3.6 adds compute selections to session submission/detail; sessions retain their selection and recurring jobs inherit it. Local Only remains available in both purposes. Swarm allocation consumes these selections; ordinary session turns retain their existing execution routing.


Research sessions use host-owned session-recovery schema 1. A submission's `x-beale-turn-id` is a durable idempotency key: replay the identical request to attach to the same work; changed requests conflict. Streaming responses advertise `x-beale-session-recovery: 1` and accept `x-beale-after-event`, the number of fully consumed events. Events are persisted before delivery, independently of client connections. `GET /v1/sessions/{id}/recovery` returns the original pending submission for reattachment after a client restart. Protocol 3.7 adds this lookup and recovery progress events; rebuild Desktop and hosts together.

Ordinary session turns checkpoint the shared agent loop, tool activity, reasoning, usage, and Goal Mode signal in the canonical database. Tool intents precede execution; completed provider responses and tool results precede checkpoint acknowledgement. Final transcript commits atomically mark their recovery receipt, preventing a lost final response from repeating a turn. Startup resumes pending sessions and automation occurrences under their original identities. Stop persists across disconnects and restarts. Transient provider failures retry with exponential backoff capped at 30 seconds, retaining the exact tool exchange; authentication, quota, and other permanent errors require attention. Interrupted provider inference can retry after a host restart; its previous billing outcome may be unknown. Unknown tool outcomes remain retained and unresolved, block competing turns, and are never automatically executed again. This change does not add an operator reconciliation UI or relax guest lease fencing. Quick Chats retain their separate request lifecycle.

Explicit provider safeguard errors have a separate recovery path in the shared host/guest loop. Once per turn, a harness notice asks the agent to reassess machine impact, recorded authorization and scope creep, and possible benign ambiguity using the preserved conversation. Clarification must be truthful; the notice does not authorize blocked actions, expanded scope, or provider switching to evade safeguards. A repeated safeguard saves an interrupted turn and pauses Goal Mode for operator steering. The counter and provider receipts survive reconnects and restarts; Stop takes precedence. Structured provider error codes, Responses incomplete reasons, Chat content-filter endings, and bounded safety phrases inside provider error envelopes are recognized. Successful refusal text, arbitrary tool output, account/access errors, and Auto-Review/guardian decisions do not enter this recovery flow. Raw provider error messages are not included in the notice or persisted error result. Guest protocol 1.4 requires updating hosts and packaged runners together; older checkpoints default the new counter to zero.

Protocol 3.12 exposes authenticated manual task creation with a boolean queue
choice. Manual queueing needs no active run or provider configuration at admission.
Swarm migration 7 persists startup identities before provisioning. The harness
uses the default research model and selected compute cluster, retains recoverable
startup failures with a bounded retry delay, and commits session/run/attempt
creation together after capacity and guest readiness. Existing guest protocol
and task document schema versions are unchanged.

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


### Swarm filesystem artifacts

Swarm agents use `swarm_workspace_list` to browse their registered app-server
workspace, `swarm_artifact_list` to discover durable shared publications,
`swarm_artifact_fetch` to download a selected file or directory, and
`swarm_artifact_publish` to preserve guest outputs on the owning app server.
Selections and destinations are portable workspace-relative paths. Transfers
include regular files and empty directories, exclude `.beale` and `.git`, and
reject links, reparse points and special files. Downloads require a fresh
destination and install through a final rename; they do not merge trees.

The optional Swarm feature owns the catalog, receipts and provenance. Hive only
supplies infrastructure. Publication records retain workspace, run, agent,
assignment, operation and available task/attempt identities. An `artifact:`
reference means bytes were durably accepted, not that a vulnerability was
verified. Artifacts are discoverable across runs within the same workspace;
there is no global search or cloud synchronization.

Artifact bytes live in private app-server files beside canonical storage, not
SQLite blobs or model responses. SHA-256 manifests cover up to 16,384 entries;
1 MiB chunks and 64-bit offsets support files beyond the staging path's former
32 MiB limit, subject to available disk space. Directory manifests are paged.
Capture pins file copies and records the initial inventory; changed uncopied
sources fail instead of silently changing a resumed snapshot. This is not an
atomic snapshot of a concurrently modified filesystem.

Uploads resume at durable offsets, reject conflicting chunk replays, and become
visible only after complete manifest/content verification and catalog commit.
The original tool receipt is completed after that commit, allowing a lost reply
or app-server restart to reconcile without duplicate publication. Guest process
replacement uses the existing fenced handshake and retains transfer progress;
it never clears uncertain process executions. Stop/Yield/Reconfigure cancel
pending transfers with a durable failure receipt. Successfully acknowledged guest
transfer caches are removed. The app server reclaims abandoned transfer bytes at
startup and once a minute, scanning at most 128 transfers per pass with a paging
cursor. Published artifact content and manifests are always retained, as are
sources referenced by other transfers. Failed/cancelled transfer receipts allow
immediate reclamation. Otherwise cleanup requires a committed tool failure or a
conclusively terminal Swarm agent with a completed runner checkpoint and no
unresolved operations. Disconnects, expired leases, paused/uncertain agents,
feature disablement, removed workspaces and missing ownership records alone do
not establish abandonment.

Swarm schema 12 journals reclamation before deleting transfer files and entries.
Intent/result receipts and small lock files remain for replay and fencing;
replaying a reclaimed transfer cannot recreate its data. Cleanup skips transfers
currently doing I/O, retries filesystem failures and interrupted deletions, and
never follows directory links/reparse points or enumerates user workspace data.
The maintenance loop runs separately from dispatch and memory polling, including
when Swarm is disabled. Guest caches without a terminal acknowledgement remain
recovery data; this cleanup is owned by the app server.

New task assignments stage only requested startup metadata/plugins. Previously
published content is fetched explicitly. Existing canonical startup snapshots
remain intact. Swarm schema 11 adds artifact metadata/receipts. Protocol 3.17 and
guest protocol 1.5 require updating clients, app servers and packaged runners
together; transfer bindings require `swarm-artifacts.v1`.


Task details access accepted publications through authenticated `POST` endpoints
`/v1/swarm/tasks/artifacts`, `/v1/swarm/tasks/artifacts/manifest`, and
`/v1/swarm/tasks/artifacts/read`. Access requires a registered workspace with
Swarm enabled and an artifact belonging to that task. Listings cover all attempts,
page 20 records at a time, and derive delegated-agent ownership from the nearest
ancestor with a task attempt. Manifests page 100 entries; byte ranges are bounded
to 1 MiB with 64-bit offsets. Published content remains available after guest
completion, without a live runner or lease. Protocol 3.18 requires rebuilding
Desktop and app servers together; guest protocol 1.5 and Swarm schema 12 remain
unchanged.
