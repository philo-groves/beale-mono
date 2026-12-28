# Guest runner contract v1.13

Version 1.13 adds ephemeral read-only source inspection challenges during pending tool review. A challenge and reply carry the pending operation context and a one-time inspection ID. Only the assigned runner may answer, under its current lease and configuration. Replies bypass execution journaling and never authorize a command; the host redacts bounded source before sending pages to Auto-Review or Guardian. Late, stopped, replaced, and unsolicited replies are rejected. Inspection requests are not replayed after reconnects.

Version 1.12 carries optional measured context tokens in inference requests and a distinct `compacted` response with the backend's replacement context and usage. The guest checkpoints that receipt before another inference; completed tool identities and results remain unchanged. Old checkpoint documents default the optional token observation and compaction counter, but runner wire versions require matching host and guest builds.

This is the contract for a Beale agent loop in an operator-managed VM or container. The Rust schema is `beale_contracts::runner`; checkpoint state is `beale_contracts::agent_state`. The session-side `runner_contract::catalog` projects existing tool and feature descriptors into assignments. `beale_sessions::runner` implements the app-server WebSocket proxy and durable journal. The [guest executable](../../beale-guest-runner/README.md) implements AgentPorts, local base tools, staging and its recovery journal. New Research routes explicitly selected VM/container compute through this guest loop. Swarm lineage orchestration allocates cluster capacity, launches compatible guest runners, and dispatches durable assignments. Hive clusters provide infrastructure; Swarm owns guest launch, scheduling and session lifecycle orchestration.

## Implemented boundary

- `SessionRuntime::runner_proxy()` exposes host-only enrollment, assignment and lease-fencing APIs. Guests use the served `/v1/runners/connect` route with `beale.runner.v1`; enrollment credentials last 60 seconds, reconnect credentials 24 hours, and assignment heartbeat renewals five minutes. Reconnecting fences the prior socket without cancelling an already dispatched host operation.
- The `guest-runner` schema migrations (currently version 7) own tables in the canonical host database for runner/token digests, assignments and private inference profiles, operation requests and receipts, execution outcomes, progress and checkpoints. Version 5 timestamps operation admission on the host. Successful evidence-producing tool receipts atomically register their redacted output digest, workspace, session, assignment, role, and original admission time in host schema 6, and return a `tool_call` citation. Legacy receipts without timestamps are not backfilled into evidence. Version 6 binds guest executions to a host-only fingerprint of the reviewed workspace scope and safety rules. Legacy pending executions without that fingerprint cannot receive start authorization. No guest database access or provider configuration is required.
- Inference uses the existing provider client and host credentials. Host tools use existing review, workspace scope, feature dispatch, plugin runtime, mutation locks and output redaction. Base guest tools produce journaled execution tasks after host review. Explicit Hive machine calls retain the existing host-owned dispatch semantics.
- The journal commits replies before sending them. Duplicate requests return the same reply, including usage and tool receipts. Socket disconnects leave dispatched host work running. Service restart marks unfinished tool effects indeterminate; matching execution reports can reconcile guest work without dispatching it again. Interrupted provider inference is recorded as retryable so the shared loop can resume from its saved input. Lease fencing still preserves uncertainty for unreported execution. Known outcomes cannot be overwritten. Provider retries require an explicitly retryable result and the next attempt number with unchanged input.
- Checkpoints validate revision, committed operation receipts, completed-call outputs and pending provider calls. Large completed outputs may use only the verified head/tail preview of the full committed receipt; the retained temporary path belongs to the execution machine. Canonical history and the guest journal retain full redacted results. Answer completion requires a recorded provider answer. Unresolved effects block checkpoint advancement. These checks do not yet reconstruct the entire provider conversation from canonical loop transitions.
- Workspace staging, chunk transfers and artifact publication are implemented by the host journal (resource schema 1). Guest `findings_verify` runs two fresh processes and returns bounded process facts; the host evaluates the oracle and records the verification with the execution receipt. Usage and progress feed the session stream, final session persistence and goal continuation. Swarm assembles assignments and enforces compute capacity, including Max Concurrent Agents.

The shared `compute` contract and compute schema 1 make app-server the owner of clusters, container definitions and session selections. Desktop uses revision-checked APIs; startup imports the former Desktop inventory once. Cluster workspace scope and membership are validated by the host; older saved cluster Used For values are ignored. Session selections are immutable after the first committed turn; recurring jobs inherit the source session selection. Changes to inventory never silently replace a saved selection with Local Only.

Protocol 1.1 adds `ProcessResult` (stdout, stderr, exit code, duration and termination), typed verifier tasks, and assignment-scoped `ReconcileExecutions`. Reconciliation returns recorded tasks/outcomes as observations, not execution instructions. Guest tasks and process reports have explicit bounds. A verifier feature call uses one journaled verification batch.

Progress carries a contiguous assignment-wide sequence and a stable operation ID. The journal commits the sequence with its receipt; `Resume` returns the committed cursor. Completion distinguishes `Active`, `RunnerCompleted` and future `Finalized`. The current proxy reports `RunnerCompleted` after its Done checkpoint is acknowledged; it does not claim canonical session finalization. Completed status remains readable after the execution lease expires with valid runner credentials.

Host-only `replace_process` verifies resource and prior process identity, revokes old credentials, pins the replacement instance and fences active assignments atomically. Checkpoints, operation IDs and known results survive. Incomplete effects remain indeterminate until reconciled. `renew_enrollment` retries an interrupted replacement bootstrap without changing the already fenced assignment history. Guest Hello must match the pinned instance and assignment capabilities. Turn admission and tool mutations use separate locks shared by local and proxy adapters.

Focused tests use synthetic providers, SQLite restart recovery and a real loopback WebSocket disconnect. They do not provision guests or contact model providers.

## Ownership

The guest runs the shared `beale-agent-loop` through its `AgentPorts` proxy adapter. The app server remains the canonical owner of workspace identity, session/agent identity, provider selection, credentials, review, goals, feature state, usage, and durable research records. The guest owns its local execution directory and processes. A guest is not a second app server and does not open the app-server database.

```mermaid
flowchart LR
    Desktop[Desktop / iOS] --> Host[Owning app server]
    Guest[Guest agent loop] -->|inference, tools, checkpoints| Host
    Host --> Provider[Configured provider]
    Host --> Storage[Canonical research storage]
    Host -->|execution tasks| Guest
    Guest --> Local[Guest files and processes]
```

There is no new Can Run toggle or per-agent provider setup. Existing optional feature enablement, workspace scope, role availability, and review behavior are resolved by the app server. The runner protocol does not choose compute capacity or scaling; Swarm applies the selected cluster and resource limits. Network reachability and OS isolation remain operator-managed.

## Transport and automatic bootstrap

- `/v1/runners/connect` accepts an outbound guest WebSocket connection, subprotocol `beale.runner.v1`. Each text message is one bounded UTF-8 JSON `Frame<Request>` or `Frame<Response>`, at most 32 MiB. JSON is deliberate: provider continuation items, tool definitions, and the existing resumable loop state already use JSON. This is separate from the desktop protobuf API.
- Version 1.13 is exact-match for now. Unknown fields, variants, or versions are rejected. Completed inference may carry a host-owned continuation notice: the shared loop retains a nonempty answer as progress, appends the notice, and continues instead of completing. Stop still takes precedence. This keeps Goal Mode coordinators working while their main turn remains active. A new required operation needs a protocol revision; an unknown required executor capability fails assignment negotiation. Native feature availability is not inferred from guest capabilities. Runner probes report the preferred installed shell path; Hello advertises the available shells and native default so guest assignments can select zsh on macOS and zsh-default Linux systems.
- Stop and settle active work before a protocol upgrade, and restart existing guest processes with the matching package. Installing a new package does not update an already-running guest process.
- The app server injects `Bootstrap` when it launches the runner: reachable endpoint, short-lived enrollment token, and expiry. The token is bound to the owning compute resource and exchanged once, through the upgrade Authorization header. It is never a host master token, provider credential, URL parameter, model tool argument, or JSON frame field.
- A successful upgrade returns an expiring runner-scoped reconnect credential in `beale-runner-token`; Welcome supplies its expiry. Keep it in runner process memory. Reconnection uses that credential in Authorization. Before expiry, the guest reconnects through an authenticated upgrade to renew the scoped credential for 24 hours. The token remains stable during renewal so a lost upgrade reply is recoverable. After expiry or process replacement, the app server injects a fresh enrollment bootstrap. No manual runner configuration file or per-agent login is required. Transport code must redact both credentials and restrict runner credentials to runner operations.
- Hello reports a fresh process instance ID, guest OS/architecture/environment, and versioned executor capabilities. The server chooses the durable runner identity from enrollment, not guest-supplied resource claims. TLS and endpoint trust belong to the deployment transport; no certificate-verification bypass is part of the contract.
- A frame message ID correlates an exchange. The server may return Execute while a CallTool remains pending, then its final ToolResult. Each Execute includes the parent operation context and a separate stable execution ID. Unsolicited controls carry a lease. Responses to inference, checkpoint, blob, and reconciliation requests echo their request message ID.

## Assignment and configuration

An Assignment binds runner, workspace, session, agent, optional parent agent, role, turn number, and Discovery/Validation purpose. Its lease has a stable assignment ID and host-issued epoch, plus a host-clock expiration. Heartbeat renewals return the same lease and updated expiration. The app server validates expiry and authenticated runner ownership on every operation; an epoch change fences the old runner.

The assignment pins a configuration revision and opaque inference profile ID. Provider type, API origin, credentials, source priority, model, reasoning effort, and review model are resolved server-side. Infer cannot override them. Existing Responses, Chat, and Anthropic conversation formats are retained by the shared LoopState; the app-server provider adapter continues to normalize responses.

The assignment carries model-readable instructions, final tool definitions and their ownership/location, enabled feature guidance, portable plugin resource manifests, and a workspace snapshot revision. Host workspace paths, database paths, credential stores, and MCP server launch configuration must not enter it. The assembler must rewrite model-readable context paths to guest-local resources instead of copying absolute paths from `AgentFiles`.

The app server supplies the final workspace- and role-scoped definitions to `runner_contract::catalog`; it must not pass the entire installed tool inventory. The catalog rejects unknown tools or tools belonging to absent/disabled features. A feature without tools can still supply guidance. Guests need executor capabilities, not native feature builds or feature-specific databases.

Configuration changes return ConfigChanged and take effect at a checkpoint/assignment boundary. They do not silently change the meaning of an in-flight operation. Child assignments inherit resolved policy and workspace ownership from the server; parent IDs are lineage, not permission to choose another workspace.

## Feature compatibility

| Current component | Guest contract |
| --- | --- |
| Provider selection, custom providers, OAuth/API credentials, reasoning | Infer proxies an opaque server profile. No provider configuration in the guest. |
| Read/write/edit and shell commands | Default execution in the assigned guest. Definitions select PowerShell for Windows and the available Bash, sh, or zsh default for Linux/macOS, independently of app-server OS. |
| Existing review and output redaction | Every tool request reaches the app server first. Review metadata is descriptive; only the existing host policy makes decisions. The final model-visible result is redacted by the host. |
| Hive explicit machine commands | The app server resolves an explicit `machine` argument and language against the selected VM. It never silently falls back to host execution. A guest executor must not reinterpret a machine argument as local execution. |
| Surfaces | Proxy existing scoped tools and revisions to the canonical workspace store. |
| Findings and evidence | Proxy record tools. `findings_verify` executes two fresh guest processes; the host evaluates the oracle and saves the verification. Guest files remain candidates until host publication produces durable artifact/evidence references. |
| Agent Feedback | Proxy with the host-bound workspace/session/agent identities. |
| Webfetch | Proxy the existing host service and workspace feature scope. |
| Plugins / MCP | `plugin_call` proxies to the configured app-server plugin runtime. Portable PLUGIN.md, skills and scripts use the existing ResourceManifest contract. MCP endpoints, credentials and process setup stay on the app server. Existing host MCP execution semantics remain explicit; moving an MCP server into a guest would require a separate capability. |
| Goal Mode, automations, agent names and lineage | Host-owned continuation, scheduling and durable identity. The guest completes one assigned turn and does not independently create the next turn. |
| Usage, reasoning, commentary and live UI | Host inference records billed usage, including discarded attempts, once. Provider streaming goes directly to existing session subscribers. Guest Progress carries execution output/commentary with operation identity. |
| Research Kits | Continue to create canonical workspace scope, rules and guidance before assignment; the resolved snapshot is delivered to the guest. |
| Desktop appearance, cards and compute selectors | No guest configuration dependency. This contract does not wire compute selection into scheduling. |

## Effects, checkpoints, and reconnects

An OperationContext contains assignment ID, lease epoch, operation ID and config revision. The host derives workspace/session/agent ownership from the stored assignment, never from arguments supplied by a tool. It must reject mismatched authenticated runner, stale lease, expired lease, changed configuration and reused operation IDs with different payloads before executing an effect.

The required durable uniqueness key is `(assignment_id, operation_id)`. Epoch is a fence, not part of the deduplication key: a new epoch must not make an old command new. Provider retries additionally use the explicit attempt number; a transport retry repeats the same attempt. The host journals the request fingerprint and operation status before dispatch. Responses and billing receipts are committed before acknowledgement. Transport reconnection does not initiate another provider request or command automatically.

All tools first use CallTool, including tools located in the guest. The host either returns a canonical ToolResult or records and sends Execute. The guest journals execution IDs before running them, returns ExecutionReport, and waits for the host's final redacted ToolResult before updating the model conversation. A verifier batch uses one execution ID; the host validates the structured report and commits feature records and the tool receipt in one transaction. A replayed Execute returns its existing result or Indeterminate; it does not blindly execute again.

Checkpoint uses compare-and-swap on its expected revision and includes already committed operations incorporated into canonical LoopState. `agent_state` is the same type re-exported by the existing loop, including pending review/publication IDs, completed-call replay cache, Anthropic batches, counters, and endings. A runtime adapter must verify incorporated receipts and pending phase against its journal, not accept a client claim as evidence of completion. No pruning of local recovery records occurs before host acknowledgement.

Resume returns the latest durable checkpoint and statuses for outstanding operation IDs. Committed means replay the original request to obtain its cached response; Running means wait; NotStarted permits a new dispatch only after the host verifies no prior effect. Indeterminate means the effect may have happened and requires reconciliation. It must not be turned into success or an automatic command retry. Host process recovery must mark dispatched operations without a durable outcome indeterminate.

Stop, Yield and Reconfigure are explicit control messages for one lease. A runner stops accepting new execution after disconnect/lease expiry; in-flight processes must produce an interrupted or indeterminate report according to what it can establish. A new epoch cannot assume the old process stopped. The host must reconcile outstanding effects before replacing an assignment. Complete refers to an acknowledged Done checkpoint; final session persistence, goals and continuation remain server responsibilities.

The proxy enforces journal transactions, scoped credentials, lease fences, receipt validation and replay behavior. The guest implements cancellation, local execution reconciliation and durable result reporting. Final session lifecycle hooks still require Swarm integration. Host recovery never interprets an uncertain outcome as permission to execute again.

## Guest recovery and controls

Protocol 1.4 adds the `safeguard` inference outcome and a durable
`safeguard_recoveries` loop counter. Explicit provider safeguards permit one
context reassessment per turn, with the original conversation retained and a
harness notice reviewing machine impact, scope, and benign ambiguity. The next
inference uses a new operation identity only after the notice and counter are
checkpointed. A repeated safeguard ends as Interrupted for operator steering.
The host verifies the safeguard receipt when the counter advances and rejects
counter resets. Replaying a safeguard receipt does not permit an unchanged-input
retry attempt. This path does not alter Auto-Review or guardian decisions.
Existing checkpoints default the counter to zero; hosts and guest packages must
be updated together.

Runner protocol 1.3 pairs the guest executable with replayable execution instructions and host control schema 3. A running host operation still returns an observation; an already-issued Execute replays its original execution ID. The guest journals received and started states separately, commits results before reporting, and never repeats a started execution without a known outcome. A restarted process has a fresh identity and requires host replacement enrollment; uncertain entries remain unresolved until reconciliation. An incomplete, transaction-only checkpoint/progress/completion intent can be replayed after host recovery; external effects cannot.

`Journal::control` is the Swarm-facing hook for lease-scoped Stop, Yield, Reconfigure and Continue. The socket republishes durable controls on reconnect. The guest cancels active command trees and saves the interrupted result; Stop/Yield finish with their corresponding ending. Reconfigure pauses for Continue or a replacement assignment. A changed resource snapshot requires a new assignment identity. Lost connectivity and lease expiry stop new dispatch and cancel commands; filesystem operations already in progress are awaited because their OS writes cannot be cancelled by dropping a future. Structured process feedback includes termination and exit status after host redaction.

The local journal retains operation/checkpoint receipts and bounded execution results, but is not canonical research storage. No automatic cleanup of unresolved work occurs. Native package manifests carry exact runner/protocol versions, target, filename, size and SHA-256. Selected container images must pass `runner_package::Package::check_image` using inspected OS/architecture and the binary's `--probe` result from that image. Linux packages use musl; Bash is still required. Windows images require PowerShell. Swarm image-probe/launch wiring remains separate from Hive inventory.

## Workspace and artifact transfer

`Journal::stage_workspace` captures an explicit list of files from a registered workspace plus validated `PluginSnapshot` values from the plugin runtime. It does not recursively export the workspace. `WorkspaceSnapshot` contains opaque revision, portable paths, SHA-256/size descriptors and executable bits; plugin manifests retain their separate guest namespace. Assignments with resources must match a persisted snapshot for that workspace. `workspace_snapshot` retrieves the current canonical manifest. Staging uses compare-and-swap (`None` only for the first revision) and fresh revisions prevent ABA when source content returns to an earlier value.

Workspace paths support ordinary source and result files, independently of plugin layout. Metadata directories (`.beale`, `.git`), absolute paths, traversal, alternate streams, reserved device names, case aliases and file/directory collisions are rejected. Capture rejects symlinks and Windows reparse points, including directory junctions. Files are captured into immutable content; later source edits do not change an assignment. These checks are not OS isolation or a guarantee against concurrent operator changes to the source tree. The guest executable materializes verified files before execution and preserves its working copy across reconnects. Plugin resources live under the reserved `.beale/plugins/<plugin>/` guest namespace, with host-generated model guidance for those portable paths.

Resource content is stored in the canonical host database, never in a guest-selected host destination. Limits are 32 MiB per blob, 128 MiB and 4,096 files across staged workspace/plugin resources, and separately 128 MiB/4,096 uploaded candidates per assignment. Host content plus upload reservations is conservatively capped at 1 GiB; transfer mutations are capped at 16,384 per assignment. Completed content and snapshot/publication history are retained; automatic retention/garbage collection is not implemented. Limit failures do not evict accepted evidence.

`ReadBlob` permits only assignment snapshot blobs or that assignment's verified uploads, with exact size matching and bounded ranges. A digest is not an access token. Empty files support a zero-length read. `WriteBlob` appends aligned 64 KiB chunks (the last can be shorter); sparse/out-of-order writes and conflicting duplicates fail. `BlobStored` reports the committed contiguous byte count and verification status. Reconnects may replay the original operation for its cached receipt or resend an identical chunk under a new operation ID to observe current upload progress. The final chunk verifies full size and SHA-256 before making content readable. Incomplete uploads survive restart. `DiscardUpload` abandons an incomplete or corrupt upload and releases its reservation; restart with fresh chunk operation IDs. Completed uploads cannot be discarded through this operation.

Uploads are candidates, not accepted artifacts. `PublishArtifact` requires an owned verified blob, a successful committed tool operation from the same assignment, and the current canonical workspace revision. It installs a logical file in a new canonical snapshot and commits an immutable artifact/evidence receipt. It does not overwrite the operator's source directory. A stale revision or path collision leaves the candidate intact. Publication is atomic with content metadata, revision and operation receipt in SQLite, avoiding a split filesystem/database commit window. Before-commit interruptions roll back; after-commit retries return the same receipt. Validation failures roll back the attempted transfer operation and may be corrected; committed operation IDs cannot change payload.

`published_artifact(workspace_id, evidence_ref)` and `artifact_bytes` resolve accepted metadata and bytes for host consumers; references use `artifact:<opaque ID>`. Lookup enforces workspace ownership. A receipt establishes accepted content and producer provenance, not a confirmed vulnerability or verifier verdict. Findings verification requires its separate host-evaluated oracle. Host database paths, credentials and registry metadata are never transferred.

## Implementation order

1. Implemented: app-server enrollment, assignment/operation journals, proxy endpoint, provider and host-tool adapters, with failure/reconnect tests. Workspace staging, resumable content transfer, atomic artifact publication, and guest verifier report settlement are also implemented.
2. Implemented: guest executable, AgentPorts, base tools, resource materialization, local recovery journal, reconnect/renewal/heartbeat, Stop/Yield/Reconfigure, process-tree cancellation, and verifier execution. Native packaging targets Windows x64 and Linux/macOS x64/ARM64.
3. Swarm-owned VM/container bootstrap, scheduling and assignment routing over Hive infrastructure, followed by live tests on a small operator-provided guest. Container scaling and concurrency enforcement remain separate work.

Swarm schema 6 owns versioned flow selection, parent/child identities, workspace task plans, attempts, decisions and replay receipts. Guest-runner schema 4 adds atomic assignment-dispatch receipts for host restart replay. Swarm delegation, task and control intents can resume their outer proxy receipts after interruption because the feature commits its effects atomically; guest process effects retain their existing uncertainty rules. Task tools execute through the app-server proxy; the harness owns dispatch and cancellation. See [Swarm](../../../extensions/features/beale-swarm/README.md) for the implemented host API and boundaries.

## Swarm filesystem transfer adapter (introduced in 1.5)

`ArtifactTransfer` is a durable tool intent, separate from process execution.
The guest exchanges typed `SwarmArtifact` requests for manifest entries/pages,
sealing, status, bounded reads/writes, cancellation and commit. Requests are
scoped to the authenticated runner, current assignment lease/configuration,
enabled Swarm workspace and transfer owner. Bytes do not use the ordinary
operation receipt journal. Chunk acknowledgements follow file synchronization;
replays compare overlapping bytes. Completed manifests/content are verified
before the feature commits its catalog and terminal receipt. The adapter then
replaces the originating CallTool intent with its canonical ToolResult, which
is required for the guest checkpoint. A repeated Commit/Probe repairs the outer
receipt after interruption without republishing. Unresolved execution records
are independent and remain unresolved.

The shared `beale-artifact-io` crate contains bounded streaming and filesystem
operations only. Swarm owns its schema/catalog/tools; the guest owns only the
private transfer recovery cache and local materialization. Existing startup
blob limits remain unchanged; this new path supports large on-demand resources.

## Guest tool authorization

Guest protocol 1.7 requires updating app servers and packaged runners together.
A prepared guest execution must call `AuthorizeExecution` immediately before
local dispatch, including after receiving a replayed execution instruction. The
host checks the runner, assignment lease, configuration, operation and execution
identity against canonical storage, then compares current workspace scope and
safety rules with the fingerprint captured around the original review. A changed
or unavailable policy blocks execution. Authorization acknowledgements are never
replayed from the operation journal; a lost acknowledgement triggers a fresh
check. The guest also requires a confirmed connection and rejects acknowledgements
from a previous connection generation. Already-started or completed local effects
retain their recovery behavior and are not executed again. These checks authorize
starting work; they do not retroactively stop a process after a later scope edit.

Auto-Review and Guardian can each be disabled independently. With both enabled,
Auto-Review runs first and Guardian reconsiders denials. With only Guardian enabled,
it directly reviews the request using its enabled rules and lead model. With only
Auto-Review enabled, its decision is final. With neither enabled, model review is
skipped while lease, identity and current-scope checks still apply. Reviewer failures
block execution; Guardian failure after an Auto-Review denial preserves the denial.

The guest safety integration tests run the actual guest loop, WebSocket proxy,
host backend and provider adapter against a synthetic streaming HTTP provider.
They cover all four enablement combinations, approvals, denials, reviewer errors,
and scope or policy edits after losing an execution instruction or start-authorization
acknowledgement. Windows process behavior is exercised natively; other OS process
behavior remains the responsibility of their native CI runners.
