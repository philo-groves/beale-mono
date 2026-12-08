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
    fn load_package(directory: &Path, target: &str) -> Result<(Package, PathBuf)> {
        ensure!(TARGETS.contains(&target), "unsupported guest platform");
        let manifest = directory.join("manifest.json");
        let metadata = std::fs::symlink_metadata(&manifest)?;
        ensure!(
            metadata.is_file() && metadata.len() <= 65_536,
            "invalid guest manifest"
        );
        let package: Package = serde_json::from_slice(&std::fs::read(manifest)?)?;
        package.validate().map_err(anyhow::Error::msg)?;
        ensure!(package.target == target, "guest package target mismatch");
        let binary = directory.join(&package.filename);
        let metadata = std::fs::symlink_metadata(&binary)?;
        ensure!(
            metadata.is_file() && metadata.len() == package.size,
            "guest binary size mismatch"
        );
        ensure!(
            format!("{:x}", Sha256::digest(std::fs::read(&binary)?)) == package.sha256,
            "guest binary digest mismatch"
        );
        Ok((package, binary))
    }
    fn source_workspace() -> Option<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(4)?;
        (root.join("scripts/package-guest-runner.py").is_file()
            && root.join("apps/beale-guest-runner/Cargo.toml").is_file())
        .then(|| root.to_path_buf())
    }
    fn bundled_packages(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Ok(executable) = std::env::current_exe()
            && let Some(parent) = executable.parent()
        {
            roots.push(parent.join("guest-packages"));
            roots.push(parent.join("resources/guest-packages"));
        }
        if let Some(root) = Self::source_workspace() {
            roots.push(root.join("target/guest-packages"));
        }
        roots
    }
    fn install_package(&self, source: &Path, target: &str) -> Result<()> {
        let (package, binary) = Self::load_package(source, target)?;
        std::fs::create_dir_all(&self.packages)?;
        let nonce = uuid::Uuid::new_v4();
        let staging = self.packages.join(format!(".{target}-{nonce}.stage"));
        let destination = self.packages.join(target);
        let backup = self.packages.join(format!(".{target}-{nonce}.backup"));
        let replaced = destination.exists();
        if replaced {
            ensure!(
                std::fs::symlink_metadata(&destination)?.is_dir(),
                "guest package destination is not a directory"
            );
        }
        std::fs::create_dir(&staging)?;
        let stage_result = (|| -> Result<()> {
            std::fs::copy(binary, staging.join(&package.filename))?;
            std::fs::copy(source.join("manifest.json"), staging.join("manifest.json"))?;
            Self::load_package(&staging, target)?;
            Ok(())
        })();
        if let Err(error) = stage_result {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
        if replaced && let Err(error) = std::fs::rename(&destination, &backup) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error.into());
        }
        if let Err(error) = std::fs::rename(&staging, &destination) {
            if replaced {
                let _ = std::fs::rename(&backup, &destination);
            }
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error.into());
        }
        if replaced {
            let _ = std::fs::remove_dir_all(backup);
        }
        Ok(())
    }
    fn install_available_bundle(
        &self,
        roots: impl IntoIterator<Item = PathBuf>,
        target: &str,
    ) -> Result<bool> {
        for root in roots {
            let source = root.join(target);
            if Self::load_package(&source, target).is_ok() {
                self.install_package(&source, target)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
    async fn build_package(&self, root: &Path, target: &str) -> Result<()> {
        ensure!(TARGETS.contains(&target), "unsupported guest platform");
        let mut build = if cfg!(windows) && target.contains("linux") {
            let mut build = command("wsl.exe");
            build.args([
                "--cd",
                &root.to_string_lossy(),
                "--exec",
                "sh",
                "-lc",
                &format!("python3 scripts/package-guest-runner.py --target {target}"),
            ]);
            build
        } else {
            let mut build = command(if cfg!(windows) { "python" } else { "python3" });
            build.args(["scripts/package-guest-runner.py", "--target", target]);
            build.current_dir(root);
            build
        };
        // The compiled Beale source tree is trusted host code. Research
        // workspaces and target-controlled build files are never package input.
        build.env("BEALE_GUEST_PACKAGE_BUILD", "1");
        output_with_timeout(build, None, Duration::from_secs(15 * 60)).await?;
        Ok(())
    }
    async fn package(&self, target: &str) -> Result<(Package, PathBuf)> {
        let active = self.packages.join(target);
        if let Ok(package) = Self::load_package(&active, target) {
            return Ok(package);
        }
        let lock = self
            .builds
            .lock()
            .map_err(|_| anyhow::anyhow!("package build lock failed"))?
            .entry(format!("runner-package:{target}"))
            .or_default()
            .clone();
        let mut attempt = lock.lock().await;
        if let Ok(package) = Self::load_package(&active, target) {
            return Ok(package);
        }
        if self
            .install_available_bundle(self.bundled_packages(), target)
            .map_err(|error| {
                beale_host_log::error!(
                    "Guest runner package installation failed for {target}: {error:#}"
                );
                SetupError::Package
            })?
        {
            beale_host_log::info!("Installed compatible guest runner package for {target}");
            return Self::load_package(&active, target).map_err(|error| {
                beale_host_log::error!(
                    "Installed guest runner package failed validation for {target}: {error:#}"
                );
                SetupError::Package.into()
            });
        }
        if let Some((at, error)) = attempt.failed
            && at.elapsed() < Duration::from_secs(60)
        {
            return Err(error.into());
        }
        let root = Self::source_workspace().ok_or_else(|| {
            beale_host_log::error!("Guest runner package for {target} is unavailable and no trusted source tree is present");
            SetupError::Package
        })?;
        beale_host_log::info!("Building compatible guest runner package for {target}");
        let result = self.build_package(&root, target).await.and_then(|_| {
            self.install_package(&root.join("target/guest-packages").join(target), target)
        });
        if let Err(error) = result {
            beale_host_log::error!("Guest runner package repair failed for {target}: {error:#}");
            attempt.failed = Some((tokio::time::Instant::now(), SetupError::Package));
            return Err(SetupError::Package.into());
        }
        attempt.failed = None;
        beale_host_log::info!("Installed rebuilt guest runner package for {target}");
        Self::load_package(&active, target).map_err(|error| {
            beale_host_log::error!(
                "Rebuilt guest runner package validation failed for {target}: {error:#}"
            );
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
        let (package, binary) = self.package(target).await?;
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

    async fn container_stopped(&self, id: &str, definition: &Container) -> Result<bool> {
        let name = container_name(id, definition);
        let mut inspect = command(engine(definition.engine));
        inspect.args(["container", "inspect", &name]);
        let data = match output_with_timeout(inspect, None, Duration::from_secs(15)).await {
            Ok(data) => data,
            Err(error) => {
                // If the engine still answers inventory queries, absence of
                // this exact container proves its runner cannot be running.
                let mut list = command(engine(definition.engine));
                list.args(["container", "ls", "--all", "--format", "{{.Names}}"]);
                if let Ok(names) = output_with_timeout(list, None, Duration::from_secs(15)).await {
                    let names = std::str::from_utf8(&names)?;
                    if !names.lines().any(|entry| entry.trim() == name) {
                        return Ok(true);
                    }
                }
                return Err(error);
            }
        };
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&data)?;
        ensure!(
            rows.len() == 1
                && rows[0]["Config"]["Labels"]["beale.swarm.container"]
                    == definition.id.to_string(),
            "container runtime identity conflict"
        );
        let running = rows[0]["State"]["Running"]
            .as_bool()
            .context("container process state unavailable")?;
        if !running {
            return Ok(true);
        }
        // Docker/Podman reads the process table from the owning engine. The
        // guest runner need not be connected or able to answer a socket.
        let platform: beale_contracts::runner_package::ImagePlatform =
            serde_json::from_slice(&std::fs::read(self.root.join(id).join("platform.json"))?)?;
        if platform.os == GuestOs::Windows {
            let mut probe = command(engine(definition.engine));
            probe.args([
                "exec",
                "--env",
                &format!("BEALE_RUNTIME_ID={id}"),
                &name,
                "powershell.exe",
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WINDOWS_CONTAINER_PROCESS_PROBE,
            ]);
            let result = output_with_timeout(probe, None, Duration::from_secs(15)).await?;
            return process_probe_stopped(&result);
        }
        let mut top = command(engine(definition.engine));
        match definition.engine {
            ContainerEngine::Docker => {
                // Docker requires PID in the ps output even when only the
                // command line is needed by the guest liveness check.
                top.args(["top", &name, "-eo", "pid,args"]);
            }
            ContainerEngine::Podman => {
                top.args(["top", &name, "args"]);
            }
        }
        let table = output_with_timeout(top, None, Duration::from_secs(15)).await?;
        Ok(!process_table_contains(
            &table,
            &format!("{}/runner", guest_directory(id, false)),
        )?)
    }
}
fn process_table_contains(table: &[u8], executable: &str) -> Result<bool> {
    let table = std::str::from_utf8(table).context("invalid guest process table")?;
    let mut lines = table.lines();
    let header = lines.next().context("empty guest process table")?.trim();
    let columns = header.split_whitespace().collect::<Vec<_>>();
    let has_pid = match columns.as_slice() {
        [command]
            if command.eq_ignore_ascii_case("COMMAND") || command.eq_ignore_ascii_case("ARGS") =>
        {
            false
        }
        [pid, command]
            if pid.eq_ignore_ascii_case("PID")
                && (command.eq_ignore_ascii_case("COMMAND")
                    || command.eq_ignore_ascii_case("ARGS")) =>
        {
            true
        }
        _ => anyhow::bail!("guest process table has unknown format"),
    };
    let commands = lines.collect::<Vec<_>>();
    ensure!(!commands.is_empty(), "guest process table has no processes");
    for line in commands {
        let command = if has_pid {
            let line = line.trim_start();
            let split = line
                .find(char::is_whitespace)
                .context("guest process row has no command")?;
            let (pid, command) = line.split_at(split);
            ensure!(
                !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()),
                "guest process row has invalid PID"
            );
            command.trim_start()
        } else {
            line.trim()
        };
        if command.contains(executable) {
            return Ok(true);
        }
    }
    Ok(false)
}
#[cfg(any(windows, target_os = "macos", test))]
fn vm_power_off(state: &str) -> bool {
    matches!(state, "Off" | "Off (Critical)")
}
fn process_probe_stopped(result: &[u8]) -> Result<bool> {
    match std::str::from_utf8(result)?.trim() {
        "stopped" => Ok(true),
        "running" => Ok(false),
        _ => anyhow::bail!("guest runner process state unavailable"),
    }
}
const WINDOWS_CONTAINER_PROCESS_PROBE: &str = r#"
$ErrorActionPreference='Stop'
$runner=Join-Path ('C:\beale-'+$env:BEALE_RUNTIME_ID) 'runner.exe'
$processes=@(Get-CimInstance Win32_Process -Filter "Name='runner.exe'" -ErrorAction Stop)
if (@($processes | Where-Object { -not $_.CommandLine }).Count -gt 0) { throw 'Runner process details unavailable' }
if (@($processes | Where-Object { $_.CommandLine.Contains($runner) }).Count -gt 0) { 'running' } else { 'stopped' }
"#;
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
    fn stopped<'a>(&'a self, id: &'a str, resource: &'a Resource) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            match resource {
                Resource::Container { definition } => self.container_stopped(id, definition).await,
                Resource::Vm { id: vm } => self.vm_stopped(id, vm).await,
            }
        })
    }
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
        self.vm_command_with_session(id, vm, script, WINDOWS_SESSION)
    }
    fn vm_command_with_session(
        &self,
        id: &str,
        vm: &str,
        script: &str,
        session: &str,
    ) -> Result<Command> {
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
        let script = format!("{session}\n{script}\n}} finally {{ Remove-PSSession $session }}");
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
    async fn vm_stopped(&self, id: &str, vm: &str) -> Result<bool> {
        let machines = beale_fleet::virtual_machine_inventory()
            .await
            .map_err(|_| anyhow::anyhow!("VM power state unavailable"))?;
        let machine = machines
            .iter()
            .find(|machine| machine.id == vm)
            .context("VM power state unavailable")?;
        if vm_power_off(&machine.state) {
            return Ok(true);
        }
        ensure!(
            machine.state == "Running",
            "VM is not in a definitive running or off state"
        );
        let probe =
            self.vm_command_with_session(id, vm, WINDOWS_PROCESS_PROBE, WINDOWS_OBSERVE_SESSION)?;
        let result = output_with_timeout(probe, None, Duration::from_secs(12)).await?;
        process_probe_stopped(&result)
    }
    async fn vm_prepare(&self, id: &str, vm: &str) -> Result<()> {
        let (package, binary) = self.package("x86_64-pc-windows-msvc").await?;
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
const WINDOWS_OBSERVE_SESSION: &str = r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$credential=[PSCredential]::new($env:BEALE_GUEST_USER,(ConvertTo-SecureString $env:BEALE_GUEST_PASSWORD -AsPlainText -Force))
Remove-Item Env:BEALE_GUEST_USER,Env:BEALE_GUEST_PASSWORD
$vm=Get-VM -Id ([Guid]::Parse($env:BEALE_VM_ID)) -ErrorAction Stop
if ($vm.State -ne 'Running') { throw 'VM is not running' }
$session=New-PSSession -VMId $vm.Id -Credential $credential -ErrorAction Stop
try {
"#;
#[cfg(windows)]
const WINDOWS_PROCESS_PROBE: &str = r#"
$running=Invoke-Command -Session $session -ArgumentList $env:BEALE_RUNTIME_ID -ScriptBlock {
 param($id)
 $runner=Join-Path (Join-Path $env:ProgramData ('Beale\Swarm\'+$id)) 'runner.exe'
 $processes=@(Get-CimInstance Win32_Process -Filter "Name='runner.exe'" -ErrorAction Stop)
 if (@($processes | Where-Object { -not $_.CommandLine }).Count -gt 0) { throw 'Runner process details unavailable' }
 @($processes | Where-Object { $_.CommandLine.Contains($runner) }).Count -gt 0
}
if ($running) { 'running' } else { 'stopped' }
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
    async fn vm_stopped(&self, id: &str, vm: &str) -> Result<bool> {
        let name = self.tart_name(vm)?;
        let machines = beale_fleet::virtual_machine_inventory()
            .await
            .map_err(|_| anyhow::anyhow!("VM power state unavailable"))?;
        let machine = machines
            .iter()
            .find(|machine| machine.id == vm)
            .context("VM power state unavailable")?;
        if vm_power_off(&machine.state) {
            return Ok(true);
        }
        ensure!(
            machine.state == "Running",
            "VM is not in a definitive running or off state"
        );
        let mut probe = command("tart");
        probe.args(["exec", name, "/bin/sh", "-c", "ps -axo command"]);
        let table = output_with_timeout(probe, None, Duration::from_secs(12)).await?;
        Ok(!process_table_contains(
            &table,
            &format!(".beale/swarm/{id}/runner"),
        )?)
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
        let (package, binary) = self.package(target).await?;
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
    async fn vm_stopped(&self, _id: &str, _vm: &str) -> Result<bool> {
        Ok(false)
    }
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
    fn process_table_requires_a_known_format_and_exact_runtime_path() {
        let table = b"COMMAND\n/bin/sh -c while true\n/beale-example/runner --state-dir /beale-example/state\n";
        assert!(process_table_contains(table, "/beale-example/runner").unwrap());
        assert!(!process_table_contains(table, "/beale-other/runner").unwrap());
        let docker = b"PID   COMMAND\n21    /bin/sh -c while true\n42    /beale-example/runner --state-dir /beale-example/state\n";
        assert!(process_table_contains(docker, "/beale-example/runner").unwrap());
        assert!(!process_table_contains(docker, "/beale-other/runner").unwrap());
        assert!(
            process_table_contains(
                b"PID COMMAND\ninvalid /beale-example/runner\n",
                "/beale-example/runner"
            )
            .is_err()
        );
        assert!(process_table_contains(b"unknown\nrunner\n", "runner").is_err());
        assert!(process_table_contains(b"COMMAND\n", "runner").is_err());
    }

    #[test]
    fn only_powered_off_vms_prove_guest_termination() {
        assert!(vm_power_off("Off"));
        assert!(vm_power_off("Off (Critical)"));
        for state in ["Running", "Saved", "Paused", "Stopping", "Unknown"] {
            assert!(!vm_power_off(state));
        }
    }

    #[test]
    fn guest_process_probe_requires_an_explicit_state() {
        assert!(process_probe_stopped(b"stopped\r\n").unwrap());
        assert!(!process_probe_stopped(b"running\r\n").unwrap());
        assert!(process_probe_stopped(b"unknown\r\n").is_err());
        assert!(process_probe_stopped(b"").is_err());
    }

    struct TempPackageRoot(PathBuf);
    impl TempPackageRoot {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "beale-runner-package-example-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for TempPackageRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn invalid_active_package_is_replaced_from_verified_bundle() {
        let temp = TempPackageRoot::new();
        let target = "x86_64-unknown-linux-musl";
        let bundle = temp.0.join("bundled").join(target);
        std::fs::create_dir_all(&bundle).unwrap();
        let bytes = b"synthetic guest runner";
        let filename = format!(
            "beale-guest-runner-{}-{target}",
            beale_contracts::runner_package::RUNNER_VERSION
        );
        let package = Package {
            launch_protocol: beale_contracts::runner_package::LAUNCH_PROTOCOL,
            runner_version: beale_contracts::runner_package::RUNNER_VERSION.into(),
            protocol: beale_contracts::runner::VERSION,
            target: target.into(),
            filename: filename.clone(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
            size: bytes.len() as u64,
        };
        std::fs::write(bundle.join(&filename), bytes).unwrap();
        std::fs::write(
            bundle.join("manifest.json"),
            serde_json::to_vec(&package).unwrap(),
        )
        .unwrap();
        let active = temp.0.join("host/guest-packages").join(target);
        std::fs::create_dir_all(&active).unwrap();
        std::fs::write(active.join("manifest.json"), b"{}").unwrap();
        let launcher = NativeLauncher {
            root: temp.0.join("host/swarm-guests"),
            packages: temp.0.join("host/guest-packages"),
            builds: Mutex::new(HashMap::new()),
        };
        assert!(
            launcher
                .install_available_bundle(vec![temp.0.join("bundled")], target)
                .unwrap()
        );
        assert_eq!(
            NativeLauncher::load_package(&active, target).unwrap().0,
            package
        );
        std::fs::write(bundle.join(&filename), b"tampered").unwrap();
        assert!(
            !launcher
                .install_available_bundle(vec![temp.0.join("bundled")], target)
                .unwrap()
        );
        assert_eq!(
            NativeLauncher::load_package(&active, target).unwrap().0,
            package
        );
    }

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
