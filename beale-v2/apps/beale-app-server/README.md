# Beale App Server

Protocol 3.9 adds task sidebar summaries and exact status counts across registered,
Swarm-enabled workspaces through `POST /v1/swarm/tasks/sidebar`, alongside
authenticated, workspace-scoped task inspection through
`POST /v1/swarm/tasks/query` when Swarm is compiled and enabled for the registered
workspace. The read-only version 1 JSON envelope publishes bounded task plans,
cross-run attempt history and recorded assessments. See the
[Swarm documentation](../../extensions/features/beale-swarm/README.md#desktop-inspection).
Update Desktop and app servers together; the current protocol is 3.24 and Swarm database schema is 12.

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

Tool reviews reload the workspace's recorded scope for each call. A scope change during review or while waiting for execution invalidates approval; Runbooks also recheck before each cell. These checks do not provide network or OS isolation.

Auto-Review and Guardian are independently optional. Guardian directly reviews
calls when Auto-Review is disabled; when both are enabled, it reconsiders
Auto-Review denials. Disabling both skips model review. Guest protocol 1.6 and
guest-runner schema 6 add fresh start authorization bound to the reviewed scope
and safety rules, including after reconnect. Update app servers and packaged
runners together; legacy pending executions without an approval fingerprint
cannot start. See [guest authorization](docs/guest-runner.md#guest-tool-authorization).

Auto-Review accepts up to 512 KiB for the complete serialized tool request and workspace context, including JSON escaping. Review retains all supplied scope and arguments. Larger inputs fail closed with guidance to split the operation while preserving authorization scope; provider context limits can still cause review to be unavailable.

Host schema 6 stores successful guest tool evidence digests and provenance atomically with runner receipts. Findings can cite these references from the same workspace across agents and sessions. Security validation still requires an eligible tool and evidence gathered after the Candidate, with role restrictions where applicable. Guest-runner schema 5 records the host admission time; legacy receipts without that timestamp are retained but are not retroactively registered as evidence. Failed, empty, interrupted, and indeterminate results do not publish evidence references. This registry does not turn guest command output into an independent verifier verdict.

`BEALE_V2_HOME` selects the private data directory; otherwise the server uses `~/.beale/v2`. It stores host records in `state.sqlite`, extracted Memories in `memories.sqlite`, and diagnostics in `logs/app-server.log`. The log rotates at 5 MiB with three backups. The server prints the active log path at startup. Logs can contain local paths and should be reviewed before sharing.

The server creates `SYSTEM.md` in that directory if absent, preserves operator edits, and rereads it for each session turn. Workspace guidance and authorized scope live in the selected workspace. The app server owns workspace creation, sessions, archives, Quick Chats, feature state, plugin installation, and provider settings. Its storage owners migrate their own schemas; an incompatible database from an earlier v2 development build is left unchanged and requires operator inspection before replacement.

Beale and its tools run with the current user's host privileges. Auto-Review and Guardian review selected tool calls, but they do not provide OS isolation. Run risky target code inside an operator-managed VM or container when isolation is needed. Generated files and verifier output remain candidate artifacts until accepted into durable storage.

Hive VM availability follows registration, enabled state, running state, and workspace scope. Operators provision and start Hyper-V or Tart VMs themselves; Beale does not clone, boot, stop, or delete them. Hyper-V commands use saved Windows guest credentials with PowerShell Direct, or configured OpenSSH when no guest credentials are saved. Tart commands use Tart Guest Agent. Guest commands are invoked once, without automatic retries. The host workspace is not copied into guests.

Hive migrations 7 and 8 remove Can Run and VM Auto-Scaling without changing registration, enabled state, usage, or workspace scope. Legacy clone ownership records are retained for operator reconciliation; existing VMs and partial export files are not removed. Protocol 3.2 retires the run and scaling fields; update connected clients and hosts together. Container scaling preferences are unchanged. Hive migration 9 adds Max Concurrent Agents per VM, defaulting existing registrations to 1. Protocol 3.3 carries the saved value in inventory and accepts optional settings updates; omission preserves the existing value. The positive integer is stored but not enforced.

## Components

Worker assignment catalogs retain feature metadata and supported tools, but omit `findings_verify` and `runbook_run`: shipped guests do not implement their execution adapters. Queued, undispatched templates receive the same restriction. Existing dispatched assignments keep their original contract for receipt replay.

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


Research sessions use host-owned session-recovery schema 2, which adds durable operator acknowledgements. A submission's `x-beale-turn-id` is a durable idempotency key: replay the identical request to attach to the same work; changed requests conflict. Streaming responses advertise `x-beale-session-recovery: 1` and accept `x-beale-after-event`, the number of fully consumed events. Events are persisted before delivery, independently of client connections. `GET /v1/sessions/{id}/recovery` returns the original pending submission for reattachment after a client restart. Protocol 3.7 adds this lookup and recovery progress events; rebuild Desktop and hosts together.

Ordinary session turns checkpoint the shared agent loop, tool activity, reasoning, usage, and Goal Mode signal in the canonical database. Tool intents precede execution; completed provider responses and tool results precede checkpoint acknowledgement. Final transcript commits atomically mark their recovery receipt, preventing a lost final response from repeating a turn. Startup resumes pending sessions and automation occurrences under their original identities. Stop persists across disconnects and restarts. Transient provider failures retry with exponential backoff capped at 30 seconds, retaining the exact tool exchange; authentication, quota, and other permanent errors require attention. Interrupted provider inference can retry after a host restart; its previous billing outcome may be unknown. Unknown tool outcomes remain retained and unresolved, block competing turns, and are never automatically executed again. Protocol 3.23 adds authenticated GET `/v1/sessions/turns/{id}/recovery` and POST `/v1/sessions/turns/{id}/recovery/acknowledge`. Acknowledgement requires the exact unresolved tool IDs after operator inspection. It records unknown outcomes as errors, stops and commits the interrupted turn without repeating effects, and releases the session for new work. The returned `after_event` cursor skips the earlier terminal failure when reattaching. Retries are idempotent; guest lease fencing is unchanged. Quick Chats retain their separate request lifecycle.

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


After a task worker completes a segment, the harness schedules an assessor
subagent in the same run and session. Its prompt has the task and attempt IDs but
none of the worker's conversation. It inspects the plan, report and evidence,
then may record a revision-checked completion or invalidation decision. The task
stays Waiting until a decision or further work. An assessor answer without a
decision becomes feedback to the same worker; the next assignment preserves the
worker's conversation and task attempt. Failed assessors retry in the same run
up to three times, after which the task becomes Failed and can be requeued.
External decisions cancel assessors that are no longer needed. Assessment is
neither a verifier verdict nor independent proof of a research conclusion.

Swarm migration 14 stores assessor identities per worker segment. Existing
`Origin::Assessment` task records and their migration 10 links remain readable;
the new scheduler does not duplicate assessment for those legacy attempts.
Task document schema 1 and guest wire versions are unchanged.

The host can prepare a durable continuation for a completed task worker through
`Service::continue_task_worker`. It preserves the run, agent, session, task and
attempt, while recording a new assignment with the prior conversation and
assessment feedback. The completed assignment remains in the runner journal.
Swarm migration 13 makes the assignment handoff and task state change atomic;
repeating the same handoff after a crash returns its original identity. Normal
Swarm dispatch resumes the worker on a later scheduler pass.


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
reference means bytes were durably accepted, not that a research conclusion was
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
guest protocol 1.6 require updating clients, app servers and packaged runners
together; transfer bindings require `swarm-artifacts.v1`.


Task details access accepted publications through authenticated `POST` endpoints
`/v1/swarm/tasks/artifacts`, `/v1/swarm/tasks/artifacts/manifest`, and
`/v1/swarm/tasks/artifacts/read`. Access requires a registered workspace with
Swarm enabled and an artifact belonging to that task. Listings cover all attempts,
page 20 records at a time, and derive delegated-agent ownership from the nearest
ancestor with a task attempt. Manifests page 100 entries; byte ranges are bounded
to 1 MiB with 64-bit offsets. Published content remains available after guest
completion, without a live runner or lease. Protocol 3.18 requires rebuilding
Desktop and app servers together; guest protocol 1.6 and Swarm schema 12 remain
unchanged.


All compiled features now default to enabled for unconfigured installations and
features without a stored toggle. Explicit disables and workspace scopes survive
restart and upgrade. Features absent from a build remain unavailable. Standard
server builds already compile every feature; Swarm tools still require a harness
assignment and do not implicitly turn ordinary sessions into Swarm runs.

Protocol 3.19 expands the advertised feature tools without changing storage or
guest wire schemas. In Security Mode, Surfaces exposes query/get/add/edit and separate threat-model
read/upsert/removal tools; edits still require the observed workspace revision.
Findings exposes separate metadata, candidate, validation, screening and report
updates with state-specific patch fields, plus revision history. Completion and
verification keep their existing evidence and predecessor checks. Webfetch exposes
`web_search` and `web_fetch`. Swarm separates task listing from task details and
completion from invalidation; dispatch and recovery remain harness-owned. Review
policy, workspace scope and guest app-server routing apply to the new names.
The ordinary tool catalog grows from 28 to 37 tools (including Goal Mode when
active); Swarm adds its own 13 tools on assigned workers. Update Desktop and app
servers together.

## Workspace modes

Mode is selected at creation: Security, Mathematics, History, Puzzles, Investigations,
or Ciphers. Protocol 3.21 carries it in creation, import, and summary messages.
Manifest schema 9 requires an explicit `mode`; older manifests without it resolve
to Security and gain the field on their next normal write. Registration preserves
workspace files. Identity edits preserve mode, and sessions have no mode override.

Host schema 5 caches mode in the workspace registry. Older registrations resolve
it from valid manifests when available. An unavailable or invalid manifest does
not break workspace listing or change a cached mode; operations on that workspace
still require its manifest to validate and agree with its registered identity.
Unresolved legacy registrations display Security until their manifest is available.

Research sessions, selected-workspace quick chats, and manually queued Swarm tasks
receive host-supplied domain guidance; delegated agents inherit their assignment
instructions. Existing Research Kits require Security Mode. Mode selects native feature profiles without changing feature enablement or adding
per-session configuration. The host advertises and enforces the same profile in
ordinary sessions and assigned workers.

The shared stock system prompt is domain-neutral. Each mode supplies its research
focus, method, evidence and validation standards, and expected results: vulnerability
reachability and impact for Security; proof obligations for Mathematics; source
criticism for History; constraint and completeness checks for Puzzles; corroboration
and alternative hypotheses for Investigations; and reproducible decoding and
ambiguity checks for Ciphers. The same guidance is used in custom imports, sessions,
selected-workspace quick chats, and delegated work. New default workspace guidance
also uses general research terms.

Stock host prompts from before domain modes upgrade automatically; customized
`SYSTEM.md` and existing workspace `AGENTS.md` files are preserved. Recorded authorization still applies to third-party testing and restricted
resources in every mode.

### Domain features

Security retains the Findings validation, screening, verification and reporting
lifecycle and the Surfaces threat-model tools. Other modes use six
`research_findings_*` tools with typed details and mode-specific assessments:

| Mode | Finding details and assessment |
| --- | --- |
| Mathematics | Statements, assumptions, proof obligations, derivations and counterexamples; reviewed proof or counterexample |
| History | Claims, periods, cited passages, provenance, source independence, interpretations and contradictions; sourced, corroborated or disputed |
| Puzzles | Rules, solution steps, validity, uniqueness, optimality and search completeness; valid solution or refuted |
| Investigations | Claims, sourced timelines, hypotheses, corroboration and contradictions; supported, disputed or refuted |
| Ciphers | Ciphertext, transcription assumptions, plaintext, keys, transformations and unresolved symbols; reproducible decode or refuted |

All research modes also support inconclusive assessments. Research Findings require
successful workspace-owned source or execution tool evidence and retain its
content digest. Earlier source retrievals can be cited. Assessments record a
reasoned judgment, not an automatic truth guarantee. Updates withdraw assessments;
revision-bound dependencies become stale when their supporting record changes.
Circular dependencies and unsupported prerequisites are rejected. Findings schema
3 adds separate research records and immutable revision history; existing Security
records retain their lifecycle. The authenticated `/v1/research-findings` route
uses the shared typed JSON contract and the existing feature enablement and
workspace-scope checks.

Outside Security, Surfaces becomes Research Map with four `research_map_*` tools.
Domain entity types and suggested relationships accompany structured exploration
questions, assumptions, alternatives and validation plans. Inclusion is distinct
from evidential support and access authorization. Exact symbols and transcriptions
remain case-sensitive; domain names retain case-insensitive identity. Manifest
schema 9 stores questions, upgrades older manifests on normal writes, and preserves
surface IDs and lineage. Protocol 3.21 adds the question DTO; update clients and
hosts together.

Memory extraction uses the workspace's domain categories and preserves the
distinction between a source's statement and an established conclusion. Runbooks,
Goals and Swarm retain their execution and coordination semantics with domain
research guidance. A completed run or published artifact is not a completed
research assessment. No new formal proof checker or automatic publication workflow
is supplied; reviewed proofs, command results and publication remain distinct.

### Live surface activity

Protocol 3.22 adds an authenticated, workspace-scoped surface activity snapshot at
`/v1/workspaces/{id}/surfaces/activity`. Successful individual Surfaces and Research
Map reads, creates and edits leave an ephemeral footprint for the calling agent.
Threat-model operations count as touching their surface; broad queries do not.
Repeated calls by one agent count once per surface, and a run can touch multiple
surfaces. Surfaces tools are available to delegated workers under the existing
feature scope, mode contract and tool review rules.

Main-session footprints end with the turn, including cancellation. Worker
footprints require a current lease and disappear on completion, stop/yield,
uncertain execution or lease expiration. Host restarts clear all footprints. This
is activity telemetry, not surface assignment, ownership, scope approval, or a
change to workspace records. No persistence migration or new model tool is added.
The snapshot returns counts and the graph revision; clients can supply `revision`
to omit unchanged graph records. Update Desktop and app-server together.


## Research identity and optional references

Protocol 3.24 adds target snapshots to surface definitions and explicit
`related_finding_ids` to threat scenarios. Legacy `related_claim_ids` remain
historical metadata; claim IDs are never silently converted into finding IDs.
Workspace manifest schema 10 and threat-model schema 2 preserve these fields;
normal writes upgrade older files. Findings schema 4 prevents older hosts from
rewriting the expanded JSON records. Update Desktop and app servers together.

Security Findings accepts `target_snapshots` independently of Surfaces. A snapshot
records a repository commit, binary SHA-256, deployment version or document
version, its locator, environment description and observation time. These are
recorded observations, not automatic host inspection. Historical finding revisions
and verification records retain their copies. Changes to target snapshots or
affected surfaces withdraw validation; verification is current only while its
hypothesis, validation inputs and bound object revisions still match.

`related_objects` can pin a surface, finding, threat scenario (`S1/T1`), artifact,
or document revision. `runbook:` document references resolve through Runbooks;
other document citations remain external. Shared DTOs live in `beale-contracts`.
Feature crates do not depend on each other: the host supplies a narrow
`ReferenceResolver`, checking compilation, runtime enablement and workspace scope
before consulting an owner's storage. Disabled or absent owners return
`unavailable`, retain the reference and do not block independent feature work.
An enabled owner rejects missing or retired references in new edits. Reads expose
`applicability` separately from historical finding status: `current`,
`needs_review`, `unavailable`, or `unchecked`. Re-enabling a previously unavailable
owner requires reassessment before its reference is considered current. Reference
resolution checks identity and freshness, not whether evidence proves a conclusion.

Reporting captures accepted Swarm artifact manifest digests when Swarm is available
and records the exact submitted finding revision. Without Swarm, those references
remain explicitly unavailable; reporting does not require enabling Swarm. Tool
output digests remain independent host evidence. A rejected finding can be reopened
with `findings_reopen`, an expected revision and a reason; earlier rejection and
assessment records remain in revision history and prior completion is withdrawn.

Surfaces permits distinct relationship types to the same target while retaining
unique containment parents and cycle checks. Memories schema 2 identifies entities
by workspace, kind and canonical reference; display names need not be unique.
Assertions can use extraction-local keys or existing entity IDs. Ambiguous legacy
name references are rejected atomically. Migration preserves prior data and foreign
keys; historical name-based merges cannot be automatically separated without new
evidence. Memory evidence uses the common `reference` field, accepting legacy `ref`
when reading existing citations.

Task workers receive only Swarm tools that apply to their admitted task. Planning, queueing, workspace task listing, and completion of a still-running attempt are omitted from their tool catalog; the host still validates every call against the assigned binding.
