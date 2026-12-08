# Beale desktop preview

New Research shows a Swarm selector above Compute. When Swarm is enabled for the selected workspace, choose None for standalone work or Subagents. With Swarm disabled, the selector remains visible, muted, and disabled with a Feature Disabled value. Standalone work shows Agent Compute; Subagents shows Lead Compute, Discovery Compute, and Validation Compute. The first session request includes the selected mode and compute clusters. Local Only runs the main agent and subagents on the app-server host, including Subagents sessions. Lead Compute is independent from Discovery and Validation Compute. Only explicit VM/container selections use guest runners through the app-server proxy; Swarm itself does not require guest setup. Local standalone work retains the app-server session loop.

When Subagents is enabled and selected, a Swarm header tab opens a live topology view. Compact app-server cards group local, VM, and container resources with capacity pies and current agent counts. Hover or select a pie to see its agents and latest commentary. Inference and workspace-enabled Findings, Memories, Surfaces, Runbooks, and Artifacts appear as surrounding cards with workspace totals; Memories totals include entities and assertions. The muted count beside the Swarm title shows active agents against the session maximum. The view updates from session events, the execution snapshot, and workspace object counts while visible. Its dot grid matches the Surfaces graph. Returning to the view shows the last matching session snapshot and workspace totals immediately, then refreshes them in the background. A failed execution refresh preserves the last valid placements; before the first snapshot, the card reports that placement is unavailable. Protocol 3.35 adds the object count query; update Desktop and app servers together.

New Research offers an optional Time Limit under Compute. Enter whole minutes or leave it empty for no limit. The main agent and Swarm workers are asked to finish at the limit; remaining work is stopped after up to 10 more minutes. Protocol 3.28 requires updating Desktop and app servers together.

Stop requests are sent even while a session stream is being admitted. For Swarm turns, the app server records the request, reports nonterminal agents as stopping, and waits for guest agents to confirm termination before completing the turn. Desktop reports a pending stop and makes Stop available again after a wait so the request can be retried if a guest or connection remains unresponsive.
If guest assignments remain unconfirmed after Stop, the recovery view offers Close turn with unconfirmed guests. This fences expired guest leases and records interrupted outcomes, but external guest processes may still run and must be checked separately. Protocol 3.41 carries the stopping subagent status, durable stop state, and settlement endpoint; update Desktop and app servers together.

Container Image can use a local Dockerfile. Load a UTF-8 file or describe the needed tools to the default model. Generation streams progress, reasoning, and the candidate source in a cancellable Quick Chat style panel; the resulting source remains editable in the container dialog before approval. The Dockerfile is saved with the container definition and built by its owning app server when a worker first prepares that container. No local files are included in the build context; multi-stage `COPY --from` works. The resulting image must pass the existing runner probe. Existing image references still work. Protocol 3.29 requires updating Desktop and app servers together.

Editing a Dockerfile creates a new local image tag and container name so running workers can finish on their earlier image. Old warm containers remain until removed by the operator.

Home shows unread Finding and Surface pills on the right of each session title. Each pill opens the corresponding workspace view, which checks that kind across the workspace. Counts are based on successful saved creation tool calls, including subagent calls; checked counts are kept in Desktop preferences. Pills follow each feature's workspace enablement. Protocol 3.25 requires rebuilding Desktop and app servers together.

New research sessions receive short model-generated titles from the app server. Desktop shows them in the Home workspaces sidenav, including its session tooltip; the v2 header keeps its existing contextual title. A prompt-derived title is shown if generation fails.

Session heat stays off until the session creates a finding, including findings from its subagents. The highest non-rejected finding's impact plus reachability (each 0–100) selects Low at 0–100, Medium at 101–140, High at 141–175, and Critical at 176–200. Candidate scores are provisional; screening reassessments take precedence. Legacy unscored findings and findings in other research modes activate Low without inventing scores. Durable rating events update heat during a run; saved detail restores it on reload. Switching to the workspace header tab hides the heat layer immediately. Appearance edits to heat colors still apply live.

Interrupted session tools whose results were lost display their names and arguments for operator inspection. After checking their effects, select **Effects checked — close turn**. The host retains their outcomes as unknown error records and closes the interrupted turn without rerunning them; the session can then continue. Acknowledgement survives retries and restarts. Protocol 3.23 requires rebuilding Desktop and app servers together.

HackerOne and Bugcrowd Research Kits are enabled globally by default in Settings > Research Kits. New Workspace accepts a public program identifier or URL. HackerOne imports its policy and structured scope; Bugcrowd imports a published brief and grouped scope for an in-progress engagement. The default large model reviews the draft, with progress in Quick Chat. Guidance, candidate surfaces, and rules remain editable before workspace creation. The imported source snapshot is saved as `references/hackerone-policy.md` or `references/bugcrowd-policy.md`, with shorter guidance in `AGENTS.md`.

The desktop writes timestamped diagnostics to `logs/desktop.log` beneath `BEALE_V2_HOME` or `~/.beale/v2` and prints the path at startup. The file rotates at 5 MiB with three backups; errors also appear on stderr. Connection changes and session load or turn failures are recorded without prompts or transcripts.

Saved session turns can contain up to 4,096 tool summaries across the returned transcript. Adjacent base, Webfetch, Surfaces, Findings, Memories, Runbooks, Agent Feedback, and Goal Mode calls appear as one expandable row between commentary or reasoning entries, with counts by tool type; standalone calls show their available input or goal state. Collapsed completed work hides tool activity, commentary, and reasoning summaries while keeping the agent's final message visible. The desktop keeps live activity expanded when a turn or reload fails and retains the current transcript on a failed reload.

Features includes optional Webfetch with a single `webfetch` tool for web search and readable page retrieval. It starts disabled and supports workspace scoping for local sessions. Enable it in Extensions > Features.

Features includes optional Agent Feedback with one on-demand `agent_feedback` tool. It has no desktop report viewer; the app-server writes reports to its private `agent-feedback.jsonl` for development review.

The optional Memories feature appears in Features with four on-demand, read-only agent tools. The app-server processes completed main and subagent turns asynchronously using the configured default small model. Session transcript search reads the existing host transcript; long-term entities and sourced assertions live in a separate local `memories.sqlite`. Host-authenticated status, retry, and disabled-workspace clear routes are available through protocol 2.12.

The Extensions Plugins view opens on All Plugins; Available shows only uninstalled plugins, and Installed shows only installed plugins. Cards show a small squircle mark beside each name. The details area lists Skills, Scripts, References, and Assets above a divider, then MCP Servers, Tools, Prompt Templates, and Resources. Skill file counts come from the validated package; installed MCP inventories are discovered at server launch. Cards fill a responsive grid with up to four columns. Its info button opens a selectable, scrollable view of the plugin's `plugin.json` manifest. The desktop fetches the validated manifest from the app-server when connected and can show its embedded manifest for bundled plugins while offline. An installed Plugin card has a workspace dropdown beside its toggle. It starts at All Workspaces; select individual workspaces to limit where the Plugin applies, or deselect all for No Workspaces.

This Rust desktop client uses [Rune](https://github.com/anomalyco/rune), pinned to a specific upstream commit in `Cargo.toml`. The v2 workspace uses Rust 1.99.1 to build Rune directly. The initial window opens Home with a v1-style sidebar with the Beale title above it in the header and New Research and Quick Chat actions inside, and a Workspaces section. Quick Chat remains unavailable; Home shows research and workspace actions, summary counts, and workspace cards before a workspace opens. No app-server selector is shown. The Settings sidenav groups Safety, Appearance, Providers, and Archive under General, and Features, Plugins, and Research Kits under Extensions. Appearance has Colors and Typography tabs. Colors offers the v1 Light, Dark, Cream, and Midnight themes and per-theme Heat Palette colors. Typography has a Font Options form with dropdowns for the Beale or system interface font and Extra Small (80%), Small (90%), Standard (92%), Large (110%), or Extra Large (120%) text size, followed by a Sample preview. Existing Compact preferences load as Small at the same 90% scale. Changes apply live, and the desktop stores them in `desktop-appearance.json` under `BEALE_V2_HOME` or the default v2 host directory. The Providers view has Anthropic, OpenAI, OpenRouter, xAI, Z.ai, and Custom tabs; Anthropic opens by default when navigating to Providers. Built-in provider tabs show Authentication and Default Models; Custom manages named OpenAI-compatible APIs, their model IDs, and host-saved API keys. Authentication and model controls connect to the host. The header toggle collapses the sidenav while retaining the icon rail. The header has a contextual title and Windows minimize/maximize/close controls. On Windows, the borderless frame has a theme-colored 1px edge and supports dragging its edges and corners to resize. Windows 11 uses a system-drawn border that follows its rounded corners; older Windows versions use an inset Rune border and retain their native corner shape. On macOS, Rune retains native traffic lights; on Linux, the system titlebar remains. The window has an 840 × 600 minimum content size. Hive defaults to Clusters, with Clusters, App Servers, and Virtualization listed in that order in the sidenav. App Servers has All, Available, and Enabled tabs. Virtualization has All Virtualization, VMs, and Containers tabs. All Virtualization shows Add VM and Add Container. The VMs and Containers tabs show their respective add actions. App Servers lists the local app server first, then direct Tailscale connections in compact cards with OS vendor marks, host or desktop alias, contract version, condition, and a top-right pencil for editing the Desktop display name. The footer keeps connection controls and the local authenticator QR button. Remote cards have connection toggles. The local card has an authenticator QR button; other desktops pair with its current six-digit code and Tailscale link. The QR dialog shows whether pairing is armed or locked and how many clients are paired, with Re-arm, New Secret and Revoke Paired Clients controls. The Add App Server button offers Manually Add and Tailscale Import. Manual Add and Edit App Server use shared settings-form cards, labeled rows, and standard inputs. Edit retains host information and remote-connection removal. Import lists local tailnet devices, allows selection of an online device and Serve HTTPS port, and still requires the remote authenticator code before saving. The desktop saves remote endpoints and tokens in its private `desktop-fleet.json`. The VMs tab lists registered Hyper-V guests in cards with host, source, and generation. Add VM filters available guests by Management Tool. Operators create and start VMs themselves. Add VM and Edit VM accept optional Hyper-V guest credentials for PowerShell Direct. VM auto-scaling is not supported. Add Container saves an inventory record with an image reference, engine, app server, and auto-scaling preference. Add/Edit Container places Engine above Image. The Image dropdown offers Ubuntu, Debian, Alpine Linux, Fedora, and a final Other option that reveals Image Name. Presets use fully qualified latest tags, with Fedora using [Docker Hub](https://hub.docker.com/_/fedora) for Docker and [Fedora’s Quay image](https://fedoraproject.org/misc/) for Podman. Saved custom names, tags, and digests reopen under Other. The container card displays the saved preference. Container cards use the Devicon Docker or Podman SVG for their selected engine; the Containers tab uses the Docker SVG. Source attribution and the MIT license are bundled under `assets/fleet-logos`. Clusters group app servers, registered VMs, and container records. Their cards show a combined Members count, CPU, Memory (Available), and Disk (Available), with labels on the left and values on the right between separators. Local Only shows one member. Resource metrics sum each explicitly selected app server once, with total memory and disk followed by available capacity in parentheses; VM and container members do not add host capacity. Local Only uses the local server report. Missing reports show Unavailable rather than partial totals. Opening Clusters refreshes server resource reports after VM discovery. Editable clusters have a top-right pencil icon. Virtualization cards retain only the separator above their metrics. Cluster and container records are stored by the app server. Local Only is the built-in cluster and the default for every New Research compute selector. Compute dropdowns load saved clusters filtered by the selected workspace, always including Local Only. They keep independent draft selections by cluster ID and fall back to Local Only if a selected cluster is deleted or becomes unavailable. New Research uses these selections to route guest session and Swarm worker assignments. VM and container cards show Max Concurrent Agents and have a pencil icon in the top right, with no footer. Edit VM includes its enabled toggle and guest connection settings. Workspace selectors sit at the bottom of custom cluster cards; selections persist independently in Desktop inventory and do not change existing VM workspace settings or session routing. Local Only is always enabled for All Workspaces and shows a fixed label; prior saved restrictions for Local Only are ignored. VM and container add/edit forms save Max Concurrent Agents per resource, defaulting to 1. VM values live on the owning app server; container values live in Desktop inventory. Reopening an editor restores its saved value. This preference does not enforce concurrency limits yet. Registered, enabled, running VMs are available to session shell tools within their saved workspace scope; no separate Can Run setting is required. The Hive comb icon sits above Settings in the icon rail. It shows no dot when app servers are healthy, a red dot for a local app-server issue, or an orange dot for an enabled remote app-server issue. Clicking it opens Hive. Provider usage circles remain below the navigation icons and open their provider settings. Tracking has its own icon above the provider circles. Automations lists scheduled research jobs and their runs.

Hive app-server cards show the host's logical CPU count, total memory, and capacity of the volume containing app-server data. The details dialog also shows currently available memory and space on that volume. These figures come from each server's authenticated Hive descriptor, are refreshed when Hive loads, and are not stored with saved remote connections. Unknown measurements show as Unavailable.

When enabled, Surfaces offers Graph and List views. Scopes larger than 24 records start in List, with 50 rows per page. Flat rows show each surface's name, ID, type, locator, recorded scope and approval, unique definition/link evidence counts, and workspace-wide incoming/outgoing connection counts. Sort cycles through recorded order, name, type, and connection count. Search combines words across IDs, names, types, descriptions, and locators; `type:repository`, `scope:in`, `scope:out`, `scope:unknown`, and exact `id:S1` narrow a query. Review and evidence filters show matching records only. Counts are recorded metadata, not findings, verified coverage, or authorization inferred from wildcard or repository names.

The graph uses only surfaces. Each top-level surface has a centered, wrapping label with its type icon, name, and muted ID above its web of surface circles and recorded relationship lines. Out-of-scope surface icons, names, and dots are red when shown; IDs remain muted and in-scope dots remain muted. Its own circle is centered in the web. Selecting a heading opens Surface Canvas with the definition, evidence, and revision history. Hovering a circle or line shows its recorded details; selecting a child focuses that surface and its direct children, with Back and All surfaces controls. Focus can continue through deeper children. Every non-top-level surface has exactly one parent through a `contains` relationship; other relationships may connect surfaces across webs. Graph lays out every top-level web in a fixed-size region, fitting as many columns as the content width allows. The dot grid and vertical scrollbar fill the main content area; padding keeps webs clear of its fixed title and footer controls. Graph and List hide excluded surfaces by default; a separate Show excluded option in the Filter menu reveals them. The Add Surface button with a plus icon and text sits beside Graph and List in the header, while the matching count and Filter button stay in the footer. List remains the surface editor, with sorting, filters, search, add, edit, and delete. Creating a surface while focused on a web makes it a child of that surface.

Typography uses the shared UI and monospace font stacks. The desktop bundles the Inter faces used by the Beale font choice and loads system faces for the System choice. The bundled Inter files come from the pinned Rune revision under the [SIL Open Font License](assets/fonts/Inter-LICENSE.txt).

In Appearance, the Color Theme menu beside the Colors and Typography tabs selects the desktop theme. The Colors view shows the selected theme's preview, name, and description above its Heat Palette. A Theme Palette form below it exposes the theme's surfaces, text, borders, gradient, and status colors. Click a color preview to open an in-window selector for hue, saturation, and brightness; use the adjacent hex field for exact values. Edits apply live to the selected theme and persist locally. A revert icon appears beside each changed heat or theme color and restores only that color's default.

Settings content scrolls within its panel. A scrollbar appears flush with the panel's top, bottom, and right edges when the selected view exceeds the available height. Use its up and down triangles for short steps, click its track, or drag its thumb to move through the view. Notched mouse-wheel steps glide, while precise trackpad scrolling follows the input directly.

Navigation, settings, and header icons use the Lucide shapes from v1 at pixel-aligned sizes. Their license is in [src/LUCIDE-LICENSE](src/LUCIDE-LICENSE).

The desktop uses the v1 Beale app icon from `assets/app-icon.png`. Windows embeds an `.ico` variant with tighter transparent bounds in the executable and loads it for the window and taskbar; macOS uses the original PNG for the Dock and app switcher.

On Windows, the desktop saves its restored window position and size plus maximized state in `desktop-window.json` beside `desktop-appearance.json`. Closing and reopening restores the saved placement. A saved position on a disconnected display falls back to the default window placement.

Provider titles use the OpenAI Blossom carried over from v1 and the Grok logomark from [Grok's site](https://grok.com/images/favicon.svg). The marks identify the configured services; see the [OpenAI](https://openai.com/brand/) and [Grok](https://x.ai/legal/brand-guidelines) brand guidelines.

The Settings sidenav starts at 264px and resizes by dragging its right edge between 240px and 420px. The header title area follows that edge, with title tabs inset 5px to match their vertical spacing. Each per-view sidenav title sits in the header above the sidebar content, leaving more room for navigation rows. Back and forward arrows sit at the upper right of the sidenav and navigate settings sections and provider and appearance tabs; unavailable directions are muted. Both arrows hide when the sidenav is collapsed, while the sidebar toggle centers over the icon rail.

The icon rail, per-view sidenav, and full header share the main content background color. The navigation shell has 6px left, top, and bottom insets. The per-view sidenav starts at the main content's top edge with a muted 1px border, 12px rounded corners, and a 6px bottom gap. When it collapses, a 1px vertical divider separates the icon rail from the main content with 8px of space at its top and 12px at its bottom. The divider hides while a sidenav hover flyout is open. The main content's left corners become square. The inverse curve at the header junction appears in both states. The shell follows the sidenav width when resized or collapsed, and the collapsed rail narrows to 50px on Windows.

While the sidenav is collapsed, hover a top icon rail button to open that view's sidenav over the current page. Move into the flyout to use its navigation rows. It closes after the pointer leaves the icon and flyout, when you navigate, or when you press Escape.

Workspace and research views have two navigable header tabs: the workspace view on the left and New Research or the session on the right. New Research is available as soon as a workspace opens and creates a draft for that workspace. Opening research from a workspace preserves its selected section, including Findings, Guidance, or Identity. Drafts show New Research with its existing icon; loading, running, and saved sessions show the robot icon and Main Agent. Switching tabs preserves draft text and session execution state. Header tabs default to a 240px maximum and shrink together as more agent tabs fill the window; the workspace tab can expand up to 360px for a long label. Neighboring tabs share one straight vertical separator, with no line before the first tab. Hover highlights use the selected tab's rounded shape and hide the separators on its sides. Workspace names truncate in narrow headers to keep the session tab and window controls accessible.

The Home sidebar has a Workspaces/Tasks dropdown above its collection area. Workspaces shows the existing list, a bordered plus button beside the dropdown for creating a workspace, and a bordered search icon at the far right. Hovering anywhere on a saved session row shows its full title, time since its last saved message, and workspace name beside the sidebar. Hovering a workspace row shows its name, session count, and directory. During a New Research draft, an active italic New Session row appears beneath its selected workspace and returns to the same draft when clicked. Tasks shows planned work and status filters when Swarm is enabled. Its plus button opens New Task.

For a Swarm-enabled session, the Swarm topology groups resources in app-server cards. Each started VM or container instance is an outlined circle; active agents fill one capacity slice each. Circles stack within a card as needed, and the card grows vertically. Hovering a circle opens a popout with active agent roles and their latest commentary, refreshed while the Swarm view is visible. A resource without running agents remains outlined, including during startup. The session sidenav retains the subagent count without resource rows. Protocol 3.27 and peer compute protocol 4 require updating Desktop and participating app servers together.

The New Research composer prompts "Research with Beale" and has a ribbon with a top and side border, a folder icon, selected workspace name, and menu chevron. The workspace menu lists saved workspaces and changes only this research draft. It initially uses the last opened workspace when available, otherwise the first listed workspace; with no saved workspaces, the ribbon shows Select Workspace without an active menu. Its repeat icon opens draft presets for no repeat or every minute, hour, day, week, or month. A green dot appears on the Repeat button when a preset other than No Repeat is selected, and on the Goal Mode button when enabled for the draft. These selections are retained while navigating the draft; repeat scheduling is not connected to the app-server yet.

The desktop displays OpenAI catalog names with spaces in place of dashes in both Providers and New Research, including when a running app-server sends older dashed labels. Model IDs remain unchanged.

Home's Add workspace button opens the New Workspace draft at Import. None (the default) continues to manual setup. Local Directory registers an existing Beale workspace containing `workspace.json`, preserving its saved identity, files, and retained session history; it does not copy or regenerate the workspace. Invalid folders and already registered identities or paths are rejected. Research Kit offers HackerOne when globally enabled. Enter a public program identifier or URL; the host fetches all structured scope pages and reviews the draft with the default large model in the workspace import quick chat. Custom Instructions sends the supplied research context to the configured default large model; the host may use read and bash tools to gather details, streams progress in the shared Quick Chat panel, which can cancel the import, and fills a draft of name, guidance, surfaces, and rules for review in General. The model records general scope in Rules and may suggest surfaces when the supplied context supports them; the user chooses the directory separately. General, Surfaces, and Rules views use the same form styling and scroll behavior as Settings. General shows the name and directory as values under Basic Information. Edit buttons open text dialogs for both, and a folder button opens the native directory picker. Workspace guidance remains editable; paths under the user home display with ~/. There is no Research Subject field. Surfaces has separate In-Scope Surfaces and Out-of-Scope Surfaces lists; each entry records its type, creator, and scope. The plus button beside either list heading opens a centered dialog titled Add an In-Scope Surface or Add an Out-of-Scope Surface. The clicked list fixes the scope; the dialog has type, identifier, optional locator and description fields, validates entries in place, and closes with Cancel, the close button, Escape, or an outside click. The desktop marks entries added during creation as user-created and gives exclusions the reason "Set at workspace creation" without asking for one. Rules can record operating constraints. Next validates the required general fields; surfaces are optional when a Rule records the authorized scope. The New Workspace Cancel button opens a confirmation dialog; Keep Editing, Escape, the close button, or an outside click preserves the draft, while Discard Workspace clears it.

When connected, Create Workspace sends the draft over the authenticated protobuf route. The app-server validates and creates the workspace, then returns its canonical ID, name, and directory. The desktop keeps the draft open with an error if creation fails, and returns Home after success. Home loads the app-server's workspace registry on connection and refreshes it about every ten seconds. Clicking a workspace opens Guidance's Rules view by default. Surfaces appears when its feature is enabled for that workspace; Identity and Guidance remain available. Identity shows the workspace name, directory, and research kit. Guidance has Rules followed by AGENTS.md controls beside its title. The AGENTS.md label and instructions sit inside a form card; Rules appear in a flat list separated by horizontal lines. Identity and AGENTS.md edits save independently in the UI through the workspace foundation host contract; Rules use a separate host contract. Existing workspace directories remain fixed. Surfaces can be added, edited, or removed in their scope lists. The trash icon asks for confirmation before removing a Surface from pending edits; Save Changes applies that deletion to the workspace. Editing a Surface's type or locator keeps its stable ID and records an operator revision. An Add Rule button after the Guidance controls opens the Add a Rule dialog; rules can also be removed from the list. A stale save reports a revision conflict and offers Reload Workspace. Campaign shows an empty state until individual campaign features are enabled. Workspace content uses the v1 1300px wide container. New Research opens the text session view with a saved transcript after the first completed turn.

The app-server assigns workspace-local S1, S2, and subsequent IDs without reuse. Schema 9 surfaces contain an ID, required definition, relationships, and revision lineage. Definitions record type, name, locator, scope, review state, description, exclusion reason, and typed evidence references. `contains` relationships define a single parent for each child; cycles and multiple parents are rejected. Other relationships may cite evidence. Existing schema 3 through 8 manifests migrate on read; old parent IDs become `contains` relationships and old narrative fields become a description. AI imports carry temporary keys and relationship references through the reviewed draft, and the host resolves them to short IDs on creation. An explicit out-of-scope surface or rule still excludes the covered target or third party.

Settings sections, their view renderers, and form headings and rows are defined in typed metadata near the top of `src/main.rs`. A shared form renderer supplies headings, cards, and row separators; row functions retain typed provider and appearance actions. Heat and theme palette rows use their existing color-field catalogs.

Run from `beale-v2/`:

```text
cargo run -p beale-desktop-app
```

Rune can render a headless snapshot for layout review:

```text
cargo run -p beale-desktop-app -- --snap target/beale-desktop-snap.png --scale 1
```

The desktop checks the app-server's versioned protobuf health endpoint, retries every two seconds, and offers `--check-connection` and `--provider-status` commands. OpenAI, xAI, Anthropic, and Z.ai support same-device subscription sign-in and API keys; OpenRouter uses API keys. Configured subscriptions offer Reconnect alongside Forget, and an expired OpenAI refresh grant points to Reconnect in the model picker. Anthropic sign-in opens the official Claude terminal, while Z.ai sign-in opens ZCode Model Settings. The Custom tab manages named OpenAI-compatible chat APIs, optional keys, and model IDs, with model discovery through the app-server. Each configured provider can become the Default Provider. Built-in providers load their model catalogs and save lead/small defaults; custom providers save those defaults with their definition. Provider and model choices use anchored menus. The app-server owns credentials and returns only status and model metadata to the desktop.

New Research sends composer text through the selected provider. Completed turns, intermediate model commentary, reasoning summaries when supplied, and tool activity appear in the scrollable transcript and persist in app-server storage. Commentary keeps the regular text color; reasoning summaries and tool rows use the muted text color. Separate reasoning parts remain distinct while streaming and after reload. Model commentary and supplied summaries remain visible after a turn completes; the Working disclosure controls tool activity. Sessions can be reopened beneath their workspace in the Home sidebar.

In a session, the list icon immediately left of Canvas opens an inset Session sidenav card at the top right. It opens automatically after a successful memory, lead, finding, runbook, or surface creation, or a graph subagent delegation; opening Canvas closes it. Both panels slide in and out. The card grows with its content. Below the small regular-weight heading and duration, an icon row shows compact session tokens on the left and muted input/output counts on the right; another shows the cache hit rate to one decimal place on the left and cached tokens on the right. Row accessibility labels retain exact counts, the cache-rate denominator, and telemetry coverage. Token totals include the selected top-level agent and its subagent calls in peer graphs; other sessions retain their session-wide totals. Calls without cache telemetry are excluded from the cache-rate denominator; an unavailable rate is shown as a dash. The duration counter sums completed turn durations from app-server storage and the current running turn, excluding time between turns. The app-server totals include turns outside the recent transcript window.

Graph sessions show a per-role Subagents row with total and active counts. Its popover groups active, completed, and failed children, shows three of each until expanded, and opens a child transcript in Canvas. The child view reuses the session message, reasoning, and tool components; saved activity loads in pages and tool output remains inspectable. Parent transcripts no longer mix in child commentary.

The Session heading has a Tracking icon that opens a scrollable modal. Overview separates committed turns, summed active-work time, tool outcomes, model calls, timing, and recorded turn cadence. Swarm appears for sessions with runs and shows current agent states, the highest sampled running count in one run against the session agent ceiling, and recent lineage samples. Compare places the same measures beside another session from the workspace, including model calls per turn, tool errors as a share of tool calls, and token reporting coverage. The modal loads authenticated session metrics in bounded pages, refreshes after a completed turn while open, and labels incomplete legacy history or a preview that reached 8,192 samples. State samples are discrete observations, not continuous occupancy. No composite score is shown.

The Tokens tab retains the token summary cards, input/output bars, mix ring, and ranked model breakdown. The All agents / Main / Subagents tabs filter token cards, activity chart, mix, reporting coverage, and models together. Token values cover the selected top-level agent and its subagents in peer graphs, across saved and live calls; other sessions retain session-wide values. Empty agent groups and unavailable older breakdowns have distinct states. The cumulative chart uses up to seven actual active-work samples including endpoints. Model sources retain provider and authentication identity; missing telemetry remains unavailable. The modal keeps close controls visible in smaller windows and closes with Done, the close icon, or Escape. Hovering either usage row opens an interactive chart menu to its left. The token menu plots cumulative total, input, and output tokens; the cache menu plots cache hit rate and cached input tokens. Both show five-minute active-work snapshots, include the latest partial interval, and let the user step through values.

The Features view opens on All Features; Available shows disabled optional features, and Enabled shows active optional features. Goal Mode, Hive, and Tracking are standard harness components and do not appear there. Hive and Tracking remain in the icon rail. Each Feature card has a squircle mark beside its name, dividers around its stat rows, and an info button that fetches additional details. Feature enablement and plugin installation use toggle controls. Enabled Feature cards have a workspace dropdown beside the toggle with the same All Workspaces, individual selection, and No Workspaces choices as Plugins. The Goal Mode target icon appears beside Repeat in New Research when connected to the app-server. Its menu has a checkbox toggle for the current draft and optional positive-integer limits for max turns and max duration in minutes; blank limits mean unlimited. When selected for a session, the app-server keeps the initial prompt as the objective and streams each saved continuation turn back to the transcript. The composer shows Stop during a running turn; stopping pauses Goal Mode and saves completed activity. A completed, waiting, or paused goal displays its status below the transcript; a user message can resume a waiting or paused goal unless a configured limit was reached. Older turns remain saved when the recent transcript window rolls forward. Ordinary sessions and Quick Chats do not expose the Goal Mode tool.

Global Token Tracking is no longer shown in the left rail or the multi-workspace interface. Session Insights and the session sidenav retain token usage and model breakdowns for the selected session. Provider subscription usage indicators remain in the rail.

Surfaces is a native feature enabled by default unless explicitly disabled. For an enabled workspace, Security Mode shows the surface graph and supplies seven model tools: query, get, add, edit, threat-model get, threat-model edit, and threat-model removal. A child surface is created with `parent_id` or an explicit `contains` relationship. Disabled sessions and Quick Chats use Rules for general scope context without injecting surface records or tools. The diagram uses the shared appearance palette across Light, Dark, Cream, and Midnight. Deleted surfaces retain their lineage in the workspace manifest and their threat model in workspace metadata.

Findings is a separate optional feature card, enabled by default. When enabled for a workspace, its twelve model tools maintain findings with a summary, multiple surface IDs, optional root cause and attack path objects, optional remediation text, and Candidate, Validated, Screened, Reported, or Rejected objects under `FindingState`. The attack path includes steps, assumptions, evidence, limitations, preconditions, likelihood and impact descriptions, and nested reachability details. Each state supports typed evidence references. Validation also records its method, description, result, limitations, and typed counter-evidence. The Reported object holds the triage-facing PoC and cannot be drafted before screening completes. Candidate creation collects initial integer impact and reachability scores from 0 to 100, including through the Add Finding form. Screening completion still requires a root-cause summary, complete attack-path reachability details, and reassessed scores. The Findings view replaces Refresh with a Ledger/Plot toggle and refreshes automatically about every ten seconds while open. Ledger groups records into Candidate, Validated, Screened, and Reported lanes, adapting to four, two, or one column. Plot shows impact vertically and reachability horizontally with four quadrants divided at 50; the upper right has the highest impact and reachability. Markers use lifecycle colors, preserve exact coordinates, and group identical ratings behind a count marker. Click the Candidate, Validated, Screened, or Reported legend switches to show or hide that stage; all start visible. Filters update plotted totals, groups, and the unrated list, survive automatic refresh and Ledger/Plot switches, and reset when the workspace board resets. Ledger and rejected records are unaffected. Hover shows exact values; a single marker opens details and grouped markers reveal the matching records. Draft ratings retain the finding's current stage. Unrated records are listed separately rather than assigned zeros, and rejected findings remain in their disclosure below either view. Existing stored completions are preserved; legacy scores remain absent. Details expose both ratings and reachability context.

The Findings header places Add Finding after Ledger and Plot. The form creates a Candidate with a title, summary, and hypothesis through the app-server, then refreshes the active view. The button requires an app-server with the Findings create endpoint.

## Visual system and review

Home is a Research desk: New research and Create workspace actions, Continue research with the five most recently active sessions (title, workspace, and relative activity time), and workspace cards with directory, session count, and last activity in one or two columns. Home uses only the workspace and session lists the sidebar already loads. Its main content shows the shared scrollbar when the page overflows. Per-view sidenav lists also show that scrollbar on overflow; Home keeps its Workspaces/Tasks selector above the scrolling list, and Automations keeps its primary action above the run list. The Beale title sits in the header above the sidebar content.

Dark uses neutral black and charcoal surfaces, silver accents, and neutral text. Semantic status colors remain distinct from the interface palette. Dark and Midnight toggles dim their off state, so the lit accent track marks an enabled control.

Single-line text that overflows its box fades out over its trailing 2.5em (`FadeText::fade_truncate` in `src/design.rs`); the desktop never ends text with an ellipsis. Card descriptions limited to a few lines clip with a bottom fade only when the measured text needs more lines (`design::faded_lines`). Truncated session titles, workspace names, and card text show the full text on hover.

Home, Automations, and pages without local tabs begin with their controls or content instead of repeating the header and sidenav hierarchy in a breadcrumb and introductory description. Features, Plugins, Safety, Appearance, Providers, Archive, App Servers and Virtualization place a workspace-style title beside their top-left view tabs. Their tabs can compact or wrap when space is constrained. Other page headers combine parent context and title in one breadcrumb row: muted 13px parent labels, a subtle chevron, and the current view as the prominent final crumb. Titles fade when space is constrained. New Research centers “Research the security of” and the workspace picker together in one heading row, with a dropdown chevron. Workspace pages title themselves with only the active view name and switch between Surfaces, Findings, Guidance, and Identity with labeled segmented tabs beside the title, falling back to icon-only tabs with hover names when fewer than 280px would remain for the title. Guidance has Rules and AGENTS.md tabs beside the title, plus Add Rule when Rules is selected. The header workspace tab stretches up to 360px so the workspace name remains visible.

Findings cards lead with the combined Low, Medium, High, or Critical rating, followed by the individual impact and reachability scores, record ID, title, summary, surface count, evidence count, and update date. Legacy unscored records stay neutral. Records past Candidate without supporting evidence show the evidence count in the warning color. Surfaces relationship labels sit centered on their own edge, avoiding other edges where a clear spot exists; out-of-scope edges use an even dash measured along the curve and end in a solid run that meets the arrowhead.

View tabs use shared inset segmented controls with 32px targets, raised selected surfaces, subtle borders, and consistent hover states. Contextual 15px icons share the label color, a 6px gap, and disabled opacity; provider tabs use their existing monochrome marks. Labels retain the same size and weight when selection changes. Providers reflow to balanced three- or two-column groups using measured label widths and the selected text size; other groups wrap as needed. Configured provider tabs show a green dot; Custom shows one when a custom provider has a saved API key. The selected provider's description card has a Default switch at its top right; custom providers have one on each provider card. The Theme control shares the Appearance tab row when it fits with a 16px minimum gap, otherwise it sits below. Workspace setup keeps unavailable steps visibly disabled.

`src/token_charts.rs` supplies shared token metrics, bar charts, mix rings, and model rankings for session Insights. `src/design.rs` supplies shared accent, control, card, eyebrow, subtitle, and empty-state treatments. `src/appearance.rs` owns the four semantic palettes and resolves older neutral/status literals through those palettes. Standard controls are 32px high, sidenav navigation rows share a 34px height, cards use 12px corners, and page sections use a 24px gap. Per-view sidenav titles sit in the header above the sidebar content and share a 16px semibold muted style. Page headings are 24px; form labels and supporting text preserve the user's selected font and text-size preference. Existing palette overrides remain compatible, and editable swatches render their literal values.

The sidenav collapses when the window narrows below 1000px and returns when it widens again, unless the operator toggles it in between; it can still be opened in a narrow window. Workspace form rows place their control below the label when the two cannot share a line. Canvas occupies the available content area when less than 680px remains after navigation; closing Canvas returns to the original view. At that width, session telemetry sits above the transcript. Tall dialogs scroll their body while keeping titles and actions in the window. Provider actions wrap instead of overflowing their card.

Render the synthetic visual audit from `beale-v2/`:

```text
cargo build -p beale-desktop-app --offline --target-dir target/ui-preview
python apps/beale-desktop-app/scripts/visual-audit.py
python apps/beale-desktop-app/scripts/visual-audit.py --out target/ui-session-insights --views session-insights session-insights-swarm session-insights-compare session-insights-empty session-insights-missing session-insights-running
python apps/beale-desktop-app/scripts/visual-audit.py --out target/ui-token-tracking --views tracking tracking-selected tracking-subagents tracking-empty tracking-legacy tracking-unmeasured tracking-loading tracking-offline tracking-error
python apps/beale-desktop-app/scripts/visual-audit.py --out target/ui-token-tracking-narrow --size 840x1800 --views tracking tracking-compact tracking-empty
python apps/beale-desktop-app/scripts/visual-audit.py --out target/ui-audit-narrow --size 840x600 --views home research session canvas findings providers custom surface-add finding-detail graph-editor fleet-connect safety-rule features tracking dialog
python apps/beale-desktop-app/scripts/visual-audit.py --out target/ui-graph-subagents --views subagent-popup subagent-canvas
```

The script renders all four themes using `BEALE_UI_PREVIEW` plus Rune's `--snap`, captured after one virtual second (`--at`, default `1`) so width-driven layout such as the sidenav collapse has settled. Preview initialization bypasses saved desktop state and app-server polling, uses synthetic research and host fixtures, and isolates its data directory under the output folder. Without `--snap`, the preview variable has no effect. PNGs and optional Pillow contact sheets remain in ignored `target/` directories. Build before running the audit; Windows locks the preview executable while each snapshot is rendered.

The [visual review](VISUAL_REVIEW.md) records coverage, design criteria, and the screenshot-driven corrections. The desktop test suite covers theme contrast, navigation, dialogs, responsive layouts, and existing interactions.

Workspace **Identity** has **Remove Workspace** at the left of the Save Changes row. Removal requires typing the saved workspace name exactly and unregisters the workspace without deleting its directory, research history, or settings. Re-add it through **New Workspace > Local Directory**.

With Swarm enabled, the **Workspaces/Tasks** selector changes only the Home sidenav.
Task listings show descriptions clamped to two lines, workspace icon/name on the
left and creation time on the right. Pinned, line-separated Queued, Working,
Waiting and Done count rows filter the task list across registered workspaces.
Selecting a task opens its details; changing collection or status leaves the
main content unchanged. The read-only details include criteria, dependencies, priority,
compute purpose, attempt history and admitted plans, agent reports, and recorded
completion/invalidation decisions with provenance and evidence references.
Task and attempt pages have Previous/Next controls and refresh while visible.
Temporary errors retain loaded records with a notice; changing filters or scope
ignores stale responses. Pending invalidation stays Blocked until execution is
reconciled. Protocol 3.12 requires matching Desktop and app servers.
All reads use the authenticated app-server API; Desktop does not open task storage.

Workspace **Identity** supports an optional logo. Upload a PNG, JPEG, or WebP image (up to 8 MB and 4096 × 4096 pixels), then choose **Save Changes**. Replace or remove it from the same row. The app preserves aspect ratio and transparency in a 64 × 64 thumbnail. Saved logos appear beside workspace names in Home, the sidebar, headers, and the New Research and Quick Chat workspace controls; workspaces without a logo retain the folder icon. Logos are saved by the app-server and remain available after restart.


### Hive and session controls

Hive supports app-server pairing, host discovery, virtual-machine settings, and app-server-owned cluster/container inventory. Edits use revision checks; a stale edit asks the user to reload. App-server imports the previous Desktop inventory once. New Research sends Discovery and Validation compute selections, which persist with sessions and recurring jobs. Execution routing remains unchanged. Protocol 3.6 requires rebuilding Desktop and participating hosts together.

Ordinary sessions run one turn at a time. Stop cancels authentication before submission; a Stop sent during submission is retried alongside stream consumption, with up to three attempts and a three-second deadline per attempt. An already-finished turn still delivers its completed result. If cancellation attempts fail, Desktop keeps the stream connected, reports the error, and enables another Stop attempt.

The **New Task** plus button beside Tasks uses the same control as New Workspace.
Its modal selects a Swarm-enabled workspace and records a short description,
instructions, invalidation condition, completion criteria, priority, compute
purpose and cluster. Cluster choices are filtered by workspace, with
Local Only always available. Dropdowns use the shared anchored popup menus with
selected-item checkmarks and keyboard navigation. **Create Task** saves a plan. **Create & Queue** requires no active run
or parent agent. The harness waits for capacity and starts a new run using the
app server's default research model and the selected compute cluster. The task stays queued
through unavailable compute or recoverable startup errors, with a reason shown
in task details. Closing the modal retains the draft in memory. An interrupted
submission retains its exact request for Retry until the server confirms success
or confirms that nothing was committed. No dependency editor is exposed here.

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
assessors retry in the same run up to three times; after that the task is
Failed and eligible for requeue. Assessment is not a verifier verdict.

Swarm migration 14 records assessor identities per worker segment. Existing
assessment tasks and migration 10 links remain readable, but no new assessment
tasks are scheduled. Task document schema 1 and guest wire versions are unchanged.


Task details include a separately paginated Published artifacts section across
all task attempts. Each entry identifies its producing agent, attempt and run.
Download chooses a fresh file destination or creates the named directory inside
a selected folder, preserving nested and empty directories. Transfers use bounded
1 MiB chunks, verify manifest digests before installation, and never merge with
existing content. Desktop persists a versioned local download journal before transfer,
including immutable artifact selection and destination, without credentials.
After restarting, open task details and choose Resume download to continue saved
file or directory chunks. Progress is reconstructed from the cache; unavailable
destination volumes retain their recovery records. Completion is persisted before
cache cleanup, including recovery after installation but before acknowledgement.
A per-transfer process lock prevents concurrent resumption. Completed downloads
remove recovery records and caches; interrupted transfers retain them. The journal
lives under `desktop-artifact-downloads` in the Desktop data directory. Published
server content is unchanged. Protocol 3.18 requires updated Desktop and app servers;
this local recovery journal does not change the protocol.


All compiled features default to enabled when no saved preference exists; explicit
disables and workspace scopes remain authoritative. Feature cards report the
expanded tool catalogs. Web search and page fetch have separate tools, and finding
metadata, candidate, validation, screening, report and revision-history operations
have distinct schemas. Protocol 3.19 requires rebuilding Desktop and app servers
together.

## Workspace modes

New Workspace offers Security, Mathematics, History, Puzzles, Investigations, and
Ciphers Mode on Import and General. Identity displays the saved mode, shared by
every session. Existing workspaces default to Security; Local Directory registration
retains the saved mode.

Security Research Kits are unavailable in other modes and never change the selected
domain. Changing mode invalidates a prepared custom import so it must be regenerated.
Protocol 3.21 requires updating Desktop and app servers together.

Findings keeps Security's ledger and impact/reachability plot. Other modes show a
ledger and domain details: proof dependencies, sources and chronology, constraint
checks, timelines and hypotheses, or candidate decodings. Operators can create
research questions and browse typed details, evidence, limitations, assessment
freshness and revision history. Agents update and assess records through the
workspace-specific tools; an assessment is not automatic formal verification.

Surfaces is labeled Research Map outside Security. Its entity editor accepts domain
types and exploration questions with assumptions, alternatives and validation plans.
Security threat-model tools are unavailable in those workspaces. Existing Security
records, workspace scope and feature toggles are preserved.

### Surface activity

The workspace surface graph (including Research Map) refreshes harness activity
while visible. A surface touched by an active agent has a blue circle; a badge
above its top-right edge counts distinct active delegated workers. Main-session
activity also turns the circle blue and does not add to the subagent badge.
Successful individual reads, creates and updates establish activity automatically;
repeated calls do not inflate the count. Broad queries do not activate their results.

Completed, stopped and expired runs clear their footprints. Failed refreshes clear
activity, and cached markers expire after ten seconds without a fresh snapshot.
Agent-created or edited graph records refresh alongside activity when no operator
draft or graph editor is open. Unsaved edits are preserved. Protocol 3.22 requires
updated Desktop and app-server builds; activity is not stored in workspace files.

Findings displays reference applicability independently of lifecycle status and shows recorded target snapshots. Surface edits preserve snapshots supplied by research tools. These contracts require protocol 3.24; rebuild Desktop and app servers together.
