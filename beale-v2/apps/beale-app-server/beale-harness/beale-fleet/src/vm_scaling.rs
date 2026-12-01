//! Per-agent Hyper-V copies. Guest credentials remain on the owning host.

use anyhow::{Context, Result, ensure};
use base64::Engine;
use beale_providers::CredentialStore;
use beale_storage::{HostDatabase, rusqlite::OptionalExtension};
use beale_tools::{CommandOutput, process::contained_command};
use std::{path::PathBuf, sync::OnceLock};

static CLONE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn powershell() -> Result<PathBuf> {
    let root = std::env::var_os("SystemRoot").context("Windows root unavailable")?;
    let path = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    ensure!(path.is_file(), "Windows PowerShell unavailable");
    Ok(path)
}

fn encoded(script: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
}

const CLONE_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$source = Get-VM -Id ([Guid]::Parse($env:BEALE_VM_SOURCE)) -ErrorAction Stop
$root = $env:BEALE_VM_CLONE_ROOT
$export = Join-Path $root 'export'
Export-VM -VM $source -Path $export -ErrorAction Stop
$configs = @(Get-ChildItem -LiteralPath $export -Recurse -Filter "$($source.VMId).vmcx" -File)
if ($configs.Count -ne 1) { throw 'Expected one exported VM configuration' }
$clone = Import-VM -Path $configs[0].FullName -Copy -GenerateNewId -VirtualMachinePath (Join-Path $root 'vm') -VhdDestinationPath (Join-Path $root 'vhd') -ErrorAction Stop
[System.IO.File]::WriteAllText((Join-Path $root 'clone-id'), $clone.VMId.ToString())
Rename-VM -VM $clone -NewName $env:BEALE_VM_CLONE_NAME -ErrorAction Stop
Start-VM -VM $clone -ErrorAction Stop
[Console]::WriteLine($clone.VMId.ToString())
"#;

const GUEST_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$password = ConvertTo-SecureString $env:BEALE_VM_GUEST_PASSWORD -AsPlainText -Force
$credential = [System.Management.Automation.PSCredential]::new($env:BEALE_VM_GUEST_USERNAME, $password)
$command = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($env:BEALE_VM_GUEST_COMMAND))
$vm = [Guid]::Parse($env:BEALE_VM_CLONE_ID)
Remove-Item Env:BEALE_VM_GUEST_PASSWORD,Env:BEALE_VM_GUEST_USERNAME,Env:BEALE_VM_GUEST_COMMAND -ErrorAction SilentlyContinue
Invoke-Command -VMId $vm -Credential $credential -ScriptBlock ([ScriptBlock]::Create($command)) -ErrorAction Stop
if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }
"#;

const CLEANUP_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$vm = if ($env:BEALE_VM_CLONE_ID) { Get-VM -Id ([Guid]::Parse($env:BEALE_VM_CLONE_ID)) -ErrorAction SilentlyContinue } else { Get-VM -Name $env:BEALE_VM_CLONE_NAME -ErrorAction SilentlyContinue }
if ($null -ne $vm) {
    if ($env:BEALE_VM_CLONE_ID -and $vm.VMId.ToString() -ne $env:BEALE_VM_CLONE_ID) { throw 'VM identity changed' }
    if ($vm.State.ToString() -ne 'Off') { Stop-VM -VM $vm -TurnOff -Force -Confirm:$false -ErrorAction Stop }
    Remove-VM -VM $vm -Force -ErrorAction Stop
}
"#;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_millis()).ok())
        .unwrap_or(0)
}

fn clone_key(source: &str, session: &str, agent: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for part in [source, session, agent] {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    format!("{:x}", digest.finalize())
}

async fn ensure_clone(
    db: &HostDatabase,
    credentials: &CredentialStore,
    source: &str,
    session: &str,
    agent: &str,
    workspace: &std::path::Path,
) -> Result<String> {
    let _lock = CLONE_LOCK.get_or_init(Default::default).lock().await;
    let key = clone_key(source, session, agent);
    let existing: Option<(String, Option<String>)> = db
        .with_connection(|connection| {
            connection
                .query_row(
                    "SELECT state, clone_vm_id FROM fleet_vm_clones WHERE clone_key=?1",
                    [&key],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(Into::into)
        })
        .map_err(|_| anyhow::anyhow!("VM clone state unavailable"))?;
    if let Some((state, id)) = existing {
        ensure!(state == "ready", "VM clone requires host recovery");
        return id.context("VM clone identity missing");
    }
    let source_uuid = source
        .strip_prefix("hyper-v:")
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .context("invalid source VM")?;
    let clone_uuid = uuid::Uuid::new_v4();
    let clone_name = format!("beale-{clone_uuid}");
    let root = credentials
        .root()
        .join("vm-clones")
        .join(clone_uuid.to_string());
    db.with_connection(|connection| {
        connection.execute(
            "INSERT INTO fleet_vm_clones(clone_key,source_vm_id,session_id,agent_id,clone_name,clone_vm_id,last_used_ms,state) VALUES(?1,?2,?3,?4,?5,NULL,?6,'preparing')",
            beale_storage::rusqlite::params![key, source, session, agent, clone_name, now_ms()],
        )?;
        Ok(())
    })?;
    std::fs::create_dir_all(&root)?;
    let mut process = contained_command(powershell()?);
    process.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &encoded(CLONE_SCRIPT),
    ]);
    process.env("BEALE_VM_SOURCE", source_uuid.to_string());
    process.env("BEALE_VM_CLONE_ROOT", &root);
    process.env("BEALE_VM_CLONE_NAME", &clone_name);
    let output = beale_tools::run_contained_process(process, workspace, 600)
        .await
        .map_err(|_| {
            anyhow::anyhow!("VM export or import did not finish; inspect retained host state")
        })?;
    ensure!(
        output.success,
        "VM export or import failed; inspect retained host state"
    );
    let clone_id = uuid::Uuid::parse_str(output.stdout.trim())
        .context("VM clone returned an invalid identity")?
        .to_string();
    db.with_connection(|connection| {
        connection.execute(
            "UPDATE fleet_vm_clones SET clone_vm_id=?2,state='ready',last_used_ms=?3 WHERE clone_key=?1 AND state='preparing'",
            beale_storage::rusqlite::params![key, clone_id, now_ms()],
        )?;
        Ok(())
    })?;
    Ok(clone_id)
}

pub(crate) async fn run_command(
    db: &HostDatabase,
    source: &str,
    session: &str,
    agent: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout_seconds: u64,
) -> Result<CommandOutput> {
    let credentials =
        CredentialStore::new().map_err(|_| anyhow::anyhow!("VM guest credentials unavailable"))?;
    let guest = credentials
        .load_vm_guest_credential(source)
        .map_err(|_| anyhow::anyhow!("VM guest credentials unavailable"))?
        .context("VM guest credentials are not configured")?;
    let clone_id = ensure_clone(db, &credentials, source, session, agent, workspace)
        .await
        .map_err(|_| anyhow::anyhow!("VM clone unavailable; inspect app-server retained state"))?;
    db.with_connection(|connection| {
        connection.execute(
            "UPDATE fleet_vm_clones SET last_used_ms=?2 WHERE clone_key=?1 AND state='ready'",
            beale_storage::rusqlite::params![clone_key(source, session, agent), now_ms()],
        )?;
        Ok(())
    })
    .map_err(|_| anyhow::anyhow!("VM clone state unavailable"))?;
    let mut process = contained_command(powershell()?);
    process.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &encoded(GUEST_SCRIPT),
    ]);
    process.env("BEALE_VM_CLONE_ID", clone_id);
    process.env("BEALE_VM_GUEST_USERNAME", guest.username);
    process.env("BEALE_VM_GUEST_PASSWORD", guest.password);
    process.env(
        "BEALE_VM_GUEST_COMMAND",
        encoded(&beale_tools::powershell_script(command)),
    );
    beale_tools::run_contained_process(process, workspace, timeout_seconds)
        .await
        .map_err(|_| anyhow::anyhow!("VM guest command unavailable"))
}

async fn cleanup_stale(db: &HostDatabase, credentials: &CredentialStore) -> Result<()> {
    let threshold = now_ms().saturating_sub(24 * 60 * 60 * 1000);
    let stale: Vec<(String, String, Option<String>)> = db.with_connection(|connection| {
        let mut statement = connection.prepare(
            "SELECT clone_key,clone_name,clone_vm_id FROM fleet_vm_clones WHERE source_vm_id LIKE 'hyper-v:%' AND (last_used_ms<?1 OR state='cleanup_pending')",
        )?;
        let rows = statement.query_map([threshold], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<beale_storage::rusqlite::Result<Vec<_>>>().map_err(Into::into)
    })?;
    for (key, name, id) in stale {
        let Some(clone_uuid) = name
            .strip_prefix("beale-")
            .and_then(|value| uuid::Uuid::parse_str(value).ok())
        else {
            continue;
        };
        db.with_connection(|connection| {
            connection.execute(
                "UPDATE fleet_vm_clones SET state='cleanup_pending' WHERE clone_key=?1",
                [&key],
            )?;
            Ok(())
        })?;
        let base = credentials.root().join("vm-clones");
        let target = base.join(clone_uuid.to_string());
        let recovered_id = id.or_else(|| {
            let raw = std::fs::read_to_string(target.join("clone-id")).ok()?;
            Some(uuid::Uuid::parse_str(raw.trim()).ok()?.to_string())
        });
        let mut process = contained_command(powershell()?);
        process.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded(CLEANUP_SCRIPT),
        ]);
        process.env("BEALE_VM_CLONE_NAME", &name);
        process.env("BEALE_VM_CLONE_ID", recovered_id.unwrap_or_default());
        let output = beale_tools::run_contained_process(process, credentials.root(), 120).await;
        if !output.is_ok_and(|output| output.success) {
            continue;
        }
        if target.exists() {
            let resolved_base = std::fs::canonicalize(&base)?;
            let resolved_target = std::fs::canonicalize(&target)?;
            ensure!(
                resolved_target.parent() == Some(resolved_base.as_path()),
                "VM clone path escaped managed root"
            );
            std::fs::remove_dir_all(&resolved_target)?;
        }
        db.with_connection(|connection| {
            connection.execute(
                "DELETE FROM fleet_vm_clones WHERE clone_key=?1 AND state='cleanup_pending'",
                [&key],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

pub fn start_maintenance(db: HostDatabase) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Ok(credentials) = CredentialStore::new() {
                if let Err(error) = cleanup_stale(&db, &credentials).await {
                    beale_host_log::error!("VM clone cleanup remains pending: {error:#}");
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_keys_separate_agents_and_sessions() {
        assert_ne!(
            clone_key("source", "session-a", "agent"),
            clone_key("source", "session-b", "agent")
        );
        assert_ne!(
            clone_key("source", "session-a", "agent"),
            clone_key("source", "session-a", "other")
        );
        assert!(!GUEST_SCRIPT.contains("StrictHostKeyChecking no"));
    }
}
