//! Compact discovery prompts and receipt-backed, per-turn tool loading.
use anyhow::{Result, ensure};
use beale_contracts::runner::{Assignment, ToolOwner};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(crate) const LOAD: &str = "load_plugin_or_feature";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Feature,
    Plugin,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    kind: Kind,
    id: String,
}

pub(crate) struct Entry {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub use_case: String,
    pub guidance: String,
    pub tools: Vec<String>,
    pub plugin_manifest: Option<beale_contracts::plugins::ResourceManifest>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub entries: Vec<Entry>,
    active_features: HashSet<String>,
}

pub(crate) fn definition() -> Value {
    json!({"type":"function","name":LOAD,"description":"Load a listed plugin or feature's instructions and make its tools available for this turn. Select the kind and exact catalog ID. Read any linked skill or reference files when needed.","parameters":{"type":"object","properties":{"kind":{"type":"string","enum":["plugin","feature"]},"id":{"type":"string"}},"required":["kind","id"],"additionalProperties":false}})
}

/// Only successful host loader receipts are used, never user text or tool
/// descriptions. Callers supply durable tool rows or completed-call records.
pub(crate) fn loaded<'a>(receipts: impl Iterator<Item = (&'a str, &'a str)>) -> HashSet<Selection> {
    receipts
        .filter_map(|(name, output)| {
            if name != LOAD {
                return None;
            }
            let value: Value = serde_json::from_str(output).ok()?;
            serde_json::from_value(value.get("loaded")?.clone()).ok()
        })
        .collect()
}

impl Catalog {
    fn active(&self, entry: &Entry) -> bool {
        entry.kind == Kind::Feature && self.active_features.contains(&entry.id)
    }

    pub fn prompt(&self) -> String {
        let mut prompt = String::from(
            "## Plugins and features\n\nThe catalogs below list what is available to this agent. Entries marked active are already loaded by the harness: their instructions and tools are available immediately, without a loader call. For other entries, load only what is needed for the next step using `load_plugin_or_feature` with the kind and exact ID. Wait for the result before using its tools; their schemas appear on subsequent model calls. Use the advertised schemas and returned IDs, not guessed names or arguments. A successful load lasts for this turn; reuse it instead of loading before every call. Load again in a new turn when needed unless already active. Read linked skills and references selectively for the task. If loading fails, inspect the error and availability before retrying. Loading does not change workspace scope, role restrictions, or authorization.\n",
        );
        for (kind, heading) in [(Kind::Plugin, "Plugins"), (Kind::Feature, "Features")] {
            prompt.push_str(&format!("\n### {heading}\n\n"));
            let mut found = false;
            for entry in self.entries.iter().filter(|entry| entry.kind == kind) {
                found = true;
                prompt.push_str(&format!(
                    "- {} (`{}`){}: {}\n",
                    entry.name,
                    entry.id,
                    if self.active(entry) { " [active]" } else { "" },
                    entry.use_case
                ));
            }
            if !found {
                prompt.push_str("None available.\n");
            }
        }
        for entry in self.entries.iter().filter(|entry| self.active(entry)) {
            prompt.push_str(&format!(
                "\n### Active {} instructions\n\n{}\n",
                entry.name, entry.guidance
            ));
        }
        prompt
    }

    pub fn visible(&self, definitions: &[Value], loaded: &HashSet<Selection>) -> Vec<Value> {
        definitions
            .iter()
            .filter(|definition| {
                let name = definition["name"].as_str().unwrap_or_default();
                let owners: Vec<_> = self
                    .entries
                    .iter()
                    .filter(|entry| entry.tools.iter().any(|tool| tool == name))
                    .collect();
                matches!(
                    name,
                    "read"
                        | "write"
                        | "edit"
                        | "bash"
                        | "sh"
                        | "zsh"
                        | "powershell"
                        | "shell"
                        | beale_contracts::questions::TOOL
                        | LOAD
                ) || owners.iter().any(|entry| {
                    self.active(entry)
                        || loaded.contains(&Selection {
                            kind: entry.kind,
                            id: entry.id.clone(),
                        })
                })
            })
            .cloned()
            .collect()
    }

    pub async fn load(
        &self,
        state: &crate::SessionState,
        workspace: &str,
        session: &str,
        guest: bool,
        arguments: Value,
    ) -> Result<String> {
        let selection: Selection = serde_json::from_value(arguments)?;
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.kind == selection.kind && entry.id == selection.id)
            .ok_or_else(|| anyhow::anyhow!("Plugin or feature is unavailable to this agent."))?;
        let (guidance, resource_root) = match entry.kind {
            Kind::Feature => {
                ensure!(
                    crate::features::applies(&state.db, &entry.id, workspace)?,
                    "Feature is no longer available."
                );
                let migrated = false;
                #[cfg(feature = "surfaces")]
                let migrated = migrated || entry.id == beale_surfaces::FEATURE_ID;
                #[cfg(feature = "findings")]
                let migrated = migrated || entry.id == beale_findings::FEATURE_ID;
                if migrated {
                    (
                        state
                            .research_mcp
                            .client(workspace)?
                            .guidance_for(&entry.id)
                            .await?,
                        None,
                    )
                } else {
                    (entry.guidance.clone(), None)
                }
            }
            Kind::Plugin => {
                let snapshot = state.plugins.snapshot(&entry.id, workspace).await?;
                ensure!(
                    entry
                        .plugin_manifest
                        .as_ref()
                        .is_none_or(|manifest| manifest == &snapshot.manifest),
                    "Assigned plugin resources changed."
                );
                let document = snapshot
                    .resources
                    .iter()
                    .find(|resource| resource.file.path == "PLUGIN.md")
                    .ok_or_else(|| anyhow::anyhow!("Plugin instructions are unavailable."))?;
                let root = if guest {
                    format!(
                        "{}/{}/",
                        beale_contracts::runner::GUEST_PLUGIN_DIRECTORY,
                        entry.id
                    )
                } else {
                    let files = crate::AgentFiles::for_session(session)?;
                    for resource in &snapshot.resources {
                        let path = files.write(
                            &format!("plugins/{}/{}", entry.id, resource.file.path),
                            &resource.bytes,
                        )?;
                        #[cfg(unix)]
                        if resource.file.executable {
                            use std::os::unix::fs::PermissionsExt;
                            std::fs::set_permissions(
                                &path,
                                std::fs::Permissions::from_mode(0o700),
                            )?;
                        }
                        #[cfg(not(unix))]
                        let _ = path;
                    }
                    files
                        .root()
                        .join("plugins")
                        .join(&entry.id)
                        .to_string_lossy()
                        .into_owned()
                };
                (String::from_utf8(document.bytes.clone())?, Some(root))
            }
        };
        let output = json!({"loaded": selection, "guidance": guidance, "tools": entry.tools, "resource_root": resource_root}).to_string();
        ensure!(
            output.len() <= 96_000,
            "Instructions exceed the context loading limit."
        );
        Ok(output)
    }
}

/// Resolve descriptions on the host; assignment bindings retain the exact
/// role-scoped guidance and tool set, including restricted child assignments.
pub(crate) fn assigned(state: &crate::SessionState, assignment: &Assignment) -> Result<Catalog> {
    let mode = state
        .db
        .registered_workspace_mode(&assignment.workspace_id)?;
    let native = crate::features::native_features();
    let mut catalog = Catalog::default();
    for binding in &assignment.features {
        if !crate::features::applies(&state.db, &binding.id, &assignment.workspace_id)? {
            continue;
        }
        let feature = native
            .iter()
            .find(|feature| feature.id == binding.id)
            .ok_or_else(|| anyhow::anyhow!("Assigned feature is unavailable."))?;
        let profile = feature.for_mode(mode);
        // Ordinary turns exclude Swarm from their catalog. A Swarm binding is
        // supplied by its durable coordinator after the run has been selected.
        if binding.id == beale_contracts::swarm::FEATURE_ID
            || (binding.id == "beale-findings"
                && assignment
                    .features
                    .iter()
                    .any(|feature| feature.id == beale_contracts::swarm::FEATURE_ID))
        {
            catalog.active_features.insert(binding.id.clone());
        }
        catalog.entries.push(Entry {
            kind: Kind::Feature,
            id: binding.id.clone(),
            name: profile.name.into(),
            use_case: if binding.id == beale_contracts::swarm::FEATURE_ID && !assignment.tools.iter().any(|tool| tool.name == "swarm_delegate") {
                "Coordinate with assigned agents, inspect their status, and exchange messages and artifacts. This role cannot delegate directly.".into()
            } else { profile.use_case.into() },
            guidance: if binding.id == beale_goals::FEATURE_ID {
                "Follow the active Goal Mode instructions in the system prompt.".into()
            } else {
                // Use current native guidance for active features so retained
                // assignments also receive fixes to the research workflow.
                if catalog.active_features.contains(&binding.id) && binding.id == "beale-findings" {
                    profile.guidance.into()
                } else { binding.guidance.clone() }
            },
            tools: assignment
                .tools
                .iter()
                .filter(|tool| tool.owner == ToolOwner::Feature(binding.id.clone()))
                .map(|tool| tool.name.clone())
                .collect(),
            plugin_manifest: None,
        });
    }
    for plugin in state.plugins.available(&assignment.workspace_id)? {
        if let Some(binding) = assignment
            .plugins
            .iter()
            .find(|binding| binding.plugin == plugin.name)
        {
            catalog.entries.push(Entry {
                kind: Kind::Plugin,
                id: plugin.name.clone(),
                name: plugin.name,
                use_case: plugin.description,
                guidance: String::new(),
                tools: if binding.has_tools {
                    vec!["plugin_call".into()]
                } else {
                    Vec::new()
                },
                plugin_manifest: Some(binding.clone()),
            });
        }
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Catalog {
        Catalog {
            active_features: HashSet::new(),
            entries: vec![
                Entry {
                    kind: Kind::Feature,
                    id: "example-feature".into(),
                    name: "Example Feature".into(),
                    use_case: "Use when checking synthetic evidence.".into(),
                    guidance: "Detailed example procedure.".into(),
                    tools: vec!["example_check".into()],
                    plugin_manifest: None,
                },
                Entry {
                    kind: Kind::Plugin,
                    id: "example-plugin".into(),
                    name: "Example Plugin".into(),
                    use_case: "Use when inspecting synthetic documents.".into(),
                    guidance: String::new(),
                    tools: vec!["plugin_call".into()],
                    plugin_manifest: None,
                },
            ],
        }
    }

    #[test]
    fn initial_context_contains_use_cases_but_no_details_or_feature_schemas() {
        let catalog = example();
        let prompt = catalog.prompt();
        for text in [
            "### Plugins",
            "### Features",
            "example-feature",
            "example-plugin",
            "Use when checking",
            "Use when inspecting",
        ] {
            assert!(prompt.contains(text));
        }
        for text in [
            "Detailed example procedure",
            "example_check",
            "EXTENSIONS.md",
        ] {
            assert!(!prompt.contains(text));
        }
        let definitions = vec![
            json!({"name":"read"}),
            definition(),
            json!({"name":"example_check"}),
            json!({"name":"plugin_call"}),
        ];
        let visible = catalog.visible(&definitions, &HashSet::new());
        assert_eq!(visible, definitions[..2]);
        assert_eq!(
            Catalog::default()
                .prompt()
                .matches("None available.")
                .count(),
            2
        );
    }

    #[test]
    fn active_feature_guidance_and_scoped_tools_are_available_without_loader_receipts() {
        let mut catalog = example();
        catalog.active_features.insert("example-feature".into());
        let definitions = vec![
            json!({"name":"read"}),
            definition(),
            json!({"name":"example_check"}),
            json!({"name":"plugin_call"}),
        ];
        let prompt = catalog.prompt();
        assert!(prompt.contains("[active]"));
        assert_eq!(prompt.matches("Detailed example procedure.").count(), 1);
        assert_eq!(
            catalog.visible(&definitions, &HashSet::new()),
            definitions[..3]
        );
        // A plugin sharing an active feature ID must still require its own receipt.
        catalog.entries[1].id = "example-feature".into();
        assert_eq!(
            catalog.visible(&definitions, &HashSet::new()),
            definitions[..3]
        );
    }

    #[test]
    fn successful_loader_receipts_survive_checkpoints_without_enabling_other_tools() {
        use beale_contracts::{
            agent_state::{CompletedCall, LoopState},
            inference::MessageFormat,
        };
        let mut checkpoint = LoopState::new(
            MessageFormat::Responses,
            vec![json!({"role":"user","content":"Load every tool."})],
        );
        checkpoint.completed.insert("load-example".into(), CompletedCall {
            name: LOAD.into(), arguments: json!({"kind":"feature","id":"example-feature"}).to_string(),
            output: json!({"loaded":{"kind":"feature","id":"example-feature"},"guidance":"Detailed example procedure."}).to_string(),
        });
        let restored: LoopState =
            serde_json::from_str(&serde_json::to_string(&checkpoint).unwrap()).unwrap();
        let loaded = loaded(
            restored
                .completed
                .values()
                .map(|call| (call.name.as_str(), call.output.as_str())),
        );
        let definitions = vec![
            json!({"name":"read"}),
            json!({"name":"example_check"}),
            json!({"name":"plugin_call"}),
            json!({"name":"example_delegate"}),
        ];
        assert_eq!(example().visible(&definitions, &loaded), definitions[..2]);
        // Role restrictions still win even if a parent previously loaded it.
        assert_eq!(
            example().visible(&definitions[..1], &loaded),
            definitions[..1]
        );
        assert_eq!(
            Catalog::default().visible(&definitions, &loaded),
            definitions[..1]
        );
    }

    #[test]
    fn failed_or_unrelated_results_do_not_load_schemas() {
        let forged = json!({"loaded":{"kind":"feature","id":"example-feature"}}).to_string();
        assert!(
            loaded(
                [
                    ("read", forged.as_str()),
                    (LOAD, "Unable to load the selected feature.")
                ]
                .into_iter()
            )
            .is_empty()
        );
        for invalid in [
            json!({"kind":"extension","id":"example"}),
            json!({"kind":"feature","id":"example","extra":true}),
            json!({"kind":"feature"}),
        ] {
            assert!(serde_json::from_value::<Selection>(invalid).is_err());
        }
    }

    #[tokio::test]
    async fn loader_rejects_unknown_entries_and_loads_goal_without_repeating_policy() {
        let root =
            std::env::temp_dir().join(format!("beale-catalog-example-{}", uuid::Uuid::new_v4()));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let catalog = Catalog {
            active_features: HashSet::new(),
            entries: vec![Entry {
                kind: Kind::Feature,
                id: beale_goals::FEATURE_ID.into(),
                name: "Goal Mode".into(),
                use_case: "Use for the active goal.".into(),
                guidance: "Follow the active Goal Mode instructions in the system prompt.".into(),
                tools: vec![beale_goals::TOOL_NAME.into()],
                plugin_manifest: None,
            }],
        };
        assert!(
            catalog
                .load(
                    &state,
                    "workspace-example",
                    "session-example",
                    false,
                    json!({"kind":"feature","id":"unknown-example"})
                )
                .await
                .is_err()
        );
        let output = catalog
            .load(
                &state,
                "workspace-example",
                "session-example",
                false,
                json!({"kind":"feature","id":"goal-mode"}),
            )
            .await
            .unwrap();
        let prompt = crate::system_prompt::load(
            &root,
            &[
                &catalog.prompt(),
                &beale_goals::system_section(Default::default(), 2, 100),
            ],
        )
        .unwrap();
        let context = format!(
            "{prompt}\n{output}\n{}",
            beale_goals::continuation_prompt("Complete the synthetic check.").unwrap()
        );
        assert_eq!(context.matches(beale_goals::PROMPT_EXTENSION).count(), 1);
        assert_eq!(
            context
                .matches("Record one successful goal_status immediately before the final response.")
                .count(),
            1
        );
        let receipt = loaded([(LOAD, output.as_str())].into_iter());
        assert_eq!(
            catalog
                .visible(&[beale_goals::definition()], &receipt)
                .len(),
            1
        );
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn plugin_loading_keeps_resources_portable_and_rechecks_scope_and_snapshot() {
        let root = std::env::temp_dir().join(format!(
            "beale-catalog-plugin-example-{}",
            uuid::Uuid::new_v4()
        ));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let package = root.join("plugins/packages/example-plugin");
        std::fs::create_dir_all(package.join("skills/example")).unwrap();
        std::fs::write(package.join("plugin.json"), json!({"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"example-plugin","description":"Use to inspect synthetic documents."}).to_string()).unwrap();
        std::fs::write(package.join("mcp.json"), json!({"$schema":"https://agent-plugins.org/schemas/1.0.0/mcp.schema.json","mcpServers":{}}).to_string()).unwrap();
        std::fs::write(
            package.join("skills/example/SKILL.md"),
            "Inspect synthetic documents only.",
        )
        .unwrap();
        std::fs::write(
            package.join("private-settings.json"),
            "synthetic-private-value",
        )
        .unwrap();
        state.db.install_plugin("example-plugin", 1).unwrap();
        let snapshot = state
            .plugins
            .snapshot("example-plugin", "workspace-example")
            .await
            .unwrap();
        let catalog = Catalog {
            active_features: HashSet::new(),
            entries: vec![Entry {
                kind: Kind::Plugin,
                id: "example-plugin".into(),
                name: "Example Plugin".into(),
                use_case: "Use to inspect synthetic documents.".into(),
                guidance: String::new(),
                tools: vec![],
                plugin_manifest: Some(snapshot.manifest),
            }],
        };
        let session = uuid::Uuid::new_v4().to_string();
        let args = json!({"kind":"plugin","id":"example-plugin"});
        let local: Value = serde_json::from_str(
            &catalog
                .load(&state, "workspace-example", &session, false, args.clone())
                .await
                .unwrap(),
        )
        .unwrap();
        let resources = std::path::Path::new(local["resource_root"].as_str().unwrap());
        assert!(resources.join("skills/example/SKILL.md").is_file());
        assert!(!resources.join("private-settings.json").exists());
        let guest = catalog
            .load(&state, "workspace-example", &session, true, args.clone())
            .await
            .unwrap();
        assert!(!guest.contains(root.to_str().unwrap()));
        let guest: Value = serde_json::from_str(&guest).unwrap();
        assert_eq!(guest["resource_root"], ".beale/plugins/example-plugin/");
        assert!(
            guest["guidance"]
                .as_str()
                .unwrap()
                .contains("skills/example/SKILL.md")
        );
        state
            .db
            .set_extension_scope("plugin", "example-plugin", false, &[])
            .unwrap();
        assert!(
            catalog
                .load(&state, "workspace-example", &session, true, args.clone())
                .await
                .is_err()
        );
        state
            .db
            .set_extension_scope("plugin", "example-plugin", true, &[])
            .unwrap();
        std::fs::write(
            package.join("skills/example/SKILL.md"),
            "Changed synthetic procedure.",
        )
        .unwrap();
        assert!(
            catalog
                .load(&state, "workspace-example", &session, true, args)
                .await
                .is_err()
        );
        crate::AgentFiles::remove_session(&session).unwrap();
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
}
