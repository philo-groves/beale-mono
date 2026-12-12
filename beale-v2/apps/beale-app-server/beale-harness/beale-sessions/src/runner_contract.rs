//! Contract assembly only. No guest assignment or transport is installed here.
//! Input definitions must be the host's final workspace- and role-scoped list.
use beale_contracts::runner::{
    FeatureBinding, GuestOs, LOOP_CAPABILITY, Review, SHELL_CAPABILITY, TOOLS_CAPABILITY,
    ToolBinding, ToolLocation, ToolOwner,
};
use beale_feature_api::ToolReview;
use serde_json::Value;
use std::collections::HashSet;

pub struct Catalog {
    pub tools: Vec<ToolBinding>,
    pub features: Vec<FeatureBinding>,
    pub required_capabilities: Vec<String>,
}

/// Catalog for shipped guest workers, including feature execution adapters.
pub fn worker_catalog_for_mode(
    mode: beale_contracts::workspace_mode::WorkspaceMode,
    definitions: &[Value],
    enabled_features: &[String],
    guest_os: GuestOs,
) -> Result<Catalog, &'static str> {
    catalog_for_mode(mode, definitions, enabled_features, guest_os)
}

/// Allocation can move a fresh agent to a different OS than its parent. Keep
/// feature/plugin bindings intact while selecting the guest's native shell.
pub fn retarget_shell(
    tools: &mut [ToolBinding],
    guest_os: GuestOs,
    capabilities: &[String],
) -> Result<(), &'static str> {
    let candidates = if guest_os == GuestOs::Windows {
        beale_tools::WINDOWS_SHELLS
    } else {
        beale_tools::UNIX_SHELLS
    };
    let advertised = candidates
        .iter()
        .copied()
        .filter(|name| {
            capabilities
                .iter()
                .any(|cap| cap == &format!("shell.{name}"))
        })
        .collect::<Vec<_>>();
    let available = if advertised.is_empty() {
        vec![if guest_os == GuestOs::Windows {
            "powershell"
        } else {
            "bash"
        }]
    } else {
        advertised
    };
    let preferred = available.iter().copied().find(|name| {
        capabilities
            .iter()
            .any(|capability| capability == &format!("shell.default.{name}"))
    });
    let shell = if guest_os == GuestOs::Windows {
        "powershell"
    } else if let Some(preferred) = preferred {
        preferred
    } else if guest_os == GuestOs::Macos && available.contains(&"zsh") {
        "zsh"
    } else if available.contains(&"bash") {
        "bash"
    } else if available.contains(&"sh") {
        "sh"
    } else {
        "zsh"
    };
    for tool in tools.iter_mut().filter(|t| {
        t.owner == ToolOwner::Base
            && t.location == ToolLocation::Guest
            && matches!(t.name.as_str(), "bash" | "sh" | "zsh" | "powershell")
    }) {
        tool.name = shell.into();
        tool.definition["name"] = Value::String(shell.into());
        guest_command_guidance(&mut tool.definition, shell);
    }
    for tool in tools
        .iter_mut()
        .filter(|t| t.owner == ToolOwner::Base && t.name == beale_tools::SHELL_TOOL_NAME)
    {
        tool.definition["parameters"]["properties"]["shell"]["enum"] = serde_json::json!(available);
    }
    let mut names = HashSet::new();
    if tools.iter().any(|t| !names.insert(&t.name)) {
        return Err("duplicate guest tool name");
    }
    Ok(())
}

fn guest_command_guidance(definition: &mut Value, shell: &str) {
    definition["description"] = Value::String(format!(
        "Run a {shell} command in this agent's guest workspace. An explicit machine ID is routed by the app server to that Hive VM; it never means the app-server host."
    ));
    if let Some(machine) = definition.pointer_mut("/parameters/properties/machine") {
        machine["description"] = Value::String(
            "Optional explicitly supplied approved Hive VM ID. Omit to run in this agent's assigned workspace.".into(),
        );
    }
}

/// Projects existing descriptors, without requiring feature crates in a guest.
/// Unsupported tools are errors rather than quietly dropped capabilities.
pub fn catalog_for_mode(
    mode: beale_contracts::workspace_mode::WorkspaceMode,
    definitions: &[Value],
    enabled_features: &[String],
    guest_os: GuestOs,
) -> Result<Catalog, &'static str> {
    let native = crate::features::native_features();
    let mut seen_features = HashSet::new();
    let mut catalog = Catalog {
        tools: Vec::new(),
        features: Vec::new(),
        required_capabilities: vec![LOOP_CAPABILITY.to_owned()],
    };
    for id in enabled_features {
        let feature = native
            .iter()
            .find(|feature| feature.id == id)
            .ok_or("feature is not compiled into this app server")?;
        if !seen_features.insert(id) {
            return Err("duplicate enabled feature");
        }
        catalog.features.push(FeatureBinding {
            id: id.clone(),
            guidance: feature.for_mode(mode).guidance.to_owned(),
            subagents: true,
        });
    }
    let mut seen_tools = HashSet::new();
    for definition in definitions {
        let name = definition["name"].as_str().ok_or("tool name missing")?;
        if let Some(feature) = native.iter().find(|f| f.owns_tool(name))
            && !feature
                .for_mode(mode)
                .definitions
                .iter()
                .any(|t| t["name"] == name)
        {
            return Err("tool does not belong to workspace mode");
        }
        let (owner, location, review) = match name {
            crate::catalog::LOAD => (ToolOwner::Base, ToolLocation::AppServer, Review::Exempt),
            beale_contracts::questions::TOOL => {
                (ToolOwner::Base, ToolLocation::AppServer, Review::Exempt)
            }
            "read" | "write" | "edit" | "bash" | "sh" | "zsh" | "powershell" | "shell" => {
                (ToolOwner::Base, ToolLocation::Guest, Review::Required)
            }
            // The session owner runs every plugin MCP call, including calls
            // from guests placed on another app server.
            "plugin_call" => (
                ToolOwner::Plugins,
                ToolLocation::AppServer,
                Review::Required,
            ),
            _ => {
                let feature = native
                    .iter()
                    .find(|feature| feature.owns_tool(name))
                    .ok_or("tool has no runner contract owner")?;
                if !enabled_features.iter().any(|id| id == feature.id) {
                    return Err("tool belongs to a disabled feature");
                }
                (
                    ToolOwner::Feature(feature.id.to_owned()),
                    feature_location(name),
                    if feature.review == ToolReview::Required {
                        Review::Required
                    } else {
                        Review::Exempt
                    },
                )
            }
        };
        let mut definition = definition.clone();
        let name = if matches!(name, "bash" | "sh" | "zsh" | "powershell") {
            let shell = if guest_os == GuestOs::Windows {
                "powershell"
            } else {
                "bash"
            };
            definition["name"] = Value::String(shell.to_owned());
            guest_command_guidance(&mut definition, shell);
            shell
        } else {
            name
        };
        if name == beale_tools::SHELL_TOOL_NAME {
            let candidates = if guest_os == GuestOs::Windows {
                beale_tools::WINDOWS_SHELLS
            } else {
                beale_tools::UNIX_SHELLS
            };
            definition = beale_tools::shell_tool_definition(candidates);
        }
        if !seen_tools.insert(name.to_owned()) {
            return Err("duplicate guest tool name");
        }
        let capability = match location {
            ToolLocation::Guest => Some(TOOLS_CAPABILITY),
            ToolLocation::AppServerWithGuestExecution => Some(if name == "findings_verify" {
                beale_contracts::runner::VERIFIER_CAPABILITY
            } else if beale_contracts::swarm::artifacts::transfer_tool(name) {
                beale_contracts::swarm::artifacts::CAPABILITY
            } else {
                return Err("tool has no guest execution capability");
            }),
            ToolLocation::AppServer => None,
        };
        if let Some(capability) = capability
            && !catalog
                .required_capabilities
                .iter()
                .any(|value| value == capability)
        {
            catalog.required_capabilities.push(capability.to_owned());
        }
        if name == beale_tools::SHELL_TOOL_NAME
            && !catalog
                .required_capabilities
                .iter()
                .any(|cap| cap == SHELL_CAPABILITY)
        {
            catalog
                .required_capabilities
                .push(SHELL_CAPABILITY.to_owned());
        }
        catalog.tools.push(ToolBinding {
            name: name.to_owned(),
            owner,
            definition,
            location,
            review,
        });
    }
    Ok(catalog)
}

fn feature_location(_name: &str) -> ToolLocation {
    #[cfg(feature = "swarm")]
    if beale_contracts::swarm::artifacts::transfer_tool(_name) {
        return ToolLocation::AppServerWithGuestExecution;
    }
    #[cfg(feature = "findings")]
    if _name == beale_findings::VERIFY {
        return ToolLocation::AppServerWithGuestExecution;
    }

    ToolLocation::AppServer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_loader_and_questions_are_host_owned_on_every_executor_os() {
        for os in [GuestOs::Linux, GuestOs::Windows, GuestOs::Macos] {
            let catalog = worker_catalog_for_mode(
                beale_contracts::workspace_mode::WorkspaceMode::Security,
                &[
                    crate::catalog::definition(),
                    beale_contracts::questions::definition(),
                ],
                &[],
                os,
            )
            .unwrap();
            let tool = &catalog.tools[0];
            assert_eq!(tool.name, crate::catalog::LOAD);
            assert_eq!(tool.owner, ToolOwner::Base);
            assert_eq!(tool.location, ToolLocation::AppServer);
            assert_eq!(tool.review, Review::Exempt);
            let question = &catalog.tools[1];
            assert_eq!(question.name, beale_contracts::questions::TOOL);
            assert_eq!(question.owner, ToolOwner::Base);
            assert_eq!(question.location, ToolLocation::AppServer);
            assert_eq!(question.review, Review::Exempt);
        }
    }
    #[test]
    fn retargets_unix_command_to_sh_when_bash_is_absent() {
        let mut tools = vec![
            ToolBinding {
                name: "bash".into(),
                owner: ToolOwner::Base,
                location: ToolLocation::Guest,
                review: Review::Required,
                definition: serde_json::json!({"type":"function","name":"bash","parameters":{"type":"object","properties":{"machine":{"type":"string","description":"Omit to run on this host."}}}}),
            },
            ToolBinding {
                name: "shell".into(),
                owner: ToolOwner::Base,
                location: ToolLocation::Guest,
                review: Review::Required,
                definition: beale_tools::shell_tool_definition(beale_tools::UNIX_SHELLS),
            },
        ];
        retarget_shell(
            &mut tools,
            GuestOs::Linux,
            &["shell.sh".into(), "shell.pwsh".into()],
        )
        .unwrap();
        assert_eq!(tools[0].name, "sh");
        assert_eq!(tools[0].definition["name"], "sh");
        assert!(
            tools[0].definition["parameters"]["properties"]["machine"]["description"]
                .as_str()
                .unwrap()
                .contains("assigned workspace")
        );
        assert_eq!(
            tools[1].definition["parameters"]["properties"]["shell"]["enum"],
            serde_json::json!(["sh", "pwsh"])
        );
        retarget_shell(
            &mut tools,
            GuestOs::Linux,
            &[
                "shell.bash".into(),
                "shell.zsh".into(),
                "shell.default.zsh".into(),
            ],
        )
        .unwrap();
        assert_eq!(tools[0].name, "zsh");
        assert_eq!(tools[0].definition["name"], "zsh");
        retarget_shell(
            &mut tools,
            GuestOs::Macos,
            &["shell.bash".into(), "shell.zsh".into()],
        )
        .unwrap();
        assert_eq!(tools[0].name, "zsh");
    }
    #[test]
    fn shipped_worker_catalog_includes_feature_execution() {
        for mode in beale_contracts::workspace_mode::WorkspaceMode::ALL {
            let features = crate::features::native_features();
            let ids = features.iter().map(|f| f.id.to_owned()).collect::<Vec<_>>();
            let definitions = features
                .iter()
                .flat_map(|f| f.for_mode(mode).definitions)
                .collect::<Vec<_>>();
            for os in [GuestOs::Linux, GuestOs::Windows, GuestOs::Macos] {
                let catalog = worker_catalog_for_mode(mode, &definitions, &ids, os).unwrap();
                assert!(catalog.required_capabilities.iter().all(|c| {
                    [
                        LOOP_CAPABILITY,
                        TOOLS_CAPABILITY,
                        beale_contracts::swarm::artifacts::CAPABILITY,
                        beale_contracts::runner::VERIFIER_CAPABILITY,
                        SHELL_CAPABILITY,
                    ]
                    .contains(&c.as_str())
                }));
                for definition in &definitions {
                    let name = definition["name"].as_str().unwrap();
                    assert!(catalog.tools.iter().any(|t| t.name == name));
                }
            }
        }
    }
    fn catalog(
        definitions: &[Value],
        enabled: &[String],
        os: GuestOs,
    ) -> Result<Catalog, &'static str> {
        catalog_for_mode(
            beale_contracts::workspace_mode::WorkspaceMode::Security,
            definitions,
            enabled,
            os,
        )
    }

    #[test]
    fn domain_catalogs_advertise_and_enforce_the_same_profile() {
        use beale_contracts::workspace_mode::WorkspaceMode;
        for mode in WorkspaceMode::ALL {
            let features = crate::features::native_features();
            let ids = features.iter().map(|f| f.id.to_owned()).collect::<Vec<_>>();
            let definitions = features
                .iter()
                .flat_map(|f| f.for_mode(mode).definitions)
                .collect::<Vec<_>>();
            let catalog = catalog_for_mode(mode, &definitions, &ids, GuestOs::Linux).unwrap();
            assert_eq!(catalog.tools.len(), definitions.len());
            #[cfg(feature = "findings")]
            {
                assert_eq!(
                    definitions.iter().any(|t| t["name"] == "findings_verify"),
                    mode == WorkspaceMode::Security
                );
                assert_eq!(
                    definitions
                        .iter()
                        .any(|t| t["name"] == "research_findings_assess"),
                    mode != WorkspaceMode::Security
                );
                if mode != WorkspaceMode::Security {
                    assert!(
                        catalog_for_mode(
                            mode,
                            &beale_findings::definitions(),
                            &ids,
                            GuestOs::Linux
                        )
                        .is_err()
                    );
                }
            }
            #[cfg(feature = "surfaces")]
            {
                assert_eq!(
                    definitions
                        .iter()
                        .any(|t| t["name"] == "surface_threat_model_edit"),
                    mode == WorkspaceMode::Security
                );
            }
        }
    }

    #[test]
    fn every_compiled_feature_has_a_route_without_guest_feature_configuration() {
        let features = crate::features::native_features();
        let ids: Vec<_> = features
            .iter()
            .map(|feature| feature.id.to_owned())
            .collect();
        let mut definitions = beale_tools::definitions();
        definitions.push(beale_tools::plugin_call_definition());
        for feature in &features {
            if let Some(define) = feature.definitions {
                definitions.extend(define());
            }
        }
        for os in [GuestOs::Windows, GuestOs::Linux, GuestOs::Macos] {
            let catalog = catalog(&definitions, &ids, os).unwrap();
            assert_eq!(catalog.tools.len(), definitions.len());
            assert_eq!(catalog.features.len(), features.len());
            assert!(catalog.features.iter().all(|binding| binding.subagents));
            for feature in &features {
                for name in feature.tool_names {
                    let binding = catalog
                        .tools
                        .iter()
                        .find(|tool| tool.name == *name)
                        .unwrap();
                    assert_eq!(binding.owner, ToolOwner::Feature(feature.id.to_owned()));
                    assert_ne!(binding.location, ToolLocation::Guest);
                    assert_eq!(
                        binding.review,
                        if feature.review == ToolReview::Required {
                            Review::Required
                        } else {
                            Review::Exempt
                        }
                    );
                }
            }
            let shell = if os == GuestOs::Windows {
                "powershell"
            } else {
                "bash"
            };
            assert!(
                catalog
                    .tools
                    .iter()
                    .any(|tool| tool.name == shell && tool.definition["name"] == shell)
            );
            let plugin = catalog
                .tools
                .iter()
                .find(|tool| tool.name == "plugin_call")
                .unwrap();
            assert_eq!(plugin.owner, ToolOwner::Plugins);
            assert_eq!(plugin.location, ToolLocation::AppServer);
        }
    }

    #[test]
    fn unavailable_features_and_unknown_tools_are_explicit_errors() {
        assert!(catalog(&[], &["example-unknown-feature".into()], GuestOs::Linux).is_err());
        assert!(
            catalog(
                &[serde_json::json!({"name":"example_unknown_tool"})],
                &[],
                GuestOs::Linux
            )
            .is_err()
        );
        let tools = beale_goals::FEATURE.definitions.unwrap()();
        assert!(catalog(&tools, &[], GuestOs::Linux).is_err());
        let minimal = catalog(&beale_tools::definitions(), &[], GuestOs::Linux).unwrap();
        assert!(minimal.features.is_empty());
        assert_eq!(minimal.tools.len(), beale_tools::definitions().len());
    }
}
