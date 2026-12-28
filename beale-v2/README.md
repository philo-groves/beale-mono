# v2

Desktop and app-server diagnostics are written to `logs/desktop.log` and `logs/app-server.log` beneath `BEALE_V2_HOME` or `~/.beale/v2`. Each file rotates at 5 MiB and retains three numbered backups. Startup prints the active log path; diagnostic messages also remain on stderr. Logs stay on the host and may contain local error paths, so review them before sharing.

Agent Feedback is an optional feature with one on-demand tool for agents to report observed Beale harness or runtime issues. Reports are appended as JSON Lines to the private app-server data directory at `agent-feedback.jsonl`, beneath `BEALE_V2_HOME` or `~/.beale/v2`. Each line includes the workspace, session, and agent IDs, issue kind, observation, optional workaround, and timestamp.

A complete re-implementation of Beale using lessons learned from the first. This directory will be moved to the root and replace its content when it is ready.

The Rust workspace now includes `beale-agent-loop`, `beale-contracts`, `beale-core`, `beale-extender`, `beale-feature-api`, `beale-providers`, `beale-safety`, `beale-sessions`, `beale-storage`, `beale-tools`, and `beale-workspaces` under `apps/beale-app-server/beale-harness/`, plus the first Rune desktop client in `apps/beale-desktop-app/`. `beale-core` assembles the host; the session, workspace, and extension crates own their respective operations, using the shared host database for global records. Other app and extension directories remain reserved until their crate manifests exist. The workspace uses Rust edition 2024 and requires Rust 1.99.1, pinned in `rust-toolchain.toml`.

The [guest runner](apps/beale-guest-runner/README.md) in `apps/beale-guest-runner/` executes the shared loop and local base tools with a recovery journal. It proxies provider and canonical operations to the app server. Swarm executes Local Only lineage assignments on the app-server host. Explicit VM/container selections use guest runners; Swarm owns their launch and session lifecycle integration, while Hive supplies infrastructure. Host execution needs no guest package or proxy URL.

OAI 948 adds a structured Find Audit Targets phase using the existing Swarm runtime. Session-owned SQLite coverage records preserve claims, triage evidence, and retries across interruptions. New Research exposes the single phase and a coverage inspector. Unanswered questions delegate to Guardian after five minutes without treating silence as consent. See the [app-server contract](apps/beale-app-server/README.md#oai-948-find-audit-targets-protocol-357).

## Hive

Hive includes app-server pairing, host discovery and Virtualization settings. Clusters group app servers, registered VMs, and container records for inventory. Opening Clusters or Virtualization refreshes container records from connected app servers; unavailable remote inventories are reported in the view. New Research shows the built-in Local Only cluster for discovery and validation compute. Protocol 3.0 removes the previous distributed execution contracts. Rebuild Desktop and participating hosts together. This change preserves existing local databases.

## Run the local desktop and app-server

Open two terminals in `beale-v2/`. Start the app-server in the first terminal:

```text
cargo run -p beale-core -- serve
```

Start the desktop in the second terminal. On macOS, use the bundle launcher so the Dock shows Beale's name and icon:

```text
python3 apps/beale-desktop-app/scripts/run-macos.py
```

On Windows and Linux, use `cargo run -p beale-desktop-app`.

On Windows, the running app-server shows the Beale icon in the notification area. Hover to see its running address, or right-click and choose **Exit** to stop the server and release its port. Ctrl+C in the server terminal also stops it.

The Settings sidenav shows the negotiated protocol version when the desktop validates the app-server's protobuf health response. To check the connection without opening the window, run `cargo run -p beale-desktop-app -- --check-connection`; it exits unsuccessfully if the host is offline or has an incompatible contract. Start order does not matter: the desktop retries every two seconds.

The top-right Canvas button opens an empty right pane that remains open when the desktop changes views, including the workspace surface network. Its icon is outlined when closed and filled when open. The pane takes up to half the window width while preserving room for the main content. Dragged network content stays within the main area beneath the side panes. On Windows, the button sits immediately left of Minimize.

In Settings → Providers, OpenAI uses the host Codex sign-in for subscription access or an API key; xAI, Anthropic, and Z.ai offer same-device subscription sign-in or an API key; OpenRouter uses API keys. OpenAI sign-in opens the official Codex CLI, Anthropic sign-in opens the official Claude CLI, and Z.ai sign-in opens ZCode Model Settings. Beale checks their official sign-in state without copying their subscription credentials. **Configure** sends a masked key to the local app-server; the desktop receives only whether the key is configured. **Forget** removes Beale-saved keys and supported provider credentials; Codex sign-in is managed by Codex. The **Custom** tab registers multiple OpenAI-compatible chat completions APIs by name, base URL, and model IDs, which can be discovered from `/models` or entered manually; each has an optional host-saved API key, lead/small defaults, and an opt-in OpenAI-compatible reasoning-effort control. Forget a saved key before changing that provider's API URL. Use `cargo run -p beale-desktop-app -- --provider-status` for built-in credential status without opening the window.

OpenAI subscription and Daybreak sessions use backend context compaction with Codex's model defaults. GPT-6.1 Sol/Terra and GPT-6.2 Sol compact at 450,000 tokens within a 500,000-token window; other and unknown models compact at 244,800 within 272,000. Token estimates include tools and guidance and use measured usage when available. Compaction preserves durable tool receipts and research evidence and checkpoints the backend summary before continuing. See the [app-server behavior and recovery limits](apps/beale-app-server/README.md) for details.

The Providers view loads available text models for configured built-in providers. OpenAI, xAI, Anthropic, and Z.ai maintain separate subscription and API-key catalogs and lead/small choices. Anthropic and Z.ai subscription catalogs currently contain selected models supported by their official CLIs; OpenRouter loads an API-key catalog. OpenRouter includes its automatic router and models that advertise tool and text support. Custom providers use the model IDs entered in their configuration, qualified by provider identity in sessions. The **Default Provider** control selects any configured built-in or custom provider; the first configured provider becomes lead automatically. Removing its last credential selects another configured provider. Catalog, default, and custom-provider operations require the same local control proof as credential operations.

For an Anthropic API key that is not scoped to one workspace, set `ANTHROPIC_WORKSPACE_ID` in the app-server environment before launch.

Subscription usage circles appear at the bottom of the icon rail when a provider reports a limit window. Hover for remaining percentages and reset countdowns. xAI uses the Beale subscription sign-in. OpenAI usage and subscription inference use the same Codex sign-in on the host; the tooltip names Codex as the source. The desktop refreshes usage every 20 minutes and after subscription status changes.

Open **Tracking** from the icon rail to view its dashboard. It plots subscription usage remaining over the past seven days from checks made while Beale runs, and daily stacked model usage for Beale research sessions. Switch the model chart between total call duration and provider-reported input plus output tokens. Main and subagent calls are recorded separately by role; calls without provider token counts contribute to duration but are excluded from token totals. Tracking starts collecting new history after the update and does not backfill earlier sessions or periods when Beale was closed.

Open **New Research**, select a workspace and an available model, enter a message, then press the send arrow. The app-server runs the selected provider's tool calls and saves turn activity locally. Sessions start with `read`, `write`, `edit`, the native command tool, `shell` when an interpreter is available, and `load_plugin_or_feature`. The optional Webfetch feature adds `web_search` and `web_fetch`. Public HackerOne program pages include policy and structured scope; other JavaScript-backed pages can render in a fresh browser profile when Chrome, Chromium, or Edge is available on the app server. Enable it in Extensions > Features and choose its workspace scope. The agent reads optional workspace guidance from `AGENTS.md` and recorded rules from `RULES.md`, alongside it. Beale maintains `RULES.md` from the workspace rules, including backfilling existing workspaces before a turn. The system prompt lists scoped plugins and features with descriptions of when to use them. The agent loads an entry with `load_plugin_or_feature`, which supplies guidance and enables its tool schemas for the rest of that turn. Plugin skills and reference files remain readable on demand. Active Goal Mode instructions appear once in the system prompt. The first response turns the draft into a session in the same view; its transcript appears above the composer. The draft workspace and repeat ribbon slides away when a session starts and stays absent for reopened sessions. Saved sessions appear beneath their workspace in the Home sidebar and can be reopened after a restart. The composer’s up and down buttons revisit sent messages from the current session and restore any unsent draft when moving past the newest message. Tool rows initially show a short description; expand one to fetch its arguments and a bounded output page. The command tool runs with the current user's host privileges, so use an externally managed VM or container when target code needs isolation. The Repeat control saves a job record after the first completed turn. Automations lists active, future, and past runs, and can skip the next occurrence or cancel the series. The app-server executes later occurrences in separate sessions while it is running. After downtime, one due occurrence runs and older missed occurrences are skipped.

Goal Mode is available from the New Research ribbon for each prompt. Selecting it lets the app-server continue the objective across turns, subject to optional turn and duration limits. Only active Goal Mode turns receive its `goal_status` agent tool and guidance.

Settings opens on Safety, with Auto-Review and Guardian tabs. The configured small model reviews `read`, `write`, `edit`, the host command tool (`powershell` on Windows, `bash` elsewhere), enabled feature tools (including `webfetch`), and plugin calls against three built-in rules: broad destructive changes, unrelated credential access, and recorded scope. After a denial, the session lead model can review the call once against two built-in Guardian rules. The plus button beside either rule-set title adds a rule to that stage. Each rule's name and description can be edited in a dialog, and each rule can be turned off; changes live in the host database and apply to subsequent tool calls. The catalog allows 16 rules in total. Review failures deny the call. When both review stages are disabled, calls run without model review. Surfaces record in-scope or out-of-scope inclusion directly, with no Candidate/Approved workflow. Existing candidates need no promotion. Auto-Review and Guardian still evaluate operations against recorded scope and workspace rules. Legacy review metadata remains readable for compatibility and history but grants or withholds no authorization. Reviews do not restrict host privileges or provide OS isolation.

The **Extensions** icon opens a sidebar with Features, Plugins, and Research Kits. Features opens by default. Plugins has All Plugins, Available, and Installed tabs. Beale V2 currently ships no bundled plugins; the catalog is empty until packages are added to the app-server plugin data directory. Plugin cards show package contents and installed MCP inventories. The app-server validates packages and owns their installed state across restarts. Installation does not yet load skills or MCP components into sessions. The plus button opens an external-source form, but source registration is not connected yet, so the form cannot submit.

Click **Quick Chat** beneath New Research to open a compact chat at the bottom right. Before sending, choose a registered workspace in the title ribbon or leave **No Workspace** selected for general chat. A selected workspace supplies its saved guidance, rules, and scope as context; Quick Chat has no file tools. Enter a message in the single-line composer and press Enter or the send arrow. The up and down buttons revisit messages sent in that chat and restore the unsent draft. The ribbon becomes the chat title when the first message is sent, and a bounded, scrollable transcript appears beneath it. The host uses the Default Provider, its configured source priority, and its lead model. Closing the panel ends the current chat; opening Quick Chat again starts a new one. Saved Quick Chats appear under Settings → Archive → Quick Chats, where Restore reopens the conversation in the dock. Archived workspace sessions appear in the Sessions tab and can be restored to the Home sidebar.

Both processes use `127.0.0.1:43831` by default. If that port is occupied, set `BEALE_V2_APP_SERVER_ADDR` to the same loopback IP and port in both terminals before starting them. For example, in each PowerShell terminal:

```powershell
$env:BEALE_V2_APP_SERVER_ADDR = "127.0.0.1:43832"
```

The server rejects non-loopback addresses. Local credential and session operations require a random control token stored in the app-server's private host directory (`~/.beale/v2` by default, or `BEALE_V2_HOME` in both processes). Host-wide workspace registration, sessions, and provider choices are stored in `state.sqlite` there. Standard harness components and optional features keep their own tables in the same database, created when compiled into the host. A `state.sqlite` from an earlier v2 development build is refused rather than upgraded; move it aside or delete it before starting a new build. Earlier v2 workspace, session, and provider setting files are not read; recreate any needed workspace and session and reselect provider choices after switching to the database. Before sending credentials, the desktop challenges the process on the loopback port to prove it knows that token. OAuth tokens and API keys remain in protected host files; on Windows, API keys are encrypted for the current user with DPAPI. Desktop appearance, window placement, and Hive connection entries remain client-local files.

Workspace maps support up to 8,192 active surfaces. Protocol 3.56 moves canonical surfaces and history to app-server SQLite, migrates legacy manifests with retained backups, and requires Desktop and app-server updates together. Normal reads are paginated and edits use individual record revisions. Copying `workspace.json` alone no longer transfers the map; use the explicit surface export/import controls.

## Connect a remote app server over Tailscale

Install and sign in to Tailscale on the desktop and remote host. Opening the QR from the remote app-server tray or its Desktop Local card configures Tailscale Serve HTTPS for the loopback listener when the selected port is free. The app-server tray QR window reports whether the HTTPS link is ready. If setup fails, enable HTTPS for the tailnet and run `tailscale serve --bg --https=43832 http://127.0.0.1:43831` on that host (adjust ports to match its configuration), then reopen the QR. Set `BEALE_V2_FLEET_HTTPS_PORT` on the process opening the QR if Serve uses a different HTTPS port. On the remote host, open the app-server tray QR or the QR button on the Desktop Local card and scan it with an authenticator app. The QR provisions a persistent Beale entry that produces six-digit codes every 30 seconds; keep it private. On another desktop in the same tailnet, click the plus icon and choose **Manually Add** to enter the remote MagicDNS HTTPS origin (for example `https://node.example.ts.net:43832`) and the current authenticator code. Choose **Tailscale Import** to list devices from the local Tailscale client, select an online device, set its Serve HTTPS port, and enter the same six-digit code. A listed device is not treated as a verified app server until pairing and descriptor checks succeed. The remote name defaults to its PC host name; a desktop-only display name can override it after connecting. The desktop checks the online same-tailnet peer and validates HTTPS and the protocol descriptor. It saves its connection in private `desktop-fleet.json` and registers a separate host pairing on each app server. Hive members become available from each host's Desktop; joining a third host introduces the existing members directly to each other. Existing Desktop connections are reconciled when Hive loads. All participating Desktops and app servers must use protocol 3.5 or newer. Failed codes trigger exponential backoff on the remote host, and 10 consecutive failures lock pairing until someone at the remote host re-arms it or creates a new secret. Each paired desktop receives its own revocable token. The remote host's QR dialog shows the pairing state and number of paired clients, with Re-arm, New Secret and Revoke Paired Clients. Disabled entries remain saved and are not polled. App Servers has All, Available, and Enabled tabs. Virtualization has All Virtualization, VMs, and Containers tabs. VM cards show the host, source, generation, and Max Concurrent Agents. VM and container edit icons sit at the top right of their cards; Edit VM includes the enabled toggle. Workspace selectors sit at the bottom of custom cluster cards and save independently in Desktop inventory. Local Only is always enabled for All Workspaces; its fixed label cannot be changed, and prior saved restrictions are ignored. New Research lists clusters in its compute selectors according to workspace scope. Cluster forms have no purpose selector; older saved Used For values are ignored. Local Only is always available. The selectors keep independent draft choices and fall back to Local Only when a selection becomes unavailable. These selections route sessions and Swarm worker assignments; existing VM workspace settings remain independent. The owning app server stores VM registration, enabled state, workspace scope, and usage settings. Registered, enabled, running VMs in the workspace scope are available to sessions; there is no separate run allowance. Its Hyper-V guests execute PowerShell commands and Tart guests execute Bash commands through the optional `machine` argument. VM capacity is operator-managed: create and start the VMs you need in Hyper-V or Tart. Beale does not clone, boot, stop, or delete VMs, and guest commands are not automatically retried.

If an earlier app-server used a different local port, opening either pairing QR can update a stale Tailscale Serve mapping after confirming its old loopback listener is unreachable. A live proxy or a port with other routes remains untouched.

For Hyper-V, optionally save a Windows guest username and password through Add VM or Edit VM to use PowerShell Direct. Leave both fields blank to preserve saved credentials. When no credentials are saved, configure the guest's Windows OpenSSH server and install the app-server user's public key for a guest account. On the app-server host, add a matching alias to that user's OpenSSH config, for example:

```sshconfig
Host beale-hyper-v-00000000-0000-4000-8000-000000000001
    HostName 192.0.2.10
    User ExampleUser
    IdentityFile ~/.ssh/beale_example_vm
    IdentitiesOnly yes
```

Use the guest's Hyper-V VM ID in the alias, not its display name. Verify and pin its SSH host key before running unattended sessions, and make the dedicated private key available to the app-server account without an interactive prompt. Select the intended workspace on the VM card. Guest execution requires the VM to be registered, enabled, and selected for that workspace on the owning app server. The agent receives the available VM ID and name, then may set `machine` on `powershell`; SSH addresses and keys remain on the host. Guest commands run in the SSH account's directory and do not inherit the host workspace. Start the VM yourself before executing commands.

VM and container forms save **Max Concurrent Agents** per resource, defaulting to 1. VM values persist on the owning app server; container values persist in the app server's compute inventory. Swarm reservations enforce the limit on the resource owner; ordinary session guest commands do not.

Container definitions retain their **Allow Auto-Scaling** preference in Desktop inventory, defaulting to Off. Hyper-V PowerShell Direct requires a supported Windows guest and host-saved guest credentials. Tart uses Tart Guest Agent in the selected running VM. Neither VM transport automatically copies the host workspace. Hive migration 8 removes VM scaling preferences while retaining legacy clone ownership records. Any existing clones and partial export files remain operator-managed; Beale no longer cleans them up automatically.

The app-server creates `SYSTEM.md` in that private host directory on startup. Edit its Markdown to change the base session prompt; the next turn reads the updated file. Future optional tool and plugin details can be appended at runtime without placeholder substitution.

Tool calls use compact icon and label rows with a trailing disclosure chevron. Provider supplied reasoning summaries appear as muted lines in the transcript when available.

During a session turn, the desktop receives assistant text, available reasoning summaries, and each tool's start and finish over a framed HTTP response. The live activity sits below a “Working for HH:MM:SS” header. When the turn finishes, the header becomes “Worked for HH:MM:SS” with a chevron; the activity collapses while the final answer stays visible. Expanding the header reveals saved tool, reasoning, and intermediate text activity after a restart.

## Core Directories

### Apps

- `apps/beale-app-server/`: A general agent runtime server shared across app clients
- `apps/beale-desktop-app/`: An installable app client for Windows, macOS, and Linux
- `apps/beale-ios-app/`: An app client for iOS, not yet available on the App Store

### Extensions

- `extensions/features/`: Optional native features with deep app integrations
- `extensions/mcp/`: App-server-hosted MCP capabilities shared by Beale and external clients; [Research MCP](extensions/mcp/beale-research-mcp/README.md) exposes durable Surfaces, Research Map, and Findings context.
- `extensions/plugins/`: Optional skills and MCP servers using Agent Plugins 1.0
- [`extensions/research-kits/`](extensions/research-kits/README.md): HackerOne and Bugcrowd import crates; the app-server owns settings, model review, validation, and persistence.

### Integrations

- [`integrations/beale-for-codex/`](integrations/beale-for-codex/README.md): Codex plugin with the shared Research MCP bridge and a global Surfaces/Findings explorer with workspace selection.
- `integrations/beale-for-claude-code/`: A third-party integration plugin for Claude Code
- `integrations/beale-for-cursor/`: A third-party integration plugin for Cursor

### Utilities

- `utilities/scripts/`: Scripts to assist with release, build, and other workflows
- `utilities/site/`: Basic utilities and assets for the beale.ai website

The optional [Swarm feature](extensions/features/beale-swarm/README.md) implements versioned lineage orchestration with harness-managed guest startup and capacity allocation across selected Discovery/Validation clusters. Its host API supports nested delegation, scoped results, durable dispatch and subtree cancellation. Swarm owns orchestration; Hive supplies infrastructure. New Research/session UI integration remains separate.
