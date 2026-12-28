//! Fixed read-only helpers for explicitly selected operator-managed VMs.
use anyhow::Result;
#[cfg(any(windows, target_os = "macos", test))]
use anyhow::ensure;
#[cfg(any(windows, target_os = "macos", test))]
use base64::{Engine, engine::general_purpose::STANDARD};
use std::path::Path;

#[cfg(any(windows, target_os = "macos", test))]
const MAX_VM_SOURCE_BYTES: usize = 4 * 1024 * 1024;

#[cfg(any(windows, target_os = "macos", test))]
fn source_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && path.len() <= 4096 && !path.chars().any(char::is_control),
        "invalid VM source path"
    );
    let extension = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        [
            "py", "ps1", "psm1", "sh", "bash", "zsh", "fish", "js", "mjs", "cjs", "ts", "rb", "pl",
            "lua"
        ]
        .contains(&extension.as_str()),
        "VM inspection requires a script source file"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn powershell_read(path: &str) -> String {
    let encoded = STANDARD.encode(path.as_bytes());
    format!(
        r#"
$ErrorActionPreference = 'Stop'
$p = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'))
$p = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($p)
$item = Get-Item -LiteralPath $p -Force
if ($item -isnot [IO.FileInfo] -or $item.Length -gt {MAX_VM_SOURCE_BYTES}) {{ throw 'Source unavailable' }}
$node = $item
while ($null -ne $node) {{
  if (($node.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {{ throw 'Source unavailable' }}
  if ($node -is [IO.FileInfo]) {{ $node = $node.Directory }} else {{ $node = $node.Parent }}
}}
$p = $item.FullName
foreach ($private in @((Join-Path $env:USERPROFILE '.beale'),(Join-Path $env:USERPROFILE '.ssh'),(Join-Path $env:USERPROFILE '.codex'),$env:APPDATA,$env:LOCALAPPDATA)) {{
  if ($private -and (Test-Path -LiteralPath $private -PathType Container)) {{ $private = (Get-Item -LiteralPath $private -Force).FullName }}
  if ($private -and ($p.Equals($private,[StringComparison]::OrdinalIgnoreCase) -or $p.StartsWith($private.TrimEnd('\')+'\',[StringComparison]::OrdinalIgnoreCase))) {{ throw 'Source unavailable' }}
}}
$stream = [IO.File]::Open($p,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
try {{
  $buffer = New-Object byte[] ({MAX_VM_SOURCE_BYTES}+1)
  $count = 0
  while ($count -lt $buffer.Length) {{
    $n = $stream.Read($buffer,$count,$buffer.Length-$count)
    if ($n -eq 0) {{ break }}
    $count += $n
  }}
  if ($count -gt {MAX_VM_SOURCE_BYTES}) {{ throw 'Source unavailable' }}
  [Console]::Write([Convert]::ToBase64String($buffer,0,$count))
}} finally {{ $stream.Dispose() }}
"#
    )
}

#[cfg(any(target_os = "macos", test))]
fn unix_read(path: &str) -> String {
    let quoted = format!("'{}'", path.replace('\'', "'\\''"));
    format!(
        r#"
p={quoted}
case "$p" in /*) ;; *) p="$PWD/$p";; esac
[ -f "$p" ] && [ ! -L "$p" ] || exit 1
d=$(CDPATH= cd -P -- "$(dirname "$p")" && pwd -P) || exit 1
p="$d/$(basename "$p")"
for private in "$HOME/.beale" "$HOME/.ssh" "$HOME/.codex" "$HOME/Library"; do
  [ -d "$private" ] || continue
  private=$(CDPATH= cd -P -- "$private" && pwd -P) || exit 1
  case "$p" in "$private/"*) exit 1;; esac
done
n=$(stat -f%z "$p" 2>/dev/null || stat -c%s "$p") || exit 1
[ "$n" -le {MAX_VM_SOURCE_BYTES} ] || exit 1
base64 < "$p"
"#
    )
}

#[cfg(any(windows, target_os = "macos"))]
pub async fn read_machine_source(
    db: &beale_storage::HostDatabase,
    workspace_id: &str,
    machine: &str,
    path: &str,
    workspace: &Path,
) -> Result<String> {
    source_path(path)?;
    #[cfg(windows)]
    let command = powershell_read(path);
    #[cfg(target_os = "macos")]
    let command = unix_read(path);
    let result = super::execution::run_machine_inspection_command(
        db,
        workspace_id,
        machine,
        &command,
        workspace,
    )
    .await?;
    ensure!(result.success, "VM source unavailable");
    decode_source(&result.stdout)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub async fn read_machine_source(
    _db: &beale_storage::HostDatabase,
    _workspace_id: &str,
    _machine: &str,
    _path: &str,
    _workspace: &Path,
) -> Result<String> {
    anyhow::bail!("explicit VM inspection is unavailable on this host")
}

#[cfg(any(windows, target_os = "macos", test))]
fn decode_source(encoded: &str) -> Result<String> {
    ensure!(
        encoded.len() <= 6 * 1024 * 1024,
        "VM source exceeds transport bounds"
    );
    let encoded: String = encoded
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let bytes = STANDARD.decode(encoded)?;
    ensure!(
        bytes.len() <= MAX_VM_SOURCE_BYTES,
        "VM source exceeds inspection bounds"
    );
    let source = String::from_utf8(bytes)?;
    ensure!(
        !source.contains('\0'),
        "VM inspection requires UTF-8 source text"
    );
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(windows, unix))]
    #[tokio::test]
    async fn native_reader_returns_source_without_evaluating_it_and_refuses_private_files() {
        let root = std::env::temp_dir().join(format!(
            "beale-vm-inspection-example-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join(".ssh")).unwrap();
        let path = root.join("example ' $(echo injected).ps1");
        let source = "throw 'This example source must never execute.'";
        std::fs::write(&path, source).unwrap();
        std::fs::write(root.join(".ssh/private.ps1"), source).unwrap();
        for (path, allowed) in [(path, true), (root.join(".ssh/private.ps1"), false)] {
            #[cfg(windows)]
            let command = powershell_read(&path.to_string_lossy());
            #[cfg(unix)]
            let command = unix_read(&path.to_string_lossy());
            #[cfg(windows)]
            let mut process = beale_tools::shell_process("powershell", &command).unwrap();
            #[cfg(unix)]
            let mut process = beale_tools::shell_process("sh", &command).unwrap();
            process
                .env("USERPROFILE", &root)
                .env("HOME", &root)
                .env("APPDATA", root.join("private-appdata"))
                .env("LOCALAPPDATA", root.join("private-appdata"));
            let output = beale_tools::run_inspection_process(process, &root, 10)
                .await
                .unwrap();
            assert_eq!(output.success, allowed, "{}", output.stderr);
            if allowed {
                assert_eq!(decode_source(&output.stdout).unwrap(), source);
            }
            assert!(!root.join(".beale/tools/bin").exists());
        }
        let resolved = root.canonicalize().unwrap();
        assert!(resolved.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(
            resolved
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("beale-vm-inspection-example-")
        );
        std::fs::remove_dir_all(resolved).unwrap();
    }
    #[test]
    fn helper_paths_are_data_and_returned_source_is_bounded_utf8() {
        let path = "example ' $(echo injected).py";
        source_path(path).unwrap();
        assert!(!powershell_read(path).contains(path));
        assert!(unix_read(path).contains("'example '\\'' $(echo injected).py'"));
        for path in ["", "../private.key", "example.py\nexit", "state.sqlite"] {
            assert!(source_path(path).is_err());
        }
        assert_eq!(
            decode_source(&STANDARD.encode("print('example')")).unwrap(),
            "print('example')"
        );
        assert!(decode_source(&STANDARD.encode([0, 255])).is_err());
        assert!(decode_source("not base64!").is_err());
    }
}
