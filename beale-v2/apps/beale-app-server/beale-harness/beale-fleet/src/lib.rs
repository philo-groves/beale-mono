//! Hive feature metadata and authenticated host descriptor.

mod browsers;
mod execution;
mod inspection;
pub use inspection::read_machine_source;
mod store;
pub use beale_storage::fleet_coordination::{FleetCoordinationStore, FleetPeer};
pub use store::{
    BrowserSettings, FleetStore, MIGRATIONS, ManualBrowserRow, VirtualMachineSettings, migrate,
};
mod compute_http;
mod dockerfile_build;
pub use dockerfile_build::{
    DockerfileBuildError, DockerfileBuildFailure, build as build_dockerfile,
    build_detailed as build_dockerfile_detailed,
};
mod hive_http;
mod http;
#[cfg(windows)]
mod hyperv_execution;
mod resources;
mod virtual_machines;
pub use execution::{machine_prompt_note, run_machine_command};
pub use http::router;

/// Infrastructure observations for harness schedulers. Hive does not allocate
/// agents or launch runtimes.
pub fn system_resources(root: &std::path::Path) -> beale_contracts::v1::FleetSystemResources {
    resources::snapshot(root)
}
pub async fn virtual_machine_inventory()
-> anyhow::Result<Vec<beale_contracts::v1::FleetVirtualMachine>> {
    virtual_machines::inventory()
        .await
        .map_err(|_| anyhow::anyhow!("VM inventory unavailable"))
}

pub const FEATURE_ID: &str = "fleet";
pub const FEATURE_NAME: &str = "Hive";
pub const FEATURE_DESCRIPTION: &str = "Manage app-server connections over Tailscale.";
pub const HAS_PROMPT_EXTENSION: bool = true;
pub const TOOL_COUNT: u32 = 0;

/// Harness descriptor for Hive session guidance.
pub const FEATURE: beale_feature_api::Feature = beale_feature_api::Feature {
    profile: None,
    id: FEATURE_ID,
    name: FEATURE_NAME,
    description: FEATURE_DESCRIPTION,
    prompt_extension: PROMPT_EXTENSION,
    use_case: "Use registered, enabled, running VMs within their workspace scope.",
    tool_names: &[],
    definitions: None,
    review: beale_feature_api::ToolReview::Exempt,
    migrations: MIGRATIONS,
    startup: &[],
};
pub const PROMPT_EXTENSION: &str =
    "Available VM execution environments are listed in the active session.";
