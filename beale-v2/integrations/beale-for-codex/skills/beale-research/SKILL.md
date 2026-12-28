---
name: beale-research
description: Use Beale workspaces to persist research maps, evidence-backed findings, and assessment history from Codex.
---

Use Beale's connected MCP server for its durable research state. Call
`beale_workspaces` to find the registered workspace, then `beale_tools` with its
explicit `workspace_id` to load the enabled tools and their guidance.

The Beale sidebar is global. Its workspace selector controls only that view.
Never infer a tool call's workspace from the sidebar, a previous chat, or Codex's
working directory. Use the workspace named by the user or already established
in this conversation; ask when the intended workspace is ambiguous.

Use `beale_read` for queries, exact records, and history. Use `beale_call` for
enabled research operations, with the exact tool name and arguments advertised
by `beale_tools`. The app-server owns persistence and validation; do not read its
database or credentials, implement another research store, or edit record files
to bypass its operations.

Follow returned feature guidance rather than duplicating it here. Query before
creating, read revisions before updating, and reread after conflicts or an
interrupted write. A user claim or a Codex observation is not automatically an
accepted Beale evidence receipt. Existing workspace-owned evidence remains
citable under its recorded constraints. `findings_verify` executes on the Beale
app-server host, not in Codex's terminal, and returns accepted evidence only when
the host oracle succeeds. Swarm and Webfetch are not exposed by this integration.

Open Beale from the plugin sidebar for read-only Graph/List and Ledger/Plot
views. Record research changes through the model-facing MCP tools. Guidance
and Identity are operator forms in the interface; their app-only operations
are separate from research tools and are not additional prompt context.
