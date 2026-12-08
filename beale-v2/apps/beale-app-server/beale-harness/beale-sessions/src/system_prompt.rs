use anyhow::{Context, Result, ensure};
use beale_tools::AgentFiles;
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::Path,
};

const NAME: &str = "SYSTEM.md";
#[cfg(windows)]
const DEFAULT: &str = include_str!("../SYSTEM.windows.md");
#[cfg(not(windows))]
const DEFAULT: &str = include_str!("../SYSTEM.default.md");
#[cfg(windows)]
const WINDOWS_COMMAND_GUIDANCE: &str = "On this Windows host, use the `powershell` base tool for PowerShell commands; `bash` is not a base tool.";
const COMMENTARY_GUIDANCE: &str = "While working, write brief, user-visible progress commentary before tool work and when results change your plan. Keep it separate from private reasoning. Give a final answer when the task is complete.";
const CLI_GUIDANCE: &str = "CLI programs depend on the machine running your shell. Check availability there before relying on one. When the user permits tool installation or use in the session prompt or workspace AGENTS.md, set up and use the tools needed for research in the actual execution environment. Shell calls include the workspace's .beale/tools/bin on PATH across calls; a package manager is also an option. For reusable shared container tools, prefer an operator-approved Dockerfile. An explicit Hive VM command has its own environment. Verify the executable and version after setup. Follow configured Auto-Review and Guardian rules; no separate tool-install list is required. Do not silently retry a failed research command or assume host tools exist in a guest. If setup cannot work, explain the missing capability.";
// Migration-only snapshots; never included in model prompts.
const LEGACY_DEFAULTS: &[&str] = &[
    include_str!("../SYSTEM.default.scope.legacy.md"),
    include_str!("../SYSTEM.windows.scope.legacy.md"),
    include_str!("../SYSTEM.legacy.md"),
    include_str!("../SYSTEM.files.legacy.md"),
    include_str!("../SYSTEM.webfetch.legacy.md"),
];
const MAX_FILE_BYTES: usize = 65_536;
const MAX_COMPOSED_BYTES: usize = 96_000;

pub(crate) fn workspace_mode(details: &beale_contracts::v1::WorkspaceDetails) -> Result<String> {
    let summary = details
        .summary
        .as_ref()
        .context("workspace identity is missing")?;
    let mode = beale_contracts::workspace_mode::WorkspaceMode::try_from(summary.mode)
        .context("unknown workspace mode")?;
    Ok(beale_workspaces::mode_guidance(mode))
}

/// Keep extension discovery in a file; only its location belongs in the prompt.
pub(crate) fn extension_catalog(
    files: &AgentFiles,
    relative: &str,
    entries: &str,
) -> Result<String> {
    let entries = if entries.is_empty() {
        "None available.\n"
    } else {
        entries
    };
    let content =
        format!("# Extensions\n\nAvailable for this agent in this workspace:\n\n{entries}");
    let path = files.write(relative, content.as_bytes())?;
    Ok(format!(
        "Extension catalog: {}",
        json!(path.to_string_lossy())
    ))
}

/// Create the editable host prompt once. Existing user content is never replaced.
pub(crate) fn ensure_file(root: &Path) -> Result<()> {
    let path = root.join(NAME);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(&path) {
        Ok(mut file) => {
            if let Err(error) = file
                .write_all(DEFAULT.as_bytes())
                .and_then(|_| file.sync_all())
            {
                let _ = fs::remove_file(&path);
                return Err(error).context("initialize system prompt");
            }
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            // Upgrade only the byte-for-byte stock prompt; preserve every user edit.
            let metadata = fs::symlink_metadata(&path).context("inspect system prompt")?;
            if metadata.file_type().is_file()
                && metadata.len() <= MAX_FILE_BYTES as u64
                && fs::read_to_string(&path).ok().is_some_and(|text| {
                    LEGACY_DEFAULTS
                        .iter()
                        .any(|legacy| text.replace("\r\n", "\n") == legacy.replace("\r\n", "\n"))
                })
            {
                let temporary = root.join(format!("system-{}.tmp", uuid::Uuid::new_v4()));
                let mut file = options
                    .open(&temporary)
                    .context("create updated system prompt")?;
                file.write_all(DEFAULT.as_bytes())
                    .context("write updated system prompt")?;
                file.sync_all().context("sync updated system prompt")?;
                drop(file);
                if let Err(error) = fs::rename(&temporary, &path) {
                    let _ = fs::remove_file(temporary);
                    return Err(error).context("replace stock system prompt");
                }
            }
            Ok(())
        }
        Err(error) => Err(error).context("create system prompt"),
    }
}

/// Load the current file and append active runtime guidance.
pub(crate) fn load(root: &Path, runtime_sections: &[&str]) -> Result<String> {
    ensure_file(root)?;
    let path = root.join(NAME);
    let metadata = fs::symlink_metadata(&path).context("inspect system prompt")?;
    ensure!(
        metadata.file_type().is_file(),
        "system prompt must be a regular file"
    );
    ensure!(
        metadata.len() <= MAX_FILE_BYTES as u64,
        "system prompt is too large"
    );
    let bytes = fs::read(&path).context("read system prompt")?;
    ensure!(bytes.len() <= MAX_FILE_BYTES, "system prompt is too large");
    let mut prompt = String::from_utf8(bytes).context("system prompt is not UTF-8")?;
    ensure!(!prompt.trim().is_empty(), "system prompt is empty");

    if !prompt.contains(COMMENTARY_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(COMMENTARY_GUIDANCE);
    }
    if !prompt.contains(CLI_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(CLI_GUIDANCE);
    }
    #[cfg(windows)]
    if !prompt.contains(WINDOWS_COMMAND_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(WINDOWS_COMMAND_GUIDANCE);
    }

    for section in runtime_sections {
        if section.trim().is_empty() {
            continue;
        }
        if !prompt.ends_with('\n') {
            prompt.push('\n');
        }
        prompt.push('\n');
        prompt.push_str(section);
        ensure!(
            prompt.len() <= MAX_COMPOSED_BYTES,
            "composed system prompt is too large"
        );
    }
    Ok(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn workspace_identity_selects_domain_guidance_and_rejects_unknown_modes() {
        use beale_contracts::{
            v1::{WorkspaceDetails, WorkspaceSummary},
            workspace_mode::WorkspaceMode,
        };
        let mut details = WorkspaceDetails {
            summary: Some(WorkspaceSummary {
                mode: WorkspaceMode::Mathematics as i32,
                ..Default::default()
            }),
            guidance: "Use a different session mode.".into(),
            ..Default::default()
        };
        let section = workspace_mode(&details).unwrap();
        assert!(section.contains("Mathematics Mode"));
        assert!(section.contains("proof checker"));
        assert!(!section.contains(&details.guidance));
        let files = AgentFiles::new().unwrap();
        for (mode, standard) in [
            (WorkspaceMode::Security, "reachability and impact analysis"),
            (WorkspaceMode::Mathematics, "lemmas and proof obligations"),
            (
                WorkspaceMode::History,
                "editions, translations, and source dependence",
            ),
            (
                WorkspaceMode::Puzzles,
                "uniqueness, optimality, impossibility",
            ),
            (
                WorkspaceMode::Investigations,
                "support and counter-evidence for each hypothesis",
            ),
            (
                WorkspaceMode::Ciphers,
                "every symbol and exception accounted for",
            ),
        ] {
            details.summary.as_mut().unwrap().mode = mode as i32;
            let prompt = load(files.root(), &[&workspace_mode(&details).unwrap()]).unwrap();
            assert!(prompt.contains(standard));
            assert!(prompt.contains("### Results"));
            assert!(prompt.contains("recorded authorization"));
            assert!(prompt.contains(COMMENTARY_GUIDANCE));
            for candidate in WorkspaceMode::ALL {
                assert_eq!(prompt.contains(candidate.label()), candidate == mode);
            }
            assert_eq!(
                prompt.contains("Before target operations"),
                mode == WorkspaceMode::Security
            );
            assert_eq!(
                prompt.contains("Surfaces tools for current scope"),
                mode == WorkspaceMode::Security
            );
        }
        fs::remove_dir_all(files.root()).unwrap();
        details.summary.as_mut().unwrap().mode = 999;
        assert!(workspace_mode(&details).is_err());
        details.summary = None;
        assert!(workspace_mode(&details).is_err());
    }

    #[test]
    fn prompt_points_to_catalog_without_inlining_or_repeating_guidance() {
        let files = AgentFiles::new().unwrap();
        let entries = "- Feature `example-feature`: Example extension instructions.\n";
        let section = extension_catalog(&files, "EXTENSIONS.md", entries).unwrap();
        let path: String =
            serde_json::from_str(section.strip_prefix("Extension catalog: ").unwrap()).unwrap();
        assert!(fs::read_to_string(path).unwrap().contains(entries));
        let prompt = load(files.root(), &[&section]).unwrap();
        assert!(!prompt.contains("example-feature"));
        assert_eq!(prompt.matches("RULES.md").count(), 1);
        assert_eq!(prompt.matches("AGENTS.md").count(), 2);
        assert_eq!(prompt.matches("Base tools include").count(), 1);
        assert_eq!(prompt.matches(COMMENTARY_GUIDANCE).count(), 1);
        for removed in [
            "get_scope",
            "tool_result_page",
            "load_plugin_or_feature",
            "webfetch",
            "Before target operations",
            "Surfaces tools for current scope",
        ] {
            assert!(
                !prompt.contains(removed),
                "unexpected base prompt tool: {removed}"
            );
        }
        fs::remove_dir_all(files.root()).unwrap();
    }

    #[test]
    fn empty_extension_catalog_is_explicit() {
        let files = AgentFiles::new().unwrap();
        extension_catalog(&files, "subagents/EXTENSIONS.md", "").unwrap();
        assert!(
            fs::read_to_string(files.root().join("subagents/EXTENSIONS.md"))
                .unwrap()
                .ends_with("None available.\n")
        );
        fs::remove_dir_all(files.root()).unwrap();
    }

    #[test]
    fn existing_custom_prompt_gets_commentary_guidance_once() {
        let files = AgentFiles::new().unwrap();
        fs::write(files.root().join(NAME), "# Example custom prompt\n").unwrap();
        let prompt = load(files.root(), &[]).unwrap();
        assert!(prompt.starts_with("# Example custom prompt"));
        assert_eq!(prompt.matches(COMMENTARY_GUIDANCE).count(), 1);
        #[cfg(windows)]
        assert_eq!(prompt.matches(WINDOWS_COMMAND_GUIDANCE).count(), 1);
        assert_eq!(load(files.root(), &[]).unwrap(), prompt);
        fs::remove_dir_all(files.root()).unwrap();
    }

    #[test]
    fn upgrades_stock_prompt_without_replacing_custom_instructions() {
        let root =
            std::env::temp_dir().join(format!("beale-system-example-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        for legacy in LEGACY_DEFAULTS {
            assert_ne!(legacy.replace("\r\n", "\n"), DEFAULT.replace("\r\n", "\n"));
            fs::write(
                root.join(NAME),
                legacy.replace("\r\n", "\n").replace('\n', "\r\n"),
            )
            .unwrap();
            ensure_file(&root).unwrap();
            assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), DEFAULT);
            let custom = format!("{legacy}\nExample operator instruction.\n");
            fs::write(root.join(NAME), &custom).unwrap();
            ensure_file(&root).unwrap();
            assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), custom);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn initializes_once_and_reloads_user_edits_without_substitution() {
        #[cfg(windows)]
        let command_guidance = format!("\n\n{WINDOWS_COMMAND_GUIDANCE}");
        #[cfg(not(windows))]
        let command_guidance = "";
        let root = std::env::temp_dir().join(format!("beale-system-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        ensure_file(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), DEFAULT);
        fs::write(root.join(NAME), "# Example\n\nLiteral {{workspace}} text.").unwrap();
        let prompt = load(&root, &["## Active tools\n\nRead files."]).unwrap();
        assert_eq!(
            prompt,
            format!(
                "# Example\n\nLiteral {{{{workspace}}}} text.\n\n{COMMENTARY_GUIDANCE}\n\n{CLI_GUIDANCE}{command_guidance}\n\n## Active tools\n\nRead files."
            )
        );
        assert_eq!(
            fs::read_to_string(root.join(NAME)).unwrap(),
            "# Example\n\nLiteral {{workspace}} text."
        );
        fs::write(root.join(NAME), "# Updated").unwrap();
        assert_eq!(
            load(&root, &[]).unwrap(),
            format!("# Updated\n\n{COMMENTARY_GUIDANCE}\n\n{CLI_GUIDANCE}{command_guidance}")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_empty_or_oversized_prompt() {
        let root = std::env::temp_dir().join(format!("beale-system-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(NAME), "  ").unwrap();
        assert!(load(&root, &[]).is_err());
        fs::write(root.join(NAME), "x".repeat(MAX_FILE_BYTES + 1)).unwrap();
        assert!(load(&root, &[]).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
