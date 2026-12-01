# Beale App Server

The app server is Beale's host process. It owns provider credentials, research sessions, workspace records, durable storage, Hive coordination, and research execution. Desktop and other clients connect to it; they do not open its database or run the research engine.

The Rust workspace is rooted at [`beale-v2/`](../../). `beale-core` assembles the server from the crates in `beale-harness/`. The current behavior is defined by the code, contracts, and tests. See the [changelog](../../../CHANGELOG.md) for changes and compatibility notes.

## Run locally

Use Rust 1.99.1, pinned in `beale-v2/rust-toolchain.toml`. From `beale-v2/`:

```sh
cargo run -p beale-core -- serve
```

The server listens on `127.0.0.1:43831` by default. `BEALE_V2_APP_SERVER_ADDR` can select another loopback address and nonzero port. A non-loopback bind is rejected. `GET /v1/health` reports the service and protocol version. Windows provides a notification-area icon with an **Exit** action. The v2 macOS host currently has no menu-bar icon; Ctrl+C stops the terminal process on every platform. The [v2 workspace README](../../README.md) covers running Desktop and the app server together.

The host creates a private control token for local clients. Remote clients use operator-managed Tailscale Serve HTTPS and Hive pairing. The host control API stays on loopback. Pairing issues revocable peer control tokens; provider credentials remain on their original host. Rebuild connected clients and app servers together when their shared protocol changes.

## Data and execution

`BEALE_V2_HOME` selects the private data directory; otherwise the server uses `~/.beale/v2`. It stores host records in `state.sqlite`, extracted Memories in `memories.sqlite`, and diagnostics in `logs/app-server.log`. The log rotates at 5 MiB with three backups. The server prints the active log path at startup. Logs can contain local paths and should be reviewed before sharing.

The server creates `SYSTEM.md` in that directory if absent, preserves operator edits, and rereads it for each session turn. Workspace guidance and authorized scope live in the selected workspace. The app server owns workspace creation, sessions, archives, Quick Chats, feature state, plugin installation, and provider settings. Its storage owners migrate their own schemas; an incompatible database from an earlier v2 development build is left unchanged and requires operator inspection before replacement.

Beale and its tools run with the current user's host privileges. Auto-Review and Guardian review selected tool calls, but they do not provide OS isolation. Run risky target code inside an operator-managed VM or container when isolation is needed. Generated files and verifier output remain candidate artifacts until accepted into durable storage.

Hive VM availability follows registration, enabled state, running state, and workspace scope. Operators provision and start Hyper-V or Tart VMs themselves; Beale does not clone, boot, stop, or delete them. Hyper-V commands use saved Windows guest credentials with PowerShell Direct, or configured OpenSSH when no guest credentials are saved. Tart commands use Tart Guest Agent. Guest commands are invoked once, without automatic retries. The host workspace is not copied into guests.

Hive migrations 7 and 8 remove Can Run and VM Auto-Scaling without changing registration, enabled state, usage, or workspace scope. Legacy clone ownership records are retained for operator reconciliation; existing VMs and partial export files are not removed. Protocol 3.2 retires the run and scaling fields; update connected clients and hosts together. Container scaling preferences are unchanged. Hive migration 9 adds Max Concurrent Agents per VM, defaulting existing registrations to 1. Protocol 3.3 carries the saved value in inventory and accepts optional settings updates; omission preserves the existing value. The positive integer is stored but not enforced.

## Components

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

The default build includes native features such as Hive, Tracking, Goal Mode, Surfaces, Findings, Runbooks, Memories, Webfetch, and Agent Feedback. Optional features expose tools only when enabled and in scope for the workspace. Their contracts and boundaries live in their crates and tests.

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
