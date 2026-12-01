# Beale App Server

The app server is Beale's host process. It owns provider credentials, research sessions, workspace records, durable storage, Hive coordination, and worker execution. Desktop and other clients connect to it; they do not open its database or run the research engine.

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

Beale and its tools run with the current user's host privileges. Auto-Review and Guardian review selected tool calls, but they do not provide OS isolation. Run risky target code inside an operator-managed VM or container when isolation is needed. Native Swarm workers have private workspace copies, not separate OS privileges. A selected Hive destination uses its owning host and never silently falls back to a local worker. Generated files and verifier output remain candidate artifacts until accepted into durable storage.

Provider credentials and the host database are not mounted into container workers. Worker credentials are scoped to an execution attempt, and accepted artifacts and results return through the host. Retained environments are reused only after ownership and termination checks; interrupted preparation and uncertain stops remain visible for recovery.

## Components

| Crate | Responsibility |
| --- | --- |
| `beale-core` | Server startup, route assembly, and host lifecycle |
| `beale-contracts` | Shared protobuf and JSON contracts |
| `beale-storage`, `beale-workspaces` | Host database and workspace registry |
| `beale-sessions`, `beale-agent-loop` | Sessions, turns, Swarms, and agent execution |
| `beale-providers`, `beale-safety` | Provider access, accounting, and tool review |
| `beale-fleet` | Peer coordination, compute registration, allocation, and worker supervision |
| `beale-extender`, `beale-feature-api` | Plugins and native feature catalog |
| `beale-tools` | Host file and command tools |

The default build includes native features such as Hive, Tracking, Goal Mode, Swarms, Surfaces, Findings, Runbooks, Memories, Webfetch, and Agent Feedback. Optional features expose tools only when enabled and in scope for the workspace. Their contracts and boundaries live in their crates and tests.

## Container compute

An app server uses one container engine. Docker is the default. Set `BEALE_CONTAINER_ENGINE=podman` for rootless Podman on Linux or Windows; macOS Podman is not supported yet. Docker may be absent at startup. The server checks container availability when work needs it. An engine or Windows Podman machine cannot be changed while that host retains container configurations, instances, or preparation records.

| Setting | Purpose |
| --- | --- |
| `BEALE_CONTAINER_ENGINE` | `docker` (default) or `podman` |
| `BEALE_DOCKER_CLI` | Optional Docker executable path |
| `BEALE_PODMAN_CLI` | Optional Podman executable path |
| `BEALE_PODMAN_MACHINE` | Windows machine name; defaults to `podman-machine-default` |
| `BEALE_PODMAN_BACKING_STORAGE` | Windows VHDX or containing directory when backing storage cannot be discovered |
| `BEALE_CONTAINER_RUNTIME` | Host-local static Linux worker bundle |
| `BEALE_FLEET_LEADER_ORIGIN` | Explicit reachable leader origin for a custom network |

Hive registers a Linux image and selects one or more app servers configured for the same engine. Each host uses its reported AMD64 or Arm64 architecture for that image. Registration alone does not start an environment. Preparation pulls and pins the image, injects and probes the worker runtime, and retains a stopped container with a private workspace volume. `worker_idle` starts the injected worker as PID 1; `image_default` keeps the image's entrypoint and command. An incompatible image or one that cannot run the worker remains unavailable.

On Linux, Podman must run locally and rootless as the app-server user. Install `slirp4netns` for container access to the host loopback route. On Windows, install the native Podman CLI and start a local rootless Podman machine. Beale pins commands to that machine, checks its guest memory and storage, and also checks free space on the volume backing its VHDX. Windows archive streams run through the selected machine's SSH connection.

Container workers use `host.docker.internal` to reach the scoped worker route. Docker Desktop forwards the alias to the host. Native Linux Docker maps it to the bridge gateway; rootless Linux Podman uses its slirp host gateway. Windows Podman maps it to the machine gateway, where the app server listens on its worker port. The Windows host firewall must allow the machine to reach that gateway and port. Beale does not change firewall rules. Only the scoped worker route is served there; the host control API remains on loopback.

### Worker bundle

`BEALE_CONTAINER_RUNTIME` points to a versioned bundle with a static Linux worker, static Bash, its copyright file, and checksums. The server rejects changed bytes, dynamic dependencies, incompatible protocol versions, and architecture mismatches. Build for the selected Linux architecture and package it from `beale-v2/`:

```sh
cargo build -p beale-core --all-features --release --target x86_64-unknown-linux-musl
python3 scripts/package-container-runtime.py --worker <binary> --bash <static-bash> --bash-license <copyright-file> --architecture amd64 --output <new-bundle-directory>
```

Use the matching Arm64 musl target and `--architecture arm64` for Arm64. Packaging requires Python 3 on the build host. The guest needs neither Python nor a preinstalled shell. Do not commit the bundle or mount host credentials into a guest.

## Checks

From `beale-v2/`:

```sh
cargo fmt --all -- --check
cargo clippy -p beale-core -p beale-fleet --all-targets -- -D warnings
cargo test -p beale-core --bin beale-core
cargo test -p beale-fleet
```

On Linux, `bash scripts/test-runtime-linux.sh` runs the native runtime checks with a temporary home. Container acceptance tests are opt-in. Set `BEALE_CONTAINER_RUNTIME` to a compatible worker bundle; for Podman, also set `BEALE_PODMAN_TEST_IMAGE` to a compatible Linux image. Then run:

```sh
# Docker
cargo test -p beale-sessions --all-features docker_acceptance -- --ignored --nocapture

# Rootless Podman on Linux or Windows
cargo test -p beale-fleet podman_acceptance -- --ignored --nocapture
```

For Windows Podman acceptance, set `BEALE_PODMAN_CLI` if needed and `BEALE_PODMAN_MACHINE` to the test machine. `BEALE_PODMAN_TEST_PORT` pins the test worker port when a temporary, port-scoped firewall rule is needed. The test covers capacity, preparation, worker routing, checkpoint and root-image restoration, stop, and owned deletion.
