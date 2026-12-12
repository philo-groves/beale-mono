# Plugins

Beale V2 bundles the `opencode-browse` Agent Plugin. It wraps [OpenCode Browse](https://github.com/anomalyco/browse)'s stdio MCP server; Browse itself is installed separately on the primary app server. Install its `browse` executable on that server's `PATH`, run `browse install --agent none` to pair the browser extension without editing another agent's MCP configuration, restart the app server, then install `opencode-browse` in Beale's Plugins view.

The plugin's MCP process and browser relay run only on the session's primary app server. Plugin calls from agent loops on local or remote VM/container resources return through the session owner, where workspace findings, surfaces, and other durable records live. The browser is paired once on that primary server; replacing the primary server requires setting up its browser there. User-installed packages remain in the app-server plugin data directory.
