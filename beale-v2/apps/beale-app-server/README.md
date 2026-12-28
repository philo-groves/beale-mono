# Beale App Server

OpenAI Auto-Review and Guardian request strict JSON-schema responses on WebSocket and SSE, including read-only inspection and Guardian questions. The host still validates every decision, reason, file range and question; the schema never authorizes a tool. Explicit structured refusals remain terminal provider safeguards. Other providers retain prompt-based formatting and the same host validation.

Structured review parses the completed assistant final-answer message, not concatenated streaming text. Explicit commentary and partial-answer phases cannot become decisions. Legacy messages with an absent or null phase remain supported. Missing/incomplete final messages use bounded provider recovery; ambiguous multiple finals or content parts fail closed. Refusals are checked across all messages before selecting a final answer, and malformed final JSON remains invalid. Shape-only diagnostics record message counts and byte sizes without retaining provider text. Ordinary session streaming and replayed phase metadata remain unchanged.

Reviews receive the canonical current agent ID, role label and parent linkage from the tool owner, including after a user answer. Worker-only permissions can therefore distinguish delegated agents from the main agent. Tool arguments and historical claims cannot supply this identity; a role label grants no additional permission. Missing identity is left unspecified instead of describing every request as an ordinary single agent.

Provider `invalid_response` generation failures now enter the existing bounded review/session recovery rather than immediately ending a worker. They do not trigger transport fallback. Explicit policy blocks, rejected prompts, HTTP 401/403 and valid review denials remain terminal. Raw malformed responses are not logged, and exhausted review still leaves the pending tool unrun. Restart the rebuilt app server to apply these changes.

For an opt-in synthetic review check, set `BEALE_RUN_LIVE_PROVIDER_TESTS=1` and `BEALE_LIVE_REVIEW_MODEL`, optionally `BEALE_LIVE_GUARDIAN_MODEL`, then run `cargo test -p beale-safety live_structured_reviews_preserve_approvals_and_scope_denials -- --ignored --nocapture`. `BEALE_LIVE_REVIEW_PARALLEL=1` runs four independent reviews concurrently per stage. It reviews permitted text reads and excluded-directory reads against synthetic scope without executing the proposed tools.

OpenAI subscription workers and independent review/title requests reuse host-held WebSocket transports. Generic requests always send their complete input without a previous response ID; explicitly owned session connections may use continuation when both their input prefix and request options match. Changing inference options sends full input on the existing socket. Credentials, account, endpoint, model, access program and prompt-cache affinity partition reusable transports. Cancelled in-flight responses discard their sockets.

The transport pool retains at most 128 idle connections and 64 MiB of serialized conversation/tool state. Idle entries expire after 90 seconds when the pool is next used; an active five-minute SSE cooldown is preserved. New upgrades allow at most two concurrent handshakes, spaced 250 ms apart, without limiting active inference concurrency. HTTP 403 remains terminal; supported transport failures retain full-input SSE fallback and existing overload recovery. Structured model/program incompatibility errors receive a distinct sanitized diagnostic.

Opt-in transport checks require host Codex sign-in and `BEALE_RUN_LIVE_PROVIDER_TESTS=1`. Set `BEALE_LIVE_PROVIDER_MODEL` and `BEALE_LIVE_REVIEW_MODEL`, then run `cargo test -p beale-providers live_independent_worker_and_review_calls_reuse_subscription_connections -- --ignored --nocapture`. For real sessions, also set `BEALE_LIVE_SERVER_BIN` to a freshly built app server and run `cargo test -p beale-core --test live_transport -- --ignored --nocapture`; `BEALE_LIVE_SWARM=1` includes one small worker run. `BEALE_LIVE_BUILD=1` checks reviewed compilation of supplied synthetic Rust source into fresh object files, including by a validation-purpose worker when Swarm is enabled. It uses the installed compiler without installing software or executing generated code. The session check starts and stops its own server with an isolated home and synthetic workspace; it does not resume existing research. These checks make live provider requests and are excluded from the default test gate.

Auto-Review and Guardian share a bounded pool of eight simultaneous reviewer requests per provider and authentication mode. Each inference step acquires a slot; script inspection, review retry backoff, and cancelled waits do not retain slots. `swarm_status` reports queued reviews as pending until the provider slot is acquired, then records Auto-Review or Guardian. Rules, inspection limits, denial/appeal semantics, and fail-closed provider errors are unchanged. Restart the rebuilt app server to apply the pool to existing sessions.

The app-server Tokio runtime explicitly reserves 8 MiB of stack per worker and blocking-pool thread, including in debug builds. This provides headroom for native async polling through provider, review, and Swarm operations. The reserve is per OS thread, not per agent; Windows commits stack pages on demand. Rebuild and restart the app server for this setting to take effect.

Read-only Swarm execution snapshots present one session-level Main Agent, using its first recorded main-agent ID and the latest turn's status. Historical children and Session conversation pairs resolve to that identity. Operator conversation pages combine all of its turn IDs before pagination and preserve exact-pair validation for requests using an older ID. Saved run documents, assignments, and model-facing messaging retain their original IDs; Workspace messages retain their own identities. This corrects duplicate graph nodes in existing sessions without a data migration or wire-format change.

Swarm messages have Standard (default) or Urgent priority. Urgent messages posted during `swarm_sleep` wake their intended recipients, interrupt polling, and return their content to the model while skipping pending commands. Standard delivery and channel visibility remain unchanged. Directed messages wake only their recipient; broadcasts follow existing channel/resource boundaries and exclude the sender. Sleep cursors prevent older messages or replayed posts from repeatedly waking agents. Swarm schema 22 and compute schema 9 backfill existing messages as Standard. Protocol 3.61, board API 4, and peer compute protocol 7 require matching Desktop and participating app-server builds.

Swarm main agents and orchestrators use `swarm_sleep` for coordination waits with a visible reason and countdown. It accepts `duration_seconds`, optional `polling` (a command plus interval), and ordered `pending_commands`. Poll exit zero wakes early; normal nonzero exits keep waiting. Commands use normal Auto-Review and Guardian review immediately before execution and run on the coordinating app server unless `machine` explicitly selects a Hive VM. Stop, blocked review, and command failures skip remaining commands. The wait does not hold the workspace mutation lock. Saved deadline/phase events restore the countdown on client reconnect. Interrupted sequences remain unresolved rather than replaying effects. Protocol 3.60 requires matching Desktop and app-server builds.

An expired host Swarm worker can recover interrupted inference receipts as retryable provider failures after its process exits. This keeps the saved conversation and does not replay tools. Uncertain transitions log the runner, expired-lease flag, and counts of unresolved inference and effect operations. Tool effects with unknown outcomes remain fenced for reconciliation; freeing disk space alone does not establish their outcomes.

The live Swarm scheduler ignores unfinished run records whose owning session turn is already terminal. Their uncertain worker and operation records remain available for inspection and explicit reconciliation, but do not restart or delay live scheduling. Shutdown cancels background schedulers as soon as the stop signal arrives, before HTTP connections finish draining.

Session work-clock schema 2 checkpoints elapsed current-turn work once per second on the host, independently of client connections, and preserves the prompt's wall-clock start time across recovery. Recovery returns its turn number and elapsed duration, and completed turns retain that duration. New counters use a monotonic clock, exclude idle gaps between turns and stopped-host downtime, and may lose up to one checkpoint interval after a crash. Legacy assigned turns seed their initial counter from the earliest host operation receipt because older guest checkpoints did not record elapsed time. Host schema 10 saves the completion time of new turns and backfills the latest existing turn from its session's last-message time. Host schema 11 saves prompt start times for new turns. Session messages use the existing timestamp field for user prompt start and assistant response completion; unknown legacy times remain zero. Protocol 3.51 introduced this field.

The core `request_user_input` tool asks one multiple-choice question with two to six choices; Desktop adds Other with text input. Only the requesting agent waits. Guardian can escalate a concrete action when a user fact or consent is required, and the answer passes through review again against the same recorded scope. Review queues and workspace mutation locks are released while waiting. Authenticated JSON `POST /v1/sessions/questions/list` and `/v1/sessions/questions/answer` use question API version 1. Session-questions schema 1 persists questions and answers, including first-turn sessions; stopped work rejects outstanding answers. Runner recovery resumes unanswered decisions without replaying effects whose outcome is unknown. Protocol 3.49 requires Desktop and app-server updates together.

Unanswered agent task questions receive bounded Guardian advice after five wall-clock minutes in every research profile, including Classic Subagents. Native main agents use their canonical active turn for provider configuration, and assigned agents use their saved assignment. Advice includes current operator context and does not invent environment facts or supply consent. If advice is unavailable, the question-dependent action remains unresolved and the agent is told to continue independent authorized work. Ordinary review questions and interrupted-effect acknowledgements still require the operator; advice cannot acknowledge an unknown execution outcome. Existing question timestamps apply after restart, without a new five-minute wait.

The app server embeds bundled Agent Plugins from `extensions/plugins` and materializes them in its plugin data directory alongside user-installed packages. For a session, the primary app server owns MCP processes and plugin tool calls, including calls from agent loops on local and remote virtualization hosts. Guest runners receive only the model-readable resource snapshot, without MCP launch configuration. The bundled `opencode-browse` wrapper uses the `browse mcp` executable installed and paired on that primary server; see the [plugin setup](../../extensions/plugins/README.md).

Hive cluster app-server members route guest and Swarm model inference. The first session turn checks that every selected inference server can access its model. Each selected server uses its own provider credentials; the owning server tries another selected peer after an unavailable or failed response, then runs inference locally. VM and container members place agent loops. Local Only keeps agent loops and inference on the owning app server. Protocol 3.45 requires updating Desktop and participating app servers together.

On Windows Docker Desktop, a locally selected Docker container connects to the loopback app server through `host.docker.internal`; `BEALE_GUEST_PROXY_URL` remains available for VM and remote guest routes. Before reserving a resource, placement skips candidates without a usable return endpoint and tries other eligible members of the selected cluster. Persisted placements stay with their recorded owner, and missing routes remain setup errors when no candidate can proceed. The harness verifies the active guest-runner package under its guest-packages directory (or `BEALE_GUEST_PACKAGES`). If it is missing or outdated, the harness installs a verified bundle beside the app-server executable or rebuilds it from the trusted Beale source tree when that tree and native build tools are available. Windows hosts build Linux runners through WSL. Linux images can use Bash, `sh`, or zsh; plain Alpine provides `sh`. A setup error remains when no compatible bundle or build environment is available.

Protocol 3.30 carries the New Research Swarm mode and distinct Agent, Lead, Discovery, and Validation compute selections. Older session selections remain readable. Local Only runs standalone agents, Swarm leads, and subagents on the app-server host with the current user privileges. Lead Compute selects the main agent independently from Discovery and Validation Compute for children. Only explicitly selected VM/container members use guest runners; selecting a server does not implicitly select its virtualization resources. Guest packages and `BEALE_GUEST_PROXY_URL` are not required for host execution. Guest provider calls, tool review, and canonical session records remain on the app server. Update Desktop and app servers together.

The authenticated Dockerfile draft stream sends bounded model progress, reasoning, and candidate source events to Desktop. Closing the progress panel cancels the provider call. Only the validated final Dockerfile populates the editable container draft; the existing nonstreaming draft route remains available. Protocol 3.29 requires updating Desktop and app servers together.

Research sessions may set a whole-minute wall-clock time limit on their first turn. Host-owned session-time-limit schema 1 persists the soft and hard deadlines. At the soft deadline, main and guest inference receives wrap-up guidance, new Swarm delegation is rejected, and Goal Mode stops automatic continuation. Ten minutes later, active turns receive Stop and Swarm runs are canceled. A zero limit is unlimited. Protocol 3.28 requires updating Desktop and app servers together.

For a new research session, the app server asks the selected provider's configured small model to name the session while the first turn runs. If no small model is configured, it uses the turn's model. The generated title is saved with the first turn; a bounded prompt-derived title remains if title generation fails. Title generation does not block session startup or change the agent's transcript.

Authenticated `GET /v1/sessions/{id}/metrics` returns named session metrics with explicit units and scopes, committed event history, and Swarm status samples when compiled. `after_event`, `after_swarm`, and `limit` (1–256) page the two histories independently; optional `run_id` selects one Swarm run. Totals derive from canonical committed records, including older sessions. Host schema 7 starts turn event collection and Swarm schema 16 starts lineage status sampling; history-complete flags indicate when a session predates either collection point. Swarm samples describe state after each lineage revision and do not imply continuous occupancy between revisions. No composite score is assigned.

Research sessions persist a Swarm maximum of 20 concurrent agents by default, including the lead. New Research can set 1–1024 agents. An authenticated client can change it during a session with `POST /v1/sessions/{id}/swarm-limit`; the protobuf request and response carry `max_agents`. The scheduler admits at most two new agents per session each second while capacity is available. Lowering the maximum stops new admission until active assignments finish; it does not cancel them. Queued work stays queued. Host migration `session-swarm-limit` stores the value; existing sessions read as 20.

Research breadth remains a prompting decision within that enforced ceiling. During Goal Mode, lead and orchestrator guidance separates routine progress reporting from final wrap-up so reporting does not ask useful independent work to drain. When concurrency is below the user's requested breadth, coordination guidance asks for a concrete reason and next action, distinguishes active workers from queued work and cumulative completions, and requires observed tool results or errors before attributing underutilization to resource or provider constraints. Status results and coordinator continuation notices reinforce this guidance. These are model instructions, not an occupancy guarantee; explicit final wrap-up, Stop, and deadlines still take precedence.

An orchestrated Goal Mode lead continues within its existing swarm after an intermediate answer while descendants remain active. Successful `achieved` or `waiting_on_external_state` receipts, Stop, archival, and configured limits prevent continuation. Intermediate answers count toward the goal turn budget. The scheduler also recovers already-joining local leads by atomically reopening their completed checkpoint and fencing the old lease, preserving conversation, tool receipts, and all descendant assignments. Interrupted or unresolved operations and guest leads are not reopened. Host-owned `swarm-goal-recovery` schema 1 retains recovery checkpoints for audit; no client or guest protocol change is required.

For an older running host that cannot yet be restarted, build the maintenance helper with `cargo build -p beale-sessions --features swarm --example recover_joining_lead` from `beale-v2`, then run `recover_joining_lead <host-state-directory> <run-id> --watch`. It resumes eligible joining leads through the existing scheduler without restarting the server or researchers. Omit `--watch` for one recovery check. The monitor exits when the turn stops, finishes, or a joining lead becomes ineligible; deploy the updated server for permanent in-loop continuation and persisted intermediate-turn accounting.

Authenticated `POST /v1/swarm/execution` returns session scoped resource occupancy, each active agent's selected compute cluster and recent commentary, and completed agents with their last app server for a registered Swarm-enabled workspace. The origin queries each participating app server through peer compute protocol 5 and includes host workers plus prepared or starting guest instances retained for that session. Desktop refreshes this snapshot while its session sidenav is visible. Execution snapshot API version 3 requires updating Desktop and the app server together.

Authenticated `POST /v1/swarm/objects` returns workspace totals and counts created by the requested session for Findings, Surfaces, and Artifacts. Finding revision provenance and Swarm artifact ownership identify their creating sessions. Surface counts use successful creation tool results and include only current surfaces. Object-count API version 2 requires updating Desktop and the app server together.

The app server is Beale's host process. It owns provider credentials, research sessions, workspace records, durable storage, Hive coordination, and research execution. Desktop and other clients connect to it; they do not open its database or run the research engine.

The Rust workspace is rooted at [`beale-v2/`](../../). `beale-core` assembles the server from the crates in `beale-harness/`. The current behavior is defined by the code, contracts, and tests. See the [changelog](../../../CHANGELOG.md) for changes and compatibility notes.

## Run locally

Use Rust 1.99.1, pinned in `beale-v2/rust-toolchain.toml`. From `beale-v2/`:

```sh
cargo run -p beale-core -- serve
```

The server listens on `127.0.0.1:43831` by default. `BEALE_V2_APP_SERVER_ADDR` can select another loopback address and nonzero port. A non-loopback bind is rejected. `GET /v1/health` reports the service and protocol version. Windows provides a notification-area icon with an **Exit** action. On macOS, Beale Desktop provides the menu-bar icon and local app-server controls while the desktop is open; the standalone server remains a terminal process. Ctrl+C stops the terminal server on every platform. The [v2 workspace README](../../README.md) covers running Desktop and the app server together.

The host creates a private control token for local clients. Remote clients use operator-managed Tailscale Serve HTTPS and Hive pairing. The host control API stays on loopback. Pairing issues revocable peer control tokens; provider credentials remain on their original host. Rebuild connected clients and app servers together when their shared protocol changes.

An app server runs only containers defined in its own inventory, recorded there with the host `local`. An inventory entry naming another host is a reference used for cluster membership and placement; its image and limits are not authoritative. A reservation names a container by ID and the owning host substitutes its own definition, answering an ID it does not define with 404. Hive membership fixes each paired host's first introducer; hosts paired before introducers were recorded belong to the local operator. Paired tokens have two classes. An operator is the local control token or a client paired with the authenticator. A member is another Hive app server, holding a host token. Browser, VM and VM-settings routes and inventory reads and edits require an operator and answer a member with 403. A member reaches the descriptor, Hive membership, where it may renew itself or a host it introduced, and compute placement. Desktop keeps its own authenticator pairing for each remote app server and no longer replaces it with the member token; a server it knows only through the local roster, or saved before pairings were kept, is shown as a Hive member until it is added again with an authenticator code. Provider credentials, sessions and workspace data were never reachable with either class.

## Data and execution

Surfaces record in-scope or out-of-scope inclusion without a separate Candidate/Approved workflow. Auto-Review and Guardian continue to evaluate tool calls against recorded scope and workspace rules. Existing candidates require no approval; legacy review fields remain readable for history and protocol compatibility, and legacy review-state query filters are ignored. Surface scope revisions depend on target identity and inclusion scope, not legacy review metadata. SQLite records, immutable revisions, evidence, retired surfaces, threat models, and retry receipts are retained without a storage migration. Protocol 3.59 requires updating Desktop and app servers together. Legacy manifest input retains its 64 MB bound.

Tool reviews reload the workspace's recorded scope for each call. A scope change during review or while waiting for execution invalidates approval. These checks do not provide network or OS isolation.

Auto-Review and Guardian are independently optional. Guardian directly reviews
calls when Auto-Review is disabled; when both are enabled, it reconsiders
Auto-Review denials. Disabling both skips model review. Guest protocol 1.6 and
guest-runner schema 6 add fresh start authorization bound to the reviewed scope
and safety rules, including after reconnect. Update app servers and packaged
runners together; legacy pending executions without an approval fingerprint
cannot start. See [guest authorization](docs/guest-runner.md#guest-tool-authorization).

Auto-Review uses the active provider's configured small model; Guardian uses
that provider's configured large model. Neither stage inherits the session
model. Both use the workspace research mode for Daybreak selection. For OpenAI
subscriptions, saved defaults are checked against the local mode-filtered model
catalog before review.

Main-session reviews include up to four recent successful calls by the same
agent from the current turn. Assigned host and VM/container Swarm reviews use
the exact assignment's committed successful receipts, never sibling calls that
share a role label. Recent activity includes original operation IDs. Arguments and redacted outputs are bounded
and treated as untrusted evidence of preceding activity, not as instructions
or a new authorization source. If the review request is near its size limit,
older activity is omitted before scope or the proposed call is truncated.

Auto-Review accepts up to 512 KiB for the complete serialized tool request and workspace context, including JSON escaping. Review retains all supplied scope and arguments. Larger inputs fail closed with guidance to split the operation while preserving authorization scope; provider context limits can still cause review to be unavailable. Reviewer inference admits up to eight concurrent calls per provider/authentication mode; script inspection and retry backoff release capacity, and queued reviews remain pending; provider rate limits trigger bounded backoff before review fails closed. OpenAI overloads also receive a bounded retry. If OpenAI selects Standard for an explicit Daybreak request, Beale discards that response and retries once; a second mismatch leaves review unavailable and the tool unrun.

If a transient provider failure or timeout persists after the initial review attempts, Beale saves a recovery notice and retries the review after waits of 5 and 20 seconds. Other agents can use the reviewer queue during those waits. Rate limits and Daybreak mismatches keep their separate retry limits. A denial ends review for that request.

During review, the tool remains pending. After an app-server restart, a host or guest agent can resubmit the same pending request for fresh review against the current scope. Beale retains completed results and treats interrupted execution with an unknown outcome as unresolved. Stop and time limits still apply.

If review remains unavailable, the tool stays blocked. In Ciphers mode, if Beale can still verify the workspace scope, the agent receives the error and can continue independent work. This applies to individual sessions and Swarm agents on both host and guest compute. In other modes, an unavailable review ends the turn and pauses Goal Mode. Failure to load the workspace scope still ends the turn in every mode.

Protocol 3.41 reports Swarm agents with a pending Stop request as stopping and exposes the durable stop state on recovery lookup. After all unfinished guest leases expire, an authenticated operator action may fence those assignments and record interrupted outcomes so the stopped turn can close. This does not establish that external guest processes exited. Update Desktop and app servers together.

Swarm execution snapshots retain compute placement metadata and expose session-wide agent lineage, including queued and terminal agents, plus aggregated directed-conversation links. Parent identities reflect the requester recorded by orchestrator-sponsored delegation. Board reads can select an exact two-agent conversation or broadcasts before cursor pagination, and expose saved posting times. Protocol 3.63, execution snapshot API 4, and board API 5 require matching Desktop and app-server builds.

Host schema 6 stores successful guest tool evidence digests and provenance atomically with runner receipts. Findings can cite these references from the same workspace across agents and sessions. Security validation still requires an eligible tool and evidence gathered after the Candidate, with role restrictions where applicable. Guest-runner schema 5 records the host admission time; legacy receipts without that timestamp are retained but are not retroactively registered as evidence. Failed, empty, interrupted, and indeterminate results do not publish evidence references. This registry does not turn guest command output into an independent verifier verdict.

`BEALE_V2_HOME` selects the private data directory; otherwise the server uses `~/.beale/v2`. It stores host records in `state.sqlite` and diagnostics in `logs/app-server.log`. The log rotates at 5 MiB with three backups. The server prints the active log path at startup. OpenAI Daybreak choices are stored per research mode; the existing Security choice is preserved, while other modes default to None. GPT-6.3 Astra requires None and sends no Daybreak cyber access marker. Daybreak selection mismatches record bounded client and upstream request IDs, response ID, response phase, model, and selected program without prompts or credentials. Logs can contain local paths and should be reviewed before sharing.

The server creates `SYSTEM.md` in that directory if absent, preserves operator edits, and rereads it for each session turn. Workspace guidance and authorized scope live in the selected workspace. The app server owns workspace creation, sessions, archives, Quick Chats, feature state, plugin installation, and provider settings. Its storage owners migrate their own schemas; an incompatible database from an earlier v2 development build is left unchanged and requires operator inspection before replacement.

Beale and its tools run with the current user's host privileges. Auto-Review and Guardian review selected tool calls, but they do not provide OS isolation. Run risky target code inside an operator-managed VM or container when isolation is needed. Generated files and verifier output remain candidate artifacts until accepted into durable storage.

Swarm agents can inspect existing self/descendant tool receipts with `swarm_tool_read`, using bounded, redacted byte pages for the original action and result. This provides denial/error provenance without re-running or re-authorizing work. New delegated assignments receive plain countdown waits and urgent wakeups without acquiring host polling or follow-up command access. Session reply links remain valid across Swarm runs within the same workspace/session and preserve directed participant boundaries. Known delivery rejections return specific corrective guidance; stopped or completed recipients are not silently retargeted. A coordinator entering uncertain recovery wakes its lead without clearing unresolved effects.

File reads that return no lines now report the total line count and requested offset explicitly. Empty files and past-end ranges no longer resemble lost tool output. The notice describes the read range, not a conclusion about target behavior.

Authorized validation may use available compute, including the app-server host. A dedicated VM/container or verified isolation is not a Beale validation prerequisite. In Classic Subagents, validation-purpose workers use the session's saved Validation Compute selection, including Local Only. Agent and reviewer guidance preserves recorded scope, explicit operator execution restrictions, and evidence requirements; missing isolation alone is not a reason to defer validation or deny a call. Record the actual execution environment and limitations with validation evidence.

When building is authorized, a missing build, dependency or prepared harness is setup work on the agent's permitted compute. Agents inspect and prepare it through normal reviewed tools or arrange the work through their coordinator rather than requiring an operator-supplied environment. Recorded operator conditions remain applicable to the actions they govern; they do not create a blanket build-preparation ban. Main agents and retained host/guest assignments receive this guidance together with instructions to avoid unnecessary operator questions.

Shell commands include `.beale/tools/bin` from their current workspace on `PATH` across calls; guest runner workspaces are assignment-specific. Agents check CLI availability on the execution machine and may use its package manager or this local directory through the configured shell review. Explicit Hive VM commands use that VM's own environment. Container Dockerfiles are stored with canonical compute inventory, reviewed in Desktop, built on the owning app server at preparation time without local files in the context, and probed before launch. Image references remain supported; Dockerfile builds never fall back to pulling their generated local tag.

When the user permits tool installation or use in a session prompt or workspace `AGENTS.md`, the agent may set up needed CLI tools in its execution environment. Auto-Review and Guardian use the workspace’s recorded research mode for model selection and Daybreak routing, including guest tools and re-review after a user answer. They receive the initial and recent user prompts alongside workspace guidance; operator-submitted Swarm task instructions are included for their guest session. Automatic continuations and agent-created task text are excluded. Review still applies enabled rules and the recorded research scope.

Auto-Review and Guardian can request read-only UTF-8 source pages from the machine selected for the pending operation. Local and assigned VM/container reads use that execution workspace. Guest reads travel over the authenticated runner connection and bind the current lease, configuration, tool operation, and one-time challenge. The guest verifies that this tool call is still pending before reading; the host rechecks its ownership and control state before accepting the result. Disconnection, Stop, stale replies, and missing files return unavailable context. Inspection never dispatches the pending command or substitutes a local copy.

Each stage has four inspection rounds with up to four 16 KiB pages per round and a three-minute attempt budget, including model calls. Workspace source files are limited to 8 MiB. Full guest source is bounded and redacted on the host before pagination, so split pages cannot reconstruct a known host secret. Page offsets refer to that redacted view; `next_offset` and `eof` identify remaining content. File contents remain untrusted review evidence. Host state and paths outside an assigned workspace stay unavailable. An Auto-Review denial still reaches the larger Guardian model under the same scope and rules.

Explicit Hive `machine` commands use the selected, registered VM's existing PowerShell Direct/OpenSSH or Tart transport with a fixed read-only helper. These reads accept common script extensions, reject private credential/state locations, and limit source to 4 MiB to fit the command transport. Relative paths use the VM command directory; reviewers use absolute VM paths when the pending command changes directory. The helper reads source as data and never evaluates it. Guest protocol 1.13 requires matching app-server and guest builds.

An explicit operator request to inspect or import a local directory authorizes relevant, bounded listing, searching, and reading there as source material, including paths outside the workspace or recorded surface locators. Agents and reviewers share this guidance; no surface record or copy into the workspace is required merely to read those sources. Explicit exclusions, workspace rules, credential and unrelated-private-data protections still apply, and each command's effects are reviewed. Read permission alone does not authorize source execution, source modification, deletion, or testing additional live targets. Imported claims retain provenance and validation status. Exact older stock scope-rule wording uses the updated default; custom instructions, titles, and enabled states are preserved without a storage migration. Assigned-agent reviews obtain the pending operator prompt from the canonical active session owner, including for orchestrators and workers with independent assignment IDs; automatic and completed turns are excluded.

Hive VM availability follows registration, enabled state, running state, and workspace scope. Operators provision and start Hyper-V or Tart VMs themselves; Beale does not clone, boot, stop, or delete them. Hyper-V commands use saved Windows guest credentials with PowerShell Direct, or configured OpenSSH when no guest credentials are saved. Tart commands use Tart Guest Agent. Guest commands are invoked once, without automatic retries. The host workspace is not copied into guests.

Hive migrations 7 and 8 remove Can Run and VM Auto-Scaling without changing registration, enabled state, usage, or workspace scope. Legacy clone ownership records are retained for operator reconciliation; existing VMs and partial export files are not removed. Protocol 3.2 retires the run and scaling fields; update connected clients and hosts together. Container scaling preferences are unchanged. Hive migration 9 adds Max Concurrent Agents per VM, defaulting existing registrations to 1. Protocol 3.3 carries the saved value in inventory and accepts optional settings updates; omission preserves the existing value. The positive integer is stored but not enforced.

## Components

Worker assignment catalogs retain enabled feature tools, including `findings_verify`. The selected VM or container runs their processes; the app server reviews calls, evaluates verifier oracles, and records feature results with the execution receipt. Guest runner protocol 1.7 requires matching app-server and guest builds.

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

The default build includes Hive, Tracking, Goal Mode, Surfaces, Findings, Webfetch, and Agent Feedback. Optional features expose tools only when enabled and in scope for the workspace. Their contracts and boundaries live in their crates and tests.

Surfaces, domain Research Map, and Findings tools are served by the [Beale Research MCP server](../../extensions/mcp/beale-research-mcp/README.md) at `/mcp/{workspace_id}`. Beale uses the same serialized MCP interface for discovery, guidance, and tool calls as external clients. Existing feature toggles, workspace scopes, records, revision checks, and harness review remain in use. Native MCP clients can connect with the app-server control token; browser-origin requests are rejected. Findings keeps host-only session attribution, pending evidence, and guest verification settlement; external verification runs on the app-server host and publishes successful evidence receipts atomically with its finding revision. Swarm and Webfetch retain their native runtime paths.

Ordinary, Local Only, and guest-assigned research agents receive separate plugin and feature catalogs in the system prompt. Each entry includes an ID and use case. Initial inference exposes base tools and `load_plugin_or_feature`; loading an entry supplies its guidance and exposes only its scoped tools on subsequent calls in the turn. An assigned Swarm is already active from the first inference, with its shared instructions and role-scoped tools available immediately. Its lead owns communication and synthesis; the orchestrator starts bounded worker assignments for substantive research without waiting for an additional user request to spawn agents. Successful loader receipts survive checkpoint recovery. New turns load needed entries again. Plugin resources remain portable and skill files are read on demand. Active Goal Mode policy and limits are included once on the main agent, independently of feature loading; delegated agents report results to their parent and do not control the session goal.

Execution guidance names the command tools and interpreters assigned to the agent's actual host or guest. Delegated agents receive their own identity and role. Swarm role instructions supplement shared feature guidance, including messaging and artifact exchange. Each assigned inference refreshes the effective system instructions for its provider transport, preserving conversation and tool history. Exact stock `SYSTEM.md` versions upgrade automatically; operator edits remain intact.

Stock guidance calls for evidence-driven next steps, selective feature loading, diagnosis before retries, and concise outcomes with limitations. Goal Mode explains loading and recording its end-of-turn status and respects stop and wrap-up instructions. Findings and Swarm load task-oriented guidance from their `FEATURE.md` files, covering revision conflicts, state completion, bounded delegation, result collection, and message-channel selection. These are model instructions; tool validation and execution policies remain enforced by the existing harness.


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

Guest runner contracts are defined in `beale-contracts::runner`, with shared checkpoint state in `agent_state` and session descriptor projection in `runner_contract`. `SessionRuntime` serves `/v1/runners/connect` using runner-scoped credentials. Its host-only proxy API enrolls runners, assigns work and fences leases; the canonical database stores request fingerprints, cached responses, execution outcomes and checkpoints. Reconnects reuse receipts; interrupted effects remain indeterminate until reconciled. See [Guest runner contract v1](docs/guest-runner.md) for implemented adapters and remaining boundaries. Host-owned workspace/plugin staging, resumable blob transfer and atomic artifact publication are implemented. The [guest executable](../beale-guest-runner/README.md) provides AgentPorts, local base execution and a recovery journal, with reconnect/renewal, heartbeat and lease-scoped controls. The optional [Swarm feature](../../extensions/features/beale-swarm/README.md) coordinates versioned parent/child lineages with durable dispatch, nested delegation, result joins and subtree cancellation. New research Swarms run an orchestrator alongside the user-facing lead and restrict model-driven worker admission to that coordinator; saved lineage runs retain their flow. Its harness allocates Discovery/Validation workers from session clusters, enforces Max Concurrent Agents, and starts registered VM guests or selected containers using compatible runner packages. See the Swarm README for host package/proxy setup. Guest verifier execution is journaled through the app server; Hive clusters provide infrastructure.

Completed guest inference receipts publish token and cache deltas to the live session stream, including for active subagents. Recovery replays each delta once after a host restart; final turn persistence records the same receipts as durable session usage.

OpenAI requests put reusable guidance in the first developer input and reserve top-level instructions for changing steering and wrap-up notices. GPT-6 requests append registered, deferred tool schemas as `additional_tools` immediately after their successful catalog-load result. Replaying history preserves that discovery position and the initial tool list. Other models retain their existing registration format. WebSocket continuation requires the full previous input prefix and tool set to match; changed or compacted context starts a fresh response. Cache hit rate remains provider-reported cached input divided by total input; these request changes do not guarantee cache availability.

OpenAI subscription inference, including backend compaction, tries the subscription Responses WebSocket endpoint first with OAuth account and routing headers. Connection-owning callers reuse the socket and send incremental input only when the complete conversation and tools still extend its saved continuation. Credentials, endpoint, model, access program, or request configuration changes discard the socket and continuation. One-shot callers open a fresh socket. Missing response IDs get one full-input replay on a new socket. Compaction and cancellation discard continuation state.

Unsupported upgrades (HTTP 404, 405, 426, or 501 without a structured provider error), connection failures, transport timeouts, and connection lifetime limits fall back to a complete-input SSE request. A retained connection stays on SSE for five minutes before trying a fresh WebSocket. Provider overload/rate-limit responses keep the existing session retry policy and capped exponential backoff; authentication, quota, safeguards, context errors, and access-program mismatches do not trigger transport fallback. Fallback never executes partial tool calls.

OpenAI subscription requests also send a stable `session-id` routing header matching `prompt_cache_key`. The bounded key hashes the model and initial developer message, which includes the assigned research agent identity, so appended conversation, tool discovery, and steering do not change its affinity. It contains no plaintext workspace paths or prompt text. This is separate from request IDs, which remain unique per HTTP attempt or WebSocket handshake. Reused WebSocket diagnostics retain the handshake's request IDs.

OpenAI subscription and Daybreak inference uses backend Responses compaction. Before each request, the host compares the last measured input/output tokens plus estimated new context, current guidance, and tool schemas with Codex's model budget. The defaults match [Codex revision acf9ff28](https://github.com/openai/codex/tree/acf9ff28142316165befbe97536e1493bc263056): GPT-6.1 Sol/Terra and GPT-6.2 Sol use a 500,000-token window and a 450,000-token trigger; other and unknown models use 272,000 and 244,800 tokens. Input headroom is 5%. Without a measured usage sample, the estimate uses serialized bytes divided by four. The host appends a `compaction_trigger` on the same Responses endpoint, preserving the model, access program, reasoning effort, current tools, and host credentials. API-key requests retain their existing automatic 100,000-token compaction threshold.

The backend's opaque compaction item replaces provider context only after validation and a durable inference receipt. The latest user request remains explicit; uncompacted suffixes and complete tool-call/result groups are retained. The shared loop checkpoints the replacement before further inference and retains completed call receipts and canonical research evidence. Missing or invalid summaries leave the original history intact. A context-limit rejection also attempts backend compaction, with at most three progressively smaller complete prefixes; omitted suffixes are never discarded. At most eight consecutive compactions may occur before a normal inference result. App-server protocol 3.59 and guest protocol 1.13 require matching app-server, Desktop, and packaged guest-runner builds; old saved checkpoints default the new token state.

OpenAI subscription inference retries an ambiguous streamed `invalid_request_error` once after one second, with the identical prepared request and a new request ID. This budget spans WebSocket and SSE fallback within one inference operation. Completed tools are not rerun, and partial tool calls from the failed response are discarded. HTTP rejections and recognized context, conversation, tool-schema, encrypted-state, parameter, access, quota, and safeguard failures do not enter this recovery path. A second rejection remains terminal. Host logs distinguish the transport, invalid-request recovery attempt/eligibility, session retry eligibility, and fallback reason/cooldown. They record safe error categories, parameter names, request/response IDs, and payload sizes without raw upstream messages or conversation content; recognized request failures also have specific user-facing descriptions. The bounded retry can recover a transient rejection but does not repair a persistently invalid request.

An orchestrator's saved transcript is the latest parent turn for its stable agent identity. During Goal Mode, a coordinator's batch answer is retained as progress and the shared loop continues while the main assignment remains active. Main completion, cancellation, Stop, and soft time limits release this continuation requirement. Guest protocol 1.12 carries the host-owned continuation notice, so app servers and packaged guest runners must be updated together.

After a host restart, interrupted host-agent tool calls use the session question UI for reconciliation. The operator can continue with an explicitly unknown outcome, add observations through Other, or stop that agent. The action is never replayed by recovery and the acknowledgement is not evidence of success or failure. Pending questions survive further restarts; only the requesting agent waits. Guest-local execution still uses its existing execution-report reconciliation.

Hive inventory is stored by app-server compute schema 1. Startup imports `desktop-hive-inventory.json` once, retaining the source file but never using it as a fallback. Authenticated JSON `GET /v1/hive/inventory` and `POST /v1/hive/inventory/edit` expose shared contracts and revision-checked edits. Protocol 3.30 carries compute selections in session submission/detail; sessions retain their selection and recurring jobs inherit it. Local Only remains available in both purposes. Standalone Agent Compute and Subagents Lead Compute select the main agent route; Discovery and Validation Compute independently select child routes. Local Only uses host execution; explicit VM/container members use guest loops.

The runner journal keeps a fingerprint and cached response for every operation, but not every request body. Once a checkpoint commits, the inference requests it incorporated and all committed checkpoint requests lose their stored bodies, as do both kinds when an assignment completes; each repeats the whole conversation or state, so retaining them grew the database quadratically with turn length. Replays and conflicting retries are still decided by fingerprint. The latest attempt of a retryable inference keeps its body until it is superseded. Guest-runner schema 7 applies the same rule to existing rows; SQLite reuses the freed pages without shrinking the file. Across all guest runners 64 inference and host tool calls run at once, 16 per runner connection; further ones wait in arrival order. Heartbeats, checkpoints and other brief journal operations are not queued behind them. A connection is closed only when it has 256 unanswered requests.

Research sessions use host-owned session-recovery schema 2, which adds durable operator acknowledgements. A submission's `x-beale-turn-id` is a durable idempotency key: replay the identical request to attach to the same work; changed requests conflict. Streaming responses advertise `x-beale-session-recovery: 1` and accept `x-beale-after-event`, the number of fully consumed events. Events are persisted before delivery, independently of client connections. `GET /v1/sessions/{id}/recovery` returns the original pending submission for reattachment after a client restart. Protocol 3.7 adds this lookup and recovery progress events; rebuild Desktop and hosts together.

Ordinary session turns checkpoint the shared agent loop, tool activity, reasoning, usage, and Goal Mode signal in the canonical database. Tool intents precede execution; completed provider responses and tool results precede checkpoint acknowledgement. Final transcript commits atomically mark their recovery receipt, preventing a lost final response from repeating a turn. Startup resumes pending sessions and automation occurrences under their original identities. Stop persists across disconnects and restarts. Transient provider failures retry with exponential backoff capped at 30 seconds, retaining the exact tool exchange; authentication, quota, and other permanent errors require attention. Interrupted provider inference can retry after a host restart; its previous billing outcome may be unknown. Unknown tool outcomes remain retained and unresolved, block competing turns, and are never automatically executed again. Protocol 3.23 adds authenticated GET `/v1/sessions/turns/{id}/recovery` and POST `/v1/sessions/turns/{id}/recovery/acknowledge`. Acknowledgement requires the exact unresolved tool IDs after operator inspection. It records unknown outcomes as errors, stops and commits the interrupted turn without repeating effects, and releases the session for new work. The returned `after_event` cursor skips the earlier terminal failure when reattaching. Retries are idempotent; guest lease fencing is unchanged. Quick Chats retain their separate request lifecycle.

Explicit provider safeguard errors have a separate recovery path in the shared host/guest loop. Once per turn, a harness notice asks the agent to reassess machine impact, recorded authorization and scope creep, and possible benign ambiguity using the preserved conversation. Clarification must be truthful; the notice does not authorize blocked actions, expanded scope, or provider switching to evade safeguards. A repeated safeguard saves an interrupted turn and pauses Goal Mode for operator steering. The counter and provider receipts survive reconnects and restarts; Stop takes precedence. Structured provider error codes, Responses incomplete reasons, Chat content-filter endings, and bounded safety phrases inside provider error envelopes are recognized. Successful refusal text, arbitrary tool output, account/access errors, and Auto-Review/guardian decisions do not enter this recovery flow. Raw provider error messages are not included in the notice or persisted error result. Guest protocol 1.4 requires updating hosts and packaged runners together; older checkpoints default the new counter to zero.

### Swarm worker activity

`swarm_status` exposes per-agent host-observed activity: phase, active tool
name, last progress and inference admission/completion times, reviewer wait
stage, and provider request/backoff state. Unknown times remain null;
heartbeats, status reads, and receipt replays do not refresh progress. Expired
or replaced leases mark activity stale and clear live waits. Local and guest
workers share this projection without exposing arguments or review content.
Guest-runner storage migration 8 adds observation timestamps and reviewer
metadata; no guest wire-protocol update is required. See the
[Swarm feature](../../extensions/features/beale-swarm/README.md) for fields
and interpretation.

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
32 MiB limit. Declared content is bounded: one assignment may hold 4 GiB in
unfinished transfers, which also bounds a single publication or workspace
download, and one workspace may hold 64 GiB of spooled and published content.
A manifest entry beyond either limit ends the transfer with a failure receipt
the agent can read, and its staged bytes are reclaimed. Published artifacts are
never removed to make room. Directory manifests are paged.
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

Reopening a session ignores startup failures superseded by a newer completed turn; unfinished work and unknown tool effects remain recoverable.

Completed or stopped assigned turns rebuild transcript activity on a blocking worker. Surface labels share one presentation-only name snapshot across the main agent and children; this avoids reloading manifest history per tool receipt and does not cache authorization scope.

Session startup stages `AGENTS.md`, `RULES.md`, and plugin resources, not the host-owned `workspace.json` manifest or its edit history. Large surface maps receive a bounded navigation summary; agents retrieve exact records through the Surfaces feature before target actions. Tool-review scope remains complete; large maps share repeated locator prefixes in a lossless encoding, while the review input bound still applies. Unstageable startup files produce a durable, client-visible failure instead of endless retries. Transient host failures retain recoverable work and emit a deduplicated recovery notice that Desktop displays and replays after reconnect.

New delegated assignments stage only requested startup metadata/plugins. Previously
published content is fetched explicitly. Existing canonical startup snapshots
remain intact. Swarm schema 11 adds artifact metadata/receipts. Protocol 3.17 and
guest protocol 1.7 require updating clients, app servers and packaged runners
together; transfer bindings require `swarm-artifacts.v1`.

All compiled features now default to enabled for unconfigured installations and
features without a stored toggle. Explicit disables and workspace scopes survive
restart and upgrade. Features absent from a build remain unavailable. Standard
server builds compile the supported features; Swarm tools still require a harness
assignment and do not implicitly turn ordinary sessions into Swarm runs.

Feature tool catalogs use enabled, workspace-scoped descriptors. Findings and
Surfaces keep their separate read and mutation tools; Swarm exposes delegation,
status, steering, cancellation, and shared artifact tools for assigned agents.
Session detail and stream fields expose only current features. Desktop and app servers
use protocol 3.51; workspace object counts use API version 3.

### Candidate ratings and session heat

Candidate findings require initial impact and reachability assessments (integer 0–100 each); screening can revise them. Summary ratings prefer screening values and otherwise use the candidate assessments. Findings schema 5 preserves legacy missing scores and indexes creation lineage. Protocol 3.31 adds the highest non-rejected finding score to session detail and durable rating updates to the session stream, covering host and guest subagents. Session heat uses the highest sum: Critical above 175, High above 140, Medium above 100, and Low otherwise. Sessions without findings have no heat. Unscored legacy and non-Security findings activate Low without acquiring invented scores. Update Desktop and app servers together.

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
instructions. The HackerOne and Bugcrowd import implementations live in
[`extensions/research-kits/`](../../extensions/research-kits/README.md) as native crates.
`beale-research-kit-api` shares import data, catalog metadata, and text/logo helpers;
`beale-workspaces` owns HTTP routes, global enablement, surface validation, streamed
model review, and durable policy snapshots. Kit IDs, protocol messages, and stored
workspace metadata are unchanged. Existing Research Kits require Security Mode. Mode selects native feature profiles without changing feature enablement or adding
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

Goals and Swarm retain their execution and coordination semantics with domain
research guidance. A completed run or published artifact is not a completed
research assessment.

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
is activity telemetry, not surface assignment, ownership, scope changes, or a
change to workspace records. No persistence migration or new model tool is added.
The snapshot returns counts and the graph revision; clients can supply `revision`
to omit unchanged graph records. Update Desktop and app-server together.

## Research identity and optional references

Protocol 3.25 adds per-session Finding and Surface creation counts to session summaries. Counts derive from successful committed tool calls, including delegated agents, and are available independently of optional feature enablement. Desktop tracks which counts have been checked locally. Update Desktop and app servers together.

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
or document revision. Document citations remain external. Shared DTOs live in `beale-contracts`.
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
unique containment parents and cycle checks.


### SQLite surface storage (protocol 3.56)

The app server migrates a workspace on first surface access. It verifies normalized records, relationships and history before committing SQLite ownership, preserves the original manifest and threat models under `.beale/surface-migration/`, and creates a private, consistent `surface-migration-backup.sqlite` in the app-server data directory before the first nonempty legacy migration. `workspace.json` then becomes a schema-11 descriptor with no embedded surface records. Interruption after database publication resumes descriptor cleanup; stale files never replace canonical rows. Do not run an older app server against a migrated workspace. Removing a workspace registration retains its canonical records.

Authenticated protobuf POST operations use the DTOs in `beale-contracts::surfaces` and `proto/beale/v1/surfaces.proto`:

| Workspace-relative endpoint | Behavior |
| --- | --- |
| `surface-query` | Indexed filters, text search, roots or direct children; at most 100 records and 1 MB per page. Continue with `next_after_id` and `map_revision`; changed snapshots require restart. |
| `surface-record` / `surface-history` | Current records by ID, including retirement state; history is separately paginated. |
| `surface-mutations` | Atomic batches of up to 50 records/1 MB, individual revision preconditions, containment deltas, immutable lineage and exact retry receipts. |
| `surface-changes` | Ordered incremental updates and retirement markers; invalid cursors require resynchronization. |
| `surface-jobs` | Durable bulk edits of existing records. `create`, `advance`, `status`, `cancel`, and `latest` expose committed progress. Each advance commits at most 50 records. Cross-batch failures retain earlier commits; cancellation stops subsequent batches. |
| `surface-worksets` | `create` freezes active IDs and observed revisions; `page` enumerates stable membership and `mark` records completed coverage. Later additions require a new set. |

Legacy whole-map replacement retains its workspace-wide revision semantics for compatibility. Normal model tools and Desktop edits use per-record revisions. Metadata and containment changes preserve approval; authorization context is cached by scope revision plus workspace guidance/rules. History and display metadata are excluded from that projection. Model tools add `surface_history` and `surface_workset`; current reads expose `surface_revision`, and edits require `expected_surface_revision`.

GET `surface-export` streams a version-1 bundle: big-endian u32 frame lengths, `TransferFrame` protobuf messages, and a final SHA-256 over all preceding framed bytes. Frames are bounded at 8 MB. It contains active and retired records, exact history, relationships/evidence references, threat models and mutation receipts. Artifact bytes, findings, sessions, coverage sets and bulk jobs remain separate. A complete host backup is required to preserve findings and their surface references together.

POST `surface-import` accepts the stream with an 8 GB transport bound. Validation occurs in a private staging database; publication atomically verifies the destination remains empty. Same-workspace restores preserve IDs and receipts. `?fork=true` explicitly imports a copy into a different empty workspace, preserving local surface IDs and external evidence references while dropping original-workspace retry receipts. It does not copy or rewrite external artifact locations. A descriptor directory alone no longer transfers the map; use export/import or a consistent host backup. Exports apply backpressure and abort stalled receivers.

The supported limit remains 8,192 active records. The synthetic storage gate also exercises 1k, 10k and 100k records plus 30 independent writers; those measurements do not raise the Desktop/import capacity. Run `cargo test -p beale-workspaces indexed_surface_load_gate -- --ignored --nocapture` for this opt-in gate. Live providers and targets are not used.


## OAI 948: Find Audit Targets (protocol 3.57)

New sessions may select `oai_948` with the single `find_audit_targets` phase in
`ComputeSelection`. Omitting its phase defaults to Find Audit Targets at the client
boundary; unknown phases and phases on other swarm modes are rejected. Compute and
phase are immutable after session admission. Classic Subagents capacity, allocation,
Local Only execution, deadlines, stop, and recovery remain shared runtime policies.
The Swarm and Surfaces features must be enabled for this workspace.

The host freezes active surface IDs and revisions in a durable workset on the first
turn. `session-coverage` schema 1 owns session membership, assignments, reports,
operation receipts, and retry events. New surfaces are excluded from that session's
snapshot; start a new session to cover additions. Retired members remain visible and
must be recorded with a limitation. Reports name the current revision actually
inspected; concurrent edits require rereading before reporting. Earlier completed
reports retain their reviewed revision and are not silently invalidated by later edits.

The host admits scouts within existing concurrency limits and prevents model-driven
extra delegation. Scouts claim at most eight items atomically through `swarm_coverage`
and report `audit_target`, `not_selected`, or `limited`, with rationale, unprivileged
reachability, evidence references, and limitations. These are initial research
assessments, not validated findings or scope changes. Reports do not edit the map.
An initial exploration phase does not authorize deeper analysis or exploitation.

Replaying a claim/report operation returns its durable receipt. Settled workers return
unfinished claims to the queue; uncertain runners keep ownership until canonical
reconciliation. Three worker failures without a report leave a visible failed item.
Stopping preserves completed reports and does not consume the failure budget for
interrupted work. Resume the same session to continue; failed items can be explicitly
requeued without restarting the session or erasing prior attempts.

Authenticated JSON `POST /v1/sessions/coverage` accepts `session_id`, `after` (default
zero), and `retry_failed` (default false). It returns global counters and at most 50
items with a `next_after` cursor. `retry_failed` resets failed-item budgets; it does
not start or resume execution. Coverage reports and retries stay session-owned and
are not included in a surface-map export.

Unanswered task questions in all profiles delegate after five wall-clock minutes
to the configured large/Guardian model. OAI 948 additionally retains this advisory
path for review questions. The durable question timestamp and
delegation lease survive restart. A single inference attempt has a 90-second bound;
failure returns explicit guidance to record a limitation and continue independent
work. User answers and cancellation win races against late model output. Guardian
responses are stored as `delegated` and returned with `source: guardian`; clients
cannot submit that answer variant. Advice cannot supply user consent, change scope,
or waive review rules. Tool reviews reevaluate the advice under existing rules;
continued requests for consent deny the affected operation instead of waiting again.
Other review questions and all interrupted-effect acknowledgement questions retain
their operator-answer requirement.

The phase is inspired by the Scout stage in [A thousand fewer paths to root](https://openai.com/index/a-thousand-fewer-paths-to-root/).
Only initial audit-target selection is implemented here.

Assigned host and guest agents retain full redacted tool results in canonical history and on the execution machine, while inference receives UTF-8-safe head/tail previews. Historical tool-result text is bounded to 32 KiB per result before inference and backend compaction. Operator text, tool arguments, call IDs and opaque compaction items are preserved. Compaction rejects an oversized replacement that does not reduce context. New calls receive structural parameter checks before review; invalid arguments return a correctable tool error without executing or reinterpreting a review denial.

Swarm assignments activate Findings guidance and role-scoped tools immediately. Candidate records represent specific unvalidated hypotheses; screening, validation and reporting remain separate. `swarm_status.research_progress` reports session-scoped candidate creations, finding updates and completed assignments. Three completed assignments without canonical finding activity request a disposition check, not a finding quota; an explicit no-candidate or blocked rationale is valid. Disabled Findings returns no progress object.

Host-owned `swarm-coordinator-recovery` schema 1 permits at most three recoveries of an interrupted local coordinator after a recorded inference failure, exhausted compaction or repaired oversized context. Recovery requires an actively running lead and open session, fences the prior lease, and preserves the same identity, tool receipts and cancelled descendants. Stop, deadlines, archival, review holds, safeguards and unresolved tool effects prevent recovery. Coordinator recovery/failure events wake a lead in `swarm_sleep`, interrupt its command wait and skip pending commands; the agent must inspect any interrupted command effects. Swarm control cancellation summaries preserve their actor rather than claiming a user stop. Rebuild app-server and packaged guest runners to apply model-preview behavior; no wire protocol change is required.

Large Swarm status uses bounded, cursor-based roster pages with whole-subtree
counts and status filters; full task/answer/own steering text has separate byte
pages. Both remain below model tool-preview limits. Status and committed tool
receipts expose phase timing for review queues/models/inspection/backoff, provider
inference/backoff, workspace queue, execution, operator and coordination waits.
`runner-timings` schema 1 records observations; restart/lease recovery excludes
unobserved downtime and retains historical unknowns as null. `swarm-holds` schema 1
records explicit owner/reason/revision, acknowledgements, transfers/releases and
audit history. Coordination holds defer new subtree effects and admission, preserve
communication/plain waits and wake related sleepers on changes. They cannot undo
in-flight execution or authorize denied work, reconcile uncertain effects, clear
operator restrictions or revive cancelled branches. Rebuild app-server and guest
packages for new assignment tool contracts; the live host is not hot-reloaded.

Review prompt rejections preserve the provider's safe input category and keep
`invalid_prompt` non-retryable across HTTP, SSE and WebSocket paths. Policy or
moderation messages are classified as safeguards and stop the affected branch;
unclassified/input prompt rejections return a blocked tool result so an assigned
worker can report the blocker and continue only independently approved work.
The rejected action never executes, and is not appealed to Guardian, sent through
SSE fallback or retried after a scope change. Diagnostics identify the configured
review stage/model and safe error category without retaining upstream messages,
review prompts or credentials. Existing logs that discarded the upstream message
cannot distinguish a policy block from an input problem retrospectively. Rebuild
and restart app-server to apply this host behavior; no wire migration is required.

Review requests label recent tool results and inspected file content as untrusted
evidence. Both Auto-Review and Guardian are instructed to ground restriction-based
denials in enabled review rules and host-supplied operator/workspace context,
without promoting historical reports, worker assertions or prior review reasons
into new operator rules. Canonical Findings record reads carry host-derived effect
facts distinguishing reads from record mutation, execution and workflow completion.
Those facts do not grant access or override actual read restrictions. Deferring a
later workflow stage does not itself forbid record reads. Existing denials and
holds are preserved; no blocked operation is automatically replayed. Rebuild and
restart app-server to apply the review request/prompt changes; no wire change is
required.

The same instruction-provenance guidance applies to main agents, orchestrators,
workers and Quick Chat. Host prompt loading and each assigned host/guest inference
append it, including for retained assignments, without rewriting operator SYSTEM.md
edits or saved reports. Agents must check alleged user restrictions against actual
operator sources, distinguish parent task boundaries from user instructions, and
preserve provenance and uncertainty in handoffs and summaries. Delegated inference
also receives bounded initial/recent manual session prompts and the active manual
request separately from the assigned task; automatic continuations are excluded.
Steering and resource Shouts retain their coordination context rather than granting
authority to peer claims. This is model guidance, not a deterministic proof that an
agent cannot misattribute an instruction. Actual authorization gates, stops, holds
and unresolved execution outcomes are unchanged. Rebuild and restart app-server to
apply it to subsequent inference; no stored report or wire migration is required.

Worker review failures now begin with the bounded host-supplied cause in saved
answers, including host and guest assignments. Short Swarm status previews retain
the cause; exact answer paging exposes the rest. Goal continuation still recognizes
both historical generic review failures and current detailed failures, so diagnostic
text cannot resume a blocked branch.

Invalid reviewer decisions report a fixed category (empty, non-JSON, incomplete or
malformed JSON, missing/wrong fields, invalid decision/question, or invalid inspection
request), output byte count, fence presence and parser position when applicable.
The configured stage/provider/model remain in the host log. Strict decisions and
the bounded retry remain; these diagnostics do not authorize tools or appeal a
provider rejection to Guardian.

HTTP rejection diagnostics retain bounded body shape/size/truncation metadata,
content-type category, sanitized request/edge IDs, and edge/auth challenge flags
when supplied by the server, including rejected WebSocket handshakes and SSE.
Diagnostics omit raw response bodies, arbitrary headers, cookies, authentication
values and malformed reviewer prose; normal decision reasons remain recorded.
HTTP 403 errors distinguish recognized access, usage-limit,
Daybreak and edge-challenge signals from an unclassified rejection; an absent body
cannot establish the reason. These rejections remain non-retryable and do not
select another transport. This improves future diagnosis; discarded historical
response content cannot be recovered.

Subscription WebSocket and SSE requests use Beale's own originator and versioned
User-Agent; API WebSockets and provider HTTP clients also include the Beale
User-Agent. These headers identify this application and do not impersonate a
first-party client. Rejection metadata distinguishes `websocket_upgrade` from
`http_response`. A rejected upgrade includes `inference_payload_sent=false`: the
socket was never opened and no `response.create` payload was sent on that
connection. `prepared_input_items` and `prepared_request_bytes` describe local
preparation, not a successful upload. HTTP responses conservatively leave payload
transmission unknown. An empty edge response does not establish whether account,
network, client compatibility or another access check rejected the connection;
a Cloudflare ray ID alone does not identify which layer made that decision.
HTTP 403 remains terminal; no fallback, credential change or alternate client
identity is attempted. These changes require app-server restart and do not by
themselves establish that a provider-side rejection has been resolved.

Scheduler yield wakes Swarm sleeps for checkpointing without treating slot release
as a coordinator outage or starting pending commands. Stop/reconfigure controls,
stale configurations and expired leases still block execution. Unexpected sleep
observation errors retain their underlying host log detail and return a bounded
safe cause. Rebuild and restart app-server and update guest runners to apply the
shared-loop behavior; no storage or wire migration is required.
