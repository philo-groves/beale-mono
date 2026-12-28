//! PowerShell Direct execution in an existing, operator-managed Hyper-V guest.
use anyhow::{Context, Result, ensure};
use base64::Engine;
use beale_providers::VmGuestCredential;
use beale_tools::{CommandOutput, process::contained_command};
use std::path::{Path, PathBuf};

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

const GUEST_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$password = ConvertTo-SecureString $env:BEALE_VM_GUEST_PASSWORD -AsPlainText -Force
$credential = [System.Management.Automation.PSCredential]::new($env:BEALE_VM_GUEST_USERNAME, $password)
$command = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($env:BEALE_VM_GUEST_COMMAND))
$vm = [Guid]::Parse($env:BEALE_VM_ID)
Remove-Item Env:BEALE_VM_GUEST_PASSWORD,Env:BEALE_VM_GUEST_USERNAME,Env:BEALE_VM_GUEST_COMMAND -ErrorAction SilentlyContinue
Invoke-Command -VMId $vm -Credential $credential -ScriptBlock ([ScriptBlock]::Create($command)) -ErrorAction Stop
if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }
"#;

fn guest_process(
    machine: &str,
    guest: &VmGuestCredential,
    command: &str,
) -> Result<tokio::process::Command> {
    let id = machine
        .strip_prefix("hyper-v:")
        .context("invalid Hyper-V machine")?;
    let uuid = uuid::Uuid::parse_str(id).context("invalid Hyper-V machine")?;
    ensure!(
        machine == format!("hyper-v:{uuid}"),
        "invalid Hyper-V machine"
    );
    let mut process = contained_command(powershell()?);
    process.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &encoded(GUEST_SCRIPT),
    ]);
    process.env("BEALE_VM_ID", id);
    process.env("BEALE_VM_GUEST_USERNAME", &guest.username);
    process.env("BEALE_VM_GUEST_PASSWORD", &guest.password);
    process.env(
        "BEALE_VM_GUEST_COMMAND",
        encoded(&beale_tools::powershell_script(command)),
    );
    Ok(process)
}

pub(crate) async fn run_command(
    machine: &str,
    guest: &VmGuestCredential,
    command: &str,
    workspace: &Path,
    timeout: u64,
) -> Result<CommandOutput> {
    let process = guest_process(machine, guest, command)?;
    beale_tools::run_contained_process(process, workspace, timeout)
        .await
        .map_err(|_| {
            anyhow::anyhow!("VM guest command failed or timed out; the command was not retried")
        })
}

pub(crate) async fn run_inspection(
    machine: &str,
    guest: &VmGuestCredential,
    command: &str,
    workspace: &Path,
    timeout: u64,
) -> Result<CommandOutput> {
    let process = guest_process(machine, guest, command)?;
    beale_tools::run_inspection_process(process, workspace, timeout)
        .await
        .map_err(|_| anyhow::anyhow!("VM source inspection failed or timed out"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_execution_targets_registered_identity_and_keeps_credentials_out_of_arguments() {
        let guest = VmGuestCredential {
            username: "ExampleUser".into(),
            password: "example-secret".into(),
        };
        let process = guest_process(
            "hyper-v:00000000-0000-4000-8000-000000000001",
            &guest,
            "Write-Output 'example'",
        )
        .unwrap();
        let process = process.as_std();
        let args = process
            .get_args()
            .map(|value| value.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!args.contains(&guest.username));
        assert!(!args.contains(&guest.password));
        let id = process
            .get_envs()
            .find(|(key, _)| *key == "BEALE_VM_ID")
            .unwrap()
            .1
            .unwrap();
        assert_eq!(id, "00000000-0000-4000-8000-000000000001");
        assert!(guest_process("hyper-v:bad", &guest, "example").is_err());
        assert!(guest_process("tart:example-vm", &guest, "example").is_err());
    }
}
