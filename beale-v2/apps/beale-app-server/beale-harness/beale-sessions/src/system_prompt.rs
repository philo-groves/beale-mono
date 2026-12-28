use anyhow::{Context, Result, ensure};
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
const COMMENTARY_GUIDANCE: &str = "While working, give brief progress commentary before tool work and when a result, blocker, or change of approach matters. Report observations and next actions, not private reasoning or routine call-by-call narration. Finish with the outcome, supporting evidence, and unresolved limitations or blockers. Stop when the user asks or the harness directs you to wrap up.";
const CLI_GUIDANCE: &str = "CLI programs depend on the machine running your shell. Check availability there before relying on one. When the user permits tool installation or use in the session prompt or workspace AGENTS.md, set up needed tools in the actual execution environment. Shell calls include the workspace's .beale/tools/bin on PATH across calls; a package manager is also an option. For reusable shared container tools, prefer an operator-approved Dockerfile. An explicit Hive VM command has its own environment. Verify executable availability and version after setup. Follow configured Auto-Review and Guardian rules. After a failure, inspect the error and distinguish invalid arguments, missing prerequisites, transient failure, and an unknown execution outcome. Retry only when safe and justified by that diagnosis; inspect state before repeating an operation that may have changed it. Do not bypass a denied review. Report an unresolved blocker and its effect on the task.";
pub(crate) const USER_INPUT_GUIDANCE: &str = "Use request_user_input only for an unresolved fact, preference or decision that requires the operator and cannot be resolved from recorded instructions, assigned compute or available tools. A missing build or ordinary environment setup is not itself a reason to wait for the user: inspect and prepare it on permitted compute within the recorded authorization, or coordinate that work through an appropriately assigned worker. Do not ask the operator to certify optional validation controls or adopt a prerequisite claimed only in historical notes. Identify the concrete affected branch and continue independent authorized work before asking. Provide a concise question and two to six distinct choices; the UI adds Other with text input. Only your agent waits; leave independent Swarm agents running. Unanswered task questions receive bounded Guardian advice after five minutes so useful work can resume. Advice is not an operator answer, consent or an observation; never treat silence as permission or guess a missing fact. Do not immediately repeat an unanswered question: carry the unresolved fact as a limitation and continue independent work, or report why all useful work is blocked. Tool approvals go through Auto-Review and Guardian automatically; required human approval remains required and is reviewed against the same recorded scope. Do not request secrets or use questions to bypass denied actions.";
// Migration-only snapshots; never included in model prompts.
const LEGACY_DEFAULTS: &[&str] = &[
    include_str!("../SYSTEM.workflow.legacy.md"),
    include_str!("../SYSTEM.default.execution.legacy.md"),
    include_str!("../SYSTEM.windows.execution.legacy.md"),
    include_str!("../SYSTEM.default.catalog.legacy.md"),
    include_str!("../SYSTEM.windows.catalog.legacy.md"),
    include_str!("../SYSTEM.default.scope.legacy.md"),
    include_str!("../SYSTEM.windows.scope.legacy.md"),
    include_str!("../SYSTEM.legacy.md"),
    include_str!("../SYSTEM.files.legacy.md"),
    include_str!("../SYSTEM.webfetch.legacy.md"),
];
const MAX_FILE_BYTES: usize = 65_536;
const MAX_COMPOSED_BYTES: usize = 96_000;

/// Rebuild the host instruction envelope on every inference, including recovery.
/// Historical tool results and opaque compaction items retain their original roles.
pub(crate) fn inference_input(
    input: &[serde_json::Value],
    openai: bool,
    instructions: &str,
) -> Vec<serde_json::Value> {
    let mut current: Vec<_> = input
        .iter()
        .filter(|item| item["role"] != "system")
        .cloned()
        .collect();
    current.insert(0, serde_json::json!({"role":if openai { "developer" } else { "system" },"content":instructions}));
    current
}

/// Describe the final tool bindings after host/guest shell retargeting.
pub(crate) fn execution_tools(definitions: &[serde_json::Value]) -> String {
    let commands: Vec<_> = definitions
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .filter(|name| matches!(*name, "bash" | "sh" | "zsh" | "powershell"))
        .collect();
    let shells = definitions
        .iter()
        .find(|tool| tool["name"] == "shell")
        .and_then(|tool| tool.pointer("/parameters/properties/shell/enum"));
    let syntax = if commands.contains(&"powershell") {
        " PowerShell does not support Bash brace expansion: pass explicit path arrays. Collect foreach output with @(foreach (...) { ... }) before piping it. Keep source and inventory output bounded."
    } else {
        ""
    };
    format!(
        "## Execution tools\n\nNative command tools assigned here: {}. Shell interpreter choices: {}. Use these advertised tools and their syntax for this execution environment.{syntax}",
        serde_json::json!(commands),
        shells.unwrap_or(&serde_json::Value::Null)
    )
}

pub(crate) fn workspace_mode(details: &beale_contracts::v1::WorkspaceDetails) -> Result<String> {
    let summary = details
        .summary
        .as_ref()
        .context("workspace identity is missing")?;
    let mode = beale_contracts::workspace_mode::WorkspaceMode::try_from(summary.mode)
        .context("unknown workspace mode")?;
    Ok(beale_workspaces::mode_guidance(mode))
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

    if !prompt.contains(USER_INPUT_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(USER_INPUT_GUIDANCE);
    }

    if !prompt.contains(beale_safety::LOCAL_SOURCE_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(beale_safety::LOCAL_SOURCE_GUIDANCE);
    }

    if !prompt.contains(beale_safety::VALIDATION_COMPUTE_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(beale_safety::VALIDATION_COMPUTE_GUIDANCE);
    }

    if !prompt.contains(beale_safety::AGENT_AUTHORITY_GUIDANCE) {
        prompt.push_str("\n\n");
        prompt.push_str(beale_safety::AGENT_AUTHORITY_GUIDANCE);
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
    ensure!(
        prompt.len() <= MAX_COMPOSED_BYTES,
        "composed system prompt is too large"
    );
    Ok(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_tools::AgentFiles;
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
            assert!(prompt.contains(beale_safety::LOCAL_SOURCE_GUIDANCE));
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
    fn existing_custom_prompt_gets_commentary_guidance_once() {
        let files = AgentFiles::new().unwrap();
        fs::write(files.root().join(NAME), "# Example custom prompt\n").unwrap();
        let prompt = load(files.root(), &[]).unwrap();
        assert!(prompt.starts_with("# Example custom prompt"));
        assert_eq!(prompt.matches(COMMENTARY_GUIDANCE).count(), 1);
        assert_eq!(
            prompt.matches(beale_safety::LOCAL_SOURCE_GUIDANCE).count(),
            1
        );
        assert_eq!(
            prompt
                .matches(beale_safety::AGENT_AUTHORITY_GUIDANCE)
                .count(),
            1
        );
        assert_eq!(load(files.root(), &[]).unwrap(), prompt);
        assert_eq!(
            prompt
                .matches(beale_safety::VALIDATION_COMPUTE_GUIDANCE)
                .count(),
            1
        );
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
        let local_sources = beale_safety::LOCAL_SOURCE_GUIDANCE;
        let validation_compute = beale_safety::VALIDATION_COMPUTE_GUIDANCE;
        let authority = beale_safety::AGENT_AUTHORITY_GUIDANCE;
        let root = std::env::temp_dir().join(format!("beale-system-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        ensure_file(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), DEFAULT);
        fs::write(root.join(NAME), "# Example\n\nLiteral {{workspace}} text.").unwrap();
        let prompt = load(&root, &["## Active tools\n\nRead files."]).unwrap();
        assert_eq!(
            prompt,
            format!(
                "# Example\n\nLiteral {{{{workspace}}}} text.\n\n{COMMENTARY_GUIDANCE}\n\n{CLI_GUIDANCE}\n\n{USER_INPUT_GUIDANCE}\n\n{local_sources}\n\n{validation_compute}\n\n{authority}\n\n## Active tools\n\nRead files."
            )
        );
        assert_eq!(
            fs::read_to_string(root.join(NAME)).unwrap(),
            "# Example\n\nLiteral {{workspace}} text."
        );
        fs::write(root.join(NAME), "# Updated").unwrap();
        assert_eq!(
            load(&root, &[]).unwrap(),
            format!(
                "# Updated\n\n{COMMENTARY_GUIDANCE}\n\n{CLI_GUIDANCE}\n\n{USER_INPUT_GUIDANCE}\n\n{local_sources}\n\n{validation_compute}\n\n{authority}"
            )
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
