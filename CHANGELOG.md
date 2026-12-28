# Changelog

## Unreleased

### Beale

#### Added

- V2 Swarm messages have Standard and Urgent priority, shown in conversation canvases. Newly delivered urgent messages wake intended recipients in `swarm_sleep`, interrupt polling, and skip pending commands so the agent can respond. Protocol 3.61, board API 4, and peer compute protocol 7 require matching Desktop and participating app-server builds.

- V2 Swarm main agents and orchestrators gain `swarm_sleep` with a reason, live countdown, optional reviewed polling, and ordered follow-up commands. Expanded calls show scripts, command settings, and results. Desktop and app-server protocol 3.60 require matching builds.

- V2 adds Beale for Codex: a portable plugin bundling the shared Research MCP bridge and a read-only global workspace explorer with a workspace selector, surface graphs/inventory, findings ledger/plot, evidence, and history.

- V2 New Research adds OAI 948 with a single Find Audit Targets phase, durable coverage inspection, and explicit failed-item retries. Capacity, time limits, and compute selection reuse Classic Subagents.

- V2 macOS Desktop launches from a Beale app bundle with its Dock icon and name. Source launches also apply the Dock image after native window creation. The monochrome menu-bar icon opens Beale, copies the local app-server endpoint, and opens the authenticator QR.

- V2 OpenCode Browse remains disabled until enabled in Plugins. Its setup dialog provides copyable install and pairing commands, explains when pairing is complete, checks for Browse on the app-server host before enabling, and can be reopened from an enabled plugin card to connect a browser. The Windows pairing command uses Browse's installed path so it works in a terminal opened before installation. Protocol 3.52 adds host-reported Browse availability; rebuild Desktop and app-server together.

- V2 saved agent responses show a muted copy button and local completion time. Older responses without a recorded time still support copying; the latest response in each existing session uses its saved last-message time. Protocol 3.51 requires updating Desktop and app servers together.

- V2 session questions and Guardian decisions replace the composer with explicit choices and an Other text answer. Only the requesting agent waits; independent Swarm agents continue. Pending questions survive reconnects and preserve the unsent composer draft.

- V2 OpenAI supports GPT-6.3 Astra when Daybreak is None. The Daybreak Mode form has a research-mode selector; Security defaults to Blue and other modes to None. The existing Security choice is retained, and inference routing uses each workspace's saved mode across app servers. Protocol 3.46 requires updating Desktop and participating app servers together.

- V2 Swarm pulses active agent hexagons; successful writes briefly grow them and nonempty reads briefly shrink them.


- V2 Swarm messaging has Workspace, Session, and Shout channels. Workspace preserves reusable notes across sessions; Session coordinates agents across runs in one session; Shout reaches agents sharing a Local Only host, VM, or container across workspaces and primary app servers. Recent peer Shouts are supplied before inference. Swarm schema 21 and app-server Swarm-compute schema 8 add channel and resource ownership; peer protocol 6 requires participating app servers to update together.

- V2 bundles an OpenCode Browse Agent Plugin wrapper with the upstream Browse logo in its plugin card. Its MCP server runs on the session's primary app server, so local and remote VM/container agents use one paired browser through host-routed plugin calls. Browse must be installed and paired on that app server before use.

- V2 header quick access includes Automations with job and event-listener setup, plus Future jobs and Active and Past runs in third-tier lists.

- V2 Automations can schedule independent local single-agent jobs with UTC cron expressions or one-time ISO dates and optional time limits. A model can build and test a web/API event listener from a prompt; the app server polls its saved rule and starts a local session on a new matching event. Host migration 9 stores independent automation definitions and runs. Protocol 3.43 requires updating Desktop and app servers together.

- V2 session sidenav shows active findings created by the session with a compact rating breakdown; hovering opens their titles and ratings in a popout beside the sidenav.

- V2 header quick access opens Workspaces, Hive, and Settings menus with matching navigation icons. Workspaces includes creation and a third tier of session titles for each workspace; hover panels remain stable while the pointer rests on the trigger.

- V2 OpenAI subscription model picker includes GPT-6.1 Sol, GPT-6.1 Terra, GPT-6.2 Sol, and GPT-6.2 Astra when the selected Daybreak mode permits them. GPT-6 Astra is also available in Blue mode for approved Codex alpha accounts.

- V2 session sidenav shows a separate Orchestrator activity card for orchestrated Swarms, with live spawn, cancellation, messaging, steering, and completion events.


- V2 command execution offers an installed-shell selector for POSIX `sh`, Bash, zsh, fish, PowerShell 7, Windows PowerShell, and Command Prompt. Linux guest images can use `sh` or zsh without Bash. macOS hosts and guests, and Linux guests with zsh as their login shell, use zsh for native commands. Protocol 3.36 and guest protocol 1.9 require updating Desktop, app servers, and guest runners together.


- V2 Desktop shows a Swarm header tab when Subagents is selected and enabled. Graph groups active subagents by selected compute cluster.

#### Changed

- V2 Swarm floats zoom controls at the bottom left, groups its title and agent summary, and removes findings, surface, and artifact counts and their polling. Hexagon hover uses one content-colored card without a duplicate tooltip.

- V2 Swarm defaults to Auto zoom as agents accumulate, with smaller hexagons and hover details in dense views. Active agents remain visible as filled hexagons; large swarms reveal routes on demand and share coordinator routing work. Manual zoom remains available, with Auto restoring the fitted overview. Synthetic coverage includes 1,000 agents.

- V2 Swarm centers the orchestrator with Main Agent above it, sizes hexagons by direct children, and arranges children in a hexagonal perimeter or concentric rings with deeper branches outside. Names appear only on hover; actual conversations use straight spokes or smooth curves. Hovering or opening an agent or conversation highlights its connections while unrelated routes recede.

- V2 Swarm combines agents and messaging in one growing hexagon layout. Parent size follows recorded requester lineage; hexagons open agent sessions, including Main Agent, and message links open a pair’s canvas conversation with opposite-side bordered messages. Channel broadcasts remain separate. Compute classifications are retained. Protocol 3.63, execution API 4, and board API 5 require matching Desktop and app-server builds.

- V2 composer ribbon shows the configured agent limit with a live active-agent count, and the configured time limit with a separate hours/minutes/seconds countdown. Primary labels match the model name's weight. New sessions default to unlimited agents; `session-swarm-limit` migration 2 preserves saved ceilings and accepts zero for unlimited. Protocol 3.62 adds the configured time duration; update Desktop and app servers together.

- V2 Findings severity filters support multiple selections shared by Ledger and Plot and saved per workspace. All resets the selection; clearing the last severity restores All. Existing single-severity preferences remain readable.

- V2 Findings remembers optional lanes and severity per workspace in device-local Desktop preferences, including navigation and app restarts. Existing lane choices are retained; new workspaces show Reported, hide Rejected, and include all severities.

- V2 Findings uses a floating bottom-right filter for Optional Lanes and Severity, shared by Ledger and Plot. Reported appears on the right and Rejected on the left when enabled. Visible lanes share the existing board area with independent scroll positions.

- V2 Surfaces places Export Map and Import Map beside Add Surface with matching button styling. Export Map is hidden for empty maps; Import Map only appears when importing into the empty map is available. Graph and List fill the view to the bottom, and their floating filter shares the Findings filter's position. Both filter menus use the main content background with rounded 1px borders.

- V2 session composer provider marks match the ribbon's 16 px icons. Capacity uses a gauge, and the Swarm header tab uses connected nodes.

- V2 subagent canvas responses share the session hover copy controls and show the agent's recorded completion time on the final response.

- V2 subagent session canvases use the shared scrollbar at the canvas right edge and show top and bottom fades only where transcript content overflows.


- V2 composer ribbon text uses consistent sizing. Goal Mode sits at the far right and remains visible with the saved setting, locked during an existing session.

- V2 session transcripts use the shared scrollbar and overflow edge fades. History fades above and scrolls beneath the fixed composer, and the scrollbar stays at the main content area's right edge with the Session sidenav open.

- V2 session transcripts remove redundant top padding from Working/Worked rows so the gaps following sent messages and agent responses match.

- V2 sent session messages show a You-to-Main-Agent header with a copy button and local time below the rounded container, aligned to its right edge. Header text and arrows share one baseline across message positions. Sent-message and agent-response footers appear on message hover or keyboard focus while retaining their layout space. Header and timestamp text match the regular-weight 14px message content and response timestamps.

- V2 session user messages have a 1px rounded border matching the composer's corner radius and horizontal text padding, with 16px vertical padding and 10px row spacing.

- V2 Swarm keeps inactive agents gray and includes the main agent in the shared layout.

- V2 surfaces use in-scope/out-of-scope inclusion directly, removing Candidate/Approved controls and model approval requirements in Desktop and MCP. Existing candidates need no promotion; legacy review metadata and revision history remain readable. Auto-Review and Guardian retain scope checks. Protocol 3.58 requires updating Desktop and app servers together.

- V2 Desktop updates Rune and Rune Kit to upstream revision `5179a24c`, enables the modular features used by the UI and headless tooling, and migrates press handlers and borderless-window setup. Dockerfile progress uses the modal stack so cancellation preserves its editor. Rust remains pinned to 1.99.1.

- V2 OpenAI subscription model selectors offer GPT-6.1 Sol in Daybreak Blue mode alongside GPT-6 Astra, with requests using `daybreak_blue`. OpenAI enforces account access; API-key approval rules are unchanged. Rebuild and restart app-server to load the updated catalog and routing.

- V2 Beale for Codex hides out-of-scope surfaces by default while retaining unknown-scope records. The scope filter can show all or only out-of-scope records.

- V2 Beale for Codex uses larger vector hexagons for finding-stage headers and plot legends, preserving distinct edges on scaled displays.

- V2 Beale for Codex matches Desktop segmented controls and sizes the workspace selector to its selected name, including after renaming and on narrow layouts. The selector shows a vertically centered name beside its workspace logo or a muted folder icon. Surface graph titles wrap to three lines, and graphs scroll vertically only when their content exceeds the available view.

- V2 Beale for Codex generates content-based plugin build metadata and UI resource URIs so rebuilt interfaces do not reuse stale sidebar assets. Rebuild and reinstall the plugin, then reconnect Beale to refresh an existing worker.

- V2 Beale for Codex follows the Rune workspace layout with a single workspace toolbar, borderless finding rows, and continuous surface graphs. Colors and typography follow Codex's global MCP App theme. Guidance and Identity provide operator forms with revision checks and preserved workspace-removal semantics.

- V2 macOS Desktop places the sidenav toggle beside the window controls and before the left header label. Collapsing the sidenav also hides that label and the header history buttons while window controls are visible.

- V2 surface maps load categories first, page current records and history, cache graph topology, and apply incremental updates. Saves use per-record conflicts; bulk edits expose durable progress and resume/cancel controls. Explicit map export/import supplies portability. Protocol 3.56 requires Desktop and app-server updates together.

- V2 workspaces support up to 8,192 active surfaces, 8 MB requests, and 64 MB manifests/client snapshots, with matching Desktop validation and activity tracking. Protocol 3.55 requires updating Desktop and app-server together; the larger document bound accommodates retained metadata-edit history.

- V2 header quick access places New Research and Quick Chat above the category rows in the first tier, separated by a divider. Workspaces now begins its second tier with New Workspace.

- V2 New Research keeps workspace selection in the main content area and places Capacity and Time Left in the composer ribbon. Time Left displays the saved session deadline as a live shorthand countdown or ∞ when unset. Session detail protocol 3.47 requires Desktop and app-server updates together.


- V2 Swarm workers, including reviewers, can request nested subagents through the message board. The orchestrator alone approves and spawns them under the requesting worker's lineage; session limits and admission rules still apply.

- V2 modal panels and default footer buttons use the main content background across themes; accented actions keep their distinct fills.

- V2 session composer workspace, model, and Max Agents menus use the main content background with rounded 1px borders.

- V2 orchestrator event hover panels show the full event detail, participants, time, run, and sequence in a scrollable popout matching the session sidenav menus.

- V2 session sidenav popouts for usage, subagents, findings, and resource agents match the main content background with a rounded 1px border.

- V2 session sidenav uses the header's robot icon and lighter 16-point marks for tracking, usage, and findings.

- V2 Dark and Light default surfaces, chrome, text, and UI accents use greyscale. Dark content is black with white accents; Light content is white with black accents. Semantic status and chart colors remain distinct, and custom palette overrides remain available.

- V2 header tabs, quick access and session sidebar buttons, and Windows window controls fade slightly while the window is unfocused, then restore on focus.

- V2 Findings Plot opens a standard modal listing findings that share a scored point, instead of expanding the list below the chart.

- V2 plugin cards show only Skills and MCP Servers counts.

- V2 Hive clusters label app-server members Inference Servers. VM and container members place agent loops; inference servers route model calls. New sessions check model access on every selected inference server. Running sessions try another selected server when a peer is unavailable or inference fails, then use the owning app server. Protocol 3.45 requires updating Desktop and participating app servers together.

- V2 Hive container setup selects one owning app server. Hive discovers containers from connected app servers and catalogs them for cross-host cluster membership and Swarm placement. Existing multi-host definitions remain readable. Protocol 3.44 adds peer container inventory reads; update Desktop and app servers together.

- V2 New Research labels the time field Max Time Limit, shortens field guidance, and centers limit inputs vertically. Max Concurrent Agents appears only with an enabled, selected Swarm; hidden values are not submitted.

- V2 Findings ledger rating chips omit their hexagon, and score pairs show Impact and Reach labels.

- V2 Hive opens on App Servers by default and lists it first in Hive navigation.

- V2 Surfaces and Swarm graphs no longer draw a dot-grid background.

- V2 desktop status markers, finding ledger and plot markers, and surface graph nodes use hexagons in place of dots, diamonds, and circles. Surface hexagon edges animate while subagents are active.

- V2 Automation setup dialogs use the standard form card controls and a two-tier provider and model picker; workspace selection opens a compact menu instead of expanding the form.

- V2 Orchestrator activity uses distinct icons for each event kind and compact single-line sidenav rows; message details remain in full history.

- V2 default Dark theme uses subtler surfaces for forms and the session composer against the black content background; custom palette colors remain in effect.

- V2 workspace Findings moves rejected findings from the bottom of Ledger and Plot to a muted header count beside Add Finding. The count opens a scrollable rejected-findings dialog; Ledger and Plot use the freed vertical space.

- V2 workspace Findings ledger shows lane scrollbars only while their lane is hovered, keeping the bottom edge fade as the overflow cue.

- V2 Feature Details shows research-mode tabs with only the selected mode's tools and prompt guidance; feature cards show a minimum-to-maximum tool range across modes.

- V2 research Canvas tab bars use the main content background, and their tabs use transparent surfaces with 1px borders.

- V2 Orchestrator sidenav opens the orchestrator session in Canvas from its header and matches the Session card's status typography.

- V2 Feature Details shows the full tool list in two columns with its count, using the modal's main scroll area.

- V2 header tabs share a default width, and the quick access divider hides when the final tab is active or hovered without shifting the icon. The per-view sidenav starts collapsed, and its rail divider aligns with the flyout edge.

- V2 Dark theme uses black behind the main content and inset, rounded sidenav shell, including its header controls; session heat remains visible around the shell and across the rest of the header. Custom panel colors remain available.

- V2 session and Orchestrator sidenav cards use transparent surfaces with thin rounded borders; sent user messages have no outline.

- V2 Orchestrator activity shows the latest five events in a content-sized sidenav card, with timestamp tooltips and a window-bounded, scrollable full-history dialog above the composer. The session composer mutes the Max Agents value.

- V2 session composer labels the live Swarm ceiling Max Agents, toggles Goal Mode directly, and removes its turn and duration inputs and Repeat setup.

- V2 Home uses a static Workspaces label and no Tasks sidenav. Swarm sessions delegate work directly through agent lineage; retired task tools, operator task routes, and task assessment scheduling no longer run. Historical Swarm schema steps remain for existing databases. Protocol 3.42 requires updating Desktop and app servers together.

- V2 Finding Details offers the next stage for Candidate, Validated, and Screened findings, plus Review for Rejected findings. The action opens an editable New Research prompt in the finding's workspace with normal swarm and compute selection.

- V2 Desktop opens the session sidenav when saved subagents exist. New Research labels the existing Subagents mode Classic Subagents. Workspace Guidance rules save on addition and confirmed removal, without a Save Changes button.

- V2 orchestrated Swarm sessions run the user-facing main agent alongside the orchestrator. During an active turn, Desktop can send direction to the main agent, which can steer the orchestrator.

- V2 Findings Plot uses an open chart surface with only center cross lines, without quadrant fills or outer borders. Its main content background uses the shared dot grid. Legend toggles show solid stage color and text when active, and muted icon and text when hidden.

- V2 Swarm app-server cards stack resource circles and grow to contain them. The session sidenav keeps its subagent count and omits app-server resource rows.

- V2 Auto-Review rechecks current workspace scope after concurrent edits and retries a changed review. Repeated scope changes stop only the affected tool with a retry message; unavailable scope or review service still blocks execution.

- V2 Swarm serializes runner enrollment for assignments sharing a container, preventing duplicate runner identities during concurrent dispatch.

- V2 Swarm consumes completed background guest placements so subagents can dispatch even when each allocation pass exceeds the scheduler's short wait.

- V2 generated Dockerfiles that fail a build check can be revised by the default model and rebuilt up to four times, stopping if a draft repeats. The repaired source remains in the editor for review before saving; engine and network failures do not trigger source repair. Image authorization, missing-tag, and HTTP download errors can trigger repair of a generated source. A failed GitHub release asset download can supply bounded official release asset names to the repair model. Build checks report unavailable packages already named in the Dockerfile and download HTTP status without exposing raw build output. Protocol 3.39 requires updating Desktop and participating app servers together.

- V2 Dockerfile container submissions build the submitted source on every selected Hive app server before changing inventory, and the owner repeats the check at its save route. Failed builds report a bounded reason without exposing build output. The Dockerfile editor scrolls within its form row. Protocol 3.38 requires updating Desktop and participating app servers together.

- V2 assigned sessions stream committed reasoning summaries, tool activity, and Swarm agent states during a turn. Desktop keeps quiet local session streams open instead of reconnecting after 45 seconds. Session recovery migration 4 deduplicates live assigned-turn events across restarts.

- V2 custom container Dockerfile build failures end affected Swarm dispatches promptly; missing Python distributions receive a specific setup error. Cancelled children retain their own session status and metric instead of being counted as failed or completed. Host migration 8 stores child status separately from error state, and the Swarm migration corrects prior cancelled session children when their saved run status is available.

- V2 Webfetch retrieves published policy and complete structured assets from public HackerOne program pages without JavaScript. Other JavaScript-backed HTML can render in a fresh headless browser profile; Chrome, Chromium, or Edge must be available on the app server.

- V2 Desktop shows the session title in the Main Agent header tab, with a trailing fade when space is limited.

- V2 guest runner package validation identifies protocol and manifest mismatches in app-server logs. Session recovery skips Stop for completed assignments and ends on stale runner leases with the retained-work reconciliation state instead of repeated reconnects. Linux guest setup accepts Alpine's `sh` without Bash.

- V2 Hive app-server names are stored by the host and refreshed on each connected Desktop. Container definitions can target multiple Hive app servers; custom Dockerfiles sync to each selected host through a container-only peer route, and Swarm allocation considers available capacity across those hosts. Fleet coordination migration 4, compute migration 2, and protocol 3.37 require updating Desktop and participating app servers together.

- V2 Swarm app-server cards are shorter and omit resource labels. Hovering a capacity pie opens the same agent detail menu used by the session sidenav.

- V2 Desktop Session Tracking now opens with an activity overview of committed turns, time, model calls, tool outcomes, and recorded turn cadence. Swarm sessions add current agent states and lineage samples; the existing token analysis remains on a separate tab. Compare shows the same measures beside another session in the workspace, including per-turn and tool-error denominators, without a composite score. Incomplete legacy history and bounded previews are labeled.

- V2 research sessions support an optional Swarm maximum including the lead. New Research sets it; the composer can change it during a session. Swarm dispatch admits at most two new agents per scheduler pass and drains naturally after a decrease without cancelling active work. Host migration `session-swarm-limit` persists the ceiling. Protocol 3.33 adds the request, detail, and live update endpoint; update Desktop and app servers together.

- V2 Swarm subagents inherit the enabled feature tools and guidance in their parent assignment. Task-specific Swarm tool restrictions and existing feature scope and review checks still apply.

- V2 VM and container guests can execute `findings_verify`. Guest runner protocol 1.7 carries bounded verifier process facts; the app server evaluates oracles, records feature state, and commits the tool receipt. Guest images and app servers must be updated together.

- V2 Desktop keeps its own authenticator pairing with each remote app server instead of replacing it with the Hive host token. Remote servers saved earlier, or known only from the local roster, stay connected for compute but show as Hive members; add each again with an authenticator code to manage its virtual machines, browsers and containers.

- V2 Hive saves a container that names another app server on that server first, then refers to it locally. Removing or moving one retires it on its previous host when that host is reachable.

- V2 Add Finding uses the same labeled, divided form rows and input sizing as other desktop dialogs.

- V2 session work labels sit closer to agent text. Session usage continues to combine main-agent and subagent token counts in the sidenav and Insights.

- V2 Home shows Continue Research as a flat list with row dividers. Global Token Tracking is removed from the left rail and multi-workspace navigation; session usage and Insights remain available.

- V2 session work headers no longer draw a divider, and the session sidenav omits the Swarm resource section when no resources are started.

- V2 session heat follows the highest current finding rating instead of model-call volume and stays off until a finding exists. Ratings sum impact and reachability: Critical above 175, High above 140, Medium above 100, otherwise Low. Switching from session to workspace hides heat immediately. Finding creation collects provisional scores, and cards and details show ratings from the candidate stage.

- V2 tool review now considers explicit tool-install permission from the user session prompt or workspace `AGENTS.md`. Ordinary authorized installs and CLI use can proceed under the configured Auto-Review and Guardian rules; automatic continuations and agent-created task text do not grant permission.

- V2 container definitions can retain a reviewed local Dockerfile. Desktop can load one or draft it from instructions with the default model; the owning app server builds it before guest launch and probes the resulting image. Workspace-local CLI paths persist across shell calls. Protocol 3.26 and peer compute protocol 3 require updating Desktop and participating app servers together.

- V2 Home shows clickable unread Finding and Surface counts beside each session title. Visiting a workspace's Findings or Surfaces view checks that kind independently; disabled features hide their pills. Protocol 3.25 adds per-session creation counts, so update Desktop and app servers together.

- V2 new research sessions save short model-generated titles, using the configured small model when available. Desktop shows the titles in the Home workspaces sidenav and keeps its existing header behavior; a prompt-derived title remains if generation fails.

- V2 research sessions tint the window background with the selected theme's Heat Palette color, advancing through activity levels as saved and live model calls accumulate.

- V2 header tabs use a translucent active fill and hover state so session heat remains visible beneath them.

- V2 Findings shows reference applicability separately from historical lifecycle status, preserves target snapshots during surface edits, and supports audited reopening of rejected findings. Protocol 3.24 requires updating Desktop and app servers together.

#### Removed

- V2 permanently removes the Memories and Runbooks features, including desktop activity labels and session fields.

- V2 no longer bundles Apple Security Devices, Apple Target Flags, Meta Skills, or Microsoft Security Devices. Plugin support and user-installed packages remain available.

- V2 header no longer shows the manual Open Canvas / Close Canvas button; opening a subagent or surface still opens its canvas.

- Removed the obsolete Sidebar View metric from v2 feature cards.

- Removed v2 Research Tools end to end: Hive UI and Tools card metrics, catalog, preferences, API routes, descriptor metadata, and prompt guidance. Protocol 3.4 removes its contracts and Hive migration 10 drops the settings table; update Desktop and app servers together. Server editing and VM execution are retained.

- Removed the v2 Swarms feature, templates, compute selection, and swarm session controls.

#### Added

- V2 sessions collect committed turn, tool, model latency, token, and subagent report metrics, with paged event history. Swarm records agent status counts at each lineage revision and exposes current counts and paged samples. Protocol 3.34 adds an authenticated session metrics query. Host schema 7 and Swarm schema 16 begin history collection on upgrade; aggregate totals remain available for older sessions. Update clients and app servers together.

- New Research offers None or Subagents when Swarm is enabled for the workspace and shows a muted Feature Disabled value otherwise. Standalone sessions show Agent Compute; Subagents sessions show Lead, Discovery, and Validation Compute. Protocol 3.30 carries the mode and selections. Selected guest compute now runs the full top-level agent loop through the app-server proxy, with durable session turns, progress, tool receipts, Goal Mode continuation, session titles, recurring jobs, and Swarm lead placement. Session recovery migration 3 tracks guest progress replay. Update Desktop and app servers together.

- Dockerfile generation from custom instructions now streams model progress and the candidate source into a cancellable Quick Chat style panel while the container editor stays open. Protocol 3.29 adds the draft stream; update Desktop and app servers together.

- New Research accepts an optional whole-minute session time limit. The app server persists its wall-clock deadline across restarts, asks the main agent and Swarm guests to wrap up at the limit, and stops remaining work after at most 10 minutes of grace. Protocol 3.28 requires rebuilding Desktop and app servers together.

- V2 session sidenav shows Swarm app servers and started virtualization resources with capacity slices. Hovering a resource lists active agents and their latest commentary, refreshed while open. Protocol 3.27 and peer compute protocol 4 require updating Desktop and participating app servers together.

- V2 surface graphs show blue active-agent circles and a top-right subagent count, derived automatically from successful individual surface tool calls. Live refresh includes agent-created graph records while preserving unsaved operator edits.

- V2 Findings now uses domain-specific records, evidence-backed assessments and revision history outside Security. Research Map replaces threat-model workflows with domain entities and exploration questions; Desktop shows domain details instead of impact/reachability plots.

- V2 workspaces select Security, Mathematics, History, Puzzles, Investigations, or Ciphers Mode at creation. Mode is saved with workspace identity and inherited by research sessions and delegated tasks; existing workspaces default to Security. Protocol 3.21 and workspace manifest schema 9 require updating Desktop and app servers together.

- V2 features default to enabled when no preference exists, preserving explicit disables and workspace scopes. Feature catalogs and activity labels reflect the expanded tool set.

- V2 artifact downloads now retain their destination and saved file/directory progress across Desktop restarts. Task details offer Resume download; durable completion receipts recover interrupted installation acknowledgements and cache cleanup.

- V2 task details list published files and directories across attempts with producing agent, attempt and run provenance. Downloads preserve directory structure, verify content, and resume saved chunks after interruptions.

- Completed Swarm task work is assessed by a context-isolated subagent in the same run and session. If evidence is missing, feedback resumes the original worker and task attempt with its prior conversation. Protocol 3.16 assessment records remain readable; Swarm migration 14 stores assessor identities.

- Task details add Requeue Task for cancelled or failed work, preserving prior attempts and the selected compute cluster. The harness starts a new attempt when capacity is available. Interrupted requests can be retried safely. Protocol 3.15 requires updating Desktop and app servers together.

- Task details add Cancel Task for queued work before execution starts. Cancelled tasks retain their history under Done, and interrupted requests can be retried. Protocol 3.14 requires updating Desktop and app servers together.

- Task details show the selected compute cluster and allow workspace-filtered changes while queued before execution. Interrupted edits retain their request for Retry. Protocol 3.13 requires updating Desktop and app servers together.

- New Task adds a compute cluster selector filtered by workspace, with Local Only always available. The selection persists for queued tasks and saved plans. Protocol 3.12 requires updating Desktop and app servers together.

- Tasks sidenav adds New Task with workspace, plan, criteria, priority and compute purpose fields. Operators can save a plan or queue it without an active Swarm agent; the harness starts a run when capacity is available, with durable startup identities. Protocol 3.11 requires updating Desktop and app servers together.

- Home's Tasks selector changes only the sidenav. Task rows show two-line descriptions, workspace marks/names and creation times; pinned Queued, Working, Waiting and Done counts filter tasks across registered workspaces. Selecting a task opens its plan, attempts and decisions. Protocol 3.9 requires updating Desktop and app servers together.

- V2 research sessions reconnect with durable turn identities and event cursors, display recovery progress, and reattach unfinished sessions after Desktop restarts. Protocol 3.7 requires updating Desktop and app servers together.

- V2 defines the versioned guest-runner proxy contract, canonical agent checkpoints, lease and operation recovery records, artifact transfer, and optional-feature tool routing. Guest launch and compute routing are not enabled yet.

- V2 workspace Identity adds name-confirmed removal from the registry without deleting files or saved research data. New Workspace can re-add existing workspaces through Local Directory, preserving their identity and history. Protocol 3.5 adds registration and removal endpoints; update Desktop and app servers together.

- V2 research sessions and Swarms assign main, leader, and spawned agents short workspace-unique names. Host migration preserves prior Swarm reservations and names existing main sessions; names remain reserved across session history and restarts, including beyond one million agents per workspace. Protocol 2.60 exposes main-agent names in session summaries; update Desktop and app servers together. Existing saved Swarm agents without names remain readable.

- V2 Add Compute Resource offers compute-specific auto scaling. Docker and Podman resources can allow concurrent instances or limit each image configuration to one active allocation. Hyper-V can export and import per-agent VM clones and execute through host-stored PowerShell Direct guest credentials; macOS Tart can clone and run per-agent guests through Tart Guest Agent. Idle managed clones are removed after 24 hours. Protocol 2.59 and Hive VM settings migrations carry the policy; update Desktop and app servers together.

- V2 adds a Bugcrowd Research Kit for public in-progress engagements. New Research imports the published brief, grouped scope, and logo for model review, then saves the brief snapshot in the workspace. Protocol 2.58 updates the Research Kit catalog; update Desktop and the app server together.

- V2 Swarms and Fleet controls add multi-destination drafts, account-aware pacing, saved hierarchy and recovery status, Linux image registration, and retention/discard actions. Existing scans retain their saved configuration when Swarms is disabled for new scans.

- V2 renames Graphs to Swarms, exposes leader/deputy/worker definitions in New Scan, and removes sequential-stage controls. Local hierarchy execution uses durable child identities and mailboxes; No Subagents remains ordinary local research.

- V2 adds a globally enabled HackerOne Research Kit in Extensions and New Workspace, with streamed import and model review progress in the workspace quick chat.

#### Changed

- V2 system prompts now use a domain-neutral base with mode-specific research methods, evidence standards, and result guidance across imports, sessions, Quick Chats, and delegated work. Stock prompts upgrade automatically; custom host prompts and existing workspace guidance are preserved.

- New Task uses shared form card styling, field labels, separators, right-aligned actions, and anchored popup menus with keyboard navigation.

- V2 Home shows a plain Workspaces label when Swarm is disabled or unavailable; a stale Tasks selection falls back to Workspaces.

- V2 Hive cluster and container configuration is app-server-owned, with revision-checked edits and a one-time import of Desktop inventory. Discovery and Validation compute selections persist with sessions and recurring jobs; execution routing and concurrency enforcement are unchanged. Protocol 3.6 requires updating Desktop and hosts together.

- V2 workspace creation is labeled New Workspace; New Research remains the session creation view.

- V2 Features and Plugins cards move their info buttons to the top-right header, matching Hive card actions.

- V2 Features, Plugins, and Research Kits cards use transparent backgrounds with their existing borders.

- V2 App Server cards use a top-right pencil in place of the footer details button. Manual Add and Edit App Server use the shared settings-form layout.

- V2 Hive defaults to Clusters and lists it first in the sidenav.

- V2 Cluster cards show a single Members total in place of separate app-server, VM, and container counts.

- V2 Cluster cards add CPU, Memory (Available), and Disk (Available), summed across distinct app-server members. Local Only uses the local server report; missing resource reports show Unavailable instead of partial totals.

- V2 App Server cards label Memory and Disk as Available and show each total followed by available capacity in parentheses.

- V2 cluster forms omit the Used For field. Existing saved values are ignored, and clusters are available to all compute pickers within their workspace scope. Local Only remains available in every picker.

- V2 New Research connects Discovery Compute and Validation Compute to saved clusters filtered by the selected workspace. Local Only is always available; each dropdown keeps its own draft choice and falls back to Local Only if unavailable. Execution routing remains unchanged.

- V2 Local Only is always enabled for All Workspaces. Its cluster card shows a fixed label, and prior saved workspace restrictions for Local Only are ignored. Custom cluster selections remain editable.

- V2 Cluster cards show app-server, VM, and container counts between separators and move editing to a top-right pencil icon. Virtualization cards remove the lower metrics separator now that their footers are gone.

- V2 VM and container cards show Max Concurrent Agents and move edit icons to the top right, removing their footers. Edit VM includes the enabled toggle. Cluster cards save workspace selections in Desktop inventory, defaulting to All Workspaces; existing VM scopes and session routing remain unchanged.

- V2 container cards use MIT-licensed Devicon Docker or Podman vector marks according to their selected engine. The Containers tab uses the Docker mark in place of the package icon.

- V2 container forms place Engine before an operating-system image dropdown. Docker and Podman offer Ubuntu, Debian, Alpine Linux, Fedora, and Other; Other reveals Image Name and preserves saved custom references.

- V2 VM and container add/edit forms save Max Concurrent Agents per resource, defaulting existing and new resources to 1. VM values persist on the owning app server through Hive migration 9 and protocol 3.3; container values remain in Desktop inventory. Concurrency limits are not enforced yet.

- V2 workspace logos render with slightly rounded corners in navigation, cards, and logo previews.

- V2 Cluster and Container modals use the shared settings form layout. Clusters offer separate multi-select dropdowns for app servers, virtual machines, and containers.

- V2 Virtualization and Home workspace cards use transparent backgrounds with rounded borders. VM and container cards share the same header and detail-row layout.

- V2 Virtualization drops the Status row from VM cards. Container forms save an Auto-Scaling preference and cards display it. Existing containers default to Off.

- V2 VM and container cards use pencil icons to open their edit forms. Edit VM updates Hyper-V guest credentials.

- V2 Hive shows both add actions in All Virtualization and the matching action on each resource tab. Add VM uses Management Tool and optional Hyper-V guest credentials. Virtualization removes the Used For selector and Can Run card control.

- V2 Hive separates VM and container inventory into Virtualization and adds editable inventory groups under Clusters. New Research restores the original compute form layout and shows Local Only for discovery and validation.

- V2 Hive app-server cards have transparent backgrounds and retain their rounded borders. A status dot and contract version sit beneath the name beside the OS logo, and CPU, memory, and disk share one stats section.

- V2 Hive joins establish reciprocal, pairwise app-server connections and reconcile earlier Desktop connections into a shared host roster. Protocol 2.61 requires all participating Desktops and app servers to be updated together.

- V2 New Research selects the active Research Kit from a dropdown beside its Import Source option; Import Details contains the selected program input.

- V2 workspaces open Findings by default when it is enabled, and place Findings before Surfaces in the workspace view tabs.

- V2 workspace Surfaces opens Graph by default regardless of record count; List remains available as an explicit view choice.

- V2 New Workspace uses a New Research title with its view tabs and Cancel/Next or Create Workspace actions in one responsive header. The breadcrumb and introductory subtitle are removed.

- V2 Settings shows one flat sidenav list, with Features, Plugins, and Research Kits between Providers and Archive. Extension headers use their section icons. Safety places its add-rule action beside the view tabs and removes the repeated rule-list heading and description.

- V2 renames Fleet to Hive in the product UI and guidance while preserving existing feature IDs, protocol names, and saved connection files. The Hive comb icon moves above Settings and shows only a red local or orange enabled-remote app-server issue dot; remote status refreshes in the background.

- V2 Fleet places Add App Server and Add Compute Resource beside their view tabs with the same action styling as workspace add buttons.

- V2 Add Compute Resource places Compute Type before Runs On and adds a Discovery/Validation Used For selector. New Research lists each registered container resource only for its selected uses. Existing resources default to both uses. Protocol 2.55 and a VM settings migration preserve this metadata; update connected desktops and app servers together.

- V2 Linux and Windows app servers can use rootless Podman as their container engine with `BEALE_CONTAINER_ENGINE=podman`. Windows pins a local Podman machine, measures guest and backing storage capacity, and serves the scoped worker route on the machine gateway. A host with retained container state cannot switch engines or Podman machines. Protocol 2.54 adds the engine to the Fleet app-server descriptor; update connected desktops and app servers together.
- V2 Docker compute registration selects multiple app servers in one dropdown and chooses AMD64 or Arm64 separately from each host's reported CPU architecture. Hosts save the same resource ID and the Fleet view groups them; partial saves can be retried without changing that ID. Protocol 2.53 adds CPU architecture to the Fleet app-server descriptor, so update connected desktops and app servers together.
- V2 Compute Resources no longer shows the manual environment refresh button or host storage summary; resource inventory still refreshes automatically.
- V2 Fleet renames VMs / Containers to Compute Resources and moves resource creation into a settings-style modal with right-aligned Compute Type and Virtual Machine dropdowns, a content-sized Runs On dropdown, and a compact Image input. Docker images and discovered Hyper-V VMs can be registered there; Tart is listed as unavailable. Unregistered VMs no longer appear in the resource list. Existing saved VM settings count as registrations. Protocol 2.52 adds a VM inventory registration field; update connected desktops and app servers together.
- V2 Desktop uses New Research and session terminology across navigation, empty states, archive, insights, Swarm controls, and session errors; internal scan IDs and protocol fields are unchanged.
- V2 New Scan presents Leader, Deputies, and Workers model selectors for every Swarm, with deputies and workers grouped under Subagents.
- V2 New Scan places Discovery and Validation Compute selectors in a form below models. Each allows one configuration and defaults to Locally; container registration stays in Fleet. Current Swarms use Discovery for all subagents; Validation is a draft choice for the planned replacement.

#### Fixed

- V2 Desktop accepts validated Swarm sleep updates without disconnecting the session stream, preserving countdown progress and Stop while agents continue running. Session event validation now requires an explicit branch for every known event kind.

- V2 session canvases preserve the sidenav's prior open/closed preference, including when switching agents or canvas views. Closing a subagent canvas no longer automatically opens a previously closed sidenav.

- V2 Swarm shows one Main Agent across session turns, preserving current status, historical children, and combined conversation history. Saved and live turn summaries no longer add duplicate main nodes. Internal execution and messaging identities remain unchanged; existing sessions need no migration.

- V2 session composer fades stay behind the composer, navigation dividers, and scrollbars after navigating away and returning.

- V2 Desktop updates Rune and Rune Kit to `26e8fcc0`, which refreshes paint-order and other slot-indexed tables after UI-tree compaction and hardens sparse-slot traversal. This addresses dead-slot crashes when leaving a session through the hover sidenav.

- V2 Desktop disables Rune's optional retained-paint optimization to avoid cached-topology crashes during session-stop animations. Fresh painting may increase CPU usage in animated views.

- V2 Desktop initializes shader-backed layer effects before rendering hover sidenavs and other popups, preventing a missing-renderer-hook panic. New Research compute rows retain stable identities when Swarm configuration changes.

- V2 Desktop removes redundant hover commits in quick-access history and session popovers, stabilizes settings and Session Tracking content across view changes, and supplies accessible names for text fields.

- V2 Windows Desktop reserves 8 MiB for its main UI thread's stack, fixing native startup stack overflow after the Rune update. Stack memory remains committed on demand.

- V2 New Research clears stale session errors when returning to a blank draft and detaches pending first-turn results when starting fresh. Provider model refresh loads only the selected sign-in method, avoiding API-key requests while Subscription is selected.

- Completed leads waiting on descendants no longer consume a Swarm execution slot, allowing capacity-one sessions to advance to their orchestrator.

- V2 Swarm sidebars distinguish local server timeouts from invalid health responses and protocol mismatches instead of recommending an update for every failed health check.

- V2 New Workspace loads the default large model for the draft's research domain when opening Import or changing domains, so a model catalog from another view does not block import.

- V2 orchestrator transcripts select the latest turn for a persistent agent identity, and Desktop invalidates cached detail when that agent's status or completion changes.

- V2 Desktop keeps the session sidenav slot in place while switching between sessions, preventing the main content from widening and snapping back during a load.

- V2 Desktop restores saved session models on reconnect, refreshes catalogs for the workspace research mode, and no longer silently substitutes a provider default. Session work timers resume host-recorded elapsed time across navigation and reconnects. Protocol 3.50 requires updating Desktop and app servers together.

- V2 Desktop session sidenav shows active and unconfirmed subagent counts together when any subagent is uncertain or stopping.

- V2 Desktop accepts older saved turn-completion events whose commentary and reasoning positions exceed the capped visible tool list, allowing session streams to replay through those turns.

- V2 Hive refreshes containers from connected app servers under their canonical host IDs, so they appear in Virtualization and cluster member choices. Failed remote reads are reported in those views.

- V2 workspace Findings Ledger and Plot fit the main content height without a persistent outer scrollbar; Plot also accounts for wrapped legend rows and the collapsed unrated section.

- V2 workspace Surfaces graph keeps its dot grid and graph content visible behind the top and bottom controls on the main content background.

- V2 session sidenav findings popout opens the same Finding Details modal as the workspace ledger, using the session's workspace to load the selected finding.

- V2 Hive keeps verified app-server health visible during virtual machine inventory refreshes and treats unverified connections as neutral in its sidenav indicator.

- V2 Orchestrator sidenav keeps its empty-state message stable during activity refreshes.

- V2 session sidenav counts all Swarm descendants, including orchestrator workers, and the Swarm graph header matches placed agents instead of counting a queued lead.

- V2 Desktop accepts saved orchestrator IDs from early orchestrated Swarm runs in session streams, so those sessions remain readable.

- V2 Tasks sidebar distinguishes saved plans from admitted work within its Planned / Queued list and labels terminal work Closed. Unqueued agent plans close as cancelled when their session finishes, including plans left by older runs; active Goal Mode sessions retain plans across continuation turns.

- V2 Swarm graph matches the Surfaces dot grid and retains the last valid agent placements through a slow or failed refresh. Execution snapshots batch agent activity reads to stay responsive under concurrent runs.

- V2 Swarm graph reuses its last viewed placements and workspace totals immediately when reopened, then refreshes them in the background. Cached placements are scoped to their session.

- V2 session token and cache totals update during guest and Swarm turns as provider calls finish, including usage recovered after an app-server restart and usage from children without a saved outcome.

- V2 Stop requests reach the app server even while a session stream is being admitted. Pending Swarm agents show a stopping status, and Stop can be retried. An explicit recovery action fences expired guest assignments and closes a stopped turn without claiming that external processes exited (protocol 3.41).

- V2 Goal Mode pauses when Auto-Review is unavailable and omits first-turn Swarm and time-limit options on later continuations. Auto-Review queues calls by provider and authentication mode and backs off on rate limits instead of retrying them immediately.

- V2 stopped Swarm turns wait for child agents to reach terminal states before saving the session, so a stopped session no longer retains a working subagent.

- V2 Virtualization warnings identify the saved Hive app server whose sync or VM inventory refresh failed, without implying that local resources failed.

- V2 assigned sessions retain feature-specific tool summaries, and Desktop labels Swarm delegation, status, task, and artifact calls by action instead of showing “Run tool.” Repository-relative code surfaces may reuse a path under different top-level surfaces; duplicate paths within one top-level surface receive a specific error.

- V2 provider streams accept output item counts beyond the former 32-item cap while bounding retained output by the runner frame budget. Tool-call counts now follow the shared runner contract instead of a provider-local 16-call cap.

- V2 host Swarm checkpoints accept tool arguments with equivalent JSON formatting, preventing a completed tool call from repeatedly interrupting its worker before the checkpoint is saved.

- V2 Desktop lists Tart VMs alongside Hyper-V VMs instead of rejecting the host's whole VM inventory, and saves a paired remote app server under its Hive host ID so clusters, VMs, and containers on that host can be placed. Cluster members saved under an earlier Desktop-local ID must be re-added.

- V2 Desktop accepts saved assigned-compute commentary events created without a segment index, so those turns can complete in the UI.

- V2 Home session highlights span the full row, including the Archive button area. Titles use the available row width while the Archive button is hidden.

- V2 Desktop offers explicit operator acknowledgement for interrupted session tools with unknown outcomes. Checking effects and closing the turn preserves error records without rerunning tools, allowing the session to continue. Protocol 3.23 requires rebuilding Desktop and app servers together.

- V2 workspace modes remain available in registry listings when files are missing or invalid. Host schema 5 caches registered modes; modern manifests require an explicit mode, and all workspace views share bounded identity validation. Security Research Kits no longer silently change the selected mode.

- V2 Hive removes the hidden Can Run gate. Registered, enabled, running VMs are available within their saved workspace scope. VM capacity is operator-managed, while container scaling preferences remain available. Protocol 3.2 retires VM run-allowance and scaling fields; update Desktop and app servers together.

- V2 Hive probes a saved app server over HTTPS even when Tailscale's peer status has a stale offline flag. Same-tailnet identity and peer address checks still apply.

- V2 pairing QR setup replaces a stale Tailscale Serve mapping to an unreachable loopback listener on Beale's selected HTTPS port. Live listeners, non-loopback proxies, and ports with additional routes remain protected.

- V2 opening the app-server tray or Desktop pairing QR configures its Tailscale Serve HTTPS link when the port is free. The tray reports link readiness, and Tailscale Import explains an unreachable link. Existing Serve routes are preserved.
- V2 HackerOne Research Kit imports repeated assets with conflicting public scope records as one out-of-scope surface with both record links and a manual authorization warning. Model review cannot replace the conflicting source instructions.

- V2 workspace import progress separates status, reasoning summaries, commentary, and tool calls in the Quick Chat panel. Streaming reasoning keeps each provider summary distinct. Protocol 2.57 carries import transcript event types and summary identity; update Desktop and the app server together.

- V2 HackerOne Research Kit coalesces matching structured-scope rows and reports source rows and distinct assets separately.

- V2 Desktop accepts the full workspace creation response when a logo is present, avoiding a false error after the app server has created the workspace.

- V2 New Workspace General offers a workspace logo picker for manual and Research Kit drafts. Returning to Import without changing its input keeps a completed import valid; changing the input requires importing again.

- V2 HackerOne Research Kit imports the program profile picture as the workspace identity logo when available. Protocol 2.56 carries the 64×64 logo through workspace import and creation; update connected desktops and app servers together.

- V2 Windows Podman app servers start the scoped worker-route listener on the machine gateway, allowing selected container workers to reach the leader when the host firewall permits the port.
- V2 Swarm agent tabs read the host's agent states (running, waiting and suspended count as active; any active agent of a profile wins), so scans reopened without a stream no longer show active agents as Inactive. The status line shows queued, blocked and stopped agents.
- V2 Swarm handoff lists show the newest handoffs, open ones first, and label a missing sender instead of rendering an empty name.
- V2 background re-reads of a running scan happen only while the scan view is open, update the sidebar entry and refresh an open subagent canvas. Large Swarm overviews are decoded once per change instead of on every render, and session replies over the size limit are refused while being read.
- V2 Fleet inventory makes one Tailscale status read and one descriptor probe per host per pass, fetches up to four hosts in parallel, and periodic polls no longer queue back-to-back reloads.
- V2 Fleet's authenticator QR dialog shows pairing state and the number of paired clients, with Re-arm, New Secret and Revoke Paired Clients controls.
- V2 Swarm sessions show per-profile token usage, model usage, charts and the scan's handoffs; the host previously sent none, so insights were blank for every Swarm scan. Subagent turns, saved under each agent's own session, count toward their profile. Desktop accepts up to 64 profile metrics and handoffs from any profile in the saved definition.
- V2 adds an End scan control for running Swarm scans, including ones reopened after a restart or navigation with no attached stream, and refreshes such scans about every 10 seconds so their hierarchy and status no longer freeze. Ended scans show no End scan control and are no longer refreshed; End scan stays available when a newer host's overview cannot be displayed, and its pending state and errors apply only to the scan being ended. A refresh drops leftover live activity, so finished agents no longer look active. Protocol 2.51 adds `POST /v1/sessions/{id}/swarm/stop` and an optional `ended_at_ms` in the Swarm overview; rebuild Desktop and the app server together.
- V2 Desktop skips stream event kinds it does not know and shows a well-formed Swarm overview it cannot read as unavailable, instead of abandoning or rejecting the scan. Handoff statuses added by a newer host are displayed as text, and agent states it does not know are ignored.
- V2 Swarm transcript labels use the current tool names and the host's summaries ("Spawned investigator subagent", "Handed off to ...", "Completed a handoff", "Materialized ..."); retired inspect/receive labels are removed.
- V2 New Scan chooses Basic Subagents or No Subagents from the scan's own workspace when Swarms is enabled per workspace, instead of the previously selected workspace.
- V2 Swarm and Fleet control replies (allocation and retention inventory, configurations, accounting status) accept up to 4 MiB instead of 8 KiB, so the Fleet view, New Scan destinations, and Keep/Delete/Discard keep working as allocation history grows. Canceled allocations are no longer listed.
- V2 live Swarm updates retire committed transcript and usage events without losing a later active turn. Stop replay preserves completed results, retries transient failures, and keeps the stream connected if cancellation needs another attempt.
- V2 Stop cancels pending scan preflight and is replayed after an in-flight submission is accepted. Account/pacing controls reject stale host/provider resolutions. Fleet refreshes retention state after rejected or lost responses and excludes native local work from the Containers filter.
- V2 session and tracking usage views accept custom Swarm profile identifiers up to the shared contract limit.
- V2 saved Swarm views retain their own bundled or custom definition, profile revisions, and leader rule without changing the new-scan catalog. The scan selector uses Swarms terminology throughout.
- V2 saved Swarm views remain readable after snapshot-cache pressure. Least-recently-used eviction releases unused views while active callers retain their snapshots; reopening evicted revisions does not require restarting Desktop.
- V2 New Scan balances spacing around the workspace heading, matches agent model controls to the graph selector, and opens graph model option lists to the left of their settings menu.
- V2 New Workspace and saved workspace guidance editors keep long AGENTS.md text inside a scrollable field instead of painting over the form actions.
- V2 New Scan counts distinct models in agent and subagent summaries, so agents sharing one model show its name instead of a repeated assignment count.
- V2 Quick Chat messages use the session transcript's user and assistant styling with smaller text, headings, code, and bubble spacing for the narrow panel.
- V2 Surfaces Graph uses a theme-aware dot grid, including behind its fixed header and footer.
- V2 macOS window controls align vertically with the sidenav title. The windowed header stays stable with a rounded lower corner above a compact icon rail when the sidenav collapses; fullscreen restores the toggle-first header while the controls are hidden.
- V2 header sidebar and history icons use the rail icons' muted color; unavailable history actions remain dimmed.
- V2 segmented button groups now have even left and right padding, including compact workspace and Findings controls.
- V2 surface connection views have a dedicated Back control that restores the originating view, filters, sort, and page. Graph and Inventory tabs exit the neighborhood filter.
- V2 Fleet shows its sidenav on hover when the sidebar is collapsed, matching the other navigation icons.
- V2 Home shows "No tasks yet." in the sidebar when Tasks is selected.
- V2 per-view sidenavs use the same theme-aware color for selected row labels and their icons.
- V2 Findings ledger lanes now fill the available workspace height instead of stopping above the window bottom.
- V2 Surface Canvas tabs now slide into view when opened from the network.
- V2 research header separators stay mounted and change visibility immediately, preventing neighboring tab text from sliding when a tab is hovered or selected.
- V2 session sidenav now uses the main content background behind its card instead of exposing the window gradient.
- Collapsing completed v2 session work now hides reasoning summaries and commentary alongside tool activity while keeping the agent's final message visible.
- V2 desktop now writes private, rotating diagnostics with connection transitions and session load and turn failures while retaining console output.
- V2 Providers now opens the official Codex sign-in for OpenAI subscriptions and reports Codex host sign-in state; the Beale OpenAI Reconnect and Forget controls are removed.
- V2 sessions close unreviewed parallel tool calls before saving OpenAI context and repair earlier incomplete context when resumed. OpenAI input rejections now show a specific session error instead of a generic provider failure.
- Long v2 graph turns can save more than 512 model calls and large subagent transcripts without rolling back the agent's entire turn. Long non-OpenAI provider conversations no longer fail solely because they contain more than 192 input items. OpenAI WebSocket 403 responses now surface as account or model access denials. Disabled review rules no longer stop otherwise approved tools.
- V2 session token totals and Insights now advance after each completed provider call, including subagents, while a graph turn is still running. Research Pipeline roles stay within their finding stages, and successful read or bash results expose the evidence reference needed to validate a finding. An unavailable permission review ends the affected turn with a specific error instead of retrying tools indefinitely.
- Configured OpenAI remains visible in the v2 session provider picker when its model catalog cannot load. Previously saved subscription model defaults keep session selection usable; otherwise the composer and Providers settings offer a model-list retry.
- V2 graph sessions now keep subagent activity in child transcripts and restore it in Canvas. The desktop accepts longer commentary sequences in session detail.
- V2 prompts request user-visible agent commentary, including for existing custom system prompts. Long turns retain commentary and reasoning entries, and saved provider interruptions include a specific cause when available.
- Session detail keeps the newest tool activity within its protocol boundary during long-running turns instead of rejecting the session.
- V2 desktop accepts saved graph turns with up to 4,096 inspectable tool entries, matching the app-server detail boundary. Busy graph sessions return the newest complete turns that fit. Turn and reload failures keep live activity visible.

#### Changed

- V2 scans accept a message while a Swarm is running: typing in the composer turns Stop into Send, the message is queued for the leader as its own turn, and the new stream replaces the current one without stopping the scan. An unaccepted message returns to the composer. Requires an app-server with the detached Swarm scheduler.
- V2 Graphs labels the selectable flows Basic Subagents, VDH VVS Swarm, OAI 948 Swarm, and No Subagents. Sequential Research Pipeline is retired for new scans; saved sessions retain its runtime and graph ID.
- V2 New Scan consolidates graph selection, agent and subagent model summaries, and optional stage duration into one settings form. A single top-level agent's model is selectable in the form; other agent models use modals. The Main Agent row describes its coordinating role, the background is plain, and hidden concurrency controls use host and profile defaults.
- V2 Graphs replaces bundled Scout, Reviewer, and Prover workers with declarative Mapper, Investigator, Experimenter, Challenger, and Builder profiles. New Scan configures their models; legacy profiles remain available for saved custom templates.
- V2 desktop calls research sessions scans throughout the interface and renames New Research to New Scan. New Scan centers “Scan the security of” and the workspace picker together in one row instead of a breadcrumb.
- V2 Graphs now loads its four bundled graph layouts, delegation routes, peer handoffs, scheduler settings, and versioned role profiles from validated definitions. Existing graph IDs are retained.
- V2 Graphs loads validated custom peer templates from the app-server's `graph-templates/` directory and lists them in New Scan. Custom sessions save the selected definition so changes to the source file do not alter running sessions. Protocol 2.33 adds the template catalog and saved definition fields; update connected desktops and app-servers together.
- V2 Providers marks configured provider tabs with a green status dot, including Custom when at least one custom provider has a saved API key.
- V2 Fleet gives App Servers, Virtual Machines, and Research Tools view titles beside their tabs. Research Tools adds All Research Tools, Allowed Locally, and Allowed in VMs filters for the selected app-server.
- V2 Settings title rows no longer leave extra space below the tabs. Providers moves Default selection from the header dropdown to a switch on each provider's card.
- V2 Token Tracking, Features, Plugins, Safety, Appearance, Providers, and Archive place workspace-style titles beside their view tabs, with compact or wrapped controls at narrow widths.
- V2 Surfaces renames Inventory to List and refreshes its flat rows with larger text, scope badges, clearer connection counts, and quieter actions.
- V2 Guidance puts Rules before AGENTS.md, moves Add Rule into the header, and shows flat rule rows separated by lines. The AGENTS.md label now sits inside its form card.
- V2 workspace tabs are named Guidance and Identity. Guidance has AGENTS.md and Rules views beside its title; each view saves its own edits.
- V2 Surfaces Graph lays out all top-level webs in fixed-size regions, with the column count based on available content width. Its dot grid and vertical scrollbar fill the main content area while padded webs clear the fixed header and footer; graph pagination is removed.
- V2 Findings adds an Add Finding button after Ledger and Plot. Its form creates a Candidate finding with a title, summary, and hypothesis, then refreshes the view.
- V2 collapsed sidenav dividers have 8 px of space above and 12 px below the line and hide while a hover flyout is open.
- V2 workspace headers offer a New Research tab before a session exists; it opens a draft for the visible workspace and preserves that draft when switching back.
- V2 Surfaces protocol 2.30 removes local mapping records, element promotion, mapping-based threat references, and their model tools and prompts. Threat scenarios attach directly to surfaces.
- V2 Surfaces shows top-level icons, names, and muted IDs in centered wrapping labels above circle-and-line webs. Out-of-scope icons, names, and dots are red; other dots remain muted. Selecting a label opens surface details, and selecting a child focuses its direct descendants with back navigation. The host enforces one parent per child and rejects containment cycles.
- V2 workspace titles align vertically with header controls, have no card fill, and sit closer to per-view toggles.
- V2 Surfaces footer buttons use the main content background with a muted 1 px border.
- V2 Surfaces removes the persistent graph and inventory status sentence, leaving contextual navigation actions when available.
- V2 Surfaces places an Add Surface button with a plus icon and text beside Graph and Inventory in the header. Sorting, scope and review filters, a separate Show excluded option, and search stay in the footer Filter menu beside the matching/total surface count. Excluded surfaces are hidden by default in Graph and Inventory.
- V2 Surfaces places Graph and Inventory in a compactable toggle group beside the view title, with workspace view tabs aligned to the right.
- V2 Findings places the Ledger and Plot selector beside the view title, adds icons with compact centered buttons for narrow windows, and removes the redundant heading and active count.
- V2 workspace pages title themselves with only the active view name; the workspace name remains in the header tab. Guidance uses the same title-to-toggle spacing as Surfaces and Findings.
- V2 Inventory now includes surface editing and deletion, replacing the separate Manage Surfaces screen. Add surface offers an explicit scope selector, and Map is labeled Connections.
- V2 Surfaces adds a paged, sortable inventory for large scopes, surface webs, direct-neighborhood navigation, compound search, and filters that isolate matching records. Directional connection counts, definition/link evidence counts, exclusion boundaries, and drawn-link totals replace update activity bars.
- V2 icon rail places Tracking directly below Automations, without a divider between them.
- V2 Automations sidebar switches between Future, Past, and Active lists through a selector above the runs.
- V2 sidebar toggle and history buttons in the left header use more rounded corners.
- V2 Windows agents can set `machine` on `powershell` to run a command in a Can Run-approved, running Hyper-V guest through operator-configured OpenSSH. The app-server rechecks VM discovery and workspace scope for each call; guest SSH settings and keys stay on the host.
- V2 Windows sessions now offer `powershell` in place of `bash` and run commands through Windows PowerShell. Workspace import, Findings verification, Auto-Review, session activity, and stock prompts follow the host shell; Unix hosts continue to offer Bash.
- V2 Fleet removes the Can Clone VM allowance from its cards and protocol. Protocol v2.28 requires updated app-servers for new desktops; Fleet migration 2 drops the saved clone setting while preserving Can Run and workspace scope.
- V2 Goal Mode, Tracking, and Fleet are standard harness components and no longer appear in Features. Goal Mode remains selected per research prompt; its agent tool and guidance appear only during active goal turns. Existing saved feature toggles and workspace scopes for these components are ignored.
- V2 Fleet Research Tools adds subfinder, Nmap, httpx, Katana, ffuf, Nuclei, and OWASP ZAP for web vulnerability research. The new tools default to off for Local and VM approvals. Update connected desktops before enabling them on remote app-servers.
- Fleet offers otool on macOS and jtool2 and dig on macOS and Linux. Each app-server filters its catalog and approved-tool list by host OS.
- V2 Edit Graph Node uses the composer's two-tier Provider and Model picker for selecting each node's models.
- V2 session composers start at one line and grow with the draft. The send button is centered at the right edge, and the bordered ribbon places the model selector beside the workspace selector when Graphs is disabled.
- V2 top icon rail buttons open their per-view sidenav on hover while it is collapsed. The flyout overlays the current page and its items navigate directly.
- V2 per-view sidenavs share the main content background and have a muted 1 px outline. Collapsing the sidenav shows a vertical divider between the icon rail and main content.
- V2 desktop reduces most text by 1–2 px in the Standard preset and shrinks the provider usage and Fleet circles in the icon rail from 38 px to 34 px.
- V2 Findings ledger lanes are separated by lines, with independent list scrolling and diamond stage markers. Plot points and legend markers also use diamonds. Finding records now appear as flat rows separated by horizontal lines in the ledger and expanded lists.
- V2 Surfaces now opens a persistent Canvas tab for each selected surface instead of showing details over the network. Tabs can be selected and closed independently. Surface details use consistent padding and grouped sections without repeating the tab title.
- V2 Fleet app-server cards now show CPU, memory, and disk capacity; details also show available memory and disk space.
- V2 Canvas subagent tabs use larger text and icons matching research header tabs. Session header tabs show muted role activity as Inactive or an active subagent count in place of status dots.
- V2 per-view sidenavs show the shared scrollbar at the right edge when their navigation lists overflow. Home keeps its Workspaces/Tasks selector above the scrolling list, marks its lower edge with a full-width divider when the list overflows, and mutes the selector; Automations keeps its primary action above its list.
- V2 Home shows the shared content scrollbar when its main page overflows the window.
- V2 workspace header tabs use the standard width for short names and expand only when their labels need more room.
- Hovered v2 research header tabs now hide the vertical separators on both sides.
- V2 Home now lists the most recently active sessions under Continue research and shows workspace cards with directory, session count, and last activity. The count cards and Research Desk badge are removed.
- V2 sidenav collapses when the window narrows below 1000px and returns when it widens, unless toggled in between. Workspace form controls wrap below their labels when both cannot share a line.
- V2 overflowing text now fades at its trailing edge everywhere instead of ending with an ellipsis; multi-line card descriptions fade at the bottom only when cut. Truncated session, workspace, and card text shows in full on hover.
- V2 workspace pages switch views with labeled Surfaces, Findings, Rules, and Settings tabs, falling back to icons on narrow pages. Surfaces uses a network icon, and the header workspace tab widens so names fit.
- V2 Findings cards lead with an impact chip colored from the recorded screening score, show reachability, surface and evidence counts, and flag records past Candidate that cite no evidence. Finding summaries gain `evidence_count` (distinct supporting references, counter-evidence excluded); payloads without it read as 0.
- V2 Surfaces relationship labels sit on their own edge and avoid other edges where possible. Out-of-scope edges use an even dash pattern with a solid run into the arrowhead.
- V2 Dark and Midnight toggles dim their off state so enabled controls stand out.
- V2 Fleet removed the browser view and repeated page breadcrumbs and descriptions.
- V2 provider usage circles in the icon rail now open the matching provider settings tab.
- V2 per-view sidenav navigation and list rows are 32 px high.
- V2 Home, Settings, Tracking, Extensions, and Automations content no longer repeats the view hierarchy in a breadcrumb and introductory description below the header and sidenav.
- V2 desktop chrome aligns the per-view sidenav with the content's top edge and includes rounded corners, a bottom gap, and an inverse curve at the upper-right header junction. The main content's left corners become square when the sidenav collapses. Per-view sidenav titles sit above the sidebar content, header title tabs have a 5px inset, and history arrows sit at the sidenav's upper right and hide when collapsed.
- V2 Fleet now opens from a status circle below the provider usage rings in the icon rail, with a divider when provider rings are present; its center icon is slightly larger without changing the circle size. The decorative squircle before the Beale title is removed. Fleet and healthy provider usage rings are green, while Fleet is red when offline and orange for connecting or incompatible configuration and protocol states.
- V2 research header tabs now expand to a wider default width and shrink together when agent tabs fill the window. Neighboring tabs share one straight vertical separator, with no line before the first tab; hover highlights use the selected tab's rounded shape.
- V2 Graphs `graph_subagents_spawn` starts children without blocking the parent agent's next step. Each top-level agent can list its own children with activity ages, inspect live or saved transcripts and tool calls, message them, or stop them; children can inspect or message siblings. The host saves child results with the parent turn.
- V2 session transcripts combine adjacent base, Webfetch, Surfaces, Findings, Graphs, Agent Feedback, and Goal Mode calls between commentary or reasoning entries, with counts by tool type and expandable call details. Graph labels include target roles and spawn counts; delivered subagent messages appear as transcript activity. Standalone calls retain available paths, commands, queries, URLs, record titles, or goal states.
- V2 Auto-Review now labels unavailable decisions by safe failure category, retries one transient provider failure or malformed reply with a 45-second attempt limit, and preserves a valid Auto-Review denial if Guardian cannot complete. Unreviewed tools remain blocked, and a review outage stops the affected turn, including plugin calls, without retry loops.
- V2 Auto-Review now receives the full bounded locator for repository surfaces, so a long authorized repo tier does not hide later entries from its scope check. Reviewer rules remain unchanged.
- V2 Graphs now offers separate Concurrent and Sequential Research Pipelines. Sequential runs rotate one top-level agent at a time through the five stages and back to Audit Targets, using a configurable stage duration (60 minutes by default), a soft deadline reminder, a hard cutoff ten minutes later, and early advancement when downstream finding queues empty. Interrupted handoffs return to the queue. Protocol 2.23 adds the saved stage duration to requests and session details.
- V2 Research Pipeline starts with an Audit Targets peer that maps and ranks diverse authorized codebase scopes using reachability, sinks, code smells, historical precedent, and related weakness indicators. Discovery researches ranked targets before handing candidate findings to validation; earlier sessions without the new role still resume in Discovery.
- V2 session transcripts now mute reasoning summaries and tool rows while keeping commentary prominent. Multiple reasoning parts in one provider response appear as separate entries during streaming and after reload.
- V2 session sidebars and Insights now scope usage to the selected top-level agent and its subagents. A Subagents popover shows per-agent active counts and opens saved or live child transcripts in Canvas using the shared session components. Protocol 2.22 adds role metrics, child summaries, lifecycle events, and an authenticated child-detail route; rebuild and restart the host and desktop together.

- Goal Mode keeps working without an implicit turn or duration limit, including when a completed model turn omits `goal_status`. The desktop Stop control pauses a running goal and saves completed activity. Canceling an automation series also stops its active run. Configured limits still apply.
- V2 sessions retain intermediate model commentary and supplied reasoning summaries after a turn completes; the Working disclosure reveals them with tool activity.
- V2 peer graph agents retain separate provider context across turns. Graph prompts list configured subagent model indices and stage handoffs, and feedback records the active top-level role. Agents, subagents, delegations, and handoffs now continue without implicit per-turn work quotas.
- New v2 peer graph sessions run top-level agents with separate role histories and models. Durable handoffs start recipients concurrently while idle roles wait for an addressed prompt or handoff; the desktop shows role status and handoff activity in each agent tab.
- V2 graph sessions now give each top-level role a separate header tab and role-scoped activity. The active tab follows handoffs until manually selected, and new prompts address the selected role. Live tool rows open arguments and a bounded result preview; full saved output remains paged. Research Pipeline sessions resume with the configured model for the active role.
- Graph delegation no longer requests a redundant review before subagent execution; each subagent tool remains reviewed. Bash supports a 120-second default with a configurable limit up to 600 seconds.

- V2 Graphs now offers two-peer Discovery and Validation and four-peer Research Pipeline flows. Top-level agents can hand off a bounded task to connected peers in the same session and each can delegate to Scout, Reviewer, and Prover subagents. The graph picker, node editor, previews, and session header support both flows; existing graph configuration storage remains compatible.

- V2 research headers now keep the originating workspace view beside a navigable session tab. Drafts show New Research; started and saved sessions show a robot icon and Main Agent. Switching tabs preserves draft and execution state.

- Findings now offers Ledger and Plot views with automatic refresh. The four-quadrant plot places 0–100 reachability ratings horizontally and impact vertically, groups identical points, and keeps unrated and rejected records accessible outside the plot. Clickable legend switches show or hide each active stage, with all stages visible by default; plot counts and groups follow the selection.

- Redesigned the v2 Surfaces map with property cards, scope and approval badges, evidence and connection counts, update activity, directed labeled links, and dashed out-of-scope connections. Compact overview filters and vertically padded search preserve topology; top and bottom controls float over the dot grid. Automatic fit, compact cards, zoom controls, and a contextual inspector support dense maps and smaller windows across all themes.

- The v2 session Insights icon now opens a modal using the shared token dashboard cards, cumulative activity bars, token mix, and model breakdown. Values cover the selected session across all recorded turns. All agents, Main, and Subagents filters scope every chart and model list; hover usage popouts remain available.

- Expanded v2 Tracking with a Token Tracking sidenav, responsive token and cache summaries, selectable daily bars, an input/output ring, agent filters, and ranked model usage. Missing telemetry stays distinct from zero; subscription headroom remains available in a disclosure.

- Refined the v2 desktop across Light, Dark, Cream, and Midnight with shared typography, spacing, controls, theme-aware status colors, and a Beale research desk. Dark uses neutral black and charcoal surfaces with silver accents. Workspace cards, research views, Findings, Fleet, extensions, settings, and dialogs share the updated visual system. Existing appearance overrides remain compatible.
- Improved v2 small-window layouts: Findings adapts to four, two, or one column; Canvas uses the available content area when a split would be too narrow; session telemetry stacks above the transcript; tall dialogs retain visible actions.
- Unified v2 view tabs as inset segmented controls with contextual icons, raised selection, consistent hover states, and stable label sizing across settings, providers, extensions, Fleet, Archive, workspace setup, and Tracking. Provider tabs reflow using measured label widths and the selected text size.
- Simplified v2 settings labels and the home wordmark, balanced sidebar action spacing, and padded empty Archive lists. View sidenavs share 36px navigation rows and consistent heading typography, including the home Beale label. Default and Theme controls share their respective tab rows when measured widths fit, and move below on smaller windows.
- Combined v2 breadcrumb and view headings into compact single-row headers, with muted parent context and the current view as the final title. New Research keeps workspace switching in the final crumb.
- Findings tools use distinct `findings_*` names. Update advertises typed patch fields; query pages through results, and read omits revision snapshots unless requested. App-server schema 43 moves finding revisions into a separate table without losing history or limiting later edits. Protocol 2.11 updates the read contract.
- Findings now supports an optional attack path with assumptions, evidence, limitations, preconditions, likelihood, impact, steps, and nested reachability details. Protocol 2.10 exposes it; existing records remain readable without a storage migration.
- Findings now supports optional top-level remediation text through create, update, search, and read. Protocol 2.9 exposes it; older saved findings remain readable without a storage migration.
- Findings now supports an optional `FindingRootCause` with a summary and typed evidence references. Create and update tools accept it, and protocol 2.8 exposes it without a storage migration.
- Findings validation now records its method, description, result, limitations, and typed counter-evidence. New validation completions require the method, description, and result; protocol 2.7 exposes these fields while older saved findings remain readable.
- Findings now stores a summary, multiple surface IDs, and five states under `FindingState`, each with optional typed evidence references. Changing surface IDs requires screening again. App-server schema 42 migrates existing findings, and protocol 2.6 updates the client contract.

#### Added

- V2 workspace Identity supports optional logo upload, replacement, and removal. Saved logos replace workspace folder icons throughout the desktop; workspaces without logos keep the folder icon.

- V2 Fleet has a Research Tools sidenav view listing ripgrep, Opengrep, Git, radare2, Ghidra, LLVM tools, JADX, ipsw, Python 3, Java JDK, and Node.js in divided rows with column headers. Each connected app-server has separate Local and VM approval checkboxes. Allowed tools appear in the app-server details and in applicable research prompts.
- Added a Findings workspace view with Candidate, Validated, Screened, and Reported lanes, a compact rejected list, paged loading, and read-only finding details.
- Added optional v2 Agent Feedback with one on-demand model tool for observed harness and agent runtime flaws, quirks, or limitations. Accepted reports append to a private, human-readable `agent-feedback.jsonl` in the app-server data directory; no viewer or protocol route is required.
- Added a separate optional Findings feature with Candidate, Validated, Screened, Reported, and Rejected state objects. Six on-demand tools create, read, update, complete, query, and reject findings with revision checks. Triage-facing PoC details can be drafted only after screening; validation does not require a PoC. App-server schema 41 stores findings, and protocol 2.5 adds authenticated finding reads.
- Plugin details now separate skill file counts from MCP inventories. Protocol 2.4 reports scripts, references, assets, prompts, and resources; installed MCP servers discover prompts and resources at launch.
- Added per-surface threat models with local map anchors, scenario dispositions, typed evidence, related claim IDs, and mapping review revisions. Surfaces gains two on-demand tools; protocol 2.3 adds an authenticated threat-model route. New map references must resolve; existing scenarios retain and flag stale references after mapping edits.
- V2 sessions now reassert workspace `AGENTS.md` guidance on every turn. Eight tools are available initially: the four host file and shell tools, `webfetch` for JavaScript-free web search and text retrieval, result paging, `get_scope` for rules and top-level surfaces, and `load_plugin_or_feature` for scoped extension guidance. Feature tools and installed plugin skills and MCP tools load on demand; plugin calls pass through session Auto-Review.
- Listed feature tools in the v2 Feature Details dialog and discovered MCP tools in plugin details. Plugin details refresh installed MCP servers on demand; protocol v1.58 carries tool names.
- Added left-opening interactive usage chart menus that open on row hover to the v2 session sidenav. Token and cache charts show five-minute active-work snapshots with selectable values; the Session heading has a chart shortcut.
- Added a content-sized inset V2 session sidenav card with a header toggle, slide animation, automatic reveal after the first successful campaign creation or subagent delegation, a duration counter, and icon rows for session tokens and cache usage with muted right-aligned stats. The cache rate uses reported cached input over input from calls with cache telemetry and displays one decimal place. App-server schema 33 and protocol v1.56 expose saved main and subagent usage. Opening Canvas closes the sidenav; Canvas also slides into view.
- Added an empty app-global Canvas in the V2 desktop. A rounded rectangle and plus button beside the window controls toggles the right pane, with outline and filled states; it stays open while changing views and shares the window width with the main content.
- Added the optional Surfaces feature, disabled by default, with four model tools for adding, editing, getting, and querying workspace surfaces. The app-server records timestamped revisions with before and after values and retains deleted surface lineage in schema 5; protocol v1.52 exposes this history.
- Expanded v2 surface definitions with validated specific types, typed locators, names, parent links, descriptions, scope basis, provenance, and typed connections. Custom Instructions imports carry this context through workspace creation; selected nodes and session context display it with its source.
- Added a v2 workspace surface network with type icons, hover labels, and labeled connections between any surfaces. Protocol v1.50 introduced surface identities and relationships in workspace manifests; older manifests load with defaults.
- Added an Import-first v2 workspace creation flow. None keeps manual setup; Custom Instructions uses the configured default large model and host read/bash tools to prepare a reviewed scope and rules draft, with transient progress. Research Kit selection shows an unavailable placeholder. Protocol v1.49 adds a streamed import route.
- Added the optional v2 Tracking dashboard with seven-day subscription remaining history and daily model usage charts for duration or reported tokens. Main and subagent model calls are recorded in app-server SQLite schema 27; protocol v1.48 adds an authenticated history read route. Existing usage is not backfilled.
- Added a Graphs feature card, disabled by default, and a centered New Research graph dropdown beneath a workspace heading. The dotted-underlined workspace name opens an in-place selector. Simple Orchestra uses clickable Rune nodes for Main Agent, Scout, Reviewer, and Prover. Node forms allow one main model and multiple subagent models; Main has a fixed concurrency maximum of 1 while subagent limits are optional. No Graph shows a single editable Main Agent node with the same fixed maximum and no delegation. Orchestra settings are saved when the session begins.
- Added an Automations sidebar with Active, Future, and Past run sections. Repeated first turns save a job titled from the session; Future details can skip one occurrence or cancel its series. The desktop updates run status while the view is open and opens completed runs in their sessions.
- Fleet VM cards now save an enabled toggle, workspace scope, and a Can Run allowance that defaults off.
- Fleet now lists Hyper-V virtual machines detected by each reachable Windows app-server, with host, state, source, and generation in VM cards.
- Fleet browser cards show their Source in the stat rows and a star for the host's preferred browser. Each app-server initially prefers its OS default browser when available and saves explicit choices in SQLite schema 20; protocol v1.40 carries the preference.
- Fleet browser cards now offer enabled toggles and per-browser workspace selection; detected and manually added browsers default to enabled for all workspaces.
- Fleet now detects installed Chrome, Safari, Edge, Firefox, Opera, Brave, and DuckDuckGo at conventional host paths and lets users add or remove manual browser executables per app server. Manual entries persist in app-server SQLite schema 18; protocol v1.38 adds authenticated browser inventory and mutation routes.
- Added a Fleet add menu with manual entry and Tailscale Import. The import dialog lists local tailnet devices and requires an authenticator code before connecting to a selected app server.
- Listed the local v2 app server first in Fleet and added an authenticator provisioning QR. Remote desktops can pair with a current six-digit code over Tailscale; the host stores the secret in schema 17 and limits failed attempts with exponential backoff. Contract v1.37 requires rebuilt clients and hosts.
- Added v2 Fleet connection management for multiple Tailscale app servers. The desktop verifies same-tailnet peers and versioned descriptors, saves private local connection entries, and shows OS, contract, and condition cards with enable controls and editable display names. Browsers and Virtual Machines gain tabs.
- Added App Servers, Browsers, and Virtual Machines navigation to the v2 Fleet sidenav, with App Servers selected first.
- Listed Fleet in v2 Features, disabled by default; enabling it shows the Fleet rail destination, and disabling it hides the destination and closes its view.
- Added a v2 Fleet shell with its own sidenav and main title; conditional rail icons now sit below the standard icons after a divider that appears only when the group has visible items.
- Added per-card workspace selection for installed v2 Plugins and enabled Features, defaulting to All Workspaces and allowing any subset or no workspaces.
- Added All Features, Available, and Enabled tabs to the v2 Features view; the latter two filter by enablement.
- Added MCP server and live tool counts to v2 Plugin cards, including locally supplied Agent Plugins packages.
- Added Feature card details dialogs that fetch a feature's prompt extension on demand; Goal Mode displays its reusable prompt guidance.
- Listed Goal Mode in the v2 Features view with an Enable/Disable card; it starts disabled and its composer control appears only while enabled.
- Added opt-in v2 Goal Mode for New Research with a dedicated feature crate, host-owned continuation turns, an explicit model status tool, and live intermediate transcript updates.
- Added a plugin manifest dialog to v2 plugin cards, showing the validated host manifest on demand.
- Added v2 Anthropic and Z.ai subscription sign-in through the official Claude and ZCode applications, with separate subscription model choices.
- Added v2 Providers tabs for Anthropic, Z.ai, OpenRouter, and multiple custom OpenAI-compatible APIs, with host-saved keys, model selection, and default-provider support.
- Added an Uninstall action to installed v2 plugin cards, returning bundled packages to Available.
- Connected v2 bundled plugin Install actions to the app-server and persisted the Installed tab across restarts.
- Bundled four v1 managed Agent Plugins packages in v2 Extensions and listed them as Available, uninstalled plugins.
- Added a v2 Extensions area with Features, Plugins, and Research Kits navigation; Features opens by default, while Plugins has All Plugins, Available, and Installed tabs and an external-source dialog scaffold.
- Added input history to v2 workspace session and Quick Chat composers, with unsent-draft restoration and history reset after manual edits or chat changes.
- Added plus buttons beside v2 Safety rule-set titles and a shared creation dialog for new Auto-Review and Guardian rules.
- Added v2 Permissions settings with Auto-Review and Guardian tabs and editable, disableable rules.
- Added v2 Archive settings with Sessions and Quick Chats tabs, compact stats, and Restore actions; restored Quick Chats reopen in the dock.
- Added a hover archive action and confirmation dialog for v2 workspace sessions in the Home sidebar.
- Added a bottom-right v2 Quick Chat dock with a sliding entry, compact single-line composer, title ribbon, and scrollable transcript that expands above the composer after sending.
- Restored v2 subscription usage circles in the desktop icon rail, with remaining quota rings and reset tooltips for available OpenAI Codex and xAI windows.
- Render v2 assistant messages and reasoning summaries as themed Markdown in session transcripts, including content as it streams.
- Streamed v2 session tool activity, available reasoning summaries, and assistant text to the desktop as a turn runs; completed work collapses beneath a timed disclosure while the final answer stays visible.
- Displayed provider supplied reasoning summaries in v2 session transcripts beside tool activity.
- Added expandable v2 session tool rows that fetch arguments and paged output only when opened.
- Added navigation icon tooltips and a hover-revealed New Research action on each v2 Home workspace row.
- Started the v2 Rune desktop client with Beale's dark icon rail and a Settings Providers view for OpenAI and xAI.
- Added the v2 desktop custom header with navigation toggle, contextual title, and Windows window controls.
- Added back and forward buttons to the v2 desktop header for settings sections and provider and appearance views, with muted disabled states.
- Applied the v1 Beale app icon to the v2 desktop executable and window on Windows and the Dock on macOS.
- Saved and restored the v2 Windows desktop window's normal position, size, and maximized state across launches, with an off-screen placement fallback.
- Added edge and corner resizing to the v2 Windows desktop frame and requested rounded corners on Windows 11.
- Added a dark grey 1px border around the v2 desktop window on Windows, following rounded corners through DWM on Windows 11.
- Framed the v2 desktop content surface with the v1 right and bottom inset and removed the header divider.
- Added the v2 Settings sidenav with the v1 section list and a collapse control; Providers remains the available settings view.
- Reworked the v2 Providers view into top provider tabs with the selected provider's authentication and model configuration sections below.
- Connected the v2 desktop to the app-server's versioned local health endpoint with live status and a one-shot connection check.
- Added same-device OpenAI and xAI subscription sign-in, API key configuration, credential status, and forget controls to the v2 Providers view.
- Added account-specific model lists and lead/small defaults for OpenAI and xAI subscription and API key access in the v2 Providers view.
- Added a lead provider control to the v2 Providers view, with the first configured provider selected automatically.
- Added reusable in-window menus for v2 lead provider and model selection, with keyboard navigation and outside-click dismissal.
- Added v2 Appearance settings with Colors and Typography tabs, four themes, per-theme Heat Palette colors, an interface font choice, and text sizing, saved locally by the desktop.
- Added an OpenAI-only Daybreak Mode form to the v2 Providers view, with Blue selected by default and Red available as a host-saved choice.
- Added the v2 Home view with a data-driven v1-style sidebar for research actions and workspaces; its main content remains blank while session flows are built.
- Added a v2 New Workspace flow with General, Surfaces, and Rules views and no Research Subject field.
- Connected v2 desktop workspace creation and Home workspace listing to the authenticated app-server v1.6 protocol, with server validation errors shown beside the draft.
- Added clickable saved workspaces with Campaign, Surfaces, Rules, and Foundation tabs, host-backed forms, and the v1 wide content container.
- Enabled section-specific editing of saved workspace names, guidance, surfaces, and rules with revision conflict feedback.
- Reordered saved workspace tabs to Campaign, Foundation, Surfaces, and Rules; Surface rows now use edit and trash icon controls.
- Added a confirmation dialog before removing a Surface from a saved workspace's pending edits.
- Moved saved Workspace Rules entry into an Add a Rule dialog opened from the form title.
- Added a New Research draft view with a bottom composer and draft-scoped lead model selector.
- Connected New Research to host-owned sessions: send text turns through a selected signed-in provider, display the response, and reopen saved sessions beneath their workspaces.
- Made the New Research composer compact and gave its model selector separate Provider and Model option menus.
- Increased the New Research composer by one text row and added draft-level Effort selection with its value beside the model selector chevron.
- Added a ribbon above the New Research composer with a workspace selector and draft-only repeat preset menu.
- Added a native folder picker beside the v2 New Workspace directory field, preserving manual path entry.
- Added a centered Add a Surface dialog opened from plus buttons beside the in-scope and out-of-scope surface list headings.
- Added a confirmation dialog before cancelling a v2 New Workspace draft, with a safe Keep Editing choice and an explicit discard action.
- Added per-surface mapping files with local elements, flows, gaps, evidence, and revision checks. Surfaces tools can edit mappings and promote an element into a linked surface; workspace manifests migrate to schema 7 and protocol 2.2 adds the mapping route.

#### Changed

- Surface graph nodes now use compact rounded cards with type icons, in-card names and metadata, and revision-colored borders. Related-node spacing accounts for the wider cards.
- Consolidated the optional Surfaces and Knowledge model tools into explicit read/save and claim-creation operations. All built-in features expose 28 tools when loaded; default sessions still start with eight base tools. Existing storage and evidence gates are unchanged.
- Beale v2 surfaces now use `id`, a required definition, relationships, and lineage. Definitions and relationships carry typed evidence references; the former parent hierarchy and progress fields are removed. Workspace manifests migrate to schema 6, and the incompatible client contract advances to protocol 2.1.
- Workspace surfaces now record Candidate, Approved, or Unknown scope review state alongside in-scope/out-of-scope classification. Existing manifests default to Unknown; operator edits and reviewed agent writes become Approved.
- Auto-Review now checks feature tools, including surface, knowledge, goal, and graph delegation calls. Guardian can reconsider denials; disabled review leaves agent surface writes Candidate.
- Updated the v2 desktop to Rune commit `0ec97aa4b764b35196ba8f4d133c9722f4b37a6c`, raised the v2 Rust toolchain to 1.99.1 to build Rune directly, and adapted session prompt history to Rune's `TextEdit::preedit()` accessor.
- Feature cards now show whether a feature has a navigation sidebar view, beneath Prompt Extension.
- Graph descriptions now appear as tooltips on New Research selector options instead of below the selector.
- New Research uses the workspace Surfaces dot grid as its background when Graphs is enabled for the selected workspace, then hides the grid once a session starts so messages use a plain background.
- New Research graph nodes now size to their role and model labels. Additional model counts appear beside the primary model, and all agent roles show a robot icon.
- V2 header titles now sit in wide squircle tabs with their existing icons and labels, without a preceding vertical separator, leaving room for future multiple-view headers.
- Workspace tabs now distinguish Surfaces with a connected-node icon and Knowledge Base with a book icon.
- Clicking empty space around a selected V2 surface closes its detail panel; clicking another surface switches the panel, while clicks inside it keep its controls available.
- The V2 surface network shows each surface name beneath its circle and gives labels more space in the graph layout.
- Replaced the three surface progress gates with a single outline colored from grey to red by update count, scaled to the most edited surface. Surfaces are optional at workspace creation and hidden from default model context; Rules remain available for general scope.
- Assigned workspace-local `S1`, `S2`, … surface IDs through the app-server. Existing v3 manifests map old IDs and connections to short IDs on read and persist schema 5 on the next write; deleted numbers are not reused. Protocol v1.51 added optional surface definitions so older clients preserve fields they do not know.
- Laid out the v2 workspace surface network by recorded connections, with related surfaces clustered and unconnected surfaces spread across rows.
- Made the v2 workspace surface graph fill the main content area with a fine dot grid, compact icon nodes, and drag panning beneath the floating workspace title. Surfaces, Settings, and Rules remain in the title row, and Manage Surfaces stays fixed at the bottom right.
- Moved v2 session composer history navigation to the Up and Down keys and removed its history buttons.
- Renamed v2 workspace Foundation tabs to General and Workspace Details to Basic Information. Name and new-workspace directory values now use edit dialogs and a folder picker; empty required values show a warning, and displayed paths under the user home use `~/`.
- Gave Automations Active runs a pulse icon and Schedule a Job a calendar-plus icon.
- Renamed the Automations sidenav's Jobs heading and empty list labels to Runs, and added a search icon beside the heading.
- Home workspace rows now show an indented, muted No Sessions label when empty; Automations empty rows align with their section items.
- Removed the separate fills behind the v2 settings scrollbar arrows and use the standard cursor across the scrollbar.
- Replaced the Graph node editor's inline model list with an in-place dropdown that keeps subagent model selection open for multiple choices.
- Home workspace session lists and Automations Active, Future, and Past lists show five rows by default, with Show more and Show less controls for longer lists.
- The v2 icon rail uses filled glyphs for active destinations and outline glyphs for inactive destinations.
- Replaced the four bundled v2 Plugin placeholders with Apple, Windows, and Meta vendor marks and compact purpose badges.
- Replaced the v2 Fleet App Server and Virtual Machine OS placeholders with MIT-licensed Apple, Windows, and Tux vector marks.
- Replaced generic globe marks on v2 Fleet browser cards with the browsers' color logos; manually named browsers without a matching mark retain the globe.
- Alphabetized the built-in v2 Providers settings tabs, kept Custom last, and made Anthropic the view opened on navigation.
- Replaced the New Research model selector with a provider setup warning when no provider is configured; custom providers without API keys no longer appear in model choices.
- Showed a green dot on the New Research ribbon's Goal Mode and Repeat buttons when their draft options are selected.
- Made v2 Goal Mode's composer menu toggle a visible checkbox and limited its optional turn and duration fields to positive integers.
- Shortened the v2 settings area label to Settings in the icon rail, header, and sidenav.
- Framed v2 Plugin and Feature card stats with top and bottom dividers, aligned them at the card bottom, and placed compact squircle identity marks beside their names.
- Displayed model-facing tool counts beneath Prompt Extension on v2 Feature cards; Goal Mode lists its `goal_status` tool.
- Showed each v2 feature's prompt-extension capability on its card and replaced Plugin and Feature card actions with toggles.
- Made v2 Goal Mode unlimited by default, with optional max-turn and active-duration controls in its composer menu.
- Muted the v2 Home collection selector and added row-wide session and workspace hover cards with their relevant details.
- Laid out v2 plugin cards in a responsive grid of up to four columns and removed the line beneath MCP Servers.
- Simplified v2 plugin cards to Skills and MCP Servers counts without dividers between stats.
- Replaced the v2 Plugins flat list with content-sized cards in the wide content area, showing clamped descriptions and separate skill, tool, resource, and prompt counts.
- Renamed the v2 Settings Permissions view to Safety and gave its sidenav entry a shield-check icon.
- Moved each v2 Permissions tab description beneath its rule form title and above the rules.
- Permissions now opens by default in v2 Settings. Auto-Review and Guardian forms name their rule sets, and editing a rule opens a form dialog for its name and description.
- Replaced v2 Permissions rule text actions with edit icons and a reusable toggle control.
- Removed the v2 Archive and Providers Refresh buttons; Archive updates on entry, local chat changes, reconnection, and while open.
- Updated the v2 desktop's Rune and Rune Kit revision to upstream `3730e00c`, with no desktop API changes required.
- Faded overflowing v2 Home sidebar titles and started each reopened Quick Chat as a fresh chat while retaining completed chats in the host archive.
- Displayed v2 session work durations as nonzero hours, minutes, and seconds instead of a clock timestamp.
- Aligned the v2 Quick Chat transcript with its inset ribbon and gave it a separate theme surface color from the composer.
- Replaced the initial v2 Quick Chat title with a workspace selector; the selected workspace supplies guidance and scope, and the title appears when the first message starts.
- Inset the v2 Quick Chat title ribbon, darkened it relative to the composer in the dark theme, and added a soft dock shadow.
- Slide the v2 New Research composer ribbon down and remove it when a session starts; reopened sessions show only the composer.
- Simplified the v2 Home sidenav collection row: lighter, smaller selector text, borderless controls, and New Workspace beside Search on the right.
- Colored each v2 subscription usage ring orange below 40% remaining and red below 20% remaining.
- Restyled v2 transcript tool calls as compact icon and label rows with a trailing disclosure chevron.
- New Research now shows an orange workspace warning and disables its composer when no workspaces are available.
- Kept the default arrow cursor over v2 desktop buttons and selection rows; drag surfaces retain their interaction cursors.
- Aligned v2 session user messages to the right in rounded panels and removed speaker labels from the transcript.
- Fixed the v2 Add Surface dialog's scope from its invoking list and replaced its scope selector with an in-scope or out-of-scope title.
- Renamed v2 workspace draft Resources to Surfaces, with separate in-scope and out-of-scope lists, creator tags, and a default reason for exclusions entered at creation.
- Removed the unused File, View, and Window menus from the v2 desktop header.
- Matched the v2 desktop dark shell gradient and settings surface colors to Beale v1.
- Matched the v2 desktop font families to the v1 system UI and monospace stacks.
- Aligned the v2 header title separator with the sidenav edge and added right-edge sidenav resizing with v1 width limits.
- Replaced the v2 desktop icon approximations with v1 Lucide shapes and pixel-aligned sizes for clearer rendering.
- Tightened the v2 Settings sidenav spacing and title size, and removed Profile and Prompt sections.
- Reduced the v2 Settings sidenav title to 18px and removed Features from the settings list.
- Defined the v2 settings sidenav and form headings and rows from typed metadata, with one shared form-card renderer.
- Standardized v2 form action buttons with continuous corners and reduced button and form row height.
- Styled v2 lead and model selectors with separator-colored outlines, transparent idle fill, filled open state, flipping chevrons, and selected model labels.
- Kept model selectors mounted during a default-model save so unrelated controls do not animate.
- Removed descriptions beneath the Authentication and Default Models form headings.
- Increased spacing below form headings and slightly enlarged row descriptions, form buttons, and the Lead label.
- Replaced popup menu outlines with shadows and continuous-corner panels.
- Enlarged settings view titles and placed the Providers title above its tabs with the same content inset as other settings views.
- Enlarged typography across provider forms, controls, and their selection menus.
- Replaced the active-item dot in provider and model menus with a checkmark.
- Compact, text-only provider tabs now use shorter borderless squircle buttons with a clearer selected state; authentication status text matches row descriptions in size.
- Replaced provider title initials with vector OpenAI and Grok marks.
- Framed each provider view header with a rounded 1px border.
- Removed an empty lead-error layout slot and left a slightly larger gap below the provider tabs.
- Replaced the provider Model access line with a Source Priority selector when both credentials are configured.
- Colored provider setup warnings orange and provider operation errors red while keeping sign-in progress and success messages neutral.
- Applied the selected appearance theme across the v2 desktop shell, provider forms, menus, and Windows window border.
- Moved Color Theme selection beside the Appearance tabs, added a selected-theme header, and tied the Heat Palette directly to that theme.
- Replaced the Heat Palette's Reset button with a revert icon beside each color that differs from its theme default.
- Added a Theme Palette form for viewing and editing each selected theme's interface colors, with local persistence and per-color revert controls.
- Added anchored color selector menus to Heat Palette and Theme Palette previews, with hue, saturation, and brightness controls.
- Consolidated Appearance Typography controls into a Font Options form with font and five-size dropdowns above a Sample preview; saved Compact size remains compatible as Small at 90%.
- Sized Typography dropdown controls to their selected values.
- Renamed the Providers lead selector label to Default Provider.
- Added an edge-aligned settings scrollbar with up and down controls, and smoothed notched mouse-wheel scrolling while preserving precise trackpad input.
- Matched the v2 settings scrollbar track to the main content surface and its thumb and arrow controls to the settings sidenav color.
- Matched the New Research model selector's main-menu row height to its options and removed the main-menu heading.
- Reduced the New Research composer placeholder and input text size.
- Matched the New Research composer's bottom gap to the main content surface's window inset.
- Changed the New Research composer placeholder to "Research with Beale" and increased its corner radius.
- Inset the New Research composer ribbon from both sides and added padding around its workspace selector and repeat control.
- Aligned the New Workspace title's top inset and font style with Settings and saved workspace views.
- Made the Home sidenav's Workspaces heading a dropdown with an empty Tasks selection, a plus button beside the selector, and a bordered search control at the far right.
- Showed an active italic New Session row beneath the selected research workspace in the Home sidenav, reopening the same draft without duplicating it.
- Opened the v2 desktop on Home and centered a no-workspace-selected message in its content area.

#### Removed

- Removed the unused v2 Knowledge Base feature, its six model tools, host routes, desktop workspace tab, and storage contract. Findings remains a separate optional feature. Protocol 2.13 removes the Knowledge Base client endpoints; new app-server databases no longer create its tables.

#### Fixed

- `webfetch` now accepts an empty `query` or `url` alongside the populated field and reads `text/markdown` pages as text.
- User messages in narrow V2 New Research transcripts now shrink their bubbles to the available width and wrap their text.
- Opening the V2 Canvas now applies its layout immediately, preserving New Research's rounded right edge and outer margin when switching views.
- Kept the V2 Canvas visible on workspace surface diagrams by removing diagram sizing from the surrounding row. Dragged nodes and connections are clipped beneath the Home sidenav and Canvas.
- Custom Instructions workspace imports now make up to two bounded correction attempts when a model draft fails validation. An in-scope surface without an explicit scope basis no longer inherits descendant authorization merely because the model set that flag; invalid references still fail validation.
- Let v2 Custom Instructions imports continue past the former tool and round cutoffs. Import progress now uses the shared Quick Chat ribbon, bordered body, and rounded footer, omits final JSON from its transcript, and can be canceled from the panel.
- Kept the selected saved session row active while its details load, preventing a temporary New Session row in the Home sidebar.
- Kept v2 popup menus above the New Research composer when their bounds overlap.
- Layered the v2 New Research composer above its exiting ribbon so the ribbon slides beneath it.
- Enabled text selection and copying from v2 user-message bubbles.
- Forward the v2 composer reasoning effort to OpenAI Responses turns and show when no provider reasoning summary was received.
- Normalized OpenAI model labels in the v2 desktop when an older running app-server still sends dashed names.
- Anchored the New Research model selector's main menu above its control so changing option-list height does not move it.
- Reduced transparent padding in the v2 Windows app icon so it fills the taskbar icon area.
- Aligned provider headers and form sections with the full width of the Providers tab area in wide windows.
- Bundled Inter for the v2 desktop so the Beale interface font remains distinct from the system font when Inter is not installed.

### app-server

#### Changed

- V2 Swarm status pages large rosters below model-preview limits, with subtree counts, status filters, stable agent cursors and separate full-text pages.

- V2 records cumulative and current review, provider, inspection, execution, operator and coordination timings in status and tool receipts. `runner-timings` schema 1 excludes unobserved recovery downtime; historical missing observations remain unknown.

- V2 adds explicitly owned subtree coordination holds with revision-checked release/transfer, acknowledgements, bounded audit history and related sleep wakeups. `swarm-holds` schema 1 persists records across recovery. Holds defer new effects/admission without undoing in-flight work or clearing review denials, unknown outcomes, operator restrictions or cancellation. Rebuild app-server and guest packages for new assignment contracts.

- V2 operator Swarm APIs expose requester lineage and aggregated conversation links, filter exact participant pairs before pagination, and return saved posting times. Execution API 4 and board API 5 require protocol 3.63; compute placement and agent messaging semantics are unchanged.

- V2 `swarm_status` includes per-agent phase, active tool, progress/inference timestamps, Auto-Review/Guardian/operator waits, and provider request/backoff state. Expired or replaced leases clear live waits; heartbeats and status reads do not count as progress. Host runner storage migration 8 preserves unknown historical timestamps.

- V2 OpenAI subscription inference and compaction use WebSocket-first transport with full-input SSE fallback for connection failures. Overload backoff and bounded invalid-request recovery are preserved; sanitized logs distinguish transport fallback, local recovery, and session retry eligibility.

- Swarm schema 22 and compute schema 9 retain message priority; existing messages become Standard. Urgent wake delivery preserves Session, Workspace, and Shout recipient boundaries and does not repeat old or replayed messages.

- V2 Swarm coordination waits preserve progress across client reconnects, cancel on Stop, review each polling/follow-up command at execution time, and never replay interrupted command sequences automatically.

- V2 Auto-Review and Guardian inspect bounded, redacted script source from the selected local, VM, or container execution environment. Guest reads bind the pending operation and current lease; explicit Hive VM reads use their existing transport. Inspection never executes the script or substitutes a host copy. Guest protocol 1.13 requires matching app-server and guest builds.

- Host schema 11 stores prompt start times, and work-clock schema 2 preserves them across recovery. Session detail supplies these through the existing message timestamp field; older turns without a recorded time remain undated.

#### Added

- V2 OpenAI subscription and Daybreak sessions compact context through the Responses backend using Codex model budgets: a 500,000-token window and 450,000-token trigger for newer Sol/Terra models, with a 272,000-token fallback and 90% trigger. Compaction checkpoints retain tool receipts, evidence references, current guidance, and usage across local and guest execution. Context-limit recovery is bounded; protocol 3.59 and guest protocol 1.12 require matching builds.

- V2 agents and tool reviewers distinguish explicitly requested local source reads from active target testing. Relevant source directories need no surface record; explicit exclusions and other review rules still apply. Assigned-agent reviews now include the owning session's pending operator prompt regardless of assignment ID format.

- V2 Research MCP adds app-only Guidance and Identity operations backed by canonical workspace persistence. Model research inventories and generic research helpers exclude these operator forms; no storage migration is required.

- V2 Research MCP adds a safe workspace catalog and explicit workspace routing for global clients. Read-only requests use an allowlist; writes retain canonical persistence and evidence checks. Surface queries can optionally include recorded relationships for visualization.

- V2 hosts workspace-scoped Research MCP endpoints for Surfaces and domain Research Map persistence, queries, history, and coverage worksets. Beale consumes the same MCP interface as external clients. Existing feature toggles, workspace scopes, revision checks, and storage remain in use; surface writes use recorded inclusion scope without a separate approval step.

- V2 Research MCP exposes Findings lifecycle, domain assessments, querying, history, and verifier preflight. Host-only context preserves session and evidence attribution; external host verification commits successful evidence receipts with the finding revision. Existing schemas and guest settlement transactions remain in use; Swarm and Webfetch stay native.

- OAI 948 freezes session surface membership in SQLite, schedules scouts, records revision-bound triage outcomes and evidence, and resumes interrupted coverage. Unanswered questions delegate to the configured Guardian model after five minutes, with distinct advisory provenance and bounded fallback. Protocol 3.57 requires updating Desktop and app servers together.

- V2 host schema 10 records each completed turn's timestamp and backfills the latest existing turn from the session's last-message time. Session detail includes the timestamp for Desktop display (protocol 3.51).

- V2 adds the core `request_user_input` tool and Guardian user escalation with review after answering. Session-questions schema 1 stores bounded, session-scoped questions and idempotent answers; runner recovery distinguishes waiting for users from unknown execution outcomes. Question API version 1 and protocol 3.49 require Desktop and app-server updates together.

- Bundled Agent Plugin packages are discoverable alongside user-installed packages. Bundled package names take precedence over same-named user packages; plugin MCP execution stays with the session owner while guest runners receive only model-readable plugin resources.

- Feature Details responses include separate workspace-mode tool names and guidance; feature summaries include tool-count ranges. Update the app server to use mode tabs and card ranges.

- The Findings feature exposes an authenticated, workspace-scoped, paged read of a session's active findings and current ratings. Update app servers for the Desktop sidenav count and popout.

- OpenAI model routing recognizes the newer GPT-6.1 and GPT-6.2 Daybreak access rules and GPT-6 Cyber's Red program. Codex subscription requests can use GPT-6 Astra with Blue alpha access; API-key requests retain the published API approval rule. API-key catalogs remain provider supplied.

- Swarm schema 20 records durable coordination activity and exposes a session-scoped, authenticated read-only activity feed for the Desktop sidenav. Update participating app servers.

- The authenticated read-only Swarm board endpoint pages all messages for a session across its runs, including directed messages for operator inspection. The request is bound to a registered workspace and session; board API version 1 is independent of the app-server protobuf protocol.

- Swarm agents can post public or directed run-scoped coordination messages and read them by sequence cursor. Messages are separate from Findings and artifacts; the app server verifies assignment identity, bounds posts and pages, and persists the board through Swarm schema 19. Update participating app servers.

#### Changed

- V2 moves HackerOne and Bugcrowd import implementations and tests into native crates under `extensions/research-kits/`, with shared import helpers in `beale-research-kit-api`. App-server settings, validation, model review, and persistence retain their existing contracts.

- V2 surfaces, relationships, approval state, retired records, immutable history, threat models, and retry receipts move to app-server SQLite. Legacy migration verifies record equivalence and retains file/database backups before reducing `workspace.json` to schema 11. Bounded query/edit/change APIs, durable bulk jobs, frozen coverage sets, and staged checksummed import/export replace whole-map work in normal paths. Copying a workspace directory alone no longer transfers canonical surfaces.

- V2 Swarm scheduling excludes unfinished run history after its owning session turn has ended, retaining uncertain evidence without restarting those workers. Background schedulers stop when app-server shutdown begins, and missed ticks no longer replay in bursts.

- V2 research prompts list plugins and features with use cases. `load_plugin_or_feature` loads guidance and exposes scoped tool schemas on demand across ordinary, Local Only, and guest agents; successful loads survive turn recovery. Active Goal Mode instructions appear once.

- V2 prompt guidance clarifies selective tool loading, diagnosed retries, Goal Mode status sequencing, and concise evidence-backed results. Findings and Swarm guidance is organized by task, with revision-conflict handling, bounded delegation, and result collection before finalizing.

- V2 agent prompts use assigned execution tools, keep main identity and Goal Mode off delegated workers, and preserve shared Swarm guidance alongside role instructions. Assigned inference refreshes system instructions across provider transports. Feature guidance now matches verifier placement, available result files, and deferred plugin schemas; exact stock system prompts upgrade while operator edits remain intact.

- Swarm now schedules delegated agents without the retired task planner, assessment worker, or operator task endpoints. Historical task migrations remain in sequence so existing databases open without data loss.

- V2 Swarm RAM admission uses recent per-resource container and VM averages. Cold containers reserve 512 MiB, host headroom is 2% or at least 512 MiB, and VM startup allocation still applies. Swarm-compute schema 7 labels memory samples; existing reservations retain their saved charge until sampled or released. Update participating app servers together.

- V2 Swarm dispatch continues while stopped guest recovery runs in the background. Orchestrated runs persist bounded user and main-agent steering messages so active agents can read them on later model calls. Swarm schema adds a steering log; update Desktop and app servers together.

- V2 Swarm research uses a dedicated session orchestrator to admit direct-report workers before the lead synthesizes its bounded report. Host admission remains transactional, and existing lineage and manual task runs retain their flow. Orchestrated agent plans cannot be queued from another session; Swarm control calls no longer wait behind the session mutation lock.

- V2 Swarm direct-report children without a delegation grant no longer receive task creation or queue tools and are directed to report proposed follow-up work to their parent.

- V2 OpenAI Daybreak selection mismatches write bounded request and response identifiers, transport, model, requested and selected programs, and response phase to the private host log. Codex subscription requests include a client request ID for correlation; prompts and credentials are excluded.

- V2 Swarm children require an explicit delegation grant before they can start further agents. Ordinary review assignments default to direct reports, preventing recursive subreviews; existing children without a grant also stop branching after restart.

- V2 guest runner connections are no longer closed when the host is busy. Inference and host tool calls beyond 64 across all runners, or 16 on one connection, wait in arrival order; heartbeats and checkpoints are not queued behind them.

- V2 runner journal no longer retains inference and checkpoint request bodies that a committed checkpoint or completed assignment has superseded, which grew the database quadratically with turn length. Guest-runner schema 7 trims existing rows; fingerprints and cached responses are unchanged.

- V2 Swarm artifact storage is bounded: 4 GiB of unfinished transfers per assignment and 64 GiB of spooled and published content per workspace. A transfer beyond either limit fails with a receipt the agent can read. Swarm schema 15 backfills usage for existing transfers.

- V2 Swarm compute reservations now expire on the resource owner when their origin stops renewing them (10 minutes before dispatch, one hour after), covering removed peers, crashed origins, and session turns that ended before dispatch. A runtime whose launch never produced a runner is launched again by its next reservation, and a changed container definition is usable once work on the previous one is released. Guest setup runs per runtime, finishes even if the requesting peer stops waiting, and continues in the background when it outlasts a scheduler pass. Repeated placement failures back off up to 30 seconds and are described in task details. Tasks waiting on an invalidated dependency say so and can be cancelled, and an attempt goes through at most five assessor feedback rounds. Swarm-compute schema 6 migrates existing reservations in place; update participating app servers together.

- Local Docker Desktop compute connects its guest runner through the host alias without a manually configured proxy URL. Missing guest packages and incompatible container shells now end the turn with a specific setup error instead of repeated recovery.

- V2 candidate creation requires impact and reachability scores (0–100 each); screening may reassess them. Findings schema 5 preserves missing legacy scores. Protocol 3.31 adds current session finding scores and durable live updates, including subagent findings; rejected findings no longer contribute. Update Desktop and app servers together.

- V2 task workers no longer receive Swarm task planning, queueing, backlog listing, or premature completion tools in their assignment catalog.

- V2 research records bind verification to its tested inputs and optional object revisions. Disabled or absent feature owners leave references unavailable; enabled owners validate workspace ownership and detect stale references. Findings supports target snapshots without Surfaces and records accepted artifact bindings and submitted report revisions.
- Workspace manifest schema 10 retains target snapshots and multiple typed edges between surfaces; threat-model schema 2 adds finding links while preserving legacy claim IDs. Findings schema 4 protects the expanded record format from older hosts.

#### Added

- Protocol 3.35 adds an authenticated workspace object-count query for the Swarm view. It counts enabled feature records in workspace storage; update Desktop and app servers together.

- V2 Swarm task details add Abandon Execution for a dispatched execution whose lease expired, whose host operation outcome is unknown, or whose stop was never acknowledged. The host fences the lease and records the execution as interrupted, so the attempt fails, its capacity is released, and the task can be requeued; no replacement work starts. Protocol 3.32 adds `POST /v1/swarm/tasks/abandon`; update Desktop and app servers together.

- Swarm migration 13 adds a durable host handoff for continuing a completed task worker in the same run and attempt. It preserves conversation context and replays the same assignment after restart.

- Swarm migration 14 schedules isolated assessor subagents within the worker's run, retries failed assessments up to three times, and routes missing-evidence feedback into the durable worker handoff. Existing assessment task records remain readable.

- Protocol 3.22 adds authenticated surface activity snapshots with revision-aware graph refresh. Harness-owned footprints deduplicate agents and clear on run completion, stopping, uncertainty or lease expiry; Surfaces tools are available to delegated workers under existing review and workspace scope. Activity is ephemeral and requires no storage migration.

- V2 native feature profiles derive tools and guidance from workspace mode and enforce the same contract at execution. Findings schema 3 adds typed research records with evidence digests and revision-bound dependencies; manifest schema 9 and protocol 3.21 add Research Map questions. Memory extraction and delegated assessment guidance use the workspace domain. Existing Security records retain their lifecycle.

- Protocol 3.19 separates overloaded Surface, Findings, web retrieval and Swarm task tools into focused actions and state-specific schemas. Review, revision, evidence, scope and harness-dispatch boundaries remain intact. Update Desktop and app servers together; no database migration is required.

- Protocol 3.18 adds authenticated, workspace-scoped task artifact listing, manifest paging and bounded file downloads from durable publications. Delegated agents inherit the nearest task attempt for provenance. Rebuild Desktop and app servers together; guest protocol 1.5 is unchanged.

- Swarm automatically reclaims abandoned artifact transfer data in bounded background passes. Published artifacts and recoverable transfers remain intact; durable receipts, per-transfer locking, and Swarm migration 12 make cleanup replayable after interruptions.

- Swarm now shares files and directories on demand through workspace-scoped artifact tools, streamed large-file transfers, resumable manifests, durable publication receipts and run/agent/task provenance. New tasks stage only requested startup resources. Swarm schema 11, protocol 3.17 and guest protocol 1.5 require updated clients, app servers and runner packages.

- Swarm migration 10 adds durable assessment-to-attempt links. The harness recovers unscheduled completions, deduplicates assessments across restarts, and retires unstarted assessments when the source is resolved elsewhere.

- Swarm migration 9 archives replaced task startup intents, preserves original creation receipts, and journals requeue requests. Requeued work uses fresh startup identities and harness scheduling; unresolved executions remain ineligible. Queued cancellation and compute edits apply to the current attempt.

- Queued task cancellation atomically stops pending startup and queued agents while retaining history. Swarm-compute migration 4 journals cancellation receipts and reservation cleanup; dispatch checks and restart recovery prevent cancelled work from launching.

- Queued task compute edits are revision-checked and fenced against dispatch. Swarm-compute migration 3 persists edit receipts and reservation replacements; the harness releases previous capacity before allocating on the new cluster and recovers lost acknowledgements without duplicate execution.

- Swarm migration 8 persists manual task compute choices and carries them into harness allocation and session startup. Capacity waits, reconnects and later attempts retain the selected cluster; unavailable clusters remain queued. Existing manual tasks retain Local Only.

- Manual task queueing no longer requires a parent agent. Swarm migration 7 stores durable startup intents; the harness allocates by priority and atomically creates the session, run and attempt after guest readiness. Interrupted reservations and startup commits replay stable identities.

- Added authenticated read-only task queries and a bounded sidebar summary endpoint with exact status counts across registered, Swarm-enabled workspaces. Dispatch and task decisions remain harness/agent-owned; inspection does not mutate task state.

- Swarm agents can create and queue planned tasks, inspect workspace task/attempt status across runs, and record completion or invalidation assessments. Schema 6 persists decision provenance and replay receipts; active invalidations retain ownership until harness cancellation is reconciled. Dispatch remains harness-owned.

- Swarm schema 5 atomically admits a task, execution attempt, queued agent, and replay receipt. The harness schedules ready tasks across local-origin runs by priority and FIFO, retains queued work under capacity/RAM pressure, and reconciles attempts after restart without duplicate workers. Dependency release requires recorded completion assessment; uncertain execution retains ownership.

- Swarm schema 4 adds workspace-owned task plans, dependency validation, idempotent creation, revision-checked edits, and separate cross-run execution-attempt storage with one active attempt per task. Task dispatch integration and task tools/UI remain separate; existing queued-agent placement is unchanged.

- V2 provider safeguard errors trigger one durable context reassessment in host and guest agents, preserving prior work and reviewing machine impact, recorded scope, and benign ambiguity. A repeated safeguard pauses the turn for operator steering; Auto-Review and guardian decisions are unchanged. Guest protocol 1.4 requires rebuilding and updating hosts and guest packages together.

- V2 session-recovery schema 1 journals loop checkpoints, provider and tool results, stream events, Stop, and session ownership. Hosts resume pending sessions and automation occurrences after restart; final turn commits and result replay prevent duplicate work. Transient provider errors retry with capped backoff, while unknown tool outcomes remain unresolved.

- V2 Swarm placement forecasts worker RAM from periodic guest memory samples, reserves pending RAM atomically, and tries other cluster app servers when headroom is insufficient, even below Max Concurrent Agents. If none fit, the agent stays Queued for automatic retry. Compute schema 2 preserves reservation budgets; peer compute protocol 2 requires updating participating app servers together.

- V2 Swarm delegates explicitly request Discovery or Validation compute. The harness selects the session cluster's app servers by available RAM then disk, prefers VMs, reuses warm capacity, and enforces Max Concurrent Agents through durable owner reservations. Hyper-V/Tart guest and Docker/Podman container startup use versioned runner packages; only opted-in container templates scale. Swarm schema 3 preserves prior purposes and receipts; compute schema 1 and peer protocol 1 persist allocation and launch recovery. Rebuilt packages with launch protocol 1 and a guest-reachable proxy URL are required. Session UI integration and live platform validation remain separate.

- V2 adds the optional Swarm feature with versioned orchestration policies and an initial parent/child lineage flow. Host-owned delegation receipts, descendant result joins, cancellation and restart reconciliation dispatch to connected guest runners. Swarm schema 1 and guest-runner schema 4 persist lineage and assignment-dispatch receipts; guest protocol 1.3 is unchanged. Guest launching, cluster placement and session UI integration remain separate.
- V2 adds the Rust guest executable using shared AgentPorts, host-proxied inference/tools, verified workspace/plugin resources, and a local execution/checkpoint recovery journal. Protocol 1.3 and guest-runner schema 3 add execution-instruction replay, scoped credential renewal and durable lease controls. Disconnect, Stop/Yield/Reconfigure and lease expiry cancel command trees; restarted uncertain executions require reconciliation. Versioned Windows x64 and Linux/macOS x64/ARM64 packaging includes image compatibility checks. Swarm launch/scheduling remains separate from Hive infrastructure.

- Guest runner protocol 1.2 implements registered-workspace and portable-plugin snapshots, bounded resumable blob uploads/downloads, and atomic artifact/evidence publication with revision conflicts and replay receipts. Resource schema 1 keeps content and receipts in canonical host storage; source files are not overwritten. Incomplete uploads can be discarded and restarted. Hive remains infrastructure; runtime orchestration belongs to Swarm.

- Guest runner protocol 1.1 adds structured process results, verifier tasks, execution reconciliation, sequenced progress and completion status. Guest-runner migration 2 supports host-controlled process replacement with fresh credentials and fenced leases while retaining operation history; interrupted enrollment can be reissued. Session turn and tool mutation locks are separate.

- V2 serves the guest-runner WebSocket proxy with single-use enrollment and scoped reconnect credentials. Guest-runner schema 1 adds durable assignments, operation receipts, execution outcomes and checkpoint compare-and-swap in the canonical database. Reconnects replay committed responses; restart recovery and lease fencing retain uncertain effects without automatically repeating them. Provider and host tool calls reuse existing adapters; guest launch, resource transfer and guest verifier orchestration remain separate.

#### Removed

- V2 deletes Memories and Runbooks crates, tools, routes, storage owners, background processing, guest execution, and compatibility code. Host protocol 3.48, guest protocol 1.10, and object-count API 3 require matching client and host builds; no data migration is provided.

- Removed the v2 swarm scheduler, distributed workers, container execution, allocation storage, and account pacing. Protocol 3.0 removes the shared swarm contracts; rebuild Desktop and participating hosts together. Existing local databases are not deleted.

#### Documentation

- V2 Swarms and Fleet documentation now describes implemented routing, allocation, pacing, and retention, with a Stage 10 acceptance matrix separating exercised boundaries from remaining platform and deployment validation.

#### Security

- V2 Hive tokens have two classes. Browser, VM and VM-settings routes and inventory reads and edits now require an operator, meaning the local control token or a client paired with the authenticator, and refuse another app server's host token with 403. Host tokens still reach the descriptor, Hive membership and compute placement. An operator may replace or remove any Hive host; a member only itself or a host it introduced.

- V2 app servers run only containers defined in their own inventory. A reservation from this host or a Hive peer names a container by ID; the image, Dockerfile, Max Concurrent Agents and auto-scaling come from the owning host, and an ID it does not define is refused. Dockerfile source is no longer sent to peers. Containers previously saved for another host must be saved again from Desktop before they can run; task details name the problem. Update all app servers in a Hive together.

- V2 Hive records which caller first introduced each host. Afterwards only that caller, the host itself, or the local operator can replace the host's saved pairing or inbound token through join, register, or grant, so one paired member cannot take over or disable another. Hosts paired before this change belong to the local operator. Removing a host clears the record.

- V2 Guardian reviews directly when Auto-Review is disabled; either stage can be used independently. Reviewer failures continue to block execution.
- V2 guest executions require fresh start authorization against current workspace scope and safety rules, including after reconnect or a lost acknowledgement. Guest protocol 1.6 and guest-runner schema 6 require updating app servers and packaged runners together; legacy pending executions without approval fingerprints cannot start.

- V2 Fleet pairing issues each paired client its own revocable control token, stored only as a digest, instead of the host's master token. Peer tokens authenticate only Fleet control, container, allocation, worker-execution and provider-accounting routes; the master token and pairings saved by earlier builds keep working. When this host is the accounting authority, its participant receives an issued token rather than the master token.
- V2 Fleet pairing locks after 10 consecutive failed codes until the local operator re-arms it or rotates the authenticator secret, and the lockout and redeemed time steps survive a restart. Each time step can be redeemed once, and a later code no longer invalidates an unused earlier one. The master-token-only `POST /v1/fleet/pairing` route reports status and re-arms, rotates the secret, issues labeled tokens and revokes one or all paired tokens (additive messages within protocol 2.51).
- V2 Fleet container, allocation and accounting routes compare bearer tokens in constant time.
- V2 Swarm worker tool output is redacted with the leader's host-secret redactor before it is sent to a provider, and stored worker tool-outcome events are redacted the same way. Previously only the worker's own credential was removed.
- V2 `bash` and Findings verification commands start from an allowlisted environment, so provider API keys, credential-named variables, and `BEALE_*` host settings in the app-server environment are not inherited. Operators can pass extra non-credential variables with `BEALE_V2_TOOL_ENV`. MCP plugin servers keep their environment minus credential-named variables; values a plugin needs belong in its `env` configuration.
- V2 tool commands run in their own process group (Unix) or job object (Windows). A timeout, oversized output, or user stop now ends background descendants too; processes left running by a command that exits normally are unchanged.
- V2 redacts exact occurrences of host-held secrets (control token, saved API keys, OAuth tokens, Codex sign-in tokens, and credential-named environment values) from tool output before it is saved, shown, or returned to a model. Encoded or transformed values are not detected.

#### Added

- Protocol 2.48 identifies live and committed Swarm turns. Live status reads use a consistent read-only database snapshot across concurrent commits. Rebuild participating hosts and Desktop together; no storage migration is required.
- Protocol 2.47 streams current Swarm hierarchy and pacing warnings while turns are running or waiting, including before the first saved turn. Desktop preserves live output while applying status changes. Rebuild participating hosts and Desktop together; no storage migration is required.
- Protocol 2.46 adds client Swarm status snapshots, allocation inventories, and host-only Fleet peer registration. Fleet schema 3 replaces research-tool allowances with Allow/Recommend/Priority guidance, defaults existing settings to Allow, and filters worker guidance by execution OS. Rebuild participating hosts and Desktop together.

- V2 protocol 2.43 adds saved account pacing targets and session warnings. Host-owned accounting covers Swarm research, review, and attributable memory inference, with durable usage deduplication, explicit Fleet authority handover, and degraded local pacing during authority outages. Provider timeouts begin after admission; unknown pricing remains unknown. The new `provider-accounting` schema retains scheduling and reconciliation state.

- V2 adds versioned Docker image configurations, static Linux worker injection, guest snapshot/artifact preflight, and durable instance ownership. Same-host reuse retains the original container filesystem and private volume. Cancellation, lease expiry, and restart recovery require Docker termination proof; daemon failures keep replacement blocked. Resource admission and automatic allocation use the owning-host allocation service.

- V2 app-server maintenance discovers interrupted peer executions with bounded concurrency, skips live owners, and continues past corrupt records. Missing pairings and pending workspace checkpoints produce durable, deduplicated warnings without releasing uncertain work; accepted receipts recover after pairing removal.

- V2 adds the version-1 `swarm-peer-workers` schema for durable leader-side execution intents and exclusive lifecycle ownership. Restart stops uncertain launches without relaunching; canonical acceptance requires termination and a successful private-workspace checkpoint. Instance release and ended-scan recovery now keep assignment state consistent. Production selected-placement and checkpoint adapters remain unfinished.

- V2 assigned-environment preparation can transfer a sealed initial workspace through scoped, checksummed chunks before worker startup. Interrupted downloads resume; publication recovery preserves private edits and rejects missing retained storage. The transfer supports manifests up to 16 MiB and does not enable production container/VM allocation.

- V2 peer execution can attach lease supervision to a prepared environment, retain process ownership after uncertain termination, and keep running across lost launch acknowledgements. Lifetime OS locks prevent competing host recovery; automatic selected-environment allocation remains unfinished.

- V2 Fleet adds a versioned host-supervision endpoint, peer client, and `fleet-executions` schema for stable host identity, durable launch deduplication, cancellation, and restart observation. Selected-environment execution remains unavailable until a backend is connected; requests never fall back to local execution.

- V2 Linux local workers use a separate supervisor to terminate and reap descendants after host loss and retain durable termination proof for restart reconciliation. Missing proof keeps attempts fenced; delayed startup cannot bypass a completed recovery.

- V2 saves local Swarm execution claims and recovery intents atomically. Local ownership schema 2 adds coordinator recovery: loss of a live coordinator stops its hierarchy and fences credentials without claiming uncertain effects completed. Interrupted first turns retain a discoverable host recovery notice; completed coordinator turns cannot stop later generations.
- V2 can recover captured worker artifacts after confirmed termination without restoring worker authority or completing replacement work. Runtime schema 3 binds publications to the original assignment; candidate acceptance, recovery receipts, and parent notifications commit atomically. Unknown command outcomes remain unresolved, and capture bytes stay retained. Durable same-host launch intents and exclusive owner locks now support restart discovery. Windows recovers managed trees through unique named jobs; Unix orphan attempts without termination evidence remain blocked.
- V2 adds worker recovery spooling, monotonic lease fencing, scoped worker HTTP routing, and atomic Findings/hierarchy mutation receipts. Remote review uses host-owned identity and policy; cancellation blocks later commits. A worker supervisor gates startup on a fresh lease, bounds heartbeat recovery, and requires managed process-tree termination confirmation. Distributed scheduler integration remains in progress.
- V2 adds the `swarm-inference` schema for durable provider-call claims and replayable results. Worker inference uses the leader's saved profile route, tools, scope, and credentials. New Swarms save their enabled tools; resumed local execution retains that tool set and review scope when settings change.
- V2 adds an assigned worker executable and the `swarm-worker-runtime` schema for prepared turns and candidate checkpoints. Native tools execute in the assigned workspace after leader review; worker mode bypasses guest host services. Resumption preserves completed effects and stops on unknown outcomes or failed recovery writes. Candidate completion retains execution ownership pending host reconciliation; distributed scan launch remains unfinished.
- V2 derives worker bootstrap context and shell capability from host-owned assignment policy. Confirmed supervisor termination now permits atomic transcript, assignment, parent-notification, and execution-release reconciliation; failed writes retain ownership and accepted receipts replay without completing newer attempts.
- V2 plugin publication now uses captured resource bundles with relative guidance links, integrity metadata, aggregate byte limits, and path-alias validation. Bundles exclude host launch configuration and preserve declared skill resources independently of later package edits; assigned workers now download verified chunks into separate copies for each attempt before inference. Schema `swarm-plugin-resources` version 1 retains manifests and receipts across interrupted startup; accepted resources survive package changes without granting renewed MCP dispatch authority.
- V2 MCP calls serialize per server instead of holding the global plugin registry lock. Deactivation prevents queued calls from starting while unrelated servers remain available.
- V2 assigned-plugin contracts and a separate call ledger preserve dispatch ownership, staged results, and uncertain outcomes across restart. Fenced results remain candidates; operation replay cannot bypass execution identity or unresolved side effects. Assigned calls now route through leader-owned MCP preflight and review; immutable response capture and artifact publication recover completed results without redispatch. Unknown effects stop the affected worker. Assigned model guidance uses scoped resource snapshots.
- V2 assigned Findings verification executes two journaled worker commands and publishes immutable transcripts for leader-side oracle evaluation. Findings schema 2 retains execution provenance and candidate results when a concurrent edit prevents attachment; receipt failures and restart do not repeat completed commands. Confirmed supervisor termination atomically interrupts unfinished verification.
- V2 assigned workers preserve review denials as durable tool feedback across lost replies and checkpoint interruption. Review-service failures and rejected execution credentials remain distinct from completed policy denials.
- V2 local Swarms launch deputies and workers through managed app-server worker processes, retain private workspaces across related turns, and checkpoint them before releasing execution ownership. Failed reconciliation retains process handles for retry; selected Fleet destinations never fall back to local execution. Resource and tool receipts are scoped to the execution generation so resumed agents can reuse provider call IDs safely.
- V2 assigned Findings, Surface, Agent Feedback, hierarchy tools, and execution preparation preserve typed validation, missing-record, conflict, and state-rejection feedback across lost replies and checkpoint recovery. Rejected mutations leave canonical records/files unchanged; storage and internal counter failures remain unacknowledged. Error redaction precedes bounded output truncation.
- V2 Memory tools validate argument types and ranges and reject malformed stored current/history/graph records instead of returning null data. Rejected Agent Feedback arguments do not append log records.
- V2 workers persist monotonic active duration with checkpoint receipts and retain it through restart and reconciliation. The `swarm-worker-runtime` schema and local loop checkpoints advance to version 2; Desktop accepts multi-day turns. Assigned Swarm tool assembly rejects the separate Goal Mode continuation tool.
- V2 worker reconciliation now preserves ordered reasoning summaries, commentary, tool timestamps, and provider usage atomically with assignment completion. The `swarm-inference` schema advances to version 2 for host-owned activity metadata; unknown usage remains unmeasured, and concurrent activity forces reconciliation to retry.
- V2 distributed inference recovers abandoned provider calls with durable warnings and preserves completed results across receipt failures. OS-held per-agent dispatch ownership prevents concurrent retries; replacement executions cannot reuse old inference identities.
- V2 assigned workers execute Webfetch locally under saved review policy, retain completed fetches across checkpoint interruption, and return argument or HTTP failures as tool feedback.
- V2 workers route Surface mutations to the leader with atomic file recovery receipts. Lost host receipts replay the original result across intervening edits; invalid results, unaccepted artifacts, and canceled attempts cannot gain canonical write authority.
- V2 workers route Agent Feedback and Surface reads to the leader. Stable feedback IDs recover interrupted appends and lost receipts without duplicate records; Surface reads retain their accepted snapshot and authenticated scope.
- V2 workers now publish and download verified artifacts through the leader, with execution-derived provenance and atomic acceptance receipts. Large local results retain complete redacted output before bounded continuation; failed publication retries preserve completed tool effects and captured bytes.

- V2 Stage 4 adds sealed workspace snapshots, private local Swarm directories, resumable verified artifact publication, explicit artifact materialization, and durable environment checkpoint/publication descriptors in the new `swarm-files` schema. Finding and handoff attachments commit only after central bytes are accepted. Snapshot exclusions cover host state and repository history; unsupported filesystem semantics fail explicitly. Private copies prevent harness path conflicts and do not provide OS isolation.

- V2 Stage 3 adds local Swarm supervision, role-specific delegation tools, checkpoint-gated admission, deduplicated wake messages, related-child resume, branch cancellation, and bounded recovery. Protocol 2.39 adds agent identities and read-only scoped leader review rules; the saved rule survives global toggles and Guardian reconsideration. The new `swarm-local` storage schema retains supervisor state. Fleet allocation remains a separate stage.

- V2 Stage 2 adds snapshotted Basic Subagents, VDH VVS, and OAI 948 workflows with parent-mediated, typed, durable handoffs; completion and research assessment remain separate. Protocol 2.38 renames Swarm contracts and template routes and reserves sequential-timer tags. The Graph peer scheduler and compatibility readers are removed; incompatible development state fails explicitly without conversion or deletion.

- Protocol 2.37 adds the Swarms/Fleet contract and storage foundation: immutable scan snapshots, queued assignments, scoped worker leases, idempotent mutation receipts, operation journals, and retention claims. Fleet gains a separate host-owned peer and account-coordination repository. New schemas reject incompatible state without fallback; runtime orchestration and UI integration remain later stages.
- Protocol 2.36 adds Research Kit state and HackerOne identifier imports. The host fetches the public program's complete paginated scope, preserves fetched assets through model review, and saves the full policy in a workspace reference file while keeping `AGENTS.md` concise.
- V2 protocol 2.34 persists a scan-wide worker concurrency budget shared across graph parents. Worker contracts enforce bounded assignments, context policy, and model-turn/time limits; structured results separate completion from evidence assessment. Old budgets default to 8, with no storage migration; update desktops and app-servers together.
- V2 protocol 2.32 persists optional workspace logo thumbnails through revision-checked Identity updates and returns them in workspace summaries. Existing workspaces need no migration; update desktops and app-servers together.

- Protocol 2.31 adds an authenticated, workspace-scoped Findings create endpoint for operator-entered Candidates. Creation uses the same host validation and durable history as the Findings tool; update connected desktops and app-servers together.
- V2 Findings adds `findings_verify`, which reruns a declared proof command twice in fresh workspace processes and records whether a host-evaluated oracle (exit code, exit nonzero, or stdout/stderr text) held on every run. Oracle text that appears in the command is rejected. The verification, run digests, and requesting role are saved on the finding; a verified call can be cited as validation evidence. Summaries gain `verified`. Verification is recorded but not required to complete validation.
- Fleet exposes an authenticated Research Tools catalog and saves Local and VM approval choices independently per app-server. Protocol 2.27 adds the filtered allowance list to the authenticated descriptor for peer inspection. Applicable research prompts list allowed tools and locations only when at least one is approved. SQLite schema 48 defaults every approval off; installation uses existing reviewed execution tools.
- Protocol 2.24 adds CPU, memory, and app-server data-volume capacity and availability to the authenticated Fleet descriptor. Rebuild the host and desktop together; resource figures are not saved with desktop connections.
- The v2 Windows tray menu can show the local Fleet authenticator QR code in a native window, using the same authenticated provisioning endpoint as Beale Desktop.

#### Fixed

- V2 treats authorized build preparation as work on permitted compute, without requiring an operator-supplied build or isolated harness. Unanswered task questions receive bounded Guardian advice after five minutes across research profiles, including Classic Subagents and native main agents; operator approvals and unknown-effect acknowledgements remain human decisions. Current operator context and retained-assignment guidance are preserved, and existing pending-question deadlines survive restart.

- V2 subagent tool detail pages preserve the saved tool actor instead of relabelling operations with the parent agent's role.

- V2 structured review parses the completed final-answer message instead of concatenating commentary with final JSON. WebSocket and SSE preserve phase metadata; commentary-only, incomplete and ambiguous answers cannot approve tools. Refusals remain terminal across all messages, and diagnostics retain only envelope shape and sizes.

- V2 OpenAI tool review requests strict structured responses for decisions, inspection and Guardian questions across WebSocket and SSE. Review receives canonical agent identity and parent linkage instead of treating delegated workers as single agents. Host validation and fail-closed execution remain authoritative. Provider generation `invalid_response` failures use bounded recovery; explicit refusals, policy blocks, rejected prompts, HTTP 401/403 and valid denials remain terminal.

- V2 OpenAI subscription workers and independent reviewer requests reuse bounded, credential-scoped WebSocket transports instead of opening a socket for each inference. Generic calls keep conversation state independent; changed options resend full input on existing session sockets. Fresh upgrades are paced, cancellation discards unfinished responses, and structured model/program incompatibility gets a distinct sanitized diagnostic. HTTP 403 remains terminal; transport fallback and overload recovery are preserved.

- V2 subscription requests identify Beale consistently on WebSocket and SSE, including an explicit User-Agent. Rejected upgrades are labeled as occurring before the inference payload was sent; prepared request sizes remain local measurements. HTTP 403 still stops the request without fallback or identity substitution.

- V2 worker review failures lead with their actual cause in saved answers and status previews. Invalid reviewer responses include bounded shape/size/schema diagnostics; HTTP rejections retain sanitized request IDs, response format, truncation and edge/auth challenge metadata. HTTP 403 remains terminal and is no longer attributed to account/model access without evidence. Diagnostics omit raw HTTP bodies, malformed reviewer output, cookies and credentials.

- V2 Swarm sleep wakes cleanly for scheduler yield requests without starting pending commands. Sleep observation failures distinguish stale, expired, stopped and reconfigured assignments and log underlying host errors. Status scope errors explain how workers inspect their own subtree, and assigned PowerShell guidance covers native path and pipeline syntax.

- V2 main agents, orchestrators, workers and Quick Chat receive shared instruction-provenance guidance, including retained host/guest assignments. Delegated agents receive recorded operator prompts separately from parent tasks; handoffs, reports and peer claims cannot establish new user restrictions. Existing controls and action-specific denials remain in force.

- V2 review labels historical tool/file content as evidence rather than operator authority, identifies enabled rule IDs, and supplies read-only Findings effect facts. Both reviewers distinguish record reads from deferred workflow stages while preserving actual restrictions and existing holds.

- V2 classifies review `invalid_prompt` failures without losing safe input diagnostics. Permanent prompt rejections block the action without ending workers as review outages; explicit policy blocks still stop the affected branch. Both remain non-retryable and never use transport fallback or Guardian to bypass rejection. Reviewer failure logs include stage and model without prompt content.

- V2 Swarm activates its instructions and role-scoped tools from the first inference. The lead handles communication and synthesis while the orchestrator starts bounded worker assignments, with explicit guidance against duplicated research and unnecessary waits for a user request to spawn agents.

- V2 Auto-Review and Guardian allow up to eight simultaneous reviewer requests per provider/authentication mode instead of serializing every agent behind one review. Script inspection and review retry backoff release provider capacity; queued reviews remain pending in worker telemetry until admitted. Authorization decisions and retry budgets are preserved.

- V2 assigned host and guest tool reviews receive bounded, redacted recent successful receipts from the same assignment, including operation IDs. Sibling activity, failed calls, and pending effects are excluded; current authorization rules still apply.

- V2 Swarm adds read-only `swarm_tool_read` for paged inspection of self/descendant actions and results. Delegated agents gain plain countdown waits and urgent wakeups without host command plans. Uncertain coordinator recovery wakes the lead while preserving unresolved effects and holds.

- V2 Session message replies work across Swarm runs in the same workspace/session while preserving directed participant and channel boundaries. Known delivery rejections provide specific corrective guidance. Empty and past-end file reads return explicit line-range notices instead of blank output.

- V2 agent, Findings, Swarm, Auto-Review, and Guardian guidance permits authorized validation on available compute without a dedicated isolation prerequisite. Classic Subagents retains the session's Validation Compute selection, including Local Only. Scope, explicit operator execution restrictions, and evidence requirements remain in force; retained assignments receive current guidance on inference.

- V2 assigned host and guest agents receive bounded tool previews with full output retained on the execution machine and in canonical history. Historical oversized results are shortened before inference and compaction; compaction rejects replacements that make no progress.

- V2 Swarm activates Candidate recording tools and guidance immediately, distinguishes unvalidated hypotheses from screening/reporting, and exposes session-scoped canonical finding progress in `swarm_status`. Missing finding dispositions after completed assignments prompt a coordinator check without imposing a finding quota. New tool calls are structurally checked before review; malformed arguments remain correctable errors.

- V2 Swarm recovers eligible local coordinator inference failures up to three times while preserving identity, receipts, review holds, and cancelled descendants. Coordinator lifecycle events wake a sleeping lead and skip pending commands. Host-owned `swarm-coordinator-recovery` schema 1 persists the budget and notifications; child cancellation summaries identify Swarm control rather than claiming a user stop.

- V2 app-server reserves 8 MiB stacks for Tokio worker and blocking-pool threads, providing headroom for deep async call chains in debug builds. Windows commits stack pages on demand; the reserve is per thread rather than per Swarm agent.

- V2 sessions retry transient Auto-Review outages automatically and show a recovery notice. After restart, Swarm agents can resume pending reviews without repeating completed tools.
- V2 Ciphers sessions and Swarm agents can continue when Auto-Review is unavailable. The affected tool stays blocked, and the review error alone no longer pauses Goal Mode.

- V2 session recovery no longer restores an old failed request after a newer turn completes; pending work and unresolved tool effects remain visible.
- V2 stopped and completed assigned turns rebuild historical tool labels from one surface-name snapshot on a blocking worker, keeping long transcript finalization off request-serving threads. Authorization still uses fresh scope.

- V2 surface metadata and relationship edits preserve legacy review metadata for history. Target identity and scope changes use recorded inclusion scope without an approval step. Large manifests use compact JSON when formatting alone would exceed the existing document bound, preserving all history and receipts.

- V2 session startup excludes host manifest history from runner transfers and bounds large-map navigation context. Large tool-review scopes share locator prefixes without dropping records. Invalid startup files now show a durable failure; transient host retries display recovery status without discarding saved work.

- V2 main-session Auto-Review and Guardian receive a bounded record of the same agent's recent successful tool calls, so checks can account for immediately preceding scope or terms reads. Tool content remains untrusted; recorded scope and rules still control authorization.

- V2 subscription Auto-Review uses the provider's configured small model and Guardian uses its configured large model, independent of the active session model. Both retain the workspace research mode and Daybreak selection.

- V2 Auto-Review retries once when OpenAI selects Standard for a requested Daybreak program, and treats OpenAI `server_is_overloaded` as transient. A repeated mismatch still blocks the tool; no tool runs without a valid review.

- V2 plugin listing and enablement return saved status without waiting for MCP startup. A slow or unpaired Browse process no longer times out Desktop's plugin requests; tools still initialize when a session loads the plugin.

- V2 Auto-Review and Guardian use the recorded workspace research mode for model selection and Daybreak routing. Non-Security sessions no longer fail tool review because a different mode’s Daybreak setting rejects their selected model.

- V2 interrupted host agents ask for reconciliation through the session question UI. Continue records an unknown tool outcome without replaying the action; Other adds operator observations, and Stop affects only the requesting agent.

- V2 Goal Mode coordinators retain batch summaries as progress and continue while the main turn remains active. Stop, cancellation, and time limits still take precedence. Guest protocol 1.11 requires matching app-server and guest builds.

- V2 orchestrated Goal Mode leads retain intermediate answers as progress within the existing swarm. Eligible already-joining local leads recover without interrupting descendants or replaying tools. Host schema `swarm-goal-recovery` 1 preserves recovery checkpoints; a maintenance helper supports recovery alongside an older running server.

- V2 session work-clock schema 1 persists active-turn duration independently of Desktop attachments and preserves it in completed turns. Recovery exposes the current work counter; legacy assigned turns seed it from host operation receipts.

- V2 host Swarm workers recover expired inference receipts as retryable failures without replaying tools. Uncertain agent logs distinguish expired leases from unresolved inference and effect counts; tool effects still require reconciliation.

- V2 Swarm guidance keeps routine Goal Mode reporting separate from final wrap-up and asks coordinators to explain concurrency below the user's requested breadth with concrete blockers and next actions. Desired breadth remains prompt-driven within the enforced session maximum.

- V2 OpenAI subscription inference retries ambiguous streamed invalid-request failures once without replaying tools. Known request and safeguard failures remain terminal; sanitized error categories and request metadata improve diagnosis without logging research content.

- V2 OpenAI requests place reusable guidance in the first developer input and keep changing steering separate. GPT-6 deferred tool schemas appear at their discovery point instead of changing the initial tool list. WebSocket continuation now requires an unchanged input prefix and tool set.

- V2 OpenAI subscription requests send matching, stable cache-key and session-routing headers derived from the agent's developer prefix, preserving cache affinity as its conversation and loaded tools grow.

- V2 Swarm placement tries other eligible cluster resources when a candidate lacks a guest return endpoint. Persisted reservations remain pinned to their original owner to prevent duplicate dispatch after a lost reply.

- V2 guest sessions include the saved time-limit deadline in their initial session event, so Time Left begins counting down when research starts.

- V2 stopped guest assignments no longer renew their leases through background heartbeats. Cancelled Swarm workers can expire for interrupted-outcome reconciliation, and replacing a stopped runner settles its cancelled assignments instead of restarting them.

- V2 Swarm Docker runner liveness checks request PID and command columns; Docker rejects a command-only process table, which left healthy runners unconfirmed and workers dispatching.

- V2 Swarm keeps placement pending when a guest manager health probe is deferred, instead of treating a stale runner enrollment as proof that it can accept work. Concurrent placements share the failed probe backoff rather than repeating the timeout for each worker. Manager outages are shown as transient placement issues without ending a guest lead turn.

- V2 stopped Swarm turns can close when cancelled dispatches never reached a runner, and can fence an expired in-process host assignment only when no host worker is running. Unconfirmed external processes remain outside Beale termination proof.

- V2 Swarm checks guest runner processes through the owning container or VM manager when a lease becomes uncertain. Powered-off VMs and stopped or removed containers provide termination proof for fenced restart; unavailable management commands keep the assignment unresolved and retry after a 30-second backoff.

- V2 Swarm resumes a local orchestrator after an interrupted, receipt-safe checkpoint on restart. Cancelled orchestrator workers whose guest leases expire are fenced and recorded as interrupted so an unfinished worker cannot hold the session open indefinitely.

- V2 Swarm passes the complete prepared session conversation to the orchestrator and shows its full bounded task in live subagent views; task metadata limits no longer remove research context.

- V2 Swarm gives new session orchestrators deterministic UUID identities, preventing Desktop from rejecting their startup stream events.

- V2 Swarm Stop commits a stopped turn when cancellation completes before the user-facing lead is dispatched.

- V2 Swarm automatically replaces a missing or outdated guest runner package from a verified local bundle, or rebuilds it from the trusted Beale source tree when native build tools are available. Package repair is serialized per target and retries blocked placements without using research workspace code.

- V2 Swarm detects containers whose processes definitively stopped, fences their old runner credentials and assignment leases, and relaunches them during dispatch or session reconciliation. Compute peer protocol 5 and guest launch protocol 2 require updating participating app servers and rebuilding guest packages together.

- V2 Hive rejects disabled members attempting to rejoin and commits introduction ownership with peer updates and inbound-token rotation. An idle guest whose launch may have succeeded retains its runtime receipt after its first reservation is released, preventing an unproven relaunch.

- V2 Swarm reconciliation isolates failures: one run, peer, assessor or continuation that cannot proceed no longer stops dispatch for other work or ends unrelated session turns. A guest launch that failed before any process started can be launched again; ambiguous launches are still never repeated. Guest workers finish a turn as interrupted on a final provider failure instead of holding a live lease, tool calls outside the argument bounds are rejected before they are checkpointed, and a tool name outside the assignment is answered to the model. A cancelled task assessor is no longer replaced; its task becomes Cancelled and can be requeued. Task artifacts stay listed after their worker continues from assessor feedback. Rebuild guest packages to include the shared-loop changes.

- V2 guest subagents accept bounded human-readable Swarm role names, preventing a rejected assignment from repeating indefinitely after placement.

- V2 app-server assigns valid segment indexes to commentary from assigned-compute turns, including Local Only and guest runners, preventing Desktop from dropping the stream while the turn continues.

- V2 Local Only runs Swarm main agents and subagents on the app-server host without guest packages or a proxy URL. Guest execution requires explicit VM/container selection; lead and child compute routes remain independent. Host workers retain durable receipts, tool review, cancellation, and artifact handling.

- Fixed app-server startup when a database retains receipts from the removed Swarms implementation. Swarm schema 2 uses a distinct lineage-receipt table and preserves existing lineage receipts during upgrade; older Swarms records remain untouched.

- V2 worker catalogs omit unsupported guest verifier execution while retaining supported feature tools. Queued assignments receive the same restriction; already dispatched contracts remain stable for replay.
- V2 Findings accepts successful guest tool receipts as durable, workspace-bound evidence across Security and other workspace modes. Host schema 6 adds evidence provenance; guest-runner schema 5 records admission timestamps. Legacy untimestamped receipts remain retained but cannot become new validation evidence.
- V2 Auto-Review accepts complete serialized inputs up to 512 KiB instead of 24 KB, preserving supplied scope and arguments. Larger requests fail closed and ask for smaller operations without reducing authorization scope.
- V2 Unix Bash discovery resolves executable files through `PATH`, fixing guest probe and enrollment failures when Bash is installed.
- V2 tool reviews reload recorded workspace scope and reject approvals invalidated before execution.
- V2 session-recovery schema 2 records idempotent operator acknowledgements for unknown tool outcomes. Protocol 3.23 exposes authenticated inspection and acknowledgement endpoints and a reattachment cursor; acknowledged turns close without repeating effects or treating unknown outcomes as evidence.

- V2 Windows tool subprocesses preserve `COMPUTERNAME`, which Hyper-V cmdlets require to resolve the local host. Guest credentials and provider secrets remain filtered from inherited environments.

- V2 VM execution uses existing running Hyper-V and Tart guests. Automatic VM cloning, booting, and cleanup are removed. Hive migrations 7 and 8 retire Can Run and VM scaling preferences while preserving registration, scope, usage, and legacy clone records. Existing VMs and partial exports are left for operator management; saved Hyper-V credentials support direct guest execution.

- V2 Fleet maintenance skips Docker capacity probes when no container allocation is queued, so an optional Docker daemon's absence does not log startup preparation errors. Queued container work still reports unavailable capacity.
- V2 Swarms initialize replacement Docker instances from the saved scan snapshot after retention cleanup, while preserving existing and restored private workspaces.
- V2 native subagents retry resource admission after losing an execution slot instead of becoming blocked on an unclaimed reservation; interrupted release recovery retains execution-binding checks.
- V2 Fleet placement cancellation interrupts export, restore, and Busy waits, durably fences pending intents, and leaves uncertain remote cleanup to maintenance without releasing protected source state early.
- V2 session and archive lists return the newest 1024 entries instead of failing once a host has more; sessions of removed workspaces and Swarm child sessions are filtered in one query before the limit, so the list no longer scans every Swarm document per row.
- V2 a turn that cannot save a replayable OpenAI context retires the previous one, and saved contexts above 2 MiB are dropped, so the next turn rebuilds from the trimmed text history instead of silently reusing a stale context.
- V2 model-readable turn files live in a per-session temporary directory capped at 256 MiB, removed when the session is archived and swept after 14 idle days; per-turn directories left by earlier builds are swept too. A restored archived session may find older result files gone; full outputs remain in tool details.
- V2 canceled automation runs are recorded with their saved session, transient storage errors no longer cancel a run, and a run that loses its claim stops and saves its activity instead of being dropped mid-tool.
- V2 a Swarm leader or session turn that hits a host failure after tools ran is saved with an interrupted answer and is not replayed.
- V2 stopping a turn between tool calls keeps the results of calls that already ran and marks the remaining calls as not run, so the saved context records what executed.
- V2 Quick Chat turns no longer block other chats or chat loading while waiting on the provider.
- V2 billed provider usage is kept for steps discarded by a stop or an empty-step retry and for turns that fail before saving, and counts in daily tracking totals. Host schema version 3 adds `unsaved_turn_model_usage`; databases opened by this build are not readable by earlier builds.
- V2 the Hyper-V inventory is queried only when a virtual machine is allowed to run commands, instead of on every turn.
- V2 Swarm handoffs follow one state machine. Only the destination deputy, or one of its workers holding routed custody, can complete a handoff; leaders and source deputies cannot, and same-profile (cross-deputy) handoffs always go through the leader.
- V2 when a child's turn ends or its recovery fails with unresolved handoffs, its parent receives a notice listing the blocked handoff IDs. Ending a scan keeps blocked handoffs blocked, so a follow-up after reopening retries them; pending and assigned handoffs are still canceled. Canceled handoffs leave the owner's unread input, and a resumed owner sees a custody notice.
- V2 a completed scan no longer stays open because of executions whose termination is unconfirmed; their environments stay protected until termination is confirmed. When unfinished executions fill the 64-slot capacity, maintenance stops restarting the scan until a slot frees, and coordinator finalization no longer ends a scan while another agent has unread mail or queued work.
- V2 messages that resume a stopped or recovery-blocked agent are exempt from the 1024-message mailbox limit, and notices from a recovery-blocked deputy's still-running children are also forwarded to the leader.
- V2 the handoff custody notice lists at most the 64 most recent retired handoffs, and an agent forwarding its own handoff no longer adds one, so long scans no longer outgrow the leader's prompt limit.
- V2 Swarm snapshots record each profile's concurrency limit (`ProfileSnapshot.max_concurrent`, optional) and spawn rejects past it with a typed rejection; earlier saved scans apply no profile limit. An independent reviewer accepts one handoff, only before its first run.
- V2 the custom Swarm template loader takes the first 64 valid `.json` files of at most 16 KiB after filtering other entries, and reads each file with a hard size bound.
- V2 Swarm children run beside their running parent whenever measured capacity admits both. A child waits for its parent's confirmed release only when it needs the parent's RAM; previously every child of a running parent stayed queued and was blocked after the 300-second admission wait.
- V2 ended scans reopen after one of their private environments has finished deletion. Deleted environment records are tombstones; only an in-progress deletion still blocks reopening. A reopened agent gets a fresh native or Docker environment instead of being blocked by its deleted one.
- V2 assigned workers end their round with the review-unavailable answer when Auto-Review cannot reach a decision after three gateway attempts, matching local sessions, instead of retrying into an execution failure. A worker whose round ended that way before any tool succeeded is queued again within its bounded recovery (with the same 15 s / 60 s backoff) rather than completing its assignment, so a review outage cannot end the scan. A host database failure during review is never recorded as an outage; the worker retries the request. `WorkerReviewResult` adds an optional `unavailable` flag; rebuild participating hosts together.
- V2 local Swarm agents back off (15 s, then 60 s) before retrying a failed turn, so a brief provider outage no longer exhausts bounded recovery within seconds and stops the hierarchy. A leader turn that ends with the review-unavailable answer after accepted tool activity now finishes normally instead of being treated as exhausted recovery that stops every subagent.
- V2 assigned worker conversations stay within the bounded worker checkpoint and inference documents. The oldest large tool outputs and tool-call arguments (including Anthropic `tool_use` inputs) are elided, never those of the round in progress, once a worker's conversation passes 640 KiB, and tool outputs over 64 KiB become an accepted artifact with a 32 KiB preview. Previously a worker that accumulated about 1 MiB of tool output failed with exhausted recovery.
- V2 assigned workers send canonical tool calls (Findings, Surfaces) for one gateway review against the arguments that execute, instead of a worker-side review followed by a second gateway review of rewritten arguments. Attachments are published before that review, so a denied call can leave unreferenced candidate artifacts.
- V2 assigned workers retry retryable leader failures for about four seconds (250 ms doubling to 2 s) instead of 750 ms, enough for a dropped request's handler to release its per-agent lock.
- V2 a storage fault while the gateway checks a worker's liveness during review or inference no longer answers 401, which workers treat as permanent revocation; only real authority failures stop the call.
- V2 a worker whose final answer was committed before a slow heartbeat or a process-observation error won the race is reconciled as completed, keeping the answer, instead of failed.
- V2 assigned artifact downloads fail instead of looping when the leader returns an empty chunk before the end, and the assigned Findings route uses the prepared turn's session identity.
- Protocol 2.51 adds session-detail handoff and per-profile metric projections from saved Swarm state, swarm tool summaries, and `POST /v1/sessions/{id}/swarm/stop`, which ends a Swarm scan with or without an attached request.
- V2 provider pacing keeps a waiting call's place when its ticket expired while the waiter was away (host suspend, partition, a slow allowance probe) instead of failing the call. `Reservation` adds an optional `expired` flag; explicit cancellations stay final.
- V2 queued usage that the accounting authority rejects (409) is quarantined with a warning (its charge stays counted locally) instead of failing every later call in the account group. A busy authority database now answers 503 so participants fall back to degraded pacing, and an unreachable authority costs one connection attempt per reconciliation pass rather than one per queued entry.
- V2 queued usage stays queued when the accounting authority answers with an authentication, routing, or decoding error (for example during token rotation or a version upgrade); only an evaluated rejection discards it.
- V2 paced scans warn when an automatic account group is paced on this host only while Fleet peers are configured, since other hosts using the same account keep their own allowance until an explicit accounting group is shared. The notice never fails the provider call.
- V2 accounting write failures after a provider call (busy database, failed usage persistence) no longer discard the billed result. Settlement is retried for about two seconds; a charge still unsaved is re-queued when the attempt is released and otherwise recovered as uncertain on the next start.
- V2 Docker preparation that fails before a container exists releases its reservation: when Docker confirms no container was created, the labeled volume and creation intent are removed and the allocation reconciles as never started. A create command that timed out is never taken as proof that no container exists. A cancel that wins the instance lock first now prevents the later preparation from creating a container.
- V2 Docker preparation runs on bounded side tasks (two at a time), so image pulls no longer stall reconciliation, cleanup, and other admissions. A prepared reservation gets a fresh 300-second launch window, recorded under the instance lock so expiry reconciliation cannot reclaim a just-prepared instance, and the leader allows up to 15 minutes for admitted work to finish preparing instead of counting it against the queue wait.
- V2 Fleet feasibility answers reuse a host capacity measurement up to 10 seconds old and the leader asks every destination at once within 10 seconds, so an offline host cannot use up the time of the others; a destination that does not answer is reported as unknown capacity rather than full. Unreadable `docker stats` rows from non-Beale containers no longer block admission.
- V2 cross-host exports reuse workspace, state, and image archives finished by an interrupted attempt, and remove the committed `beale-retained:` image once it is saved instead of leaking one per retry.
- V2 Swarm scheduling no longer closes with queued work stranded when a subagent's launch meets its instance lock while scheduler maintenance briefly holds it. The launch waits up to two seconds for the lock, and while launchable work remains the scheduler retries on its tick (up to ten minutes) instead of closing.
- V2 Swarm scheduling isolates subagent launch errors: a subagent that cannot start after three attempts is blocked and its parent notified (including an assignment it had already started), while its siblings keep running. Transient scheduling-pass errors retry on the next tick, and a Stop requested while scheduling failed is still applied and ends the scan. End scan sent while a scheduler is closing waits for it to close and then ends the scan, instead of reporting success for a scan that stays open. A completed leader no longer ends the scan while another agent still has unread mail or queued work.
- V2 a follow-up sent while the scheduler is closing after the leader's final answer waits for it to close and reopens the scan, instead of failing with a conflict.
- V2 app-server maintenance resumes open Swarm scans that have eligible queued work but no running scheduler, such as after a host restart with a suspended leader and recovered worker results. It skips archived scans, scans whose workspace was removed, and scans with an interrupted leader turn awaiting coordinator recovery; a scan whose previous resume launched nothing waits twice as long before the next one (1 to 30 minutes), and a resumed scheduler gives up on idle launches sooner. The `swarms` schema adds an indexed end flag (migration 3) so this sweep does not parse every scan document.
- V2 Stop and exhausted leader recovery no longer end a Swarm permanently. An operator follow-up resumes the leader once its execution has stopped, and a parent can resume a stopped child the same way. A follow-up that cannot be delivered leaves the ended scan and its retention deadlines unchanged instead of half-reopening it.
- V2 worker commands and verification runs that reach their time or output limit are ended and reported as failed results instead of stopping the worker. Linux worker commands run in their own process group when the worker runs under the subreaper supervisor or in a container, which prove that every descendant ended; any other Linux worker, and macOS workers, keep commands in the worker's group and end only the direct process at a limit.
- V2 local Swarm and artifact requests return typed rejection feedback (code and reason) instead of one generic message. An assigned worker reports an unknown or foreign artifact ID as a tool error and continues.
- V2 snapshot transfer hashes each blob once instead of re-hashing the whole snapshot for every chunk, and capture and private-copy setup no longer hold the host database lock while copying or hashing.
- V2 Docker workers reach a loopback leader through `host.docker.internal`. Native Linux engines map it to the bridge gateway, where the app-server serves only the scoped worker route.
- V2 text-only provider requests (such as Auto-Review) omit the `tools` field instead of sending an empty array that strict OpenAI-compatible endpoints reject.
- V2 handoffs now have transactional runtime ownership, forwarding, typed completion, recovery and cancellation. Canonical envelopes travel by ID without the smaller chat/task limit; fresh recipients can receive their handoff atomically at spawn. Protocol 2.49 adds the model/peer contract; rebuild Desktop and participating hosts/workers together.
- Swarm handoff reassignment retires former-owner execution input while preserving result notifications and saved context. Unrelated work no longer resumes explicitly blocked or executor-blocked handoffs; explicit recovery retries redeliver only eligible retained work.
- Swarm operator messages retain their exact visible text when mixed with handoff recovery or custody notices, including after reopen and worker reconciliation. Host schema 2 adds a separate model-input column so resumed inference retains that context without exposing it as user text; protocol 2.49 is unchanged.
- Terminal Swarm coordinator recovery now commits scan end and retention deadlines with transcript repair. Failed finalization stays pending; replay preserves reopened scans and live replacement generations.
- Successfully completed Swarms finalize retention before clearing coordinator recovery. Owner loss after a saved checkpoint and failed scan-end writes recover without repeating inference or replacing the saved answer.
- Swarm checkpoint exhaustion retains unsaved operator turns for background transcript recovery after the supervisor stops execution. Recovery completion requires a saved transcript and cannot stop a replacement generation.
- Swarm coordinator interruption preserves claimed operator follow-ups in existing sessions exactly once. A transcript binding commits with the completed turn, so recovery retains saved answers without duplicate user messages. The `swarm-local-workers` schema advances to 3; rebuild participating hosts/workers.

- V2 patch and test handoff references publish workspace-relative files and validate accepted artifact ownership and bytes, preserving the exact patch/test identities through independent assessment.

- V2 protocol 2.44 fixes shared-account pacing settlement for mixed scan targets, applies interrupted usage to degraded local debt atomically, retains reordered cancellation tombstones, and preserves host pricing and full local accounting history during authority handover. Rebuild participating hosts together.
- V2 accounting reconciliation preserves each scan's pacing debt and rejects incompatible account units before changing the ledger. Unpaced calls validate prices against acknowledged account units, including streamed usage and disconnected execution.
- V2 first-use accounting outages preserve completed and interrupted token usage with unknown cost until account units are established, preventing local prices from becoming charges in different units on reconnect.
- V2 unpaced research and supporting calls honor fresh exhausted shared-account allowance windows until reset, including after active pacing leases expire.
- V2 protocol 2.45 preserves account denomination independently of bounded handover history, retaining allowance-window checks and rejecting conflicting imported units. Rebuild participating hosts together.

- V2 reservation admission retries transient maintenance lock contention within its existing deadline. A waiting caller leaves live ownership intact on timeout or cancellation, and reloads execution binding before reusing a reservation.
- V2 leader publication-storage reservations remain protected while placement or restore is actively owned, including Busy retries beyond the initial reservation deadline. Normal maintenance reclaims expired unbound reservations after cancellation or owner loss, including after restart.
- V2 Stage 7 retries in-flight Fleet operations with a typed Busy response, allows fresh allocation after pre-creation configuration rejection, and deletes owned unfinished exports. Cross-host placement checks compatibility before committing its route, and cleanup continues past unavailable historical hosts. Protocol 2.42, `swarm-placement` schema 2, and the new version-1 archive ownership journal require updated participating hosts.
- V2 Stage 7 retains accepted Swarm work through temporary Fleet contention, fences late checkpoint receipts, and rejects configuration drift before preparation. Cross-host handoffs now persist export ownership, retry interrupted transfers, support return to previous hosts, and propagate retention to unclaimed remote allocations. Protocol 2.41 adds export cancellation; new version-1 placement-export and export-cancellation journals fence delayed requests. Rebuild participating hosts together.
- V2 default Docker workers reap orphaned child processes without stopping live children. Successful preflight retries restore readiness and clear stale failure reasons; `fleet-docker` schema version 3 fences readiness observations against newer attempts, preparations, and configuration changes.
- V2 retained Docker instances persist unavailable readiness for inspection, startup, and runtime-probe failures before workspace preparation. Successful retries clear the failure without releasing ownership before termination is confirmed.
- V2 Docker preparation recovery reloads locked instance state and preserves completed preparation. The `fleet-docker` schema version 2 journals readiness before image pulls and recovers interrupted or failed readiness writes. Restart termination checks survive short maintenance polls, and injected workers preserve the image's configured `PATH`.
- V2 background maintenance now recovers retained local Swarm checkpoints and publications after storage returns, without another user turn or host restart. The session router and scheduler share execution ownership.
- V2 Swarm session details reconstruct bounded recovery-history notices after reconnect or host reopen without exposing raw worker event payloads.

- V2 worker recovery spools explicitly release ownership locks before immediate resume, including when a concurrent child launch temporarily inherits the file descriptor.

- V2 worker lease renewals tolerate a backward host wall-clock step without extending previously granted authority. Unix artifact and plugin materialization reject filesystems that silently ignore requested permissions before publishing the destination.

- V2 Stage 4 verifies checkpoint bytes on replay/resume, rejects linked private workspace roots, preserves execution-attempt artifact provenance, and enforces managed artifact integrity across session types. Snapshot exclusions now cover merge-only Git paths and all host runtime subdirectories; transferred manifests materialize independently of entry order.
- V2 Surface record reads return content and its edit revision from one manifest snapshot, preventing concurrent edits from pairing old content with a newer revision.
- V2 assigned workers return durable feedback for malformed or unavailable tool calls before execution. Checkpoint retries preserve that feedback without repeating effects; uncertain command outcomes remain blocked for reconciliation.
- V2 Swarm resume reads provider context under the saved agent profile, matching how it is written. Ordinary sessions and sibling profiles cannot supply fallback context.

- V2 local Swarms preserve accepted tool results across provider recovery and deduplicate repeated provider calls within an execution. Full parent mailboxes no longer block lifecycle commits; recovery events remain ordered across agents. Workers inherit their deputy's saved stage instructions during execution and resume.
- V2 local Swarms retry checkpoint writes without repeating accepted tool actions, and keep client streams open during bounded provider recovery. Parent models receive complete typed handoffs; early follow-ups preserve original assignments, and multibyte completion summaries respect mailbox byte limits.
- V2 app-server now writes private, rotating host diagnostics with startup and failure details while retaining console output.
- V2 Swarm template catalogs reject definitions without worker profiles before selection, matching durable scan validation.
- The v2 Swarms storage foundation preserves completed null results, fences checkpoint and journal writes by execution attempt, revokes worker authority on scan end, and retains the correct deadline for late environment registration. Pacing reservation retries reconcile saved acknowledgements after ownership changes without admitting stale new work.
- Swarms schema 2 adds exclusive host-instance ownership across scans. Existing claims are backfilled transactionally; conflicting claims stop the upgrade without discarding state.
- The Swarms storage foundation rejects late live-instance reports for fenced/stopped attempts and preserves cleanup claims on duplicate stop confirmations. Trusted host journal recovery records uncertain or evidence-referenced outcomes after confirmed termination, with atomic audit events and replayable acknowledgements; worker authority remains revoked.
- Surface tools now identify unsupported type and locator combinations, and threat model edits can save a scenario while marking its map reviewed. Permission reviews use a concise, complete surface scope inventory so growing descriptions do not exhaust the review input. Transient provider body interruptions retry once before a session turn fails.
- V2 OpenAI subscription inference and permission reviews use the host Codex sign-in and Codex Responses backend. Model choices come from a local catalog, as in v1, so lookup no longer depends on OAuth refresh. API keys continue to use the public OpenAI API; existing Beale OAuth records are ignored and preserved.
- Graph subagents report missing scope details to their parent in their result; their prompt no longer asks them to use an unavailable parent-message tool. A failed turn save now logs the underlying storage error for diagnosis.
- Research Pipeline discovery instructions prioritize surface inventory and Candidate findings, while validation owns focused PoCs. Findings tools reject stage changes from the wrong top-level role.
- Excess provider reasoning summary parts no longer abort a research step. OpenAI subscription permission reviews use the active research model to avoid separate model access failures, and interrupted turns show the sanitized provider cause. Daybreak selection errors report the requested and selected programs.

#### Changed

- V2 ordinary sessions, the Swarm leader, and assigned Swarm workers run one shared agent loop (`beale-agent-loop`) for provider rounds, retries, tool-call bounds, call replay, Anthropic result batching, stop, yield, and saved endings. Worker checkpoints are written as version 3 and version 2 checkpoints still resume. No protocol or database migration is required.
- V2 assigned Swarm workers now follow the session rules for empty answers and long turns: an empty final answer fails the attempt (so host recovery retries it) instead of reporting an empty result, and a worker turn stops at the same 512 tool-activity safeguard as Swarm session turns.
- V2 Swarm scans run on a detached, event-driven scheduler. The leader and its subagents execute concurrently within the durable claim, capacity, and ownership gates, instead of one agent at a time. A submission to a running scan queues an operator message for the leader and attaches to the same live stream instead of returning Conflict; Stop through any attached stream stops the scan, and dropping a request no longer cancels it. One live-status publisher per scan replaces the per-request 250 ms poll, and a slow client can no longer hold back the leader. A running subagent whose branch is stopped is now stopped promptly, and a terminal leader keeps the scan open until running subagents are reconciled. Native allocation waits react to capacity changes instead of polling every 250 ms. No protocol or database migration is required; Desktop builds that never send while busy are unaffected.
- Protocol 2.50: `swarm_message_parent` handoffs are drafts. Agents supply the destination profile, task, scope, evidence, and payload; the host fills in the envelope ID, source, parent, profile revision, and saved route and returns `handoff_id`. Leaders use Swarm coordination tools without model review; their research calls stay under the coordinator-only rule. Rebuild Desktop and participating app-servers and workers together.
- Protocol 2.29 names the Windows base command tool `powershell`; update connected desktops and app-servers together. Existing stock Windows system prompts upgrade automatically; edited prompts receive runtime shell guidance. No database migration is required.
- V2 Goal Mode, Fleet, and Tracking crates move into the app-server harness and remain compiled without default Cargo features. Host routes and sessions ignore their legacy Feature enablement and scope. Fleet and Tracking remain authenticated; Goal Mode adds `goal_status` only to active goal turns. No database migration is required.
- V2 Findings validation evidence must now come from a successful `read`, `bash`, or verified `findings_verify` call made after the Candidate was recorded and, in Research Pipelines, by the Validation role or its subagents. Completion records a SHA-256 digest of each cited result, and saved tool calls record their completion time and agent role for the binding.
- V2 host storage is owner-scoped. `beale-storage` keeps only host tables; Findings, Fleet, Tracking, Goal Mode, and Graphs own their tables, apply their own migrations at host start, and are absent from builds without the feature. Feature rows saved with a turn commit through turn extensions in the same transaction, and peer graph turns record their role on the host turn. Migration: this is a clean cut with no upgrade path; the app-server refuses a `state.sqlite` from an earlier v2 development build and leaves it unchanged, so move it aside or delete it before starting.
- V2 native features export one `beale-feature-api` descriptor (identity, guidance, tool names, review policy, and subagent availability). The host feature catalog, session extension catalog, subagent tool lists, and Auto-Review policy read these descriptors instead of restating per-feature details. Existing feature constants remain for clients.
- V2 session turns run in a separate engine module that reports typed turn errors; routes, automations, and peer graph orchestration map them at their own boundaries. Request validation and extension assembly are separate engine phases. Client-visible messages and status codes are unchanged.
- V2 main, peer, and subagent tool calls now share one dispatch path for Auto-Review, availability, execution, and redaction. Subagents serialize mutating calls as before; an unavailable tool reports `unavailable to this agent`. Research Pipeline finding tools are listed and enforced from one role table.
- Protocol 2.21 streams typed per-call usage deltas for live session telemetry. Rebuild the host and desktop together.
- Protocol 2.20 adds an authenticated streamed-turn Stop route and turn ID header. Stopping interrupts an in-flight provider call, saves the turn, and pauses an active goal; clients must rebuild with the host.
- SQLite schema 47 persists provider context by peer graph role. OpenAI Responses tools explicitly use non-strict argument schemas so optional fields remain optional; the host still validates tool inputs. Beale's Windows shell enables Git long paths for its child process without changing the user's Git configuration.
- Protocol 2.19 exposes graph agent and handoff state plus agent lifecycle events. SQLite schema 46 persists independent peer turns and handoff work, recovers abandoned work, and preserves legacy shared-turn graph sessions.
- Protocol 2.18 tags graph activity with its top-level role and streams a bounded tool detail page for live inspection. SQLite schema 45 adds role columns to tool, reasoning, and commentary rows; existing rows migrate as `main`.

- New Findings screening completions require root cause, complete attack-path reachability details, and integer impact/reachability scores from 0 to 100. Revising either context reopens screening. Protocol 2.17 includes scores in finding summaries; existing completions and history remain readable without a database migration, with missing scores left unrated.

- Streamlined the v2 system prompt around four base tools and file-based workspace and extension guidance. Removed duplicate runtime instructions and inline extension catalogs; subagents receive catalogs limited to their available features. Prior unchanged stock prompts upgrade automatically while custom edits are preserved.

- Moved v2 `webfetch` from the base tools into the optional Webfetch feature with one tool, disabled by default and configurable per workspace. Main agents and Graphs subagents retain reviewed web search and page retrieval when enabled. Base tools are now `read`, `write`, `edit`, and `bash`; unchanged stock prompts upgrade automatically. No database migration is required.

- Removed the v2 `tool_result_page`, `load_plugin_or_feature`, and `get_scope` base tools. Large results now include readable temporary files, enabled extensions expose tools immediately with file-based guidance, and agents read optional `AGENTS.md` plus generated `RULES.md`. Existing workspace rules are backfilled without a schema migration; only an unchanged stock `SYSTEM.md` is automatically upgraded. Desktop tool-output paging remains available.

- Protocol 2.16 includes session-scoped model/role token and cache aggregates plus main/subagent activity samples in session detail, including turns outside the recent transcript. Existing storage is reused without a migration; rebuild and restart host and desktop together.

- Protocol 2.14 adds cache-read, cache-covered input, and measured-call aggregates to Tracking history using existing persisted columns. No database migration is needed; rebuild and restart the host with the updated desktop.

- Protocol v1.57 adds cumulative session usage snapshots at five-minute active-work intervals. SQLite schema 34 stores per-call work offsets; older calls are placed at their completed-turn boundary.
- Protocol v1.56 adds all-session model token and measured cache totals to session detail. SQLite schema 33 preserves nullable cache-read counts per call; existing calls retain unknown cache telemetry.
- Protocol v1.55 adds a session's cumulative completed-turn duration and campaign-activity flag to session detail, plus a stream event when graph subagents are scheduled. The aggregates include older turns outside the recent transcript window.
- OpenAI API-key inference and session tool turns use the public Responses WebSocket with `store: false`; same-connection tool rounds use response IDs and a failed send or missing response ID triggers host-held context replay. Requests enable server-side compaction and group public API tools in a namespace.

#### Fixed

- OpenAI subscription turns now use a current Codex ChatGPT sign-in when available, so the Codex Responses endpoint honors the requested Daybreak program. The host verifies the provider-selected program and fails a turn on a downgrade instead of silently treating Standard as Daybreak.
- Reassembled streamed OpenAI output items by their output index and retained completed tool calls when the terminal response carried an empty output array, preventing reasoning-only turns caused by dropped tool items.
- Excluded OpenAI models that require Daybreak Red from the Blue-mode model catalog and refreshed desktop model choices after changing Daybreak Mode. A blocked session turn now explains the required mode instead of showing a generic provider error.
- Show safe provider failure codes and actionable subscription, access, rate-limit, and incomplete-response errors in streamed v2 session turns instead of a generic failure. Handle Responses stream error events, including failures after reasoning has begun.

#### Added

- Simple Orchestra now runs Scout, Reviewer, and Prover subagents through a manager-controlled delegation tool. Batches use saved role models and concurrency limits, fresh contexts, reviewed base tools, paginated results, and session-retained tool activity. The main agent keeps the final response.
- Protocol v1.47 adds per-role Max Concurrent values to graph session requests and details and limits Simple Orchestra's main role to one model and a fixed concurrency maximum of 1. SQLite schema 26 stores the graph configuration atomically with the first turn; existing graph selections retain their ID and model choices. Graphs starts disabled and checks workspace scope.
- SQLite schema 24 stores OpenAI session replay context, including encrypted reasoning and compaction items, atomically with completed turns.
- Protocol v1.44 adds automation run status to authenticated listing. SQLite schema 23 stores saved run options and occurrence history; existing jobs keep their schedule with default effort and Goal Mode options. The app-server executes due jobs in separate sessions, recovers interrupted runs, and skips older missed occurrences. Rebuild clients and hosts together.
- Authenticated VM settings updates return host-saved workspace scope and Can Run in inventory. Can Run defaults off; rebuild connected clients and hosts together.
- Protocol v1.41 adds authenticated, read-only Hyper-V VM inventory on Windows hosts; other hosts return an empty inventory. Rebuild connected desktops and app-servers together.
- Added a Windows notification-area icon for the v2 app-server using the Beale logo, with running status and a graceful Exit action.
- Added protocol v1.35 workspace scope fields and authenticated Plugin and Feature scope updates; SQLite schema 16 persists selections and keeps a restricted scope restricted when a workspace is removed. Goal Mode checks its scope before starting or resuming and pauses active goals outside it.
- Added v1.34 Plugin tool counts and host-owned MCP launch and discovery for installed bundled and locally supplied packages; uninstall stops active stdio servers.
- Added v1.33 feature catalog tool counts for optional model-facing tools.
- Added an authenticated v1.32 feature-details route with Goal Mode's reusable system-prompt extension text.
- Added prompt-extension capability metadata to the v1.31 feature catalog; Goal Mode supplies the existing conditional system-prompt section.
- Added authenticated v1.30 feature listing and enablement routes; SQLite schema 15 persists feature state and defaults Goal Mode to disabled.
- Added protocol v1.28 Goal Mode request, status, and intermediate-turn events; SQLite schema 13 stores goal state and marks internal continuation prompts without showing them as user messages.
- Added protocol v1.27 session and archive summaries with the last-message timestamp. SQLite schema 12 initializes existing sessions from creation time and updates the timestamp after saved turns.
- Added protocol v1.26 plugin summaries with MCP server counts and an authenticated, on-demand bundled manifest read.
- Added protocol v1.25 official CLI subscription status and session routes for Anthropic and Z.ai, keeping subscription credentials in their own applications and Beale tool execution in the Rust harness.
- Added protocol v1.24 provider IDs and authenticated custom-provider registration. Anthropic Messages, Z.ai and OpenRouter chat completions, and custom OpenAI-compatible APIs now support streamed turns and base tools; custom keys remain host-only.
- Added authenticated, idempotent bundled plugin uninstallation in protocol v1.23.
- Added `beale-extender` with authenticated bundled plugin listing and idempotent installation in protocol v1.22; SQLite schema 11 records installed packages without activating their components.
- Added protocol v1.21 rule creation and host SQLite schema 10 for ordered custom Auto-Review and Guardian rules, limited to 16 total rules.
- Added protocol v1.20 rule-name updates and host SQLite schema 9; existing saved rule settings migrate with their default names intact.
- Added protocol v1.19 permission rule operations and SQLite schema 8 for host-owned Auto-Review and Guardian settings. Read, write, edit, and Bash calls receive small-model review and optional lead-model review after a denial; review failures deny the call.
- Added protocol v1.18 archive listing, workspace session restoration, and saved Quick Chat detail retrieval.
- Added protocol v1.17 with an authenticated session archive operation. Host SQLite schema 7 records archive state, migrates saved Quick Chats into the archive, and excludes archived sessions from workspace lists.
- Added protocol v1.16 with an optional Quick Chat workspace binding and host SQLite schema 6 for its saved identity.
- Added protocol v1.15 with authenticated Quick Chat turns using host-selected provider defaults and a workspace-independent saved transcript.
- Added an authenticated, cached v1.14 protobuf usage snapshot endpoint; host-only probes read Codex and xAI subscription windows without sending credentials to clients.
- Added protocol v1.13 with a typed reasoning-effort field on session turns; OpenAI Responses requests now use it alongside summary opt-in.
- Added the framed HTTP session turn stream in protocol v1.12 and stored turn durations and intermediate assistant text in host SQLite schema 5.
- Added bounded reasoning summaries to the v2 session contract (v1.11) and host SQLite schema 3, preserving their placement among tool calls.
- Added v2 `read`, `write`, `edit`, and `bash` provider tools with bounded result paging and lazy client detail. Host SQLite schema 1 migrates to 2; the client protocol moves to v1.10.
- Added a host-owned `SYSTEM.md` for v2 sessions, initialized once and read for each turn; runtime additions use plain Markdown without template variables.
- Added a v2 host-owned SQLite database for workspace registration, sessions, and provider settings. Earlier v2 workspace, session, and provider setting files are not imported; credential secrets remain in protected host files.
- Added v1.6 authenticated workspace create/list operations, a host-owned workspace registry, and an initial schema-v3 workspace layout with user-created scope surfaces and rules.
- Added v1.7 authenticated workspace details reads for saved scope surfaces, rules, and guidance.
- Added v1.8 separate Campaign, Foundation, Surfaces, and Rules contracts, with independent revisions and scoped update routes for editable sections.
- Added v1.9 authenticated session list, detail, and submit-turn contracts with local completed-turn persistence and provider-backed text responses.
- Started the v2 Rust app-server workspace with a loopback host, versioned protobuf health contract, and host-only OpenAI and xAI API-key and subscription provider paths.
- Gave the v2 app-server and desktop a shared loopback address for local development, with non-loopback bindings rejected.
- Added v1.1 local provider credential operations with a private control token; API keys use current-user DPAPI protection on Windows and private host files on other systems.
- Added v1.2 local model catalog and default-selection operations, with host-side validation against available models and per-method persistence.
- Added v1.3 lead provider status and selection, stored by the app-server and reassigned when its last credential is removed.
- Added v1.4 source priority status and selection per provider, defaulting to Subscription and storing explicit API Key choices on the host.
- Added v1.5 local OpenAI Daybreak Mode status and selection, with Blue as the host default and Red persisted in the private host directory.

#### Changed

- Added protocol v1.29 Goal Mode limits and accumulated work time; SQLite schema 14 migrates saved goals to unlimited defaults and the harness uses a bounded recent context window for long-running goals.
- Preferred GPT-5.6 Sol for new v2 OpenAI lead-model defaults when the account offers it; saved model choices remain in place.
- Sent a model-aware Daybreak cyber access marker on every v2 OpenAI Responses request, using the host's Blue or Red setting and rejecting models known to require Red approval under Blue.
- Moved v2 workspace and session routes and storage from `beale-core` into the `beale-workspaces` and `beale-sessions` crates; `beale-core` now composes their routers.
- Added the client version header required for xAI subscription inference through the Grok CLI proxy.
- Replaced dashes with spaces in OpenAI model display names returned by the v2 app-server; model IDs are unchanged.
- Research Track selection now weighs assessed impact, reachability, and deployment exposure before surface signals. Discovery and investigator guidance keep ordinary reachability observations out of verified security findings.
- Research Track Investigators now pick up unresolved security Leads that existed before the current epoch while keeping newly created Leads with discovery. Within one rating, observed and reproduced Findings retain priority; existing databases add the epoch cutoff record automatically.
- Automatic Research Track investigation now orders candidates by qualitative rating before maturity and leaves low and informational claims for deliberate follow-up instead of assigning worker slots to their verification.
- A paused Research Track can resume with a revised set of ready targets without resetting its pass or surface progress.
- Research Track routes reportable verified claims with stale reproduction or review provenance to Investigators, then routes stale proof packets back to Triagers before reporting.
- Research Track discovery and Reviewers stop standalone proof work when a claim is downrated to low or informational without a credible program-level impact path.

## 0.9.6

### Beale

#### Added

- Research Track findings support Primitive and Chain classifications with durable component links, reportability decisions, and accepted portable PoC packets.
- Verified reportable findings can enter triage only after a successful reproduction replay in a distinct environment; security reports reuse the accepted packet.

#### Changed

- Surface foundations can record a cited component-level scope assessment; Breakdown shows the decision and any inherited exclusion.
- Active Research Track worker cards use live subagent activity while track status catches up and appear beside remote track sessions.
- Session steering now has a cow icon beside context usage that lists active steering messages and lets users remove them from future guidance.
- Research Track workers may each spawn one child subagent, including a fresh independent Reviewer; their children cannot delegate further.
- The session sidebar groups active Research Track workers by role, showing their current findings in one card with separators and a shared queued-findings action.
- Campaign sidebar Leads and Findings preview five entries each and reveal the remaining entries on demand.
- Research Track discovery prioritizes recorded high-value surfaces, keeps productive engagements, and cools evidence-free components without stopping the track.
- Research Track rotates a productive engagement to another ready resource after three consecutive epochs, favoring less worked resource kinds among equally valuable alternatives. Existing tracks carry forward their prior same-surface streak on upgrade.
- Track sessions start eligible investigation, chain analysis, triage, and reporting subagents from durable finding queues; empty queues start no downstream workers.
- Active Research Track workers appear beneath the session summary with their role, current finding, and a header link to a dialog listing eligible queued findings.
- Research prompt generation no longer carries suggestion category labels or category-specific instructions into the context given to a live agent; categories remain available when generating suggestions.
- The app-server selector sits beside the sidebar title with a muted computer icon and text; its menu opens below the selector.
- Research Track cancellation uses a trash icon and confirmation dialog. The session control pauses an active track for later resumption.
- Cyber safeguard recovery markers use the same regular-weight text size as context compaction and epoch markers and read “Recovering from Cyber Safeguard.”
- Inter-agent session message headers use the “Collaboration” label.
- Inter-agent session messages have no divider between the header and message body.
- Follow-up tasks use the same session message layout as inter-agent messages, with a “Follow-Up” header label.
- Threat model diagrams show the diagram name and Threat Model label without a divider. Surface details keep a bordered card; session diagrams use an open layout with the graph icon on the left.
- Session threat model diagrams appear immediately without a synthetic tool line above the card.
- Diagram card titles capitalize each word while preserving existing uppercase letters.
- Session diagrams and inter-agent messages have no outer border and align their icons, headers, and bodies with the session icon gutter.
- Starting or resuming a Research Track opens its session immediately while the app server prepares the session. Track startup scans prioritize the selected workspace.
- Finding revision and research track checkpoint tool activity use descriptive labels.
- Fleet now groups app servers, browser targets, and VM targets, with tabs for each workspace and all workspaces. App-server, browser, and VM settings open in dialogs; workspaces no longer show a Targets tab.

#### Fixed

- Research Track worker status shows only subagents that have spawned and remain active; completed worker cards disappear before the epoch ends.
- macOS editor controls use the VS Code application bundle icon instead of falling back to a generic code symbol.
- Research Track worker cards follow all session subagent lifecycle events and disappear when their assigned worker finishes, even while the epoch continues.
- Research Track sessions accept independently spawned Prover and Reviewer roles on configured collaborator routes.
- Switching between subagent transcripts shows their stored history immediately and animates only messages that arrive afterward.
- Automatic Research Track workers start after the Pi subagent runner is initialized; failed starts no longer leave empty agent entries or silently consume finding assignments. Existing worker reservations from the affected runtime are reset once so their findings can be retried.
- Research Tracks tolerate VM address reuse by pinning managed clone host keys to clone identity, including on hosts without an existing Tart known-hosts file. Changed host keys pause promptly and show a pause marker after a failed epoch launch.
- Manual resizing of the session summary sidebar no longer fights automatic width expansion; its minimum width remains enforced.
- Triage metadata changes no longer invalidate earlier independent verification evidence.

### app-server

#### Added

- V2 Swarms automatically allocate selected Fleet Docker environments with host-atomic RAM/storage reservations, deputy yield/resume, verified cross-host filesystem handoffs, and no local fallback. Protocol 2.40 adds destination and retention settings; update host and desktop together.
- V2 retained environments support seven-day ended-scan expiry, Keep, protected Delete now, and separately confirmed pending-output discard. Durable allocation, cancellation, lifecycle, and deletion journals preserve publication recovery across restart; published evidence remains independent.

- Track epoch scheduling reserves claim-specific downstream worker assignments and releases them when a session ends or fails to launch.
- Repository scan exposes bounded Opengrep structural patterns and local rules, with candidate match context, dataflow locations, and scan errors; literal repository search remains available.

#### Changed

- Research Tracks check component applicability before investigation and exclude assessed nonapplicable surfaces and descendants from future selection.
- Steering removal is persisted with the session and applied to resumed workers and future research reminders.
- Research Track status includes active worker assignments and eligible queued findings for the session sidebar.
- Literal repository search uses bundled ripgrep with bounded streamed results, includes untracked nonignored source files, and respects hidden-file and repository ignore rules by default.

#### Fixed

- Repository source tools recognize configured managed checkout stores on Windows while continuing to exclude other runtime data.
- Repository source tools accept managed checkouts beneath Beale data directories, including configured repository stores, while excluding unrelated runtime data.

## 0.9.5

### Beale

#### Added

- Session summaries count surfaces created, focused, or updated during that session and open a session-scoped surface hierarchy with the existing surface details view.
- Surface threat model diagrams can be expanded into a window-sized dialog with zoom and drag controls from the sidebar.
- Successful surface threat model diagram updates appear in the live session transcript and open the same inspection dialog when clicked.
- Surface Recon tracks general research assets with Untouched, In Progress, and Complete states. Existing surface foundations load with an empty asset list.
- New memories and claims persist a nullable surface association in the global database. Model tools default it to the agent's current surface and allow an explicit surface ID. Existing records migrate with no association.

#### Changed

- Surface Breakdown now plots five grounded 1–10 priority factors in a pentagon. Research Track scheduling uses scored factors when available; existing track rows migrate without scores and retain the prior impact heuristic until assessed.
- Inter-agent messages in session transcripts use a flat style with a mail icon and appear only for the lead or subagent participating in the exchange. Broadcast room messages remain visible to room members.
- Research Track progress shows each surface's base priority score and its actionability, impact, testable path, validation, and stalled-work adjustments.
- Session threat model diagrams show a tool line identifying whether the agent created or updated the diagram for its surface.
- Research track epochs end with a brief handoff and show a Resolving Epoch marker in the session transcript.
- Surface model tools now use compact get and update results plus Breakdown, Recon, Analysis, Threat Model, and Resources lookups. The view lookups include linked leads, findings, typed memories, and saved resource prior art; `surface.search` searches the full surface map and is preferred over paged listing for targeted discovery.
- Surface tools can read up to five selected views of one surface in a single `surface.views` call, with the same linked records as the individual lookups.
- Agent Feedback sits inside the session input controls beside context usage instead of taking a separate row.
- Session threat model diagrams fill the transcript width and grow with their content, with a circular expand control instead of a preview card.
- Session inter-agent messages appear immediately and show up to four lines by default, with Show more and Show less controls for longer messages.
- Session summary memory-type counts start collapsed behind a Show more control and slide open or closed when toggled.
- Surface progress reaches 100% after a recorded threat-model review when no assigned leads remain active and no assigned findings await verification or a blocker. Refuted, verified, report-ready, and disclosed claims no longer block progress; new claims can lower it again. Existing threat-model notes count as prior review, while legacy mapping flags remain stored without controlling progress.
- Surface threat models store Mermaid diagrams and Security Objectives, Risks, and Assumptions lists. The sidebar shows surface-linked Invariant, Sink, and Mitigation memories, and retains older freeform notes as earlier context. Existing Risk Impact and other legacy notes remain readable.
- Surface Threat Model lists use full-width bordered pills, with detail arrows for linked memories and no diagram heading.
- Surface Recon assets display as flat, bordered pills with their status labels.
- Finding and memory detail sidenavs use one divider below their view tabs and consistent gaps between content sections.
- Surface first-touch attribution shows the provider icon and model display name when available.
- Workspace Resources now live under Surfaces. A resource-type row filters the map and adds resources; root surface details expose the resource form, checkout state, and saved prior art. Out-of-scope resources remain visible for management but are excluded from research tracks.
- Surface details use Breakdown, Recon, Analysis, Threat Model, and a conditional Resources tab. Recon holds a full discovery note, structured technology mapping, and individual advisory history with impact; Analysis lists findings and trajectories assigned to the surface or its child components, with findings needing resolution shown below Findings. Existing Bug History notes remain readable. The History and Hierarchy views have been removed.
- Surface Breakdown omits coverage prose and the Open Questions and Related Components lists. Recon shows saved proposal findings assigned to the surface as its Leads list; older coverage notes remain stored.
- Surface maps now describe concrete component hierarchies. Foundation notes can be partial, and research track checkpoints no longer require a fixed number of attacker paths or evidence updates for completion; cited claims and evidence still receive validation.

#### Fixed

- Subagents left unresolved by an earlier Track attempt no longer appear active in later attempts; legacy activity is attributed to its original attempt.
- Model streams that stop producing events now fail after a bounded idle period, allowing stalled subagents to reach a terminal state.
- Session threat model tool lines type into the transcript before their diagrams appear.
- Threat model diagrams with Mermaid-generated HTML line breaks now load as SVG images in session and surface views; image decode failures show the diagram source instead of a broken image icon.
- The workspace Surfaces hierarchy now fills the main content area, fades at its top and bottom edges, and reveals its scrollbar on hover or scroll. Selecting a surface opens a right sidebar with a circular back control, component title, inline status, first-touch model attribution, last-update time, and sections for its recorded context and state. Older app-server responses without a model show Unknown for recorded touches.
- Surface cards have a transparent unfilled background, progress shading, and 1px outlines matching the hierarchy links. They show up to three regular-weight name lines and mark blockers with an orange warning icon. Cards and the detail sidebar omit visible percentage labels and inferred type labels.
- Workspace resource cards no longer show incomplete per-resource research counts or recency, and repository clone status reflects existing local Git checkouts, including managed checkouts created outside the resource clone button.
- Custom OpenAI-compatible providers can opt into reasoning controls and persist their effort selection. DeepSeek model IDs use explicit thinking toggles and preserve reasoning content for tool calls.
- Desktop dev mode rebuilds the shared runtime and app-server after source updates, preventing stale protocol output from blocking startup.
- Packaged Desktop builds load the renderer and preload from the app root after the main process is split into a chunk, so the window opens after an update.

### app-server

#### Added

- Protocol v1.39 adds authenticated Fleet browser settings and returns enabled state and workspace scope with browser inventory. SQLite schema 19 persists those settings and migrates existing hosts with browsers enabled for all workspaces.

#### Changed

- App-server prompt expansion omits suggestion category metadata and earlier session prompts from the added research context.
- Research Track depth scheduling now gives plausible high-impact open claims earlier proof work than low-impact claims, while retaining target-availability penalties and evidence-based actionability. Epoch instructions explicitly compare unauthorized effects and reachability before advancing a claim.
- Research Track epochs retain compatible model context between attempts by default and add only bounded new context to resumed attempts. At each transition, the host reviews the prior capture and context signals, starts fresh when the capture is unavailable or context remains crowded, and marks the current assignment as authoritative.
- Research Track epochs now distinguish breadth from depth, prioritize actionable open leads and findings during depth work, and prompt a complementary collaborator when collaboration is enabled. Periodic breadth rotation remains in place.
- Research Track actionability gains require new source evidence on a cited finding or memory, or a completed runbook result from the active epoch. Record edits and report citations remain valid context but do not raise priority.
- Child surfaces record their creating session. Existing surface rows migrate with no creation attribution, and session surface maps include creation, focus, and update activity.
- Research track checkpoints now explain the required workspace record reference format, report invalid references clearly, and include attacker-path references without requiring duplicate checkpoint entries.
- Successful surface diagram updates now carry an explicit session event marker so the live transcript can render the diagram from the recorded tool observation.

#### Fixed

- Fleet model broker requests now expire on both the guest and primary, so interrupted connections and stalled providers cannot keep worker sessions active indefinitely.
- Stored research-profile resolution retries brief SQLite read contention when a session starts.
- Recovered host shell utilities retain standard POSIX paths during login-shell startup, preventing profile errors from appearing in otherwise successful tool results.
- Host shell calls to `ipsw` recover through a pinned, checksum-verified local binary when the utility is absent. Packaged Desktop runtimes include the installer architecture's binary and its license; source checkouts provision it on first use.
- Missing host `jq` and `fd` commands recover through pinned, checksum-verified binaries. Desktop packages include matching executables and licenses; source checkouts provision them on first use.
- Missing host `opengrep` commands recover through a pinned, checksum-verified binary. Desktop packages include the matching executable and license; source checkouts provision them on first use.
- Shell commands that need `rg` use the bundled local ripgrep when the host lacks it. Direct calls retry internally, and compound shell commands receive the bundled tool before execution.
- Complementary subagents no longer receive or mutate the lead-only Research Track checkpoint tool. Recent canonical session activity prevents startup recovery from falsely orphaning a long-running epoch.

## 0.9.4

### Beale

#### Fixed

- Installed Windows builds now launch the app-server tray host from the bundled runtime.
- Desktop updates show a regular-weight pill control labeled **Restart Now** and stop the app-server restart supervisor before installation.

## 0.9.3

### Beale

#### Changed

- beale.ai now has a 29-page product handbook covering current Desktop, app-server, and iOS companion behavior. The iOS guide states that no App Store download is available.
- beale.ai now leads with the latest signed macOS and Windows desktop downloads, while keeping source installation available. The WordPress plugin resolves versioned installer assets from the latest published GitHub Release.

#### Removed

- Removed the animated aurora layers from active session backgrounds. The session heat gradient and color transitions remain.

## 0.9.2

### Beale

#### Fixed

- Windows NSIS installers use a GitHub-safe filename that matches the generated update feed, correcting the Windows update URL published in 0.9.1. Packaging checks release filenames, feed URLs, sizes, and SHA-512 hashes before upload.
- Release checks reject oversized GitHub Release notes before tagging. A concise reviewed notes file can be used when the numbered changelog section is too long.

## 0.9.1

### Beale

#### Added

- Added a macOS and Windows source installer that builds the `release` branch locally and creates a desktop launcher.
- Installed builds check GitHub Releases for new versions and show an **Update to X.Y.Z** header button. Beale downloads only on request, and **Restart to update** first stops the local app-server, waiting while research sessions are active.
- `pnpm package:desktop` builds macOS and Windows installers that bundle the app-server runtime and run it with Beale's Electron binary, and a tag-triggered Release workflow publishes them after environment approval.
- Provider settings can connect multiple custom OpenAI Chat Completions endpoints, fetch their available models, choose Lead and small models, and keep optional API keys in Beale Safe Storage.

#### Changed

- Installer staging now uses the reviewed dependency lockfile. The release workflow verifies the tag on macOS and Windows before requesting signing approval, requires signed installers, and checks signatures and macOS notarization before publishing.
- The release workflow can publish macOS alone while Windows signing is disabled; incomplete enabled Windows configuration fails the release.
- Windows release packaging uses Azure Artifact Signing with GitHub OIDC instead of exported certificate keys. It verifies the signed app and installer publisher and timestamps before publishing.

- Track progress lists retained attacker paths and outcomes, and shows automatic pause reasons directly.
- Active sessions animate overlapping aurora ribbons through the window's profile-colored heat gradient; reduced-motion settings keep them still.
- The active session stop icon makes a brief quarter turn followed by a longer pause to indicate ongoing work.
- Model labels retain GPT and Claude family prefixes and collapse repeated DeepSeek prefixes.
- The session model selector uses a roomier raised menu styled alongside the Collaboration menu.
- The session Collaboration control opens an anchored menu above the composer and uses singular wording for one collaborator.
- Session transcripts consistently call the root agent Lead in message routes and navigation.
- Inter-agent transcript messages now show a connected, muted header with sender, recipient, and message type above a rounded message body.
- Session collaboration rows now distinguish agent messages, follow-up tasks, and room messages, and show readable sender and recipient names when recorded.
- Session tool activity labels use action verbs and include available surface, feature, plugin, resource, and reference names.
- Following a live session transcript now slides existing content upward as new items and lines arrive.
- New session transcript messages reveal character by character on macOS and word by word on Windows, with their icons growing into place. Existing history and reduced-motion views render immediately.

#### Fixed

- Windows Desktop releases now pass cross-platform verification; local file links with drive letters open correctly, and editor icon discovery uses macOS paths consistently.
- Provider cybersecurity safeguard retries in canonical app-server sessions now appear as session markers, including after reopening the session.
- Aurora ribbons darken the window background in dark themes and lighten it in light themes to preserve text contrast.
- The session context usage tooltip has a larger hover target while the circle stays in place.
- Legacy messages to Lead recover the subagent sender name when a matching message tool request is available.
- Inter-agent messages and collaboration packets remain visible in root and participant session transcripts, with sender and recipient labels.
- Memory save activity in session transcripts includes the memory title when available.
- File edit activity in session transcripts names the edited path.
- Reasoning summaries remain visible in session transcripts when commentary from the same response arrives.
- The live session scrollbar appears for user scrolling without flashing during automatic transcript following.
- Completed reasoning summaries remain visible when later summaries reuse the same response item identifier.
- Streamed reasoning summaries render opening bold emphasis without briefly showing raw Markdown asterisks.
- Finding details opened from the workspace keep the Campaign view tab visible and return to its list when leaving the finding.
- Provider usage icons now use a circular hover background, and their hover details show remaining limits without duplicate progress bars.
- The session summary sidebar grows within the available window width to keep its left labels readable as counts and usage change.
- Restored Leads in the session and workspace summary sidebars and in the detailed Campaign list, filters, and claim navigation.
- Running track sessions keep their active transcript, feedback state, and sidebar spinner across terminal epoch updates and deferred rendering.
- Closing the Default browser context now offers the same confirmation as named contexts and can remove its saved context and site data. An empty context list survives restart; opening Browser recreates Default on demand.
- Session and workspace memory summaries exclude Rejected records from totals and per-type counts, including when profile metadata is unavailable.
- Stopping a running research track session now ends the current epoch while the track continues; Pause still pauses the track. The track controls show paused state explicitly.

#### Security

- Release actions use fixed commit references. macOS packaging checks the expected signing team and the app inside the DMG and ZIP; publication checks artifact digests and requires a second protected-environment approval.
- Tag-triggered release jobs use the fixed checkout version that preserves annotated tags for release validation.
- Workspace publication replaces known host paths even when nested JSON has escaped Windows separators, keeping those paths out of exported execution evidence.

#### Changed

- Set the coordinated Beale, app-server, and research-runtime release candidate version to 0.9.0. Shared runtime and Desktop handshakes report the same version.
- Added a fast pull-request gate and a manual and tag-triggered macOS/Windows release gate, with version and annotated-tag checks. No installer or public release is produced by these gates.

#### Fixed

- Surface blockers can be cleared with `progressBlocker: null` without resubmitting the surface foundation; partial updates retain the existing foundation and revision checks.
- Long app-server errors now retain their terminal diagnostic in Desktop after crossing the HTTP boundary.
- Plain Node clients on macOS and Windows now keep a healthy headless app-server instead of repeatedly trying to replace it with an unavailable Electron tray host.

#### Added

- Workspace Continuous research tracks now run bounded, reasoning-based security epochs across authorized surfaces with impact-aware rotation, durable per-surface checkpoints, blocker handling, a later second look at high-impact surfaces, and Start/Resume/Pause/Stop controls for local and connected app servers. The app-server owns scheduling and persistence; control contract v60 requires rebuilt Beale and app-server clients.
- Session commentary now marks context compaction and automatic recovery from a provider cybersecurity safeguard. Repeated safeguards still show the existing steering prompt.
- Security surfaces can retain a progress blocker after accessible research is exhausted; the surface map shows blocked work and its reason. The updated control contract requires rebuilt Beale and app-server clients.
- Guardian now uses the lead model to decide commands denied by Auto-Review, with complete direct-script inspection, path environment context, and actionable denials. The Permission agent setting is enabled by default for new local and Fleet sessions and can restore human overrides when disabled. Rebuild Beale and app-server together.
- Findings now store Steps to Reproduce and show them in Breakdown. Reproduced and later transitions, including Findings board moves, require steps; older records remain readable with an empty value. Claim migration 9 and control contract v58 require rebuilt Beale and app-server clients.
- Workspace Surfaces now shows a live security surface hierarchy with coverage shading, active agent positions, a branch-preserving filter, and an option to show untouched surfaces. Control contract v51 requires rebuilt Beale and app-server clients.
- Finding details now show an evidence-maturity-preserving progress blocker and associated surface IDs. The updated Fleet claim projection requires rebuilt Beale and app-server clients.
- Fleet App Server details show a scannable pairing QR code for the local or a saved app server. Closing the preview clears the image from the view.
- The sidebar app-server selector shows green, red, or orange connection status dots and has an Add an App Server action that opens the Fleet form. A client-neutral Fleet status read checks remote peers without exposing their credentials. Control contract timestamp updated; rebuild Desktop and app-server together.
- Local App Server settings now include a Test Connection action with health and compatibility feedback.
- Remote workspace claims, memories, runbooks, and reports now open in the shared expanded right sidebar. The remote detail views are read-only.
- New Research on a connected app server now uses the standard composer with that server's provider models, workspace targets, research suggestions, Goal Mode, Add Context, and Repeat. The selected app server owns suggestions, prompt expansion, the resulting session, and its repeat schedule. Rebuild Desktop and app-server binaries together; clients that pin the control timestamp must also update.
- Quick Chat on a connected app server now opens a remote dock, starts chats in an app-server-owned internal workspace, and lets users reopen recent chats.
- Selecting a workspace on a connected app server opens the same workspace dashboard used for local workspaces, with read-only settings, resources, rules, targets, claims, memories, runbooks, and reports. Remote New Research remains a separate action.
- Development Desktop sessions let agents record Beale harness flaws, quirks, and limitations through `harness.feedback`; a compact end-of-session button opens the recorded feedback.
- New Research suggestion lists have a Regenerate button beside Categories to request fresh ideas for the selected category.
- New workspaces can import public Bugcrowd engagement briefs, including in-scope and out-of-scope targets, rules, and guidance. Bugcrowd Research Kits can refresh these imports from the current public brief.
- Fleet Browsers now has a Default page setting. New embedded and streamed browser pages open there (default: DuckDuckGo); existing pages retain their current location. The updated control contract requires rebuilt Desktop and app-server binaries.
- Provider settings now show reported subscription limits, including a Session Limit when available, weekly allowance, remaining percentage, reset time, and manual refresh. Provider usage rings occupy the bottom of the left rail, with Settings in the upper icon group, per-provider tooltips, and a 20-minute refresh. The updated control contract timestamp requires rebuilt Desktop and app-server binaries.
- Fleet settings detect installed CDP-compatible browsers on Windows and macOS, with In-Agent Browser first. External browser targets launch a separate session profile.
- Sessions opened on another connected primary app server now relay that primary's browser frames and researcher input into the remote session view, including sessions running directly on the primary. Session tokens authorize the browser stream. Control contract v46 requires rebuilt clients and hosts.
- Fleet can restart local and same-tailnet primary app-server processes through an independent supervisor. Contract v42 requires rebuilt clients and hosts.
- Workspace Targets selects Local, browser, VM Run, and VM Clone choices for New Research. Each VM exposes independent Can Run and Can Clone settings.
- Added a local Fleet App Servers form for connecting to authenticated peers on the same Tailscale network. Home and Automations can switch between Local and saved app servers to view and control their research sessions.
- Connected primary app servers expose each remote workspace's checked Local, browser, and VM targets when research is launched there.
- Added Fleet settings for Tart and Hyper-V inventory, guest OS, SSH configuration, and per-VM run and clone options.
- Added a VM settings Test SSH action that checks draft connection values without saving them. Tart connections use the dedicated known-hosts file from the Desktop SSH setup script when present.

#### Removed

- Removed the Desktop session title button and Session Overview dialog; the header retains the title as text.
- Removed affected version tracking from findings, completion checks, tools, and client projections. Existing stored version fields are ignored; affected asset IDs remain in finding detail tags. Contract v57 requires rebuilt Beale and app-server clients.
- Removed the derived finding Workflow field from tools, projections, and client views; attention and suggestion selection now use status directly. Workspace catalogs carry the canonical status, including stale provenance. Contract v56 requires rebuilt Beale and app-server clients.
- Removed the derived `current`/`stale` freshness field from finding tools and client projections. Explicit stale status and its recorded reason remain available for known invalidation. Contract v55 requires rebuilt Beale and app-server clients.
- Removed the primitive/chain finding split and component tracking from current tools, reports, and client projections. Legacy classes read as `security.vulnerability`; historical component rows remain available only to validate prior independent-review evidence. Contract v54 requires rebuilt Beale and app-server clients.
- Removed risk treatment and risk-decision tracking from findings, completion checks, and client contracts. Stored legacy values are ignored; contract v53 requires rebuilt Beale and app-server clients.
- Removed Appearance background choices and transparency controls. Beale now uses the Gradient window surface for every theme, including when an older background preference is stored.
- Removed the rounded-square background pulse from active research sessions.
- Removed the bottom panel, its workspace Terminal, and the header toggle. Desktop no longer bundles the terminal emulator or native PTY dependency.
- Removed Campaign Highlights and its priority-claim presentation, plus Workspace Utilities, Dream, and Dejunk controls. Campaign opens on Claims; existing workspace Settings contains Remove Workspace. Historical stored data remains intact.
- Removed automatic workspace Git initialization, managed commit hooks, research-session Git checkpoints, and Git checkpoint repair controls. Existing Git history is retained; canonical publication metadata for new workspaces lives under `.beale/publication/`. Control contract v44 requires rebuilt clients and hosts.
- Removed session workflow creation, assignment, notebook execution gates, progress UI, and the built-in Repository Auditor. Existing workflow records remain in local storage but are no longer used when sessions continue.

- Beale now creates and runs Security research workspaces only. Mathematics and other non-security workspaces are hidden from its workspace and session lists; their files and stored records are retained. The Mathematics choice is removed from workspace creation and prompt settings.
- Removed Topics screens, navigation, and Codex bridge tools. Existing topic overviews and pages export once to editable workspace Markdown under `references/research/legacy-topics/`.

- Removed the default Browser Use plugin, its WebDriver BiDi server and Puppeteer dependency. Existing saved built-in Browser Use entries are pruned from the plugin registry.
- Removed the built-in Terminator plugin, its settings toggle, and native SDK dependency. Existing saved Terminator entries are pruned.
- Removed Computer Permissions settings and session-wide computer-action grants. External computer actions still require individual approval.
- Removed the multi-workspace Reporting screen and its navigation rail destination. Reports are available within each workspace Campaign view.
- Removed the earlier duplicate Campaign claims list; the maturity column view remains as Campaign Claims, with findings and leads also available in the research sidebar.
- Removed the redundant Back to Agent button from the settings sidebar; Home remains available in the icon rail.
- Removed the investigation hierarchy, session assignment and completion gate, investigation tools and plugin, protocol operations, and Campaign Trail tree. Sessions recover prior work through claims, memory, runbooks, workspace searches, and history. Previously published investigation files remain available as read-only history. App-server contract v27 updates memory and campaign projections; clients enforcing the contract must update.

#### Changed

- Plugins now has All Plugins and workspace tabs. Installed plugins apply to every workspace by default; workspace tabs can override enablement, and bundled research-kit plugins only run in workspaces using their kit. All Plugins controls reset workspace overrides.
- Ticketing settings and submission are temporarily unavailable; Reporting remains available, and existing Ticketing configuration is retained for later use.
- Workspace Campaign Track controls now use a compact icon row with hover progress and error details.
- OpenRouter model choices refresh from OpenRouter's current tool-capable catalog, including context limits and pricing; the bundled catalog remains available when refresh fails.
- Continuous research now reports investigated and completed surface counts separately and shows each surface's actionability score and validation environment.
- iOS asks for confirmation before stopping an active session from the message or approval composer.
- Beale iOS session details now use a blurred header without the machine strip and switch between session-linked subagents, findings, and memories.
- Beale iOS session views replace the machine selector strip with a glass-backed navigation bar containing the session title, status, and matching circular back and subagent controls.
- Beale iOS now uses app-server control contract v60 and session launch v3, restoring connections and session launches with current app servers.
- Start Track opens the New Research form with target, lead model, collaborator, and subagent choices. Its research objective is locked; the track builds its own prompts. Repeat, Goal Mode, and Add Context are unavailable. The running track no longer duplicates its session button in Campaign. Existing track records add a collaboration column automatically; the updated control contract requires rebuilt Beale and app-server clients.
- Workspace surface maps now materialize root surfaces from the active authorized resources before the first research session, so Continuous research can start in a new workspace. Scope changes refresh root eligibility without resetting unchanged resource review state.
- Continuous research controls now sit at the far right of the workspace Campaign view buttons, with progress available in a compact dropdown instead of a separate row.
- Workspace headers identify the active Campaign subview, including Findings, Memories, Runbooks, and Reports, on local and connected app servers.
- Session and workspace summaries now show browser contexts in a separate section before other resources, with each browser's current host and port beside its context name.
- Session and workspace summary sidebars now show all memory type counts without a disclosure control.
- The expanded Findings catalog hides refuted findings by default and opens them from a right-aligned refuted count.
- Workspace Targets now uses flat checkbox rows with full-width horizontal separators.
- Workspace Rules lists now use flat rows with horizontal separators in workspace and creation views.
- Fleet App Servers now shows local and saved servers as flat rows with full-width separators in the main view.
- Provider Subscription Limits now uses the shared settings heading and padded, divided rows for reported windows, with Refresh beside the title.
- Expanded Runbook details now show model authors and the last update above Cells and Duplicates tabs. The circular run action sits beside the tabs, and revision and execution metrics appear as bottom tags.
- Expanded Runbook details now match the main content background in workspace and session views and show controls without a repeated category icon or title. Runbook execution derives its retained target metadata from cell executors; the Proof Target and Device OS inputs are removed from the model tool and Desktop controls. Existing execution records remain readable. Rebuild Desktop and app-server together for the updated control contract.
- Updated Beale branding to the simplified charcoal and red-eye vector mark, including Desktop welcome screens, native app icons, app-server tray assets, and the retained iOS icon.
- Goal Mode now asks researchers to carry current-session findings toward verified evidence or a sound progress blocker, while respecting an explicit lower-maturity stopping point. An achieved disposition with an open current-session finding triggers a finding-aware completion audit.
- Finding References now labels command and runbook execution entries as Evidence.
- Finding and Memory Breakdown prose now renders Markdown, including lists, code blocks, and inline formatting.
- Add Context now retains the researcher\'s New Research input verbatim and appends security-focused workspace context. Local expansion also receives bounded workspace agent guidance instead of assuming it is visible to the expansion model.
- Research runbook guidance now applies across profiles before claim-confirming tests, and the evidence checkpoint includes shell activity so extended sessions cannot bypass the runbook path through direct commands. Runbook catalog metrics now identify cumulative cell executions, and the detail view distinguishes unavailable content from an empty runbook.
- The Resource details editor now uses the workspace form layout with aligned field rows, a rounded field surface, and separate actions.
- Workspace Rules now displays each rule in its own rounded surface with a small gap between entries.
- Memory Breakdown tags now use the same font size as Finding Breakdown tags.
- Memory Breakdown now separates Overview and Markdown Details into bordered rows with titles.
- Memory Breakdown now includes memory, subject, workspace, session, custom tags, and assets in one tag row without separate scope or asset sections.
- Finding Breakdown now shows surface IDs in the bottom tag row without a separate Surfaces label.
- Memory References, Relationships, and Duplicates now use flat detail rows with separators, matching Finding details.
- Memory Breakdown renders longer body text as Markdown, including lists and code, using the existing safe prose renderer.
- Memory details now show status, model authors, and update time below the back header, with Breakdown, References, Relationships, and Duplicates tabs.
- The Findings board now filters by model author beside Ratings, with All Authors selected by default.
- The Findings board no longer has a Classes dropdown; rating and title search remain available.
- Workspace Resources, Surfaces, Targets, and Rules now use title-adjacent catalog search; the separate Surfaces filter input is removed.
- Workspace Memories, Runbooks, and Reports now open title-adjacent search inputs that filter their catalogs.
- Workspace Surfaces now uses the shared workspace heading style and names the workspace in its title, including while the map loads.
- Finding Duplicates now uses flat rows and separators while keeping duplicate actions alongside each entry.
- Finding References now uses flat rows with separators for evidence and external reference lists.
- Finding History now uses flat transition rows with the state and timestamp above the reason.
- Finding blocker guidance now reserves Blocked for concrete dependencies that stop further authorized progress; missing stage-gate evidence and review needs-work results remain open work.
- Blocked findings now show a highlighted blocker notice below the detail tabs across all finding views.
- Finding impact headings now show the latest CVSS score, or Unrated, beside a ten-segment meter with fractional fill.
- Finding breakdown headings now show the untrusted impact rating and assessed reachability; redundant rating, maturity, and reachability rows are removed.
- Finding details now separate the assessment, status history, references, and duplicate management into four pill tabs below the status and timestamp row.
- Finding details now show status and model authors beside a right-aligned update timestamp without repeating the title below the back header.
- Campaign item details show their title beside a circular back button styled like the active workspace tab.
- The Findings board highlights the finding open in the right detail panel and expands its title search icon into a filter input.
- Expanded finding details use the workspace content background in the right panel.
- The Findings board places controls beneath the title without descriptive copy. It shows one remembered lane with previous and next controls while the right detail area is expanded, then restores all lanes and controls when the area closes.
- Workspace Claims is now Findings. The board shows Observed, Reproduced, Verified, and Reported, with refuted findings available in a dialog. Control contract v52 requires rebuilt Beale and app-server clients.
- Active session headers show the primary surface after the session name, followed by a count of other distinct surfaces under active investigation. The bottom sidebar surface tracker has been removed.
- New Research displays category suggestions as each arrives and retains earlier suggestions if a later one fails. Retry resumes a partial list. The updated Desktop and app-server control contract requires both clients to rebuild.
- Workspace Research Kit, Targets, and Rules forms now use the same text sizes as the other workspace settings forms.
- Workspace Resources tiles now use the workspace settings text size, regular-weight names, and smaller status tags.
- OpenAI Providers now selects one Daybreak mode, Blue or Red. Session requests use the selected mode for the OpenAI API access marker, including requests brokered through a Fleet primary. Existing optional-model choices resolve to Red when Red was enabled or Blue was disabled.
- Features now places its tabs above the selected feature title. Provider forms use the shared settings text size.
- Fleet’s Local app-server view now uses the same grouped field and action layout as saved app servers, with a read-only Tailscale HTTPS URL. Its sidebar and detail label is Local.
- iPhone Remote Access controls now appear under Fleet’s Local App Server details. Agent Settings no longer has a Remote view.
- Per-VM settings now use the shared Fleet form layout for controls, SSH fields, and actions.
- The Fleet Browsers form now uses the shared settings field and action layout.
- The Fleet sidebar shows connection status dots at the right edge of Local and saved app-server rows.
- The Add App Server form now uses the shared settings field layout, with labels above full-width inputs and matching control styles.
- Goal Mode guidance now joins the other enabled feature guidance in `{{prompt_extensions}}`. The default prompt template no longer includes `{{goal}}`; older saved templates remain readable.
- Feature settings now use the same grouped form layout as other Agent Settings views.
- The usage tracker follows the selected app server. The authenticated provider-limits endpoint can relay a saved Fleet app server for any client; remote credentials remain on the host. Control contract timestamp updated; rebuild Desktop and app-server together.
- Goals is now an Optional Feature with editable catalog and prompt text. Its content and feature reference appear only when Goal Mode is enabled in New Research; general session guidance uses `{{session}}`.
- Optional Features now has a tabbed editor for each feature's enablement, catalog description, and prompt extension. New sessions compose enabled extensions through `{{prompt_extensions}}`; saved templates using older feature variables remain readable.
- On/Off options in New Research settings and the Fast mode model option now toggle from checkboxes in their rows instead of opening another menu.
- The Daybreak Blue access toggle is removed from model pickers. OpenAI requests include it automatically; the separate Daybreak Blue model alias remains an optional model.
- Research sessions now treat existing findings as prior art during new discovery, revisit them when directly requested, and check likely claim matches before creating a lead so evidence can be added to the canonical claim. Distinct claims in the same classification remain allowed after review.
- Quick Chat on a connected app server now uses the local dock and composer, including model selection, resizing, collapse, and close controls. The selected app server continues to own the chat session.
- New Research now supports selecting multiple workspace targets for one session. The target picker keeps selections visible as the first target with a count; connected app servers accept the same selection.
- New Research shows the selected app server and target in its top tab, with Goal Mode, Add Context, and Repeat in a nested settings menu. In-Agent Browser is no longer offered as a research target; saved selections resolve to Local.
- The sidebar machine selector now sizes to the selected name and uses a flat, keyboard-accessible menu for switching app servers.
- Embedded Browser access approval is now saved once per machine. Later research sessions and app restarts reuse it while each session still authenticates to the local browser bridge.
- The Security profile now creates sink memories without source or flow-endpoint roles and no longer creates asset memories. Existing asset, source, and flow-endpoint memories remain readable as retired types. Sink filters include historical sink-role endpoints but exclude source-role endpoints.
- Fleet browser keyboard input now stays on a dedicated browser input target, so select-all and paste do not affect Beale session content.
- Plugins separates Installed and Available sidebar lists. Bundled managed plugins start Available, install with one click or when a registered Apple, Microsoft, or Meta research kit uses them, and return to Available when removed. Registered dependent kits block removal with an explanation. Earlier filesystem imports of the same bundled plugin migrate to one Installed entry while preserving enablement; existing implicit bundled entries remain Available until explicitly installed.
- The Automations sidebar lists enabled and disabled jobs and lets their status be changed from each row.
- Fleet now lists app servers, browsers, and virtual machines in its sidebar. Browser availability is toggled there, machine settings open in the main view, and Fleet role and enable controls have been removed from this view.
- The Resources view keeps its yearly resource count and no longer shows the daily activity grid; Memories, Runbooks, and Reports retain their grids.
- Beale iOS now reconnects to the most recent machine on launch and keeps machine pills and a circular menu above navigation. Its dark gradient gains session heat from current app-server findings, and the client validates the server descriptor's control identity, endpoint paths, and limits.
- Beale iOS now pins app-server control contract v46 and rejects an older health contract before connecting.
- New Research offers only targets enabled in the workspace Targets tab. VM shell commands execute over SSH from the primary app-server.
- Fleet now has its own destination below Plugins in the left navigation rail. Its configuration, app servers, and virtual machines remain local to the current Beale instance.
- The macOS development Electron bundle now signs with Beale's bundle identifier so Local Network permission applies to the app-server's SSH helper.
- Fleet settings separates configuration, app servers, virtual machines, and browsers. VM settings include SSH, guest OS, privilege, run, clone, and lifecycle controls.
- Kept Discovery, Chaining, Reporting, and Longshot as New Research suggestion categories. They shape generated ideas and optional prompt expansion without assigning a session workflow or constraining the agent's flow.
- Agents now keep reusable research documentation in `references/research/`, with citations to canonical records and evidence.

- Fleet now has its own destination below Plugins in the left navigation rail. Its configuration, app servers, and virtual machines remain local to the current Beale instance.
- The macOS development Electron bundle now signs with Beale's bundle identifier so Local Network permission applies to the app-server's SSH helper.
- Kept Discovery, Chaining, Reporting, and Longshot as New Research suggestion categories. They shape generated ideas and optional prompt expansion without assigning a session workflow or constraining the agent's flow.
- Agents now keep reusable research documentation in `references/research/`, with citations to canonical records and evidence.

- The desktop renderer now reconnects to a workspace already open in the main process after a renderer reload, so an active browser session does not strand the app on the workspace picker.
- A failed workspace switch now retains the previous workspace instead of leaving the desktop without a foreground workspace.
- Browser context open requests are repeated briefly while the renderer reconnects, so a request made during a reload can still attach to its saved context.
- The workspace editor, bottom panel, and research sidebar header buttons are available in New Research for an open workspace.
- The Automations sidebar replaces its redundant All Automations row with Schedule a Job, opening New Research with the repeat schedule menu focused or a workspace picker when no workspace is active.
- Sidebar session rows no longer show relative ages; long names fade at the right edge instead of ending with ellipses.
- Automations and Plugins now have dedicated left sidebars. Automations lists active scheduled jobs; Plugins lists installed packages and selects their catalog rows.
- Managed plugin packages in `managed-plugins` now appear in Plugins automatically. Meta Skills retains its existing default; other packages, including Microsoft Security Devices, start disabled.
- Source, Provenance, Knowledge, Claims, Runbooks, Reporting, and Introspection now appear as Optional Features in Agent Settings instead of Plugins. Agents see them under "Internal features" in `{{features}}` with `features.preview` and `features.load`; traditional plugins appear under "External Plugins" in `{{plugins}}` and use `plugins.preview`/`plugins.load`. Saved enabled states and registry IDs remain compatible. Quick Chat requires Introspection to be enabled.
- Meta Skills now lives under `managed-plugins` and appears in session plugin catalogs only for workspaces using the Meta Bug Bounty Research Kit. Its Plugins toggle still controls whether eligible sessions can load it.
- The collapsed sidebar header now keeps New Research and Quick Chat available without an open workspace; New Research opens a workspace picker from its header icon.
- New Research remains available without an open workspace and offers an in-place workspace picker that opens the chosen workspace's research form.
- Campaign Claims cards can be dragged between maturity columns. Human board moves bypass agent evidence prerequisites, retain revision checks, and record an operator override in claim history; agent transitions remain evidence-gated. Existing claim databases migrate automatically; app-server contract v30 requires rebuilt clients and host.
- In open sessions, the composer recalls the initial prompt and sent steering messages with Up and Down while preserving multiline editing and unsent drafts.
- Renamed Campaign Board to Claims and added a workspace-scoped Reports tab with report activity, a catalog, and access to the existing editor.
- The Beale sidebar wordmark uses a lighter weight, and icon rail buttons show labels to their right on hover or keyboard focus.
- The workspace sidebar now displays a muted Beale wordmark above New Research.
- Automations, Providers, and Profiles view tabs now share the workspace's larger pill styling and transparent idle state.
- Campaign list headings in Highlights, Claims, Memories, and Runbooks now share the Claims view's muted text and divider spacing.
- Workspace and campaign view tabs now use larger pill-shaped active and hover states with transparent idle backgrounds.
- Automations and Plugins catalogs now use the same centered wide container as workspace views.
- Workspace Resources, Rules, Utilities, Settings, and Kit views now use the full width of the centered workspace container, including workspace creation steps.
- Campaign Memories and Runbooks now use the full width of the centered workspace container.
- Workspace views now use a reusable centered container with a 1300px maximum width, 24px side gutters, and matching top padding while the darker content surface remains full-width.
- Active destinations in the left navigation rail now use filled icons.
- Workspace Highlights priority claims now place the status close beneath the title, show only maturity and rating, and size cards to their content.
- Workspace Highlights priority claims now sit flush vertically within the horizontal list.
- Campaign Claims columns now start flush beneath their headings and show top and bottom fades as their lists scroll.
- Workspace Runbooks lists now match Memories for row padding, section headings, and expandable four-item previews.
- The workspace Campaign Memories and Runbooks lists now show top and bottom scroll fades when more items are out of view. Runbooks also use the same inset scrollbar behavior.
- Header workspace names now preserve their saved capitalization.
- With an open workspace and collapsed left sidebar, New Research and Quick Chat are available as header icons beside the sidebar toggle.
- An icon navigation rail now provides Home, Automations, Plugins, Fleet, and Agent Settings outside the workspace sidebar, with compact, evenly spaced icons on the window background and Settings anchored at the bottom.
- The active icon navigation destination persists when research sessions and channels open; Home represents those views.
- The workspace sidebar now leaves space above New Research and places Quick Chat directly beneath it.
- New Research now uses the same neutral styling as Quick Chat.
- The right and bottom window gutters around the content are slightly narrower.
- A subtle grey divider now separates the main content area from the session and settings sidebar.
- Collapsing the left sidebar removes that divider and rounds the main content's left edge.
- The window header is 44 pixels tall, with controls centered vertically.
- Header title and subtitle text are slightly larger, with the divider before the main title.
- The left navigation background now sits closer in tone to the commentary surface across dark, light, and cream themes.
- The session's right sidebar now shares the commentary background, leaving the left navigation and surrounding strip slightly lighter.
- The compact right session summary uses smaller text, and expanded session and workspace sidebars have a grey left divider.
- The session commentary surface retains square corners, while the secondary left sidebar and main workbench have rounded outer edges. The composer input retains its rounded shape.
- The left navigation and the surface beneath session commentary now share a background color.
- Prompt settings show an approximate token count for saved custom templates, estimated from the rendered preview at four characters per token.
- The default agent prompt includes memory, claims, and runbook guidance only while their corresponding plugins are enabled. Report guidance is removed from the prompt template; saved templates containing `{{reports}}` remain valid and render it empty.
- The default agent prompt now presents guidance as plain lines across its sections; plugin and memory-type catalogs retain bullets.
- Introspection lives with the harness features under `app-server/resources/harness-features`.
- The default agent prompt now has a `{{plugins}}` catalog of plugin IDs, descriptions, and tool and skill counts. `plugins.preview` returns tool names and skill use cases on demand, with a 12,000-character budget for skill descriptions. The settings preview discovers enabled MCP tool counts through the app-server. `plugins.load` returns full skill instructions and exposes tool schemas on the next turn; Pi, Claude, and ZCode use the same path.
- Collaboration prompt guidance now groups delegation, channel use, profile rules, and active runtime policy without repeating channel protocol instructions.
- The default agent prompt separates sections with a blank line and opens style with "Persona style:". Style follows identity; boundary guidance groups scope and safeguards, while shorter tool guidance groups search routing, resource first touch, execution dependencies, and shell fallback. Goal guidance separates session progress, persistent goals, and disposition.
- Agent Settings now offers a per-profile prompt template editor with a rendered preview and reset to default. The app-server persists overrides and snapshots them when sessions launch; this requires a rebuilt app-server.
- Large tool results keep a bounded model preview and provide run-local `tool_result.page` reads for omitted text.
- Research sessions no longer preload ranked memory cards into startup or continuity context. Agents retrieve relevant memories through research search and detail tools.
- Expanded research details and channel summaries now occupy half the window width, with the commentary area shrinking to make room.
- Session transcript scrolling measures rendered activity-row heights, keeps the visible message anchored as the display window changes or older pages load, and loads earlier canonical event pages through ended-run work history.
- Aborted sessions show the latest root-agent checkpoint as the final output, with a muted elapsed-time notice beneath it, including paused runs and common abort message variants.
- Ended sessions no longer show three follow-up cards or generate them during final disposition. The session composer now asks the configured small model for one fluent Tab suggestion.
- Session permissions are selected in General settings; steering and New Research inputs no longer show a permission picker.
#### Added

- Browser sidebar tabs now support up to 12 isolated, one-word labeled contexts, including a Default context. Labels can be edited in place, and browser tabs remain available when a research session starts. Browser control can list, create, open, and close contexts and select their separate CDP targets.
- The first embedded Browser control use in each research session asks the user to acknowledge that full CDP access can expose signed-in session data. Users sign in directly in the browser; Beale does not store or inject their credentials.
- Added an embedded Browser tab to the expanded research sidebar with a URL bar. The app-server Browser control tools discover and control its isolated page through a local CDP bridge when Beale Desktop is running; explicit external browser endpoints remain available.
- Added default-on Browser control as an Optional Feature. Run-local CDP connections support target discovery, arbitrary commands, flattened sessions, and buffered events; external browsers must be launched with remote debugging enabled.

- Session workflows now store Jupyter-format notebooks with ordered markdown and language-tagged code cells. The Workflows editor offers cell type and language selection with rendered previews; existing instruction steps are read as markdown cells. Code workflows attach a session runbook and require a successful execution of the exact code cell before advancing. Contract v36 requires rebuilding Beale and app-server together.
- Workflows has an icon rail editor with workspace selection, inline name and description editing, a Workspace-style field form above editable runbook cells, and a joined Run All action that starts a session with the workflow assigned and one Advanced collaborator using the default Lead provider's large model and effort. Each field occupies one preview row; its title, description, input size, placeholder, and requirement are configured in a dialog. Entered field values remain visible after starting a session. A run selector displays the current and earlier session states, per-cell progress, and a link to each session. New Research can assign one workflow or leave the session unassigned, and active sessions show step and repository coverage progress.
- A Meta Skills plugin provides guidance for Meta's researcher tools and a read-only Muse runtime-cell boundary harness. It is enabled by default for workspaces using the Meta Bug Bounty Research Kit, and can be disabled in Plugins.

#### Changed

- Session and workspace summary sidebars list every configured memory type, including zero-count types, and show observed types individually when no research profile is available.
- The sidebar App Server selector shows status dots in its menu while the active server label shows only its name.
- Assigned workflows now start in persistent Goal mode from Run All or New Research, and earlier assigned runs enter Goal mode when continued. The repository auditor's goal requires complete inventoried source coverage and a refreshed inventory before reporting completion; partial dispositions continue the session.
- Workflow run history now reads the canonical session lifecycle, and app-server records terminal states for workers that end before their runbooks finish. Run All fetches current provider settings before launch so an unopened New Research view does not block it.
- The MSRC Research Kit is now MSRC Windows for the Windows Insider Preview bounty. A selectable catalog of common Windows apps, services, four program-listed sandbox contexts, and repositories for shipped open-source code can be managed during workspace creation and kit refresh; existing `msrc` workspace metadata remains compatible. Catalog entries are candidates that require guest and program eligibility checks.
- Workspace Utilities now previews oversized investigation-file checkpoint repairs and can move eligible files into retained evidence before retrying the checkpoint. Tracked and canonical files remain explicit blockers.
- The workspace Claims view now filters visible findings as text is entered beside the Classes dropdown, alongside the existing class and rating filters.
- New Research starts with Goal mode off by default; the Goal option remains available for individual prompts and saved settings retain their choice.
- Provider model catalogs now include GPT-6 Sol, GPT-6 Luna, Claude Opus 5.5, and Grok 4.7 alongside the existing GPT-5.6 and earlier provider models.
- New OpenAI configurations default to GPT-6 Sol for the large model and GPT-6 Luna for the small model, including API-key routing. Existing saved model choices remain in place. Daybreak Blue request access is omitted for other providers.
- OpenAI Lead model selection now offers Daybreak Blue access separately from the base model. The selection persists across session turns and restarts; the Daybreak Blue model alias remains available for existing configurations. Beale requires a rebuilt app-server for the new launch contract.
- The managed `apple-security-devices` plugin now auto-reviews bounded Darwin VM lifecycle and console operations. Desktop no longer offers Darwin VM setup or stores and injects a saved checkout; Darwin inspection and launch receive an existing checkout root from authorized workspace context. Contract v26 removes the obsolete setup operations.
- Workspace Settings now allows a workspace's Research Subject to be changed while its sessions are inactive. Contract v25 rebinds the stable Subject identity and workspace-owned research together so same-Subject reference discovery cannot diverge from the displayed label, and rejects older app-server processes that would perform only a label change.
- New schema-v2 research workspaces use versioned workspace files as research authority. Typed mutations and routine checkpoints synchronize the app-server's derived query index and complete file snapshot; schema-v1 database-first workspaces retain explicit compatibility export behavior. Contract v24 adds explicit synchronization plus reversible release and files-to-index rebuild of workspace research rows, while retaining session, authorization, and runtime coordination state in SQLite.
- OpenAI Responses research sessions now preserve replayable encrypted reasoning and use provider-native compaction before the local context-window fallback. Existing host checkpoints suppress repeated rolling truncation.
- New workspaces use one research directory with visible category folders and local Git history; source repositories remain external. Workspace maintenance shows file/byte totals and checkpoint failures, and quarantines disposable files instead of deleting research by naming heuristics.

#### Fixed

- Workspace runbook details now keep loading until their cells are applied and show a clear error if the app-server returns a different runbook.
- Resuming a local research track now unlocks saved API keys for its lead and enabled collaborators before the app-server schedules the next epoch.
- Desktop now handles incomplete app-server JSON replies without surfacing a raw parse error. Research-track status and session attachment reads retry; lost track-control and session-start replies reconcile against the committed state without replaying Start.
- Running track sessions keep their commentary expanded and live detail polling active across completed or blocked epoch handoffs, including in remote session views. Session stop controls pause the track during a handoff.
- Track session views now show the configured collaborator count and subagent mode, including tracks created before this fix, and read context usage and window size from canonical model turns.
- Starting or resuming a research track now opens its session automatically once the session appears locally or on the selected fleet server. Workspace snapshots also discover canonical sessions created after opening a workspace.
- Research track sessions now show heat from their attributed Findings even when their canonical session has no local research profile snapshot.
- The session view resumes live detail polling when a research track starts its next attempt in the same session, and removes the prior attempt's provisional ending from the active transcript.
- Research tracks no longer remain in a running spinner after an epoch finishes without another ready surface. A scheduled second look runs once other actionable work is exhausted; completed runtime workers get a bounded exit fallback, and orphaned, failed, or timed-out terminal writes pause with a diagnostic. Startup recovery advances an already checkpointed epoch instead of replaying it.
- Track sessions now appear in the workspace sidebar when a large canonical session catalog would exceed the app-server registry request limit.
- Start Track now sends only selected collaborators instead of the full model catalog, and preserves the New Research form's Off reasoning selection as an explicit track setting. Invalid track settings identify the failing field without exposing its value.
- Subsequent Continuous research epochs now reuse one session with a fresh attempt for each surface. Workspace controls show preparation and handoff progress and can open the observed session. The updated control contract requires rebuilt Beale and app-server clients.
- Stopped Continuous research tracks clear prior worker errors, and the workspace view no longer shows a saved failure after restart. Resuming a paused track also clears its prior error.
- Session duration now sums persisted active periods across pauses and continuations, excluding idle time between them. Existing session records without periods use their attempt timestamps as a compatibility fallback.
- The expanded research sidebar keeps its add-view menu within the sidebar when the tab row approaches either edge.
- Workspace Targets scrolls vertically when its list exceeds the available view height.
- Workspace Settings right-aligns research-directory paths within the form and truncates long values without horizontal overflow.
- Runbook detail authors now resolve model display names from the provider catalog, matching Finding details.
- Embedded browser `Page.reload` now uses the guest webContents reload API instead of forwarding the raw CDP command. Cache bypass remains supported; unsupported reload options are rejected.
- Resource tiles keep their content height as the list grows, allowing vertical scrolling instead of compressing rows.
- Expanded Memory details now use the workspace content background in the right sidebar.
- The Findings Ratings menu now opens within the board instead of being clipped at its left edge.
- Ended-session follow-ups acknowledge without rebuilding the workspace snapshot, refresh live detail during preparation, release a lingering worker after terminal disposition, and avoid duplicate launches when a queued continuation starts at process close.
- Embedded browser agent input now verifies browser focus and serializes input across contexts, preventing editing commands such as select-all from affecting Beale content. Browser guests suppress application menu shortcuts.
- Embedded browser guests stay mounted when the right sidebar closes or the selected session changes, and multiple sessions can hold CDP connections to one context without disconnecting each other.
- A recovered Desktop renderer restores its selected session after reload when that session remains in the workspace snapshot.
- Surface tracking no longer shows a detached main-agent dot before the agent records a surface focus.
- Continuing a completed Desktop session now returns the accepted follow-up immediately while its hosted attempt reconnects, so the composer no longer waits for the new WebSocket transport.
- Desktop session commentary continues polling through app-server recovery and drains multiple bounded event pages at one session revision, so live updates resume after a provider transport interruption.
- Reset to Default in Agent Prompt now rejects an outdated app-server default containing `{{goal}}` and reloads the current template after clearing an override. The updated control contract requires matching rebuilt Desktop and app-server binaries.
- New Research retries failed or stalled target reads, including when opened from Schedule a Job, before reporting Targets unavailable.
- New Research loads Local-only targets without waiting for VM inventory and offers a retry when target loading fails or stalls.
- Archive settings now load closed Quick Chats through a registered Desktop IPC handler.
- The Desktop update prompt now keeps a dismissal for the current app-server contract and makes only one restart attempt per Desktop build. If the same build returns, it asks for an updated installation instead of repeating the restart prompt.
- Workspace Campaign loading now settles after the background summary completes, with renderer refresh if its update notification is missed; older open responses cannot restore the loading state.
- Selecting In-Agent Browser for a local research session now opens Beale's embedded host browser instead of the streamed Fleet browser view. External host browsers use the session browser relay.
- New Research rejects malformed app-server suggestion responses. Renderer view failures now show a reload control instead of an empty window.
- xAI subscription sign-in now runs device authorization in a desktop-owned local child process and displays the verification URL and code in Provider Settings.
- Beale reloads its main window after an unexpected renderer process exit and records the exit reason in a local diagnostic log. Repeated exits stop automatic reloads and show a restart message.
- Closing a named Browser context tab now asks whether to close only the tab or remove the context and clear its stored session data. Closing the Default tab only hides it; collapsing the research sidebar or restarting its renderer retains contexts.
- Remote app-server selection now uses Beale's workspace and session sidebar, workspace and session header titles, and styled commentary view. Remote commentary includes tool activity and paged older history.
- New Research loads checked workspace targets from the local Fleet configuration without fetching remote VM inventories. The target menu shows readiness for each choice.
- Fleet VM rows show Can Run, Can Clone, guest OS, and primary-side SSH configuration. New workspaces start with Local and In-Agent Browser targets enabled.
- Workspace checkpoints retain oversized untracked macOS executables in investigation directories at their existing paths, with tracked integrity manifests and exact local Git exclusions, so compiled harnesses no longer block later checkpoints.
- Repository Auditor workflows now recognize inventoried files beneath declared scope directories on Windows, allowing the inventory step to advance.
- Workflow Run All now uses the effective Lead provider and model shown in Provider settings when their defaults have not been explicitly saved.
- Collapsed session and workspace summaries now provide controls to reopen retained Browser contexts after the sidebar collapses or the Default tab closes.
- Embedded Browser context labels and last visited pages now survive Beale restarts. Browser contexts use persistent, isolated session storage, and reopening a tab restores its last page. Browser pages stay mounted while the research sidebar is collapsed. Earlier in-memory contexts and sign-ins cannot be recovered after a prior restart.
- Closing an embedded Browser CDP connection after its page is destroyed no longer crashes the Beale main process and interrupts the research session.
- Workspace checkpoints now retain untracked SQLite artifacts outside Git with integrity manifests, including database files without an extension. Manual commits report SQLite content separately from credential material.
- Sessions that fail before producing transcript events now show their stored failure reason in the commentary, and app-server response errors retain their leading diagnostic text.
- Prompt settings always shows the current token estimate, including for the default template and unsaved edits.
- The left icon rail keeps its 50px width and centered icons when the adjacent sidebar is collapsed.
- Removed the 1px window-edge glow while preserving the selected background and session heat gradient.
- Desktop builds now keep `tree-sitter-wasm` external so its manifest and parser assets resolve from the installed package instead of a nonexistent path beside the bundled main process.
- Auto-Review now permits bounded vulnerability experiments and read-only research artifacts outside the workspace directory without a runbook cell. It reserves human overrides for concrete destructive or clearly out-of-scope commands, and shell approvals no longer expire under the default two-minute tool budget. Runbooks remain the path to reproduction-grade evidence.
- Session commentary Markdown links now reveal local files, including workspace files referenced through localhost URLs, in the file explorer and open web pages in the default browser.
- App-server now completes an interrupted file-authority publication before checking for direct research edits, so a partially published claim or memory cannot reject the next session at startup.
- Tart proof cells and managed Tart communication tools now support an explicit bounded SSH transport for host-to-guest proofs, while preserving Guest Agent-first auto-selection and the fail-closed `guest-agent-only` policy.
- Auto-Review now uses low-effort small-model reasoning and a bounded 45-second reviewer deadline, reducing false timeout failures when provider latency briefly spikes under concurrent sessions.
- Workspace publication now validates pinned evidence with batched Git reads and skips unchanged pins, preventing large workspaces from exhausting the checkpoint deadline with one `git show` process per pinned file.
- Desktop now recovers a session-start request that exceeds the client timeout by polling the app-server catalog and reattaching to the reserved worker, preventing slow macOS workspace checkpoints from falsely failing and orphaning a resumed session.
- Desktop now restores live approval routing after reattaching to an app-server session and suppresses approvals orphaned by an interrupted attempt, preventing a stale approval prompt from trapping session controls after an app or device restart.
- Released file-authority research indexes now rebuild duplicate memories, findings, and runbooks parent-first and release duplicate children before their canonical parents. A malformed derived-index rebuild no longer blocks the core workspace-state operation used to open a workspace.
- Oversized untracked candidate evidence now remains available in place with a small tracked integrity manifest and an exact workspace-local exclusion, preventing one generated corpus from repeatedly blocking later checkpoints while preserving the normal limit for tracked and published files. Workspace guidance and checkpoint diagnostics now direct large generated artifacts into an `evidence/` directory so they enter that recovery path instead of blocking session startup.
- Interrupted sessions now discard timestamp-only drift in generated claim and memory projections before republishing, and a failed pre-session checkpoint finalizes the canonical attempt instead of leaving it falsely active. Desktop Stop addresses the reserved app-server session immediately instead of waiting behind the in-flight startup checkpoint it is cancelling.
- Workspace checkpoints now keep the 5 MiB limit for ordinary tracked files while allowing bounded generated research indexes and content-addressed prior-art payloads up to 32 MiB. Existing monolithic prior-art exports are split automatically on the next checkpoint, and repeated document bodies share one payload without losing retrieval history.
- Tart runbook cells now preserve guest execution timeouts up to the runbook's 30-minute limit instead of silently replacing values above five minutes with the 60-second default; invalid explicit timeouts fail validation.
- Active workspace checkpoints now refresh managed ignore rules, exclude Xcode `.noindex` build caches, and identify any remaining oversized staged path, preventing disposable precompiled modules from repeatedly blocking iOS research checkpoints.
- Workspace checkpoints now preserve workspace-root directory evidence references without attempting to pin the whole workspace, preventing a valid `.` command location from poisoning every later publication checkpoint.
- Desktop now retries transient missing app-server catalog reads during WebSocket finalization and falls back to canonical session state, preventing clean macOS sessions from being relabeled as host-process failures.
- Candidate JSON artifacts in `evidence/` no longer block every later session-start checkpoint; only evidence already pinned in the canonical research index is guarded as immutable.
- Beale iOS now targets app-server contract v26 and sends active-session steering through the authenticated, correlated HTTP control endpoint, preventing the stale WebSocket steering handshake from rejecting current hosts.
- Darwin VM tools now safely reattach verified detached QEMU runs after MCP restarts, while mismatched live processes remain uncontrollable. Optional boot arguments extend the required baseline instead of replacing it.
- Workspace checkpoints now preserve directory-valued evidence references without attempting to hash the directory as a regular file, preventing one valid memory reference from poisoning every later publication and recovery checkpoint.
- Workspace checkpoints now publish opaque legacy record identifiers through stable encoded filenames while preserving their canonical IDs in record content, preventing one namespaced memory from repeatedly failing every later checkpoint and automatic recovery attempt.
- Research sessions now remain visibly in startup while the worker loads its profile, storage, provider, and tools; the app-server requires an explicit runtime-ready handshake before marking them active and fails stalled initialization after 60 seconds with a clear no-model-request diagnostic and retry guidance.
- Workspace Subject editing no longer remains disabled because of a dormant paused session; queued or active sessions and paused workers that are still attached continue to protect their launch-time Subject binding.
- Anthropic subscription sign-in on macOS now opens the bundled Claude CLI in Terminal from the trusted Beale Desktop host instead of routing interactive authentication through the non-interactive app-server client.
- Session continuation now reports an unauthenticated enabled collaborator as an actionable configuration failure without retrying it as an unexpected provider outage.
- Workspace checkpoints now preserve the committed bytes and artifact mapping of completed execution evidence when a stable candidate path is revised, recover pinned-only evidence after an interrupted publication, and checkpoint a runbook once at whole-execution completion instead of after every terminal cell update.
- Independent finding verification now permits the same provider and model while requiring a distinct reviewer subagent with no inherited parent or channel transcript. Host-attributed reviewer context prevents self-review and inherited-history review from satisfying the verification gate across supported agent providers.
- Research workspaces now ignore unexpected top-level entries without hiding them from session enforcement. A filesystem-backed layout guard reactivates the root agent on every turn until misplaced material moves into an approved directory, while forced staging remains rejected by the commit guard.
- Compaction and retry rehydration now reads current claims and runbooks at the recovery boundary instead of replaying the session-start snapshot. Workspace search includes schema-v2 canonical research files by default and keeps schema-v1 compatibility exports opt-in.
- Workspace checkpoint workers now broker every SQLite operation through the resident app-server and its transaction coordinator. File-authority checkpoints validate supported direct edits, reject record deletion or immutable-field forgery, refresh the derived query index, and republish before committing.
- Manual Stop now addresses the app-server session even when Desktop is detached, waits for an in-flight launch to register, and surfaces host rejection before recording a stopped run. Failed stop requests remain retryable.
- Host runbook cells now retain and enforce their declared timeout up to 30 minutes instead of discarding it and falling back to the shell's two-minute default. Runbook execution defaults cells to five minutes, and Tart Guest Agent transport repairs a cached native helper removed by an external VM reset before retrying an invocation that never reached the requested guest command.
- Runbook execution now delegates runtime limits to its bounded cell executors instead of imposing a fixed two-minute outer deadline, including when general tool governance defines that default. The app-server compatibility contract advertises this behavior so an older still-running host cannot be mistaken for the rebuilt runtime. Timed-out or cancelled MCP requests notify managed servers, terminate their active host child, and release serialized Tart VM operations instead of leaving later Guest Agent calls queued behind abandoned work.
- Auto-Review infrastructure failures now identify themselves to agents as reviewer outages rather than command safety judgments, suppress repeated reviewer calls briefly after a timeout or provider failure, and direct the session away from retry churn until review recovers or the researcher changes safety mode.
- Tart Guest Agent descriptor monitoring now samples at bounded intervals instead of probing before every operation. Failed descriptor recovery latches guest execution for the affected VM, makes readiness return immediately, and prevents repeated guest calls until a clean stop/start clears the latch.
- Host research checkpoints now reassert the current run's host-discovered `AGENTS.md` content after every local, native, or retry compaction, keeping authoritative VM identities and execution posture adjacent to the resumed working context instead of relying only on the persistent system prompt.
- Tart host-to-VM file copies now stream automatically up to 4 GiB by default with longer bounded transfer timeouts; callers can still choose a tighter byte limit.
- New research configurations now allow four concurrent breakout rooms by default instead of two across the runtime, Desktop, iOS, and compatibility clients.
- The managed `apple-security-devices` plugin now supports a fail-closed `guest-agent-only` Tart transport policy that never opens SSH or invokes a host command runner when Guest Agent is unavailable. Its research guidance requires Guest Agent before runbook proof execution and forbids reviving historical root-runner transport procedures.
- Tart Guest Agent commands now use a native exec helper to close all inherited non-stdio descriptors, serialize per-VM operations, and recycle the Guest Agent before descriptor saturation without rebooting the VM or replaying requested commands. Apple device guidance prepares proof execution through the managed tools and permits only one native-wrapped Tart invocation per proof phase instead of direct host-side polling.
- Apple security device host-to-guest Tart copies now use path-based transfer through private command runners, avoiding staging corruption when a runner does not relay stdin. MCP responses marked `isError` now become failed research-tool executions while preserving their bounded diagnostic output.
- Desktop session and memory-summary reads now retry transient connection resets up to twice, including response-body failures, within one request deadline without launching a replacement host. A failed optional memory refresh preserves the successful transcript update and previous memory catalog, waits before retrying, and logs the failed operation; primary session failures remain visible.
- Apple Security Bounty Research Kit workspaces now append Apple Open Source release and upstream-history checks to repository and resource first-touch guidance without applying Apple-specific instructions to other kits.
- Repository-owned tests, fixtures, prompts, and documentation now use clearly synthetic research scenarios instead of target-derived examples.
- Simple collaboration no longer advertises a free-form channel `role` that deterministically fails when supplied without `channel_name`; channel membership roles are assigned automatically, while Advanced delegation retains its required bounded role enum.
- Intentional host stops now remain a first-class `stopped` agent and capture outcome. They produce neutral stop events and an inconclusive fallback disposition instead of transient research-failure events, summaries, or persisted failure state.
- Research loops now distinguish evidence-producing activity from durable progress. After sustained new activity without a canonical memory, claim, runbook, or report update, Beale pauses further execution and session disposition until the agent converts useful results into canonical state. Resource inventory alone does not clear this execution-progress checkpoint. The Lead tool capability check also recognizes the actual `lead.create` transport name, restoring canonical claim guidance.
- Auto-Review again requires every proof command to originate from a recorded runbook cell, and agent guidance now establishes or reuses the runbook before the first claim-confirming experiment. Iterative proof code stays in a stable candidate artifact whose existing entry cell can be rerun, preserving execution observability without lifecycle wrappers, duplicate runbooks, or per-tweak append churn.
- Research sessions now start directly with the deterministic workspace, campaign, and instruction projections; the separate model-driven startup context selector and its fallback, events, and selected-context API have been removed.
- MCP tools now expose a bounded per-call `bealeTimeoutMs` override up to 30 minutes. Beale removes the control field before provider dispatch and applies the selected timeout consistently across the research-tool budget, MCP wrapper, and stdio request transport so slow VM operations can complete.
- Stop controls from Desktop, iOS, HTTP clients, and resident automation now share the app-server's bounded worker-termination fallback, preventing stopped sessions or continuations from remaining active when cooperative cancellation stalls.
- Fresh subagents now inherit at most 16 recent channel messages plus a bounded shared-resource index, so durable channels no longer bypass opt-in parent history by replaying hundreds of messages into every child. Advanced discovery maintains multiple non-duplicative Discoverer scouts and replenishes completed coverage while meaningful unexplored surface remains; sequential chain or proof work retains lead-owned closure with bounded Prover or Reviewer assignments.
- Durable-progress checkpoints no longer block Tart inspection, lifecycle, or file-transfer recovery operations, and those operational support calls do not count as new research evidence.
- Newly spawned research subagents now start with a fresh task context by default; parent transcript inheritance remains available explicitly through bounded or full `fork_turns` values.
- Repository search now accepts natural repository-name aliases for materialized checkout labels, while preserving full-label compatibility and rejecting genuinely ambiguous aliases.
- The managed `apple-security-devices` plugin now auto-reviews bounded Tart lifecycle and guest execution; permits concurrent name-bound guests and IP resolution by default; retains opt-in exclusivity and host-only Softnet networking; defaults startup to unprivileged shared NAT; falls back internally to configured pinned-host SSH and an optional private host command runner when Tart Guest Agent or direct guest routing is unavailable; returns bounded build/SIP readiness or the actual early launcher failure; and directs stalled sessions back to research instead of VM-network/runbook churn.
- New Research now surfaces prompt-context failures and provider safeguard pauses inline, so sessions waiting for user steering no longer appear to start without doing anything.
- Claude research agents and subagents can use their app-server tools again. The SDK's registered `beale` MCP server name and its non-interactive tool allowlist now share one identifier, preventing all tool calls from being rejected as unapproved after the server rename.
- Goal completion audits are bounded to one confirmation pass per binding-requirement fingerprint. A second `objective_achieved` disposition closes the session without reinterpreting valid negative language as an unmet requirement; new user steering or a non-achieved audit still reopens the completion check.
- Desktop session polling now coalesces a late synthesized terminal fallback with its already-loaded canonical agent response, preventing end-of-session output from appearing twice regardless of arrival order.
- Completed, failed, blocked, and stopped sessions can be continued again from Desktop and Beale iOS. Continuations retain the original request and append to the existing transcript and attempt chain; the shared app-server contract advances to v19 with an authenticated continuation operation.
- Beale iOS now requires the app-server v18 event-identity capability and validates the complete versioned WebSocket server handshake before attaching to a live session.
- Live sessions no longer run periodic workspace-storage synchronization or per-message registry writes on Electron's main thread, preventing renderer stalls, SQLite lock contention, and app-server readiness starvation. Desktop shutdown also tolerates approvals already removed from canonical session state.
- Newly launched app-server-owned research sessions now enter the Desktop workspace registry during storage synchronization, so the left sidenav updates as soon as a session starts.
- Session WebSocket events now carry the same stable identity used by canonical app-server persistence. Desktop suppresses replayed events across reconnects and follow-up attempts, and session projection coalesces legacy mirrored transcript duplicates; the shared app-server contract advances to v18.
- Opening large workspaces or sessions no longer sends the complete memory and campaign snapshot through registry synchronization. The app-server now reads compact workspace and run metadata directly from its workspace store, avoiding request-size failures and unnecessary session-load work; the shared app-server contract advances to v17.
- Desktop development startup now bundles the narrow pre-Beale compatibility helper instead of leaving its ESM-only package subpath for the CommonJS Electron main process to load, and protocol subprocesses force Electron's Node runtime when an Electron executable is selected.
- Desktop left-sidenav sessions now sort by updated minute instead of second, with alphabetical titles breaking same-minute ties to prevent excessive row movement.
- Frameless Desktop windows now apply an explicit rounded native window region on Windows instead of relying only on OS-managed corner composition.
- Desktop reporting now reads report catalogs through a dedicated read-only app-server operation, so unrelated stale database references cannot make the reporting view fail; the app-server contract advances to v13 with report-list capability metadata.

#### Added

- Added a Meta Bug Bounty Research Kit that imports published scope examples, responsible research rules, and guidance into new workspaces and refreshes existing kit imports without replacing manual resources.
- OpenAI provider settings now offer Default (272k) and Large (up to 1m) context sizes for new sessions, capped by each model's published capability.
- Runbook reads now return forward/back pagination cursors and accept inclusive start/end cell identifiers for current notebooks and immutable execution snapshots. A dedicated `workspace.search` tool finds files by name or bounded text content, ordered newest-first, with category, extension, modification-time, raw/temporary, and paging filters; its schema advertises exact app-server-verified, read-only same-Subject workspace references independently of released SQLite research rows. `history.search` separately returns compact canonical references currently loaded across that Subject.
- Research runbooks now keep setup, runtime, and cleanup in one cohesive workflow using agent-managed feature tags. Only cells matching an enabled tag execute, every new cell requires a default phase tag, mutation batches support up to 100 cells, and guidance no longer treats phase changes or a target cell count as reasons to spawn sibling runbooks. Code cells can select host or Tart VM execution; Tart cells reference a host-built workspace executable or durable artifact that app-server materializes, streams, invokes as the guest service identity or through passwordless sudo, records, and cleans without a guest-side rewrite.
- Added the optional `microsoft-security-devices` guidance plugin for Canary Hyper-V environment selection and per-session first-touch build freshness checks. Its local comparison utility warns about outdated builds, uncertain release coverage, and channel transitions without adding model-facing tools or managing VMs.
- Workspace resource rows now open detail views with inline editing and saved prior art; creation retains its dialog. Details include source coverage, archived document pages, refresh/retry, and discard/removal confirmation.
- Added the managed `apple-target-flags` guidance plugin for public Apple Security Bounty Target Flag selection, evidence capture, and conservative primitive assessment.
- Added the repository-owned `beale-codex` Codex plugin under `integrations/`, with a validated Beale research skill and approval-aware MCP bridge for canonical workspaces, sessions, channels, research tools, evidence, findings, runbooks, reports, and campaign state. The app-server contract advances to v20 with profile-scoped research-tool dispatch and authenticated HTTP session control.
- Added GPT-6 Astra to the OpenAI Codex research-model catalog with its low-through-max reasoning levels and published context and output limits.
- Desktop report packet rows now show the absolute `submission.zip` path in an in-app tooltip and use separate controls to replace the packet or reveal it in the host file explorer.
- Desktop Finding and Lead details now show the stable claim identifier alongside their workspace, subject, and originating session scope.
- The managed `apple-security-devices` plugin now provides bounded, verified single-file copy tools to and from named Tart VMs through Guest Agent or its private-runner SSH fallback.
- Desktop claim, memory, and runbook details, plus Beale iOS claim and memory details, can now mark records as duplicates through one workspace-history operation. Duplicates leave normal catalogs and searches, remain in a final Duplicates section under the canonical parent, and can be restored with Undo; legacy claim relationships and client operations remain compatible.
- Added a top-level `managed-plugins` collection with the portable Agent Plugins 1.0.0 `apple-security-devices` package, including realistic Tart macOS, physical-iPhone CoreDevice, and low-level `darwin-vm` research workflows with explicit mutation confirmation and an enforced iOS Simulator prohibition.
- Desktop Lead-model settings now offer OpenAI Fast mode for new research and Quick Chat sessions. The choice persists across continuations, forks, recovery, and repeated automation launches; the typed launch preference, `session.openai-fast-mode.v1` capability, and advanced app-server contract timestamp keep Desktop and its host synchronized.
- Beale iOS active-session composers now expose the shared app-server Stop action in the Send button position, including while a shell or computer-use approval is pending; typing a steering message changes the same control back to Send.
- Beale iOS session headers now use an icon-only status circle that opens Desktop-style Active and Completed subagent rows with status, latest message, channel, model, and activity age; selecting a row opens that subagent's filtered commentary stream.
- Beale iOS New Research now shows canonical workspace suggestions that fill the request, offers a checked Add Context launch option that expands the goal with bounded campaign-aware host context, and can launch it as a persistent Goal whose original objective survives context expansion.
- Beale iOS New Research now configures the Lead provider/model, zero or more collaborator subagent models and reasoning levels, Simple or Advanced subagent mode, and Manual Approval, Auto Review, or Danger shell safety before launch.
- Beale iOS workspace views can now start a new research session from a multiline request, using app-server-owned provider and safety policy before opening the live session commentary.
- Desktop Lag Profiling can now be enabled from General settings and captures bounded renderer long tasks, event-loop delay, dropped-frame gaps, React commit cost, session projection work, input latency, and a correlated timing timeline. Its profiling overview ranks likely lag causes and writes the complete structured session to temporary JSONL.
- Repository Resources now open an explicit Deep or Shallow clone dialog. Deep clones are the default for full-history research, while depth-one shallow clones remain available for prohibitively large repositories.
- Desktop workspace Campaign views now include a four-lane Board beside Trail for Lead, Observed, Reproduced, and Verified claims, with refuted claims in a separate list. Equal-width, independently scrolling lanes show filtered counts, reuse Priority Claim cards with compact rating metadata and filtering that prefer the latest CVSS qualitative severity, and support inline Class and Rating filters; Trail and Board headings identify their active subview.
- Desktop workspace Campaign views use a consistently plural Memories label and align Memories and Runbooks headings with Highlights and Board.
- Desktop Quick Chat opens compact, collapsible, closeable chat cards from the left sidenav and stacks concurrent chats leftward from the bottom-right corner. Quick chats run in an unlisted internal workspace with authenticated introspection tools for querying and editing registered Beale workspaces.
- Desktop Agent Settings now includes an Archive view for archived Sessions and Channels. Hover archive controls replace sidebar activity ages, require confirmation, preserve durable research data, and allow both item types to be restored.
- Desktop Agent Settings Archive now lists closed Quick Chats and can resume their original app-server session and transcript in a reopened Quick Chat card.
- Research claims now carry an explicitly untrusted Informational, Low, Medium, High, or Critical rating in Desktop and iOS claim views. Claim notifications use that label in their title while lifecycle state still independently controls whether an alert is emitted.
- Channels now persist a shared resource index for files, runbooks, and memories. Agents can publish and inherit typed resource references across sessions, while the channel sidebar shows resource counts and transcript attachments open their shared-resource details. The left-sidenav channel list shows four entries by default and reveals additional channels through an animated Show more/Show less control.
- Added workspace-lifetime research Channels with a Workspaces/Channels left-sidenav switcher, durable transcripts, membership, human posting, explicit deletion, and a right summary sidenav whose subagent rows open the originating session's full subagent commentary view.
- The left-sidenav workspace add control now offers Create Workspace and Import Workspace; import selects an existing directory, opens its persisted Beale state, and registers it in the workspace catalog.
- Campaign claim details now show evidence-backed reachability, operator-audited risk treatment, versioned CVSS vectors and assessed scores, affected assets and versions, and external security references. The app-server contract timestamp advances with a path-free security-tracking projection and capability, and the app-server runtime contract advances to v6 with finding schema v3 and memory-summary schema v5.
- Added a Google OSS VRP Research Kit with the official published OT0 and OT1 repository catalog, preserved repository-tier metadata, Google Bug Hunters OSS rules and report requirements, bundled refresh support, and Googlesource repository materialization.
- Added a canonical research-claim ledger that preserves one stable ID as a proposed Lead becomes an evidence-backed Finding. Profiles define research-agnostic classifications, including isolated and composite security findings plus mathematical conjectures, theorems, and counterexamples; evidence-gated promotion, reproduction, independent verification, reporting, disclosure, staleness, and component relationships remain append-audited.
- Desktop and Beale iOS canonical workspace views now transport and distinguish reusable knowledge, Leads, and Findings. Campaign projection consumes those same claim identities, and the app-server/WebSocket contract advances to v5 with claim-ledger capabilities and path-free v2 notification/catalog schemas.
- Desktop Appearance settings now persist Solid, Semi-Transparent, Gradient, and Blur background preferences, with Gradient selected for new installations and Solid preserving the original window surface. Semi-Transparent provides a persisted 10%–90% transparency selector defaulting to 50%, Gradient blends the active Session Heat color into a full-width theme-specific wash, and Blur requests the native macOS or Windows window material where supported.
- Beale iOS workspace views now link their live memory count to a path-free, text- and type-filterable memory catalog, and active session inputs now switch inline to pending shell or computer-use human approval actions.
- Workspace memory now uses one canonical Enabled backend with knowledge, claim-ledger, and campaign-track behavior, plus Disabled. Legacy app-server v1, v2 Shadow, and v2 selections normalize to Enabled without deleting stored data; legacy claim-shaped memory and finding rows migrate idempotently into the stable ledger and remain available for audit.
- Workspace Settings persists memory as Enabled or Disabled per workspace. Disabled removes knowledge recall, claim, campaign, notification, and Dreaming behavior from new sessions without deleting stored state; registry migration 11 records the selection.
- Beale iOS now uses the Desktop Beale artwork as its home-screen icon and adds a Settings destination with horizontal General and Connections views. Notification preferences live under General, while launch and Settings present saved app servers as a selectable connection list with a dedicated Add Connection flow.
- Desktop Remote settings can now detect the host's Tailscale MagicDNS name, configure a dedicated HTTPS Tailscale Serve listener for Beale iOS, persist the connection, and restart the loopback-only app-server with separate local and advertised endpoints.
- The Windows and macOS app-server tray menu can now show a versioned iOS connection QR code, and Beale iOS can scan it with the camera, validate its HTTPS origin, provision the operator token into Keychain, and connect immediately.
- Desktop and Beale iOS can now attach to and steer the same active app-server session concurrently. The app-server fans one hosted worker event stream across independently authenticated clients, retains runs when one device disconnects, and exposes operator-authenticated attachment-token minting for mobile joins.
- Beale iOS can now opt into local research-attention alerts. Product-level claim lifecycle and staleness determine urgency independently of research-profile semantics, with confirmed sink-role flow endpoints as the bounded knowledge signal. Active session views check immediately, iOS schedules best-effort background refreshes, and the app-server exposes a path-free canonical feed without memory bodies, evidence, attributes, or host storage metadata.
- Beale iOS session rows now open prompt and transcript views; active views follow the canonical cursor-based transcript feed for new commentary and final responses.
- Beale iOS now opens its Workspaces catalog after connecting, expands each workspace from its three newest named sessions to its full bounded catalog, and uses the leading Workspaces menu action to return from nested workspace or session views.
- Added a basic native Beale iOS client under `apps/ios` with HTTPS Tailscale Serve provisioning, Keychain-backed operator authentication, strict app-server compatibility checks, and authenticated workspace and live-session catalogs.
- Workspace Campaign view now visualizes authorized assets, durable memory, canonical findings, runbooks, and reports; ranks uncovered assets, unsupported claims, lifecycle gaps, staleness, and contradictions; and opens the highest-value gap as a prefilled research run.
- Runbook views now support inclusive start/end cell selection in addition to whole-run and single-cell execution, allowing a repaired late failure to continue without replaying successful prefix cells.
- app-server-backed findings now expose an evidence-gated lifecycle from hypothesis through observation, reproduction, independent verification, report readiness, disclosure, rejection, and source/environment staleness.
- Added an authenticated app-server host control plane for Desktop, Beale-iOS, and future clients to list path-free workspace summaries and read bounded canonical memory, sessions, updates, events, collaboration, and capture metadata through app-server's versioned protocol.
- Specialized workspaces now expose an active-kit-only dashboard view with a shared refresh form. HackerOne re-imports current program resources, rules, and guidance; Apple and Google OSS refresh selected repository metadata plus bundled rules and guidance; MSRC refreshes bundled rules and guidance while preserving manual resources and repository checkout metadata.
- Research Kits formalize General, HackerOne, Apple Security Bounty, Google OSS VRP, and MSRC workspace creation behind typed resource, scope, rule, and repository-catalog acquisition metadata. The selected kit is immutable workspace metadata, survives registry removal and re-import, and appears read-only beneath Research Profile in Workspace Settings; registry migration 10 records it for known workspaces.

#### Changed

- Grouped native tools into six optional features enabled by default: Source, Provenance, Knowledge, Claims, Runbooks, and Reporting. Each has compact usage guidance; file operations and shell execution remain core tools. Agents load feature schemas on demand.
- Added core candidate-file write and exact-text edit tools, with bounded output and hash checks for replacing existing files. File reads now return a content hash.
- Desktop workspace and registry persistence now runs through allowlisted app-server operations. Beale retains synchronous compatibility facades and in-place database migration while no longer importing SQLite, issuing SQL, or owning database handles; the shared app-server contract advances to v16.
- Agent Plugin stdio runtime materialization now expands standard plugin variables in arguments, provides reserved `PLUGIN_ROOT` and `PLUGIN_DATA` environment variables, and rejects plugin attempts to override them.
- Desktop automation details now label the right summary sidenav Automation and show the configured Interval above a divider-separated run history.
- Beale iOS New Research model controls now use dropdowns populated from a path-free app-server catalog of connected providers, label the host's default provider and Lead/subagent models, and restrict collaborator reasoning choices to the selected model's supported levels.
- Beale iOS research-attention notifications now trigger only for Medium or High findings whose lifecycle status is Observed, Reproduced, or Verified; leads, knowledge nodes, other ratings, and other statuses remain silent.
- Campaign side-catalog Findings headings now distinguish total and Unrefuted counts, while Leads show only their total because refuted claims have already become Findings. Compact Finding and Lead rows show rating and claim maturity in their lower-left metadata, preferring the latest assessed CVSS qualitative severity and marking it with the numeric score before falling back to the untrusted rating.
- Desktop report editing now uses the dark primary content surface with the session commentary area's auto-hiding inset scrollbar and position-aware top and bottom scroll fades, uses a distinct triage-style size hierarchy for each Markdown heading tier, derives its display title from the first Markdown line without markup, and presents persisted Editing, Submitted, Reviewing, Rejected, or Accepted triage status above Packet and Recording attachments in a session-style report summary sidenav. Clicking one report block replaces it with a height-matched raw Markdown editor that saves through a revision-checked host contract; multi-block selection and the instructional label are removed. A narrower floating squircle beneath the active block sends block-scoped agent edit requests without model or safety dropdowns. Either attachment row opens a file chooser and replaces its existing attachment when selected; recordings accept bounded audio and video files but are not created automatically by the agent. Opening a report also adds a report-specific Quick Chat beneath the summary; Quick Chats now animate when entering or leaving the dock. Its header uses a report icon and the report title without an editing prefix, it stacks with existing chats, closes while Agent Settings is active, cannot otherwise be closed until the report view exits, and always uses Auto-Review without a safety-mode selector.
- Commentary tool-call groups now remain collapsed by default, including the latest group.
- Runbook tool rows in Commentary now identify the analyzed cell selection, runbook title, or list query while their details are collapsed.
- Commentary tool rows now surface runbook execution selections, claim-list filters, finding transitions and readiness targets, channel identities, resource-catalog operations, subagent wait durations, memory identities, and consistent present-progressive file-read labels.
- Desktop Quick Chat cards can now be resized from an invisible top-left hit target while remaining anchored to the bottom-right dock, and their shadows render without dock clipping. Their divider-free headers, darker rounded chat history, input text, and provider icon share an aligned 10px visual leading edge without doubled frame padding, while the shell matches the raised composer surface. Their borderless squircle composer keeps a minimal outer inset, sits flush with the bottom edge, and uses the workspace-independent placeholder `Any topic, any workspace`. Empty chats show a compact centered Beale mark and note that they will be archived automatically.
- Desktop session input dropdowns now use flat, evenly spaced controls at the bottom left in Model, Collaboration, and Safety order; report refinement inputs omit Collaboration, while Quick Chat omits both Collaboration and Safety and always uses Auto-Review. Collaboration has a leading icon, model and collaborator-count labels use the muted-strong text color, and all three session controls highlight their text on hover. Auto-Review uses the muted text color at rest while Danger Mode retains its red treatment. A compact gray progress donut beside Send shows current root-agent context-window usage, replacing the Context row in the summary sidenav.
- Desktop session Commentary now receives root-agent events, compact subagent lifecycle summaries, and bounded collaborator usage telemetry until a subagent is opened; an opened subagent loads only its own commentary alongside the root, and projected incremental cursors advance across omitted child rows without repeatedly transferring them to the renderer.
- Desktop workspace navigation now keeps eight recent runtimes warm, applies workspace and direct-session selection before host reads complete, sends a lightweight loading memory projection for the first workspace paint, defers secondary channel loading, and returns initial session Commentary before asynchronously enriching it with the session memory catalog.
- Desktop New Research is now a distinct state of the regular session workspace and shared Commentary surface, so starting a run transitions into live session commentary without swapping between independently rendered views.
- Collaboration now always uses the team-enabled, balanced runtime posture; the Mode and Intensity settings are removed. New Research and active sessions show collaborator provider icons, singularized collaborator counts, and Simple or Advanced mode in a compact selector beside the lead model; one collaborator using the lead model instead shows muted Self-Collaboration without a count. Its squircle dialog uses Settings-style rows to select subagent mode, add or remove collaborator models, and configure a non-empty set of compatible Discoverer, Prover, Reviewer, and Reporter roles per collaborator, defaulting to All Roles. Each spawned Advanced subagent still receives one role designation, while bounded Discoverers provide continuous, non-duplicative scouting alongside separable proof, review, and reporting work. New collaborators prefer an unused provider and that provider's configured large model.
- app-server repository discovery now uses host-supplied user-global repository Resource paths instead of treating the workspace directory as a source checkout. Workspace Dejunk relocates misplaced Git repositories into the global repository store and transactionally rewrites matching Resource and artifact references; the app-server runtime contract advances to v12 with explicit clone-mode and repository-consolidation app-server capabilities.
- Refreshable Research Kit tabs now appear at the far right of the Desktop workspace top-level view row behind a vertical divider.
- Workspace Campaign Highlights shows a horizontal priority-claims strip with equal-height cards, status-colored Lead or Finding icons, maturity metadata, model authorship, and scroll edge fades. The campaign summary counts, momentum card, evaluation metrics, map, prioritized-work panel, and duplicate claim ledger are removed from this view.
- The Desktop left sidenav now separates its Workspaces and Channels tabs with the same vertical rule used by the app header.
- Active Desktop session tool rows now retain present-progressive labels after individual results arrive, singular file and command rows align with surrounding commentary spacing, and commentary lists leave more space beneath the final message.
- Session summary Lead and Finding counts and Session Heat calculations now exclude rejected claims, while Campaign list headings show the active claim count alongside each projection's complete history.
- Research goal suggestion generation, caching, and selection now run as authenticated app-server operations over canonical workspace, profile, session, and memory context, allowing Desktop and non-Desktop clients to share the same versioned behavior.
- Campaign runbook rows now color their icons from the latest execution result, use larger space-separated execution and metric labels, and show right-aligned model authorship.
- Runbooks now appear as one scope-aware list inside Campaign with an All Runbooks or No Runbooks filter. The standalone Runbooks sidenav view is removed, summary Runbook actions enter a runbooks-only Campaign projection, and selected runbooks open as nested Campaign details.
- Expanded Campaign Memory rows now show an inline database icon colored by memory status: amber for neutral, green for positive, red for negative, and muted for unknown.
- Subagent list rows now use status-colored robot icons for completed, interrupted, and errored agents, replacing them with the existing animated spinner while an agent is active.
- Expanded Campaign Lead and Finding list icons now use claim-maturity colors: muted for Lead or Observed, amber for Reproduced, green for Verified, and red for Refuted.
- Session summary Lead, Finding, and total Memories actions now enter Campaign with matching dropdown selections and show only the requested catalog lists.
- Session summaries and expanded claim lists now use distinct lightbulb Lead and verified-badge Finding icons; list icons flow inline with naturally wrapping titles.
- Selected Subagent commentary headers now place the live status spinner or dot immediately before the subagent name.
- Selected Subagent commentary headers now show the subagent name alone as the primary row, with muted provider and model identity directly beneath it.
- Subagent detail list status spinners and dots now appear immediately before the subagent name, with timestamps remaining on the right.
- Subagent detail lists now place model identity beneath the message preview on the right and show the active `#channel-name`, or `No Channels`, on the left.
- Campaign Lead, Finding, and Memory rows no longer show a trailing status dot; their textual metadata carries lifecycle status.
- Campaign claim rows now comma-separate projection/maturity from untrusted rating/classification in one label while retaining wider spacing before model authorship, and Memory rows combine their type and current status into one label.
- Campaign claim rows now show projection and maturity first, followed by one untrusted-rating and classification label, while retaining model authorship on the right.
- Campaign memory-type dropdown options no longer show leading dots, and model authorship is aligned to the bottom right of Lead, Finding, and Memory rows.
- Campaign search places an All Claims filter beside All Memories, with explicit No Claims and No Memories choices. Selecting Leads, Findings, or a specific memory type switches the opposing filter to its visible No state.
- New Research categories are suggestion lanes driven by compact campaign momentum, tracks, gaps, contradictions, and prior evidence; they no longer constrain the resulting live session. Add Context now expands selected goals into more ambitious, open-ended objective briefs with room for sink analysis, bug history, reachability, variants, primitive composition, and paired positive and contrary evidence obligations.
- Session Heat now follows the highest untrusted rating among session Findings: Low, Medium, High, or Critical. Informational findings, Leads, and knowledge-memory nodes do not add heat.
- Session summary sidenavs place Subagents above Runbooks and show separate Leads and Findings rows with right-aligned non-zero rating counts. The combined Medium-or-lower bucket names its highest present rating and adds a trailing minus only when lower ratings are also included.
- The channel summary sidebar is split evenly into Members and Shared sections. Agent channel messages are now short, conversational updates, with reusable detail moved into clickable shared-resource attachments instead of repeated artifact bodies.
- Channel content now uses the application's normal typography throughout, and the compact in-content header shows only the channel name while retaining its topic as durable agent context.
- New channel names are now canonical lowercase slugs containing at most three dash-separated words across human and agent creation paths.
- Channel rows in the left sidenav now match workspace-name typography and omit per-channel descriptions, leaving a regular-weight name and activity age.
- Replaced session-scoped Rooms with non-blocking Channels. Agents inspect and reuse relevant workspace channels before creating new ones, inherit prior transcripts and subagent results across sessions, and continue when an individual collaborator is unavailable or rate-limited.
- Opening Agent Settings now always starts on General instead of retaining the previously viewed settings section.
- Beale iOS workspace views now expose Claims separately from Memories, prioritizing Findings above Leads with classification filtering and canonical claim details.
- Campaign now owns Trail, Memory, and Runbooks as second-level workspace views. The previous Campaign graph is Trail and remains the default Campaign view.
- Header workspace and view labels now use the same explicit 26px vertically centered control box as the adjacent icon controls.
- The Settings header follows the active view with its General, Appearance, Remote, Providers, Ticketing, Profiles, or Computer Use icon.
- Existing workspace dashboards now open on Campaign and place Settings last. The former Overview view is named Settings and uses the workspace-named Settings heading, while New Workspace keeps Settings as its first step.
- Settings views now use the same main panel background as Workspace, Automations, Reporting, and Plugins across every window background preference.
- Campaign's detailed Lead and Finding lists now match compact memory rows: titles remain primary, descriptions stay in detail views, classification IDs become human-readable type names, and lifecycle status appears as a trailing semantic-color dot.
- New Research collaborator selectors now grow leftward as flat, edge-aligned controls in a single row, use their provider icons as evenly spaced separators, and expose collaborator removal inside each selector's model menu.
- Right-sidenav summaries now show one non-zero Claims row with separate Lead and Finding totals, keep Memories beneath it alongside the other resources, collapse the complete memory-type breakdown behind Show more by default, and open Memories directly at Campaign's first memory-type list.
- Right-sidenav runbook summaries now show only non-zero revision and completed-run totals, comma-separated.
- Desktop's right-side Memories view is now Campaign, with session- and workspace-scoped Findings and Leads listed ahead of durable memory and opening into canonical claim details.
- Removed the app-server CLI execution hop. The app-server now hosts session runtimes in isolated workers with direct event/control messages and executes canonical app-server operations in-process; the former `cli` workspace moved to `packages/app-server-runtime`, and its optional executable is only an app-server client.

- Beale iOS session transcripts now match the Desktop commentary hierarchy: assistant commentary and final responses render as flat output, user input remains a compact right-aligned bubble, and canonical reasoning summaries render as muted thought rows with the shared Lucide Brain icon.
- Accepted live steering is now written once at the app-server control boundary so Desktop and mobile reconcile the same canonical user message by correlated request id; Desktop also reconnects its downstream transport without finalizing a session that remains active through another device.
- Beale iOS now uses the Desktop dark appearance and lands on the connected app-server's workspace and session catalog without offering mobile workspace creation.
- The app-server now exposes shared, decoded `/v1` server/session lifecycle DTOs for Desktop and iOS, returns origin-relative WebSocket transports compatible with Tailscale Serve HTTPS, persists its operator token across restarts, and keeps app-server runs attached with bounded opaque-frame replay while mobile clients disconnect and reconnect.
- The repository is now a pnpm monorepo. The desktop app lives in `apps/desktop` as `@beale/desktop`; the app-server engine and shared host runtime live under `packages/`, and app-server is the sole execution host.
- Desktop research runs now launch through the Beale app-server: the run engine requests sessions over the control plane, attaches to the client WebSocket, finalizes from the session catalog, and performs canonical one-shot operations through the authenticated app-server endpoint.
- The desktop protocol adapter now re-exports DTOs, constants, and decoders from the `@beale/app-server-runtime/protocol` package instead of restating them locally; Beale-side policy (required capabilities, hardened bootstrap parsing, pinned `beale` client identity) remains in `apps/desktop/src/main/appServerProtocol.ts`.
- The app-server now owns the single versioned session-launch mapping for Desktop, iOS, and future clients. Clients send workspace identity and logical run intent instead of host paths, storage locations, runtime arguments, plugins, provider policy, or arbitrary environments; the server resolves those values from the shared Beale registry and canonical app-server profile snapshots without receiving provider credentials.
- Desktop session detail, incremental update, capture-summary, and targeted event-detail reads now use the app-server control plane. The duplicate Desktop-owned raw Tailscale TCP catalog and its fixed port were removed; remote clients use the same app-server surface as Desktop.
- app-server now reconstructs model-visible workspace identity, authorization, scope, rules, research profile/workflow vocabulary, repository context, and report-refinement context from canonical stored state. Continuations and forks pin exact profile id/hash snapshots even after the workspace activates a newer profile.
- Built-in agent-plugin resources and capture/profile integrity checks now live with the app-server and app-server respectively. Desktop no longer derives capture paths, imports raw capture files, or carries a second plugin-resource tree.
- Desktop and the app-server now compare a shared UTC contract timestamp. Desktop gracefully replaces an older server, while a newer server causes Desktop to offer an application restart instead of attempting an incompatible session.
- The no-workspace launch screen now displays the Beale app icon above its heading, matching the New Research welcome view from the first rendered frame.
- app-server-backed session catalogs and lifecycle reads now use metadata-only contract-v4 queries. Initial display and polling use bounded event pages, collaboration cleanup uses current collaboration state, capture rows use metadata until detail is requested, and tool-event cache misses use targeted trace-detail reads.
- Live app-server research events are no longer copied into a second Beale trace payload; concise transcript projections remain durable while the canonical app-server event supplies on-demand detail.
- Renderer-facing app-server detail is capped by event count and serialized bytes before it crosses the process boundary; oversized individual events are projected to requestable summaries.
- Beale now supplies stable source-revision, execution-environment, and authorized-asset identities to app-server; campaign state drives typed research momentum before trace-text heuristics and reaches session startup only as a bounded state projection.
- app-server feature calls now require contract v4 runtime identity, schema versions, bounded-read and targeted-detail capabilities, and Beale validates memory-summary v3 runbook content/execution metrics instead of trusting compile-time casts.
- Runbook summaries and catalog rows now separate content revisions, completed runs, executed cells, and latest execution status instead of presenting execution persistence churn as content updates.
- Session Heat defaults now use revised Security palettes for Light and Dark plus revised shared Cream and Midnight variants.
- New Research now opens with the live-session commentary and steering composer instead of a modal, appears as a temporary active session in the workspace sidenav, and includes a centered profile-workflow suggestion chooser, Repeat, Goal, and Add Context controls above the shared input plus a hierarchical Collaboration control and aligned, stackable collaborator-model pickers below it.
- Session views now remain full-width while their commentary is empty and slide the right summary sidenav into view only after session content becomes available.
- New Workspace now reuses the main workspace Settings, active Research Kit, Resources, and Rules views instead of a separate onboarding dialog. Creation advances through explicitly unlocked steps with per-view validation, kit imports preserve the entered workspace identity, and the final Rules header creates the workspace.
- Connected-iPhone capture now stages a short-lived authentication token in the companion's app-data container and waits for the operator to open the iOS app, instead of launching or foregrounding it through `devicectl` when a session opens.
- Moved the iOS capture companion's Xcode project, Swift sources, metadata validation, and documentation into the dedicated Beale-iOS repository; Beale retains the desktop-side USB capture integration.
- Workspace rows in the left sidebar now expose a direct New Research action that switches to the owning workspace before opening the research dialog.
- Workspace Utilities now includes a confirmed registry-only removal form that leaves workspace directories, metadata, repositories, scoped resources, and app-server data intact.
- Loading session summaries now reserve duration, token, cache-hit, context, and memory rows with animated placeholders instead of briefly reporting zero memories.
- The workspace Rules tab now sits beside Utilities, uses the workspace name in its heading, and has balanced composer and Add Rule spacing.
- Workspace Guidance now opens as a vertically resizable Markdown preview and switches to an equally sized editor with an explicit Show Markdown action.
- Workspace directory management now appears as an inline field below Workspace Name, with a primary-directory indicator and compact controls for adding or removing secondary directories.
- Workspace repositories now retain their editable cloned directory and checkout revision metadata on the repository resource itself instead of creating a second local-path resource. Migration 26 attaches legacy checkout paths where possible and consolidates Path, Host, IP range, Account, and Credential ref resources into Other while retaining their former kind as compatibility metadata.
- Workspace resource tabs now match the workspace view tabs' padding, typography, and icon sizing, and repository Clone actions no longer have an outline.
- Workspace Settings now uses the workspace name in its heading and orders its metadata as Research Profile, Research Subject, Workspace Name, Description, then Directories.
- Workspace view tabs now show distinct left-side icons for Campaign, Activity, Resources, Rules, Memory, Runbooks, Utilities, and Settings.
- Workspace rules now use a durable append-only text list in a dedicated Rules view, while Resources define formal scope. Migration 25 moves legacy active Scope & Rules text into the rule list and clears the retired scope field; HackerOne imports use the configured default provider model to extract formal rules separately from imported scope resources.
- Workspace Description now reads from and writes to the primary workspace's `AGENTS.md`. New-workspace onboarding imports existing instructions, legacy stored descriptions migrate when the file is missing, and app-server receives them only through its standard workspace-instruction discovery instead of a duplicate stored scope-description context.
- End-of-session suggestions now come from three structured follow-up prompts captured with the session's final disposition and are persisted without a second model request. Ended sessions without captured prompts receive deterministic local continuations, and selecting a suggestion opens its complete prompt directly; suggestion loading no longer touches memory, artifacts, run history, or provider transport.
- Right-sidenav catalog rows now use compact elapsed-time labels for subagents, memories, runbooks, reports, and breakout rooms while retaining the full timestamp in a hover tooltip. Memory rows allow titles to wrap around their time and status, and replace description previews with heat-colored type and model-author metadata.
- The session Memory sidenav now groups records into one list per canonical memory type and orders type sections by configured session heat, then record count and profile order, matching the workspace Memory view. Memory rows rely on their section heading for type context, omit the redundant leading type icon and trailing type label, and show a semantic status dot beside the timestamp. The same polarity-based status colors appear beside state labels in Profile settings.
- Subagent catalog rows now present the response-colored name, muted provider icon, and muted catalog model display name together, falling back to the stored identifier for unavailable historical models. Creation time precedes a compact status indicator, with a spinner for active subagents and colored dots for terminal states. Subagent, Memory, Runbook, and Report rows keep transparent hover backgrounds while highlighting their text and top and bottom dividers with the response foreground color.
- Ticketing settings now includes a default-on Human In The Loop automation control. Disabling it automatically submits newly completed reports to the configured provider while durable submission records prevent duplicate tickets across refreshes and restarts.
- Automations, Reporting, Plugins, and Agent Settings now have transparent resting states in the left sidenav and reveal their former subtle fill on hover.
- Active header sidenav and bottom-panel controls now use the same subtle background as the workspace editor opener.
- Workspace views now center their content at the standard session width. Settings includes Directories inside its primary form, while the Activity Gantt and Resources, Memory, and Runbooks lists use the same centered maximum width.
- Computer-use approvals now use the compact inline steering overlay instead of a modal. Computer Use settings adds persisted Every Action and Once Per Session permission modes, defaulting to Every Action; session grants remain scoped to each approved target binary.
- General settings now includes persisted, enabled-by-default controls for session-ending, response, and New Research prompt suggestions; disabling a type hides its UI, and dedicated suggestion requests are not started while their surface is disabled.
- Agent Settings now includes a persisted Appearance view with Light, Dark, warm Cream, and dark-blue Midnight themes; Dark remains the default, and profile Session Heat palettes provide customizable variants with theme-appropriate defaults.
- Removed the session trace timeline, filters, and detail UI. Commentary is now always on, while General settings exposes a Debugging > Traces checkbox that defaults off and controls retention of optional diagnostic trace mirrors; functional, evidence, policy, and session-history records remain retained, and enabled traces stay available through run-detail queries.
- Workspace Settings now matches its Directories column to the session summary sidenav width, presents directories as a flat divided list, and lets users promote any directory to the persisted primary position while keeping the workspace storage root protected.
- Workspace Settings form labels, descriptions, fields, and save status now use the same 14px typography as the General and Profile settings views.
- General, Profiles, and Computer Use settings now use the application's normal font size instead of their previous compact typography.
- Provider Settings, Automations, Reporting, Plugins, and session views now share the Plugins-style centered loading indicator with regular-weight text.
- Runbook detail now provides whole-run and per-cell execution controls for the owning live app-server session, records Localhost, Device, VM, Web, or Other as the proof target plus the target OS for Device runs, persists each cell's latest status, duration, exit code, and bounded output, and surfaces healthy-runbook guidance. Auto-Review classifies proofing and denies proof commands outside a trusted runbook cell; `runbook.run` is the canonical model-facing proof execution path.
- Workspace repository resources now show whether a managed checkout exists and offer an in-place Clone action when it does not. Clone requests stay scope-bound, deduplicate concurrent acquisition, and use app-server's large-repository-safe asynchronous materialization path.
- Report summaries now carry typed submission-packet metadata from the app-server report catalog.
- Workspace model context now deduplicates scope assets already represented by the bounded Rules and Constraints text or by known local repository roots, while retaining asset-specific instructions, direction-mismatched assets, exclusions, credentials, and entries beyond the visible rules budget.
- The bundled default profile is consistently named Security in selectors and editable defaults. Security and Mathematics now present eight active memory types; Security combines new Source and Sink records into Flow Endpoint while retaining existing retired memory in resource views, and Profile settings hides retired type tabs.
- General settings now uses a centered session-width form layout with regular-weight typography, a larger evenly padded heading outside the raised squircle surface, and flat vertically stacked, right-aligned controls. Session View replaces Chat View, and a persisted Permissions form sets the default safety mode for new sessions while gating Danger Mode behind an explicit enablement checkbox.
- Provider settings now keeps provider tabs and the lead selector across the full main-content top row and centers its stacked acknowledgment, authentication, default-model, and optional-model forms at session width. The active provider's refresh action sits beside its header label instead of repeating in every tab, with the health indicator centered inside the refresh glyph. Forms use outside headings and descriptions with left-aligned option copy and right-aligned controls; each model has an adjacent reasoning picker, with large-model reasoning configurable and small-model reasoning read-only. Authentication presents subscription and API-key actions as rows and consolidates the acknowledgment prerequisite into an orange header warning.
- Session loading text no longer ends in a period, and Commentary now shows lone shell commands and file reads as directly expandable `Running <command>` and `Reading <path>` rows with hover-revealed animated chevrons while retaining the existing grouped-call behavior. Singular file labels abbreviate recognizable user-home prefixes to `~/` without changing the full path in tool details.
- Commentary repository searches now read `Querying <repository> for "<query>"` for one call and each expanded inner item, preferring configured display names and repository URL metadata over materialized checkout directories such as `default` or `app`, while consecutive grouped calls read `Searching X repositories with Y queries` using resolved result roots for the repository count.
- Commentary memory searches now read `Searching memory for "<query>"` for a singular call and `Searching memory with X queries` for consecutive grouped calls, with long summary text ellipsized at narrow widths.
- The workspace dashboard uses left-aligned, bounded workspace views, and the application header pairs the workspace name with the active view. Settings persists editable workspace metadata in place when a field loses focus; Memory and Runbooks reuse their detailed catalog rows and open the right detail panel with the same slide transition used by session sidenavs, while Utilities presents Settings-style Dejunk and Dream actions with live counts and progress states.
- Workspace Activity, Resources, Memory, and Runbooks now share a left-aligned, flat yearly heatmap: Activity tracks token usage, while Resources, Memory, and Runbooks track creation of their respective records. The Activity Gantt and Memory and Runbook catalogs remain full-width beneath it.
- Memory type indicators now use neutral grey instead of categorical profile colors. Types with configured session heat use the corresponding heat-palette color, and individual memory records resolve that color from their current state and any saved state-specific override.
- Workspace Memory now separates records into heat-ranked type lists with count-aware headings, four initially visible records per type, and animated Show More or Show Less controls.
- Workspaces now persist an ordered directory collection while retaining the original primary `workspacePath` as the `.beale/` storage and execution root. Registry migration 9 promotes existing workspaces to one-directory collections; new workspace setup opens before directory selection, requires at least one directory, and shares an add/remove directory widget with the workspace Settings layout.
- Header titles now carry the same workspace, settings, automation, reporting, or plugin icon used by their corresponding sidenav destination.
- Reporting's aggregate scope is now labeled All Reports, and Plugins now opens as a main-content catalog with its existing install controls, active navigation state, and centered settings-style plugin rows instead of a popup dialog. Automations, Reporting, and Plugins each show a settings-style title and description above their content.
- Compact session and workspace summary sidenavs now omit Runbooks, Reports, Rooms, and Subagents rows when their count is zero and use singular labels when exactly one resource is present.
- Breakout rooms now live in the session right sidenav, with a stacked Rooms summary button, a status-grouped Rooms tab, and the existing room transcript layout in a nested detail view instead of workspace-sidebar rows.
- Session search now opens as a fixed-height pill in the workspace-list header and filters matching sessions in place across registered workspaces, replacing the Find a Session navigation item and transcript-search dialog.
- Pruned the overlapping 4,300-line workbench catch-all and brittle renderer presentation/source-shape tests. Expensive process, SQLite, filesystem, and loopback-server boundaries now run serially under `npm run test:integration`; `npm run test:all` retains the focused critical suite while the default `npm test` stays fast.

#### Fixed

- Desktop session continuations now acknowledge and persist follow-up instructions immediately while the prior hosted process detaches, show a preparation commentary status, and replace provisional terminal responses with their canonical transcript record instead of rendering the same agent response twice.
- Desktop no longer synchronously spawns an app-server collaboration query for each live subagent commentary or room-status event. Queued room/member state serves the live projection, and projection failures are contained so a protocol timeout cannot crash Desktop or interrupt the app-server-owned run.
- Resumed Desktop sessions now load a complete workspace memory summary through the canonical app-server control plane and filter it by durable session links, preventing both `0 Memories` and renderer failure from incomplete catalog projections.
- On macOS and Windows, Desktop now attaches a menu-bar/tray controller to a compatible headless app-server when active research prevents replacing it. The controller exposes live session status and a safe restart action, then relaunches as the canonical tray host without interrupting the active session.
- Session token totals, input/output breakdowns, cache rates, and memory search/update counts now come from app-server-owned aggregates instead of Desktop event-tail subtotals or the latest root turn. app-server session migrations 6 and 7 backfill durable usage and deduplicated memory-tool activity so Desktop projection resets do not lower long-running counts.
- Desktop now imports and periodically refreshes canonical app-server session summaries for every registered workspace, so sessions created from Beale iOS appear in the Desktop sidebar without requiring Desktop to have created them first.
- Desktop now replaces an unresponsive resident app-server when its discovery record and lock verify the same process owner, escalating from graceful tray shutdown only when the verified stale host does not exit, and allowing canonical startup recovery to resume interrupted sessions instead of leaving the stale process blocking launch.
- Desktop and resident research sessions now contain the affected Node/Undici macOS `setTypeOfService EINVAL` socket failure instead of crashing the Electron host during long-running HTTP traffic.
- Beale iOS session transcripts now reconcile synthesized live events with their later canonical records, preventing messages, reasoning, responses, and tool summaries from appearing twice after polling or refresh.
- Resident automations now receive an app-server-owned authenticated introspection runtime, allowing session preflight, stop, and launch operations without unresolved Desktop-only endpoint placeholders.
- The resident app-server now scans canonical repeat schedules, starts one overdue automation attempt after downtime, and continues triggering later intervals without requiring Desktop to remain open.
- Canonical completed model-output and reasoning events now project back into root and subagent commentary for Desktop and iOS, including events produced while Desktop was detached from the app-server session.
- Beale iOS now accepts the current v3 canonical workspace-memory and notification schemas, restoring Claims and Findings lookup against current app-server hosts.
- Opening a Channel while viewing a session now preserves the first channel selection instead of clearing it when the session selection exits to the workspace context.
- Desktop now waits for its first renderer frame and explicitly shows and focuses the startup window, preventing a successful launch from remaining hidden behind other Windows applications.
- The tray app-server now uses a separate Electron profile from Beale Desktop, avoiding shared Chromium profile state between the two long-lived processes.
- Desktop live app-server commentary now updates only its active registry session timestamp instead of rebuilding full workspace snapshots on the Electron main thread, preventing large session stores from freezing the renderer during streamed reasoning and subagent previews.
- The tray app-server now uses a separate Electron profile from Beale Desktop, preventing its Chromium profile lock from leaving Desktop running without a window during startup.
- Live subagent preview messages now continue updating in the right-sidenav list while root commentary uses the efficient agent-filtered projection; the renderer retains only one bounded latest preview per unselected subagent.
- Busy Desktop sessions now broadcast active session metadata without rebuilding the full workspace snapshot, synchronize only affected active run rows into the global registry, keep incremental detail rendering interruptible, stabilize shell/header/sidebar props, and coalesce expensive right-sidenav summary updates while commentary remains live.
- The macOS tray app-server now holds an application-suspension assertion for its full control-plane lifetime, preventing memory-intensive research commands from leaving the listener alive but unresponsive under App Nap or process suspension.
- Right-sidenav session token and prompt-cache totals now include collaborator model turns while current-context pressure remains scoped to the lead model and auxiliary policy-model usage remains excluded.
- Opening and closing right-sidenav Subagent commentary now preserves the root session commentary projection and returns directly to the Subagents list without flashing or showing the empty detail-view chooser.
- Desktop session polling now yields before merging command-completion updates, keeps accumulated commentary rendering off the urgent status path, and no longer serializes full IPC payloads synchronously for performance instrumentation.
- Switching directly to a session in another workspace now applies the destination workspace snapshot and session selection atomically, preventing the workspace campaign view from flashing between sessions.
- Windows tray-host replacement now relies solely on the recoverable app-server discovery lock, so a legacy or orphaned Electron process without a discovery record can no longer silently block startup through Electron's separate single-instance lock.
- Active-session detail reads now attach directly to their existing app-server instead of entering launch or upgrade recovery. Desktop caches a validated server identity, retries transient read sockets without replacement, and refuses shutdown when session activity cannot be confirmed, preventing busy runbooks from triggering competing hosts or aborting their own session.
- Desktop runbook reads now stay off Electron's blocking main-process path, coalesce overlapping refreshes, and update at a bounded cadence. Large runbooks render cells progressively, reuse unchanged cell output, and collapse oversized source and output bodies so runbook interaction remains responsive.
- Concurrent app-server startup requests now coalesce; tray and headless hosts share an atomic discovery lock and exit when ownership disappears; duplicate tray launches exit silently instead of opening a blocking modal; and macOS establishes accessory activation before startup. These changes prevent orphan accumulation, replacement loops, and repeated Dock launches.
- Beale iOS hostname lookup failures now suggest reconnecting Tailscale on the iPhone and verifying that it uses the Mac's tailnet.
- Quick Chat now waits for provider settings and defaults to the configured preferred model for the Lead provider instead of the first catalog model.
- Desktop sidenav sessions are now ordered and aged by their latest message instead of their creation or process-activity time.
- Resuming a paused or stopped Desktop session now refreshes its workspace-registry status, restoring the active spinner.
- Pre-launch research suggestions no longer present Auto-Review or another shell-safety mode as an active prerequisite; legacy cached prefixes are removed before display.
- App-server goal suggestions now use the same host Codex OAuth credential bridge as research sessions instead of retrying an older app-server credential whose refresh fails.
- Detailed right-sidenav Subagent rows now retain channel participation metadata through the compact commentary projection, including for completed agents.
- Standalone and recovery tray-host launches now restore the enabled persisted Tailscale Serve port and advertised MagicDNS endpoint instead of falling back to an unusable localhost pairing QR code.
- On Windows, Show QR Code now creates and reveals its pairing window synchronously with the first tray-menu click before asynchronously rendering the QR payload, avoiding the foreground-activation race that previously required a second click.
- Desktop now validates the built app-server tray entry before launching Electron, preventing missing build output from accumulating inert Windows processes without a discovery record or tray icon.
- Saved provider API keys now unlock before the app-server starts on Windows, avoiding the session-start server restart and timeout; the interactive Safe Storage password warning remains macOS-only.
- Session summary and expanded Runbook catalogs now include existing runbooks revised by the selected session instead of only runbooks originally created there.
- Subagent commentary in the detailed right sidenav now uses the sidenav surface color for its top and bottom scroll fades instead of the main-content surface.
- The macOS app-server menu-bar icon now renders from dedicated transparent monochrome SVG artwork at standard and Retina scales instead of turning the opaque application artwork into a blank template square.
- Beale iOS now persists an independent app-server catalog and Keychain credential per connection, so adding, editing, selecting, or forgetting one connection no longer replaces or removes the others.

- Left-sidenav navigation now exits an in-progress New Workspace draft before opening a workspace, session, Automations, Reporting, Plugins, or Agent Settings, keeping the active item and main view synchronized.
- On macOS, provider credentials no longer request Safe Storage access at startup or while inspecting unused API-key providers. Starting a session explains the impending system keychain request in-app and unlocks only saved keys for its selected Lead and enabled collaborators.
- Opening a registered workspace whose primary directory moved or disappeared now shows a focused removal dialog instead of a raw filesystem error; removal unregisters the workspace without deleting files.
- Left-sidenav session search now keeps the Workspaces header at a fixed height, uses a padded leading search icon, sits flush with the New Workspace action, and sizes the padded input border-box without the previous right-side overflow or vertical shift.
- macOS now declares Beale's Local Network use for app-server-hosted research. This prevents NECP from returning a misleading `No route to host` when session tools connect to authorized local VMs; standalone tray-host launches apply the same branded bundle metadata, and the app-server contract advances so existing hosts are safely replaced.
- On macOS, the header Open with control now rasterizes Visual Studio Code's bundled application artwork instead of displaying Finder's blank bundle tile.
- Fixed completed subagents disappearing from session summaries and the Subagents catalog by retaining bounded lifecycle state in canonical collaboration reads and the renderer projection.
- Steering controls now honor the persisted Danger Mode permission gate: disabled settings remove Danger Mode from active-session pickers and reject attempted Danger Mode safety changes at the renderer action boundary.
- Campaign's detailed right-sidenav scroll fades now blend into the sidenav surface instead of the main content background.
- Right-sidenav memory update totals now include memories created during the session even when their creation is absent from the visible root trace, while avoiding duplicate counts for traced saves.
- Fixed Windows Anthropic sign-in by preferring the Agent SDK-bundled Claude Code CLI and falling back to host CLIs with a clear missing-dependency error. Managed provider keys now load before app-server startup, while OpenRouter key changes synchronize both Desktop preferences and the live app-server environment.
- Workspace memory summaries and campaign graphs now include only knowledge with an explicit membership in the current workspace. Same-subject knowledge from removed or separate workspaces remains available to agent recall but no longer appears as if it belongs to a newly created workspace.
- The optional app-server client now rejects or safely replaces stale control contracts, preserves structured and legacy server diagnostics, and routes non-default profile session operations with their explicit profile identity while leaving workspace profile selection authoritative to the host registry.
- Fresh knowledge-free workspaces no longer create retired finding tables whose foreign keys require the legacy memory graph; campaign initialization now links directly to canonical claims, while existing finding and claim-shaped memory rows still migrate idempotently.
- Canonical mobile workspace memory reads now resolve each workspace's durable research subject and active profile, restoring iOS memory counts and catalogs while keeping notification visibility aligned with Desktop.
- App-server upgrades, tray replacement, and Desktop connection-setting restarts now defer while research sessions are active, with a server-side shutdown guard preventing an in-flight session from being interrupted by a racing control request.
- Desktop now replaces implicitly launched headless app-server instances with the tray host on macOS and Windows, restoring the menu-bar or notification-area icon after early canonical operations start the server.
- app-server session runtimes now bind durable memory writes to their canonical session ID, while session summaries recover missing membership from successful canonical memory-tool receipts so live heat and memory counts update for sessions created during the app-server refactor.
- App-server sessions now retain the bundled profile's local read/write/process capabilities when the host adds explicit network authority, and Desktop reconciles terminal canonical session state into the workspace sidebar during detail polling.
- Desktop and Beale iOS session commentary once again includes compact tool activity such as `Read parser.ts`, `Read 3 files`, `Ran rg`, and `Ran 2 commands`. Desktop unwraps canonical nested research events, while iOS consumes a path-safe commentary stream that omits tool results, arguments, credentials, and host paths.
- Desktop session commentary now retains every distinct consecutive reasoning summary instead of replacing each run with only its final summary; identity-matched incremental snapshots still collapse to their latest value on Desktop and iOS.
- Beale iOS now applies the same root-session reasoning projection as Desktop: subagent transcripts stay in their own scopes, incremental reasoning snapshots collapse to their latest value, and reasoning duplicated by native commentary is suppressed.
- Desktop now launches the app-server as a macOS menu-bar process, upgrades legacy unmarked headless instances on first use, and uses template tray artwork that remains visible in light and dark menu bars.
- Windows terminal shell discovery now uses Windows path semantics even when exercised from a non-Windows development host.
- Electron-hosted app-server children now run app-server in Node mode, and canonical session reads use bounded update projections for workspace ownership plus each session's latest model-usage event, preventing the 30-second process-exit timeout and avoiding redundant readers or full event-history scans on large active profiles.
- Desktop research sessions now use the app-server's typed launch contract, show concrete startup failures, retain bounded app-server exit diagnostics in the session catalog, and replace incompatible background servers through capability-aware health checks.
- Desktop canonical session reads retry once after a transient app-server transport reset, and app-server launch provenance remains durable even when optional diagnostic tracing is disabled.
- The Windows app-server now launches as the tray-resident Electron host from Desktop and center-crops its landscape artwork before tray scaling, preventing an empty or undersized tray icon.
- app-server child-process shutdown and failure callbacks now isolate cleanup and finalization errors so a session-boundary read failure cannot escape into Electron's main process.
- Desktop iPhone integration now enforces a device-command allowlist that rejects companion process launches or termination, preventing reconnect loops from repeatedly foregrounding the iOS app.
- Session Heat palette selections, memory previews, workspace housekeeping cards, and active window surfaces now render the configured color directly instead of tinting it through a panel-border blend.

#### Security

- Enabled Electron renderer sandboxing, added a restrictive content security policy, denied popup creation, and blocked navigation away from the configured renderer origin or packaged application file.
- Newly started research sessions now render their submitted prompt immediately and show a setup-phase status while app-server initializes, retaining the usable session view instead of surfacing initial detail-fetch timeouts.
- Workspace removal confirmation now tolerates invisible and compatibility Unicode differences in otherwise identical workspace names while remaining case- and punctuation-sensitive.

- Auto-Review failures now retain bounded timeout, authentication, quota, model, provider, and response-shape diagnostics from app-server without exposing raw provider errors; malformed reviewer output receives one bounded repair attempt before remaining fail-closed.

- End-of-session next-step suggestions now read captured prompts and persist results through app-server's canonical session boundary instead of failing when the session has no legacy workbench run row.
- app-server context-compaction telemetry now uses provider-neutral language and reports the active model context window, so OpenAI-compatible providers such as xAI no longer inherit a misleading 200k context meter or OpenAI attribution.
- Switching directly between sessions now retains the prior session heat and palette while the next detail loads, then transitions straight to the newly resolved heat without briefly resetting to the neutral background.
- Completed sessions resumed after app recovery now show the successful terminal response instead of letting the historical recovery marker suppress an otherwise empty result area.
- Workspace registry loading now shows a compact spinner beside the Workspaces sidenav heading instead of adding a separate loading-text row to the workspace list.
- Header context labels now follow the main content edge when the left sidenav resizes or collapses, while clamping after the measured application-menu controls so narrow windows and display zoom cannot overlap the labels.
- Workspace opening now batches registry updates in one SQLite transaction, avoids re-synchronizing cached background workspaces or immediately reloading the just-updated registry, and mounts only the visible dashboard tab instead of eagerly building all hidden activity, resource, memory, runbook, and utility views.
- Connected iPhones reported by Xcode 27 as wired and paired with an idle CoreDevice tunnel are now discovered when a session opens; transient companion-session staging or USB-tunnel failures clear the renderer attempt latch so discovery can retry.
- iOS Device proof runs now expand an active connected-iPhone stream while the runbook is running and restore it when the run ends; expanded capture derives its column width from the available height and frame aspect ratio, with equal left and right sidebar gutters.
- Connected iPhone pixels now preserve their intrinsic aspect ratio while resolving both maximum width and maximum height against the measured remaining summary-sidebar row, preventing portrait frames from overflowing the dock.
- Kept an approved iOS 27 full-display ScreenCaptureKit stream active when the Beale Capture companion moves to the background by declaring the required `screen-capture` background mode.
- app-server session events and capture bodies now migrate out of repeatedly rewritten aggregate JSON into individually verified rows. Normal research appends update only bounded lifecycle state plus the new event, while corruption failures report an explicit preservation and restore/recovery path instead of the generic session-operation error.
- Selecting a breakout room or returning to the Rooms list no longer reloads the session detail projection and briefly flashes the compact summary sidenav.
- Automation editing now loads provider configuration and model catalogs when the view opens, keeps the lead model picker populated and editable, applies the editor field background to its dropdowns, and hides the New Research-only Add Context control.
- The Automations catalog now batches canonical session summaries by research profile and opens at most one lightweight profile reader per batch, instead of launching an app-server process and materializing a recovery-capable workspace runtime for every registered workspace.
- Breakout rooms no longer remain active after a subagent interruption or parent-session interruption; room state is reconciled from terminal member and session state across both app-server-owned and legacy persistence, including existing cached sidebar records.
- Opening a report now leaves its agent chat idle with a short, immediately visible Tab suggestion until the user sends a chat or inline request. Report views load provider settings and the model catalog before startup, so the idle composer remains enabled and uses the configured default provider's large model and reasoning effort instead of an empty “Off” selection or the first catalog model; its safety-mode selector is also available before the first message and applies the selected mode when creating the report run. Report identity, artifact file, revision, and editing requirements are supplied through model context rather than a synthetic visible prompt. Report refinement sessions split the workspace evenly with a lighter, divider-free report pane, compact content gutters, and a title-first header without redundant back or type labels. Inline editing supports Shift-joined ranges, Ctrl/Command-toggled highlights, and highlighted-only or report-wide edit scope; accepted changes refresh the transcript and launch a continuation unless app-server completes the requested revision and a following response turn.
- Live app-server approvals, transcripts, model metadata, collaboration records, notifications, and traces now share one ordered asynchronous session-write queue; SQLite lock contention is retried without escaping a WebSocket callback as an uncaught exception, while queued records remain immediately visible to Beale UI reads.
- Session summary sidenavs once again show app-server token totals, prompt-cache hit rate, and current context usage in Commentary mode; the compact renderer projection now preserves bounded usage telemetry and app-server model-session metadata updates are rehydrated from canonical protocol events.
- New Research goal suggestions now regenerate after any selection that leaves a workflow below its configured count, retaining unused choices and buffering fresh replacements so the list returns to four without repeating consumed suggestions.
- Workspace dashboards no longer expand inactive app-server session histories to assemble approval and notification UI; session summaries are reused and canonical approval/notification reads are limited to active host processes.
- Initial workspace snapshots no longer block Electron's main thread on app-server memory-summary setup; Dream housekeeping now loads after the workspace is painted and reports an explicit loading state.
- Workspace and session navigation no longer initializes macOS Keychain access for provider API-key storage; Beale now touches Safe Storage only when managed credentials are actually needed and removes empty credential files.

- Workspace dashboards now reuse versioned snapshots across open and registry-sync paths, avoid the redundant registered-workspace follow-up broadcast, ignore duplicate renderer deliveries, apply new dashboard state as an interruptible transition, defer the filesystem-backed Dejunk scan until after first paint with a loading state, and index timeline/resource relations instead of repeatedly rescanning the full workspace dataset.
- Tab-completion steering suggestions now remove dangling conjunctions and prepositions, strip additional result-summary lead-ins, and clip long context at a coherent clause boundary instead of producing fragments such as `and.`.
- Completed app-server sessions now retain the root agent's final response when a subagent already emitted its own final transcript, instead of suppressing the root response and leaving Commentary without a visible conclusion.
- Left sidebar scrolling is now confined to the workspace or settings item list, which fills the available height above Agent Settings, keeps list and footer controls aligned, anchors the complete scroll track inside the sidebar immediately before the main content area, and uses Commentary's activity-aware inset scrollbar and conditional alpha fades that reveal the actual live session heat background.
- Startup now reconciles cached active sidebar sessions through app-server without opening a workspace, app shutdown records live work as interrupted instead of failed with `Request was aborted`, inactive-session continuations complete their WebSocket handshake before Beale materializes or broadcasts the resumed snapshot, and active continuations no longer replay a prior attempt's terminal response on every detail update.
- macOS source launches now brand the project-local Electron bundle as Beale before startup and embed the Beale icon at the bundle boundary, preventing the stock Electron name and icon from appearing in the Dock during launch and shutdown.
- Shell approval decisions now append distinct app-server session events instead of colliding with the original pending record; legacy pending approvals are reconciled from their recorded resolution trace so completed Approve Once actions release the widget and steering composer.
- New sessions now complete the app-server WebSocket handshake before Beale performs synchronous registry and snapshot reads, preventing busy workspaces from starving the 15-second host startup window; nonzero host exits retain their actionable stderr diagnostic.
- Collapsed Commentary tool-call rows now show the actual one-line `shell.run` command with width-based ellipsis instead of the generic `Shell Run` label, including null-utility requests recovered from their bounded executed-shell result.
- Shell approval surfaces now appear only for actively running sessions; terminal-session suggestions generate automatically only when the currently viewed session ends, while revisits show an explicit empty state and user-triggered Refresh action.
- Selected New Research suggestions now disappear immediately, remain removed from app-server's durable cache, and inform subsequent generation through workspace-scoped selection history and semantic duplicate filtering.
- Beale introspection no longer exposes workspace creation, accepts only registered workspace selectors, or changes the foreground workspace while viewing and editing resources; expired HTTP tool requests are canceled before dispatch.
- Live app-server trace mirrors are now serialized into bounded asynchronous batches instead of synchronously spawning a growing session rewrite for every WebSocket event on Electron's main thread.
- A transient `session.get_update` timeout no longer replaces an already loaded session with a global renderer error; live detail refreshes retain the current view and retry with bounded backoff.
- Session navigation and live tool activity no longer stack stale full-session reads: renderer updates are cancelable, cursor-bounded, frame-coalesced, adapt to large histories, retry transient refresh failures, and avoid quadratic reasoning/payload work.
- Refresh session navigation after an app-server session reaches a terminal state, even when another session in the workspace remains active.
- app-server async protocol responses are no longer corrupted by retaining only their final two million characters; complete envelopes are assembled from UTF-8 byte chunks up to an explicit 64 MiB limit, after which the client reports a bounded response-size error instead of attempting to parse truncated JSON.
- Live app-server events no longer spawn full `session list` queries merely to determine whether a runtime is active; actual list refreshes use compact summaries, and malformed CLI responses report exit, signal, and buffer failures instead of presenting SQLite's experimental warning as the cause.
- App restart now atomically recovers app-server-owned active sessions and attempts as interrupted pauses, including recovery evidence and the existing unexpected-error presentation, instead of rediscovering them as still active.
- Switching sessions no longer runs app-server session and memory queries synchronously on Electron's main thread; initial detail loads avoid the redundant version query, duplicate memory-summary requests are coalesced, and active app-server writers no longer cause UI hangs followed by `database is locked` errors.
- Tab-completed session suggestions now replace vague status-only prompts with concise context from the latest user steering or the current research objective.
- Beale now allows only one desktop app instance; repeated launches restore and focus the existing window, while runtime and package identity consistently use the Beale name.
- Restart recovery now marks interrupted subagents and collaboration members as interrupted even when stale same-attempt events arrive late, and interrupted sessions receive an error final message reading `Unexpected error`.
- Active-session rounded-square pulses now remain visible across dashboard and session views whenever the workspace has queued or active research, with their original contrast restored through the transparent window sidebar.
- Dejunk no longer misclassifies paused research sessions as active; only queued or actively running sessions block workspace housekeeping.
- Agent Plugin MCP runtime overlays and the built-in Beale Introspection bridge now use app-server's `servers` configuration and newline-delimited JSON-RPC contracts, preventing new sessions from exiting or hanging before their first model turn.
- New Research goal suggestions now discard invalid surplus model candidates instead of failing the entire grounded candidate pool, and retries include the bounded host-validation reason when too few valid candidates remain.
- Restored native macOS copy and paste menu roles so Command-C and Command-V work in focused renderer content and editable fields.

#### Added

- Added OpenRouter provider settings, encrypted `OPENROUTER_API_KEY` management, the Pi-backed model catalog with `auto` defaults, API-key-only authentication UI, and routed-provider policy-risk preflight acknowledgement.
- Memory, Runbook, and Report detail views now show every model author recorded across the resource's revisions, with an explicit unrecorded state for legacy resources.
- Agent Settings now includes Ticketing with Local Reports Only as the default plus opt-in GitHub Issues and Linear integrations. Beale encrypts managed tokens in the host process, discovers accessible repositories or teams, and creates tickets directly from durable report Markdown.

- Workspace and session views now provide a real interactive PTY terminal in a separate 250px bottom panel. The terminal opens in the active workspace's primary directory, streams through a typed host boundary, closes with its owning window or panel, and defaults to collapsed behind a context-matched header toggle with animated vertical transitions.
- Workspace and session headers now open the active workspace's primary directory in a detected local editor. The compact control sits directly beside the details-sidenav button, prefers the system-configured editor when identifiable, falls back to Visual Studio Code, and lists only available editors with their native installed-app icons.

- Added an iOS 27 ScreenCaptureKit companion for showing user-approved physical iPhone pixels in the available lower-right space below the compact session summary over an authenticated, loopback-only USB tunnel; Beale detects the wired device and establishes the channel automatically, the frameless stream can expand to fill the detailed sidenav, captured frames remain transient, and capture stops when the session workspace closes or the host disconnects.
- Reports display attached app-server `submission.zip` metadata and can open the exact durable packet through a workspace-validated IPC boundary.
- Reporting now has a dedicated workspace sidenav destination below Automations, uses the same active background as workspace rows, and opens reports from a flat settings-style list with the report title, workflow status, and a dedicated Edit action. A user's first report request starts a report-scoped agent session that stays out of the workspace session list, presents the normal commentary and tool transcript beside the report, and accepts both chat-based and inline section change requests.
- Moved app-server session creation, attempt state, live events, capture import, lifecycle state, list/detail queries, and transcript queries behind the versioned app-server CLI protocol. Backend selection is per-session and never dual-writes the legacy Beale session tables.
- Added a versioned app-server CLI protocol client and an architecture ratchet that prevents direct app-server memory storage access from spreading beyond the explicitly recorded migration debt.
- Auto-Review denials now offer an inline Approve Once question in the affected session composer, backed by app-server's correlated per-command human decision flow.
- Added the Longshot suggestion workflow for Cybersecurity and Mathematics profiles, targeting evidence-gated reportable high or critical bugs in cyber and concrete paths toward major mathematical breakthroughs.
- Added a repeat schedule picker to New Research with a default No Repeat state and persisted repeat metadata on started runs.
- Added minute and hour interval options to repeat schedules.
- Added an Automations sidebar dialog for viewing and canceling scheduled repeat prompts.
- Added Beale Introspection tools to list and create workspaces, list sessions, launch sessions, and stop sessions; they appear under Optional Features in Agent Settings and can be disabled there.
- Added a first-class Agent Plugins manager with local/repository install paths, persistent enablement, removal, and v1 manifest/skill/MCP discovery surfaced from the left sidebar.
- Enabled Agent Plugins now extend app-server runs and tooling discovery through generated skill-dir, selected-skill, MCP-config, and MCP server allow-list arguments, with plugin MCP paths rewritten into a Beale-owned runtime overlay.
- Added Z.ai as a first-class provider with GLM-5.3 and GLM-5-Turbo model choices, official ZCode subscription sign-in/logout and execution, encrypted `ZAI_API_KEY` configuration, provider-specific authentication preference, provider marks, and a one-time policy-use acknowledgement for cybersecurity research.
- Added live Memory Dreaming phase tracking from preparation through synthesis, compact-context and provider retries, plan correction, validation, atomic application, and completion; the workspace Dream card now fades between centered phase messages.
- Added durable workspace-level research goal suggestions in workbench migration 23, with stale-while-refresh restoration across dialog and application reopen cycles.
- Added durable structured collaboration-room protocol state in workbench migration 22, including independent, challenge, response, synthesis, and completed phases; bounded challenge rounds; evidence references; confidence; uncertainty; proposed next checks; and a lead-owned room outcome.
- Added access-restricted OpenAI Daybreak Red (`gpt-daybreak-red-latest`) as an optional model. It remains hidden from model selectors and defaults until explicitly enabled in OpenAI Provider Settings.
- Active breakout-room members now appear as collapsed working disclosures with live durations and expandable, real-time subagent commentary and tool history.
- Added durable multi-provider breakout rooms for research sessions. New Research now configures adaptive collaboration, provider/model preferences, independent first passes, challenge rounds, and bounded team intensity; room membership and transcripts remain available from each session's Rooms sidenav.
- Added Grok 4.6 to the xAI research-model options with its supported low-through-xhigh reasoning levels.
- Added workspace Dejunk housekeeping beside Dream. Dejunk tracks files created since its last baseline, uses 10/50/200/1,000-file heat thresholds, organizes recognizable loose notes, PoCs, evidence, scripts, and scratch material under `research/`, and removes only large rebuildable trees or recognizable IPSW extractions outside `.beale`, symlinks, and detected Git repositories.
- Added a compact Research Surface to the workspace dashboard with authorized repositories and references, scope direction, index readiness, directly targeted session coverage, linked Memory counts, and last-researched recency.
- Workspace Gantt rows now show session results as outlined squares in a dedicated right-side column: green for terminal states without error, red for unexpected failures or app-close recovery interruptions, and red with a black diamond for provider safeguard failures.
- Workspace activity timelines now show every session-attributed Runbook revision as a blue circle and Report revision as a yellow diamond.
- Added first-class Reports as revisioned workspace Markdown artifacts. Session and workspace summaries show report and revision totals beneath Runbooks, detailed catalogs separate Complete and Stale reports, and selected reports render their full content in the right sidenav.
- The workspace dashboard now splits its main area between a workspace-named 12-hour activity Gantt and a centered Dream card. Session bars use pause-aware activity intervals, memory events retain their profile-defined type colors, and workbench migration 17 backfills legacy sessions with conservative intervals.
- The workspace dashboard now has a compact and detailed right sidenav for workspace-scoped Runbooks and Memories; shared detail views default to Workspace scope and do not offer Session scope from the workspace view.
- Completed sessions now show three session-grounded next-step suggestions in a compact three-row loading surface; selecting one opens New Research and streams an expanded prompt from that goal.
- Commentary and other Markdown trace prose now render inline and display LaTeX notation locally with KaTeX, including both dollar and `\\(...\\)` / `\\[...\\]` delimiters.

#### Removed

- Removed the workspace-information and session-summary bottom sheets; workspace and session names in the application header are now plain, non-clickable labels.
- Removed Beale's dormant project graph and local semantic-index stores, production fixture runtime, host tool/verifier executors, synthetic VM context model and schema, and duplicated Dreaming schema initialization.
- Removed Beale's legacy app-server stdio event/control protocol and its test-only compatibility switch; active sessions now use the versioned app-server WebSocket boundary exclusively.

#### Changed

- New Research and Automation collaboration settings now select Simple or Advanced subagent mode. Existing and legacy settings normalize to Simple, while active Advanced sessions expose coordinator phase, capacity, delegation recency, and blocked-gate status in the Subagents view.
- Automations now open as a main-content workspace view instead of a dialog, with All Automations and workspace scopes plus a centered settings-style list showing each automation's title and Active or Inactive status beside an Edit action. Editing opens a report-style content view on the owning workspace, shows the newest scheduled run's commentary by default, and provides a timestamp/status run history in the summary sidenav. Its standard session composer is prefilled with the automation prompt and restores the saved lead model, collaboration, and safety settings. Dashed empty-state outlines are removed, and disabled automations retain their schedule for later reactivation.
- Reporting no longer requires an open workspace: its catalog defaults to All Workspaces, offers workspace scope tabs with the same compact content spacing as Profile settings, and defaults to the currently selected workspace when entered from one. Cross-workspace report reads stay independent of foreground navigation; starting an edit session opens the report's owning workspace.
- The left-sidebar scrollbar now becomes visible on hover only when its measured list content exceeds the available height.
- Left-sidebar session rows now reserve their leading slot for active spinners or durable unviewed-result dots, keep relative time on the right during active work, and show only muted active spinners for breakout rooms instead of status dots.
- Commentary session loads now transfer only renderable message content and compact event/tool scaffolding; full tool inputs and outputs load on demand when an individual call is expanded, while Trace mode retains complete detail.
- App startup now leaves every workspace closed and presents the neutral No Workspace Selected view without loading copy; reopening a known workspace requires an explicit user action.
- Startup now paints a lightweight no-workspace renderer before requesting the full workbench bundle, then loads the workspace registry without blocking the central workspace view; credential, provider, profiling, and icon work is deferred off the first-window path.
- Consolidated Beale's app-server CLI and WebSocket wire DTOs in one adapter module, added CLI request correlation checks, and aligned WebSocket validation and errors with app-server's shared protocol-v1 contract.
- Moved auxiliary model-job routing and provider completion semantics, provider defaults, Agent Plugin registry/runtime assembly, source discovery and repository materialization, and Dejunk maintenance behind app-server protocol v1. Beale now retains only typed adapters, host credential injection, client-specific built-ins, and UI gating.
- Moved memory summaries, Dreaming prompt preparation and reversible persistence, runbook/report reads, and artifact resolution behind app-server protocol v1. Beale now adapts those operations for its UI and provider stream without directly reading or writing app-server knowledge tables, and optional run-process wrappers no longer intercept canonical protocol calls.
- Replaced Beale's app-server live event and control transport with app-server's versioned authenticated loopback WebSocket protocol.
- Dejunk now structurally recognizes large Xcode `DerivedData` variants, renamed DerivedData roots, and Xcode build/cache layouts at lower high-confidence thresholds while preserving source lookalikes and Git repositories.
- Sidebar breakout-room labels now use the same muted text palette as the session-list expansion control regardless of room status.
- New Research now starts user-written objectives directly by default. Optional Add Context generation produces a 100-250 word cyber objective brief capped at 4,000 characters, uses only a bounded set of relevant assets, memories, prior outcomes, and source coverage, and leaves authorization, profile, AGENTS.md, tools, and full memory context to app-server's runtime injection.
- Shell execution now supports complete platform shell commands, executable paths, and host HOME-family environment variables through app-server while retaining the selected Manual Approval, Auto-Review, or Danger Mode authorization flow.
- Main headers now separate workspace, session, and active breakout-room names with vertical dividers, and breakout-room views no longer render a duplicate room header.
- Active breakout-room names in the main header now match session-title styling, with brighter vertical dividers.
- Breakout-room names now display with each word capitalized in the sidebar and main header.
- Outbound agent-to-agent messages now render as right-aligned white bubbles in Commentary and breakout-room transcripts, while breakout-room incoming messages and outcomes use left-aligned dark bubbles with in-bubble provider, agent, display-model, type, and timestamp headers.
- Session transcript search now opens as a centered Find a Session dialog matching the New Research modal shape and surface color instead of a bottom sheet.
- Sidebar session lists now expand and collapse in place through animated Show N more and Show less actions matching summary-sidenav memory types.
- Beale now permits bundled and host-approved research profiles to use app-server repository search and file reads by default; repository search may target any readable host directory, including repositories outside the workspace, while configured repositories remain context hints.
- Removed borders from the Dream and Dejunk housekeeping buttons.
- Breakout-room messages now use provider-attributed rows at the standard Commentary width, with Working/Worked-style divider headers, clickable subagent names that open detailed Commentary, message-kind labels, and 400px fade-truncated bodies that can be expanded instead of colored side rails.
- Lead-provider routing now covers New Research prompt generation, workspace and session suggestions, Memory Dreaming, HackerOne scope review, and provider-omitted run starts instead of assuming OpenAI; Anthropic auxiliary work stays on app-server's official Claude Agent SDK and CLI boundary.
- Research goal generation now defaults to OpenAI's configured small model at low effort, reuses a measured per-revision context, requests structured grounded candidate pools, and deterministically ranks them for workflow relevance, novelty, and semantic diversity. Cybersecurity Chaining requires an evidence-backed confirmed primitive, while Reporting requires a confirmed chain with impact, reachability, and proof evidence.
- New Research now opens as a centered floating squircle dialog that layers its darker Suggestions surface beneath the right edge of its lighter prompt composer.
- Collaboration now uses atomic rooms with simultaneous independent-memo release, targeted peer challenge and response rounds, and lead synthesis. Cybersecurity and Mathematics select separate workflow-specific role recipes from their active workspace profile, and only Cybersecurity requires provider policy acknowledgements for collaborator readiness.
- Research profile catalogs now resolve through asynchronous parallel app-server processes and cache duplicate workspace/profile requests, avoiding main-process stalls when opening Profiles.
- Agent Settings now presents research profiles in a two-level Profiles view. Each profile defaults to an Overview tab with profile-named details and Heat Palette forms; Heat Palette shows one variant at a time, defaults to Dark, and pairs generic level guidance with right-aligned color controls. Aligned memory-type tabs open centered forms for editable details and immutable IDs, togglable possible states, and level-oriented session heat with read-only Dark-palette previews plus per-level multi-select state triggers that default to Any State and remain disabled until their heat level is enabled.
- Research profiles are now selected per workspace during onboarding, defaulting to Cybersecurity. Existing workspaces retain the previously active profile during registry migration, and workspace and session lists remain visible across profiles.
- Provider subscription sign-in and API-key configuration now remain disabled until the provider's cybersecurity acknowledgement is confirmed, with an inline risk-acknowledgement prompt beside each action. Unauthenticated and unhealthy provider views now expose a compact removal control that cancels in-progress authentication and shows removal progress.
- Main-session Commentary now places intermediate commentary and tool activity beneath a live `Working for` duration header and horizontal divider, then collapses that history behind an expandable `Worked for` header whenever the run is no longer active while keeping the prompt and final result visible.
- Provider policy acknowledgements become read-only after authentication, serving as one-time proof of risk review until the provider is removed.
- Completed-session suggestions now use a full-width flat section header with compact, flush-left, lightbulb-marked rows and white text-and-divider hover feedback instead of enclosing and per-suggestion cards.
- Session and workspace summary sidenavs now rank Memory types by effective session-heat impact and count, initially show at least four or all heat-impacting types, and vertically reveal additional types on demand.
- Provider Settings now persists a preferred Subscription or API key authentication source per provider, marks it in the authentication view, and sends that host-owned preference to every app-server run. Explicit subscription usage-cap and API-credit exhaustion errors may fall back to the configured alternate source.
- Provider Settings now labels the global selector “Lead Provider” and groups provider-specific Large, Small, and Reasoning selectors behind a compact white “Defaults” label.
- Checkbox and radio accents now consistently use the shared white text color instead of browser-default blue or muted per-view variants.
- Provider Settings body copy, statuses, acknowledgements, optional-model rows, and authentication dialogs now use the same base font size as provider dropdown labels.
- Provider Settings now separates Subscription and API key authentication into side-by-side live status areas for every provider. Subscription sessions can be forgotten through their official logout path, while API keys can be confirmed into OS-encrypted host storage or removed without ever rendering stored values or credential hints.
- Claude Fable 5 is now an optional Anthropic model enabled by default, while access-restricted Claude Mythos 5 can be enabled explicitly in Provider Settings; explicit Fable disablement is persisted.
- Provider Settings now labels providers by company name only, uses provider logos in view headings, and gives inactive provider tabs a clearer contrasting surface.
- Provider Settings model and provider default selectors now match the compact inline styling used by New Research, share the authentication action-button surface, use concise labels, and show model display names without appended IDs.
- Provider views now place model defaults in their headings and replace text status pills with compact healthy, unhealthy, or authenticating indicators.
- Provider Settings content now uses a flat, unpadded surface instead of an outer card.
- Provider views now place their policy description and acknowledgement under a dedicated Acknowledgment section heading instead of showing redundant source, transport, authentication, and boundary tiles.
- Provider policy acknowledgement checkboxes now use compact left-aligned rows.
- Optional provider models now use a flat, single-line checkbox list with detailed-sidenav heading typography.
- Daybreak Blue is now an optional OpenAI model enabled by default for expected Trusted Access for Cyber availability, with explicit disablement persisted separately from opt-in models such as Daybreak Red.
- New Research no longer exposes an independent-first-pass toggle; collaborative sessions always require independent room-member investigation before peer conclusions are shared.
- New Research collaboration settings now use a single right-aligned compact row with descriptive label tooltips and borderless, consistently sized dropdowns.
- Anthropic model labels now omit the implied leading `Claude` prefix, matching the existing compact OpenAI model labels.
- New Research now starts with the lead model as its required default collaborator. The default remains editable and becomes removable after another collaborator is added; Add Collaborator fills unused providers before stacking further models from a represented provider, while exact provider/model duplicates remain prevented across Beale and app-server routing.
- New Research now loads only the selected workflow's suggestions into a flat, borderless surface with left-aligned view buttons, separator-defined rows, and responsive top and bottom scroll fades. It pairs this with a borderless steering-style goal/prompt composer containing workflow, safety, and compact Goal and Generate toggles. Its model area separates the default provider's large lead model from an initially empty, explicitly added collaborator stack using inset squircle selectors. Generate is enabled by default and exposes footer actions to generate a draft or generate and start; disabling it starts directly from the manual prompt.
- Workspace Dream and Dejunk housekeeping containers now use squircle corners.
- The left sidebar now reveals breakout rooms only beneath the selected session, with vertical open and close transitions.
- Provider Settings view tabs now show each provider's mark instead of a generic key icon.
- The steering model and effort selector now shows the selected provider mark before the model name.
- Single-worker delegation now remains a normal Subagent. Breakout rooms are exposed only after at least two collaborating subagents share the room, and lead agents are directed to delegate a same-model representative rather than join personally.
- Breakout-room lists now load newest-first by room creation time in live detail, incremental updates, and workspace session summaries.
- Breakout-room participant pills now show each provider mark, formatted Subagent name, and collaboration role.
- Detailed Subagent catalogs and per-subagent sidenav headers now identify each worker with its OpenAI, Anthropic, or xAI provider mark and reveal the exact model on hover.
- Breakout-room agents now retain provider-attributed commentary and evidence-oriented outcomes in a dedicated session view, while policy acknowledgements are checked for every enabled cybersecurity provider before a collaborative run starts.
- Cybersecurity sessions now carry provider-specific policy-risk acknowledgements into app-server's authorization preflight: OpenAI requires Trusted Access for Cyber membership, Anthropic requires Cyber Verification Program membership, and xAI requires policy-use risk acceptance.
- Provider Settings now persists explicit cybersecurity policy-use acknowledgements for OpenAI, Anthropic, and xAI; Anthropic subscription authentication continues to require its Cyber Verification Program acknowledgement before sign-in.
- Cybersecurity reports now require an explicit confirmed vulnerability chain with reachability, impact, and proof evidence, preventing reports from being created directly from observations, hypotheses, or primitives.
- Grok reasoning summaries now render as ordinary text in Commentary while retaining reasoning provenance in the detailed trace.
- Detailed right-sidenav view tabs now expose a compact horizontal scrollbar when the open views exceed the available width.
- The workspace Dream panel now sits beneath a compact Housekeeping header showing memories created since the latest dream, fills a spacious rounded inset, reuses the active profile's window heat gradient without a card border, and raises heat at 20, 50, 100, and 150 new memories.
- The workspace Research Surface now uses a flat dashboard section with scope and research coverage counts in its compact divider header, plus contextual scroll fades around overflowing tile rows.
- Session activity duration is now tracked per execution attempt. Continuing a terminal session adds a new workspace Gantt row while the completed or errored row and its result remain immutable; migration 19 assigns existing activity intervals to their originating attempts.
- Workspace Gantt Memory, Runbook, and Report symbols now use a single-pixel separation border without an additional outer halo.
- Workspace summaries now include workspace-scoped per-type Memory counts and status breakdowns matching session summaries.
- Detailed Runbook, Report, Subagent, and Memory sidenav catalogs now omit empty result groups and show a single empty state when no results remain.
- Workspace Gantt timelines now use the latest 12 cumulative hours of session activity, collapse inactive wall-clock gaps, and expose their legend from a compact hoverable or clickable info control beside the Activity heading.
- Workspace Gantt session rows now use regular-weight titles, omit per-session duration totals, and form a contiguous grid rounded only along its outer edges.
- Post-session next-step suggestions are now stored with their completed session and restored immediately when revisited. Workbench migration 18 adds the durable suggestion record.

#### Fixed

- Z.ai subscription status now recognizes credentials shared by the official ZCode desktop app without requiring a separate CLI config file, and subscription sign-in opens ZCode's supported Model Settings flow instead of surfacing malformed CLI OAuth responses.
- Removed the lifetime collaborator-invocation cap. Collaboration is now limited only by concurrent subagent, breakout-room, and room-member capacity, so completed turns never reduce later delegation capacity.
- Research-goal suggestion requests no longer send the unsupported `uniqueItems` JSON Schema keyword to OpenAI Structured Outputs; duplicate grounding references remain rejected by host validation.
- Breakout-room transcripts now remain locked to the bottom as new messages and live subagent history arrive, while preserving the reader's position after an intentional upward scroll.
- Selecting a subagent from a breakout-room message now opens that subagent's Commentary directly instead of stopping at the detailed-sidenav view chooser.
- Session forks now preserve the original run's provider route so later continuations cannot lose their assigned Lead provider.
- xAI runs that prefer Subscription no longer fall through to an ambient API key when the OAuth credential is unavailable; API-key billing is exposed only after a recognized subscription usage-limit fallback.
- Active-session detail polling now uses a trigger-maintained per-run revision introduced by workbench migration 21 instead of rescanning complete trace and transcript content.
- Cross-workspace transcript search now queries each profile database once and applies the requested result limit globally while preserving complete workspace and match totals.
- Workspace actions now treat their returned snapshot as authoritative and rely on change broadcasts for registry synchronization instead of immediately reloading both resources.
- Removing a provider's final authentication method now clears its cybersecurity policy acknowledgement, while removing one of two configured methods preserves the acknowledgement and selects the remaining method.
- Provider Settings now shows an explicit loading state until provider statuses and saved settings are both available, instead of briefly reporting that no providers are configured.
- Provider Settings now waits for provider status and saved settings before choosing its initial view, then opens the available default provider without switching tabs during ordinary status refreshes.
- Provider subscription sign-in notices now clear automatically when refreshed status confirms authentication, without affecting active or unrelated provider sign-ins.
- Provider subscription sign-in now resolves the installed Codex Desktop CLI when OpenAI is absent from Beale's inherited `PATH`, uses Codex's standard local browser callback instead of device authorization, launches Anthropic's interactive official CLI in a visible Windows terminal, and prevents overlapping provider-status polls during authentication.
- OpenAI subscription forgetting now works when Codex Desktop provides the shared OAuth session but its bundled CLI is absent from Beale's inherited `PATH`.

- Large multi-repository sessions now support explicitly scoped, bounded repository searches with partial-result signaling, recover reasoning-only provider stalls automatically, validate model-specific subagent routes, and distinguish shell no-match results from command failures.
- Anthropic lead and subagent progress text now carries explicit commentary phases into session transcripts, with Claude-specific guidance to emit concise visible updates without exposing private extended thinking.
- Opening a breakout room in the selected session now preserves live room detail, while genuine session loads use neutral room markers instead of stale statuses that could make every room appear active.
- Selected-session breakout rooms now appear in the workspace sidebar as soon as live session detail records them, without requiring a navigation refresh.
- Repository searches across large multi-repository workspaces now use a bounded native Git path and respond to session interruption instead of leaving low-match scans running indefinitely.
- Anthropic lead and breakout agents now receive readable bounded evidence from governed tools instead of status-only result summaries.
- Git repository preparation now enables Git for Windows long-path checkout support, retries transient checkout publication and temporary-tree cleanup, reclaims abandoned partial checkouts, waits for terminated clone processes to close, safely reuses a concurrent checkout, and preserves the original Git failure when cleanup also fails.
- Persisted the Anthropic Cyber Verification Program risk acknowledgement across Settings navigation and made configured-account re-authentication perform a fresh official Claude CLI login instead of silently retaining the existing session.
- Session continuation now passes reconstructed fallback context through a private run-local file, preventing Windows `spawn ENAMETOOLONG` failures on long session histories.
- Subagents left unresolved by a parent session interruption are now reconciled as interrupted after workspace recovery instead of remaining active indefinitely; later intentional pauses still preserve genuinely active subagents.
- Removed application-level network profiles, destination allowlists, onboarding controls, per-run metadata, and app-server network vetoes. Beale now delegates network isolation to operator-managed system controls and migrates legacy network-policy columns out of its databases.
- Session-title provider failures now recover a concise title from the research prompt instead of leaving the session labeled `No Title Yet`.
- Scoped onboarding now retains a legacy workspace-placeholder subject ID when durable app-server memory already uses it, preserving Claude-first research memory when the workspace is later opened in Beale.
- Profile-aware memory totals now exclude unknown, negative, and terminal non-positive statuses, matching recommendation activity semantics.
- Recommendation jobs no longer load or expose app-server memory or memory-linked evidence context when the active research profile disables memory.
- Memory Dreaming now refreshes the workspace research profile before curation and refuses to invoke the model when that profile disables memory.
- app-server capture import now rejects missing, corrupt, mismatched, or workflow-incompatible research-profile provenance before importing artifacts, traces, or transcripts.
- Historical session views now use each run's pinned research profile instead of the workspace's current profile, including profile-defined session heat behavior.
- Session token totals and prompt-cache hit rates now count only active root-model calls, excluding Auto-Review, subagent, and other background-model usage.
- Chaining and Reporting goal generation now accepts natural wording variants instead of rejecting otherwise valid suggestions that omit exact validator phrases such as `primitive`, `chain`, `triage-ready PoC`, or `submission.zip`.
- Long Commentary histories now render a bounded virtual window with preserved follow-latest and search navigation, while incremental detail ingestion and repeated tool projection avoid unnecessary full-history map, sort, and array-copy work.
- Aligned the editable memory taxonomy with active-agent validation by defining root-cause keys as lowercase-hyphenated and treating source, sink, and asset chain relationships as recommended rather than mandatory.
- Memory Dreaming now requests one complete corrected plan after a model-output or pre-apply validation error, while retaining all-or-nothing application and persisting only a final failed attempt.
- Memory Dreaming can now atomically add bounded, evidence-supported structural attributes while merging, revising, or reclassifying memories, allowing legacy primitives to gain required root-cause metadata without losing reversible history.
- Dreaming reclassification now regenerates app-server's canonical type-derived node ID and atomically migrates or restores graph memberships, assets, tags, evidence, relationships, verifier contracts, and export references.
- Memory Dreaming now acknowledges in-progress runs in the workspace dashboard and persists sanitized pre-apply failures so provider, parsing, and validation errors no longer appear as inert clicks.
- Long-running sessions now commit incremental detail updates without transition starvation, keeping token totals, cache hit rate, and context usage current during sustained agent activity.
- app-server sessions now automatically resume from their latest capture after a terminal provider WebSocket error, suppress the transient error as a final response, and cap consecutive host-level continuation attempts at two.
- Session summary Completed subagent totals now include completed, errored, and interrupted agents, matching the detailed Completed list without a redundant Error subset count.
- Active-session rounded-square window pulses now use a fixed compositor-friendly loop instead of random per-cycle rerolls or research momentum, preventing animation jumps and timing changes as research state updates while remaining hidden when no session is active.
- macOS now reserves Command-V for native paste into the focused editable field, including repository URLs in New Workspace, while retaining Paste Steering as a separate explicit menu action.
- Commentary follow-latest scrolling now survives layout-driven tool expansion, collapse, and output resizing while still disengaging for explicit user scrolling.
- Session summary runbook and revision totals now include archived runbooks associated with the session.
- Session-scoped memory catalogs now show every memory linked to the current session, matching the Session summary even when a memory is reusable at workspace or subject level.
- app-server sessions now automatically apply Codex-compatible `AGENTS.md` guidance from the selected Beale workspace to root agents, subagents, and compatible continuations, while Beale also supplies bounded guidance to goal suggestions and generated-prompt construction so operational environment requirements are preserved.
- macOS fullscreen windows now remove the header space reserved for unavailable traffic-light controls while retaining it in normal windowed mode.
- app-server controls now carry acknowledged request IDs, record rejected or unacknowledged delivery, and defer safe steering recovery until the prior agent process exits while retaining bounded subagent results.
- Research traces now preserve app-server goal lifecycle, post-compaction checkpoints, and repeated-read/tool-loop recovery events from both live streams and flow-capture recovery without duplicating shared event IDs.
- Custom goal-objective derivation now preserves security-relevant identifier and glob syntax, joins hard-wrapped objective sentences, and distinguishes missing dispositions from disposition-driven continuations in the trace.
- New Research goal tiles now grow and wrap long model-generated suggestions within their card bounds.
- New Research recommendations now read persisted structural coverage without synchronously rescanning local repositories, and load bounded trace and verifier projections instead of full prior run details.
- Memory Dreaming now allocates model context fairly across every workspace node and up to 100 recent sessions, retries with a smaller profile after context-window rejection, and retries transient provider failures before surfacing an error.
- app-server continuations now restore compatible provider context from the prior flow capture and send only the new steering instruction, while retaining the bounded transcript reconstruction as a fallback for missing, legacy, or incompatible captures.
- Steering a completed app-server session now continues root trace turn numbering and carries prior root reasoning summaries, responses, and steering into the continuation context.
- Subagent counts and catalog statuses now follow only app-server lifecycle activity, prevent child tool result statuses from making running or interrupted agents appear complete, and mark unresolved agents from superseded attempts or terminal sessions as interrupted.
- Subagent lists now always show every child from the current session regardless of status.

#### Changed

- Session heat is now profile-defined: Cybersecurity retains its amber-to-red palette, Mathematics uses a cyan-to-violet palette, and Settings > Memory can override heat independently for each non-terminal memory status within a profile.
- Commentary tool-call descriptions now use sentence case instead of title case.
- Reordered the right sidenav summary into usage metadata, Runbooks and Subagents, and Memories sections divided by horizontal rules.
- Standardized Memories and Runbooks terminology across research profiles, including historical sessions whose pinned presentation metadata used profile-specific names.
- Mathematics workspace creation now always uses the Manual template and hides the HackerOne, Apple, Google OSS, and MSRC cybersecurity autofill controls.
- Research-profile selection now swaps between isolated app-server databases at `~/.beale/profiles/<profile-id>/memory.sqlite`; the user-global registry retains the active selection and filters workspace/session summaries to it. Existing unscoped research is not migrated.
- Removed the current-workspace information card from General Settings.
- Provider model selectors now include Claude Opus 5 and OpenAI `gpt-daybreak-blue-latest`.
- Provider settings now persist an authenticated default-provider selection, automatically assign the first configured provider, and preselect that provider for new research.
- Each configured provider now has persisted default large-model, small-model, and reasoning-level controls; large-model defaults seed research and OpenAI host jobs, while small-model defaults route session titles and Auto-Review.
- Provider settings now scale through provider tabs with per-tab refresh actions and an add-provider menu; choosing an unconfigured provider immediately creates its tab, shows authentication progress there, and retains the tab after confirmation.
- Configured-provider details now omit secondary descriptive copy while retaining the Claude Pro/Max API-billing warning.
- Renamed the lower-left Settings action to Agent Settings, added a static header identity showing Agent Settings and the active section, and removed duplicate section headings from the settings content.
- Settings content now fills the full main workbench area without the standard horizontal gutters and uses the chat view's compact content inset instead of appearing as a centered, deeply padded panel.
- Session detail actions and views now honor run-pinned memory, runbook, and collaboration feature switches; Memory Dreaming is disabled when memory is off while historical records remain visible and restorable.
- Memory summaries and Dreaming now retain per-node catalog compatibility across presentation-only and unrelated additive catalog changes, while isolating incompatible and non-security-lineage legacy rows.
- Research recommendations now derive active-memory status from the pinned profile catalog and reserve security-specific source/sink coverage ranking for the `security-research` profile lineage.
- Research subjects are now durable workspace bindings independent of mutable authorization ownership; explicitly named subjects retain stable cross-workspace memory identity when scope owners change.
- Beale now resolves app-server research profiles once per new run, stores the exact normalized snapshot and content hash, and pins continuations to that snapshot instead of re-reading mutable workspace configuration.
- Research workflows, suggestion counts, prompt guidance, memory catalogs, workspace vocabulary, presentation labels, and supported background-model job defaults now come from the active research profile; the bundled profile preserves Beale's security-research behavior.
- Added an explicit host-owned profile capability ceiling: shell and non-network effects remain the default, while trusted operators can allow additional built-in tool families or narrow effects without giving profile files authority to expand either boundary.
- Settings > Memory now presents the active profile's immutable catalog and configuration source instead of a misleading global security-taxonomy editor.
- Settings now replace the workspace sidebar and main workbench with section navigation and the active settings page, with a Back to App action and hidden workspace/session header identity.
- Returned app-server memory creation, correction, and relationship controls to root agents and subagents so durable persistence is decided by the active model with full research context.
- Replaced the New Research network-profile selector with the same Manual Approval, Auto-Review, and Danger Mode shell-safety choices used by session steering. Auto-Review remains the default, while a session's network boundary now comes only from its recorded workspace scope.
- Discovery, Chaining, and Reporting goal suggestions now load through independent concurrent model requests with per-section caching, errors, and retry, so one failed phase does not hide successful suggestions from the others.
- New Research is now a sliding bottom sheet with four model-generated goals in each of Discovery, Chaining, and Reporting, plus a custom-goal section. Selected phases carry into prompt generation; Chaining targets reportable chains with triage-ready PoCs, while Reporting requires an evidence-grounded report and `submission.zip` containing the PoC and supporting evidence.
- Memory Dreaming now uses GPT-5.6 Sol with high reasoning, applies the editable memory taxonomy while consolidating root-cause duplicates, receives bounded root-cause attributes and graph relationships, and can reversibly reclassify invalid nodes only when the target type's structural invariants remain valid.
- Launched Node-based app-server research runs with an app-server-only 128 GiB V8 old-space ceiling, without changing Beale or target-process environments.
- Reworked Memory catalog rows to align the chat's Memory icon, colored by type, with a regular-weight ellipsized title on the left, place the type label beside the standard-sized timestamp on the right, and show a two-line description preview with chat-styled inline code beneath; every memory type now has a distinct color across detailed memory surfaces while the default session summary remains neutral.
- Simplified Runbook catalog rows to a status-colored Runbook icon, regular-weight title, two-line description preview, and matching status label beside the standard artifact-sized timestamp, removing redundant metadata labels.
- Split the Runbooks catalog into counted Active and Archived lists with flat divider-separated rows, grouping draft and completed runbooks with active work.
- Ordered each Memory, Runbook, and Subagent status list newest-first using the timestamp displayed by its rows, with follow-latest scroll locking at the top of each catalog.
- Split the Memories catalog into counted Suspected, Confirmed, and Rejected lists with five-row previews, inline Show-More expansion, and flat divider-separated rows without status badges; drafts remain visible under Suspected and stale records under Rejected.
- Flattened Subagent catalog rows into divider-separated items with neutral names, a leading spinner for active work or status-colored robot icon for finished work, and matching colored status text beside each timestamp instead of card backgrounds.
- Split the Subagents catalog into counted Active and Completed lists, grouping interrupted and errored subagents with completed work and showing a dedicated empty state for either list.
- Memory selections now drill into the right sidenav with Back-to-Memories navigation and the selected memory title, matching Runbook and Subagent detail behavior instead of opening a bottom sheet.
- Added Find a Runbook and Find a Subagent inputs to their detailed sidenav catalogs without additional type controls.
- Added a Session/Workspace scope picker to the Runbooks sidenav, defaulting the detailed catalog to the current session.
- Replaced app-server memory storage tiers with one required subject plus accumulated session and workspace membership lists; saves and corrections append the current context automatically, search uses Session, Workspace, or Subject scope, and Beale renders those associations directly.
- Increased app-wide typography slightly, including rem-scaled text and fixed-size steering, picker, and shell-approval labels.
- Made Commentary the default root and subagent session view, with the full event timeline retained as the optional Traces view under General settings; subagent previews now follow their latest commentary or final response in Commentary mode.
- Added the Traces view's dynamic top and bottom scroll fades to Commentary, including updates while following new messages and expanding tool details.
- Added concise tool-use activity to Commentary, with a brain icon for every consecutive reasoning trace in both Commentary and Traces views, distinct subagent, runbook, memory, command, and fallback tool icons, present-progressive tool-specific labels, paired-result deduplication, plural summaries for consecutive repeated calls, nested disclosures for each call's input and output, and automatic expansion while a tool is the latest chat item.
- Preserved app-server `commentary` and `final_answer` message phases through live events and durable transcripts while keeping reasoning summaries as a distinct legacy progress fallback.
- On macOS, removed the duplicate File, Edit, View, and Window menus from Beale's in-window header and moved their New Research Workspace, Copy, Paste Steering, zoom, and window actions into the native application menu bar.
- Increased the steering input's resting height by one typed row and its auto-growing limit from six lines to seven.
- Combined the session composer's model and reasoning controls into one hierarchical picker with provider, model, and effort flyout menus, with redundant `GPT-` prefixes omitted from OpenAI model-name labels; matched the adjacent safety selector's chevron spacing and muted styling.
- Centered trace-list content and the steering composer within a shared 750px maximum width while keeping the trace scrollbar on the right edge of the full main content area, matching the composer's side inset to the right sidenav padding and its bottom inset to the main content's window-edge spacing.
- Moved session duration and usage statistics from the main app header to the Session summary card, where token totals with complete in/out breakdowns, cache hit rate with cached-token totals, and context percentage with current token usage appear in a divided unlabeled section; removed the model-turn and trace-event header counters.
- Replaced the default right-side research catalog with a borderless session summary card using balanced outer spacing and showing session memory totals with nonzero search and update activity counts plus primitive, chain, sink, and status-free Boring breakdowns with nonzero confirmed, suspected, and rejected counts on the first three categories, runbook and revision totals, and subagent totals with nonzero active, completed, and error counts at standard text size; detailed catalogs now expand into an animated 50/50 chat split and use closable icon tabs plus a filtered add-view picker for Memories, Runbooks, and Subagents, while the memory scope picker defaults to Session at the header's right edge and selected subagent chats and runbooks drill into the sidenav with Back-to-list navigation and follow new content without replacing the main agent chat.
- Increased header title line heights without changing font sizes so letter descenders remain visible.
- Changed the session composer placeholders to `Your move` for inactive sessions and `Steer the research` for active sessions.
- Kept the header session-title hover surface fitted to its text and padding instead of expanding across available width.
- Changed the header workspace name and memory-list type labels to regular font weight.
- Increased the content-surface and steering-composer corner radius to a shared 16px value, and tightened the steering action shelf to matching 4px bottom and right insets without leaving space beneath the composer.
- Reframed generated research directions around world-class researcher capability and broad subsystem-and-bug-class pairings, with prior findings used as context instead of binary prove-or-disprove objectives or prescribed workflows; host validation retries one nonconforming suggestion response.
- Goal-enabled research now persists and forwards the concise selected direction separately from the expanded research prompt, preserves it across continuations and forks, and derives a bounded objective directly from user-authored custom prompts when needed.
- New Research goal suggestions now prefetch in the background when a workspace or scope becomes active, refresh on later workspace activations and terminal research results, and remain cached for dialog reuse between research changes.
- Research prompt generation now derives source coverage from a bounded local structural index of scoped paths, components, entry points, sinks, and exact function reads instead of asset mention counts.
- Kept agent memory queries defaulted to current-workspace scope with explicit current-session and whole-subject overrides, while the detailed research memory catalog defaults to Session scope.
- The session header context meter now presents 200k as its default context ceiling instead of 372k.
- Beale now supplies the stable research run ID as app-server's provider session-affinity key across active turns and capture-backed continuations; app-server derives separate stable keys for subagents.
- app-server provider failures now retry in the same session immediately, then after one and two minutes, with later attempts capped at three-minute intervals; safety or cyber guardrails add transcript-aware safer steering or continue an obvious authorized false positive.
- Active sessions now replace the steering Send control with Stop.
- Memory Save trace rows now show the memory type and status above a Markdown-formatted summary.
- Memory Link trace rows now show their source, relationship, and target IDs with the recorded note beneath them.
- Subagent catalog rows now mirror Memory row styling with status-colored names, neutral inline status labels, two-line descriptions, and shared timestamp/scrollbar behavior; rows sort by app-server spawn time and follow new agents.
- Memory record details now open in the shared sliding bottom-sheet surface; memory catalog rows remain compact instead of expanding inline.
- Beale traces now persist app-server research output as `research_event` and present it under a Research filter; generated files and exports use the separate Artifacts filter.
- Deterministic fixture scenarios now describe exercised behavior (`multi_branch_trace`, `source_review`, `crash_artifact`, `scope_block`, and `verifier_pass`) instead of encoding hypothesis/finding lifecycle outcomes.
- The default attempt strategy is now `iterative_research`, and disclosure exports use `artifact_bundle` terminology.
- Added workbench migration 5 (`operational_trace_taxonomy`) to normalize legacy trace types, fixture aliases, attempt strategy, artifact bundles, and their search/graph projections.
- Beale verifier contracts and disclosure exports now target optional app-server memory node IDs instead of Beale-owned hypothesis or finding rows; run prompts and export bundles consume visible app-server nodes and evidence references.
- Added workbench migration 4 (`app_server_owned_research_memory`), which preserves runs, traces, artifacts, verifier history, and exports while clearing legacy target links that cannot be mapped safely to app-server identities.
- Session lists no longer compute or transport unused Beale-owned hypothesis, finding, verifier, policy, artifact, attempt-summary, or placeholder-cost aggregates.
- app-server memory summaries now enforce app-server's session, workspace, and subject visibility rules before returning nodes, relationships, references, or counts to the renderer.
- Trace selection no longer reconstructs Beale-owned hypothesis and finding records or renders their legacy CWE/priority inspector; trace details use recorded event payloads and durable knowledge remains in app-server Memory.
- Reordered the steering actions so an icon-only circular Filters control aligns with the steering text on the left while the tightly grouped model, reasoning, and Send controls sit on the right, with hover and focus backgrounds for the Filters and dropdown controls.
- Increased steering input and placeholder text size and matched its top, bottom, and side padding while leaving the action controls unchanged.
- Subagent trace views now hide the main-session steering composer and use the recovered vertical space for the trace.
- Newly selected research sessions now autofocus the steering input when their session view appears.
- Removed the steering helper status and session-action bar, retaining Filters as an inline composer action beside model effort.
- Standardized steering control typography and weight, muted its dropdown labels, preserved dropdown descenders, and padded the lower action shelf.
- Rounded both sides of the steering composer and removed the gaps around its text-input row.
- Changed the steering composer from black to the same raised grey surface used by the active sidebar view button.
- Moved the memory sidebar level and type selectors inside its full-width search field and matched them to the floating text dropdown treatment.
- Restyled the steering footer's model and reasoning selectors as floating text controls with adjacent rotating chevrons and upward-opening menus.
- Runbook selection now opens a native in-agent notebook view in place of the session trace, with Back to Main navigation, full Markdown rendering, syntax-highlighted code cells, and visible recorded outputs.
- Workspace summary, session summary, settings, and trace filters now use a reusable bottom sheet with bounded content scrolling, slide-in and slide-out transitions, and dismissal from the upper-right control or backdrop instead of redundant footer buttons.
- Subagent rows now remain in creation order instead of reordering on activity, strip Markdown decoration from message previews, and keep short preview cards stretched to the sidebar width.
- Split the steering footer's combined model/effort label into Pi-catalog-backed model and reasoning dropdowns; selections persist on the session and apply to the next active app-server turn or inactive continuation.
- Consolidated Memory sidebar filtering into one search, type, and level control row; memory level now defaults to Session and replaces the previous context pills.
- Moved app-server and Beale persistence to the user-global `~/.beale/memory.sqlite`, with explicit workspace ownership for operational scope records and in-database session/workspace/subject memory visibility. Existing data was adopted non-destructively and its source remains intact.
- Workspace backup archives no longer embed the shared global database; their manifest records the external database path and that it is excluded.
- Session header statistics now use rendered multiline hover tooltips that remain visible below Electron's draggable title bar.
- app-server model usage now carries Pi prompt-cache reads, writes, and hit rate through live turns and captures; Beale shows the session cache hit rate and moves context/token usage from the footer into the header before turn, event, and duration metrics.
- app-server response guidance now asks agents to write as sharp, curious research collaborators using concise, technically precise, cohesive prose, without narrating routine memory updates.
- Stopping an app-server session now cancels the root and all running subagents through the control stream before Beale falls back to process-group termination; model calls that produce no response events for three minutes are retried instead of holding the agent tree indefinitely.
- app-server agent sessions now compact older bulky tool results before context exhaustion, retry once with forced compaction after a context-window rejection, cap collaboration waits at one minute, and return leaf/idle waits immediately so root and child sessions cannot silently stall on irrelevant `wait_agent` calls.
- Background pulse momentum now recognizes app-server graph mutations and recent session chains instead of legacy Beale hypothesis/finding records.
- Subagent trace navigation now places Back to Main at the upper-right of the transcript instead of over the session sidebar.
- Trace detail modals now open from the trace icon only, leaving trace content selectable and copyable while preserving row hover feedback.
- Memory Correction traces now show type, id, and status metadata above their multiline payload summary.
- Memory Get traces now show the returned memory summary beneath their type and id metadata.
- Memory Search traces now show bounded, collapsible result-title lists beneath their query metadata.
- Session content-view controls now float without an outline at the upper-right of the session content area instead of occupying the main header.
- The main trace side panel now uses trace-scale typography, full-width two-line memory titles, and type-colored labels instead of colored card edges.
- The memory catalog now orders entries chronologically, follows new entries at the bottom, and shows status and updated time without confidence percentages.
- The session sidebar Memory and Subagents tabs now include active counts for faster orientation: Memory excludes stale records, while Subagents includes only pending and running children.
- Shell traces now show full multiline commands, bounded stdout previews using the file-read treatment, and full captured stderr messages using the standard error treatment.
- Agent response traces now use full Markdown block rendering with preserved line breaks and language-aware syntax highlighting for fenced code.
- SSH shell traces now show the remote command with an `SSH` transport pill instead of connection and authentication prefixes.

#### Removed

- Removed the unused per-session minute-limit control and its empty New Research settings section; new research remains unlimited by default.
- Removed the redundant app-server host-privilege warning banner from the New Research dialog; safety-mode controls and documented execution posture remain unchanged.
- Removed the experimental Shell Options and Developer sections from Agent Settings; host shell defaults and profiling internals remain unchanged.
- Removed Beale's background memory-curator launch flags, live usage/event handling, advisory-request presentation, and curator-specific model defaults.
- Removed HAM Mode, including its autonomous continuation scheduler, exploration/closure prompt workflow, retries, cooldowns, IPC and renderer surfaces, and shared contracts. Workbench migration 9 deletes persisted HAM metadata from the global database.

#### Added

- Added workbench migration 15 with immutable per-run Memory Dreaming profile and memory-catalog provenance; legacy Dreaming runs retain null provenance.
- Added workbench migration 14 with a durable research-subject binding; legacy workspaces adopt their existing subject identity without rewriting app-server memory.
- Added workbench migration 13 with an immutable, workspace-owned research-profile snapshot registry and nullable run provenance for compatibility with legacy runs.
- Added immutable app-server memory-catalog provenance so workflow-only profile changes can share compatible knowledge while incompatible catalogs remain isolated and legacy rows remain explicitly unrecorded.
- Added dynamic memory type, status, lifecycle, alias, attribute, evidence, and relationship handling across app-server execution, Beale curation, and the workbench UI.
- Added a synchronized right-sidenav toggle to the session header; it switches between the compact summary and detailed 50/50 sidebar, shows an empty first-view chooser for Memories, Runbooks, or Subagents, and returns to the summary when the final open view closes.
- Added per-session shell safety modes in the steering composer: Manual Approval requires a researcher decision for every shell command, Auto-Review uses the active provider's assigned small model and is the default, and Danger Mode permits shell execution without per-command review.
- Added a previous-research goal chooser to New Research. Beale proposes three distinct one-sentence directions from bounded workspace memory, session outcomes, verifier state, and source coverage; selecting one generates a full editable research prompt, while Something Else opens direct prompt entry.
- Added a default-on Goal option to New Research. Beale persists and forwards the choice, while app-server owns the flat persistent objective, same-session continuation, completion audit, and repeated external-blocker validation.
- Added structured final dispositions for every terminal research session, including typed blocker dependencies, an explicit external-state-required flag, app-server root-agent finalization, host fallbacks, registry mirroring, and workbench migration 8.
- Added model-reasoned workspace-memory Dreaming on the workspace dashboard. The research model synthesizes workspace memories with up to 100 past session transcripts, proposes semantic pruning, revision, and de-duplication decisions, and Beale host-validates and applies them while preserving restorable originals through workbench migrations 6 and 7.
- Added provider-native session title generation at research start using GPT-5.6 Luna Medium for OpenAI, Claude Haiku 4.5 Medium for Anthropic, and Grok 4.3 Medium for xAI.
- Added Pi-native Anthropic (Claude) and xAI (Grok/X) provider readiness, subscription OAuth launch, environment API-key detection, and provider model selection to Beale while retaining Codex as the default. New Research now loads each provider's installed Pi model catalog and exposes the exact model-specific reasoning effort levels, including `max` where supported.
- Added workspace-scoped app-server runbooks as revisioned Jupyter `nbformat 4` artifacts, with `runbook.list/get/create/append` tools, bounded recorded outputs, optimistic revision guards, dedicated traces, and a Beale Runbooks sidebar tab. Runbooks record procedures but execute only through `shell.run`.
- Added Beale workbench migration 3 (`global_workspace_ownership`) and a global workspace identity table so multiple workspaces can safely share operational schema and migration history.
- Added a draggable, keyboard-accessible divider between the session trace and Memory/Subagents sidebar, with bounded responsive sizing and a persisted width preference.
- Formalized app-server `hypothesis` memory as a testable unproven proposition with suspected/rejected lifecycle guidance and required reclassification to a primitive or chain when proven; `evidence` and `finding` remain excluded as memory node types.
- Added inline expand/collapse controls for truncated file-read excerpts and Shell stdout previews.
- Added Settings > Shell Options with user-global default and per-utility concurrency limits; a limit of `0` disables the utility and `sudo` is disabled by default.
- Added app-server's argv-based `shell.run` research tool with harness-wide cross-process utility leases, bounded runtime/output, and credential-like environment filtering.
- Added concise memory-use guidance for app-server research sessions: search prior knowledge early, record sources, sinks, invariants, mitigations, bugs, and trajectories deliberately, require static support for primitives, and require an independently reviewed realistic proof-of-vulnerability before confirming a chain.
- Added component-scoped, transactional SQLite migrations for the shared app-server database and user-global workspace registry, including in-place baseline adoption for existing data.
- Added Memory and Subagents tabs to the session sidebar, including child summaries with latest activity, agent-scoped trace navigation, and a Back to Main control.
- Added Codex-style app-server subagent orchestration with bounded concurrency, optional conversation inheritance, child model/effort selection, inter-agent messaging and follow-ups, interruption, waiting, agent-aware Beale traces, and captured child run metadata.
- Added requested/observed trace pairs for all app-server collaboration tools, with caller attribution, concise targets and status metadata, task/message content, wait outcomes, and bounded agent-list results.
- Added tiered app-server memory for session-local, workspace-reusable, and same-subject reusable knowledge within the shared global database.
- Added run-start repository acquisition for explicit GitHub and GitLab repository URLs. Beale materializes source in the user-global repository store and records workspace-local source references before app-server starts.
- Added structured recorded-scope authorization context to the Beale-to-app-server handoff so authorized workspace research does not depend on prompt-section wording.

- Added an app-server-owned durable knowledge graph with typed nodes, directed relationships, asset links, tags, evidence references, and optimistic revisions.

- Added live app-server host controls: pause/resume preserves the active process tree, and general steering is delivered over a schema-versioned JSONL control stream to the next model turn.
- Added automatic context graph refresh for stale program overview snapshots and a manual refresh control in the app-server Memory view.
- Added per-row file explorer controls for app-server memory storage directories.
- Added an app-server host-process run engine that starts research prompts from the Beale UI, launches the app-server CLI through a plain Node runtime, streams app-server stdout/stderr into trace events, imports the final app-server capture as a Beale artifact, and records final assistant output in the transcript and notification flow.
- Added opt-in developer performance instrumentation for renderer render counts, trace derivation timing, syntax/markdown timing, IPC payload sizing, and input latency probes.
- Added dev-only renderer DevTools shortcuts and launch opt-ins for debugging performance instrumentation.
- Added a cheap run-detail version IPC path and main-process timing logs for active-session performance diagnosis.
- Added an incremental run-detail update IPC path that transfers only new trace/transcript rows plus small current collections when a run is already loaded.
- Added opt-in production-capable profiling that writes renderer reports, main IPC timings, and OpenAI stream timings to local JSONL files from Settings > Developer through Developer Mode.
- Added a profiling overview modal and Debug header button while profiling is enabled.
- Added chunked `code_browser` reads for large textual files, including explicit `line_start` / `line_end` tool arguments and next-line continuation metadata.
- Added Edit menu actions for Copy and Paste Steering, including platform shortcut labels and paste insertion into the steering input.
- Added View menu Zoom Out and Zoom In commands backed by Electron `webFrame` page zoom.
- Added a View menu zoom status row that shows the current page zoom percentage.
- Added Window menu commands for Minimize, Maximize, and Close as a redundant path for window controls.
- Added File menu New Research Program command that opens the same program onboarding flow as the sidebar action.
- Added main-process profiling timings for `getProgramRegistry`, `getSnapshot`, and `openProgram`, plus renderer payload sizing for program-registry updates.
- Added internal main-process snapshot profiling timings for workspace summary, OpenAI status, executor status, run rows, and notifications.
- Added active trace-stream profiling for snapshot broadcasts, incremental run-detail merge/apply latency, snapshot event apply latency, and trace reveal queue batches.
- Added a sampled pointer-move next-frame latency probe to measure hover responsiveness during active trace streams.
- Added sidebar collapse/expand profiling for toggle request latency, React state commit, next-frame latency, and transition-end timing.
- Added an optional New Research auto-start checkbox that starts the session immediately after prompt generation finishes.
- Added renderer footer view-model tests for context metering and host/VM display formatting.
- Added renderer program display tests for fixed program/session ownership and sidebar age formatting.
- Added renderer notification preview tests for extracted notification display helpers.
- Added renderer formatting tests for shared label, date, duration, priority, and truncation helpers.
- Added renderer session header tests for status, configuration, timing, and trace turn display helpers.
- Added renderer research item and session heat tests for hypothesis/finding provenance, scroll keys, and severity display helpers.
- Added evidence sidebar sorting and scroll-key coverage to renderer research item tests.
- Added renderer trace display tests for trace timeline grouping, filtering, rendered group packing, and turn status labels.
- Added renderer trace content tests for trace labels, structured detail text, reasoning text cleanup, provenance lookup, and path compaction.
- Added renderer trace visual tests for trace category filter metadata and trace type labels.
- Added renderer trace display tests for transcript-to-trace synthesis, linked trace replacement, and transcript duplicate suppression.
- Added main profiling service tests for structured JSONL output.
- Added a sidebar Search modal with real-time session transcript search, current-program scoping by default, optional loaded-program search, program-grouped results with full per-program match counts and Show More paging, clickable results that focus and scroll to the matching trace row, shared search-term highlighting in the resulting trace list, a single-line search field, and wrapped left-aligned result previews.
- Added a model-facing `resource_lookup` tool for current-run Beale artifacts, evidence, findings, hypotheses, verifier runs, verifier contracts, and trace events.
- Added `reportable` as a verifier-gated final finding state for issues with certain reachability and exploitability.
- Added program inventory and project metadata search tables for scoped files, manifests, binaries, scope assets, runs, transcripts, traces, artifacts, evidence, hypotheses, findings, and verifier records.
- Added inventory freshness checks, structured manifest dependency extraction, and bounded binary-string indexing for project metadata search.
- Added the first structural index pass with normalized source entities, imports, routes, line ranges, lightweight relationships, and mirrored `structure_entity` metadata search documents.
- Added richer structural relationship extraction for exports, call sites, route middleware/handler links, permission markers, and sink markers.
- Added structural-index navigation to `code_browser` so symbol reads can use stable entity ranges and return nearby entities, outgoing relationships, and incoming references.
- Added parser-light structural indexing for Next.js route files, Express middleware routes, Android manifest records, OpenAPI-style endpoints, client-request endpoints, GraphQL operations, and binary-derived URLs, permissions, endpoints, and JNI symbols.
- Added post-scan structural relation target resolution and structure summary status fields for indexed files, unresolved relations, and truncated entities.
- Added the first SQLite-backed relationship graph tables for scope, inventory, and structural nodes plus derived graph edges.
- Added internal relationship graph query APIs, lazy graph freshness rebuilds, Beale run-state graph nodes and edges, and graph neighborhood context in `code_browser`.
- Added a per-program semantic index table backed by a local deterministic `local_hash` sparse-vector provider.
- Added semantic index summaries with provider, model, namespace, chunk-count, and remote-embedding status fields.
- Added Settings > General controls to enable, disable, inspect, and rebuild the active program's semantic index.
- Added identifier-aware semantic tokenization and hybrid semantic ranking provenance for local semantic search matches.
- Added semantic index stale detection, indexed-source counts, approximate index size, and rebuild-duration reporting.
- Added cross-run retrieval feedback from accepted code reads, verifier-backed research outcomes, and corrected negative research states into search scoring and diagnostics.
- Added layer-specific operational retrieval hints for source materialization, indexing, semantic, graph, structure, binary, and research-memory gaps.
- Added prompt-generation guardrails for one-time scope verification, credential-aware fallback plans, and bounded external program-page exploration.
- Added a model-facing `program_lookup` tool for bounded public vulnerability program metadata, including HackerOne GraphQL and generic MSRC/Apple/policy URL lookups.
- Changed model-run source repository materialization to use non-blocking git clone execution so slow remote clone failures do not freeze the Electron main process.
- Changed model-run source materialization to defer project inventory refresh after adding cloned repositories so large checkouts do not block the main process before the `source` result returns.
- Changed active sessions to open on the Spawn view by default, with Trace Log as the secondary session view.
- Changed HackerOne onboarding and `program_lookup` so imported program handles are preserved and preferred over guessed display-name identifiers.
- Changed scoped search to accept multiple absolute/relative target roots in one target hint and report unresolved target parts.
- Changed finding recording so a verifier-backed auto finding for the same hypothesis is updated instead of creating a second manual finding.
- Added `code_browser` read-budget advice when the same file is paged repeatedly in one run.
- Added post-source deferred indexing state, repeated broad-search advice, Python setup-state tracking, and verifier supersedence metadata for stronger canonical verifier runs.
- Added evidence-level verifier supersedence fields, structured Python setup-state input, and delayed post-source inventory/graph refresh scheduling.
- Added model-facing source version mismatch advice, reusable Python setup-state advice, post-source indexing deferred search hints, and reportability framing checks for disclosure-ready findings.
- Added schema-backed finding reportability metadata, persisted run fixture setup records, and git checkout ref metadata for stronger version/ref discipline during source-backed research.
- Added explicit source materialization recovery hints for clone timeouts, remote load failures, and requested refs that are not actually checked out.
- Added source materialization backoff after transient clone failures so repeated source calls do not loop on the same remote outage.
- Added setup-aware retrieval hints for recorded fixture paths, in-progress package installs, duplicate code reads, and repository/package version mismatches.
- Added structured `packagesUnderTest` setup-state tracking so package versions are not conflated with framework versions.
- Added schema-backed finding impact assessments with general impact classification, evidence-aware CVSS 3.1 draft scoring, and follow-up planning for verified findings with uncertain consequence.
- Added large-file `code_browser` read-planning advice and stronger CVSS-metrics guidance for impact-supported findings with incomplete scoring.
- Added a README-ready multi-layer project understanding diagram to the indexing planning chapter.
- Added a wider New Program onboarding modal with repository listing, manual repository entry, default-on Index Now selections, HackerOne in-scope repository import, and background clone/index scheduling for selected repositories.
- Added New Program repository onboarding progress tracking with per-repository Clone Later and Index Later actions.
- Added a Program Understanding workspace with relationship graph, search memory, scope, repository, and session summaries.
- Added workbench-header Program Understanding view toggles and a bounded relationship graph visualization backed by indexed graph nodes and edges.
- Added a full relationship graph projection IPC endpoint with source-group clustering and label/edge quality diagnostics.
- Added Program Relationship Graph search, source-group focus, and relationship-family visibility controls.
- Added a session Spawn view with a centered thought squircle, floating evidence trails, and an expandable trail filter.
- Added a transient Spawn agent-output sheet that slides up on newly completed session output with markdown rendering and background blur.
- Added cumulative session token usage beside the footer context meter.

#### Security

- Updated the production WebSocket dependency to 8.21.x to include the upstream memory-disclosure and fragmented-message exhaustion fixes.
- app-server-backed cybersecurity sessions and forks now require a recorded workspace authorization boundary before execution can begin.
- Kept Auto-Review routing host-owned by always overriding profile-supplied shell-review models and effort at the Beale-to-app-server launch boundary.
- Research profiles cannot independently grant tool families, side effects, network access, skills, MCP servers, credentials, or authorization; Beale's host-owned policy remains the authority ceiling.
- Recognized shell network intent now fails closed in every shell-safety mode unless Beale directly grants process and network effects and supplies an active recorded authorization whose destinations satisfy the scoped network policy; this broker does not replace external OS network isolation for arbitrary binaries.
- Shell safety authorization now occurs inside app-server before process spawn, records bounded redacted decision evidence, fails closed when review or safety-control delivery is unavailable, rejects commands that cannot be shown completely in Manual Approval, sanitizes ordinary shell lifecycle traces, surfaces background-session approvals, and keeps existing utility, protected-directory, and HOME-family guards active in every mode. Workbench migration 10 backfills existing sessions to Auto-Review.
- Prohibited `$HOME` use in the app-server system prompt, rejected HOME-family references and assignments in shell inputs, and removed home-directory variables from spawned utility environments.
- Added app-server pre-spawn folder deletion guards for direct `rm` and `rmdir`, destructive `find`, and non-dry-run `git clean` operations targeting filesystem roots, the current user directory, system directories, or active Beale/app-server workspace state.

#### Removed

- Removed the renderer's hypothesis/finding tool-call formatting, duplicate-record previews, CWE formatting, and hypothesis/finding trace categories.
- Removed Beale's parallel hypotheses, findings, evidence, weakness mappings, bundled CWE catalog, duplicate review, and discovery-scoring persistence and service layers. app-server memory nodes and evidence references are now the only research-memory model.
- Removed the obsolete `planning/` book and research-note tree; current source, tests, README, and changelog now define product behavior and development boundaries.
- Removed the secondary session context/dashboard view, its view toggle, and its renderer-to-main context-inspection API; selected sessions now always show the trace with Memory/Subagents.

- Removed separate repository-search, file-read, code-intelligence, analysis, synthesis, storage, experiment, and MCP tools from Beale-launched research sessions, along with the inactive Skills and MCP sidebar controls; durable memory tools and `shell.run` remain.
- Removed the redundant app-server `finding` memory type; app-server migrations convert existing nodes and their identifiers to trajectories while preserving graph references, and Beale migration 4 removes the former parallel operational finding records.

- Removed the retired app-server `evidenceExtracted` and `claimsProposed` tool-observation fields and Beale's repository-search fallback; structured tool results are now the sole source of observation data.
- Removed compatibility for app-server's retired derived-memory, proof, context-packet-v2, and early graph schemas; Beale now uses the current subject-and-membership graph-memory schema and schema-v4 capture contract.
- Removed the footer momentum snake and strawberry, host-device label, and persistent notification icon. Context usage, session tokens, and Settings now form a compact lower-left cluster, while notifications continue to appear as transient alerts.
- Removed app-server's retired events, episodes, claims, procedures, hypotheses, prospective, and scratch directory taxonomy from model-facing workspace context and new storage initialization.
- Removed the right-side Evidence navigation pane, its footer toggle, and the collapsed sideways Trails/Evidence rail.
- Removed the graphical Spawn trail view and its trail derivation layer; sessions now open to the list-only trace and Memory view.
- Removed unused graph-visualization styling and dependencies from the renderer.

- Removed the app-server goal/subgoal controller contract from Beale sessions, including mode, strategy, research-branch controls, goal checkpoints, and goal-shaped capture metadata.
- Removed Beale's app-server memory CLI/raw-SQLite fallback chain and the event-derived record/proof vocabulary from workspace memory views.

- Removed pre-alpha compatibility paths: the 19-step workspace database migration ladder, legacy Beale-to-app-server memory export, path-based session ownership, old `Program*` API aliases, and workspace-local managed checkout discovery.
- Removed the mandatory `beale-skeptical-triage` app-server skill and its workspace-generated runbook; research triage is now owned by the selected model unless the user explicitly selects additional guidance.
- Removed Beale-managed VM/Docker sandbox setup, executor runtime, vmctl tooling, and Settings > Sandboxes. Beale now treats app-server execution as host-process execution; users should launch Beale/app-server inside their own VM or container when OS isolation is required.
- Removed the Beale benchmark/CyberGym prototype runner, harness scripts, IPC, settings, scenario UI, and tests. Domain-specific harnesses now belong in app-server skills, MCP servers, or external project tooling.
- Removed Beale's parallel fake/OpenAI research-agent runtime and structured-tool router. New research sessions now route through app-server, with a guarded fixture engine retained only for deterministic tests.

#### Changed

- app-server tool traces no longer show identifier-heavy event-envelope metadata beneath the trace title; useful structured previews remain visible, and observation failures show only their full error message in a multiline dark-red panel.
- Reasoning trace rows now lead with their first summary and repeat the Model source label beside each uninterrupted continuation instead of showing a redundant Reasoning title.
- Increased primary trace and session-context typography to match the left sidebar's readable text scale while keeping metadata, badges, and controls compact.
- app-server tool trace titles now use the specific tool name, such as Repository Search Requested or File Read Observed, instead of the generic app-server Tool label.
- Consolidated uninterrupted reasoning-summary traces under one trace-list header, preserving individual summary boundaries and removing repeated partial summary lines.
- Removed the secondary content header, moved session view controls and statistics into the main application header, and moved session configuration pills into the Session Summary dialog.
- Renamed the model trace category and summaries from Thought to Reasoning to reflect Pi's provider-generated reasoning-summary stream without implying access to hidden chain-of-thought.

- Changed app-server session context to use bounded tiered graph memory with evidence and relationship anchors, hide internal storage paths, and rely on native tool definitions instead of duplicate storage and tool-policy prompt sections. Beale's Context view now distinguishes injected memory from the full workspace memory catalog and lists the tools actually available to the model; diagnostic flow captures are no longer model-visible artifacts.
- Changed the lower-left footer cluster so Settings appears first and token usage appears whenever a session is selected, regardless of run status.
- app-server sessions keep model tools available unless an explicit tool-call limit is configured, enforce their wall-clock session limit, and present compact turn/tool progress instead of raw agent lifecycle streams.
- Active-session controls now expose Pause and Stop; continuing an inactive session extends it in place.

- Replaced the always-visible hypothesis/finding/evidence trail column with a list-only app-server memory catalog supporting search, scope/type filters, inline record details, references, and textual relationships.

- Changed steering for inactive app-server sessions to continue the existing run with a new attempt and bounded prior-session context instead of implicitly forking a new run.
- Changed app-server session import to schema-v2 `request` and `agent` captures produced by Pi's native agent loop. Context views now show the request, workspace context, selected skills, and available tools without controller decisions or generated subgoals.
- Changed app-server scope handling to treat a recorded Beale workspace scope as sufficient authorization for in-scope research, avoiding repeated authorization questions while retaining explicit scope boundaries and network-profile enforcement.

- Changed durable memory to explicit model-managed reusable knowledge; run events, transcripts, goals, and bulk artifacts are no longer automatically promoted into memory.

- Renamed renderer, IPC, registry, shared-type, profiling, and SQLite vocabulary from programs to workspaces and authorized scopes; the fresh schema now uses `workspaces`, `scope_versions`, `workspace_name`, `scope_owner`, and `registry_workspace_id`.
- Changed the global registry filename to `workspace-registry.sqlite` so the clean pre-alpha schema does not open or partially modify an incompatible legacy `registry.sqlite` database.
- Changed app-server workspace context to lead with operator-recorded authorization, neutral scope facts, rules, expiry, network posture, and in/out assets, while no longer presenting the whole workspace root as source code.
- Changed newly materialized repositories to use only the user-global checkout store with workspace-local source references; requested refs use separate checkout paths.
- Changed the no-session program overview to lead with app-server memory health, accepted event counts, derived record counts, storage directories, and retrieval/program tracking support panes.
- Changed New Research and OpenAI provider defaults on the app-server harness branch to use GPT-5.6 Sol with high reasoning.
- Changed trace row category pills so evidence rows display `Evidence` and reasoning rows display `Agent Output`.
- Changed duplicate-blocked trace rows so attributes use compact trace styling while the blocked title keeps prose styling.
- Changed thought trace formatting to keep bold thought titles on their own line and separate multiple thoughts with a blank line.
- Changed thought trace rows to render title and description as explicit block elements instead of relying on markdown newlines.
- Changed Python run trace previews to show five code lines with a fade, code/output headers, exit code, and captured output or an explicit no-output note.
- Changed hypothesis/finding prepare trace marker icons to neutral white and recorded hypothesis/finding milestone markers to green.
- Changed OpenAI Responses runs to stop creating Beale compacted replay checkpoints; context-window pressure now surfaces as a provider failure and context pruning is delegated to app-server.
- Changed verifier/evidence lifecycle rows to non-standard by default and added structured verifier/evidence trace previews that emphasize outcomes over raw ids, with verifier execution rows using a stable title.
- Changed duplicate-blocked trace bodies to show the blocked message first and compact attributes underneath.
- Changed research prompt generation and refinement to use medium reasoning effort while preserving the selected session effort for actual run execution.
- Changed active run-detail polling to check a cheap version first and use incremental updates instead of full detail refreshes when possible.
- Changed production profiling so background JSONL flushes no longer update React state unless the Debug/Settings UI is observing reports.
- Changed research session selection to avoid full snapshot and global program-registry refreshes when only the selected session changes.
- Changed workspace switching to keep a small cache of recently opened program runtimes, reducing repeated cross-program session switch cold-open cost.
- Changed streamed research prompt generation to throttle textarea renders while preserving live text updates.
- Changed OpenAI stream consumption to yield back to the Electron main loop between event batches, reducing active-session IPC stalls.
- Changed OpenAI host Python tool execution to use a non-blocking child process path and report per-tool execution timings.
- Changed run-row snapshot construction to use grouped SQLite aggregate queries instead of per-run lookups.
- Changed OpenAI provider status checks to use a short cache with explicit invalidation on provider refresh.
- Changed active runtime trace updates so they no longer broadcast full workspace snapshots or global program registry payloads on every trace append.
- Changed launch/session selection so Beale only auto-opens active or queued sessions, avoiding heavy completed trace loads during startup.
- Changed the sidebar and modal label from New Research Session to New Research.
- Changed the steering control row to show concise uppercase session statuses.
- Changed Python trace rows so model-side calls read as preparation/queueing and the executed host result row owns the Python script preview.
- Changed code-browser trace rows so model-side queue/argument lifecycle rows are non-standard by default and the executed source-read result owns a compact path, line metadata, and bounded excerpt preview.
- Changed verifier and artifact guidance so models are directed to use returned Beale artifact ids instead of raw temporary artifact paths.
- Changed search trace rows so the model-side request lifecycle row is non-standard by default, argument rows read as `Prepare Search`, and result rows use shorter `Examined ...` labels.
- Changed the model-facing `search` tool to augment scoped file and binary-string results with indexed project metadata matches.
- Changed the model-facing `search` tool to include local semantic chunk matches when semantic indexing is enabled for the active program.
- Changed model-facing `search` results to dedupe direct file/artifact matches against project metadata matches for the same object.
- Changed model-facing project metadata and semantic search to use existing indexes only, avoiding inline inventory or semantic rebuilds during active tool turns.
- Changed model-facing code browser structural navigation to use existing structure indexes only, avoiding inline inventory rebuilds during active tool turns.
- Changed background semantic indexing so queued rebuilds may start during active research sessions instead of waiting for sessions to finish.
- Changed local semantic indexing to be enabled by default per program while preserving explicit per-program disables.
- Changed New Program repository onboarding so cloned repositories are added without a synchronous main-process inventory refresh, and indexing refreshes inventory through the semantic indexing job.
- Changed model-facing search to add bounded graph-proximity matches from metadata and semantic seed hits.
- Changed Spawn view layout to reserve side lanes for evidence trails and pack trails with measured non-overlap spacing.
- Changed Spawn secondary center previews to rotate between Python executions, file reads, and searches with dwell-timed slide transitions.
- Changed trace and Spawn code blocks to render non-selectable line-number gutters outside copied code text.
- Changed Spawn ambient highlight and evidence trail spawn origin to align with the top-centered thought stack.
- Changed Spawn Python result previews to show captured output in the attached status squircle and allow Spawn code blocks to use more available vertical space.
- Changed Spawn secondary preview containers under the thought squircle to rounded rectangles while preserving nested result squircles.
- Changed Spawn secondary rounded rectangles to use tighter side and bottom padding.
- Changed Spawn hypothesis squircles to render without border outlines.
- Changed trace and Spawn evidence trail colors so high-severity/status surfaces use red, Spawn standalone evidence stays black, Spawn evidence rows use grey, and Spawn finding rows follow finding status.
- Changed dismissed Spawn hypothesis trails to use lighter translucent neutral surfaces instead of red dismissal backgrounds.
- Changed model-facing search ranking so graph seed and proximity signals can promote or diversify final search results instead of only filling remaining result slots.
- Changed model-facing search to add graph-backed variant matches for entities that share important relationship targets such as sinks, permission checks, middleware, hypotheses, and findings.
- Changed relationship graph research-memory coverage to add component and CWE anchor nodes plus explicit duplicate, evidence, verifier outcome, and artifact provenance edges.
- Added relationship graph operational status with stale reasons, rebuild reasons, build counts, and node/edge family counts.
- Changed graph variant search so source-backed code hits can surface related research-memory records through matching component anchors without refreshing the graph inline.
- Added parser-light framework extraction for Fastify, Rails, Django, and Laravel routes plus request parsing, response serialization, and model read/write structural edges.
- Added parser-light binary graph edges for imported symbols, exported symbols, notable strings, URLs, and Android permissions derived from bounded binary strings.
- Added TypeScript compiler API-backed JS/TS structural extraction for method definitions and more accurate call-site graph edges during background indexing.
- Added parser-light Java and Go structural extraction for class/type/function/method ranges, imports, and owner-aware call-site graph edges.
- Changed search ranking to normalize lexical, artifact, metadata, semantic, graph, and graph-variant hits through a common internal retrieval candidate envelope before final tool output formatting.
- Changed search retrieval to run in two phases: broad normalized Phase A candidates include initial graph proximity and variants, then Phase B expands only top seeds through source structure, binary inventory, graph proximity, and graph variants.
- Changed search ranking to use a blended retrieval score across text relevance, exact identifier/path matches, structural fit, semantic similarity, graph proximity, research-memory linkage, security relevance, scope confidence, and recency signals.
- Changed search dedupe to merge candidates that share an entity or precise file/range, preserving direct lexical, semantic, graph-adjacent, and variant contribution provenance while preferring richer entity-backed records over plain file hits.
- Added lightweight search query intent hints for symbol, route/API, auth/permission, sink/data-flow, binary, prior research-memory, and variant/similarity queries, using them as ranking weights without excluding other retrieval layers.
- Changed search result selection to preserve the top exact result, then diversify by source path and relationship family unless the query is clearly focused on one file or symbol.
- Changed active-run search and code structural navigation to use the latest active scope version after source materialization instead of the run's original scope version.
- Changed repeated broad `code_browser` reads so high-severity read-budget advice requires a symbol or explicit line range before returning more file content.
- Changed source version mismatch detection so IPv4 addresses in prompts are not treated as release versions.
- Changed managed source checkout reuse to fetch and detach-checkout requested refs before returning version-backed source material.
- Changed Python setup-state handling so explicit in-progress dependency setup is preserved instead of being overwritten by a successful status probe.
- Changed duplicate code-read detection to require the same file/range when line ranges are available, avoiding false duplicate warnings for continuation reads.
- Added search retrieval diagnostics with candidate counts by layer, selected counts by layer, dedupe count, graph expansion count, top scoring signals, and selected relationship-family counts.
- Added explicit retrieval missing-reason diagnostics for stale or empty semantic/graph indexes, missing graph seeds, and query-intent/index mismatches such as route/API queries without route entities or route graph edges.
- Added bounded adaptive follow-up search planning for weak first-pass coverage such as no semantic hits, no graph hits, or same-file lexical-only results.
- Added read-budget hints to top search matches with `readPriority`, `readReason`, and `suggestedNextRead` code-browser arguments.
- Changed search scoring to apply a uniform negative/low-confidence penalty for duplicate, dismissed, false-positive, not-reproducible, out-of-scope, and needs-evidence research-memory states across metadata, semantic, and graph-backed candidates.
- Changed hypothesis and finding router-accepted trace rows to use Queue language instead of duplicating Prepare labels.
- Changed verbose model lifecycle, stream-delta, and queue trace rows to a non-standard filter category hidden by default but available from Trace Filters.
- Increased small trace-row content text for compact details, prose, and Python previews.
- Changed main-session separators to use rounded surface contrast instead of grey divider lines, with the trace footer acting as the darker compact auto-growing steering input surface, inset status/control row matching the hypotheses/findings surface, solid-black rounded input row, circular arrow send button, and subtly raised hypotheses/findings column background.
- Changed the hypotheses/findings column to collapse into a clickable vertical ribbon while the right evidence sidebar is open, then restore automatically when that sidebar closes.
- Changed evidence sidebar items to omit long summaries and clamp titles to two lines for denser scanning.
- Changed the always-visible research column from separate hypothesis/finding lists into an Evidence Trail list that groups hypotheses, linked evidence, and promoted findings by recorded provenance IDs.
- Changed the steering input to autofocus when a selected research session becomes active.
- Changed the footer host and VM tags to sit flush without borders or arrow separator, using vertically centered contents and top-right rounded surfaces with the VM surface behind the host radius.
- Increased the left padding before the footer momentum snake mascot.
- Adjusted the steering textarea padding so its single-line input and placeholder are vertically centered.
- Moved the current program and session title into the app header while keeping run status, session tags, and metrics in the session header.
- Moved session mode, strategy, and network tags into the right-side session header metrics cluster and added left-side status and list/graph view toggles.
- Changed the app-header program title into a button that opens Program Information.
- Hid the incomplete Schedules quick action from the sidebar while leaving scheduler internals intact.
- Removed the Evidence Trail header from the research side panel.
- Moved Trace Filters from the window footer into the steering input control row.
- Changed the session header trace metric to show total trace count instead of filtered/total fraction.
- Changed the no-session workspace to show Program Understanding by default.
- Changed program selection from the sidebar to open Program Understanding instead of implicitly selecting a session.
- Changed the session graph toggle tooltip so program-level understanding is no longer described as a session view.
- Changed the relationship graph visualization sample and layout to reduce dense node clustering and improve label readability.
- Moved Program Understanding titles and index statuses into the workbench header, removing the duplicate header inside the program content area.
- Changed relationship graph visualization to exclude self-edge/filler-node samples, diversify repeated targets, and list readable source-to-target relationship paths.
- Changed Program Relationship Graph to render the full indexed graph through a D3 force-layout worker and canvas instead of a bounded SVG sample.
- Changed Program Relationship Graph loading so a deterministic clustered preview and visible SVG overlay render before D3 force-layout refinement completes.
- Changed Program Relationship Graph's default view to a source-group cluster overview, reserving node-level labels for search or focused groups.
- Changed the session alternate view toggle from the placeholder graph view to Spawn.
- Changed Spawn thoughts to render titled thought sections with inline code formatting, standalone evidence as evidence squircles, and an attached Python code preview with running/exit status.
- Fixed compact-width shell clipping so heat and pulse background layers cannot bleed past the rounded app window corners.
- Disabled the native transparent-window shadow on non-macOS builds so compositor-owned shadows cannot show behind the rounded app corners.
- Added a conservative Linux/WSLg native window shape mask so transparent frameless window corners are clipped without replacing the CSS shell's anti-aliased rounded edge.
- Changed Linux startup to show the window only after applying the native shape mask, refresh the mask during early compositor startup, and hide the light CSS outer border that made the shaped edge look grainy.
- Retuned the Linux/WSLg native shape mask to cover compositor corner leakage while removing the Linux app-shell border entirely to avoid a visible window outline.
- Limited Electron's native `roundedCorners` option to macOS and Windows so Linux/WSLg uses only the CSS radius plus the explicit native shape mask.
- Removed the VM environment pill activity sheen animation from the footer.
- Added initial memo boundaries for static app shell and footer surfaces to reduce unrelated rerenders.
- Extracted the top bar/window controls and footer/status system from `App.tsx` into dedicated renderer app, momentum, and environment view-model modules.
- Extracted app background pulses and program sidebar rendering from `App.tsx` into app/program feature modules.
- Extracted shared modal infrastructure, notification modals, and the research prompt modal from `App.tsx`.
- Extracted shared renderer formatting helpers from `App.tsx` into `src/renderer/lib/formatting.ts`.
- Extracted the workbench session header and trace turn helpers from `App.tsx` into session feature and view-model modules.
- Extracted trace timeline grouping and turn status helpers from `App.tsx` into the trace display view-model.
- Extracted trace label, detail text, provenance lookup, and path compaction helpers from `App.tsx` into the trace content view-model.
- Extracted trace row rendering, trace prose/code markup rendering, and trace category visual helpers from `App.tsx` into trace feature modules.
- Extracted trace detail modal rendering and typed trace inspection panels from `App.tsx` into the trace feature module.
- Extracted trace filter modal and trace turn group rendering from `App.tsx` into trace feature modules.
- Extracted transcript-to-trace display event synthesis from `App.tsx` into the trace display view-model.
- Extracted the virtualized trace view and steering footer from `App.tsx` into the trace feature module.
- Extracted the settings modal, provider status view, and local VM enablement view from `App.tsx` into the settings feature module.
- Extracted program information, session history, and onboarding modals plus onboarding template helpers from `App.tsx`.
- Extracted the new research session modal and shared run-setting helpers from `App.tsx`.
- Extracted the hypotheses/findings side panel, CWE pill, shared side scroll region, research item provenance helpers, and session heat helpers from `App.tsx`.
- Extracted the evidence sidebar from `App.tsx` and made it consume already-built active trace events.
- Extracted research momentum and host activity derivation from `App.tsx` into renderer view-model modules.
- Extracted run detail selection, incremental update merge, cursor, and instrumentation summary helpers from `App.tsx`.
- Extracted inset scrollbar activation and resizable sidebar state from `App.tsx` into renderer hooks.
- Extracted the main session workspace grid from `App.tsx` into the session feature module.
- Extracted app shell class, selected run detail/status, VM preference, and window platform derivation from `App.tsx`.
- Extracted active run-detail polling, version checks, and incremental update application from `App.tsx` into a renderer hook.
- Extracted trace selection state and selected trace finding/hypothesis context from `App.tsx`.
- Extracted program menu, program information modal, and session history modal state from `App.tsx`.
- Extracted app modal rendering from `App.tsx` into an app-level modal layer component.
- Extracted workspace bootstrap, live snapshot subscriptions, and selected-run preservation from `App.tsx` into a renderer hook.
- Extracted program action handlers and HackerOne onboarding lookup application from `App.tsx`.
- Removed unreachable legacy run tracker, detail, inspector, and hardening code from `App.tsx`.

#### Fixed

- Exiting Beale during an active app-server session now terminates the host process tree and suppresses late persistence callbacks before closing SQLite, preventing shutdown-time database lock errors.
- Fixed provider-generated session titles so active sessions update their left-sidebar registry row immediately instead of remaining `No Title Yet` until completion.
- Fixed Windows host compatibility for workspace database teardown, Node-based Git command overrides, native verifier shell and Python selection, workspace-rooted host execution, app-server process-tree cleanup, workspace-scoped shell home variables, shell-neutral test setup, and portable durable paths.
- Removed an unsupported temperature parameter from provider-native session title requests and retained bounded non-fatal diagnostics when title generation fails.
- app-server shell timeouts and aborts now terminate the utility's full process group so orphaned build or test descendants cannot hold sessions open; pending research-tool requests are streamed immediately while execution is still in progress.
- Fixed subagent turns appearing inline between root-agent turns with raw `/root/...` timeline headers; the main trace now shows root and setup events while child traces remain in the Subagents view.
- Reserved bug memories for confirmed historical flaw precedents with affected assets and precedent evidence; current-research flaws remain primitives or chains, and exact correction can reclassify a node without losing its graph relationships.
- Fixed broad app-server memory queries being treated as one literal substring, added bounded retries for transient model-provider failures before substantive output, and made Beale mark errored app-server captures as failed even when the host process exits normally. A database migration repairs affected persisted run, attempt, and model-session statuses.
- Fixed Memory sidebar context filters so Session, Workspace, and Subject use stored identity dimensions instead of inferred storage categories.
- Fixed duplicate app-server tool lifecycle traces, doubled session token totals, event-stream stdout noise, nested repository source-root discovery, misleading tool byte schemas, and Memory/Subagents lists shrinking instead of scrolling.

- Hidden host-only traces are no longer shown by default and can be restored through the Non-standard trace filter.
- Fixed per-run network profiles in app-server workspace context, live Sol turn/token telemetry, duplicate live events during final capture import, excessive incremental thought snapshots, stale research-prompt evidence vocabulary, and underspecified memory node/status/evidence tool vocabularies.

- Fixed app-server startup with the Sol default by bridging the fresher host Codex OAuth credential by file reference, releasing control-stream stdin after startup failures, and treating terminal-session Continue as a new continuation session rather than a paused-process resume.
- Updated the default session context meter to Sol's 372k context window.

- Fixed app-server session context tracking so the footer imports reported model usage when available and falls back to an explicitly marked serialized-capture estimate instead of showing zero.
- Fixed Spawn center-stack alignment and Python preview spacing so attached Python code previews stay vertically centered and readable.
- Fixed Spawn thought anchoring so attached Python/result squircles grow downward without moving the thought being read.
- Fixed Spawn hypothesis trail rendering so card shadows no longer blur hypothesis text.
- Fixed Spawn trail text clarity by removing the idle floating animation from trail cards.
- Fixed Spawn Python status previews so running and exit states update in one attached status squircle without duplicate slides.
- Fixed long Spawn code blocks crowding the bottom curves of their surrounding squircles.
- Fixed Spawn rounded-rectangle preview content so global button centering no longer prevents summaries and codeblocks from stretching to the parent width.
- Fixed Spawn codeblock alignment and Python output sizing so short output stretches to the result squircle sides.
- Fixed Spawn Python output result layout so the exit marker floats below output while the result squircle rides farther under the code squircle.
- Fixed Spawn Python output result width and added slide-in motion for the result squircle and output block.
- Fixed tall Spawn evidence trails by capping compact trail rows, preserving the first evidence row, and opening hidden evidence/finding items in a full-trail modal.
- Fixed Spawn trail title wrapping, row separators, and curved-corner layering so stacked evidence and finding rows do not bleed through to the workspace background.
- Made markdown/prose trace line breaks explicit so bold thought titles render above their descriptions.
- Applied thought-title line splitting to reasoning-summary events even when a trace row is otherwise categorized as agent output.
- Shortened duplicate-blocked trace rows to `Duplicate Blocked` while rendering the proposed duplicate name as a prose detail line.
- Fixed delayed post-source indexing so foreground OpenAI runs refresh project inventory, structure, and graph indexes after source materialization.
- Fixed semantic indexing cancellation recovery so enabled indexes canceled by workspace disposal or shutdown are requeued instead of staying parked as `canceled`.
- Fixed active-scope search and graph rebuilds so current-run research memory remains visible after source materialization advances the active scope version.
- Made Electron startup show the shell before reopening the last workspace, so slow workspace/index state cannot make launch look dead.
- Made `window.bealeDevPerformance.report()` return a structured report object instead of only logging grouped console tables.
- Moved the sidebar render probe into the sidebar component so profiling reports real sidebar renders instead of app-shell renders.
- Retried retryable OpenAI transport failures after `response.created` when no model output or tool call content has been committed for that turn.
- Reduced model-run search stalls by prefiltering semantic candidates before JS reranking, adding graph/semantic search indexes, and recording structured tool calls as running until the final result is linked.
- Reduced trace-list flicker during manual scrolling by sliding the rendered event window in anchored chunks instead of recalculating it from estimated row heights on every scroll event.
- Reduced active trace-list churn by memoizing stable trace rows and cached syntax/prose markup.
- Reduced sidebar toggle churn by memoizing the main session workspace, trace view, research lists, and evidence sidebar so unchanged session surfaces do not repaint during sidebar-only state changes.
- Tightened the context mascot forced-lick endpoint so it no longer overshoots the strawberry at full context.
- Displayed research prompt generation failures in the New Research Session modal and preserved OpenAI stream error reasons.
- Reduced trace and side-panel paint scope with CSS containment to make hover feedback less sensitive to active trace updates.
- Fixed sidebar transition profiling so unrelated later CSS transitions do not pollute collapse/expand timing.
- Fixed transcript search status counts so they use the full matching transcript total instead of the capped visible result list.
- Fixed large trace-list manual scrolling so virtualized window slides no longer bounce back to a selected or earlier trace.
- Fixed failed verifier execution traces so their marker uses the red failure tone while remaining categorized under Verifier.
- Fixed source materialization for requested refs in reused workspace checkouts by fetching tags/refs and detaching to the resolved commit.
- Fixed new verifier run metadata so passing runs record `blockedIssue: confirmed` instead of the ambiguous `yes` value.
- Fixed New Program repository onboarding so completed semantic refreshes do not immediately reappear as unindexed source-document notifications, and onboarding or first-session search-memory refreshes suppress duplicate global indexing alerts.
- Fixed sidebar program selection so the Program Understanding view remains selected after the opened program snapshot is applied.
- Fixed evidence sidebar card contents so rows stretch left-to-right instead of centering inside the card.
- Fixed Evidence Trail hierarchy styling by removing the child connector rail and relying on indentation for structure.
- Fixed Evidence Trail grouping visuals by removing the extra wrapper background around each trail.
- Fixed `code_browser` read failures to distinguish missing paths, unknown artifact ids, directories, unsupported Beale resource ids, binary/non-text files, and scoped-policy blocks with targeted recovery hints.

#### Documentation

- Clarified that the Meta Research Kit permits bounded agent research on designated, authorized live accounts when Whitehat Test Accounts are unavailable, while prohibiting communication with accounts outside the recorded authorization boundary and retaining Meta's automation limits.
- Expanded the root README for human readers with current status, setup, safety boundaries, and known incomplete surfaces.
- Added MIT licensing metadata and a root `LICENSE`.

### app-server

#### Changed

- V2 app servers persist verified Hive members and exchange revocable per-host tokens for introductions. Local Desktop access to the host roster includes connection tokens; remote member views omit them. Existing fleet coordination storage needs no migration.

- App-server launches register custom providers from the host registry and route their model requests through the existing research runtime. Custom provider metadata stays separate from host-only API keys.

- Research tracks reserve recurring epochs for distinct eligible resources and favor underexplored resource kinds, including reviewed discoveries outside configured source repositories. Surface lists expose resource kind filters, and epoch guidance records newly identified in-scope services and binaries as independent resources. Control contract v65 requires rebuilt Beale and app-server clients; no storage migration is needed.
- Source research can materialize any repository verified under the recorded workspace scope and search its managed checkout; the configured source list is no longer treated as the scope boundary. Materialization performs Auto-Review before cloning.
- Track checkpoints now map attacker control, trust boundary, possible failure mode, and unauthorized effect for each new path, and reject renamed copies of the same vector. Older paths remain readable and can be updated in place.

#### Fixed

- V2 app-server tray pairing QR recovers a stale single-route Tailscale Serve proxy after its old loopback listener becomes unreachable.

- Failed topic-store initialization closes its SQLite handle, avoiding locked database files on Windows.
- Research track scheduling retains testable high-impact paths for deeper work and moves to another available surface after three unproductive epochs on one surface. Checkpoints preserve distinct attacker paths with evidence-backed outcomes across epochs. Existing track surfaces gain an empty attacker-path ledger; control contract v64 requires rebuilt Beale and app-server clients.
- Research tracks continue with another eligible surface when an agent retires the assigned surface. Automatic pause reasons remain visible after the worker exits.
- Guardian-enabled tracks recover worker exits without terminal session records, close the interrupted attempt, and review durable progress in the next epoch instead of pausing. The selected Guardian setting persists across epochs; existing track rows gain a default-enabled column. Rebuild Beale and app-server together for the updated control contract.
- Stopping an individual research epoch no longer pauses its track; an explicit track pause still does.
- Sessions stopped after a track pause record the track-control cause even when the scheduler observes the pause first.

#### Changed

- App-server handshakes report the coordinated 0.9.0 runtime version.

#### Added

- Bore can store versioned, immutable iOS session checkpoints and fixed host-job receipts in a registered workspace through authenticated app-server endpoints. Hosted auxiliary completions can select the saved Lead provider, model, and authentication preferences without exposing credentials to Bore.
- The first focus of a surface in a workspace starts a foundation discoverer once. Surface coverage now uses explicit map, sink, question, connection, child-surface, and unblocked-finding criteria; observed or reproduced findings can carry a reversible progress blocker.

- Added an authenticated Fleet pairing QR operation that encodes the app-server’s stored endpoint and token as a PNG. The updated control contract requires rebuilt Desktop and app-server binaries.
- Connected app servers can fetch read-only workspace runbook and report documents through the versioned control protocol. The remote runbook projection excludes host workspace paths; rebuild Desktop and app-server clients together for the updated contract.
- Connected app-server catalogs now expose provider availability, and client-neutral operations route research suggestions, prompt expansion, and session launches to the selected host. Repeat schedules persist in canonical session metadata for host-owned reruns.
- Added single-session execution across selected local, VM, and browser targets. The versioned launch contract carries target IDs, routes shell and browser tools to those targets, and releases all VM and browser resources when the session ends. Control contract v49 requires rebuilt clients and hosts.
- Added authenticated, versioned Quick Chat list and start endpoints for Desktop and iOS clients. Quick Chats run in a hidden app-server-owned workspace and use the existing session update and control endpoints.
- Added a versioned workspace-details response for Desktop and future iOS clients, with host storage paths omitted. Connected app servers proxy the same response; the updated control contract requires rebuilt clients and hosts.
- Development Desktop launches enable the session-scoped harness feedback tool in hosted research workers. Feedback is retained in the canonical session trace. Control contract v48 requires rebuilt clients and hosts.
- Added an authenticated provider-limits read for OpenAI Codex, xAI, and Anthropic with host-only credential probes, a five-minute cache, and sanitized responses. Other providers report unsupported limits.
- Added resource-rooted research surfaces with agent-created child surfaces, one-time workspace-wide touch, bug-history/coverage/threat-model foundations, bounded lookup, and recorded agent focus changes. Subagent spawns now require a surface assignment; workspace publication retains the surface tree and movement history.
- VM targets keep the research worker, canonical storage, and provider credentials on the primary app-server. Shell commands execute over SSH in the chosen VM; no guest app-server installation is needed for new VM sessions. Fleet configuration migrates to version 3 with workspace target lists, browser settings, and independent VM run and clone options. Clients and hosts must rebuild for the updated control contract.
- External browser targets launch a session-specific CDP profile and close it with the session.
- A separate localhost restart supervisor can replace the app-server process when its control plane is unavailable. Managed Tailscale remote access publishes the supervisor on a separate HTTPS port.
- Fleet adds a session clone operation for local and cross-primary launches. Control contract v41 requires rebuilding Beale and app-server together.
- Fleet now records a durable machine-and-session owner for each VM and rejects conflicting reservations. Remote app-server connections verify a matching online Tailscale peer, and cross-primary workspace transfers use authenticated app-server operations. Control contract v40 requires rebuilding Beale and app-server together.
- Added Fleet inventory, clone/start/stop operations, model-facing Fleet tools, SSH guest session transport, and chunked workspace transfer. External source checkouts are not copied from the primary. Registry migration records a session's machine for recovery, and control contract v38 requires rebuilding Beale and app-server together.
- Added draft SSH connection testing and per-VM known-hosts paths. Control contract v39 requires rebuilding Beale and app-server together.
- Tart Fleet connections now prefer guest-agent address resolution and fall back to DHCP. SSH test results report the attempted address to help diagnose connectivity after a VM restart.
- SSH test failures now include the final SSH diagnostic line so connection and macOS permission failures can be distinguished.

#### Removed

- Removed Dream and Dejunk app-server operations and model-facing Introspection tools. Control contract v47 requires rebuilt clients and hosts; existing database migrations and stored records remain readable.
- Removed session workflow operations, launch assignment, and model-facing progress tools. Contract v37 requires rebuilding Beale and app-server together; historical workflow storage is retained.

#### Added

- Session workflow definitions, revision-checked edits, and per-session snapshots are stored in the app-server database. Field descriptions and added auditor configuration fields persist with definition revisions; the auditor's core fields remain fixed. Assigned agents must use the progress tool before final disposition and record a completion note for each ordered step before claiming objective achievement. The built-in repository auditor maps each named system to concrete paths, inventories tracked and unignored untracked text, and records line coverage as bounded source excerpts are returned before its review step can complete. Contract v33 requires rebuilding Beale and app-server together.
- The hosted `suggestion.steering` operation generates a bounded suggestion from canonical session context using the configured small model; Desktop and app-server must be rebuilt together.
- `runbook.prepare` now finds or creates a cohesive workflow and returns its investigations candidate path and entry cell before implementation. `runbook.edit` revises an existing code cell under an expected runbook revision while preserving its identity and invalidating old displayed output.
- Research workspace commits now end with a session ID trailer for history filtering. Automatic checkpoints resolve session attribution, and manual commits receive an explicit `none` value when no attribution is supplied; existing history is preserved.
- Host-owned Git checkpoints at creation, session boundaries, research milestones, periodic intervals, and canonical client edits. Staged-content guards protect layout, canonical exports, evidence, credentials, and size limits while preserving manual staging and failed-checkpoint work.
- Workspace-scoped research snapshots, raw evidence retention, JSONL trace exports, recoverable file publication, and explicit revision-checked file imports. Contract version 21 adds `workspace.project` and `workspace.research-project.v1`; rebuild both clients and host.

#### Fixed

- Continuous research can recover an unavailable Fleet VM during resume by starting it or preparing a fresh worker from an allowed clone base. Reused clones restore inherited SSH settings, and unusable workers are excluded from automatic reuse.
- Continuous research sessions use the configured small title model at the start of each epoch. Titles name the current investigation while the header shows the assigned surface; model title events reach connected clients. Rebuild app-server and the research runtime together.
- Starting a new Continuous research pass immediately after Stop now works while the prior worker exits. Each pass gets a distinct session, and the next pass waits for the prior worker to finish before launching.
- A provider stream that ends with incomplete JSON before actionable model output now follows the bounded research-session retry path instead of failing the session on the first occurrence. Fleet research-track forwarding also retries incomplete status replies and reconciles lost control replies without replaying the action.
- Artifact manifest writes now replace the complete file atomically, so concurrent runbook preparation cannot read an empty or partial manifest. Invalid manifest and runbook notebook JSON now produce a preservation-oriented error instead of a raw parser exception.
- Research track status checks and epoch scheduling read only authorization, target readiness, and surface state, avoiding full workspace memory loads during handoffs.
- Research track launches retain collaboration settings in canonical session metadata and tell web-facing epochs to use available Browser tools for focused evidence gathering.
- Research track checkpoints now resolve memory ownership through workspace memberships after the memory graph migration. Unexpected checkpoint storage errors pause the track instead of consuming more epochs. Expected rotations and manual stops no longer display a false incomplete-epoch error; a timed rotation without a checkpoint identifies the missing checkpoint.
- Continuous research waits for an epoch worker to exit and persist its terminal state before assigning another surface. A late stop from an earlier worker no longer pauses the next epoch; app-server records the source of host-initiated stops.
- Continuous research workers now expose `track.checkpoint` as a core host tool. Worker and launch failures pause the track with the actual diagnostic instead of creating repeated empty sessions.
- Hosted `file.read` resolves relative paths from the active research workspace instead of the worker's current directory.
- Browser control accepts a listed page ID in `browser.connect` and distinguishes page IDs from browser aliases in its tool guidance.
- Memory correction now explains evidence replacement, and resource-history errors identify the resource ID required for reads.
- Workspace-scoped Fleet reads and Local target selection no longer wait for VM discovery when the workspace has no VM targets.
- Hosted continuations load compatible model state alongside workspace and tool preparation, reducing serial startup work before the agent resumes.
- Timed-out shell commands now return even when a descendant retains their output pipes after the direct child exits. Expired concurrency leases from stopped workers are reclaimed.
- OpenAI subscription limits now resolve the installed Codex Desktop executable on Windows when it is absent from the app-server PATH.
- xAI subscription limits now show 0% used when its billing response omits the zero-valued usage field but reports a current weekly or monthly period. The billing probe sends the Grok CLI OAuth routing header.
- Unanswered Auto-Review shell overrides now expire after five minutes, deny the command, and release the waiting agent so collaboration can continue.
- Remote session reads can request earlier canonical event pages for Desktop commentary history.
- Remote primary connections now identify an older app-server build and direct the operator to rebuild and restart it; remote restart also checks the replacement host's contract before reporting success.
- Required pre-session checkpoints now ignore generated `build/` and `.libs/` trees, remove previously tracked files in those trees from Git, and retain the working files locally. Checkpoint launch failures preserve the specific diagnostic in the session summary instead of showing only a generic startup failure.
- File-authority checkpoints now publish topic snapshots produced by typed topic operations and legacy topic migration after verifying them against canonical storage; direct topic file creation and edits remain blocked.
- Runbook executions now attempt remaining selected cleanup cells after a proof cell fails, record their results, and preserve the failed run outcome.
- Workspace checkpoints now detect oversized files before Git staging and retain a repair preview in the persisted failure status. The new `workspace.checkpoint-repair.v1` capability adds previewed relocation and retry for eligible untracked investigation files.
- Startup recovery now records pending shell and computer-use approvals as denied before continuing the session, so clients do not mistake an approval waiter lost with the prior process for a live request.
- Long research sessions now retry oversized read-only worker database responses with a larger bounded IPC buffer, preventing preserved event history from making later continuations fail at the former fixed 16 MiB transport limit.

- Subject-wide history search now accepts an exact host-advertised workspace selector, excludes stale unregistered workspace identities, and consistently uses canonical registry labels. Hosted sessions and Codex research-tool calls receive the same trusted reference catalog.
- Same-Subject workspace references now preserve the registered sidebar display label instead of a stale scope or directory-derived fallback. `claim.get` and `runbook.get` accept host-advertised workspace IDs for full read-only foreign details, including paged claim collections, runbook cells, and execution snapshots.
- Committed or failed host checkpoints now append contract-valid session events with non-empty summaries, preventing a new file-authority workspace's first pre-session checkpoint from aborting worker startup.
- Accepted worker stop acknowledgements now arm bounded worker termination; late pause/resume acknowledgements cannot overwrite a manual stop or enable automatic recovery.
- Claim verification now resolves the referenced execution, checks host-recorded reviewer identity against claim authorship, and binds the review to the claim content. Completion checks expose invalidated evidence instead of accepting self-declared independence.
- Reproduction evidence now requires a complete successful run of the current notebook revision with matching source and environment identities. Execution snapshots and per-cell results are retained independently of later notebook edits and can be read with `runbook.get` and `runId`. Additive migrations preserve historical runs and reviews; records without the new provenance require renewed evidence before further promotion.
- Claim detail and catalog reads now filter and paginate in SQLite, bound worker responses, and avoid transporting unrelated workspace evidence or full observation metadata for catalog rows.

#### Changed

- Hosted sessions now load workspace-scoped plugin catalogs, skills, and MCP settings. Research-kit plugins are available only to workspaces using the matching kit.
- The Findings board restores Lead as its first lane and removes Reported. Model tools can create and list Leads, then promote the same claim after direct observation; human board moves can also promote or return Leads. Disclosed claims remain in Verified while retaining their disclosure status. Control contract v61 and updated finding and memory-summary schemas require rebuilt clients and app servers.
- Fleet research tools now show whether a VM is reserved by the current session, another session, or nobody without exposing owner IDs. Model-facing `fleet.stop` accepts only current-session reservations, and VM guidance checks shared lead/subagent ownership before declaring a capacity blocker.
- Research tracks now rank surfaces by likely impact, available target validation, and stalled epochs. Session and first-touch guidance prioritize reachable vendor APIs and SDKs, seek new security surfaces after low-yield work, and keep third-party integrations outside the recorded boundary.
- Security research can add unlisted resources covered by recorded broad scope inclusions or rules. Resource first touch now sends the recorded boundary to Auto-Review, keeps explicit exclusions authoritative, and makes approved discoveries eligible for surface research; the Codex tool bridge uses the same review path. A scope change invalidates prior ambient approvals for renewed review. Older stored Security profile snapshots receive the updated guidance at prompt assembly without changing their saved hashes.
- Research tracks now score surface actionability from fresh canonical evidence, decay stale or stalled work, prioritize child proof paths before exhausting resource roots, and return periodically to breadth. Checkpoints record the actual validation environment, reward localhost-only target evidence less, and prevent completion of target-dependent work from host-only tests. Existing track surface rows gain score and validation columns automatically. Epoch prompts favor authorized target execution and record unavailable device or VM validation as a coverage gap; control contract v60 requires rebuilt clients.
- Security report creation now advances one verified finding with current reproduction, independent review, impact, and proof evidence. Historical review bindings from retired composite records remain valid until their reviewed content changes.
- `finding.create` records directly observed claims with durable evidence; `lead.create` records Leads for promotion through the same lifecycle. Human board transitions retain their override audit trail.
- Session storage schema v9 stops recording replay interval events; existing historical rows remain in the database. The surface map projects current first-touch state and active agent positions.
- Only Goal mode exposes `session.disposition`; its model input is now achieved, continue, or waiting on a concrete external change. Ordinary sessions store their final response without a model-authored disposition, while existing disposition records remain readable.
- Research goal suggestions now use one short model response per goal, compact security and surface context, and per-goal retries. Generated goals persist incrementally; version 3 caches replace the earlier bulk candidate pool and its strict grounding and similarity filters.
- Surface mapping guidance and the automatic foundation scout now prioritize attacker paths, trust boundaries, security-relevant sinks, and plausible unauthorized effects; harmless defects do not count as security findings or coverage by themselves.
- Surface focus results and subagent activity now include a bounded hierarchy trail for live session visualization.
- Fresh research sessions receive only essential workspace identity and authorization context; campaign, surface, and continuity snapshots remain available during session recovery. Asset coverage is no longer inferred from a single memory record.
- Goals is now a prompt-only built-in feature. The app-server persists its enablement and prompt edits with the other Optional Features.
- The app-server registry now stores feature prompt edits and snapshots them into session plugin catalogs. Description-only edits retain default prompt instructions.
- Native OpenAI research requests now include Daybreak Blue access automatically, including resumed sessions and Fleet brokered completions; older launch flags remain accepted.
- Bundled managed-plugin registry entries now retain explicit installation state and absorb earlier filesystem imports of the same bundled directory. Session launch installs plugins required by its research kit.
- Built-in harness feature packages now live under `app-server/resources/harness-features`. Introspection uses feature discovery and loading while retaining its saved registry ID and enabled state; Quick Chat refuses to start when Introspection is disabled.
- Canonical session event reads now accept a backward cursor, allowing Desktop to load older transcript pages without transferring the full session at once. Desktop and app-server must be rebuilt together.
- OpenAI server-side and local fallback compaction thresholds now scale from the selected model context window instead of imposing a 96k active-context ceiling.
- Public history recall now supports paginated NVD/OSV, public GitHub issues/PRs and releases, and supplied document pages, retaining structured advisory applicability and explicit partial/error coverage. Provenance adds bounded `prior_art.fetch` with content-hash-checked pages and an explicit `repository.fetch_history` operation that preserves worktree files while fetching or deepening named remote history. Model search cards defer large details to source URLs; first-touch guidance now states actual source coverage.
- Agent claim recall now supports workspace-scoped `claim.get` for leads and findings, with evidence provenance, transition history, duplicate links, and revision-checked detail pagination in the Claims plugin. Lead and finding catalogs expose continuation offsets; search and recall guidance direct agents to record details instead of treating catalogs as complete records.

- Session launches and continuations read the current managed-plugin selection, preserve explicit disablement, and reject native tools without declared plugin or core ownership.

- Hosted research workers no longer open the app-server SQLite database. Research stores delegate synchronous SQL through a private worker-to-host mediator whose host-owned connections are restricted to the session's registered database, leaving the resident app-server process as the only database-writing entity.
- The app-server now owns the existing workspace-state and user-global registry stores, including migrations, settings, session indexing, artifacts, and project-structure persistence, behind versioned allowlisted operations.
- Removed the former app-server codename from Beale source, packages, protocol adapters, UI, tests, and documentation. Runtime packages now use the `@beale` namespace and app-server terminology throughout.
- Existing projects retain their profile and memory hashes, and pre-Beale storage directories, environment overrides, runbook metadata, migration histories, and SQLite tables are adopted without deleting stored data.
- OpenAI-led hosted sessions now map the app-server-owned Fast mode preference to the Responses API `service_tier=priority` request field while rejecting the option for non-OpenAI Lead providers.
- Hosted research sessions now recover automatically from up to two unexpected worker or provider failures without replacing the client transport, and app-server startup automatically continues sessions interrupted by its prior process. Recovery continues as a canonical child attempt, resumes compatible native provider state or falls back through the durable-context preflight, preserves steering received during handoff, and excludes explicit pauses and stops as well as approvals, policy or scope blocks, credential failures, integrity faults, and invalid configuration.
- Workspace research suggestions now track novelty across prior scope versions and profile snapshots, expose generation and selection history to the suggestion model, over-generate grounded candidates, reject semantic paraphrases and generic surveys, rank concrete evidence-linked goals, and retry once with validator feedback before updating the cache.
- New research sessions now run an isolated read-only context preflight that selects a bounded, canonical subset of workspace resources, repositories, prior research, and AGENTS-declared directories before the lead model starts. Preflight progress appears in normal session commentary; invalid selections fall back to a compact deterministic projection, while native provider resumes retain their existing context.
- The app-server now owns operator-authenticated `report.replace_packet` and `report.replace_recording` canonical operations that validate and transactionally import user-selected ZIP packets and media recordings into durable report storage. Report recording metadata migrates with the app-server schema, memory-summary advances to v10, and the app-server contract timestamp and attachment capabilities advance together.
- `runbook.run` results now include the durable runbook title so client commentary can identify executions before the full runbook catalog loads.
- Verified findings no longer require review in a separate research session. Durable independent-review evidence remains required, while a distinct non-authoring reviewer in the originating session can approve the finding and allow reporting to proceed immediately.
- Advanced subagent mode now uses the same direct collaboration controls and concurrency behavior as Simple mode while requiring each delegated subagent to be assigned one responsibility: Discoverer for general analysis, Prover for reproduction, Reviewer for independent approval review, or Reporter for an approved finding's submission report. The former batch ledger, waves, coordinator checkpoints, and specialized work controls are removed.
- Subagent orchestration now sits behind a provider-neutral runtime contract and stable mode factory shared by the OpenAI, Anthropic, and Z.ai execution loops. The existing direct pattern is named Simple and remains the compatibility default.
- Runbooks no longer track a separate draft, active, completed, or archived lifecycle. Migration 14 removes the legacy status column, notebook schema v2 removes the metadata field, model-facing tools remove lifecycle inputs and filters, memory-summary schema v7 and protocol contract v8 omit the field, and latest execution state is the canonical runbook health signal.
- Research-profile workflow IDs are now compatibility identifiers for suggestion lanes and resume provenance only. Lane prompt instructions, output requirements, and collaboration recipes are no longer injected into live sessions, and full campaign nodes and edges are replaced at startup by bounded momentum, track, gap, contradiction, and count state.
- Security research now balances falsification with positive proof obligations. Candidate checkpoints and campaign actions seek evidence for attacker influence, reachable sinks or violated invariants, observed behavior, reproducibility, composition, and impact while reserving refutation for evidence that genuinely contradicts a necessary link in the relevant revision and environment.
- Security first-touch history now covers advisories, vendor bulletins, release notes and security-content pages, fixed-version records, official and upstream source history, vendor forks and source drops, and referenced fixes, with dated no-match and deferred-source records retained alongside matches.
- Collaboration now uses lax channel messaging instead of room phases, barriers, and quorum waits. Spawned agents inherit bounded channel history, and their terminal results or failures are appended durably for later sessions.
- The app-server packages now live in the shared monorepo workspace: the engine at `packages/research-agent` and the shared protocol/host runtime at `packages/app-server-runtime`, with the `node:test` suite, examples, patches, and architecture notes at the repository root.

#### Added

- Resource-linked prior-art searches and extracted source documents now persist in an additive SQLite table with retrieval, session/revision, and coverage metadata. Workspace sessions require a resource identity; Knowledge supports paginated offline recall through resource.catalog. Existing session traces are not backfilled.
- Agent recall now uses one workspace-scoped `history.search` tool across canonical claims, knowledge memories, and runbooks, with multi-category and category-specific filters. The prior memory-only search is removed from new sessions while historical activity remains readable and counted.
- Added reversible research-claim deduplication with optimistic revisions, audit transitions, canonical-only catalogs, and model tools that coalesce redundant claims during research. Protocol contract v14 advances memory-summary schema to v12, finding schema to v5, and the path-free mobile workspace-memory catalog to v4.
- Added a durable research-resource catalog that distinguishes operator-listed scope resources from ambient campaign dependencies such as sandbox runtimes and platform-default binaries or services. Discovery and categorization are non-authoring inventory operations; Auto-Review must verify campaign relevance before first touch, and relevance never expands live-target authorization.
- Added research-claim migration 3 and model-tool support for an explicitly untrusted qualitative rating. Existing claims default to Informational; CVSS, reachability, evidence maturity, and operator risk treatment remain separate trusted records.
- Added workspace-scoped research channel storage and `channel.list`, `channel.get`, `channel.create`, `channel.join`, `channel.post`, and `channel.delete` operations in protocol contract v7. Channel-member migration 2 adds durable lifecycle status, with legacy members retained as unknown.
- Security research sessions now emit a one-time baseline on first contact with each Git repository revision, expose typed `repository.history` and public `prior_art.search` tools, and flag shallow history before novelty conclusions.
- Research-focus enforcement now pauses broad source exploration every 50 calls until a discriminating next action or experiment is recorded. Security candidates expose a computed completion checklist covering evidence, provenance, reproduction, reachability, affected scope, CVSS, prior art, and independent verification.
- Added the migrated security-finding tracking aggregate and `finding.revise` tool. Reachability requires durable claim evidence, CVSS assessments retain version/vector/nomenclature, affected scope and external references remain structured, and model-authored revisions cannot accept organizational risk.
- The app-server is now a standalone process with two entry points over one server core: a tray-resident Electron host for Windows notification-area and macOS menu-bar use, and a plain Node headless mode. Both write a `~/.beale/app-server.json` discovery record (endpoint, pid, operator token) so clients can find a running instance, enforce single-instance operation, and support a `--check` boot validation.
- Added an app-server control-plane authentication model: an operator bearer token guards session create/list/stop while per-session tokens keep guarding individual WebSocket transports; `GET /health` stays unauthenticated.
- Added an app-server session catalog (`GET /sessions`) with bounded retention of terminal sessions (`completed`, `failed`, `stopped`) so clients can reattach or observe outcomes after a run ends.
- Added bounded cursor pages for session transcripts and traces, targeted event-detail reads, current collaboration snapshots, and separate capture metadata/detail queries.
- Added a workspace-owned canonical finding store with stable identities, optimistic revisions, append-only ordered transitions, model authorship, and evidence-gated observation, reproduction, independent verification, report-ready, disclosure, rejection, and stale states.
- Added migration 12's durable runbook execution ledger so reproduction gates validate successful app-server executions rather than model-supplied status claims. Historical notebook-only run metadata is not promoted into the trusted ledger; rerun an existing runbook before using it to advance a finding.
- Added migration 13's independent runbook content revision and execution counters. Existing content revisions are conservatively backfilled from recorded model authorship, authored runbooks' non-author revision events are reclassified as execution state, and historical notebook-only cell execution counts remain zero.
- `runbook.run` and live session controls now accept inclusive `startCellId`/`endCellId` ranges, and `runbook.get` exposes stable cell IDs and indexes so failed procedures can resume after repair without repeating successful prefix cells.
- Added campaign graph projection and agent context for authorized assets, memory, findings, runbooks, reports, coverage gaps, contradictions, prioritized next actions, and typed momentum.
- Added `finding.list`, `finding.create`, and `finding.transition` tools for the bundled security profile.

#### Changed

- Campaign status, finding catalogs, and runbook catalogs now return compact bounded projections with revision tokens for unchanged reads; runbook detail defaults to a smaller cell page, and collaboration guidance treats startup campaign state as a bounded orientation summary rather than a complete shared catalog.
- Protocol contract v4 makes core session queries metadata-only, bounds update pages by count and bytes, and advertises bounded-read and targeted-detail capabilities.
- Live model text and thought deltas remain available on the WebSocket transport but durable session storage retains only completed snapshots. Context-composition telemetry is recorded once per agent turn/model request.
- Session captures now reference normalized durable event streams instead of embedding complete event timelines and agent diagnostics. Migration 4 compacts existing capture rows and refreshes their integrity hashes.
- Protocol descriptors expose runtime build identity, schema versions, and required capabilities; memory-summary v3 adds runbook content and execution metrics, and WebSocket server hellos carry the same runtime contract metadata.
- Runbook execution state still advances the internal optimistic-concurrency revision, but no longer creates content revision events; content edits, completed runs, executed cells, and latest run status are tracked independently.
- Workspace context may carry host-derived source revision, environment fingerprint, and authorized asset identities for campaign replay and coverage without treating that workspace-wide snapshot as a finding-specific verification identity.

#### Fixed

- Runtime-worker database transactions now hold an app-server broker lease through commit or rollback, queueing concurrent worker writes and host catalog reads instead of deadlocking the main event loop or failing with `database is locked`.
- Research claims now accept same-status evidence appends as immutable revisions, allowing agents to preserve one finding identity when new research confirms its existing maturity instead of creating a duplicate claim.
- Goal-mode sessions now audit an achieved disposition against the current request and all live user steering before stopping, preventing a broader persistent objective from ending research while a stricter requested result remains unmet.
- Native and local research-context compaction now preserve current user steering as authoritative user-role context, preventing resumed goals from reverting to an older broad objective or crediting unchanged historical claims and reports as new session work.
- app-server lead agents now remain active while delegated reviewers or other subagents are still running, consume their terminal results, and re-read canonical state before the visible final response; provider-backed collaboration continuations also receive results that complete during terminal settling instead of returning an earlier claim-status snapshot.
- Host-specific research guidance now excludes PowerShell and WSL from macOS and Linux shell and runbook tool contracts while retaining it on Windows.
- Session catalogs now read incrementally maintained token, cost, and last-message summary metrics instead of repeatedly scanning every canonical event, preventing active Desktop and iOS polling from starving live commentary on large app-server databases.
- Windows shell execution now detects PowerShell 7 or inbox Windows PowerShell by absolute host path, resolves bare `pwsh` and `powershell` runbook runners through that detection, and uses PowerShell as the default Windows command shell; WSL remains available through an explicit runtime selection.
- Independent claim review now distinguishes agents within a research session: a subagent that did not author the claim may promote it, while the root or any contributing subagent still cannot approve its own work. Claim transitions now retain both session and agent attribution, with conservative handling for legacy unattributed revisions.
- macOS Desktop now starts the tray app-server through LaunchServices so the process retains Beale's Local Network privacy identity. A private, owner-only, one-shot environment envelope preserves host configuration and credentials without placing them in launcher arguments, and is removed immediately after startup.
- Security research now recovers stateful VM, device, sandbox, and remote-shell access by preserving known-good lifecycle ownership and guest identity, diagnosing transport separately from authentication, retrying bounded readiness with refreshed addresses, and recording repaired non-secret access recipes instead of treating setup failures as research blockers.
- Successful `runbook.run` calls now return their durable execution ID, and runbook catalogs expose both the latest run ID and `latestSuccessfulRunId` so reproduced-finding promotion can cite an accepted ledger entry after the execution event has passed. The app-server contract timestamp advances with the runbook execution projection.
- Finding staleness now requires typed identities for the same resource, preserves the verified source and environment baseline, and is no longer mutated by summary reads or session startup. Research-claim migration 4 restores claims whose latest host transition used the former incomparable workspace digests while retaining an audit transition.
- Campaign startup now treats provisional `No Title Yet` session titles as absent and derives each track from its research objective, excludes the in-flight session from historical replay, and creates a distinct track unless continuation is explicit. Runtime- and replay-originated placeholder aggregates are non-destructively split from stored session prompts and titles during startup or canonical summary reads, then archived without disturbing active legacy runs.
- Broad code-intelligence scans now have default runtime deadlines, propagate cancellation, skip symbolic-link directories, and bound directory, entry, file, and byte traversal. Session summaries and incremental updates also agree on turn-derived token and cost totals when provider summary telemetry is absent.
- Hosted Memory Dreaming now accepts compatible legacy nodes that were included in the model's curation input, preventing valid plans from failing as unknown during app-server application.
- WSL folder-delete safety checks now evaluate Linux targets only against WSL protections instead of first resolving them as host paths, preserving the intended diagnostics and platform-independent behavior.

- Persisted live events now use mutation receipts without re-reading the complete session after every append.
- app-server core migrations can adopt an existing subject-scoped Beale memory database without attempting legacy tier-column indexes or migration steps.

#### Security

- Finding tools no longer accept model-supplied session or actor provenance. Lifecycle advancement requires matching durable evidence references, successful workspace runbook execution records, exact workspace report identities, and a verification session distinct from the finding's origin.

#### Changed

- Source repository candidates now retain the cloned directory recorded on their workspace resource metadata.
- On Windows, `shell.run` command form now uses an installed user WSL distribution by default, accepts explicit `host` or `wsl` runtime selection, and translates Windows workspace paths and working directories for Linux execution. Direct utility calls remain native unless WSL is requested.
- Built-in file reads and repository searches now retain complete audit outputs while sending compact evidence-focused projections to models, omitting repeated workspace-root catalogs. Tool observation telemetry records full and model-visible result sizes plus removed characters per call.
- Runbooks now execute complete ordered code-cell sequences or individual cells through the canonical shell-safety boundary, require and persist a Localhost, Device, VM, Web, or Other proof target plus the target OS for Device runs, emit execution lifecycle updates, and retain per-cell status, duration, exit code, and bounded output. `runbook.run` exposes the same contract to models, while Auto-Review classifies proofing and denies proof commands without trusted runbook context.
- Asynchronous repository materialization no longer imposes a fixed clone timeout, retains bounded Git output, and leaves active temporary checkouts alone for seven days so large blobless shallow clones can finish safely.
- Security report guidance now requires a reader-first impact summary, subsystem explanation, ordered vulnerability chain, scoped impact, packet-driven reproduction, root cause, and remediation coverage.
- Model context now starts with at most eight compact memory cards under a 6,000-character budget; `memory.search` returns bounded summary cards, collapses unchanged per-agent results to references, and reserves complete bodies, attributes, evidence, and relationships for `memory.get`.
- Collaboration rooms now use clean context at protocol-phase boundaries and summary-first status, publish, and wait results with explicit packet cursors. Model-facing room packet content is capped at 6,000 characters.
- Ordinary research prompts now defer Beale workspace, session, resource, and maintenance MCP tools unless the request explicitly asks for those management capabilities. Tool outputs use smaller model-facing limits, and active context compacts proactively near 96,000 estimated tokens.
- Session summary DTOs now include bounded aggregate token usage derived from model-session update events without hydrating full event histories.
- Security 1.7.0 and Mathematics 1.5.0 now expose eight active memory types. Security replaces new Source and Sink records with role-classified Flow Endpoints, retires Historical Bug and Procedure, and includes compatible retired rows when searching their replacement types; retired IDs remain readable but are omitted from model-facing catalogs.
- Session persistence now transactionally migrates embedded event timelines and capture bodies into individually SHA-256-verified rows. Lifecycle documents remain bounded, live event appends no longer rewrite prior history, and cursor/summary reads avoid hydrating data they do not return.
- Session list and summary-list protocol commands now accept repeated workspace IDs and query them in one bounded database pass, avoiding one CLI startup per workspace for cross-workspace catalogs.
- Session lifecycle transitions can now atomically update editable prompt, provider, model, reasoning-effort, and workflow configuration alongside canonical session metadata.
- Added bounded `session.get_update` and `session.append_event_receipt` protocol DTOs so clients can poll event suffixes and persist live events without retransferring prior events or capture bodies.

#### Added

- Added OpenRouter as an API-key-only research provider using the Pi model catalog, with `openrouter/auto` as the default lead and auxiliary route and explicit routed-provider policy-risk preflight acknowledgement.
- Added migration 11 revision-level model authorship for memories, runbooks, and reports. Model-written revisions retain provider/model attribution, and aggregate records expose every distinct contributing model.
- Security reports now attach a durable `submission.zip` packet imported from the active workspace, with packet metadata retained across report revisions.
- Added correlated host approval for annotated MCP mutations, multimodal MCP tool-result projection, and disabled-by-default built-in Agent Plugin definitions.
- Added context-composition telemetry for startup sections and every model request, including bounded character, estimated-token, role, message, and tool-definition counts without recording hidden instruction content.
- Added protocol-v1 operations and exported harness services for auxiliary model-job resolution, provider semantics and completion, source inspection/materialization, Agent Plugin registry/runtime assembly, and workspace Dejunk maintenance.
- Added protocol-v1 operations for workspace memory summaries, complete Memory Dreaming preparation and reversible state management, runbook/report document reads, and manifest-backed artifact resolution so non-Beale clients can use the same app-server-owned boundary.
- Added app-server-owned revisioned session aggregates with transactional capture import, lifecycle transitions, live-event persistence, and versioned CLI create/query operations.
- Added the exported `@beale/app-server-runtime/protocol` v1 client contract with versioned success/error envelopes and `appServer protocol describe --json` capability discovery shared by CLI and WebSocket clients. Operations enter the advertised registry only after adopting the envelope.
- Added a versioned client-neutral WebSocket session transport for live events and controls, with loopback-only binding, bearer authentication, one client per run, bounded messages, correlated control envelopes, and fail-closed disconnect handling.
- Auto-Review denials can now pause for a correlated one-command researcher override, with compact trusted authorization and operator-managed execution context supplied to the reviewer.
- Added a Longshot workflow to bundled Security Research 1.6.0 and Mathematics 1.4.0. Security Longshots hunt for evidence-gated reportable high- or critical-severity vulnerabilities, while Mathematics Longshots pursue concrete leverage points toward major breakthroughs.
- Added Z.ai provider support with GLM-5.3 and GLM-5-Turbo catalog entries, `ZAI_API_KEY` routing through Pi, official ZCode app-server execution for subscription-backed lead and collaborator agents, resumable ZCode sessions, a session-scoped governed MCP tool bridge, and cybersecurity policy-risk preflight acknowledgement.
- Added a bounded provider-neutral auxiliary text-completion boundary for host support jobs, including authentication preference and usage-limit fallback routing; Anthropic requests use the official Claude Agent SDK and CLI path.
- Added atomic, provider-neutral collaboration rooms with phase-gated independent memos, targeted peer challenges, responses, lead-owned synthesis, structured evidence/confidence/uncertainty packets, and bounded continuation recovery. Research profiles now own workflow-specific collaboration recipes; bundled Security Research 1.4.0 and Mathematics 1.3.0 define separate domain roles and review protocols.
- Added the access-restricted `gpt-daybreak-red-latest` OpenAI Codex model with the same runtime capabilities as Daybreak Blue; host frontends may gate its visibility behind an explicit opt-in.
- Added bounded heterogeneous breakout-room orchestration across OpenAI, Anthropic, and xAI, including provider-aware agent identities, room metadata, independent-first-pass guidance, peer challenges, lifecycle activity, and strict host-written collaboration configuration.
- Added migration 9 artifact revision events so Runbook and Report revisions retain their session and timestamp for workspace activity timelines; existing artifacts receive a conservative latest-known revision event.
- Added first-class revisioned Markdown reports with Complete and Stale states, dedicated `report.*` tools, and workspace artifact storage. Migration 8 adds report metadata, and bundled Security Research and Mathematics profiles advance to 1.2.0 with domain-specific report guidance.
- Added a bundled Mathematics research profile with domain-specific memory types, evidence rules, relations, and exploration, proof, verification, and synthesis workflows; `profile resolve --profile-id mathematics` exposes it to host frontends.
- Exposed the bundled profile ID catalog, profile resolver, Mathematics default, and deterministic profile hash through the narrow `@beale/research-agent/workspace-tools` compatibility surface for local agent bridges.
- Added a narrow `@beale/research-agent/workspace-tools` compatibility surface and stored workspace resolvers for external local agents, including deterministic workspace identity, Beale research-subject precedence, external session membership, recorded authorization projection, and hash-validated active research-profile snapshots with workspace-profile fallback.
- Added strict schema-v1 research profiles with a bundled security default, workspace and explicit resolution, deterministic hashed snapshots, arbitrary workflows, domain-specific agent and workspace language, dynamic memory catalogs, capability defaults, auxiliary model-job routes, presentation labels, a resolver CLI envelope, and a complete general-research example.
- Added Manual Approval, provider-small-model Auto-Review, and Danger Mode authorization for host shell commands, including live mode changes and correlated concurrent approval responses.

#### Changed

- Root agents now record three structured follow-up prompts inside the existing final session disposition. Flow captures expose those prompts as next-prompt metadata, allowing clients to offer end-of-session continuations without launching a separate model job.
- Consolidated CLI envelopes, WebSocket messages, transport constants, factories, and validators in `@beale/app-server-runtime/protocol`; CLI operations now echo client request IDs, WebSocket protocol errors use the shared error detail DTO, and the legacy WebSocket export path remains an alias for protocol v1 compatibility.
- Centralized provider small-model defaults, profile job applicability, plugin validation, repository checkout behavior, and retained maintenance policy in app-server so clients no longer duplicate those semantics.
- The authenticated WebSocket session transport is now the sole live event and control boundary for Beale and future clients.
- `shell.run` now accepts complete platform shell commands as well as direct executable-plus-argv calls, permits executable paths, and preserves host HOME-family environment variables while retaining shell authorization and credential-variable filtering.
- Repository search can now target any readable absolute host directory, not only configured workspace repository hints. Security Research 1.5.0 introduced bounded repository search and file reads alongside shell access by default.
- Adaptive collaboration is now explicitly optional and evidence-driven: agents stay solo for sequential work, delegate only when expected evidence gain justifies coordination cost, reuse relevant subagents, and treat discovery parallelism as an opportunity rather than a requirement.
- Bounded and batch-hydrated memory recall candidates before context ranking, combined prompt-term recall into one query, and restricted relationship loading to candidate nodes.
- Split lightweight CLI commands from the full research runtime, moved cybersecurity rejection checks ahead of database and tool initialization, and limited concurrent MCP discovery to allowlisted servers.
- Research runs now honor host-supplied per-provider Subscription or API key preferences across lead agents, collaborator agents, and title generation. Explicit subscription usage-cap and API-credit exhaustion errors switch once to an available alternate source without falling back for policy, authentication, or ordinary transient errors.
- Extended the Anthropic catalog with the access-restricted `claude-mythos-5` model for official Claude Agent SDK and Claude CLI routes; host frontends may gate it behind an explicit opt-in.
- Collaboration routing now permits multiple distinct models from one provider while rejecting duplicate provider/model entries.
- Single-worker delegation now creates an ordinary subagent by default. Breakout metadata is explicit and reserved for rooms with at least two collaborating subagents; lead agents are instructed to delegate a same-model representative instead of joining a room themselves.
- Anthropic breakout workers run through the official Claude Agent SDK, while OpenAI and xAI workers use their native Pi adapters; all routes share the lead session's governed workspace tools and authorization boundary without sharing provider-native conversation state.
- Runs under the bundled Security Research profile now require the selected provider's host-recorded policy-risk acknowledgement during authorization preflight: Trusted Access for Cyber plus policy risk for OpenAI, Cyber Verification Program plus policy risk for Anthropic, and policy risk for xAI.
- Anthropic execution now uses the official Claude Agent SDK and its Claude Code agent process, with app-server's governed research tools bridged through an in-process MCP server. Subscription sign-in and status delegate to the installed official Claude CLI instead of storing or replaying Anthropic OAuth tokens; API-key use remains available through `ANTHROPIC_API_KEY`.
- Cybersecurity report creation now requires an explicit confirmed chain with recorded reachability, impact, and proof evidence; observations, hypotheses, and primitives must be upgraded before they can become reports. The bundled Security Research profile advances to 1.3.0.
- Extended the xAI provider catalog with Grok 4.6, including its 500k context window and low-through-xhigh reasoning controls.
- Research profiles can now define a session-heat palette and status-specific heat for each memory type; the bundled Security Research and Mathematics profiles include distinct defaults.
- Standardized the bundled Mathematics profile presentation labels on Memory and Runbooks.
- Extended the built-in provider catalog with Claude Opus 5 and the OpenAI Codex `gpt-daybreak-blue-latest` model for runtime selection and host frontends.
- Made durable memory type and status IDs open profile-defined strings, with renameable display names, aliases, retirement and replacement metadata, typed attributes, conditional evidence/asset/neighbor requirements, status polarity and context weighting, profile-aware tool schemas and model context, and readable grandfathered rows whose stored IDs are retired or unknown.
- Added bounded JSON attribute and evidence inputs to standalone memory save and correction commands so profile-required schemas can be satisfied outside an agent run.
- Added immutable, separately hashed memory-catalog provenance so workflow-only profile changes share compatible nodes, incompatible catalogs do not silently merge identities, and legacy rows remain explicitly unrecorded.
- Made catalog evolution compatible per stored node instead of treating every exact catalog-hash change as a new memory universe; presentation edits and unrelated additive entries preserve recall and stable identities, while legacy pre-profile rows remain confined to the bundled security-compatible lineage.
- Made neighbor requirements executable through atomic node-and-link writes, made duplicate attribute keys wholly type-conditional, and allowed memory-disabled profiles to use an empty catalog.
- Pinned each run, capture, and continuation to one normalized research-profile snapshot and workflow; legacy memory-description overrides now produce a new effective profile hash.
- Made the configurable memory-type descriptions the authoritative taxonomy for research-agent prompts, with a validated CLI transport for host frontends.
- Reworked model-context compaction to use copy-on-write message arrays, compact toward a lower watermark, retain untouched immutable messages by reference, discard history before the latest accepted native OpenAI compaction boundary, and release the loop's discarded message accumulator after each turn.
- Returned `memory.save`, `memory.correct`, and `memory.link` to root agents and subagents alongside memory search and retrieval, so the active agent with full research context directly owns durable persistence.
- Replaced storage tiers with subject-owned memories that accumulate session and workspace membership lists whenever they are saved or corrected; memory search now uses a single Session, Workspace, or Subject scope while save no longer asks the model to choose ownership.
- Loaded Codex-compatible `AGENTS.md` guidance once per invocation from the host configuration and active workspace into root and subagent system context, including continuation invocations, while retaining only source metadata in durable events.
- Preserved OpenAI Codex commentary and final-answer message phases in live root and subagent output, selected only terminal answer text for captured results, and instructed every research agent to emit concise user-facing commentary while working.
- Calibrated the core research system prompt around world-class security-research capability, adaptive subsystem exploration, and treating hypotheses as temporary leads rather than binary session objectives.
- Made research-goal lifecycle state host-managed: terminal state is inferred from structured session dispositions, model-facing goal controls were removed, and continuations now use bounded research-focused context.
- Added `--goal-objective` so frontends can keep a concise persistent objective separate from an expanded research prompt.
- Added host-side research checkpoints after every native, local, or retry compaction, persisted goal/focus state across process resumes, bounded repeated-read recovery with later and externally-triggered state probes, and sustained tool-only loop steering. Checkpoints replace prior copies, retain bounded decisive tool evidence in a distinct provider-safe host assistant-data envelope without rewriting real tool results, and host-control events survive flow-capture recovery.
- Explicitly resumed terminal goals now reactivate for the new invocation while preserving prior turn history, and host-generated continuation messages no longer elevate model-authored summaries or tool arguments into user-role instructions.

#### Fixed

- Auto-Review now requests schema-constrained Anthropic decisions, gives provider reviewers a larger bounded output allowance, retries one malformed response or transient provider failure within the existing timeout, and records sanitized timeout, authentication, quota, model, provider, and response-shape failure categories while continuing to fail closed.
- Native OpenAI Responses compaction is now gated by provider identity as well as wire protocol, preventing xAI, OpenRouter, and other OpenAI-compatible providers from receiving OpenAI-only request fields. Context telemetry now records the active provider, model, API, and context window.
- Stray non-JSON diagnostics from stdio MCP servers are now retained in a bounded diagnostic buffer instead of escaping the stdout handler and terminating the research host.
- Session protocol failures now distinguish SQLite structural corruption and application-level hash mismatches from ordinary operation errors, with non-retryable instructions to stop writers, preserve the original database, and restore or repair before retrying.
- Retried transient provider WebSocket disconnects in the active research turn instead of failing the entire session after an otherwise successful shell-approval pause.
- Added compact session-list summaries that omit event timelines, capture payloads, and final responses, preventing routine client refreshes from overflowing child-process protocol buffers as session history grows.
- Added atomic startup recovery for app-server-owned active sessions, marking their active attempts paused with explicit interruption metadata and a canonical recovery event so restarted clients cannot rediscover stale active state.
- Session `get` and `list` now use read-only SQLite connections after one-time schema initialization, while session writers wait through brief lock contention, preventing active-run event persistence from blocking client queries or surfacing transient `database is locked` failures.
- ZCode subscription readiness now recognizes the official desktop app's shared OAuth credential without requiring the unrelated CLI config file.
- Subscription-preferred model routes now mask ambient provider API keys until an explicit usage-limit fallback, preventing xAI subscription sessions, title generation, and shell review from silently using API-key billing when OAuth credentials are unavailable.
- Made live model deltas incremental instead of repeating accumulated text, and serialized CLI event-stream writes with stdout backpressure.
- Multi-repository search now accepts an explicit configured root, uses a 30-second default bound, and returns clearly marked partial results at the deadline instead of discarding prior matches; raw search utilities use a shorter default timeout and report exit status 1 as a no-match outcome.
- Model streams that stall or end after reasoning without actionable output now retry automatically before exposing uncommitted reasoning, while explicit subagent routes accept either separate provider/model fields or a validated provider/model route.
- Missing host utilities now produce actionable platform-aware diagnostics without encouraging repeated commands or automatic trust of repository-controlled runtime configuration.
- Surfaced Claude Agent SDK progress text as phased live commentary, with Claude-specific instructions to emit concise ordinary-text updates without exposing extended thinking.
- Repository search now uses Git's native working-tree search path for Git repositories and enforces cooperative cancellation, elapsed-time, and file-traversal bounds for fallbacks, preventing low-match searches in large multi-repository workspaces from running indefinitely.
- Claude Agent SDK runs now receive bounded, redacted governed-tool output as readable model content instead of status-only audit metadata, restoring evidence access for Anthropic lead and breakout agents.
- Anthropic re-authentication now clears an existing Claude CLI session before starting an explicit Claude.ai subscription login, preventing the action from silently retaining the previous authentication.
- Added a file-backed resume fallback prompt option so host frontends can continue large sessions without exceeding operating-system process command-line limits.
- Retried transient provider and transport failures during background session-title generation before reporting the title job as failed.
- Aligned memory tool schemas and research-agent guidance on lowercase-hyphenated root-cause keys while treating source, sink, and asset links as recommended rather than required for confirmed chains.
- Prevented long research turns from retaining full-context deep copies for ordinary and parallel tool calls; spawn inheritance uses bounded structural snapshots, while model-visible tool details omit full outputs that remain available in canonical observed events and artifacts.
- Aborted the underlying tool execution when its runtime budget expires so a late shell approval cannot spawn a process after the command was reported blocked.
- Made context-window recovery one-shot, authoritative for subsequent turns, and durable in resumable state while stripping bulky raw tool-result details.
- Kept peer-agent output in a lower-trust assistant-data envelope, rejected self-messaging, derived safety-recovery authorization only from host workspace metadata, retained adopted recovery context across later turns, and kept provider error text out of host steering instructions.
- Limited safeguard recovery to one automatic retry, then wait interruptibly for correlated host steering and broadcast it to every active agent without changing provider sessions; reasoning-only rejected output is discarded, transient retries are bounded, and root failures clean up active descendants.

#### Security

- WebSocket bearer tokens are consumed and removed from app-server's process environment before runtime tools can inherit it.
- Enforced the official Claude boundary for Anthropic: Pi executors now reject Anthropic, Pi-authenticated model registries omit it, auxiliary title and shell-review jobs always use the Claude Agent SDK, and legacy app-server Anthropic credentials are cleanup-only.
- Real cybersecurity-profile runs now fail closed unless their workspace context contains a host-recorded authorization boundary.
- Kept stored workspace binding and profile results free of database, storage, and profile-source paths so host-held credential references remain withheld.
- Removed app-server's application-level network profiles, destination allowlists, temporal network authorization gate, and fail-closed network veto. Network intent remains reviewer-visible audit metadata, while enforceable network isolation is delegated to operator-managed system controls.
- Kept profile capability choices inside host policy: workspace and explicit profiles have no executable authority without direct host grants or bounded family/side-effect ceilings; MCP and selected skills remain explicit host-only, profile MCP server IDs can only restrict a host allowlist, and only the code-owned bundled security profile retains deliberate local shell defaults. Direct agent bootstrap now rejects stale resolved-profile hashes before compiling context, and non-security safeguard recovery uses neutral profile and workspace-boundary language while the bundled security profile retains its stronger security-specific recovery policy. The bundled security profile now requires evidence for new or transitioned confirmed primitives and chains without retroactively invalidating legacy rows.
- Enforced shell authorization after immutable utility and protected-directory checks but before lease acquisition or process spawn; Auto-Review uses assigned provider-small-model defaults and fails closed even when a provider ignores cancellation, Manual Approval refuses commands whose executable fields cannot be displayed exactly, and shell events/results omit raw stdin while redacting paired credential arguments, cookie values, and authorization headers.

#### Removed

- Non-security workspaces are omitted from host discovery and scheduled runs, and the host and worker reject new non-security research sessions. Stored records remain intact; the app-server contract requires rebuilt clients and host.
- Removed Topics operations and model-facing collaboration tools. Legacy topic snapshots remain readable for compatibility, and the shared app-server contract requires rebuilt clients.

- Removed the second-model background memory curator, its advisory `memory.request` tool, provider-model CLI options, turn queue, notifications, and synthetic activity events.

## 0.9.0

The release tag was not published. Its workflow stopped during annotated-tag validation before either platform signed an installer.
