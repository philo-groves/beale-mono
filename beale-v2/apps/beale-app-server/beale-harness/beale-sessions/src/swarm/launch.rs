//! Native deployment adapters. Only runner packages and scoped enrollment
//! material cross into guests; provider configuration stays at the origin.
use super::{SetupError, host::Launcher};
use anyhow::{Context, Result, ensure};
use beale_contracts::{
    compute::{Container, ContainerEngine},
    runner::{Bootstrap, Environment, GuestOs},
    runner_package::{InspectedImage, Package, RuntimeProbe, TARGETS},
    swarm_compute::Resource,
};
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub struct NativeLauncher {
    root: PathBuf,
    packages: PathBuf,
    builds: Mutex<HashMap<String, Arc<tokio::sync::Mutex<BuildAttempt>>>>,
}
#[derive(Default)]
struct BuildAttempt {
    failed: Option<(tokio::time::Instant, SetupError)>,
}
impl NativeLauncher {
    pub fn new(root: PathBuf) -> Self {
        let packages = std::env::var_os("BEALE_GUEST_PACKAGES")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("guest-packages"));
        Self {
            root: root.join("swarm-guests"),
            packages,
            builds: Mutex::new(HashMap::new()),
        }
    }
    fn directory(&self, id: &str) -> Result<PathBuf> {
        uuid::Uuid::parse_str(id).context("invalid runtime identity")?;
        let dir = self.root.join(id);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
    fn package(&self, target: &str) -> Result<(Package, PathBuf)> {
        let load = || -> Result<(Package, PathBuf)> {
            ensure!(TARGETS.contains(&target), "unsupported guest platform");
            let directory = self.packages.join(target);
            let manifest = directory.join("manifest.json");
            ensure!(
                std::fs::metadata(&manifest)?.len() <= 65_536,
                "package manifest exceeds limit"
            );
            let package: Package = serde_json::from_slice(&std::fs::read(manifest)?)?;
            package.validate().map_err(anyhow::Error::msg)?;
            ensure!(package.target == target, "guest package target mismatch");
            let binary = directory.join(&package.filename);
            ensure!(
                std::fs::metadata(&binary)?.len() == package.size,
                "guest binary size mismatch"
            );
            ensure!(
                format!("{:x}", Sha256::digest(std::fs::read(&binary)?)) == package.sha256,
                "guest binary digest mismatch"
            );
            Ok((package, binary))
        };
        load().map_err(|error| {
            beale_host_log::error!("guest runner package for {target} failed validation: {error:#}; rebuild and install a package from this app-server version");
            SetupError::Package.into()
        })
    }
    async fn container_prepare(&self, id: &str, definition: &Container) -> Result<()> {
        let engine = engine(definition.engine);
        if let Some(source) = &definition.dockerfile {
            beale_contracts::compute::validate_dockerfile(source)?;
            ensure!(
                definition.image
                    == beale_contracts::compute::dockerfile_image(definition.id, source),
                "Dockerfile image reference mismatch"
            );
            let build_lock = self
                .builds
                .lock()
                .map_err(|_| anyhow::anyhow!("container build lock failed"))?
                .entry(format!("{engine}:{}", definition.image))
                .or_default()
                .clone();
            let mut attempt = build_lock.lock().await;
            let mut existing = command(engine);
            existing.args(["image", "inspect", "--", &definition.image]);
            if output(existing, None).await.is_err() {
                if let Some((at, failure)) = attempt.failed {
                    if at.elapsed() < Duration::from_secs(60) {
                        return Err(failure.into());
                    }
                    attempt.failed = None;
                }
                let context = self.directory(id)?.join("build-context");
                beale_fleet::build_dockerfile(definition, &context)
                    .await
                    .map_err(|error| {
                        beale_host_log::error!(
                            "Dockerfile build failed on the owning app server: {error:#}"
                        );
                        let failure = if error == beale_fleet::DockerfileBuildError::PythonPackage {
                            SetupError::BuildPythonPackage
                        } else {
                            SetupError::Build
                        };
                        attempt.failed = Some((tokio::time::Instant::now(), failure));
                        failure
                    })?;
            }
            attempt.failed = None;
        }
        let mut inspect = command(engine);
        inspect.args(["image", "inspect", "--", &definition.image]);
        let inspection = match output(inspect, None).await {
            Ok(bytes) => bytes,
            Err(_) if definition.dockerfile.is_none() => {
                let mut pull = command(engine);
                pull.args(["pull", "--", &definition.image]);
                output(pull, None).await?;
                let mut inspect = command(engine);
                inspect.args(["image", "inspect", "--", &definition.image]);
                output(inspect, None).await?
            }
            Err(error) => return Err(error),
        };
        let image = InspectedImage::decode(&inspection).map_err(anyhow::Error::msg)?;
        let target = TARGETS
            .iter()
            .find(|t| {
                beale_contracts::runner_package::platform(t).ok().as_ref() == Some(&image.platform)
            })
            .ok_or(SetupError::Package)?;
        let (package, binary) = self.package(target)?;
        let dir = self.directory(id)?;
        let stage = dir.join("stage");
        std::fs::create_dir_all(&stage)?;
        let windows = image.platform.os == GuestOs::Windows;
        let guest_root = guest_directory(id, windows);
        let filename = if windows { "runner.exe" } else { "runner" };
        std::fs::copy(binary, stage.join(filename))?;
        executable(&stage.join(filename))?;
        std::fs::write(stage.join("manifest.json"), serde_json::to_vec(&package)?)?;
        std::fs::write(stage.join("image.json"), inspection)?;
        let sep = if windows { "\\" } else { "/" };
        let guest_binary = format!("{guest_root}{sep}{filename}");
        let mount = format!(
            "type=bind,src={},dst={guest_root},readonly",
            stage.display()
        );
        let mut runtime_probe = command(engine);
        runtime_probe.args([
            "run",
            "--rm",
            "--mount",
            &mount,
            "--entrypoint",
            &guest_binary,
            &image.image_id,
            "--probe",
        ]);
        let probe: RuntimeProbe = serde_json::from_slice(&output(runtime_probe, None).await?)
            .map_err(|_| SetupError::Image)?;
        if (image.platform.os == GuestOs::Linux && !probe.bash && !probe.sh && !probe.zsh)
            || (image.platform.os == GuestOs::Windows && !probe.powershell)
        {
            return Err(SetupError::Shell.into());
        }
        let container_shell = probe.default_shell.as_deref().unwrap_or(if probe.bash {
            "/bin/bash"
        } else {
            "/bin/sh"
        });
        package
            .check_image(&image.platform, &probe)
            .map_err(|_| SetupError::Image)?;
        let mut probe = command(engine);
        probe.args([
            "run",
            "--rm",
            "--mount",
            &mount,
            "--entrypoint",
            &guest_binary,
            &image.image_id,
            "--check-image",
            &format!("{guest_root}{sep}manifest.json"),
            &format!("{guest_root}{sep}image.json"),
        ]);
        output(probe, None).await.map_err(|_| SetupError::Image)?;
        let name = container_name(id, definition);
        let mut inspect = command(engine);
        inspect.args(["container", "inspect", &name]);
        if let Ok(bytes) = output(inspect, None).await {
            let rows: Vec<serde_json::Value> = serde_json::from_slice(&bytes)?;
            ensure!(
                rows.len() == 1
                    && rows[0]["Config"]["Labels"]["beale.swarm.container"]
                        == definition.id.to_string()
                    && rows[0]["Image"] == image.image_id,
                "container runtime identity conflict"
            );
        } else {
            let mut create = command(engine);
            create.args([
                "create",
                "--name",
                &name,
                "--label",
                &format!("beale.swarm.container={}", definition.id),
                "--entrypoint",
                if windows {
                    "powershell.exe"
                } else {
                    container_shell
                },
                &image.image_id,
            ]);
            if windows {
                create.args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "while ($true) { Start-Sleep -Seconds 3600 }",
                ]);
            } else {
                create.args(["-c", "while :; do sleep 3600; done"]);
            }
            output(create, None).await?;
        }
        let mut copy = command(engine);
        copy.args([
            "cp",
            &format!("{}{}.", stage.display(), std::path::MAIN_SEPARATOR),
            &format!("{name}:{guest_root}"),
        ]);
        output(copy, None).await?;
        let mut start = command(engine);
        start.args(["start", &name]);
        output(start, None).await?;
        std::fs::write(
            dir.join("platform.json"),
            serde_json::to_vec(&image.platform)?,
        )?;
        Ok(())
    }
    async fn container_launch(
        &self,
        id: &str,
        definition: &Container,
        bootstrap: Bootstrap,
    ) -> Result<()> {
        let name = container_name(id, definition);
        // Everything up to copying the launch file runs before the guest
        // process exists, so a failure here is safe to launch again.
        let staged = async {
            let dir = self.directory(id)?;
            let platform: beale_contracts::runner_package::ImagePlatform =
                serde_json::from_slice(&std::fs::read(dir.join("platform.json"))?)?;
            let file = dir.join("launch.json");
            write_launch(&file, bootstrap, Environment::Container)?;
            let windows = platform.os == GuestOs::Windows;
            let guest_root = guest_directory(id, windows);
            let sep = if windows { "\\" } else { "/" };
            let destination = format!("{guest_root}{sep}launch.json");
            let mut copy = command(engine(definition.engine));
            copy.args([
                "cp",
                &file.to_string_lossy(),
                &format!("{name}:{destination}"),
            ]);
            let copied = output(copy, None).await;
            // The file holds the enrollment token; never leave it behind.
            let removed = std::fs::remove_file(&file);
            copied?;
            removed?;
            Ok::<_, anyhow::Error>((windows, guest_root, sep, destination))
        };
        let (windows, guest_root, sep, destination) = staged
            .await
            .map_err(|error| error.context(super::host::NotStarted))?;
        let mut start = command(engine(definition.engine));
        start.args([
            "exec",
            "--detach",
            &name,
            &format!(
                "{guest_root}{sep}runner{}",
                if windows { ".exe" } else { "" }
            ),
            "--state-dir",
            &format!("{guest_root}{sep}state"),
            "--launch-file",
            &destination,
        ]);
        output(start, None).await?;
        Ok(())
    }
}
fn container_name(id: &str, definition: &Container) -> String {
    if definition.allow_auto_scaling {
        format!("beale-swarm-{id}")
    } else if definition.dockerfile.is_some() {
        let revision = definition.image.rsplit(':').next().unwrap_or_default();
        format!("beale-swarm-container-{}-{revision}", definition.id)
    } else {
        format!("beale-swarm-container-{}", definition.id)
    }
}
fn guest_directory(id: &str, windows: bool) -> String {
    if windows {
        format!("C:\\beale-{id}")
    } else {
        format!("/beale-{id}")
    }
}
impl Launcher for NativeLauncher {
    fn memory<'a>(
        &'a self,
        id: &'a str,
        resource: &'a Resource,
    ) -> BoxFuture<'a, Result<Option<super::memory::Usage>>> {
        Box::pin(async move {
            let sample = async {
                match resource {
                    Resource::Container { definition } => {
                        let mut cmd = command(engine(definition.engine));
                        cmd.args([
                            "stats",
                            "--no-stream",
                            "--format",
                            "{{.MemUsage}}",
                            &container_name(id, definition),
                        ]);
                        let value = output(cmd, None).await?;
                        let value = String::from_utf8(value)?;
                        Ok(
                            memory_bytes(&value).map(|resident_bytes| super::memory::Usage {
                                resident_bytes,
                                startup_bytes: 0,
                            }),
                        )
                    }
                    Resource::Vm { id } => vm_memory(id).await,
                }
            };
            tokio::time::timeout(Duration::from_secs(8), sample)
                .await
                .context("guest memory observation timed out")?
        })
    }
    fn prepare<'a>(&'a self, id: &'a str, resource: &'a Resource) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match resource {
                Resource::Container { definition } => self.container_prepare(id, definition).await,
                Resource::Vm { id: vm } => self.vm_prepare(id, vm).await,
            }
        })
    }
    fn launch<'a>(
        &'a self,
        id: &'a str,
        resource: &'a Resource,
        bootstrap: Bootstrap,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match resource {
                Resource::Container { definition } => {
                    self.container_launch(id, definition, bootstrap).await
                }
                Resource::Vm { id: vm } => self.vm_launch(id, vm, bootstrap).await,
            }
        })
    }
}
// Engine stats expose human-readable memory units even with a Go template.
// Parse only the usage portion; malformed/unavailable statistics are unknown.
pub(super) fn memory_bytes(value: &str) -> Option<u64> {
    let usage = value.split('/').next()?.trim();
    let split = usage.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let (number, unit) = usage.split_at(split);
    let multiplier: u128 = match unit.trim() {
        "B" => 1,
        "kB" | "KB" => 1000,
        "MB" => 1000_u128.pow(2),
        "GB" => 1000_u128.pow(3),
        "TB" => 1000_u128.pow(4),
        "KiB" => 1024,
        "MiB" => 1024_u128.pow(2),
        "GiB" => 1024_u128.pow(3),
        "TiB" => 1024_u128.pow(4),
        _ => return None,
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if fraction.len() > 9 || !fraction.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let scale = 10_u128.pow(fraction.len() as u32);
    let digits = whole
        .parse::<u128>()
        .ok()?
        .checked_mul(scale)?
        .checked_add(if fraction.is_empty() {
            0
        } else {
            fraction.parse().ok()?
        })?;
    u64::try_from(digits.checked_mul(multiplier)?.div_ceil(scale)).ok()
}
#[cfg(windows)]
async fn vm_memory(id: &str) -> Result<Option<super::memory::Usage>> {
    let id = uuid::Uuid::parse_str(
        id.strip_prefix("hyper-v:")
            .context("unsupported VM provider")?,
    )?;
    let shell = PathBuf::from(std::env::var_os("SystemRoot").context("Windows root unavailable")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = command(shell);
    cmd.env("BEALE_VM_ID",id.to_string()).args(["-NoLogo","-NoProfile","-NonInteractive","-Command",r#"$ErrorActionPreference='Stop'; $vm=Get-VM -Id ([Guid]::Parse($env:BEALE_VM_ID)); @{resident_bytes=[UInt64]$vm.MemoryAssigned;startup_bytes=$(if($vm.MemoryAssigned -eq 0){[UInt64]$vm.MemoryStartup}else{0})} | ConvertTo-Json -Compress"#]);
    Ok(Some(serde_json::from_slice(&output(cmd, None).await?)?))
}
#[cfg(target_os = "macos")]
async fn vm_memory(id: &str) -> Result<Option<super::memory::Usage>> {
    use sysinfo::{ProcessExt, System, SystemExt};
    let name = id
        .strip_prefix("tart:")
        .context("unsupported VM provider")?;
    let system = System::new_all();
    let bytes = system
        .processes()
        .values()
        .filter(|p| {
            p.name() == "tart"
                && p.cmd().iter().any(|s| s == "run")
                && p.cmd().iter().any(|s| s == name)
        })
        .map(|p| p.memory())
        .sum::<u64>();
    Ok((bytes > 0).then_some(super::memory::Usage {
        resident_bytes: bytes,
        startup_bytes: 0,
    }))
}
#[cfg(not(any(windows, target_os = "macos")))]
async fn vm_memory(_id: &str) -> Result<Option<super::memory::Usage>> {
    Ok(None)
}
fn engine(engine: ContainerEngine) -> &'static str {
    match engine {
        ContainerEngine::Docker => "docker",
        ContainerEngine::Podman => "podman",
    }
}
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    beale_tools::process::contained_command(program)
}
#[derive(Debug, PartialEq, Eq)]
enum InfrastructureFailure {
    PythonDistribution,
    Other,
}
impl std::fmt::Display for InfrastructureFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PythonDistribution => "Python package unavailable for the selected image",
            Self::Other => "guest infrastructure command failed",
        })
    }
}
impl std::error::Error for InfrastructureFailure {}
fn infrastructure_failure(stderr: &[u8]) -> InfrastructureFailure {
    let output = String::from_utf8_lossy(stderr);
    if output.contains("No matching distribution found for")
        || output.contains("Could not find a version that satisfies the requirement")
    {
        InfrastructureFailure::PythonDistribution
    } else {
        InfrastructureFailure::Other
    }
}
async fn output(command: Command, input: Option<Vec<u8>>) -> Result<Vec<u8>> {
    output_with_timeout(command, input, Duration::from_secs(110)).await
}
async fn output_with_timeout(
    mut command: Command,
    input: Option<Vec<u8>>,
    limit: Duration,
) -> Result<Vec<u8>> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .context("guest infrastructure command could not start")?;
    let mut stdout = child
        .stdout
        .take()
        .context("missing infrastructure stdout")?
        .take(4 * 1024 * 1024 + 1);
    let mut stderr = child
        .stderr
        .take()
        .context("missing infrastructure stderr")?;
    let stdin = child.stdin.take();
    let result = tokio::time::timeout(limit, async {
        let writer = async {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                stdin.write_all(&input).await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let reader = async {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).await?;
            ensure!(
                bytes.len() <= 4 * 1024 * 1024,
                "infrastructure output exceeds limit"
            );
            Ok::<_, anyhow::Error>(bytes)
        };
        let stderr_reader = async {
            let mut tail = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let count = stderr.read(&mut chunk).await?;
                if count == 0 {
                    break;
                }
                tail.extend_from_slice(&chunk[..count]);
                if tail.len() > 32 * 1024 {
                    tail.drain(..tail.len() - 32 * 1024);
                }
            }
            Ok::<_, anyhow::Error>(tail)
        };
        let (_, bytes, stderr) = tokio::try_join!(writer, reader, stderr_reader)?;
        if !child.wait().await?.success() {
            return Err(infrastructure_failure(&stderr).into());
        }
        Ok(bytes)
    })
    .await
    .context("guest infrastructure command timed out")?;
    if result.is_err() {
        let _ = child.kill().await;
    }
    result
}
fn write_launch(path: &Path, bootstrap: Bootstrap, environment: Environment) -> Result<()> {
    let mut data =
        serde_json::to_vec(&serde_json::json!({"bootstrap":bootstrap,"environment":environment}))?;
    data.push(b'\n');
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(&data)?;
    Ok(())
}
fn executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(windows)]
impl NativeLauncher {
    fn vm_command(&self, id: &str, vm: &str, script: &str) -> Result<Command> {
        use base64::Engine;
        let vm_id = uuid::Uuid::parse_str(
            vm.strip_prefix("hyper-v:")
                .context("unsupported VM provider")?,
        )?;
        let guest = beale_providers::CredentialStore::new()?
            .load_vm_guest_credential(vm)?
            .context("save VM guest credentials before harness startup")?;
        let shell =
            PathBuf::from(std::env::var_os("SystemRoot").context("Windows root unavailable")?)
                .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let mut process = command(shell);
        let script =
            format!("{WINDOWS_SESSION}\n{script}\n}} finally {{ Remove-PSSession $session }}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(
            script
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        process.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded,
        ]);
        process
            .env("BEALE_VM_ID", vm_id.to_string())
            .env("BEALE_GUEST_USER", guest.username)
            .env("BEALE_GUEST_PASSWORD", guest.password)
            .env("BEALE_RUNTIME_ID", id);
        Ok(process)
    }
    async fn vm_prepare(&self, id: &str, vm: &str) -> Result<()> {
        let (package, binary) = self.package("x86_64-pc-windows-msvc")?;
        let mut process = self.vm_command(id, vm, WINDOWS_PREPARE)?;
        process
            .env("BEALE_GUEST_BINARY", binary)
            .env("BEALE_GUEST_DIGEST", &package.sha256);
        let bytes = output(process, None).await?;
        let probe: beale_contracts::runner_package::RuntimeProbe = serde_json::from_slice(&bytes)?;
        ensure!(
            probe.os == GuestOs::Windows
                && probe.architecture == beale_contracts::runner::Architecture::X86_64
                && probe.launch_protocol == package.launch_protocol
                && probe.protocol == package.protocol
                && probe.runner_version == package.runner_version
                && probe.powershell,
            "VM runner is incompatible"
        );
        Ok(())
    }
    async fn vm_launch(&self, id: &str, vm: &str, bootstrap: Bootstrap) -> Result<()> {
        // Opening a guest session spawns nothing. Checking it first lets an
        // unreachable guest be launched again instead of leaving an
        // ambiguous startup that is never repeated.
        let file = async {
            output(self.vm_command(id, vm, "")?, None).await?;
            let file = self.directory(id)?.join("launch.json");
            write_launch(&file, bootstrap, Environment::VirtualMachine)?;
            Ok::<_, anyhow::Error>(file)
        }
        .await
        .map_err(|error| error.context(super::host::NotStarted))?;
        let process = self.vm_command(id, vm, WINDOWS_LAUNCH).map(|mut process| {
            process.env("BEALE_GUEST_LAUNCH", &file);
            process
        });
        let result = match process {
            Ok(process) => output(process, None).await,
            Err(error) => Err(error.context(super::host::NotStarted)),
        };
        let _ = std::fs::remove_file(file);
        result?;
        Ok(())
    }
}
#[cfg(windows)]
const WINDOWS_SESSION: &str = r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$credential=[PSCredential]::new($env:BEALE_GUEST_USER,(ConvertTo-SecureString $env:BEALE_GUEST_PASSWORD -AsPlainText -Force))
Remove-Item Env:BEALE_GUEST_USER,Env:BEALE_GUEST_PASSWORD
$vm=Get-VM -Id ([Guid]::Parse($env:BEALE_VM_ID)) -ErrorAction Stop
if ($vm.State -eq 'Off' -or $vm.State -eq 'Saved') { Start-VM -VM $vm | Out-Null }
$deadline=[DateTime]::UtcNow.AddSeconds(90)
do { try { $session=New-PSSession -VMId $vm.Id -Credential $credential -ErrorAction Stop } catch { if ([DateTime]::UtcNow -ge $deadline) {throw};Start-Sleep -Seconds 2 } } until ($session)
try {
$guestRoot=Invoke-Command -Session $session -ArgumentList $env:BEALE_RUNTIME_ID -ScriptBlock {param($id) $p=Join-Path $env:ProgramData ('Beale\Swarm\'+$id);New-Item -ItemType Directory -Force -Path $p | Out-Null;$p}
"#;
#[cfg(windows)]
const WINDOWS_PREPARE: &str = r#"
Copy-Item -LiteralPath $env:BEALE_GUEST_BINARY -Destination ($guestRoot+'\runner.exe') -ToSession $session -Force
Invoke-Command -Session $session -ArgumentList $guestRoot,$env:BEALE_GUEST_DIGEST -ScriptBlock {
 param($root,$digest)
 if ((Get-FileHash -LiteralPath ($root+'\runner.exe') -Algorithm SHA256).Hash.ToLowerInvariant() -ne $digest) {throw 'Guest binary digest mismatch'}
 & ($root+'\runner.exe') --probe
 if ($LASTEXITCODE -ne 0) {throw 'Guest probe failed'}
}
"#;
#[cfg(windows)]
const WINDOWS_LAUNCH: &str = r#"
Copy-Item -LiteralPath $env:BEALE_GUEST_LAUNCH -Destination ($guestRoot+'\launch.json') -ToSession $session -Force
Invoke-Command -Session $session -ArgumentList $guestRoot -ScriptBlock {
 param($root)
 # WMI owns this detached process, so closing PowerShell Direct does not kill it.
 $line='"'+$root+'\runner.exe" --state-dir "'+$root+'\state" --launch-file "'+$root+'\launch.json"'
 $result=Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=$line;CurrentDirectory=$root}
 if ($result.ReturnValue -ne 0) {throw 'Guest process could not start'}
}
"#;

#[cfg(target_os = "macos")]
impl NativeLauncher {
    fn tart_name<'a>(&self, vm: &'a str) -> Result<&'a str> {
        let name = vm
            .strip_prefix("tart:")
            .context("unsupported VM provider")?;
        ensure!(
            beale_contracts::swarm::identifier(name) && !name.starts_with(['-', '.']),
            "invalid Tart VM"
        );
        Ok(name)
    }
    async fn tart(&self, name: &str, script: &str, input: Option<Vec<u8>>) -> Result<Vec<u8>> {
        let mut shell = None;
        for candidate in [
            "/bin/zsh",
            "/usr/bin/zsh",
            "/bin/bash",
            "/usr/bin/bash",
            "/bin/sh",
            "/usr/bin/sh",
        ] {
            let mut check = command("tart");
            check.args(["exec", name, candidate, "-c", "printf beale-shell-ready"]);
            if output(check, None).await.ok().as_deref() == Some(b"beale-shell-ready") {
                shell = Some(candidate);
                break;
            }
        }
        let shell = shell.context("VM guest has no supported command shell")?;
        let mut cmd = command("tart");
        cmd.args(["exec", name, shell, "-c", script]);
        output(cmd, input).await
    }
    async fn vm_prepare(&self, id: &str, vm: &str) -> Result<()> {
        let name = self.tart_name(vm)?;
        let machines = beale_fleet::virtual_machine_inventory().await?;
        let machine = machines
            .iter()
            .find(|m| m.id == vm)
            .context("VM unavailable")?;
        if machine.state != "Running" {
            let mut cmd = command("tart");
            cmd.args(["run", "--no-graphics", name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(false);
            cmd.spawn()?;
        }
        let mut platform = None;
        for _ in 0..40 {
            if let Ok(value) = self.tart(name, "uname -sm", None).await {
                platform = Some(value);
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let platform = String::from_utf8(platform.context("VM guest not ready")?)?;
        let target = match platform.trim() {
            "Darwin arm64" => "aarch64-apple-darwin",
            "Darwin x86_64" => "x86_64-apple-darwin",
            "Linux aarch64" => "aarch64-unknown-linux-musl",
            "Linux x86_64" => "x86_64-unknown-linux-musl",
            _ => anyhow::bail!("unsupported Tart guest"),
        };
        let (package, binary) = self.package(target)?;
        let root = format!("\"$HOME/.beale/swarm/{id}\"");
        self.tart(
            name,
            &format!("umask 077; mkdir -p {root}; cat > {root}/runner; chmod 700 {root}/runner"),
            Some(std::fs::read(binary)?),
        )
        .await?;
        let probe: beale_contracts::runner_package::RuntimeProbe = serde_json::from_slice(
            &self
                .tart(name, &format!("{root}/runner --probe"), None)
                .await?,
        )?;
        let expected =
            beale_contracts::runner_package::platform(target).map_err(anyhow::Error::msg)?;
        ensure!(
            probe.os == expected.os
                && probe.architecture == expected.architecture
                && probe.launch_protocol == package.launch_protocol
                && probe.protocol == package.protocol
                && probe.runner_version == package.runner_version
                && (probe.bash || probe.sh || probe.zsh),
            "VM runner incompatible"
        );
        Ok(())
    }
    async fn vm_launch(&self, id: &str, vm: &str, bootstrap: Bootstrap) -> Result<()> {
        let name = self
            .tart_name(vm)
            .map_err(|error| error.context(super::host::NotStarted))?;
        let root = format!("\"$HOME/.beale/swarm/{id}\"");
        let mut data = serde_json::to_vec(
            &serde_json::json!({"bootstrap":bootstrap,"environment":Environment::VirtualMachine}),
        )
        .map_err(|error| anyhow::Error::from(error).context(super::host::NotStarted))?;
        data.push(b'\n');
        self.tart(name,&format!("umask 077; cat > {root}/launch.json; nohup {root}/runner --state-dir {root}/state --launch-file {root}/launch.json >/dev/null 2>&1 </dev/null &"),Some(data)).await?;
        Ok(())
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
impl NativeLauncher {
    async fn vm_prepare(&self, _id: &str, _vm: &str) -> Result<()> {
        anyhow::bail!("VM provider unavailable on this host")
    }
    async fn vm_launch(&self, _id: &str, _vm: &str, _bootstrap: Bootstrap) -> Result<()> {
        anyhow::bail!("VM provider unavailable on this host")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_build_classifies_unavailable_python_distribution_without_echoing_output() {
        assert_eq!(
            infrastructure_failure(
                b"ERROR: No matching distribution found for example-package==9.9"
            ),
            InfrastructureFailure::PythonDistribution
        );
        assert_eq!(
            infrastructure_failure(b"Example private build output"),
            InfrastructureFailure::Other
        );
    }

    #[test]
    fn dockerfile_revision_gets_a_distinct_container_name() {
        let id = uuid::Uuid::nil();
        let mut definition = Container {
            id,
            name: "Example container".into(),
            engine: beale_contracts::compute::ContainerEngine::Docker,
            host: "local".into(),
            hosts: Vec::new(),
            image: "example.test/research:1".into(),
            dockerfile: None,
            allow_auto_scaling: false,
            max_concurrent_agents: 1,
        };
        let legacy = container_name("worker-example", &definition);
        assert_eq!(legacy, format!("beale-swarm-container-{id}"));
        let first = "FROM example.test/research:1";
        definition.image = beale_contracts::compute::dockerfile_image(id, first);
        definition.dockerfile = Some(first.into());
        let first_name = container_name("worker-example", &definition);
        assert_ne!(first_name, legacy);
        definition.dockerfile = Some("FROM example.test/research:2".into());
        definition.image = beale_contracts::compute::dockerfile_image(
            id,
            definition.dockerfile.as_deref().unwrap(),
        );
        assert_ne!(container_name("worker-example", &definition), first_name);
    }
}
