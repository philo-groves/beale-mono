# Beale for Codex

A Codex plugin with Beale research tools and a global workspace explorer. The
plugin bundles the shared Research MCP stdio bridge and MCP App; research
execution and persistence remain in the running Beale app-server. No database or
research engine is copied into this integration.

## Build and install

Requires Node 22.19 or newer, the repository's pnpm version, and a Codex client
supporting Agent Plugins and global MCP App entrypoints.

From the repository root:

```text
pnpm install
pnpm --filter @beale/beale-for-codex build
```

The build creates a self-contained plugin in `dist/plugin` and a local
`dist/.agents/plugins/marketplace.json`. The installed plugin needs Node, but no package install
or build tools. Install the generated distribution, not this source directory:

```text
codex plugin marketplace add ./beale-v2/integrations/beale-for-codex/dist
codex plugin add beale-for-codex@beale-v2
```

Enable Beale in Codex and reopen or reconnect the plugin after rebuilding it.
The commands above change your Codex plugin configuration; the build does not.
Keep the generated marketplace available when refreshing a local installation.

Each generated manifest adds `+build.<content-id>` to the source version. The ID
covers the packaged UI, server, skill, assets, and metadata; identical payloads
retain the same ID. UI resources also use their HTML content ID in their URI,
so Codex does not reuse an older layout under the same cache key. After changing
the plugin, rebuild it and run `codex plugin add beale-for-codex@beale-v2` again,
then reconnect Beale and reopen its view. Updating cached files by hand does not
refresh a running MCP worker or its advertised UI resource.

Start the matching Beale v2 app-server before using its tools:

```text
cd beale-v2
cargo run -p beale-core -- serve
```

Workspaces must already be created or registered in Beale. Surfaces and Findings
follow their existing Extensions toggles and workspace scopes. Changes in those
settings take effect on subsequent discovery and execution calls; refresh the
sidebar or reload tool guidance after changing them.

The bridge inherits `BEALE_V2_HOME` and `BEALE_V2_APP_SERVER_ADDR` from Codex's
environment when set. Defaults are `~/.beale/v2` and `127.0.0.1:43831`. Use the same
values as the app-server and restart Codex after changing its environment. Only
loopback destinations are accepted. The bridge reads the private host control
token itself; the manifest, model tools, and sidebar do not receive it.

## Workspace explorer

Open **Beale** from Codex's plugin sidebar and explicitly select a workspace.
There is no automatic workspace selection from the current directory or chat.
The single toolbar places this selector beside Graph/List or Ledger/Plot, with
Findings, Surfaces (or Research Map), Guidance, and Identity on the right. Codex
supplies the outer title bar. The view supports:

- Surfaces and domain Research Map: recorded relationship graphs, focused
  neighborhoods, inventory, scope filters, current records, and revision history.
- Security Findings: Candidate, Validated, Screened, and Reported ledger lanes,
  rejected records, and a reachability/impact plot. Missing scores remain unrated.
- Other research modes: their existing domain findings and assessment status,
  including stale assessments, evidence, and history.

Research views are read-only. Guidance provides Rules and AGENTS.md editors;
Identity provides the workspace name, mode, logo, directory, and removal action.
Changes use Beale's canonical revision checks. Removal requires the saved
workspace name and preserves its directory, history, and settings. These forms
use MCP tools marked app-only, outside the model-facing research inventory and
its generic helpers. They do not add form contents or schemas to Codex model
context; saved guidance still applies to Beale sessions through existing behavior.

Rebuild and restart the app-server for the Guidance and Identity operations,
then reconnect the plugin. Existing records and settings need no migration.

Search and scope filters apply to loaded records;
**Load more** follows the server's bounded pagination. A changed map snapshot
requires refreshing. The web view follows Beale's Rune workspace layout,
borderless ledger rows, surface graph geometry, and lifecycle colors. It uses
Codex's global MCP App palette and font family, including live theme changes;
there is no separate theme setting. Its implementation is shared under
[`beale-research-mcp/web`](../../extensions/mcp/beale-research-mcp/web/README.md).
The desktop's native Rust widgets remain separate.

## Research tools

`beale_workspaces` lists IDs, names, and modes without local directories.
`beale_tools` returns enabled schemas and guidance for one explicit workspace.
`beale_read` accepts only research reads; `beale_call` invokes enabled research
operations with their existing revision, persistence, and evidence checks.
Every routed call carries `workspace_id`; there is no shared selected workspace.

The global sidebar's selection controls only that view. A Codex conversation
must establish its intended workspace independently. The included skill explains
this boundary and the tool discovery workflow. Findings retain host-owned
attribution and accepted evidence semantics. Codex observations are not imported
as trusted Beale tool receipts. External `findings_verify` executes on the Beale
app-server host with that user's privileges, not in Codex's terminal. Swarm and
Webfetch remain native Beale features.

See [Research MCP](../../extensions/mcp/beale-research-mcp/README.md) for verifier,
evidence, transport, and storage behavior. The plugin uses the portable
[Agent Plugins manifest](https://developers.openai.com/plugins/build/plugins)
and [global MCP App entrypoint](https://developers.openai.com/plugins/build/extensions).

## Validation

```text
pnpm --filter @beale/research-mcp-web typecheck
pnpm --filter @beale/research-mcp-web test
pnpm --filter @beale/research-mcp-web test:browser
pnpm --filter @beale/beale-for-codex test
```

Browser tests run the compiled production MCP App against an isolated synthetic
host. They require Edge on Windows or Playwright's installed Chromium elsewhere.
They cover workspace forms, stale responses, record/history access, and live
host-palette changes. Rune reference snapshots use `BEALE_UI_PREVIEW` and `--snap`
with synthetic data. Tests do not use live Beale workspaces.
