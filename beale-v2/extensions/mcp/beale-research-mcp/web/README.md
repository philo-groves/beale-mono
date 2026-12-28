# Shared Research MCP client package

This package owns the local stdio bridge and web workspace explorer consumed by
client integrations. The Rust Research MCP server remains the sole research
operation dispatcher; this package has no persistence implementation.

`src/bridge.ts` forwards JSON-RPC to the authenticated loopback `/mcp` endpoint,
reading the host credential privately. It adds the `beale_workspace_ui` global
entrypoint and a self-contained `ui://beale/workspace-<content-id>.html` resource.
The content ID derives from the exact bundled HTML, so UI changes receive a new
cache key in both tool and resource discovery. Old versioned URIs are rejected
rather than served with different bytes. The original unversioned URI remains
readable for compatibility but is no longer advertised. The
browser uses MCP Apps `tools/call` over the host bridge, with no direct network
connections, credential access, or external scripts. Its visible tools are the
workspace catalog, enabled schemas, allowlisted research reads, and app-only
workspace forms. Guidance and Identity updates use the native workspace
operations through the shared Rust server, never local file edits.

`src/store.ts` keeps workspace IDs explicit on every call, discards outdated
responses when selection changes, and follows canonical record/history cursors.
`src/ui.ts` supplies a single workspace toolbar. `src/research-views.ts` follows
the Rune Graph/List and Ledger/Plot layouts, using recorded relationships,
borderless finding rows, lifecycle colors, unrated scores, and domain assessments.
`src/forms.ts` supplies revision-bound Guidance and Identity editors with
unsaved-change handling and explicit workspace-removal confirmation. The host's
MCP App palette and font family apply throughout, including live changes.
Research data is rendered as text, never interpreted as HTML.

Build with `pnpm --filter @beale/research-mcp-web build`. Output includes
`dist/mcp/server.mjs`, `dist/ui/workspace.html`, third-party notices, and a separate
synthetic `preview.html`. Integration builds copy only the production assets.
Future integrations can reuse `buildShared()` without copying the renderer or
transport source. The thin [Codex plugin](../../../../integrations/beale-for-codex/README.md)
is the first consumer.

`test` covers state boundaries and real stdio/HTTP forwarding with synthetic
credentials. `test:browser` runs the production view through a synthetic MCP App
host in a fresh headless browser profile. It covers the handshake, workspace
switching, graph, inventory, ledger, plot, history, literal data rendering, and
narrow layout, operator forms, and live theme changes. It uses installed Edge on Windows or Playwright Chromium on other
platforms. Screenshots are written to the ignored `.build/screenshots` directory.

For manual synthetic review after building, run `node scripts/preview.mjs` and
open `http://127.0.0.1:43991`. This preview has no connection to the app-server.
