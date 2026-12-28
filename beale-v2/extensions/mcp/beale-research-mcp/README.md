# Beale Research MCP

The Beale app-server hosts a workspace-scoped MCP server for durable research
context. Its Surfaces module exposes domain Research Map operations:
create and revise records, query summaries, read exact records, inspect history,
maintain relationships and threat scenarios, and resume coverage worksets.
Its Findings module exposes Security lifecycle tools and domain-specific
conclusions, assessments, dependencies, evidence digests, and revision history.
Swarm, Webfetch, and the other native features retain their existing runtime paths.

## Connect a client

Start the app-server normally with `cargo run -p beale-core -- serve` from
`beale-v2`. Configure an MCP client with:

- Transport: Streamable HTTP.
- URL: `http://127.0.0.1:43831/mcp/<workspace-id>` using a registered workspace ID.
  Use the configured app-server address if `BEALE_V2_APP_SERVER_ADDR` differs.
  The workspace ID is the `workspace_id` in that workspace's `workspace.json`.
- Authorization: `Bearer <control-token>`. The existing app-server token is in
  `app-server-control-token` under `BEALE_V2_HOME` or `~/.beale/v2`. Supply it
  through the client's private credential or environment configuration; do not
  commit it or place it in prompts.

The server supports MCP `2025-11-25` and `2025-06-18`, including initialization,
tools, resources, resource templates, and prompts. It returns JSON responses and
accepts initialized notifications with HTTP 202. It is stateless at the MCP
transport layer: there is no MCP session ID, SSE subscription, or server-pushed
catalog update. GET and DELETE return 405. Browser-origin requests are rejected;
this endpoint is intended for native clients such as Codex and Claude Code.

Each scoped endpoint is permanently bound to its URL's workspace. Register a separate
connection for another workspace. It selects that workspace as the record owner
and verifier working directory; there is no shared mutable current workspace.
Existing app-server authentication and loopback binding apply. Workspace scoping
does not constrain a command's filesystem access or provide OS isolation.

## Global clients and UI integrations

The authenticated `/mcp` endpoint supports clients with a global plugin connection.
`beale_workspaces` returns registered IDs, names, research modes, and map labels
without host directories. `beale_tools {workspace_id}` returns that workspace's
enabled schemas and guidance. `beale_read {workspace_id, tool, arguments}` permits
only allowlisted research reads. `beale_call` uses the same envelope for canonical
research operations, including writes and verification. Both preserve module
settings, workspace ownership, revision checks, evidence rules, and redaction.
Every call carries its own workspace ID; discovery never selects a shared target.
The global endpoint does not aggregate or search records across workspaces.

[`web/`](web/README.md) supplies a reusable stdio bridge and read-only MCP App for
integrations. It forwards to `/mcp`, keeps the host token out of the browser, and
adds a self-contained global UI entrypoint. The first consumer is
[Beale for Codex](../../../integrations/beale-for-codex/README.md), with an explicit
workspace selector and Beale-style Graph/Inventory and Ledger/Plot views. The
sidebar selection does not change any conversation's research workspace.

The global catalog also declares app-only `beale_workspace_view`,
`beale_workspace_edit`, and `beale_workspace_remove` operations for the Guidance
and Identity interface. They use the native workspace store for foundation and
rules revisions, image validation, AGENTS.md persistence, and name-confirmed
unregistration that preserves files and history. Identity's directory is an
operator-only projection. These operations are absent from workspace research
catalogs and cannot be invoked through `beale_read` or `beale_call`; MCP UI
visibility is a client presentation contract, not a separate host security
boundary. The integration does not inject form contents or schemas into Codex
model context. Saved guidance continues to apply to Beale sessions through the
existing workspace behavior.

## Tools and context

The server derives schemas from the existing mode-specific feature contracts.
Security workspaces expose `surface_*` tools; other modes expose
`research_map_*` tools. Security-only threat scenario operations are absent from
other modes. `research_guidance` returns the module's usage instructions for
clients that consume tools but do not automatically retrieve MCP prompts or
resources. Omit its optional `module` argument for all enabled guidance, or select
`surfaces` or `beale-findings` explicitly.

Guidance is also available through `resources/read` at
`beale://research/guidance/surfaces` and the `research-map` MCP prompt. The resource
template `beale://research/surfaces/{id}` reads an exact workspace record. Queries
remain bounded and use the existing revision-bound pagination cursors.
`surface_query` and `research_map_query` optionally accept
`include_relationships: true` to return recorded graph edges in each bounded
page. The default remains summaries without relationships.

Findings guidance is available at `beale://research/guidance/findings` and through
the `findings` prompt. `beale://research/findings/{id}` reads an exact finding.
Security workspaces expose `findings_*`, including verification and the existing
validation, screening, rejection, reopening, and reporting transitions. Other
modes expose only their typed `research_findings_*` contracts. Query and history
pagination, optimistic revisions, dependency invalidation, source digests, and
reference-owner checks use the existing Findings implementation.

The Surfaces and Findings toggles and their independent workspace scopes in
Beale's Extensions settings configure this server. Every discovery and execution
request reads those settings. A
disabled or excluded module exposes no tools, guidance resources, templates, or
prompts, and rejects calls made from a stale catalog. Refresh the client's tool
list or reconnect after changing settings. Builds without a module's Cargo
feature also expose none of that module. The app-server's default build includes
both modules; the library's default feature remains `surfaces`.

Both modules use existing app-server-owned storage, evidence-reference checks,
and optimistic revisions. Surfaces also retains optional `operation_id` retry
receipts; reuse an operation ID only for an identical request. Surfaces record
in-scope or out-of-scope inclusion directly, including external writes; no separate Candidate/Approved step is required. Legacy review metadata
is omitted from model results and has no effect on inclusion scope. External calls do not impersonate a Beale
session or create agent activity.

Findings revisions from external calls use `mcp-external` provenance. MCP
arguments cannot supply session identity, author role, pending observations,
review approval, guest execution, or observed verification results. A claim or
source URL alone is insufficient validation evidence. Cite existing successful,
workspace-owned tool receipts or the receipt returned by `findings_verify`.

For an external client, `findings_verify` runs twice in fresh processes in the
registered workspace on the app-server host, using its current user privileges.
It evaluates the existing oracle, rechecks the revision and reference bindings,
and records the verification. Successful verification returns `evidence_ref`;
its digest and workspace ownership commit in the same database transaction as
the finding revision. Failed verification remains recorded but returns an MCP
tool error and produces no accepted evidence receipt. This does not execute in
the external client's terminal or provide OS isolation; use an operator-managed
VM or container for target code when isolation is required. After an interrupted
connection, reread the finding and its history before retrying a write or proof.

## Beale consumption

Beale discovers schemas with `tools/list`, loads guidance with `resources/read`,
and executes calls with `tools/call`. Its in-process HTTP transport serializes
JSON-RPC and sends it through the same Axum router exposed to external clients.
It avoids a second listener and has no native record-tool dispatch shortcut.
Ordinary and guest-assigned sessions retain their existing lazy feature loading.

The harness still owns Auto-Review, cancellation checks, retry identities,
surface activity, and result receipts. A private HTTP request extension carries
completed host review into the server; it is never serialized into MCP arguments
and cannot be supplied over the network. External callers use their own client's
tool approval UI. Beale's Auto-Review and Guardian continue to review native
session tool calls against recorded scope and workspace rules.

Findings also receives typed host-only session attribution, current-turn evidence,
evidence-role restrictions, and cancellation through a private request extension.
The server cannot import arbitrary external-client observations. Beale's guest
verification calls use the same MCP tool for preflight, then execute on their
assigned guest; the runner retains atomic verification and receipt settlement
inside its existing transaction. Host verification remains cancelable. Findings
ratings and session receipts remain harness-owned. Loading one module never
exposes the other module's schemas in the same lazy-loaded catalog entry.

No database migration or client-protocol version change is required. Existing
feature preferences, workspace scopes, and saved records remain in use.

## Verification

From `beale-v2`:

```text
cargo test -p beale-research-mcp --all-features
cargo test -p beale-research-mcp --no-default-features --features findings
cargo test -p beale-research-mcp
cargo test -p beale-research-mcp --no-default-features
cargo check -p beale-core
cargo check -p beale-core --no-default-features
cargo test -p beale-sessions --features surfaces,findings,webfetch,agent-feedback,swarm
```

Tests use synthetic workspaces and cover HTTP discovery, durable writes,
revision conflicts, retry identities, workspace isolation, mode-specific schemas,
feature settings, resource access, and trusted review metadata.
