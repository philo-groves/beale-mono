//! Hive feature metadata and authenticated host descriptor.

pub mod allocation;
mod browsers;
pub mod docker;
mod execution;
mod store;
pub mod worker_host;
pub use beale_storage::fleet_coordination::{FleetCoordinationStore, FleetPeer};
pub use store::{
    BrowserSettings, FleetStore, MIGRATIONS, ManualBrowserRow, VirtualMachineSettings, migrate,
};
mod hive_http;
mod http;
mod research_tools;
mod resources;
#[cfg(target_os = "macos")]
mod tart_scaling;
mod virtual_machines;
#[cfg(windows)]
mod vm_scaling;
pub use execution::{machine_prompt_note, run_machine_command};
pub use http::router;
pub use http::router_with_backend;
pub use research_tools::{allowed_tools, prompt_note, prompt_note_for_os};
#[cfg(target_os = "macos")]
pub use tart_scaling::start_maintenance as start_vm_scaling_maintenance;
#[cfg(windows)]
pub use vm_scaling::start_maintenance as start_vm_scaling_maintenance;

pub const FEATURE_ID: &str = "fleet";
pub const FEATURE_NAME: &str = "Hive";
pub const FEATURE_DESCRIPTION: &str = "Manage app-server connections over Tailscale.";
pub const HAS_PROMPT_EXTENSION: bool = true;
pub const TOOL_COUNT: u32 = 0;

/// Harness descriptor for Hive session guidance.
pub const FEATURE: beale_feature_api::Feature = beale_feature_api::Feature {
    id: FEATURE_ID,
    name: FEATURE_NAME,
    description: FEATURE_DESCRIPTION,
    prompt_extension: PROMPT_EXTENSION,
    use_case: "Use approved research tools and running Hyper-V guests where allowed.",
    tool_names: &[],
    definitions: None,
    review: beale_feature_api::ToolReview::Exempt,
    subagents: true,
    migrations: MIGRATIONS,
    startup: &[],
};
pub const PROMPT_EXTENSION: &str = "Allowed research tools are listed in the active session only when at least one is approved locally or in VMs.";
