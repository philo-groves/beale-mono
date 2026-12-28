//! Execution in running, operator-managed Hyper-V and Tart guests.

#[cfg(any(windows, target_os = "macos", test))]
use anyhow::ensure;
use anyhow::{Result, bail};
use beale_contracts::v1::FleetVirtualMachine;
use beale_storage::HostDatabase;
use beale_tools::CommandOutput;

use crate::{FleetStore, VirtualMachineSettings, virtual_machines};

// Windows OpenSSH may launch the remote command through cmd.exe (8191 chars).
#[cfg(windows)]
const MAX_ENCODED_COMMAND_CHARS: usize = 7_000;

#[cfg(any(windows, test))]
fn ssh_alias(machine: &str) -> Result<String> {
    let id = machine
        .strip_prefix("hyper-v:")
        .ok_or_else(|| anyhow::anyhow!("invalid Hive machine ID"))?;
    let uuid = uuid::Uuid::parse_str(id).map_err(|_| anyhow::anyhow!("invalid Hive machine ID"))?;
    ensure!(
        machine == format!("hyper-v:{uuid}"),
        "invalid Hive machine ID"
    );
    Ok(format!("beale-hyper-v-{uuid}"))
}

#[cfg(any(windows, test))]
fn encoded_powershell_command(command: &str) -> String {
    use base64::Engine;
    let script = beale_tools::powershell_script(command);
    let utf16 = script
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    base64::engine::general_purpose::STANDARD.encode(utf16)
}

fn permitted(
    machine: &FleetVirtualMachine,
    settings: &VirtualMachineSettings,
    workspace_id: &str,
) -> bool {
    matches!(machine.provider.as_str(), "Hyper-V" | "Tart")
        && machine.state == "Running"
        && settings.enabled
        && settings.registered
        && (settings.all_workspaces || settings.workspace_ids.iter().any(|id| id == workspace_id))
}

/// Lists approved VMs for this workspace, without guest connection details.
pub async fn machine_prompt_note(db: &HostDatabase, workspace_id: &str) -> Result<Option<String>> {
    let Ok(inventory) = virtual_machines::inventory().await else {
        return Ok(None);
    };
    let mut lines = Vec::new();
    for machine in inventory {
        let settings = db.virtual_machine_settings(&machine.id)?;
        if permitted(&machine, &settings, workspace_id) {
            lines.push(format!(
                "- {} (machine: `{}`)",
                serde_json::to_string(&machine.name)?,
                machine.id
            ));
        }
    }
    if lines.is_empty() {
        return Ok(None);
    }
    let note = if cfg!(windows) {
        "Approved Hyper-V guests for this workspace. Use the optional `machine` argument of `powershell` with a listed ID. Guests use saved PowerShell Direct credentials or operator-configured OpenSSH. VMs are started and managed by the operator."
    } else {
        "Approved Tart guests for this workspace. Use the optional `machine` argument of `zsh` with a listed ID. Tart Guest Agent executes guest commands. VMs are started and managed by the operator."
    };
    Ok(Some(format!(
        "{note}\n{}\nOmit `machine` for host execution. Host workspace files are not automatically present in guests.",
        lines.join("\n")
    )))
}

/// Rechecks discovery, state, registration, and workspace scope on every call.
#[cfg(windows)]
pub async fn run_machine_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout_seconds: u64,
) -> Result<CommandOutput> {
    run_windows_command(
        db,
        workspace_id,
        machine_id,
        command,
        workspace,
        timeout_seconds,
        false,
    )
    .await
}

#[cfg(windows)]
pub(crate) async fn run_machine_inspection_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
) -> Result<CommandOutput> {
    run_windows_command(db, workspace_id, machine_id, command, workspace, 15, true).await
}

#[cfg(windows)]
async fn run_windows_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout_seconds: u64,
    inspection: bool,
) -> Result<CommandOutput> {
    use beale_tools::process::contained_command;
    use std::path::PathBuf;

    ensure!(
        !command.trim().is_empty() && command.len() <= beale_tools::MAX_COMMAND_BYTES,
        "invalid command"
    );
    ensure!(
        (1..=beale_tools::MAX_COMMAND_TIMEOUT_SECONDS).contains(&timeout_seconds),
        "invalid command timeout_seconds"
    );
    let inventory = virtual_machines::inventory()
        .await
        .map_err(|_| anyhow::anyhow!("Hive VM inventory unavailable"))?;
    let machine = inventory
        .iter()
        .find(|machine| machine.id == machine_id)
        .ok_or_else(|| anyhow::anyhow!("Hive machine is not available"))?;
    let settings = db
        .virtual_machine_settings(machine_id)
        .map_err(|_| anyhow::anyhow!("Hive VM settings unavailable"))?;
    ensure!(
        permitted(machine, &settings, workspace_id),
        "Hive machine is not running or allowed in this workspace"
    );
    let credentials = beale_providers::CredentialStore::new()
        .map_err(|_| anyhow::anyhow!("VM guest credentials unavailable"))?;
    let guest = credentials
        .load_vm_guest_credential(machine_id)
        .map_err(|_| anyhow::anyhow!("VM guest credentials unavailable"))?;
    if let Some(guest) = guest {
        if inspection {
            return crate::hyperv_execution::run_inspection(
                machine_id,
                &guest,
                command,
                workspace,
                timeout_seconds,
            )
            .await;
        }
        return crate::hyperv_execution::run_command(
            machine_id,
            &guest,
            command,
            workspace,
            timeout_seconds,
        )
        .await;
    }
    let alias = ssh_alias(machine_id)?;

    let system_root = std::env::var_os("SystemRoot")
        .ok_or_else(|| anyhow::anyhow!("Windows system root unavailable"))?;
    let ssh = PathBuf::from(system_root).join("System32/OpenSSH/ssh.exe");
    ensure!(ssh.is_file(), "Windows OpenSSH client unavailable");
    let encoded = encoded_powershell_command(command);
    ensure!(
        encoded.len() <= MAX_ENCODED_COMMAND_CHARS,
        "Hive guest command is too long"
    );
    let mut process = contained_command(ssh);
    process.args([
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "PasswordAuthentication=no",
        "-o",
        "KbdInteractiveAuthentication=no",
        "-o",
        "PreferredAuthentications=publickey",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ConnectTimeout=10",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ForwardAgent=no",
        "-o",
        "PermitLocalCommand=no",
        &alias,
        &format!("powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}"),
    ]);
    let result = if inspection {
        beale_tools::run_inspection_process(process, workspace, timeout_seconds).await?
    } else {
        beale_tools::run_contained_process(process, workspace, timeout_seconds).await?
    };
    // SSH transport errors can include private host configuration paths or endpoints.
    if result.exit_code == Some(255) {
        bail!("Hive machine SSH connection unavailable");
    }
    Ok(result)
}

#[cfg(target_os = "macos")]
async fn tart_shell(name: &str, workspace: &std::path::Path, login: bool) -> Result<&'static str> {
    for candidate in [
        "/bin/zsh",
        "/usr/bin/zsh",
        "/bin/bash",
        "/usr/bin/bash",
        "/bin/sh",
        "/usr/bin/sh",
    ] {
        let mut process = beale_tools::process::contained_command("tart");
        process.args([
            "exec",
            name,
            candidate,
            if login { "-c" } else { "-fc" },
            "printf beale-shell-ready",
        ]);
        let output = if login {
            beale_tools::run_contained_process(process, workspace, 5).await
        } else {
            beale_tools::run_inspection_process(process, workspace, 5).await
        };
        if let Ok(output) = output
            && output.success
            && output.stdout == "beale-shell-ready"
        {
            return Ok(candidate);
        }
    }
    bail!("Tart guest has no supported command shell")
}

#[cfg(target_os = "macos")]
pub async fn run_machine_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout_seconds: u64,
) -> Result<CommandOutput> {
    run_tart_command(
        db,
        workspace_id,
        machine_id,
        command,
        workspace,
        timeout_seconds,
        true,
    )
    .await
}

#[cfg(target_os = "macos")]
pub(crate) async fn run_machine_inspection_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
) -> Result<CommandOutput> {
    run_tart_command(db, workspace_id, machine_id, command, workspace, 15, false).await
}

#[cfg(target_os = "macos")]
async fn run_tart_command(
    db: &HostDatabase,
    workspace_id: &str,
    machine_id: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout_seconds: u64,
    login: bool,
) -> Result<CommandOutput> {
    ensure!(
        !command.trim().is_empty() && command.len() <= beale_tools::MAX_COMMAND_BYTES,
        "invalid command"
    );
    ensure!(
        (1..=beale_tools::MAX_COMMAND_TIMEOUT_SECONDS).contains(&timeout_seconds),
        "invalid timeout_seconds"
    );
    let inventory = virtual_machines::inventory()
        .await
        .map_err(|_| anyhow::anyhow!("Hive VM inventory unavailable"))?;
    let machine = inventory
        .iter()
        .find(|machine| machine.id == machine_id)
        .ok_or_else(|| anyhow::anyhow!("Hive machine is not available"))?;
    let settings = db
        .virtual_machine_settings(machine_id)
        .map_err(|_| anyhow::anyhow!("Hive VM settings unavailable"))?;
    ensure!(
        permitted(machine, &settings, workspace_id),
        "Hive machine is not running or allowed in this workspace"
    );
    let name = machine_id
        .strip_prefix("tart:")
        .ok_or_else(|| anyhow::anyhow!("invalid Tart machine"))?;
    ensure!(
        virtual_machines::valid_tart_name(name),
        "invalid Tart machine"
    );
    let shell = tart_shell(name, workspace, login).await?;
    let mut process = beale_tools::process::contained_command("tart");
    process.args([
        "exec",
        name,
        shell,
        if login { "-lc" } else { "-fc" },
        command,
    ]);
    let result = if login {
        beale_tools::run_contained_process(process, workspace, timeout_seconds).await
    } else {
        beale_tools::run_inspection_process(process, workspace, timeout_seconds).await
    };
    result.map_err(|_| {
        anyhow::anyhow!("Tart guest command failed or timed out; the command was not retried")
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
pub async fn run_machine_command(
    _db: &HostDatabase,
    _workspace_id: &str,
    _machine_id: &str,
    _command: &str,
    _workspace: &std::path::Path,
    _timeout_seconds: u64,
) -> Result<CommandOutput> {
    bail!("Hyper-V guest execution is available only on Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_is_derived_only_from_canonical_hyper_v_ids() {
        assert_eq!(
            ssh_alias("hyper-v:00000000-0000-4000-8000-000000000001").unwrap(),
            "beale-hyper-v-00000000-0000-4000-8000-000000000001"
        );
        for id in [
            "local",
            "hyper-v:bad",
            "hyper-v:{00000000-0000-4000-8000-000000000001}",
        ] {
            assert!(ssh_alias(id).is_err());
        }
    }

    #[test]
    fn execution_requires_registration_enabled_state_and_workspace_scope() {
        let machine = FleetVirtualMachine {
            id: "hyper-v:00000000-0000-4000-8000-000000000001".to_owned(),
            name: "Example VM".to_owned(),
            provider: "Hyper-V".to_owned(),
            state: "Running".to_owned(),
            max_concurrent_agents: 1,
            generation: 2,
            enabled: true,
            all_workspaces: true,
            workspace_ids: Vec::new(),
            registered: false,
            used_for_discovery: true,
            used_for_validation: true,
        };
        let workspace_id = uuid::Uuid::nil().to_string();
        let mut settings = VirtualMachineSettings::default();
        assert!(!permitted(&machine, &settings, &workspace_id));
        settings.registered = true;
        assert!(permitted(&machine, &settings, &workspace_id));
        settings.all_workspaces = false;
        assert!(!permitted(&machine, &settings, &workspace_id));
        settings.workspace_ids.push(workspace_id.clone());
        assert!(permitted(&machine, &settings, &workspace_id));
        settings.enabled = false;
        assert!(!permitted(&machine, &settings, &workspace_id));
        settings.enabled = true;
        let mut off = machine.clone();
        off.state = "Off".to_owned();
        assert!(!permitted(&off, &settings, &workspace_id));
        off.state = "Saved".to_owned();
        assert!(!permitted(&off, &settings, &workspace_id));
        settings.registered = false;
        assert!(!permitted(&off, &settings, &workspace_id));
    }

    #[test]
    fn remote_command_is_encoded_as_utf16_powershell_without_shell_metacharacters() {
        use base64::Engine;
        let encoded = encoded_powershell_command("Write-Output 'example; Ω'");
        assert!(
            encoded
                .chars()
                .all(|character| character.is_ascii_alphanumeric()
                    || matches!(character, '+' | '/' | '='))
        );
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        let script = String::from_utf16(&units).unwrap();
        assert!(script.contains("Write-Output 'example; Ω'"));
        assert!(script.contains("$ErrorActionPreference = 'Stop'"));
    }
}
