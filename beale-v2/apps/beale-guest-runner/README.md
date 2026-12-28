# Beale guest runner

`beale-guest-runner` is a Rust executable that implements `AgentPorts` for the
shared `beale-agent-loop`. Provider calls, review, feature/plugin calls, redaction
and canonical research storage stay on the owning app server. The guest runs
reviewed base tools and owns a local SQLite recovery journal. It links no provider
or canonical-storage crate in its production dependency graph.

Swarm owns launch, scheduling, assignment assembly and session lifecycle
integration. Its lineage coordinator allocates cluster capacity and launches
compatible guest runners; New Research/session UI integration remains separate.
Hive supplies infrastructure. This executable does not launch VMs,
scale containers, enforce Max Concurrent Agents or configure providers.

## Launch and compatibility

On Unix, shell discovery detects installed POSIX `sh`, Bash, zsh, fish, and PowerShell 7. Worker catalogs expose the available shells through the `shell` base tool. The native command tool follows the guest's Bash, sh, or zsh login shell; macOS prefers zsh when no login preference is reported. Native CI includes the guest probe/enrollment regression. Worker catalogs include `findings_verify` when Findings is enabled. The guest runs verifier processes; the app server evaluates the oracle and records canonical results. Protocol 1.13 requires matching guest and app-server builds and carries host-owned notices that keep Goal Mode coordinator batch answers from completing an active goal turn.

Run `beale-guest-runner --probe` inside the selected immutable image before
launch. `--check-image <manifest.json> <image-inspect.json>` additionally checks the selected Docker/Podman image inspection, shell availability, exact versions and this executable's digest, and returns its immutable image ID. Run this preflight inside the same selected image. The JSON probe reports protocol/binary version, OS, architecture and
shell availability. The host must compare the inspected image platform, package
manifest and probe using `runner_package::Package::check_image`. Do not infer
compatibility from an image tag: minimal Linux images can use POSIX `sh` or zsh
without Bash; Windows images need Windows PowerShell. The Swarm launcher resolves the selected Hive image, pins its inspected digest,
and runs this preflight before starting workers.

Start `beale-guest-runner --state-dir <guest-local-directory>`. The first stdout
line is a JSON `ready` record with fresh `instance_id`, `previous_instance_id`,
protocol and binary versions. The host journal's `replace_process` accepts these
identities for a restarted process. The Swarm launcher re-enrolls a container
guest after its owning host confirms the old container stopped. A launcher writes one
bounded JSON line to stdin:

```json
{"bootstrap":{"endpoint":"wss://runner.example.test/v1/runners/connect","enrollment_token":"<host-issued scoped token>","expires_at_ms":1},"environment":"container"}
```

Detached harness launches can supply the same bounded line through
`--launch-file <guest-local-file>` (launch protocol 2 in manifests and probes). The runner deletes that one-time file after
reading it; the recovery journal still contains no enrollment credentials.

The example expiry is a placeholder; the launcher supplies a live host bootstrap.
Use `virtual_machine` for a VM. No bootstrap token, reconnect token, provider
credential or bootstrap endpoint is written to the recovery journal. A lost initial
upgrade response or expired credential requires a fresh host bootstrap. Scoped
reconnect credentials are renewed through authenticated upgrades before expiry;
ordinary socket reconnects keep the same process identity. TLS uses normal system
trust and cannot be bypassed through runner configuration.

The state directory contains `private/recovery.sqlite` and per-assignment guest
workspaces. An exclusive OS file lock prevents two processes using one journal.
The host must preserve this directory during process replacement. Guest clocks
must track the host sufficiently to evaluate absolute lease expiry. Resource
snapshots are materialized before execution, with digest/path/link checks and
executable bits. Reconnect/restart does not overwrite a materialized working copy.
Plugin resources occupy `.beale/plugins/<plugin>/` inside the guest workspace;
MCP launch configuration and credentials remain on the host.

## Recovery and cancellation

Provider safeguards use the shared loop's one context reassessment per turn,
separate from transient retries and Auto-Review/guardian decisions. The host
returns a typed safeguard outcome without upstream error text. The guest saves
the notice and reassessment count before its next inference; reconnects and
restarts retain that count. A repeated safeguard ends the turn as interrupted
for operator steering. Guest protocol 1.4 requires matching host and runner
packages.

The journal uses SQLite WAL with FULL synchronization. It saves received execution
IDs as prepared, commits started before any effect, and commits bounded results
before sending ExecutionReport. Results are retained after acknowledgement.
Pending loop checkpoints preserve generated call IDs across an interrupted host
commit or lost acknowledgement. Disk/persistence failures stop progress rather
than execute without a durable intent.

* A disconnect before dispatch does not start a process. The received instruction
  stays prepared until a live lease permits dispatch, or is reconciled as not run.
* Lost execution instructions are replayed by the host with the same execution
  ID. Duplicate IDs return the recorded result; they do not execute again.
* Disconnect, Stop, Yield, Reconfigure and lease expiry cancel active commands.
  Their known interrupted results are saved before reconnect/reporting. File
  writes are awaited because dropping an asynchronous filesystem future does not
  cancel its OS write.
* Restart changes the process identity and marks started executions without
  results uncertain. It never infers success or retries them. Reconciliation
  uses host execution records and known local outcomes; unresolved work remains
  unresolved and cannot advance a checkpoint.
* Stop finishes the turn as stopped. Yield finishes as yielded. Reconfigure
  interrupts execution and pauses until Continue or a replacement assignment;
  resource changes require a new assignment identity. Controls are durable on
  the host and scoped to a lease epoch.

Commands have bounded time/output and separate process groups on Unix. Windows
commands start suspended, enter a job with kill-on-close, then resume; job setup
failure never runs the command. Cancellation kills the tree and waits for the
direct process. A result is indeterminate if termination cannot be established.
Normal command exit also cleans up remaining descendants. Unix process groups
are cleanup rather than isolation: processes that deliberately detach, and
processes surviving an abrupt runner/OS failure, require operator/Swarm
reconciliation. Recovery never kills a remembered PID that may have been reused.

Only host-redacted ToolResult output enters the model conversation. Explicit
candidate publication is available through `files::publish_candidate`; writing a
guest file does not automatically accept it into canonical artifact storage.
Verifier guest tasks are advertised when Findings is enabled. Canonical records and oracle decisions remain on the app server.

## Packages and tests

From `beale-v2`, run:

```text
python scripts/package-guest-runner.py --target x86_64-pc-windows-msvc
cargo test -p beale-guest-runner
```

Packaging builds a native release binary, validates its build metadata, and
creates a versioned archive, an unpacked harness bundle, SHA-256/size manifest and license. Windows x64 uses
the static CRT. Linux x64/ARM64 use static musl builds compatible with musl or
glibc images that provide Bash, `sh`, or zsh. macOS x64/ARM64 packages use their native targets.
Unsupported targets and version/platform/shell mismatches are explicit failures.
The `Guest runner` CI workflow tests and packages all five native targets; no
package is automatically deployed or published as a release. The
`Beale V2 workspace` workflow lints and tests every workspace crate, including
the fleet, storage, core and Desktop crates, on Windows.

Tests use synthetic loopback proxies, deliberate lost frames, real bounded local
child processes, journal reopen, control changes and lease expiry. They cover
at-most-once dispatch, result acknowledgement recovery, prepared versus uncertain
restart states, cancellation of descendants, and host reconciliation. No live
provider, VM, container image or research workspace is used.

The shared loop retains its conversation through transient provider outages and retries with exponential backoff capped at 30 seconds. Stop is checked during backoff. After an app-server restart, an interrupted inference receives a retryable result; completed responses still replay from the host journal. This does not authorize repeating a tool with an unknown outcome or continuing under an expired lease. Rebuild guest packages to include updated shared-loop behavior.

Swarm filesystem tools use `swarm-artifacts.v1`, introduced with guest protocol 1.6.
The runner streams explicit files/directories through the owning app server,
keeps an immutable capture inventory and resumable byte files in its private
transfer cache, and places downloads only into fresh working-directory paths.
Network retries preserve transfer identity; process restarts require the normal
host-authorized replacement handshake. The cache is removed after the canonical
tool receipt is acknowledged. Artifact bytes never enter the conversation or
operation journal. Catalog ownership and sharing policy remain in Swarm.

Guest protocol 1.7 requires a fresh host authorization check before each prepared
guest execution starts, including replayed instructions after reconnect. Scope
or safety-rule changes invalidate the original approval; unavailable authorization
blocks execution. Lost acknowledgements are checked again. Completed or uncertain
effects retain their existing recovery behavior without automatic re-execution.
Auto-Review and Guardian settings remain host-owned and independently optional;
Guardian directly reviews when Auto-Review is disabled. Update app servers and
packaged runners together. See the [host authorization contract](../beale-app-server/docs/guest-runner.md#guest-tool-authorization).

During tool review, the host may request a bounded source read over the existing runner connection. The runner services it only while that exact tool operation remains pending under the live assignment lease and configuration. It reads the materialized guest workspace without executing the requested script or command. Source goes directly to host review for redaction and pagination; it is not a tool execution receipt or durable research observation. Disconnection cancels the read exchange.

Large redacted tool results are retained in full in the guest journal and a session temporary file on the execution machine. The shared loop receives a bounded head/tail preview with a readable file path. Host checkpoint validation verifies the preview against the full committed result; it does not accept arbitrary replacement output. Rebuild packaged runners together with the host for this behavior.
