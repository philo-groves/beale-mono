use crate::design::{FadeText, SIDENAV_ACTIVE_FOREGROUND};
use beale_contracts::{
    FEATURE_DETAILS_PATH, FEATURE_SCOPE_PATH, FEATURE_SET_ENABLED_PATH, FEATURES_PATH,
    PLUGIN_INSTALL_PATH, PLUGIN_MANIFEST_PATH, PLUGIN_SCOPE_PATH, PLUGIN_UNINSTALL_PATH,
    PLUGINS_PATH, PROTOBUF_CONTENT_TYPE, RESEARCH_KIT_SET_ENABLED_PATH, RESEARCH_KITS_PATH,
    v1::{
        FeatureDetailsResponse, FeatureSummary, GetFeatureDetailsRequest, GetPluginManifestRequest,
        InstallPluginRequest, ListFeaturesResponse, ListPluginsResponse, ListResearchKitsResponse,
        PluginManifestResponse, PluginSummary, ResearchKitSummary,
        SetExtensionWorkspaceScopeRequest, SetFeatureEnabledRequest, SetResearchKitEnabledRequest,
        UninstallPluginRequest,
    },
    workspace_mode::WorkspaceMode,
};
use prost::Message;
use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
use rune::{Color, El, Icon, ScrollSpec, col, el, icon, row, text};
use std::{collections::HashSet, net::SocketAddr};

use crate::{
    AUTH_HANDLE, ConnectionStatus, PrimaryView, SelectionMenu, State, ThemeStyle, ViewLocation,
    connection,
    form_controls::{icon_action_button, toggle_button},
    icons::{
        CHEVRON_DOWN, CHEVRON_UP, COPY, FEATURES, INFO, OPENCODE_BROWSE, PLUGINS, PLUS,
        RESEARCH_KITS,
    },
    in_place_menu, modal_dialog, ui_font,
    workspace_creation::field,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ExtensionSection {
    #[default]
    Features,
    Plugins,
    ResearchKits,
}

impl ExtensionSection {
    const ALL: [Self; 3] = [Self::Features, Self::Plugins, Self::ResearchKits];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Plugins => "Plugins",
            Self::Features => "Features",
            Self::ResearchKits => "Research Kits",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Plugins => "extensions-plugins",
            Self::Features => "extensions-features",
            Self::ResearchKits => "extensions-research-kits",
        }
    }

    pub(crate) fn glyph(self) -> &'static rune::Icon {
        match self {
            Self::Plugins => &PLUGINS,
            Self::Features => &FEATURES,
            Self::ResearchKits => &RESEARCH_KITS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum PluginTab {
    #[default]
    All,
    Available,
    Installed,
}

impl PluginTab {
    const ALL: [Self; 3] = [Self::All, Self::Available, Self::Installed];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All Plugins",
            Self::Available => "Available",
            Self::Installed => "Installed",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "plugin-tab-all",
            Self::Available => "plugin-tab-available",
            Self::Installed => "plugin-tab-installed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum FeatureTab {
    #[default]
    All,
    Available,
    Enabled,
}

impl FeatureTab {
    const ALL: [Self; 3] = [Self::All, Self::Available, Self::Enabled];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All Features",
            Self::Available => "Available",
            Self::Enabled => "Enabled",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "feature-tab-all",
            Self::Available => "feature-tab-available",
            Self::Enabled => "feature-tab-enabled",
        }
    }
}

pub(crate) struct PluginEntry {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) installed: bool,
    pub(crate) browse_available: bool,
    pub(crate) skills: usize,
    pub(crate) mcp_servers: usize,
    pub(crate) workspace_ids: Vec<String>,
    pub(crate) all_workspaces: bool,
}

pub(crate) struct FeatureEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) enabled: bool,
    pub(crate) has_prompt_extension: bool,
    pub(crate) tool_count: usize,
    pub(crate) min_tool_count: usize,
    pub(crate) max_tool_count: usize,
    pub(crate) workspace_ids: Vec<String>,
    pub(crate) all_workspaces: bool,
}

pub(crate) fn bundled_features() -> Vec<FeatureEntry> {
    vec![
        FeatureEntry {
            id: beale_agent_feedback::FEATURE_ID.to_owned(),
            name: beale_agent_feedback::FEATURE_NAME.to_owned(),
            description: beale_agent_feedback::FEATURE_DESCRIPTION.to_owned(),
            enabled: true,
            has_prompt_extension: beale_agent_feedback::HAS_PROMPT_EXTENSION,
            tool_count: beale_agent_feedback::TOOL_COUNT as usize,
            min_tool_count: beale_agent_feedback::TOOL_COUNT as usize,
            max_tool_count: beale_agent_feedback::TOOL_COUNT as usize,
            workspace_ids: Vec::new(),
            all_workspaces: true,
        },
        FeatureEntry {
            id: beale_webfetch::FEATURE_ID.to_owned(),
            name: beale_webfetch::FEATURE_NAME.to_owned(),
            description: beale_webfetch::FEATURE_DESCRIPTION.to_owned(),
            enabled: true,
            has_prompt_extension: beale_webfetch::HAS_PROMPT_EXTENSION,
            tool_count: beale_webfetch::TOOL_COUNT as usize,
            min_tool_count: beale_webfetch::TOOL_COUNT as usize,
            max_tool_count: beale_webfetch::TOOL_COUNT as usize,
            workspace_ids: Vec::new(),
            all_workspaces: true,
        },
        FeatureEntry {
            id: beale_findings::FEATURE_ID.to_owned(),
            name: beale_findings::FEATURE_NAME.to_owned(),
            description: beale_findings::FEATURE_DESCRIPTION.to_owned(),
            enabled: true,
            has_prompt_extension: beale_findings::HAS_PROMPT_EXTENSION,
            tool_count: beale_findings::TOOL_COUNT as usize,
            min_tool_count: beale_findings::research::definitions(WorkspaceMode::Mathematics).len(),
            max_tool_count: beale_findings::definitions().len(),
            workspace_ids: Vec::new(),
            all_workspaces: true,
        },
        FeatureEntry {
            id: beale_surfaces::FEATURE_ID.to_owned(),
            name: beale_surfaces::FEATURE_NAME.to_owned(),
            description: beale_surfaces::FEATURE_DESCRIPTION.to_owned(),
            enabled: true,
            has_prompt_extension: false,
            tool_count: beale_surfaces::TOOL_COUNT as usize,
            min_tool_count: beale_surfaces::for_mode(WorkspaceMode::Mathematics)
                .definitions
                .len(),
            max_tool_count: beale_surfaces::definitions().len(),
            workspace_ids: Vec::new(),
            all_workspaces: true,
        },
    ]
}

pub(crate) fn surfaces_enabled(state: &State, workspace_id: &str) -> bool {
    state.features.iter().any(|feature| {
        feature.id == beale_surfaces::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces || feature.workspace_ids.iter().any(|id| id == workspace_id))
    })
}

pub(crate) fn findings_enabled(state: &State, workspace_id: &str) -> bool {
    state.features.iter().any(|feature| {
        feature.id == beale_findings::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces || feature.workspace_ids.iter().any(|id| id == workspace_id))
    })
}

pub(crate) fn surfaces_enabled_for_creation(state: &State) -> bool {
    state.features.iter().any(|feature| {
        feature.id == beale_surfaces::FEATURE_ID && feature.enabled && feature.all_workspaces
    })
}

pub(crate) fn goal_mode_enabled(state: &State) -> bool {
    matches!(state.connection, ConnectionStatus::Connected { .. })
}

impl PluginEntry {
    fn display_name(&self) -> String {
        if self.name == "opencode-browse" {
            return "OpenCode Browse".to_owned();
        }
        self.name
            .split('-')
            .map(|part| {
                let mut chars = part.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().collect::<String>() + chars.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub(crate) fn bundled_plugins() -> Vec<PluginEntry> {
    Vec::new()
}

fn from_wire(plugin: PluginSummary) -> Result<PluginEntry, String> {
    if plugin.name.is_empty()
        || plugin.name.len() > 64
        || plugin.description.len() > 2_000
        || plugin.skill_count > 128
        || plugin.script_count > 4_096 * 128
        || plugin.reference_count > 4_096 * 128
        || plugin.asset_count > 4_096 * 128
        || plugin.mcp_server_count > 128
        || plugin.mcp_tool_count > 4_096 * 128
        || plugin.mcp_prompt_count > 4_096 * 128
        || plugin.mcp_resource_count > 8_192 * 128
        || plugin.has_mcp_server != (plugin.mcp_server_count > 0)
        || (plugin.mcp_server_count == 0
            && (plugin.mcp_tool_count != 0
                || plugin.mcp_prompt_count != 0
                || plugin.mcp_resource_count != 0))
        || !valid_workspace_ids(&plugin.workspace_ids)
        || (plugin.all_workspaces && !plugin.workspace_ids.is_empty())
        || (plugin.name != "opencode-browse" && plugin.browse_available)
    {
        return Err("Invalid plugin catalog".to_owned());
    }
    Ok(PluginEntry {
        name: plugin.name,
        description: plugin.description,
        installed: plugin.installed,
        browse_available: plugin.browse_available,
        skills: plugin.skill_count as usize,
        mcp_servers: plugin.mcp_server_count as usize,
        workspace_ids: plugin.workspace_ids,
        all_workspaces: plugin.all_workspaces,
    })
}

async fn decode<T: Message + Default>(response: reqwest::Response) -> Result<T, String> {
    decode_with_limit(response, 70_000).await
}

async fn decode_with_limit<T: Message + Default>(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    if response.status() != StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err(format!("Extension request failed ({})", response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "Could not read extension response".to_owned())?;
    if bytes.len() > max_bytes {
        return Err("Extension response is too large".to_owned());
    }
    T::decode(bytes).map_err(|_| "Invalid extension response".to_owned())
}

async fn load(client: &Client, addr: SocketAddr) -> Result<Vec<PluginEntry>, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: ListPluginsResponse = decode(
        client
            .get(format!("http://{addr}{PLUGINS_PATH}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load plugins".to_owned())?,
    )
    .await?;
    if response.plugins.len() > 128 {
        return Err("Invalid plugin catalog".to_owned());
    }
    let mut names = HashSet::new();
    let mut plugins = Vec::with_capacity(response.plugins.len());
    for plugin in response.plugins {
        if !names.insert(plugin.name.clone()) {
            return Err("Invalid plugin catalog".to_owned());
        }
        plugins.push(from_wire(plugin)?);
    }
    Ok(plugins)
}

fn feature_from_wire(feature: FeatureSummary) -> Result<FeatureEntry, String> {
    let (min_tool_count, max_tool_count) =
        if feature.min_tool_count == 0 && feature.max_tool_count == 0 && feature.tool_count > 0 {
            (feature.tool_count, feature.tool_count)
        } else {
            (feature.min_tool_count, feature.max_tool_count)
        };
    if feature.id.is_empty()
        || feature.id.len() > 64
        || !feature
            .id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || feature.name.trim().is_empty()
        || feature.name.len() > 80
        || feature.description.len() > 2_000
        || feature.tool_count > 128
        || min_tool_count > max_tool_count
        || max_tool_count > feature.tool_count
        || !valid_workspace_ids(&feature.workspace_ids)
        || (feature.all_workspaces && !feature.workspace_ids.is_empty())
    {
        return Err("Invalid feature catalog".to_owned());
    }
    Ok(FeatureEntry {
        id: feature.id,
        name: feature.name,
        description: feature.description,
        enabled: feature.enabled,
        has_prompt_extension: feature.has_prompt_extension,
        tool_count: feature.tool_count as usize,
        min_tool_count: min_tool_count as usize,
        max_tool_count: max_tool_count as usize,
        workspace_ids: feature.workspace_ids,
        all_workspaces: feature.all_workspaces,
    })
}

fn valid_workspace_ids(ids: &[String]) -> bool {
    ids.len() <= 128
        && ids.iter().all(|id| uuid::Uuid::parse_str(id).is_ok())
        && ids.iter().collect::<HashSet<_>>().len() == ids.len()
}

async fn load_features(client: &Client, addr: SocketAddr) -> Result<Vec<FeatureEntry>, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: ListFeaturesResponse = decode(
        client
            .get(format!("http://{addr}{FEATURES_PATH}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load features".to_owned())?,
    )
    .await?;
    if response.features.len() > 128 {
        return Err("Invalid feature catalog".to_owned());
    }
    let mut names = HashSet::new();
    response
        .features
        .into_iter()
        .filter(|feature| !matches!(feature.id.as_str(), "goal-mode" | "fleet" | "tracking"))
        .map(feature_from_wire)
        .map(|feature| {
            let feature = feature?;
            if !names.insert(feature.id.clone()) {
                return Err("Invalid feature catalog".to_owned());
            }
            Ok(feature)
        })
        .collect()
}

async fn set_feature_enabled(
    client: &Client,
    addr: SocketAddr,
    id: &str,
    enabled: bool,
) -> Result<FeatureEntry, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: FeatureSummary = decode(
        client
            .post(format!("http://{addr}{FEATURE_SET_ENABLED_PATH}"))
            .bearer_auth(token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(
                SetFeatureEnabledRequest {
                    id: id.to_owned(),
                    enabled,
                }
                .encode_to_vec(),
            )
            .send()
            .await
            .map_err(|_| "Could not update feature".to_owned())?,
    )
    .await?;
    if response.id != id || response.enabled != enabled {
        return Err("Invalid feature update response".to_owned());
    }
    feature_from_wire(response)
}

async fn set_workspace_scope(
    client: &Client,
    addr: SocketAddr,
    menu: SelectionMenu,
    id: &str,
    all_workspaces: bool,
    workspace_ids: Vec<String>,
) -> Result<(bool, Vec<String>), String> {
    let path = match menu {
        SelectionMenu::PluginWorkspaces { .. } => PLUGIN_SCOPE_PATH,
        SelectionMenu::FeatureWorkspaces { .. } => FEATURE_SCOPE_PATH,
        _ => return Err("Invalid workspace scope target".to_owned()),
    };
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: SetExtensionWorkspaceScopeRequest = decode(
        client
            .post(format!("http://{addr}{path}"))
            .bearer_auth(token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(
                SetExtensionWorkspaceScopeRequest {
                    id: id.to_owned(),
                    workspace_ids: workspace_ids.clone(),
                    all_workspaces,
                }
                .encode_to_vec(),
            )
            .send()
            .await
            .map_err(|_| "Could not update workspace scope".to_owned())?,
    )
    .await?;
    if response.id != id
        || response.all_workspaces != all_workspaces
        || !valid_workspace_ids(&response.workspace_ids)
        || response.workspace_ids.iter().collect::<HashSet<_>>()
            != workspace_ids.iter().collect::<HashSet<_>>()
    {
        return Err("Invalid workspace scope response".to_owned());
    }
    Ok((response.all_workspaces, response.workspace_ids))
}

async fn install(client: &Client, addr: SocketAddr, name: &str) -> Result<PluginEntry, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let reply = client
        .post(format!("http://{addr}{PLUGIN_INSTALL_PATH}"))
        .bearer_auth(token)
        .header("content-type", PROTOBUF_CONTENT_TYPE)
        .body(
            InstallPluginRequest {
                name: name.to_owned(),
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not install plugin".to_owned())?;
    if name == "opencode-browse" && reply.status() == StatusCode::PRECONDITION_FAILED {
        return Err("Browse is not installed on the app server.".to_owned());
    }
    let response: PluginSummary = decode(reply).await?;
    if response.name != name || !response.installed {
        return Err("Invalid install response".to_owned());
    }
    from_wire(response)
}

async fn uninstall(client: &Client, addr: SocketAddr, name: &str) -> Result<PluginEntry, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: PluginSummary = decode(
        client
            .post(format!("http://{addr}{PLUGIN_UNINSTALL_PATH}"))
            .bearer_auth(token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(
                UninstallPluginRequest {
                    name: name.to_owned(),
                }
                .encode_to_vec(),
            )
            .send()
            .await
            .map_err(|_| "Could not uninstall plugin".to_owned())?,
    )
    .await?;
    if response.name != name || response.installed {
        return Err("Invalid uninstall response".to_owned());
    }
    from_wire(response)
}

fn format_manifest(source: &str, name: &str) -> Result<String, String> {
    if source.len() > 64_000 {
        return Err("Plugin manifest is too large".to_owned());
    }
    let value: serde_json::Value =
        serde_json::from_str(source).map_err(|_| "Invalid plugin manifest".to_owned())?;
    if value.get("name").and_then(serde_json::Value::as_str) != Some(name) {
        return Err("Invalid plugin manifest".to_owned());
    }
    serde_json::to_string_pretty(&value).map_err(|_| "Invalid plugin manifest".to_owned())
}

async fn manifest(
    client: &Client,
    addr: SocketAddr,
    name: &str,
) -> Result<(String, Vec<String>), String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: PluginManifestResponse = decode_with_limit(
        client
            .post(format!("http://{addr}{PLUGIN_MANIFEST_PATH}"))
            .bearer_auth(token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(
                GetPluginManifestRequest {
                    name: name.to_owned(),
                }
                .encode_to_vec(),
            )
            .send()
            .await
            .map_err(|_| "Could not load plugin manifest".to_owned())?,
        600_000,
    )
    .await?;
    if response.name != name {
        return Err("Invalid plugin manifest response".to_owned());
    }
    if !valid_tool_names(&response.tool_names, 4_096) {
        return Err("Invalid plugin tools".to_owned());
    }
    Ok((
        format_manifest(&response.manifest_json, name)?,
        response.tool_names,
    ))
}

fn valid_tool_names(names: &[String], limit: usize) -> bool {
    names.len() <= limit
        && names.iter().all(|name| {
            !name.trim().is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
        })
}

async fn feature_details(
    client: &Client,
    addr: SocketAddr,
    id: &str,
) -> Result<FeatureDetailsResponse, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: FeatureDetailsResponse = decode(
        client
            .post(format!("http://{addr}{FEATURE_DETAILS_PATH}"))
            .bearer_auth(token)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .body(GetFeatureDetailsRequest { id: id.to_owned() }.encode_to_vec())
            .send()
            .await
            .map_err(|_| "Could not load feature details".to_owned())?,
    )
    .await?;
    if response.id != id
        || response.name.trim().is_empty()
        || response.name.len() > 80
        || response.description.len() > 2_000
        || response.prompt_extension.len() > 24_000
        || !valid_tool_names(&response.tool_names, 64)
    {
        return Err("Invalid feature details".to_owned());
    }
    Ok(response)
}

fn start_feature_details(state: &mut State, id: String) {
    state.feature_details_generation = state.feature_details_generation.wrapping_add(1);
    let generation = state.feature_details_generation;
    state.feature_details_id = Some(id.clone());
    state.feature_details = None;
    state.feature_details_error.clear();
    state.feature_details_loading = true;
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.feature_details_loading = false;
        state.feature_details_error =
            "Connect to the app-server to view feature details.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.feature_details_loading = false;
        state.feature_details_error = "App-server is not ready.".to_owned();
        return;
    };
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(feature_details(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.feature_details_generation != generation
                || state.feature_details_id.as_deref() != Some(&id)
            {
                return;
            }
            state.feature_details_loading = false;
            match result {
                Ok(details) => state.feature_details = Some(details),
                Err(error) => state.feature_details_error = error,
            }
        });
    });
}

fn start_manifest(state: &mut State, name: String) {
    state.plugin_manifest_generation = state.plugin_manifest_generation.wrapping_add(1);
    let generation = state.plugin_manifest_generation;
    state.plugin_manifest_name = Some(name.clone());
    state.plugin_manifest_text.clear();
    state.plugin_manifest_tool_names.clear();
    state.plugin_manifest_error.clear();
    state.plugin_manifest_loading = true;
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.plugin_manifest_error = "Connect to the app-server to view this manifest.".to_owned();
        state.plugin_manifest_loading = false;
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.plugin_manifest_loading = false;
        state.plugin_manifest_error = "App-server is not ready.".to_owned();
        return;
    };
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(manifest(&client, addr, &name))
        })();
        handle.update(move |state, _| {
            if state.plugin_manifest_generation != generation
                || state.plugin_manifest_name.as_deref() != Some(&name)
            {
                return;
            }
            state.plugin_manifest_loading = false;
            match result {
                Ok((text, tool_names)) => {
                    state.plugin_manifest_text = text;
                    state.plugin_manifest_tool_names = tool_names;
                }
                Err(error) => state.plugin_manifest_error = error,
            }
        });
    });
}

pub(crate) fn start_load(state: &mut State) {
    start_feature_load(state);
    start_research_kit_load(state);
    if state.plugin_loading
        || state.plugin_installing.is_some()
        || state.plugin_uninstalling.is_some()
        || state.extension_scope_saving.is_some()
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.plugin_loading = true;
    state.plugin_error.clear();
    state.plugin_generation = state.plugin_generation.wrapping_add(1);
    let generation = state.plugin_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(load(&client, addr))
        })();
        handle.update(move |state, _| {
            if state.plugin_generation != generation {
                return;
            }
            state.plugin_loading = false;
            match result {
                Ok(plugins) => state.plugins = plugins,
                Err(error) => state.plugin_error = error,
            }
        });
    });
}

async fn load_research_kit(client: &Client, addr: SocketAddr) -> Result<(bool, bool), String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response: ListResearchKitsResponse = decode(
        client
            .get(format!("http://{addr}{RESEARCH_KITS_PATH}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load Research Kits".to_owned())?,
    )
    .await?;
    if response.kits.len() != 2
        || response.kits[0].id != "hackerone"
        || response.kits[1].id != "bugcrowd"
    {
        return Err("Invalid Research Kit catalog".to_owned());
    }
    Ok((response.kits[0].enabled, response.kits[1].enabled))
}

pub(crate) fn start_research_kit_load(state: &mut State) {
    if state.research_kit_busy || !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.research_kit_busy = true;
    state.research_kit_generation = state.research_kit_generation.wrapping_add(1);
    let generation = state.research_kit_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(load_research_kit(&client, addr))
        })();
        handle.update(move |state, _| {
            if state.research_kit_generation != generation {
                return;
            }
            state.research_kit_busy = false;
            match result {
                Ok((hackerone, bugcrowd)) => {
                    state.research_kit_enabled = hackerone;
                    state.bugcrowd_kit_enabled = bugcrowd;
                    state.research_kit_error.clear();
                    if !state.workspace_draft.research_kit.enabled(state)
                        && state.workspace_draft.import_source
                            == crate::workspace_creation::ImportSource::ResearchKit
                    {
                        if let Some(available) = crate::workspace_creation::ResearchKit::ALL
                            .into_iter()
                            .find(|kit| kit.enabled(state))
                        {
                            state.workspace_draft.research_kit = available;
                            state.workspace_draft.import_completed = false;
                        } else {
                            state.workspace_draft.import_source =
                                crate::workspace_creation::ImportSource::None;
                        }
                    }
                }
                Err(error) => state.research_kit_error = error,
            }
        });
    });
}

fn start_research_kit_toggle(state: &mut State, kit: crate::workspace_creation::ResearchKit) {
    if state.research_kit_busy || !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    let enabled = !kit.enabled(state);
    state.research_kit_busy = true;
    state.research_kit_error.clear();
    state.research_kit_generation = state.research_kit_generation.wrapping_add(1);
    let generation = state.research_kit_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(async {
                let token = crate::provider_auth::authenticated_token(&client, addr).await?;
                let response: ResearchKitSummary = decode(
                    client
                        .post(format!("http://{addr}{RESEARCH_KIT_SET_ENABLED_PATH}"))
                        .bearer_auth(token)
                        .header("content-type", PROTOBUF_CONTENT_TYPE)
                        .body(
                            SetResearchKitEnabledRequest {
                                id: kit.id().to_owned(),
                                enabled,
                            }
                            .encode_to_vec(),
                        )
                        .send()
                        .await
                        .map_err(|_| "Could not update Research Kit".to_owned())?,
                )
                .await?;
                if response.id != kit.id() || response.enabled != enabled {
                    return Err("Invalid Research Kit update".to_owned());
                }
                Ok(enabled)
            })
        })();
        handle.update(move |state, _| {
            if state.research_kit_generation != generation {
                return;
            }
            state.research_kit_busy = false;
            match result {
                Ok(enabled) => {
                    match kit {
                        crate::workspace_creation::ResearchKit::HackerOne => {
                            state.research_kit_enabled = enabled
                        }
                        crate::workspace_creation::ResearchKit::Bugcrowd => {
                            state.bugcrowd_kit_enabled = enabled
                        }
                    }
                    if !enabled && state.workspace_draft.research_kit == kit {
                        state.workspace_draft.import_completed = false;
                        if let Some(available) = crate::workspace_creation::ResearchKit::ALL
                            .into_iter()
                            .find(|choice| choice.enabled(state))
                        {
                            state.workspace_draft.research_kit = available;
                        } else {
                            state.workspace_draft.import_source =
                                crate::workspace_creation::ImportSource::None;
                        }
                    }
                }
                Err(error) => state.research_kit_error = error,
            }
        });
    });
}

pub(crate) fn start_feature_load(state: &mut State) {
    if state.feature_loading
        || state.feature_busy
        || state.extension_scope_saving.is_some()
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.feature_loading = true;
    state.feature_generation = state.feature_generation.wrapping_add(1);
    let generation = state.feature_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(load_features(&client, addr))
        })();
        handle.update(move |state, _| {
            if state.feature_generation != generation {
                return;
            }
            state.feature_loading = false;
            match result {
                Ok(features) => {
                    state.features = features;
                    state.feature_error.clear();
                }
                Err(error) => {
                    state.features = bundled_features();
                    state.feature_error = error;
                }
            }
            if let Some(id) = state.workspace_id
                && ((state.workspace_tab == crate::workspace_view::WorkspaceTab::Surfaces
                    && !surfaces_enabled(state, &id.to_string()))
                    || (state.workspace_tab == crate::workspace_view::WorkspaceTab::Findings
                        && !findings_enabled(state, &id.to_string())))
            {
                state.navigate_to(ViewLocation::Workspace(
                    id,
                    crate::workspace_view::WorkspaceTab::Rules,
                ));
            }
        });
    });
}

fn start_feature_toggle(state: &mut State, id: String, enabled: bool) {
    if state.feature_busy {
        return;
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.feature_error = "App-server is not connected.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.feature_error = "App-server is not ready.".to_owned();
        return;
    };
    state.feature_busy = true;
    state.feature_loading = false;
    state.feature_error.clear();
    state.feature_generation = state.feature_generation.wrapping_add(1);
    let generation = state.feature_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(set_feature_enabled(&client, addr, &id, enabled))
        })();
        handle.update(move |state, _| {
            if state.feature_generation != generation {
                return;
            }
            state.feature_busy = false;
            match result {
                Ok(feature) => {
                    if let Some(saved) =
                        state.features.iter_mut().find(|item| item.id == feature.id)
                    {
                        *saved = feature;
                    } else {
                        state.features.push(feature);
                    }
                    if let Some(id) = state.workspace_id
                        && ((state.workspace_tab == crate::workspace_view::WorkspaceTab::Surfaces
                            && !surfaces_enabled(state, &id.to_string()))
                            || (state.workspace_tab
                                == crate::workspace_view::WorkspaceTab::Findings
                                && !findings_enabled(state, &id.to_string())))
                    {
                        state.navigate_to(ViewLocation::Workspace(
                            id,
                            crate::workspace_view::WorkspaceTab::Rules,
                        ));
                    }
                }
                Err(error) => state.feature_error = error,
            }
        });
    });
}

pub(crate) fn start_workspace_scope_save(
    state: &mut State,
    menu: SelectionMenu,
    all_workspaces: bool,
    workspace_ids: Vec<String>,
) {
    if state.extension_scope_saving.is_some()
        || !valid_workspace_ids(&workspace_ids)
        || (all_workspaces && !workspace_ids.is_empty())
    {
        return;
    }
    let (id, is_plugin) = match menu {
        SelectionMenu::PluginWorkspaces { index } => match state.plugins.get(index) {
            Some(plugin) if plugin.installed => (plugin.name.clone(), true),
            _ => return,
        },
        SelectionMenu::FeatureWorkspaces { index } => match state.features.get(index) {
            Some(feature) if feature.enabled => (feature.id.clone(), false),
            _ => return,
        },
        _ => return,
    };
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        let error = "App-server is not connected.".to_owned();
        if is_plugin {
            state.plugin_error = error;
        } else {
            state.feature_error = error;
        }
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.extension_scope_saving = Some(menu);
    state.extension_scope_generation = state.extension_scope_generation.wrapping_add(1);
    let generation = state.extension_scope_generation;
    if is_plugin {
        state.plugin_loading = false;
        state.plugin_generation = state.plugin_generation.wrapping_add(1);
        state.plugin_error.clear();
    } else {
        state.feature_loading = false;
        state.feature_generation = state.feature_generation.wrapping_add(1);
        state.feature_error.clear();
    }
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(set_workspace_scope(
                &client,
                addr,
                menu,
                &id,
                all_workspaces,
                workspace_ids,
            ))
        })();
        handle.update(move |state, _| {
            if state.extension_scope_generation != generation {
                return;
            }
            state.extension_scope_saving = None;
            match result {
                Ok((all, ids)) if is_plugin => {
                    if let Some(plugin) = state.plugins.iter_mut().find(|entry| entry.name == id) {
                        plugin.workspace_ids = ids;
                        plugin.all_workspaces = all;
                    }
                }
                Ok((all, ids)) => {
                    if let Some(feature) = state.features.iter_mut().find(|entry| entry.id == id) {
                        feature.workspace_ids = ids;
                        feature.all_workspaces = all;
                    }
                }
                Err(error) if is_plugin => state.plugin_error = error,
                Err(error) => state.feature_error = error,
            }
        });
    });
}

fn start_install(state: &mut State, name: String) {
    if state.plugin_installing.is_some() || state.plugin_uninstalling.is_some() {
        return;
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.plugin_error = "App-server is not connected.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.plugin_error = "App-server is not ready.".to_owned();
        return;
    };
    state.plugin_installing = Some(name.clone());
    state.plugin_error.clear();
    state.plugin_generation = state.plugin_generation.wrapping_add(1);
    state.plugin_loading = false;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(install(&client, addr, &name))
        })();
        handle.update(move |state, _| {
            if state.plugin_installing.as_deref() != Some(name.as_str()) {
                return;
            }
            state.plugin_installing = None;
            match result {
                Ok(plugin) => {
                    if let Some(existing) = state.plugins.iter_mut().find(|item| item.name == name)
                    {
                        *existing = plugin;
                    } else {
                        state.plugins.push(plugin);
                    }
                }
                Err(error)
                    if name == "opencode-browse"
                        && error == "Browse is not installed on the app server." =>
                {
                    state.plugin_browse_setup_open = true;
                    state.plugin_error.clear();
                    start_load(state);
                }
                Err(error) => state.plugin_error = error,
            }
        });
    });
}

#[cfg(windows)]
const BROWSE_INSTALL_COMMAND: &str =
    "& ([scriptblock]::Create((irm https://opencode.ai/browse/install.ps1))) --agent none";
#[cfg(not(windows))]
const BROWSE_INSTALL_COMMAND: &str =
    "curl -fsSL https://opencode.ai/browse/install | bash -s -- --agent none";
#[cfg(windows)]
const BROWSE_PAIR_COMMAND: &str = "& \"$env:USERPROFILE\\.local\\bin\\browse.exe\" pair";
#[cfg(not(windows))]
const BROWSE_PAIR_COMMAND: &str = "browse pair";

fn open_browse_setup(state: &mut State) {
    state.plugin_browse_setup_open = true;
    start_load(state);
}

fn close_browse_setup(state: &mut State) {
    state.plugin_browse_setup_open = false;
}

fn browse_ready(state: &State) -> bool {
    !state.plugin_loading
        && state.plugin_error.is_empty()
        && state.plugin_installing.is_none()
        && matches!(state.connection, ConnectionStatus::Connected { .. })
        && state
            .plugins
            .iter()
            .any(|plugin| plugin.name == "opencode-browse" && plugin.browse_available)
}

pub(crate) fn browse_setup_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let ready = browse_ready(state);
    let installed = state
        .plugins
        .iter()
        .any(|plugin| plugin.name == "opencode-browse" && plugin.installed);
    let status = if state.plugin_loading {
        "Checking Browse on the app server…"
    } else if !state.plugin_error.is_empty() {
        "Could not check Browse. Try again."
    } else if ready {
        "Browse is installed on the app server. Browser connection is checked separately."
    } else {
        "Browse is not installed on the app server."
    };
    let body = col()
        .w_full()
        .gap(14.0)
        .child(
            text("Run this command on the app-server host. The installer guides browser extension pairing. Beale configures the MCP connection, so no other agent needs to be selected.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#b8b8b8"))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .padding(10.0)
                .radius(8.0)
                .fill(theme.color("#282828"))
                .child(
                    text(BROWSE_INSTALL_COMMAND)
                        .grow(1.0)
                        .min_w(0.0)
                        .selectable(true)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#e2e2e2"))
                        .wrap(),
                )
                .child(
                    icon_action_button("browse-install-copy", "Copy Browse install command", &COPY, theme)
                        .on_press_tx(|_: &mut State, tx| tx.copy(BROWSE_INSTALL_COMMAND)),
                ),
        )
        .child(
            text("If the installer says 'Connected to your browser', pairing is complete. If the extension still says it is not paired, run the command below on the app-server host and enter its code in the extension. Keep that browser open when a session uses Browse.")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#b8b8b8"))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .padding(10.0)
                .radius(8.0)
                .fill(theme.color("#282828"))
                .child(
                    text(BROWSE_PAIR_COMMAND)
                        .grow(1.0)
                        .selectable(true)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#e2e2e2")),
                )
                .child(
                    icon_action_button("browse-pair-copy", "Copy Browse pair command", &COPY, theme)
                        .on_press_tx(|_: &mut State, tx| tx.copy(BROWSE_PAIR_COMMAND)),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    text(status)
                        .grow(1.0)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color(if ready { "#a8d5a8" } else { "#b8b8b8" })),
                )
                .child(
                    crate::form_button("Check Again", theme)
                        .key("browse-install-check")
                        .disabled(state.plugin_loading)
                        .on_press(start_load),
                ),
        );
    let mut enable =
        modal_dialog::footer_button(if installed { "Done" } else { "Enable Browse" }, theme)
            .key("browse-install-enable")
            .disabled(!installed && !ready);
    if installed {
        enable = enable.on_press(close_browse_setup);
    } else if ready {
        enable = enable.on_press(|state: &mut State| {
            if browse_ready(state) {
                close_browse_setup(state);
                start_install(state, "opencode-browse".to_owned());
            }
        });
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            modal_dialog::footer_button("Cancel", theme)
                .key("browse-install-cancel")
                .on_press(close_browse_setup),
        )
        .child(enable);
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "browse-install-dialog",
            title: "Set Up OpenCode Browse",
            width: 600.0,
            focus_return: "plugin-toggle-opencode-browse",
        },
        body,
        actions,
        theme,
        close_browse_setup,
    )
}

fn start_uninstall(state: &mut State, name: String) {
    if state.plugin_installing.is_some() || state.plugin_uninstalling.is_some() {
        return;
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.plugin_error = "App-server is not connected.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.plugin_error = "App-server is not ready.".to_owned();
        return;
    };
    state.plugin_uninstalling = Some(name.clone());
    state.plugin_error.clear();
    state.plugin_generation = state.plugin_generation.wrapping_add(1);
    state.plugin_loading = false;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize connection".to_owned())?;
            runtime.block_on(uninstall(&client, addr, &name))
        })();
        handle.update(move |state, _| {
            if state.plugin_uninstalling.as_deref() != Some(name.as_str()) {
                return;
            }
            state.plugin_uninstalling = None;
            match result {
                Ok(plugin) => {
                    if let Some(existing) = state.plugins.iter_mut().find(|item| item.name == name)
                    {
                        *existing = plugin;
                    } else {
                        state.plugins.push(plugin);
                    }
                }
                Err(error) => state.plugin_error = error,
            }
        });
    });
}

pub(crate) fn sidenav_items(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut items = col().w_full().gap(2.0);
    for section in ExtensionSection::ALL {
        let active =
            state.primary_view == PrimaryView::Extensions && state.extensions_section == section;
        items = items.child(
            row()
                .key(section.key())
                .role("button")
                .label(section.label())
                .w_full()
                .h(crate::design::SIDENAV_ROW_HEIGHT)
                .px(8.0)
                .center_y()
                .gap(12.0)
                .radius(8.0)
                .fill(if active {
                    theme.subtle_accent()
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_press(move |state: &mut State| {
                    state.navigate_to(ViewLocation::Extensions(
                        section,
                        state.plugin_tab,
                        state.feature_tab,
                    ));
                })
                .child(icon(section.glyph(), 16.0).color(theme.color(if active {
                    SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#bdbdbd"
                })))
                .child(
                    text(section.label())
                        .font(ui_font(14.0, if active { 550.0 } else { 400.0 }))
                        .color(theme.color(if active {
                            SIDENAV_ACTIVE_FOREGROUND
                        } else {
                            "#c8c8c8"
                        })),
                ),
        );
    }
    items
}

fn tab_button(tab: PluginTab, selected: bool, compact: bool, theme: ThemeStyle<'_>) -> El {
    let glyph = match tab {
        PluginTab::All => &PLUGINS,
        PluginTab::Available => &PLUS,
        PluginTab::Installed => &crate::icons::CHECK,
    };
    let button = if compact {
        crate::design::segmented_icon_tab(tab.label(), glyph, selected, theme)
    } else {
        crate::design::segmented_tab(tab.label(), Some(glyph), selected, true, theme)
    };
    button.key(tab.key()).on_press(move |state: &mut State| {
        state.navigate_to(ViewLocation::Extensions(
            ExtensionSection::Plugins,
            tab,
            state.feature_tab,
        ));
    })
}

fn plugin_rows(state: &State) -> impl Iterator<Item = (usize, &PluginEntry)> {
    state
        .plugins
        .iter()
        .enumerate()
        .filter(|(_, plugin)| match state.plugin_tab {
            PluginTab::All => true,
            PluginTab::Available => !plugin.installed,
            PluginTab::Installed => plugin.installed,
        })
}

fn feature_tab_button(tab: FeatureTab, selected: bool, compact: bool, theme: ThemeStyle<'_>) -> El {
    let glyph = match tab {
        FeatureTab::All => &FEATURES,
        FeatureTab::Available => &PLUS,
        FeatureTab::Enabled => &crate::icons::CHECK,
    };
    let button = if compact {
        crate::design::segmented_icon_tab(tab.label(), glyph, selected, theme)
    } else {
        crate::design::segmented_tab(tab.label(), Some(glyph), selected, true, theme)
    };
    button.key(tab.key()).on_press(move |state: &mut State| {
        state.navigate_to(ViewLocation::Extensions(
            ExtensionSection::Features,
            state.plugin_tab,
            tab,
        ));
    })
}

fn feature_rows(state: &State) -> impl Iterator<Item = (usize, &FeatureEntry)> {
    state
        .features
        .iter()
        .enumerate()
        .filter(|(_, feature)| match state.feature_tab {
            FeatureTab::All => true,
            FeatureTab::Available => !feature.enabled,
            FeatureTab::Enabled => feature.enabled,
        })
}

fn workspace_scope(state: &State, menu: SelectionMenu) -> Option<(bool, &[String])> {
    match menu {
        SelectionMenu::PluginWorkspaces { index } => state
            .plugins
            .get(index)
            .filter(|plugin| plugin.installed)
            .map(|plugin| (plugin.all_workspaces, plugin.workspace_ids.as_slice())),
        SelectionMenu::FeatureWorkspaces { index } => state
            .features
            .get(index)
            .filter(|feature| feature.enabled)
            .map(|feature| (feature.all_workspaces, feature.workspace_ids.as_slice())),
        _ => None,
    }
}

pub(crate) fn workspace_scope_items(
    state: &State,
    menu: SelectionMenu,
) -> Vec<in_place_menu::MenuItem> {
    let Some((all_workspaces, scope)) = workspace_scope(state, menu) else {
        return Vec::new();
    };
    std::iter::once(in_place_menu::MenuItem {
        value: String::new(),
        label: "All Workspaces".to_owned(),
        detail: None,
        selected: all_workspaces,
    })
    .chain(
        state
            .workspaces
            .iter()
            .map(|workspace| in_place_menu::MenuItem {
                value: workspace.id.clone(),
                label: workspace.name.clone(),
                detail: None,
                selected: scope.contains(&workspace.id),
            }),
    )
    .collect()
}

pub(crate) fn next_workspace_scope(
    state: &State,
    menu: SelectionMenu,
    value: &str,
) -> Option<(bool, Vec<String>)> {
    let (all_workspaces, scope) = workspace_scope(state, menu)?;
    if value.is_empty() {
        return Some((true, Vec::new()));
    }
    if !state
        .workspaces
        .iter()
        .any(|workspace| workspace.id == value)
    {
        return None;
    }
    if all_workspaces {
        return Some((false, vec![value.to_owned()]));
    }
    let mut next = scope.to_vec();
    if let Some(index) = next.iter().position(|id| id == value) {
        next.remove(index);
    } else {
        next.push(value.to_owned());
    }
    Some((false, next))
}

pub(crate) fn workspace_scope_label(state: &State, all_workspaces: bool, ids: &[String]) -> String {
    if all_workspaces {
        return "All Workspaces".to_owned();
    }
    match ids {
        [] => "No Workspaces".to_owned(),
        [id] => state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == *id)
            .map_or_else(
                || "1 Workspace".to_owned(),
                |workspace| workspace.name.clone(),
            ),
        _ => format!("{} Workspaces", ids.len()),
    }
}

pub(crate) fn workspace_scope_button(
    label: String,
    open: bool,
    action: impl Fn(&mut State) + 'static,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    row()
        .role("button")
        .label(format!("Workspace scope: {label}"))
        .h(26.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .radius(8.0)
        .continuous_corners()
        .fill(if open {
            color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .hover(color("#414141"))
        .child(
            text(label)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 400.0))
                .color(color("#b8b8b8")),
        )
        .child(icon(if open { &CHEVRON_UP } else { &CHEVRON_DOWN }, 13.0).color(color("#b8b8b8")))
        .on_press(action)
}

fn stat_row(label: &'static str, value: impl ToString, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .h(32.0)
        .center_y()
        .child(
            text(label)
                .grow(1.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        )
        .child(
            text(value.to_string())
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#f2f2f2")),
        )
}

fn stat_block(rows: impl IntoIterator<Item = El>, theme: ThemeStyle<'_>) -> El {
    let divider = || el().w_full().h(1.0).fill(theme.color("#303030"));
    let mut block = col().w_full().mt(16.0).child(divider());
    for row in rows {
        block = block.child(row);
    }
    block.child(divider())
}

fn extension_mark(
    glyph: &'static Icon,
    size: f32,
    background: &str,
    foreground: &str,
    theme: ThemeStyle<'_>,
) -> El {
    el().size(40.0, 40.0)
        .radius(12.0)
        .continuous_corners()
        .fill(theme.color(background))
        .center()
        .child(icon(glyph, size).color(theme.color(foreground)))
}

fn plugin_mark(name: &str, theme: ThemeStyle<'_>) -> El {
    let glyph = if name == "opencode-browse" {
        &OPENCODE_BROWSE
    } else {
        &PLUGINS
    };
    let size = if name == "opencode-browse" {
        24.0
    } else {
        23.0
    };
    extension_mark(glyph, size, "#303030", "#e2e2e2", theme)
}

fn feature_mark(id: &str, theme: ThemeStyle<'_>) -> El {
    use crate::icons::*;
    let glyph = match id {
        "goal-mode" => &TARGET,
        "fleet" => &FLEET,
        "findings" => &FINDINGS,
        "surfaces" => &WORKSPACE_SURFACES,
        "tracking" => &TRACKING,
        "webfetch" => &FLEET_BROWSER,
        "agent-feedback" => &CHAT_BUBBLE,
        _ => &FEATURES,
    };
    el().size(40.0, 40.0)
        .center()
        .radius(11.0)
        .fill(theme.subtle_accent())
        .child(icon(glyph, 21.0).color(theme.accent()))
}

fn plugin_card(
    index: usize,
    plugin: &PluginEntry,
    state: &State,
    text_width: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let stats = stat_block(
        [
            stat_row("Skills", plugin.skills, theme).key(format!("plugin-skills-{}", plugin.name)),
            stat_row("MCP Servers", plugin.mcp_servers, theme)
                .key(format!("plugin-mcp-servers-{}", plugin.name)),
        ],
        theme,
    );
    let available = matches!(state.connection, ConnectionStatus::Connected { .. })
        && state.plugin_installing.is_none()
        && state.plugin_uninstalling.is_none()
        && state.extension_scope_saving.is_none();
    let name = plugin.name.clone();
    let installed = plugin.installed;
    let mut action = toggle_button(
        format!("plugin-toggle-{}", plugin.name),
        format!("{} plugin", plugin.display_name()),
        plugin.installed,
        available,
        theme,
    );
    if available {
        action = action.on_press(move |state: &mut State| {
            if installed {
                start_uninstall(state, name.clone());
            } else if name == "opencode-browse" {
                open_browse_setup(state);
            } else {
                start_install(state, name.clone());
            }
        });
    }
    let info = icon_action_button(
        format!("plugin-manifest-{}", plugin.name),
        format!("View {} plugin manifest", plugin.display_name()),
        &INFO,
        theme,
    )
    .on_press({
        let id = plugin.name.clone();
        move |state: &mut State| start_manifest(state, id.clone())
    });
    let mut card = col()
        .key(format!("plugin-item-{}", plugin.name))
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .h(40.0)
                .gap(10.0)
                .center_y()
                .child(plugin_mark(&plugin.name, theme).key(format!("plugin-logo-{}", plugin.name)))
                .child(
                    crate::design::faded_lines(
                        plugin.display_name(),
                        ui_font(16.0, 600.0),
                        theme.color("#f2f2f2"),
                        2,
                        (text_width - CARD_MARK_WIDTH - 40.0).max(1.0),
                    )
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(info),
        )
        .child(
            crate::design::faded_lines(
                plugin.description.clone(),
                ui_font(13.0, 400.0),
                theme.color("#969696"),
                3,
                text_width,
            )
            .key(format!("plugin-description-{}", plugin.name))
            .mt(10.0),
        )
        .child(el().grow(1.0))
        .child(stats)
        .child(
            row()
                .w_full()
                .pt(12.0)
                .center_y()
                .child(action)
                .child(if plugin.installed {
                    let menu = SelectionMenu::PluginWorkspaces { index };
                    workspace_scope_button(
                        workspace_scope_label(state, plugin.all_workspaces, &plugin.workspace_ids),
                        state.selection_menu == Some(menu),
                        move |state| crate::toggle_selection_menu(state, menu),
                        theme,
                    )
                    .key(format!("plugin-scope-{index}"))
                    .ml(5.0)
                    .max_w(160.0)
                } else {
                    el().size(0.0, 0.0)
                })
                .child(el().grow(1.0)),
        );
    if plugin.name == "opencode-browse" && plugin.installed {
        card = card.child(
            crate::form_button("Connect Browser", theme)
                .key("browse-connect-browser")
                .mt(8.0)
                .on_press(open_browse_setup),
        );
    }
    card
}

/// Card mark (40) plus its gap (10) beside a card title.
const CARD_MARK_WIDTH: f32 = 50.0;
const CARD_GAP: f32 = 16.0;
const CARD_PADDING: f32 = 12.0;

fn card_text_width(page_width: f32) -> f32 {
    crate::design::grid_card_text_width(
        page_width,
        plugin_columns(page_width),
        CARD_GAP,
        CARD_PADDING,
    )
}

fn plugin_columns(page_width: f32) -> usize {
    const MIN_CARD_WIDTH: f32 = 250.0;
    const GAP: f32 = 16.0;
    ((page_width + GAP) / (MIN_CARD_WIDTH + GAP))
        .floor()
        .clamp(1.0, 4.0) as usize
}

fn plugins(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> Vec<El> {
    let tab_widths =
        PluginTab::ALL.map(|tab| crate::design::segmented_tab_width(tab.label(), true));
    let compact = page_width
        < crate::titled_view_tabs_width(
            "Plugins",
            crate::design::segmented_group_width(&tab_widths),
        ) + 38.0;
    let mut tabs = crate::design::segmented_control(theme)
        .key("plugin-view-tabs")
        .label("Plugin views");
    for tab in PluginTab::ALL {
        tabs = tabs.child(tab_button(tab, state.plugin_tab == tab, compact, theme));
    }
    let tabs = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(crate::titled_view_tabs("Plugins", tabs, theme))
        .child(el().grow(1.0))
        .child(
            el().key("plugin-add-source")
                .role("button")
                .label("Add a plugin from an external source")
                .size(26.0, 26.0)
                .center()
                .radius(8.0)
                .continuous_corners()
                .hover(theme.color("#303030"))
                .on_press(|state: &mut State| {
                    state.plugin_add_dialog_open = true;
                    state.plugin_source_edit.clear();
                })
                .child(icon(&PLUS, 17.0).color(theme.color("#c8c8c8"))),
        );
    let mut list = row()
        .key("plugin-cards")
        .w_full()
        .mt(6.0)
        .gaps(16.0, 16.0)
        .equal_columns(plugin_columns(page_width));
    let mut count = 0;
    for (index, plugin) in plugin_rows(state) {
        count += 1;
        list = list.child(plugin_card(
            index,
            plugin,
            state,
            card_text_width(page_width),
            theme,
        ));
    }
    if count == 0 {
        list = list.child(
            text(match state.plugin_tab {
                PluginTab::All => "No plugins found.",
                PluginTab::Available => "No plugins available.",
                PluginTab::Installed => "No plugins installed.",
            })
            .font(ui_font(14.0, 400.0))
            .color(theme.color("#969696"))
            .mt(12.0),
        );
    }
    let mut content = vec![tabs];
    if !state.plugin_error.is_empty() {
        content.push(
            text(state.plugin_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    content.push(list);
    content
}

fn feature_card(
    index: usize,
    feature: &FeatureEntry,
    state: &State,
    text_width: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let stats = stat_block(
        [
            row()
                .key(format!("feature-prompt-extension-{}", feature.id))
                .w_full()
                .h(32.0)
                .center_y()
                .child(
                    text("Prompt Extension")
                        .grow(1.0)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#969696")),
                )
                .child(
                    text(if feature.has_prompt_extension {
                        "Yes"
                    } else {
                        "No"
                    })
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#f2f2f2")),
                ),
            stat_row("Tools", feature_tool_count_label(feature), theme)
                .key(format!("feature-tools-{}", feature.id)),
        ],
        theme,
    );
    let available = matches!(state.connection, ConnectionStatus::Connected { .. })
        && !state.feature_busy
        && state.feature_error.is_empty()
        && state.extension_scope_saving.is_none();
    let next_enabled = !feature.enabled;
    let id = feature.id.clone();
    let mut action = toggle_button(
        format!("feature-toggle-{}", feature.id),
        format!("Enable {}", feature.name),
        feature.enabled,
        available,
        theme,
    );
    if available {
        action = action.on_press(move |state: &mut State| {
            start_feature_toggle(state, id.clone(), next_enabled);
        });
    }
    let info = icon_action_button(
        format!("feature-details-{}", feature.id),
        format!("View {} feature details", feature.name),
        &INFO,
        theme,
    )
    .on_press({
        let id = feature.id.clone();
        move |state: &mut State| start_feature_details(state, id.clone())
    });
    col()
        .key(format!("feature-item-{}", feature.id))
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .h(40.0)
                .gap(10.0)
                .center_y()
                .child(feature_mark(&feature.id, theme).key(format!("feature-logo-{}", feature.id)))
                .child(
                    crate::design::faded_lines(
                        feature.name.clone(),
                        ui_font(16.0, 600.0),
                        theme.color("#f2f2f2"),
                        2,
                        (text_width - CARD_MARK_WIDTH - 40.0).max(1.0),
                    )
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(info),
        )
        .child(
            crate::design::faded_lines(
                feature.description.clone(),
                ui_font(13.0, 400.0),
                theme.color("#969696"),
                3,
                text_width,
            )
            .mt(10.0),
        )
        .child(el().grow(1.0))
        .child(stats)
        .child(
            row()
                .w_full()
                .pt(12.0)
                .center_y()
                .child(action)
                .child(if feature.enabled {
                    let menu = SelectionMenu::FeatureWorkspaces { index };
                    workspace_scope_button(
                        workspace_scope_label(
                            state,
                            feature.all_workspaces,
                            &feature.workspace_ids,
                        ),
                        state.selection_menu == Some(menu),
                        move |state| crate::toggle_selection_menu(state, menu),
                        theme,
                    )
                    .key(format!("feature-scope-{index}"))
                    .ml(5.0)
                    .max_w(160.0)
                } else {
                    el().size(0.0, 0.0)
                })
                .child(el().grow(1.0)),
        )
}

fn feature_tool_count_label(feature: &FeatureEntry) -> String {
    if feature.min_tool_count == feature.max_tool_count {
        feature.max_tool_count.to_string()
    } else {
        format!("{}-{}", feature.min_tool_count, feature.max_tool_count)
    }
}

fn features(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> Vec<El> {
    let tab_widths =
        FeatureTab::ALL.map(|tab| crate::design::segmented_tab_width(tab.label(), true));
    let compact = page_width
        < crate::titled_view_tabs_width(
            "Features",
            crate::design::segmented_group_width(&tab_widths),
        );
    let mut tabs = crate::design::segmented_control(theme)
        .key("feature-view-tabs")
        .label("Feature views");
    for tab in FeatureTab::ALL {
        tabs = tabs.child(feature_tab_button(
            tab,
            state.feature_tab == tab,
            compact,
            theme,
        ));
    }
    let mut cards = row()
        .key("feature-cards")
        .w_full()
        .mt(6.0)
        .gaps(16.0, 16.0)
        .equal_columns(plugin_columns(page_width));
    let mut count = 0;
    for (index, feature) in feature_rows(state) {
        count += 1;
        cards = cards.child(feature_card(
            index,
            feature,
            state,
            card_text_width(page_width),
            theme,
        ));
    }
    if count == 0 {
        cards = cards.child(
            text(match state.feature_tab {
                FeatureTab::All => "No features found.",
                FeatureTab::Available => "No features available.",
                FeatureTab::Enabled => "No features enabled.",
            })
            .font(ui_font(14.0, 400.0))
            .color(theme.color("#969696"))
            .mt(12.0),
        );
    }
    let mut content = vec![crate::titled_view_tabs("Features", tabs, theme)];
    if !state.feature_error.is_empty() {
        content.push(
            text(state.feature_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    content.push(cards);
    content
}

fn research_kits(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> Vec<El> {
    let mut cards = row()
        .key("research-kit-cards")
        .w_full()
        .mt(6.0)
        .gaps(16.0, 16.0)
        .equal_columns(plugin_columns(page_width));
    for kit in crate::workspace_creation::ResearchKit::ALL {
        let enabled = kit.enabled(state);
        let mut toggle = toggle_button(
            format!("research-kit-toggle-{}", kit.id()),
            format!("{} Research Kit", kit.name()),
            enabled,
            matches!(state.connection, ConnectionStatus::Connected { .. })
                && !state.research_kit_busy,
            theme,
        );
        if matches!(state.connection, ConnectionStatus::Connected { .. })
            && !state.research_kit_busy
        {
            toggle =
                toggle.on_press(move |state: &mut State| start_research_kit_toggle(state, kit));
        }
        let description = match kit {
            crate::workspace_creation::ResearchKit::HackerOne => {
                "Import a public HackerOne program's complete structured scope, policy, and rules into a new workspace draft."
            }
            crate::workspace_creation::ResearchKit::Bugcrowd => {
                "Import a public Bugcrowd engagement's published brief, grouped scope, and rules into a new workspace draft."
            }
        };
        let card = col()
            .key(format!("research-kit-item-{}", kit.id()))
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .pt(16.0)
            .pb(14.0)
            .radius(crate::design::CARD_RADIUS)
            .continuous_corners()
            .border(1.0, theme.color("#2a2a2a"))
            .child(
                row()
                    .w_full()
                    .h(40.0)
                    .gap(10.0)
                    .center_y()
                    .child(feature_mark(kit.id(), theme))
                    .child(
                        text(kit.name())
                            .font(ui_font(16.0, 600.0))
                            .color(theme.color("#f2f2f2")),
                    ),
            )
            .child(
                crate::design::faded_lines(
                    description,
                    ui_font(13.0, 400.0),
                    theme.color("#969696"),
                    3,
                    card_text_width(page_width),
                )
                .mt(10.0),
            )
            .child(el().grow(1.0))
            .child(stat_block(
                [
                    stat_row("Source", "Public program", theme),
                    stat_row("Model Review", "Yes", theme),
                    stat_row(
                        "Availability",
                        if enabled { "Enabled" } else { "Disabled" },
                        theme,
                    ),
                ],
                theme,
            ))
            .child(row().w_full().pt(12.0).center_y().child(toggle));
        cards = cards.child(card);
    }
    let mut content = vec![crate::tab_view_title("Research Kits", theme)];
    if !state.research_kit_error.is_empty() {
        content.push(
            text(state.research_kit_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    content.push(cards);
    content
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> Vec<El> {
    match state.extensions_section {
        ExtensionSection::Plugins => plugins(state, theme, page_width),
        ExtensionSection::Features => features(state, theme, page_width),
        ExtensionSection::ResearchKits => research_kits(state, theme, page_width),
    }
}

fn close_add_dialog(state: &mut State) {
    state.plugin_add_dialog_open = false;
    state.plugin_source_edit.clear();
}

pub(crate) fn add_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            text("Plugin source")
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            field(
                &state.plugin_source_edit,
                "plugin-source-input",
                "Git URL or local directory",
                theme,
                |state| &mut state.plugin_source_edit,
            )
            .w_full(),
        )
        .child(
            text("Agent Plugins packages use a plugin.json manifest at their root. Source registration and installation will be connected to the app-server in a later step.")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696"))
                .wrap(),
        );
    let actions = row().w_full().child(el().grow(1.0)).child(
        crate::modal_dialog::footer_button("Close", theme)
            .key("plugin-source-close")
            .on_press(close_add_dialog),
    );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "plugin-source-dialog",
            title: "Add a Plugin",
            width: 560.0,
            focus_return: "plugin-add-source",
        },
        body,
        actions,
        theme,
        close_add_dialog,
    )
}

fn close_manifest_dialog(state: &mut State) {
    state.plugin_manifest_generation = state.plugin_manifest_generation.wrapping_add(1);
    state.plugin_manifest_name = None;
    state.plugin_manifest_text.clear();
    state.plugin_manifest_tool_names.clear();
    state.plugin_manifest_error.clear();
    state.plugin_manifest_loading = false;
}

pub(crate) fn manifest_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let name = state.plugin_manifest_name.as_deref().unwrap_or_default();
    let content = if state.plugin_manifest_loading {
        "Loading manifest…".to_owned()
    } else if !state.plugin_manifest_error.is_empty() {
        state.plugin_manifest_error.clone()
    } else {
        state.plugin_manifest_text.clone()
    };
    let mut body = col().w_full().gap(12.0).child(
        text(name.to_owned())
            .font(ui_font(14.0, 550.0))
            .color(theme.color("#e2e2e2")),
    );
    if state.plugin_manifest_error.is_empty() {
        let mut tools = col().w_full().gap(4.0);
        let tool_names = &state.plugin_manifest_tool_names;
        if tool_names.is_empty() {
            tools = tools.child(
                text(if state.plugin_manifest_loading {
                    "Loading tools…"
                } else if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
                    "Connect to the app-server to load tools"
                } else {
                    "No tools discovered"
                })
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#a8a8a8")),
            );
        } else {
            for name in tool_names {
                tools = tools.child(
                    text(name.clone())
                        .selectable(true)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#c8c8c8")),
                );
            }
        }
        body = body.child(
            col()
                .key("plugin-manifest-tools")
                .w_full()
                .gap(6.0)
                .child(
                    text("Tools")
                        .font(ui_font(14.0, 550.0))
                        .color(theme.color("#e2e2e2")),
                )
                .child(tools.max_h(150.0).scroll(ScrollSpec {
                    stick_bottom: false,
                })),
        );
    }
    body = body.child(
        col()
            .key("plugin-manifest-content")
            .w_full()
            .max_h(300.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                text(content)
                    .selectable(true)
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color(if state.plugin_manifest_error.is_empty() {
                        "#c8c8c8"
                    } else {
                        "#e07676"
                    }))
                    .wrap(),
            ),
    );
    let actions = row().w_full().child(el().grow(1.0)).child(
        crate::modal_dialog::footer_button("Close", theme)
            .key("plugin-manifest-close")
            .on_press(close_manifest_dialog),
    );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "plugin-manifest-dialog",
            title: "Plugin Manifest",
            width: 620.0,
            focus_return: "plugin-tab-all",
        },
        body,
        actions,
        theme,
        close_manifest_dialog,
    )
}

fn close_feature_details_dialog(state: &mut State) {
    state.feature_details_generation = state.feature_details_generation.wrapping_add(1);
    state.feature_details_id = None;
    state.feature_details = None;
    state.feature_details_loading = false;
    state.feature_details_error.clear();
}

pub(crate) fn feature_details_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let id = state.feature_details_id.as_deref().unwrap_or_default();
    let feature = state.features.iter().find(|item| item.id == id);
    let details = state.feature_details.as_ref();
    let selected_mode = details.and_then(|details| {
        details
            .modes
            .iter()
            .find(|mode| mode.mode == state.feature_details_mode as i32)
            .or_else(|| details.modes.first())
    });
    let tool_names = selected_mode.map_or_else(
        || details.map_or(&[][..], |details| details.tool_names.as_slice()),
        |mode| mode.tool_names.as_slice(),
    );
    let prompt_extension = selected_mode.map_or_else(
        || details.map_or("", |details| details.prompt_extension.as_str()),
        |mode| mode.prompt_extension.as_str(),
    );
    let name = details.map_or_else(
        || feature.map_or("Feature", |item| item.name.as_str()),
        |item| item.name.as_str(),
    );
    let description = details.map_or_else(
        || feature.map_or("", |item| item.description.as_str()),
        |item| item.description.as_str(),
    );
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            text(name.to_owned())
                .font(ui_font(16.0, 600.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            text(description.to_owned())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#bdbdbd"))
                .wrap(),
        );
    if details.is_some_and(|details| !details.modes.is_empty()) {
        let mut tabs = crate::design::segmented_control(theme).key("feature-mode-tabs");
        for mode in WorkspaceMode::ALL {
            let label = mode.label().trim_end_matches(" Mode");
            tabs = tabs.child(
                crate::design::segmented_tab(
                    label,
                    None,
                    state.feature_details_mode == mode,
                    true,
                    theme,
                )
                .key(format!("feature-mode-{}", mode as i32))
                .on_press(move |state: &mut State| state.feature_details_mode = mode),
            );
        }
        body = body.child(tabs);
    }
    if !state.feature_details_error.is_empty() {
        body = body.child(
            text(state.feature_details_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676"))
                .wrap(),
        );
    } else {
        let mut tools = col().w_full().gap(4.0);
        if state.feature_details_loading {
            tools = tools.child(
                text("Loading tools…")
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#a8a8a8")),
            );
        } else if details.is_some() {
            if tool_names.is_empty() {
                tools = tools.child(
                    text("No tools")
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#a8a8a8")),
                );
            } else {
                for (row_index, names) in tool_names.chunks(2).enumerate() {
                    let mut tool_row = row().w_full().gap(12.0).child(
                        text(names[0].clone())
                            .key(format!("feature-details-tool-{}", row_index * 2))
                            .grow(1.0)
                            .min_w(0.0)
                            .selectable(true)
                            .wrap()
                            .font(ui_font(13.0, 400.0))
                            .color(theme.color("#c8c8c8")),
                    );
                    tool_row = tool_row.child(if let Some(name) = names.get(1) {
                        text(name.clone())
                            .key(format!("feature-details-tool-{}", row_index * 2 + 1))
                            .grow(1.0)
                            .min_w(0.0)
                            .selectable(true)
                            .wrap()
                            .font(ui_font(13.0, 400.0))
                            .color(theme.color("#c8c8c8"))
                    } else {
                        el().grow(1.0)
                    });
                    tools = tools.child(tool_row);
                }
            }
        }
        body = body
            .child(
                text(details.map_or_else(
                    || "Tools".to_owned(),
                    |_| format!("Tools ({})", tool_names.len()),
                ))
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#e2e2e2")),
            )
            .child(tools.key("feature-details-tools"));
    }
    if state.feature_details_error.is_empty()
        && (state.feature_details_loading && feature.is_some_and(|item| item.has_prompt_extension)
            || !prompt_extension.is_empty())
    {
        let content = if state.feature_details_loading {
            "Loading prompt extension…"
        } else {
            prompt_extension
        };
        body = body
            .child(
                text("Prompt Extension")
                    .font(ui_font(14.0, 550.0))
                    .color(theme.color("#e2e2e2")),
            )
            .child(
                col()
                    .key("feature-details-prompt")
                    .w_full()
                    .max_h(300.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(
                        text(content.to_owned())
                            .selectable(true)
                            .font(ui_font(13.0, 400.0))
                            .color(theme.color("#c8c8c8"))
                            .wrap(),
                    ),
            );
    }
    let actions = row().w_full().child(el().grow(1.0)).child(
        crate::modal_dialog::footer_button("Close", theme)
            .key("feature-details-close")
            .on_press(close_feature_details_dialog),
    );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "feature-details-dialog",
            title: "Feature Details",
            width: 620.0,
            focus_return: "extensions-features",
        },
        body,
        actions,
        theme,
        close_feature_details_dialog,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn feature_details_shows_all_counted_tools_without_an_inner_scroll_cap() {
        let mut state = crate::visual_preview::fixture("features");
        let id = beale_findings::FEATURE_ID.to_owned();
        state.feature_details_id = Some(id.clone());
        state.feature_details = Some(FeatureDetailsResponse {
            id,
            name: "Example feature".into(),
            description: "Synthetic tool catalog".into(),
            tool_names: (1..=19)
                .map(|number| format!("example_tool_{number:02}"))
                .collect(),
            ..Default::default()
        });
        let mut runtime = Runtime::new(state, crate::view, (900.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (list, _) = runtime.presented("feature-details-tools").unwrap();
        let (last, _) = runtime.presented("feature-details-tool-18").unwrap();
        assert!(list[3] > 150.0);
        assert!(last[1] + last[3] <= list[1] + list[3] + 1.0);
        assert!((0..19).all(|index| {
            runtime
                .find(&format!("feature-details-tool-{index}"))
                .is_some()
        }));
        let last_visible = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("feature-details-tool-18"))
            .unwrap()
            .visible;
        assert!(last_visible[3] > 0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("Tools (19)"))
        );
    }

    #[test]
    fn feature_details_tabs_show_only_the_selected_research_mode() {
        let mut state = crate::visual_preview::fixture("features");
        state.feature_details_id = Some(beale_findings::FEATURE_ID.to_owned());
        state.feature_details_mode = WorkspaceMode::Mathematics;
        state.feature_details = Some(FeatureDetailsResponse {
            id: beale_findings::FEATURE_ID.to_owned(),
            name: "Example feature".into(),
            description: "Synthetic tool catalog".into(),
            modes: vec![
                beale_contracts::v1::FeatureModeDetails {
                    mode: WorkspaceMode::Security as i32,
                    prompt_extension: "Security guidance".into(),
                    tool_names: vec!["findings_verify".into()],
                },
                beale_contracts::v1::FeatureModeDetails {
                    mode: WorkspaceMode::Mathematics as i32,
                    prompt_extension: "Mathematics guidance".into(),
                    tool_names: vec!["research_findings_assess".into()],
                },
            ],
            ..Default::default()
        });
        let mut runtime = Runtime::new(state, crate::view, (900.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("feature-mode-tabs").is_some());
        assert!(runtime.find("feature-mode-1").is_some());
        let (first_tab, _) = runtime.presented("feature-mode-0").unwrap();
        let (last_tab, _) = runtime.presented("feature-mode-5").unwrap();
        assert!((first_tab[1] - last_tab[1]).abs() < 1.0);
        let text = runtime
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .collect::<Vec<_>>();
        assert!(text.iter().any(|value| value == "Mathematics"));
        assert!(text.iter().any(|value| value == "research_findings_assess"));
        assert!(text.iter().any(|value| value == "Mathematics guidance"));
        assert!(!text.iter().any(|value| value == "findings_verify"));
        assert!(!text.iter().any(|value| value == "Security guidance"));
    }

    #[test]
    fn no_plugins_are_bundled() {
        assert!(bundled_plugins().is_empty());
    }

    #[test]
    fn browse_setup_waits_for_host_detection_before_enabling() {
        #[cfg(windows)]
        assert_eq!(
            BROWSE_PAIR_COMMAND,
            "& \"$env:USERPROFILE\\.local\\bin\\browse.exe\" pair"
        );
        let mut state = crate::visual_preview::fixture("plugins");
        state.connection = ConnectionStatus::Connected {
            major: beale_contracts::PROTOCOL_MAJOR,
            minor: beale_contracts::PROTOCOL_MINOR,
        };
        state.plugins.push(PluginEntry {
            name: "opencode-browse".into(),
            description: "Example browser plugin".into(),
            installed: false,
            browse_available: false,
            skills: 1,
            mcp_servers: 1,
            workspace_ids: Vec::new(),
            all_workspaces: true,
        });
        state.plugin_browse_setup_open = true;
        assert!(!browse_ready(&state));
        let mut runtime = Runtime::new(state, crate::view, (900.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("browse-install-copy").is_some());
        assert!(runtime.find("browse-pair-copy").is_some());
        assert!(runtime.find("browse-install-cancel").is_some());
        let (x, y) = runtime.find("browse-install-enable").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        assert!(runtime.state.plugin_browse_setup_open);

        runtime.state.plugins[0].browse_available = true;
        assert!(browse_ready(&runtime.state));
        runtime.state.plugin_loading = true;
        assert!(!browse_ready(&runtime.state));

        runtime.state.plugin_loading = false;
        runtime.state.plugin_browse_setup_open = false;
        runtime.state.plugins[0].installed = true;
        runtime.frame(0.0);
        assert!(runtime.find("browse-connect-browser").is_some());
    }

    #[test]
    fn plugin_tabs_partition_the_full_catalog() {
        let mut state = State {
            plugins: vec![
                PluginEntry {
                    name: "example-one".to_owned(),
                    description: "First example".to_owned(),
                    installed: false,
                    browse_available: false,
                    skills: 1,
                    mcp_servers: 0,
                    workspace_ids: Vec::new(),
                    all_workspaces: true,
                },
                PluginEntry {
                    name: "example-two".to_owned(),
                    description: "Second example".to_owned(),
                    installed: true,
                    browse_available: false,
                    skills: 1,
                    mcp_servers: 0,
                    workspace_ids: Vec::new(),
                    all_workspaces: true,
                },
            ],
            ..State::default()
        };
        assert_eq!(state.plugin_tab, PluginTab::All);
        assert_eq!(plugin_rows(&state).count(), 2);
        state.plugin_tab = PluginTab::Available;
        assert_eq!(
            plugin_rows(&state)
                .map(|(_, plugin)| plugin.name.as_str())
                .collect::<Vec<_>>(),
            ["example-one"]
        );
        state.plugin_tab = PluginTab::Installed;
        assert_eq!(
            plugin_rows(&state)
                .map(|(_, plugin)| plugin.name.as_str())
                .collect::<Vec<_>>(),
            ["example-two"]
        );
    }

    #[test]
    fn webfetch_defaults_enabled_with_search_and_fetch_tools() {
        let features = bundled_features();
        let feature = features
            .iter()
            .find(|feature| feature.id == beale_webfetch::FEATURE_ID)
            .unwrap();
        assert_eq!(feature.name, "Webfetch");
        assert_eq!(feature.tool_count, 2);
        assert_eq!(feature_tool_count_label(feature), "2");
        assert!(feature.enabled);
        assert!(feature.has_prompt_extension);
        assert!(feature.all_workspaces);
    }

    #[test]
    fn mode_specific_feature_cards_show_tool_ranges() {
        let features = bundled_features();
        let findings = features
            .iter()
            .find(|feature| feature.id == beale_findings::FEATURE_ID)
            .unwrap();
        let surfaces = features
            .iter()
            .find(|feature| feature.id == beale_surfaces::FEATURE_ID)
            .unwrap();
        assert_eq!(feature_tool_count_label(findings), "6-13");
        assert_eq!(feature_tool_count_label(surfaces), "4-7");
    }

    #[test]
    fn feature_tabs_partition_the_full_catalog() {
        let mut state = State {
            features: bundled_features(),
            ..State::default()
        };
        let total = state.features.len();
        assert_eq!(state.feature_tab, FeatureTab::All);
        assert_eq!(feature_rows(&state).count(), total);
        state.feature_tab = FeatureTab::Available;
        assert_eq!(feature_rows(&state).count(), 0);
        state.feature_tab = FeatureTab::Enabled;
        assert_eq!(feature_rows(&state).count(), total);
        state.features[0].enabled = false;
        assert_eq!(feature_rows(&state).count(), total - 1);
        state.feature_tab = FeatureTab::Available;
        assert_eq!(feature_rows(&state).count(), 1);
        state.feature_tab = FeatureTab::All;
        assert_eq!(feature_rows(&state).count(), total);
    }

    #[test]
    fn standard_harness_components_are_not_optional_features() {
        assert!(
            bundled_features()
                .iter()
                .all(|feature| !matches!(feature.id.as_str(), "goal-mode" | "fleet" | "tracking"))
        );
    }

    #[test]
    fn workspace_scope_menu_selects_multiple_workspaces() {
        let first = uuid::Uuid::from_u128(1).to_string();
        let second = uuid::Uuid::from_u128(2).to_string();
        let mut state = State::default();
        state.plugins.push(PluginEntry {
            name: "example-plugin".to_owned(),
            description: "Example plugin".to_owned(),
            installed: true,
            browse_available: false,
            skills: 0,
            mcp_servers: 0,
            workspace_ids: Vec::new(),
            all_workspaces: true,
        });
        state.features[0].enabled = true;
        state.workspaces = [(&first, "Example A"), (&second, "Example B")]
            .into_iter()
            .map(|(id, name)| beale_contracts::v1::WorkspaceSummary {
                mode: 0,
                logo_rgba: Vec::new(),
                id: id.clone(),
                name: name.to_owned(),
                directory: format!("example-{name}"),
            })
            .collect();
        let menu = SelectionMenu::PluginWorkspaces { index: 0 };
        assert!(workspace_scope_items(&state, menu)[0].selected);
        assert_eq!(
            next_workspace_scope(&state, menu, &first),
            Some((false, vec![first.clone()]))
        );
        state.plugins[0].all_workspaces = false;
        state.plugins[0].workspace_ids = vec![first.clone()];
        assert!(workspace_scope_items(&state, menu)[1].selected);
        assert_eq!(
            next_workspace_scope(&state, menu, &second),
            Some((false, vec![first.clone(), second.clone()]))
        );
        assert_eq!(
            next_workspace_scope(&state, menu, &first),
            Some((false, Vec::new()))
        );
        assert_eq!(
            next_workspace_scope(&state, menu, ""),
            Some((true, Vec::new()))
        );
        assert_eq!(
            workspace_scope_label(&state, false, &state.plugins[0].workspace_ids),
            "Example A"
        );
        let feature_menu = SelectionMenu::FeatureWorkspaces { index: 0 };
        assert!(workspace_scope_items(&state, feature_menu)[0].selected);
    }

    #[test]
    fn manifest_format_requires_matching_plugin_name() {
        let source = r#"{"name":"example-plugin","version":"1.0.0"}"#;
        assert!(
            format_manifest(source, "example-plugin")
                .unwrap()
                .contains("\n")
        );
        assert!(format_manifest(source, "another-plugin").is_err());
        assert!(format_manifest("not JSON", "example-plugin").is_err());
    }
}
