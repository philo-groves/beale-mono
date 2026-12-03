//! Contract assembly only. No guest assignment or transport is installed here.
//! Input definitions must be the host's final workspace- and role-scoped list.
use beale_contracts::runner::{
    FeatureBinding, GuestOs, LOOP_CAPABILITY, RUNBOOK_CAPABILITY, Review, TOOLS_CAPABILITY,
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

/// Also applies to queued templates saved by older hosts, before dispatch.
#[cfg(feature = "swarm")]
pub(crate) fn restrict_worker_execution(assignment: &mut beale_contracts::runner::Assignment) {
    assignment
        .tools
        .retain(|tool| !matches!(tool.name.as_str(), "findings_verify" | "runbook_run"));
    assignment.required_capabilities.retain(|cap| {
        cap != beale_contracts::runner::VERIFIER_CAPABILITY && cap != RUNBOOK_CAPABILITY
    });
    let note = "Worker limitation: findings_verify and runbook_run are unavailable. Use assigned base tools for guest execution; no host verifier verdict is produced.";
    if !assignment.instructions.contains(note) {
        assignment.instructions.push_str(&format!("\n{note}"));
    }
}

/// Tools whose execution adapters are implemented by the shipped worker.
/// Keep unsupported execution out of its catalog, while retaining each
/// feature's metadata and read/write operations on the app server.
pub fn worker_catalog_for_mode(
    mode: beale_contracts::workspace_mode::WorkspaceMode,
    definitions: &[Value],
    enabled_features: &[String],
    guest_os: GuestOs,
) -> Result<Catalog, &'static str> {
    let supported = definitions
        .iter()
        .filter(|tool| {
            !matches!(
                tool["name"].as_str(),
                Some("findings_verify" | "runbook_run")
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut catalog = catalog_for_mode(mode, &supported, enabled_features, guest_os)?;
    for feature in &mut catalog.features {
        if matches!(feature.id.as_str(), "beale-findings" | "beale-runbooks") {
            feature.guidance.push_str("\nWorker limitation: findings_verify and runbook_run are unavailable here. Use assigned base tools for guest execution; do not claim a host verifier verdict.");
        }
    }
    Ok(catalog)
}

/// Allocation can move a fresh agent to a different OS than its parent. Keep
/// feature/plugin bindings intact while selecting the guest's native shell.
pub fn retarget_shell(tools: &mut [ToolBinding], guest_os: GuestOs) -> Result<(), &'static str> {
    let shell = if guest_os == GuestOs::Windows {
        "powershell"
    } else {
        "bash"
    };
    for tool in tools.iter_mut().filter(|t| {
        t.owner == ToolOwner::Base
            && t.location == ToolLocation::Guest
            && matches!(t.name.as_str(), "bash" | "powershell")
    }) {
        tool.name = shell.into();
        tool.definition["name"] = Value::String(shell.into());
        tool.definition["description"] = Value::String(format!(
            "Run a {shell} command in this agent's guest workspace. An explicit machine ID is routed by the app server to that Hive VM; it never means the app-server host."
        ));
    }
    let mut names = HashSet::new();
    if tools.iter().any(|t| !names.insert(&t.name)) {
        return Err("duplicate guest tool name");
    }
    Ok(())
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
            subagents: feature.subagents,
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
            "read" | "write" | "edit" | "bash" | "powershell" => {
                (ToolOwner::Base, ToolLocation::Guest, Review::Required)
            }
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
        let name = if matches!(name, "bash" | "powershell") {
            let shell = if guest_os == GuestOs::Windows {
                "powershell"
            } else {
                "bash"
            };
            definition["name"] = Value::String(shell.to_owned());
            definition["description"] = Value::String(format!(
                "Run a {shell} command in this agent's guest workspace. An explicit machine ID is routed by the app server to that Hive VM; it never means the app-server host."
            ));
            shell
        } else {
            name
        };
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
                RUNBOOK_CAPABILITY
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
    #[cfg(feature = "runbooks")]
    if _name == beale_runbooks::RUN {
        return ToolLocation::AppServerWithGuestExecution;
    }
    ToolLocation::AppServer
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shipped_worker_catalog_only_requires_implemented_execution() {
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
                    ]
                    .contains(&c.as_str())
                }));
                for definition in &definitions {
                    let name = definition["name"].as_str().unwrap();
                    assert_eq!(
                        catalog.tools.iter().any(|t| t.name == name),
                        !matches!(name, "findings_verify" | "runbook_run")
                    );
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
            assert_eq!(
                catalog
                    .tools
                    .iter()
                    .find(|tool| tool.name == "plugin_call")
                    .unwrap()
                    .location,
                ToolLocation::AppServer
            );
            #[cfg(feature = "runbooks")]
            {
                assert_eq!(
                    catalog
                        .tools
                        .iter()
                        .find(|tool| tool.name == beale_runbooks::RUN)
                        .unwrap()
                        .location,
                    ToolLocation::AppServerWithGuestExecution
                );
                assert!(
                    catalog
                        .required_capabilities
                        .contains(&RUNBOOK_CAPABILITY.to_owned())
                );
            }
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
        assert_eq!(minimal.tools.len(), 4);
    }
}
