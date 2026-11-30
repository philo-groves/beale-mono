use super::RuntimeBundle;
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm_container::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const MAX_OUTPUT: u64 = 2 * 1024 * 1024;
const WORKSPACE: &str = "/beale-workspace";
const MANAGED: &str = "io.beale.swarm.managed";
const OWNER: &str = "io.beale.swarm.host";
const INSTANCE: &str = "io.beale.swarm.instance";
#[derive(Debug)]
pub(super) struct ProbeFailure(pub &'static str);
impl std::fmt::Display for ProbeFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ProbeFailure {}
#[derive(Clone)]
pub struct Docker {
    program: PathBuf,
    engine: ContainerEngine,
    podman_machine: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerEngine {
    Docker,
    Podman,
}
impl ContainerEngine {
    fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }
    pub fn domain(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedImage {
    pub requested: String,
    pub digest: String,
    pub architecture: LinuxArchitecture,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerHandle {
    pub host: String,
    pub instance: uuid::Uuid,
    pub id: String,
    pub volume: String,
    pub runtime_directory: String,
    pub image: ResolvedImage,
}
/// How a container on this engine reaches its owning host, addressed
/// as [`beale_contracts::swarm_host::CONTAINER_HOST_ALIAS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostAccess {
    /// Docker Desktop resolves the alias itself and forwards it to the host's
    /// loopback services.
    Desktop,
    /// The alias maps to this host gateway, where the owning host serves only
    /// the scoped worker route.
    Gateway(std::net::Ipv4Addr),
    /// Rootless Podman maps host.docker.internal to the slirp host gateway.
    PodmanRootless,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PodmanInfo {
    pub host: PodmanHost,
    pub store: PodmanStoreInfo,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PodmanHost {
    pub mem_total: u64,
    pub service_is_remote: bool,
    pub security: PodmanSecurity,
}
#[derive(Deserialize)]
pub(crate) struct PodmanSecurity {
    pub rootless: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PodmanStoreInfo {
    pub graph_root: PathBuf,
}
impl PodmanInfo {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.host.security.rootless && (cfg!(windows) || !self.host.service_is_remote),
            "Podman must run rootless in the selected local execution domain"
        );
        ensure!(
            self.host.mem_total > 0
                && self.store.graph_root.to_str().is_some_and(|path| {
                    path.starts_with('/')
                        && path.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-')
                        })
                        && !path.split('/').any(|part| part == "..")
                }),
            "Podman execution-domain resources are unknown"
        );
        Ok(())
    }
}
#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PodmanMachine {
    name: String,
    state: String,
    rootful: bool,
}
#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PodmanConnection {
    name: String,
    #[serde(rename = "URI")]
    uri: String,
    is_machine: bool,
}
#[cfg(windows)]
#[derive(Deserialize)]
struct PodmanRoute {
    dst: String,
    gateway: Option<String>,
}
#[cfg(windows)]
fn podman_machine_gateway(raw: &[u8]) -> Result<std::net::Ipv4Addr> {
    let routes: Vec<PodmanRoute> = serde_json::from_slice(raw)?;
    let gateways = routes
        .iter()
        .filter(|route| route.dst == "default")
        .filter_map(|route| route.gateway.as_deref())
        .collect::<Vec<_>>();
    ensure!(gateways.len() == 1, "Podman machine host route is unknown");
    let gateway: std::net::Ipv4Addr = gateways[0].parse()?;
    ensure!(
        !gateway.is_unspecified() && !gateway.is_loopback() && !gateway.is_multicast(),
        "Podman machine host route is invalid"
    );
    Ok(gateway)
}
#[cfg(windows)]
fn validate_podman_machine(
    name: &str,
    machines: &[PodmanMachine],
    connections: &[PodmanConnection],
) -> Result<()> {
    ensure!(
        machines.len() == 1
            && machines[0].name == name
            && machines[0].state.eq_ignore_ascii_case("running")
            && !machines[0].rootful,
        "Selected Podman machine must be running in rootless mode"
    );
    ensure!(
        connections.iter().any(|connection| {
            connection.name == name
                && connection.is_machine
                && url::Url::parse(&connection.uri).is_ok_and(|uri| {
                    uri.scheme() == "ssh"
                        && matches!(uri.host_str(), Some("127.0.0.1" | "localhost"))
                        && !matches!(uri.username(), "" | "root")
                        && uri.path().starts_with("/run/user/")
                })
        }),
        "Selected Podman connection must target this local rootless machine"
    );
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct IpamConfig {
    #[serde(default)]
    gateway: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerStatus {
    Running,
    Stopped,
    Unconfirmed,
}
pub use beale_contracts::swarm_container::{ContainerOptions, StartupMode};
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ImageInfo {
    id: String,
    os: String,
    architecture: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerInfo {
    id: String,
    image: String,
    state: ContainerState,
    config: ContainerConfig,
    mounts: Vec<Mount>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerState {
    running: bool,
    paused: bool,
    restarting: bool,
    status: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerConfig {
    labels: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mount {
    #[serde(rename = "Type")]
    kind: String,
    name: Option<String>,
    destination: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct VolumeInfo {
    name: String,
    labels: BTreeMap<String, String>,
}
impl Docker {
    /// Stream guest archives into a private host file; never extract guest paths
    /// through the host container CLI. A failed write leaves the old checkpoint intact.
    pub(crate) async fn archive_to(&self, args: &[OsString], path: &Path) -> Result<()> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(path)?;
        let mut child = self
            .archive_command()
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(file.try_clone()?))
            .stderr(Stdio::piped())
            .spawn()?;
        let tree = beale_tools::process::ProcessTree::attach_required(&child)?;
        let stderr = child
            .stderr
            .take()
            .context("Container archive stderr missing")?;
        let result = tokio::time::timeout(Duration::from_secs(600), async {
            let (status, _) =
                tokio::try_join!(async { anyhow::Ok(child.wait().await?) }, bounded(stderr))?;
            ensure!(
                status.success(),
                "Container retained archive failed; original environment remains protected"
            );
            file.sync_all()?;
            anyhow::Ok(())
        })
        .await
        .context("Container archive timed out")?;
        drop(tree);
        result
    }
    pub(crate) async fn checkpoint_archive(
        &self,
        handle: &ContainerHandle,
        path: &Path,
        state: bool,
    ) -> Result<()> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "checkpoint execution is active"
        );
        // The runtime directory always exists, including failed preflight. Its
        // state subtree contains receipts, plugin bundles, spools and captures.
        let source = if state {
            format!("{}:{}/.", handle.id, handle.runtime_directory)
        } else {
            format!("{}:/beale-workspace/.", handle.id)
        };
        self.archive_to(&args(&["container", "cp", &source, "-"]), path)
            .await
    }
    pub(crate) async fn save_root(
        &self,
        handle: &ContainerHandle,
        tag: &str,
        path: &Path,
    ) -> Result<String> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "root checkpoint execution is active"
        );
        let digest = String::from_utf8(
            self.run(
                &args(&[
                    "container",
                    "commit",
                    "--pause=false",
                    "--",
                    &handle.id,
                    tag,
                ]),
                None,
                Duration::from_secs(600),
            )
            .await?,
        )?
        .trim()
        .to_owned();
        let digest = canonical_image_id(&digest, self.engine)?;
        valid_digest(&digest)?;
        self.archive_to(&args(&["image", "save", "--", &digest]), path)
            .await?;
        Ok(digest)
    }
    /// Removes a Beale-created image reference (for example a
    /// `beale-retained:` commit tag) once its archive is saved.
    pub(crate) async fn remove_image(&self, reference: &str) -> Result<()> {
        ensure!(
            reference.starts_with("beale-retained:"),
            "only Beale retained images are removed"
        );
        self.run(
            &args(&["image", "rm", "--", reference]),
            None,
            Duration::from_secs(60),
        )
        .await?;
        Ok(())
    }
    pub(crate) async fn load_root(
        &self,
        digest: &str,
        path: &Path,
        architecture: LinuxArchitecture,
    ) -> Result<ResolvedImage> {
        valid_digest(digest)?;
        self.run(
            &args(&["image", "load"]),
            Some(path),
            Duration::from_secs(600),
        )
        .await?;
        let bytes = self
            .run(
                &args(&["image", "inspect", "--", digest]),
                None,
                Duration::from_secs(30),
            )
            .await?;
        let rows: Vec<ImageInfo> = serde_json::from_slice(&bytes)?;
        ensure!(
            rows.len() == 1
                && canonical_image_id(&rows[0].id, self.engine)? == digest
                && rows[0].os == "linux"
                && rows[0].architecture
                    == match architecture {
                        LinuxArchitecture::Amd64 => "amd64",
                        LinuxArchitecture::Arm64 => "arm64",
                    },
            "restored root filesystem is incompatible"
        );
        Ok(ResolvedImage {
            requested: digest.into(),
            digest: digest.into(),
            architecture,
        })
    }
    pub(crate) async fn restore_archive(
        &self,
        handle: &ContainerHandle,
        path: &Path,
        state: bool,
    ) -> Result<()> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "restore execution is active"
        );
        // `podman cp` exports an empty directory as the two zero blocks of a
        // valid tar archive, but refuses that same empty archive on import.
        if self.engine == ContainerEngine::Podman
            && std::fs::metadata(path)?.len() == 1024
            && std::fs::read(path)?.iter().all(|byte| *byte == 0)
        {
            return Ok(());
        }
        let destination = if state {
            format!("{}:{}", handle.id, handle.runtime_directory)
        } else {
            format!("{}:/beale-workspace", handle.id)
        };
        self.run(
            &args(&["container", "cp", "-", &destination]),
            Some(path),
            Duration::from_secs(600),
        )
        .await?;
        Ok(())
    }
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            engine: ContainerEngine::Docker,
            podman_machine: None,
        }
    }
    pub fn new_podman(program: PathBuf) -> Self {
        Self {
            program,
            engine: ContainerEngine::Podman,
            podman_machine: None,
        }
    }
    #[cfg(windows)]
    pub fn new_podman_machine(program: PathBuf, machine: String) -> Result<Self> {
        ensure!(
            !machine.is_empty()
                && machine.len() <= 128
                && !machine.starts_with('-')
                && machine
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "invalid Podman machine name"
        );
        Ok(Self {
            program,
            engine: ContainerEngine::Podman,
            podman_machine: Some(machine),
        })
    }
    pub fn engine(&self) -> ContainerEngine {
        self.engine
    }
    pub fn podman_machine(&self) -> Option<&str> {
        self.podman_machine.as_deref()
    }
    pub fn command(&self) -> tokio::process::Command {
        let mut command = beale_tools::process::contained_command(&self.program);
        if self.engine == ContainerEngine::Podman {
            if let Some(machine) = &self.podman_machine {
                command.args(["--connection", machine]);
            } else {
                // Linux uses only this user's local rootless store.
                command.arg("--remote=false");
            }
            return command;
        }
        // Registry credentials and daemon selection stay on this host. These
        // values configure the CLI and are never injected into the container.
        for key in [
            "DOCKER_HOST",
            "DOCKER_CONTEXT",
            "DOCKER_CONFIG",
            "DOCKER_TLS_VERIFY",
            "DOCKER_CERT_PATH",
            "SSH_AUTH_SOCK",
            "XDG_RUNTIME_DIR",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
    }
    /// Windows Podman's remote `container cp` resolves `-` inside the VM as
    /// `/dev/stdout` or `/dev/stdin`, so archive streams must run on the bound
    /// machine itself. The SSH transport still carries bytes directly between
    /// the guest CLI and Beale's private host file.
    fn archive_command(&self) -> tokio::process::Command {
        #[cfg(windows)]
        if self.engine == ContainerEngine::Podman
            && let Some(machine) = &self.podman_machine
        {
            let mut command = beale_tools::process::contained_command(&self.program);
            command.args(["machine", "ssh", machine, "--", "podman"]);
            return command;
        }
        self.command()
    }
    pub(crate) async fn run(
        &self,
        args: &[OsString],
        input: Option<&Path>,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        self.run_input(args, input, None, timeout).await
    }
    async fn run_input(
        &self,
        args: &[OsString],
        input: Option<&Path>,
        bytes: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let mut command = if input.is_some() {
            self.archive_command()
        } else {
            self.command()
        };
        let mut child = command
            .args(args)
            .stdin(if input.is_some() || bytes.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("{} CLI could not start", self.engine.label()))?;
        let tree = beale_tools::process::ProcessTree::attach_required(&child)?;
        let stdout = child.stdout.take().context("Docker stdout unavailable")?;
        let stderr = child.stderr.take().context("Docker stderr unavailable")?;
        let stdin = child.stdin.take();
        let result=tokio::time::timeout(timeout,async {
            let write=async {
                if let Some(mut stdin)=stdin {
                    if let Some(path)=input {
                        let mut source=tokio::fs::File::open(path).await?;
                        tokio::io::copy(&mut source,&mut stdin).await?;
                    } else if let Some(bytes)=bytes { stdin.write_all(bytes).await?; }
                    stdin.shutdown().await?;
                }
                anyhow::Ok(())
            };
            let read_out=bounded(stdout);let read_err=bounded(stderr);
            let (_,out,_,status)=tokio::try_join!(write,read_out,read_err,async {Ok(child.wait().await?)})?;
            ensure!(status.success(),"Container engine operation failed; check engine availability, registry access, and the selected image");
            Ok(out)
        }).await.with_context(|| format!("{} operation timed out; its outcome requires inspection", self.engine.label()))?;
        // Stop only CLI helpers, never infer container termination from CLI exit.
        drop(tree);
        result
    }
    /// Detects how containers reach this host. Containers use the default
    /// bridge network, so a native engine maps the alias to its gateway.
    pub async fn host_access(&self) -> Result<HostAccess> {
        if self.engine == ContainerEngine::Podman {
            self.podman_info().await?;
            #[cfg(windows)]
            if let Some(machine) = self.podman_machine() {
                let route = self
                    .run_machine(&[
                        "machine", "ssh", machine, "ip", "-j", "-4", "route", "show", "default",
                    ])
                    .await?;
                return Ok(HostAccess::Gateway(podman_machine_gateway(&route)?));
            }
            return Ok(HostAccess::PodmanRootless);
        }
        let system: String = serde_json::from_slice(
            &self
                .run(
                    &args(&["info", "--format", "{{json .OperatingSystem}}"]),
                    None,
                    Duration::from_secs(15),
                )
                .await?,
        )
        .context("Docker engine identity is unavailable")?;
        if system.contains("Docker Desktop") {
            return Ok(HostAccess::Desktop);
        }
        let configs: Vec<IpamConfig> = serde_json::from_slice(
            &self
                .run(
                    &args(&[
                        "network",
                        "inspect",
                        "--format",
                        "{{json .IPAM.Config}}",
                        "--",
                        "bridge",
                    ]),
                    None,
                    Duration::from_secs(15),
                )
                .await?,
        )
        .context("Docker bridge network configuration is unavailable")?;
        bridge_gateway(&configs).map(HostAccess::Gateway)
    }
    pub(crate) async fn podman_info(&self) -> Result<PodmanInfo> {
        ensure!(
            self.engine == ContainerEngine::Podman,
            "Podman engine required"
        );
        ensure!(
            cfg!(any(target_os = "linux", windows)),
            "Podman is supported only on Linux and Windows hosts"
        );
        #[cfg(windows)]
        self.validate_podman_machine().await?;
        let info: PodmanInfo = serde_json::from_slice(
            &self
                .run(
                    &args(&["info", "--format", "json"]),
                    None,
                    Duration::from_secs(15),
                )
                .await?,
        )?;
        info.validate()?;
        Ok(info)
    }
    #[cfg(windows)]
    async fn validate_podman_machine(&self) -> Result<()> {
        let name = self
            .podman_machine()
            .context("Windows Podman machine is not selected")?;
        let raw = self.run_machine(&["machine", "inspect", name]).await?;
        let machines: Vec<PodmanMachine> = serde_json::from_slice(&raw)?;
        let raw = self
            .run_machine(&["system", "connection", "list", "--format", "json"])
            .await?;
        let connections: Vec<PodmanConnection> = serde_json::from_slice(&raw)?;
        validate_podman_machine(name, &machines, &connections)
    }
    #[cfg(windows)]
    pub(crate) async fn run_machine(&self, args: &[&str]) -> Result<Vec<u8>> {
        Docker::new(self.program.clone())
            .run(
                &args.iter().map(OsString::from).collect::<Vec<_>>(),
                None,
                Duration::from_secs(20),
            )
            .await
    }
    pub async fn resolve_image(
        &self,
        image: &str,
        architecture: LinuxArchitecture,
    ) -> Result<ResolvedImage> {
        ensure!(
            !image.is_empty()
                && image.len() <= 1024
                && !image.starts_with('-')
                && !image.chars().any(|c| c.is_whitespace() || c.is_control()),
            "invalid container image name"
        );
        self.run(
            &args(&[
                "image",
                "pull",
                "--platform",
                architecture.docker_platform(),
                "--",
                image,
            ]),
            None,
            Duration::from_secs(600),
        )
        .await?;
        let bytes = self
            .run(
                &args(&["image", "inspect", "--", image]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let mut images: Vec<ImageInfo> = serde_json::from_slice(&bytes)?;
        ensure!(images.len() == 1, "ambiguous container image");
        let image_info = images.remove(0);
        ensure!(
            image_info.os == "linux"
                && image_info.architecture
                    == match architecture {
                        LinuxArchitecture::Amd64 => "amd64",
                        LinuxArchitecture::Arm64 => "arm64",
                    },
            "container image platform is incompatible"
        );
        let digest = canonical_image_id(&image_info.id, self.engine)?;
        Ok(ResolvedImage {
            requested: image.into(),
            digest,
            architecture,
        })
    }
    /// The caller must persist its instance intent and hold its owner lock before
    /// creating resources. Partial failures retain named resources for inspection.
    pub async fn prepare_new(
        &self,
        host: &str,
        instance: uuid::Uuid,
        image: ResolvedImage,
        bundle: &RuntimeBundle,
        archive: &Path,
        options: &ContainerOptions,
    ) -> Result<ContainerHandle> {
        ensure!(
            beale_contracts::swarms::valid_id(host),
            "invalid container owner"
        );
        valid_digest(&image.digest)?;
        ensure!(
            image.architecture == bundle.manifest().architecture,
            "runtime platform mismatch"
        );
        let directory = {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(archive)?;
            bundle.write_archive(&mut file, instance)?
        };
        let volume = format!("beale-swarm-workspace-{instance}");
        let name = format!("beale-swarm-{instance}");
        let labels = [
            format!("{MANAGED}=true"),
            format!("{OWNER}={host}"),
            format!("{INSTANCE}={instance}"),
        ];
        let mut create_volume = args(&["volume", "create"]);
        for label in &labels {
            create_volume.extend(args(&["--label", label]));
        }
        create_volume.extend(args(&["--", &volume]));
        self.run(&create_volume, None, Duration::from_secs(30))
            .await?;
        self.check_volume(&volume, host, instance).await?;
        let mount = if self.engine == ContainerEngine::Podman {
            // Podman 4.9 lacks `nocreate`. The named volume is created and
            // owner-checked above, then checked again during container inspect.
            format!("{volume}:{WORKSPACE}:nocopy")
        } else {
            format!("type=volume,source={volume},target={WORKSPACE},volume-nocopy")
        };
        let mut create = args(&[
            "container",
            "create",
            "--name",
            &name,
            "--restart",
            "no",
            "--platform",
            image.architecture.docker_platform(),
            if self.engine == ContainerEngine::Podman {
                "--volume"
            } else {
                "--mount"
            },
            &mount,
        ]);
        for label in &labels {
            create.extend(args(&["--label", label]));
        }
        if self.engine == ContainerEngine::Podman && self.podman_machine.is_none() {
            // The default Podman host alias may not reach loopback, notably on
            // WSL. Pin the slirp gateway and explicitly allow that route.
            create.extend(args(&[
                "--network",
                "slirp4netns:allow_host_loopback=true",
                "--add-host",
                "host.docker.internal:10.0.2.2",
            ]));
        }
        // Give the worker a stable name for its owning host. Docker Desktop
        // provides the alias; a native engine maps it to the bridge gateway,
        // where the host serves the scoped worker route.
        if let HostAccess::Gateway(gateway) = self.host_access().await? {
            create.extend(args(&[
                "--add-host",
                &format!(
                    "{}:{gateway}",
                    beale_contracts::swarm_host::CONTAINER_HOST_ALIAS
                ),
            ]));
        }
        ensure!(
            options.environment.len() <= 64,
            "too many container environment values"
        );
        for (key, value) in &options.environment {
            ensure!(
                !key.is_empty()
                    && key.len() <= 128
                    && key.bytes().enumerate().all(|(i, c)| c.is_ascii_alphabetic()
                        || c == b'_'
                        || i > 0 && c.is_ascii_digit())
                    && !key.starts_with("BEALE_")
                    && value.len() <= 16384
                    && !value.contains('\0'),
                "invalid container environment override"
            );
            create.extend(args(&["--env", &format!("{key}={value}")]));
        }
        if let Some(user) = &options.user {
            ensure!(
                !user.is_empty() && user.len() <= 128 && !user.chars().any(char::is_control),
                "invalid container user"
            );
            create.extend(args(&["--user", user]));
        }
        if matches!(options.startup, StartupMode::WorkerIdle) {
            create.extend(args(&[
                "--entrypoint",
                &format!("{directory}/beale-worker"),
            ]));
        }
        create.extend(args(&["--", &image.digest]));
        if matches!(options.startup, StartupMode::WorkerIdle) {
            create.push("container-idle".into());
        } else {
            create.extend(options.command.iter().map(OsString::from));
        }
        let output = self.run(&create, None, Duration::from_secs(30)).await?;
        let id = std::str::from_utf8(&output)?.trim().to_owned();
        valid_id(&id)?;
        let handle = ContainerHandle {
            host: host.into(),
            instance,
            id,
            volume,
            runtime_directory: directory,
            image,
        };
        self.inspect(&handle).await?;
        self.run(
            &args(&["container", "cp", "-", &format!("{}:/", handle.id)]),
            Some(archive),
            Duration::from_secs(120),
        )
        .await?;
        self.start(&handle).await?;
        self.probe(&handle).await?;
        Ok(handle)
    }
    async fn check_volume(&self, name: &str, host: &str, instance: uuid::Uuid) -> Result<()> {
        let bytes = self
            .run(
                &args(&["volume", "inspect", "--", name]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let volumes: Vec<VolumeInfo> = serde_json::from_slice(&bytes)?;
        ensure!(
            volumes.len() == 1 && volumes[0].name == name,
            "volume identity changed"
        );
        labels(&volumes[0].labels, host, instance)
    }
    pub async fn inspect(&self, handle: &ContainerHandle) -> Result<ContainerStatus> {
        valid_id(&handle.id)?;
        valid_digest(&handle.image.digest)?;
        ensure!(
            handle.volume == format!("beale-swarm-workspace-{}", handle.instance)
                && handle.runtime_directory == format!("/beale-runtime-{}", handle.instance),
            "invalid retained container identity"
        );
        let bytes = self
            .run(
                &args(&["container", "inspect", "--", &handle.id]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let containers: Vec<ContainerInfo> = serde_json::from_slice(&bytes)?;
        ensure!(containers.len() == 1, "container identity unavailable");
        let c = &containers[0];
        ensure!(
            c.id == handle.id && canonical_image_id(&c.image, self.engine)? == handle.image.digest,
            "retained container changed"
        );
        labels(&c.config.labels, &handle.host, handle.instance)?;
        ensure!(
            c.mounts.iter().any(|m| m.kind == "volume"
                && m.name.as_deref() == Some(&handle.volume)
                && m.destination == WORKSPACE),
            "retained workspace volume changed"
        );
        self.check_volume(&handle.volume, &handle.host, handle.instance)
            .await?;
        Ok(if c.state.restarting || c.state.paused {
            ContainerStatus::Unconfirmed
        } else if c.state.running {
            ContainerStatus::Running
        } else if matches!(
            c.state.status.as_str(),
            "exited" | "created" | "stopped" | "configured"
        ) {
            ContainerStatus::Stopped
        } else {
            ContainerStatus::Unconfirmed
        })
    }
    /// Reconcile an interrupted create by its durable, unique instance name.
    /// Absence or conflicting labels is an error, never permission to recreate.
    pub async fn discover(
        &self,
        host: &str,
        instance: uuid::Uuid,
        image: &ResolvedImage,
    ) -> Result<ContainerHandle> {
        let bytes = self
            .run(
                &args(&[
                    "container",
                    "inspect",
                    "--",
                    &format!("beale-swarm-{instance}"),
                ]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let found: Vec<ContainerInfo> = serde_json::from_slice(&bytes)?;
        ensure!(found.len() == 1, "retained container missing");
        let handle = ContainerHandle {
            host: host.into(),
            instance,
            id: found[0].id.clone(),
            volume: format!("beale-swarm-workspace-{instance}"),
            runtime_directory: format!("/beale-runtime-{instance}"),
            image: image.clone(),
        };
        self.inspect(&handle).await?;
        Ok(handle)
    }
    pub fn worker_command(
        &self,
        handle: &ContainerHandle,
        mode: &str,
    ) -> Result<tokio::process::Command> {
        valid_id(&handle.id)?;
        ensure!(
            matches!(mode, "container-prepare" | "container-worker"),
            "invalid container worker mode"
        );
        let mut command = self.command();
        command.args(self.exec_arguments(handle, mode));
        Ok(command)
    }
    fn exec_arguments(&self, handle: &ContainerHandle, mode: &str) -> Vec<OsString> {
        args(&[
            "container",
            "exec",
            "--interactive",
            "--workdir",
            WORKSPACE,
            "--",
            &handle.id,
            &format!("{}/bash", handle.runtime_directory),
            "--noprofile",
            "--norc",
            "-c",
            // The injected shell expands the guest's effective PATH, including
            // image defaults and configured overrides. All data is positional.
            "export PATH=\"$1${PATH:+:$PATH}\"; shift; exec \"$@\"",
            "beale-container",
            &handle.runtime_directory,
            &format!("{}/beale-worker", handle.runtime_directory),
            mode,
        ])
    }
    /// Stdin carries only the scoped assignment credential, never host credentials.
    pub async fn prepare_workspace(
        &self,
        handle: &ContainerHandle,
        bootstrap: &[u8],
    ) -> Result<()> {
        ensure!(
            bootstrap.len() <= beale_contracts::swarms::MAX_DOCUMENT_BYTES,
            "container bootstrap too large"
        );
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Running,
            "container is not running"
        );
        let bytes=self.run_input(&self.exec_arguments(handle,"container-prepare"),None,Some(bootstrap),Duration::from_secs(240)).await
            .context("container workspace/leader preflight failed; check reachability, snapshot metadata support, Git availability for repositories, and writable storage")?;
        let report: PreparationReport =
            serde_json::from_slice(&bytes).context("Invalid container preparation report")?;
        ensure!(
            report.version == 1,
            "Unsupported container preparation report"
        );
        if let Some(reason) = report.failure {
            return Err(reason.into());
        }
        Ok(())
    }
    pub async fn start(&self, handle: &ContainerHandle) -> Result<()> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "container is not safely stopped"
        );
        self.run(
            &args(&["container", "start", "--", &handle.id]),
            None,
            Duration::from_secs(30),
        )
        .await?;
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Running,
            "container did not remain running"
        );
        Ok(())
    }
    pub async fn stop(&self, handle: &ContainerHandle) -> Result<bool> {
        if self.inspect(handle).await? == ContainerStatus::Stopped {
            return Ok(true);
        }
        self.run(
            &args(&["container", "stop", "--time", "5", "--", &handle.id]),
            None,
            Duration::from_secs(20),
        )
        .await?;
        Ok(self.inspect(handle).await? == ContainerStatus::Stopped)
    }
    pub async fn probe(&self, handle: &ContainerHandle) -> Result<RuntimeProbe> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Running,
            "container is unavailable for probing"
        );
        let bytes = self
            .run(
                &self.exec_arguments(handle, "container-probe"),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let probe: RuntimeProbe = serde_json::from_slice(&bytes)?;
        probe
            .validate(handle.image.architecture)
            .map_err(ProbeFailure)?;
        Ok(probe)
    }
    /// Only a stopped, still-owned instance may be physically removed. The
    /// caller additionally needs the durable retention/deletion claim.
    pub async fn delete(&self, handle: &ContainerHandle) -> Result<()> {
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "active container cannot be deleted"
        );
        self.run(
            &args(&["container", "rm", "--volumes", "--", &handle.id]),
            None,
            Duration::from_secs(30),
        )
        .await?;
        self.check_volume(&handle.volume, &handle.host, handle.instance)
            .await?;
        self.run(
            &args(&["volume", "rm", "--", &handle.volume]),
            None,
            Duration::from_secs(30),
        )
        .await?;
        Ok(())
    }
    /// Deletion resumes only under a durable generation claim. A successful
    /// listing distinguishes absent resources from an unavailable daemon.
    pub async fn delete_container_step(&self, handle: &ContainerHandle) -> Result<()> {
        valid_id(&handle.id)?;
        let ids = self
            .run(
                &args(&[
                    "container",
                    "ls",
                    "--all",
                    "--no-trunc",
                    "--filter",
                    &format!("id={}", handle.id),
                    "--format",
                    "{{.ID}}",
                ]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        if std::str::from_utf8(&ids)?.lines().all(|id| id != handle.id) {
            return Ok(());
        }
        ensure!(
            self.inspect(handle).await? == ContainerStatus::Stopped,
            "active container cannot be deleted"
        );
        self.run(
            &args(&["container", "rm", "--volumes", "--", &handle.id]),
            None,
            Duration::from_secs(30),
        )
        .await?;
        Ok(())
    }
    /// After a failed preparation that never produced a container handle:
    /// returns true only when Docker answered that no container with this
    /// instance's name exists, after removing its labeled volume if one was
    /// created. A daemon error is not proof of absence.
    pub async fn clear_unstarted(&self, host: &str, instance: uuid::Uuid) -> Result<bool> {
        let name = format!("beale-swarm-{instance}");
        let names = self
            .run(
                &args(&[
                    "container",
                    "ls",
                    "--all",
                    "--filter",
                    &format!("name=^{name}$"),
                    "--format",
                    "{{.Names}}",
                ]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        if std::str::from_utf8(&names)?
            .lines()
            .any(|n| n.trim() == name)
        {
            return Ok(false);
        }
        let volume = format!("beale-swarm-workspace-{instance}");
        let volumes = self
            .run(
                &args(&[
                    "volume",
                    "ls",
                    "--filter",
                    &format!("name=^{volume}$"),
                    "--format",
                    "{{.Name}}",
                ]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        if std::str::from_utf8(&volumes)?
            .lines()
            .any(|n| n.trim() == volume)
        {
            self.check_volume(&volume, host, instance).await?;
            self.run(
                &args(&["volume", "rm", "--", &volume]),
                None,
                Duration::from_secs(30),
            )
            .await?;
        }
        Ok(true)
    }
    pub async fn delete_volume_step(&self, handle: &ContainerHandle) -> Result<()> {
        ensure!(
            handle.volume == format!("beale-swarm-workspace-{}", handle.instance),
            "invalid retained volume identity"
        );
        let names = self
            .run(
                &args(&[
                    "volume",
                    "ls",
                    "--filter",
                    &format!("name=^{}$", handle.volume),
                    "--format",
                    "{{.Name}}",
                ]),
                None,
                Duration::from_secs(15),
            )
            .await?;
        if std::str::from_utf8(&names)?
            .lines()
            .all(|name| name != handle.volume)
        {
            return Ok(());
        }
        self.check_volume(&handle.volume, &handle.host, handle.instance)
            .await?;
        self.run(
            &args(&["volume", "rm", "--", &handle.volume]),
            None,
            Duration::from_secs(30),
        )
        .await?;
        Ok(())
    }
}
async fn bounded(reader: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    reader.take(MAX_OUTPUT + 1).read_to_end(&mut bytes).await?;
    ensure!(
        bytes.len() as u64 <= MAX_OUTPUT,
        "container engine output exceeded its bound"
    );
    Ok(bytes)
}
fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
fn bridge_gateway(configs: &[IpamConfig]) -> Result<std::net::Ipv4Addr> {
    let gateway = configs
        .iter()
        .find_map(|config| config.gateway.parse::<std::net::Ipv4Addr>().ok())
        .context("Docker bridge gateway is unavailable")?;
    ensure!(
        !gateway.is_unspecified() && !gateway.is_loopback() && !gateway.is_multicast(),
        "invalid Docker bridge gateway"
    );
    Ok(gateway)
}
fn valid_id(value: &str) -> Result<()> {
    ensure!(
        value.len() == 64 && value.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid Docker container ID"
    );
    Ok(())
}
fn valid_digest(value: &str) -> Result<()> {
    ensure!(
        value
            .strip_prefix("sha256:")
            .is_some_and(beale_contracts::swarm_files::digest),
        "container image digest unavailable"
    );
    Ok(())
}
fn canonical_image_id(value: &str, engine: ContainerEngine) -> Result<String> {
    let canonical = if engine == ContainerEngine::Podman
        && value.len() == 64
        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        format!("sha256:{value}")
    } else {
        value.to_owned()
    };
    valid_digest(&canonical)?;
    Ok(canonical)
}
#[cfg(test)]
mod podman_identity_tests {
    use super::*;
    #[test]
    fn accepts_podman_raw_image_ids_without_weakening_docker_identity() {
        let raw = "a".repeat(64);
        assert_eq!(
            canonical_image_id(&raw, ContainerEngine::Podman).unwrap(),
            format!("sha256:{raw}")
        );
        assert!(canonical_image_id(&raw, ContainerEngine::Docker).is_err());
        assert!(canonical_image_id("not-an-image", ContainerEngine::Podman).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn windows_machine_must_be_running_rootless_and_locally_connected() {
        let mut machines = vec![PodmanMachine {
            name: "example-machine".into(),
            state: "running".into(),
            rootful: false,
        }];
        let mut connections = vec![PodmanConnection {
            name: "example-machine".into(),
            uri: "ssh://user@127.0.0.1:1234/run/user/1000/podman/podman.sock".into(),
            is_machine: true,
        }];
        assert!(validate_podman_machine("example-machine", &machines, &connections).is_ok());
        machines[0].rootful = true;
        assert!(validate_podman_machine("example-machine", &machines, &connections).is_err());
        machines[0].rootful = false;
        connections[0].uri = "ssh://root@127.0.0.1:1234/run/podman/podman.sock".into();
        assert!(validate_podman_machine("example-machine", &machines, &connections).is_err());
        connections[0].uri = "ssh://user@example.test/run/user/1000/podman/podman.sock".into();
        assert!(validate_podman_machine("example-machine", &machines, &connections).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn windows_machine_gateway_requires_one_valid_default_route() {
        assert_eq!(
            podman_machine_gateway(br#"[{"dst":"default","gateway":"192.0.2.1"}]"#).unwrap(),
            "192.0.2.1".parse::<std::net::Ipv4Addr>().unwrap()
        );
        assert!(podman_machine_gateway(br#"[{"dst":"default"}]"#).is_err());
        assert!(podman_machine_gateway(br#"[{"dst":"default","gateway":"127.0.0.1"}]"#).is_err());
    }
}
fn labels(values: &BTreeMap<String, String>, host: &str, instance: uuid::Uuid) -> Result<()> {
    ensure!(
        values.get(MANAGED).is_some_and(|v| v == "true")
            && values.get(OWNER).is_some_and(|v| v == host)
            && values
                .get(INSTANCE)
                .is_some_and(|v| v == &instance.to_string()),
        "container resource belongs to another owner"
    );
    Ok(())
}

#[cfg(test)]
mod host_access_tests {
    use super::*;

    #[test]
    fn bridge_gateway_comes_from_docker_ipam_output() {
        let configs: Vec<IpamConfig> = serde_json::from_str(
            r#"[{"Subnet":"fd00:db8::/64","Gateway":"fd00:db8::1"},{"Subnet":"192.0.2.0/24","Gateway":"192.0.2.1","IPRange":""}]"#,
        )
        .unwrap();
        assert_eq!(
            bridge_gateway(&configs).unwrap(),
            "192.0.2.1".parse::<std::net::Ipv4Addr>().unwrap()
        );
        for invalid in [
            r#"[]"#,
            r#"[{"Subnet":"192.0.2.0/24"}]"#,
            r#"[{"Gateway":"0.0.0.0"}]"#,
            r#"[{"Gateway":"127.0.0.1"}]"#,
        ] {
            let configs: Vec<IpamConfig> = serde_json::from_str(invalid).unwrap();
            assert!(bridge_gateway(&configs).is_err(), "{invalid}");
        }
    }
}
