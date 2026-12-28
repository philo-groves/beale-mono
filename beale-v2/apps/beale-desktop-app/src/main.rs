use crate::design::FadeText;
use rune::tok::TextStyle;
use rune::{
    Align, AppSpec, Color, Cursor, Cx, Drag, El, Icon, Key, KeyEvent, Phase, ScrollSpec, Side,
    TextEdit, Transition, Tx, col, el, icon, row, text, text_input,
};
use std::time::{Duration, Instant};

mod appearance;
mod archive_view;
mod automations_view;
mod color_picker;
mod connection;
mod design;
mod desktop_fonts;
mod extensions_view;
mod findings_view;
mod fleet_connection;
mod fleet_view;
mod form_controls;
mod hive_inventory;
mod hive_inventory_view;
mod home_activity;
mod home_sidebar;
mod home_view;
mod icons;
mod in_place_menu;
mod input_history;
#[cfg(target_os = "macos")]
mod macos_status;
mod modal_dialog;
mod new_research;
mod permission_settings;
mod provider_auth;
mod provider_custom;
mod provider_icons;
mod provider_models;
mod provider_usage;
mod quick_chat;
mod research_header;
mod session_coverage;
mod session_heat;
mod session_insights;
mod session_questions;
mod session_recovery;
mod session_sidenav;
mod session_ui;
mod sessions;
mod settings_scroll;
mod subagent_canvas;
mod surface_activity;
mod surface_canvas;
mod surface_transfer;
mod surface_transport;
mod swarm_canvas;
mod swarm_client;
mod swarm_graph;
mod swarm_layout;
mod swarm_routing;
mod token_charts;
mod tracking_data;
mod tracking_view;
mod visual_preview;
mod workspace_creation;
mod workspace_logo;
mod workspace_registration;
mod workspace_surface_layout;
mod workspace_view;
mod workspaces;
use appearance::{
    AppearancePreferences, AppearanceTheme, HeatLevel, InterfaceFont, PaletteColor, TextSize,
    ThemeStyle,
};
use beale_contracts::v1::{
    ArchiveEntry, AuthMethod, DaybreakMode, ProviderId, SessionDetail, SessionStreamEvent,
    SessionStreamKind, SessionSummary, SessionToolDetailPage, SubmitSessionTurnRequest,
    UpdateWorkspaceFoundationRequest, UpdateWorkspaceRulesRequest, WorkspaceDetails,
    WorkspaceFoundation, WorkspaceRules, WorkspaceSummary, WorkspaceSurface,
};
use color_picker::Hsv;
use connection::ConnectionStatus;
use icons::*;
use provider_auth::{Action, AuthStatus, SignInPrompt};
use provider_icons::{ANTHROPIC, GROK, OPENAI, OPENROUTER, ZAI};
use provider_models::ModelCatalog;
use settings_scroll::SettingsScroll;

const PROVIDER_WARNING_COLOR: &str = "#dca15f";
const PROVIDER_ERROR_COLOR: &str = "#e07676";
const HEALTHY_RING_COLOR: &str = "#72b783";

// Rune sizes text per element, so keep the selected scale scoped to one synchronous view build.
thread_local! {
    static RENDER_TEXT_SIZE: std::cell::Cell<TextSize> = const {
        std::cell::Cell::new(TextSize::Standard)
    };
}

struct RenderTextSizeScope(TextSize);

impl RenderTextSizeScope {
    fn enter(size: TextSize) -> Self {
        Self(RENDER_TEXT_SIZE.with(|current| current.replace(size)))
    }
}

impl Drop for RenderTextSizeScope {
    fn drop(&mut self) {
        RENDER_TEXT_SIZE.with(|current| current.set(self.0));
    }
}

fn ui_font(size: f32, weight: f32) -> TextStyle {
    let scale = RENDER_TEXT_SIZE.with(|current| current.get().factor());
    TextStyle::new(size * scale, weight)
}

fn view_title_font() -> TextStyle {
    ui_font(24.0, 600.0)
}

fn tab_view_title(label: &'static str, theme: ThemeStyle<'_>) -> El {
    row().h(40.0).pr(10.0).center_y().child(
        text(label)
            .key(format!(
                "{}-view-title",
                label.to_lowercase().replace(' ', "-")
            ))
            .font(view_title_font())
            .color(theme.color("#f2f2f2")),
    )
}

fn titled_view_tabs(label: &'static str, tabs: El, theme: ThemeStyle<'_>) -> El {
    row()
        .center_y()
        .flex_wrap()
        .gap(12.0)
        .child(tab_view_title(label, theme))
        .child(tabs)
}

fn titled_view_tabs_width(label: &str, tabs_width: f32) -> f32 {
    rune::text::measure(label, &[], view_title_font(), None).0 + 22.0 + tabs_width
}

fn form_label_font() -> TextStyle {
    ui_font(14.0, 550.0)
}

#[cfg(target_os = "windows")]
mod window_state;
#[cfg(target_os = "windows")]
mod windows_frame;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Provider {
    #[default]
    OpenAi,
    Xai,
    Anthropic,
    Zai,
    OpenRouter,
    Custom,
}

impl Provider {
    const ALL: [Self; 5] = [
        Self::OpenAi,
        Self::Xai,
        Self::Anthropic,
        Self::Zai,
        Self::OpenRouter,
    ];

    fn from_id(id: ProviderId) -> Option<Self> {
        match id {
            ProviderId::Openai => Some(Self::OpenAi),
            ProviderId::Xai => Some(Self::Xai),
            ProviderId::Anthropic => Some(Self::Anthropic),
            ProviderId::Zai => Some(Self::Zai),
            ProviderId::Openrouter => Some(Self::OpenRouter),
            ProviderId::Custom => Some(Self::Custom),
            ProviderId::Unspecified => None,
        }
    }

    fn id(self) -> ProviderId {
        match self {
            Self::OpenAi => ProviderId::Openai,
            Self::Xai => ProviderId::Xai,
            Self::Anthropic => ProviderId::Anthropic,
            Self::Zai => ProviderId::Zai,
            Self::OpenRouter => ProviderId::Openrouter,
            Self::Custom => ProviderId::Custom,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::OpenAi => 0,
            Self::Xai => 1,
            Self::Anthropic => 2,
            Self::Zai => 3,
            Self::OpenRouter => 4,
            Self::Custom => unreachable!("custom providers have dynamic identity"),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Xai => "xAI",
            Self::Anthropic => "Anthropic",
            Self::Zai => "Z.ai",
            Self::OpenRouter => "OpenRouter",
            Self::Custom => "Custom",
        }
    }

    fn logo(self) -> &'static Icon {
        match self {
            Self::OpenAi => &OPENAI,
            Self::Xai => &GROK,
            Self::Anthropic => &ANTHROPIC,
            Self::Zai => &ZAI,
            Self::OpenRouter => &OPENROUTER,
            Self::Custom => &OPENROUTER,
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::OpenAi => "Use your Codex sign-in or an OpenAI API key.",
            Self::Xai => "Connect a Grok subscription or use an xAI API key.",
            Self::Anthropic => "Use an Anthropic API key to access Claude models.",
            Self::Zai => "Use a Z.ai API key to access GLM models.",
            Self::OpenRouter => "Use an OpenRouter API key to access routed models.",
            Self::Custom => "Connect an OpenAI-compatible chat completions API.",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Xai => "xai",
            Self::Anthropic => "anthropic",
            Self::Zai => "zai",
            Self::OpenRouter => "openrouter",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ModelRole {
    Lead,
    Small,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SelectionMenu {
    WorkspaceMode,
    ResearchWorkspace,
    ResearchWorkspaceHeading,
    ResearchSwarm,
    ResearchPhase,
    ResearchCompute(new_research::ComputePurpose),
    QuickChatWorkspace,
    AutomationList,
    FleetAdd,
    ClusterMembers(hive_inventory_view::ClusterMemberField),
    Container(hive_inventory_view::ContainerField),
    ResearchKit,
    SurfaceFilter,
    FindingsFilter,
    SurfaceKind,
    WorkspaceSurfaceKind,
    ColorTheme,
    InterfaceFont,
    TextSize,
    PluginWorkspaces {
        index: usize,
    },
    FeatureWorkspaces {
        index: usize,
    },
    ClusterWorkspaces {
        id: uuid::Uuid,
    },
    SourcePriority {
        provider: Provider,
    },
    Model {
        provider: Provider,
        method: AuthMethod,
        role: ModelRole,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ColorTarget {
    Heat(HeatLevel),
    Theme(PaletteColor),
}

impl ColorTarget {
    fn anchor(self) -> String {
        match self {
            Self::Heat(level) => format!("heat-hex-{}", level.index()),
            Self::Theme(field) => format!("palette-hex-{}", field.key()),
        }
    }

    fn title(self) -> String {
        match self {
            Self::Heat(level) => format!("{} Heat", level.name()),
            Self::Theme(field) => field.name().to_owned(),
        }
    }
}

struct ColorPickerState {
    target: ColorTarget,
    hsv: Hsv,
    drag_start_hex: String,
}

fn catalog_index(provider: Provider, method: AuthMethod) -> usize {
    provider.index() * 2 + if method == AuthMethod::ApiKey { 1 } else { 0 }
}

fn effective_model_method(status: &AuthStatus) -> AuthMethod {
    if status.source_priority == AuthMethod::ApiKey && status.api_key {
        AuthMethod::ApiKey
    } else if status.subscription {
        AuthMethod::Subscription
    } else if status.api_key {
        AuthMethod::ApiKey
    } else {
        AuthMethod::Subscription
    }
}

fn active_model_method(status: &AuthStatus, method: AuthMethod) -> bool {
    method == effective_model_method(status)
        && match method {
            AuthMethod::Subscription => status.subscription,
            AuthMethod::ApiKey => status.api_key,
            _ => false,
        }
}

#[cfg(test)]
#[test]
fn subscription_catalog_is_the_only_background_openai_catalog_when_selected() {
    let status = AuthStatus {
        subscription: true,
        api_key: true,
        source_priority: AuthMethod::Subscription,
        ..AuthStatus::default()
    };
    assert!(active_model_method(&status, AuthMethod::Subscription));
    assert!(!active_model_method(&status, AuthMethod::ApiKey));
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum SettingsSection {
    #[default]
    Safety,
    Appearance,
    Providers,
    Archive,
}

impl SettingsSection {
    fn spec(self) -> &'static SettingsSectionSpec {
        SETTINGS_SECTIONS
            .iter()
            .find(|spec| spec.section == self)
            .expect("every settings section has a definition")
    }

    fn label(self) -> &'static str {
        self.spec().label
    }

    fn icon(self) -> &'static Icon {
        self.spec().icon
    }
}

struct SettingsSectionSpec {
    section: SettingsSection,
    key: &'static str,
    label: &'static str,
    icon: &'static Icon,
    render: fn(&State, &mut Cx<State>) -> Vec<El>,
}

const SETTINGS_SECTIONS: [SettingsSectionSpec; 4] = [
    SettingsSectionSpec {
        section: SettingsSection::Safety,
        key: "settings-safety",
        label: "Safety",
        icon: &SAFETY,
        render: safety_settings_view,
    },
    SettingsSectionSpec {
        section: SettingsSection::Appearance,
        key: "settings-appearance",
        label: "Appearance",
        icon: &APPEARANCE,
        render: appearance_settings_view,
    },
    SettingsSectionSpec {
        section: SettingsSection::Providers,
        key: "settings-providers",
        label: "Providers",
        icon: &PROVIDERS,
        render: providers_settings_view,
    },
    SettingsSectionSpec {
        section: SettingsSection::Archive,
        key: "settings-archive",
        label: "Archive",
        icon: &ARCHIVE,
        render: archive_settings_view,
    },
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum AppearanceTab {
    #[default]
    Colors,
    Typography,
}

impl AppearanceTab {
    const ALL: [Self; 2] = [Self::Colors, Self::Typography];

    fn label(self) -> &'static str {
        match self {
            Self::Colors => "Colors",
            Self::Typography => "Typography",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Colors => "appearance-tab-colors",
            Self::Typography => "appearance-tab-typography",
        }
    }
}

#[derive(Clone, Copy)]
struct FormSpec {
    key: &'static str,
    heading: &'static str,
}

const AUTH_FORM: FormSpec = FormSpec {
    key: "provider-authentication",
    heading: "Authentication",
};
const MODEL_FORM: FormSpec = FormSpec {
    key: "provider-model-defaults",
    heading: "Default Models",
};
const DAYBREAK_FORM: FormSpec = FormSpec {
    key: "provider-daybreak-mode",
    heading: "Daybreak Mode",
};
const HEAT_FORM: FormSpec = FormSpec {
    key: "appearance-heat-group",
    heading: "Heat Palette",
};
const THEME_PALETTE_FORM: FormSpec = FormSpec {
    key: "appearance-theme-palette",
    heading: "Theme Palette",
};
const FONT_FORM: FormSpec = FormSpec {
    key: "appearance-font-options",
    heading: "Font Options",
};

struct AuthRowSpec {
    method: AuthMethod,
    label: &'static str,
    description: &'static str,
}

const AUTH_ROWS: [AuthRowSpec; 2] = [
    AuthRowSpec {
        method: AuthMethod::Subscription,
        label: "Subscription",
        description: "Use your provider subscription account.",
    },
    AuthRowSpec {
        method: AuthMethod::ApiKey,
        label: "API Key",
        description: "Store a provider key on this host.",
    },
];

#[derive(Clone, Copy)]
enum ModelFormRow {
    SourcePriority,
    Default(ModelRole),
}

struct ModelRowSpec {
    kind: ModelFormRow,
    label: &'static str,
    description: &'static str,
}

const MODEL_ROWS: [ModelRowSpec; 3] = [
    ModelRowSpec {
        kind: ModelFormRow::SourcePriority,
        label: "Source Priority",
        description: "Preferred source when both are configured.",
    },
    ModelRowSpec {
        kind: ModelFormRow::Default(ModelRole::Lead),
        label: "Lead Model",
        description: "Primary model for complex research work.",
    },
    ModelRowSpec {
        kind: ModelFormRow::Default(ModelRole::Small),
        label: "Small Model",
        description: "Lighter model for supporting research tasks.",
    },
];

struct DaybreakRowSpec {
    mode: DaybreakMode,
    label: &'static str,
    description: &'static str,
}

const DAYBREAK_ROWS: [DaybreakRowSpec; 3] = [
    DaybreakRowSpec {
        mode: DaybreakMode::None,
        label: "None",
        description: "Use models without Daybreak access.",
    },
    DaybreakRowSpec {
        mode: DaybreakMode::Blue,
        label: "Daybreak Blue",
        description: "For accounts with Daybreak Blue access.",
    },
    DaybreakRowSpec {
        mode: DaybreakMode::Red,
        label: "Daybreak Red",
        description: "Requires separate Daybreak Red approval.",
    },
];

struct TypographyRowSpec {
    key: &'static str,
    control_key: &'static str,
    label: &'static str,
    description: &'static str,
    menu: SelectionMenu,
}

const TYPOGRAPHY_ROWS: [TypographyRowSpec; 2] = [
    TypographyRowSpec {
        key: "appearance-font-row",
        control_key: "appearance-font-control",
        label: "Interface Font",
        description: "Font used throughout the desktop.",
        menu: SelectionMenu::InterfaceFont,
    },
    TypographyRowSpec {
        key: "appearance-size-row",
        control_key: "appearance-size-control",
        label: "Text Size",
        description: "Scale interface text throughout the desktop.",
        menu: SelectionMenu::TextSize,
    },
];

const NAVIGATION_RAIL_WIDTH: f32 = 50.0;
const NAVIGATION_SHELL_INSET: f32 = 6.0;
const NAVIGATION_HEADER_HEIGHT: f32 = 44.0;
const UNFOCUSED_HEADER_OPACITY: f32 = 0.76;
const MACOS_TRAFFIC_LIGHT_ORIGIN: (f32, f32) = (15.0, 18.0);
const MACOS_SIDENAV_TOGGLE_SIZE: f32 = 30.0;
const MACOS_SIDENAV_TOGGLE_LEFT: f32 = MACOS_TRAFFIC_LIGHT_ORIGIN.0
    + 3.0 * rune::Chrome::TRAFFIC_PITCH
    + (rune::Chrome::TRAFFIC_LIGHT - MACOS_SIDENAV_TOGGLE_SIZE) / 2.0;
// Balance the inset before the first traffic light against the inset after the toggle glyph.
const MACOS_COLLAPSED_HEADER_WIDTH: f32 = MACOS_SIDENAV_TOGGLE_LEFT
    + MACOS_SIDENAV_TOGGLE_SIZE / 2.0
    + 16.0 / 2.0
    + (MACOS_TRAFFIC_LIGHT_ORIGIN.0 - NAVIGATION_SHELL_INSET);
const HEADER_TITLE_INSET: f32 = 5.0;
const SIDENAV_BOTTOM_GAP: f32 = 6.0;
const SIDENAV_CORNER_RADIUS: f32 = 12.0;
const COLLAPSED_DIVIDER_TOP_GAP: f32 = 8.0;
const COLLAPSED_DIVIDER_BOTTOM_GAP: f32 = 12.0;
const SIDENAV_FLYOUT_LEAVE_DELAY: Duration = Duration::from_millis(220);
const NAVIGATION_DIVIDER_COLOR: &str = "#555555";
const NAVIGATION_ICON_COLOR: &str = "#aaaaaa";
const SIDENAV_DEFAULT_WIDTH: f32 = 264.0;
const SIDENAV_MIN_WIDTH: f32 = 240.0;
const SIDENAV_MAX_WIDTH: f32 = 420.0;
/// Below this window width the sidenav yields its space to content until the window widens.
const SIDENAV_AUTO_COLLAPSE_WIDTH: f32 = 1000.0;
const CANVAS_MIN_CONTENT_WIDTH: f32 = 320.0;
fn content_surface_background(appearance: &AppearancePreferences) -> Color {
    appearance.style().content_surface_background()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PrimaryView {
    Home,
    Automations,
    Tracking,
    NewResearch,
    WorkspaceCreation,
    Workspace,
    Extensions,
    Fleet,
    Settings,
}

impl PrimaryView {
    fn sidenav(self) -> Self {
        match self {
            Self::NewResearch | Self::WorkspaceCreation | Self::Workspace => Self::Home,
            Self::Extensions => Self::Settings,
            view => view,
        }
    }
}

struct SidenavFlyout {
    view: PrimaryView,
    icon_hovered: bool,
    panel_hovered: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewLocation {
    Home,
    Automations,
    Tracking,
    NewResearch,
    Swarm,
    WorkspaceCreation(workspace_creation::CreationTab),
    Workspace(uuid::Uuid, workspace_view::WorkspaceTab),
    Extensions(
        extensions_view::ExtensionSection,
        extensions_view::PluginTab,
        extensions_view::FeatureTab,
    ),
    Fleet(fleet_view::FleetSection, fleet_view::FleetTab),
    Providers(Provider),
    Appearance(AppearanceTab),
    Safety(permission_settings::PermissionTab),
    Settings(SettingsSection),
}

#[derive(Default)]
struct ViewHistory {
    back: Vec<ViewLocation>,
    forward: Vec<ViewLocation>,
}

impl ViewHistory {
    const LIMIT: usize = 64;

    fn push(stack: &mut Vec<ViewLocation>, location: ViewLocation) {
        if stack.len() == Self::LIMIT {
            stack.remove(0);
        }
        stack.push(location);
    }
}

struct State {
    session_questions: session_questions::Questions,
    session_coverage: session_coverage::Viewer,
    primary_view: PrimaryView,
    automations: automations_view::AutomationState,
    tracking: tracking_view::TrackingState,
    expanded_session_workspaces: std::collections::HashSet<String>,
    new_research_prompt: TextEdit,
    session_input_history: input_history::InputHistory,
    new_research_workspace_id: Option<String>,
    new_research_swarm: new_research::SwarmConfiguration,
    new_research_compute: [Option<uuid::Uuid>; 4],
    research_workspace_view: Option<(uuid::Uuid, workspace_view::WorkspaceTab)>,
    new_research_model: Option<new_research::ModelSelection>,
    new_research_effort: new_research::Effort,
    new_research_goal_mode: bool,
    new_research_time_limit_minutes: TextEdit,
    new_research_swarm_max_agents: TextEdit,
    new_research_capacity_open: bool,
    new_research_time_left_open: bool,
    session_swarm_limit_open: bool,
    session_swarm_limit_edit: TextEdit,
    session_swarm_limit_busy: bool,
    quick_chat_open: bool,
    quick_chat_draft: TextEdit,
    quick_chat_input_history: input_history::InputHistory,
    quick_chat_id: Option<String>,
    quick_chat_title: String,
    quick_chat_workspace_id: Option<String>,
    quick_chat_workspace_initialized: bool,
    quick_chat_messages: Vec<beale_contracts::v1::QuickChatMessage>,
    quick_chat_pending: Option<String>,
    quick_chat_busy: bool,
    quick_chat_error: String,
    quick_chat_generation: u64,
    session_summaries: Vec<SessionSummary>,
    session_checks: home_activity::Checks,
    hovered_session_id: Option<String>,
    hovered_workspace_id: Option<String>,
    archive_session_id: Option<String>,
    archive_session_busy: bool,
    archive_session_error: String,
    archive_tab: archive_view::ArchiveTab,
    archive_entries: Vec<ArchiveEntry>,
    archive_loaded: bool,
    archive_loading: bool,
    archive_error: String,
    archive_generation: u64,
    archive_restore_busy: Option<String>,
    active_session: Option<SessionDetail>,
    session_loading_id: Option<String>,
    session_busy: bool,
    session_stop_id: Option<String>,
    session_steering_pending: bool,
    session_submission: Option<sessions::SubmissionControl>,
    session_stopping: bool,
    session_stop_pending: bool,
    session_error: String,
    session_recovery: Option<beale_contracts::v1::SessionRecovery>,
    session_pending_prompt: Option<String>,
    session_pending_prompt_at_ms: u64,
    session_message_hovered: Option<String>,
    session_message_footer_focused: Option<String>,
    session_steering_messages: Vec<(String, u64)>,
    session_pending_role: String,
    session_pending_turn: u64,
    session_stream_turn: u64,
    session_generation: u64,
    session_live_events: Vec<SessionStreamEvent>,
    session_agent_role: String,
    session_agent_tab_manual: bool,
    session_swarm_graph_open: bool,
    swarm_layout: swarm_layout::LayoutCache,
    swarm_graph_zoom: Option<f32>,
    swarm_routes: swarm_routing::RouteCache,
    swarm_hovered_agent: Option<String>,
    swarm_hovered_conversation: Option<[String; 2]>,
    canvas_swarm: Option<swarm_canvas::View>,
    canvas_swarm_scroll: SettingsScroll,
    swarm_board: swarm_graph::BoardViewer,
    hovered_header_tab: Option<String>,
    window_focused: bool,
    header_quick_access_open: bool,
    header_quick_access_group: research_header::QuickAccessGroup,
    header_quick_access_button_hovered: bool,
    header_quick_access_menu_hovered: bool,
    header_quick_access_history_hovered: bool,
    header_quick_access_workspace_id: Option<String>,
    header_quick_access_automation_list: Option<automations_view::AutomationList>,
    session_elapsed_ms: u64,
    session_elapsed_base_ms: u64,
    session_turn_started: Option<Instant>,
    session_agent_started_at: std::collections::HashMap<String, Instant>,
    // A canvas temporarily hides the sidebar without changing this preference.
    session_sidenav_visible: bool,
    orchestrator_activity: session_sidenav::ActivityViewer,
    session_findings: session_sidenav::FindingsViewer,
    session_sidenav_triggered: bool,
    session_usage_menu: Option<session_sidenav::UsageMenu>,
    session_insights_open: bool,
    session_insights_filter: tracking_data::AgentFilter,
    session_insights_tab: session_insights::Tab,
    session_insights_metrics: Option<beale_contracts::v1::SessionMetricsResponse>,
    session_insights_metrics_loading: bool,
    session_insights_metrics_error: String,
    session_insights_metrics_generation: u64,
    session_insights_compare_id: Option<String>,
    session_insights_compare_metrics: Option<beale_contracts::v1::SessionMetricsResponse>,
    session_insights_compare_loading: bool,
    session_insights_compare_error: String,
    session_insights_compare_generation: u64,
    session_usage_row_hovered: Option<session_sidenav::UsageMenu>,
    session_usage_popup_hovered: bool,
    session_execution: Option<beale_contracts::swarm::execution::Response>,
    session_execution_loading: bool,
    session_execution_error: bool,
    session_execution_hovered: Option<String>,
    session_execution_popup: Option<String>,
    session_execution_popup_hovered: bool,
    swarm_visual: swarm_graph::VisualActivity,
    session_usage_snapshot_index: usize,
    session_subagent_expanded: [bool; 3],
    session_work_expanded: std::collections::HashSet<usize>,
    expanded_tool_series_id: Option<String>,
    expanded_tool_id: Option<String>,
    tool_detail: Option<SessionToolDetailPage>,
    tool_detail_busy: bool,
    tool_detail_error: String,
    tool_detail_generation: u64,
    composer_menu_open: bool,
    composer_menu_navigation: new_research::ModelMenuNavigation,
    workspace_draft: workspace_creation::WorkspaceDraft,
    workspaces: Vec<WorkspaceSummary>,
    workspace_list_loaded: bool,
    workspace_list_error: String,
    pending_workspace_id: Option<String>,
    workspace_removal: workspace_registration::Removal,
    workspace_create_busy: bool,
    workspace_create_error: String,
    workspace_id: Option<uuid::Uuid>,
    workspace_tab: workspace_view::WorkspaceTab,
    workspace_guidance_view: workspace_view::GuidanceView,
    workspace_details: Option<WorkspaceDetails>,
    surface_activity: surface_activity::Cache,
    surface_hexagon_phase: f32,
    workspace_details_loading: bool,
    workspace_details_error: String,
    workspace_findings: findings_view::FindingsBoard,
    findings_visibility: findings_view::VisibilityPreferences,
    workspace_details_generation: u64,
    workspace_foundation_revision: u64,
    workspace_surfaces_revision: u64,
    workspace_surface_revisions: std::collections::HashMap<String, u64>,
    workspace_surface_cursor: u64,
    workspace_surface_loading: bool,
    workspace_surface_job: Option<beale_contracts::surfaces::Job>,
    workspace_surface_topology: workspace_surface_layout::TopologyCache,
    workspace_rules_revision: u64,
    workspace_name_edit: TextEdit,
    workspace_logo_edit: Vec<u8>,
    workspace_name_dialog_open: bool,
    workspace_name_dialog_value: TextEdit,
    workspace_name_dialog_error: String,
    workspace_guidance_edit: TextEdit,
    workspace_surface_edits: Vec<WorkspaceSurface>,
    workspace_surface_focus: workspace_surface_layout::Focus,
    workspace_surface_query: TextEdit,
    workspace_surface_explorer: workspace_surface_layout::Explorer,
    workspace_surface_selected: Option<usize>,
    canvas_surface: surface_canvas::SurfaceCanvas,
    workspace_surface_connecting: Option<usize>,
    workspace_surface_relationship_target: Option<usize>,
    workspace_surface_relationship_label: TextEdit,
    workspace_surface_relationship_type_id: TextEdit,
    workspace_surface_relationship_error: String,
    workspace_rule_edits: Vec<String>,
    workspace_rule_input: TextEdit,
    workspace_rule_dialog_open: bool,
    workspace_rule_dialog_error: String,
    workspace_rule_delete_index: Option<usize>,
    workspace_surface_kind: workspace_creation::SurfaceKind,
    workspace_surface_value: TextEdit,
    workspace_surface_type_id: TextEdit,
    workspace_surface_name: TextEdit,
    workspace_surface_locator_kind: TextEdit,
    workspace_surface_locator_value: TextEdit,
    workspace_surface_description: TextEdit,
    workspace_research_question: TextEdit,
    workspace_research_assumptions: TextEdit,
    workspace_research_alternatives: TextEdit,
    workspace_research_plan: TextEdit,
    workspace_surface_dialog_scope: Option<workspace_creation::SurfaceScope>,
    workspace_surface_edit_index: Option<usize>,
    workspace_surface_delete_index: Option<usize>,
    workspace_surface_error: String,
    workspace_save_busy: Option<workspace_view::WorkspaceTab>,
    workspace_save_error: String,
    workspace_save_message: String,
    selected: Provider,
    custom_providers: Vec<beale_contracts::v1::CustomProvider>,
    custom_error: String,
    custom_busy: bool,
    custom_editor_open: bool,
    custom_edit_id: Option<String>,
    custom_name_edit: TextEdit,
    custom_url_edit: TextEdit,
    custom_models_edit: TextEdit,
    custom_discovered_models: Vec<beale_contracts::v1::ModelEntry>,
    custom_lead_edit: TextEdit,
    custom_small_edit: TextEdit,
    custom_key_edit: TextEdit,
    custom_reasoning: bool,
    custom_delete_id: Option<String>,
    extensions_section: extensions_view::ExtensionSection,
    fleet_section: fleet_view::FleetSection,
    fleet: fleet_view::FleetState,
    plugin_tab: extensions_view::PluginTab,
    feature_tab: extensions_view::FeatureTab,
    plugins: Vec<extensions_view::PluginEntry>,
    plugin_loading: bool,
    plugin_error: String,
    plugin_installing: Option<String>,
    plugin_uninstalling: Option<String>,
    plugin_generation: u64,
    features: Vec<extensions_view::FeatureEntry>,
    research_kit_enabled: bool,
    bugcrowd_kit_enabled: bool,
    research_kit_busy: bool,
    research_kit_error: String,
    research_kit_generation: u64,
    feature_loading: bool,
    feature_busy: bool,
    feature_error: String,
    feature_generation: u64,
    extension_scope_saving: Option<SelectionMenu>,
    extension_scope_generation: u64,
    feature_details_id: Option<String>,
    feature_details: Option<beale_contracts::v1::FeatureDetailsResponse>,
    feature_details_mode: beale_contracts::workspace_mode::WorkspaceMode,
    feature_details_loading: bool,
    feature_details_error: String,
    feature_details_generation: u64,
    plugin_add_dialog_open: bool,
    plugin_browse_setup_open: bool,
    plugin_source_edit: TextEdit,
    plugin_manifest_name: Option<String>,
    plugin_manifest_text: String,
    plugin_manifest_tool_names: Vec<String>,
    plugin_manifest_loading: bool,
    plugin_manifest_error: String,
    plugin_manifest_generation: u64,
    settings_section: SettingsSection,
    appearance_tab: AppearanceTab,
    permissions_tab: permission_settings::PermissionTab,
    permission_rules: Vec<beale_contracts::v1::PermissionRule>,
    permission_loaded: bool,
    permission_loading: bool,
    permission_error: String,
    permission_saving: Option<String>,
    permission_edit_id: Option<String>,
    permission_creating: bool,
    permission_name_edit: TextEdit,
    permission_description_edit: TextEdit,
    permission_edit_error: String,
    permission_generation: u64,
    view_history: ViewHistory,
    appearance: AppearancePreferences,
    appearance_path: Option<std::path::PathBuf>,
    appearance_error: String,
    heat_edits: [TextEdit; 4],
    palette_edits: [TextEdit; 14],
    color_picker: Option<ColorPickerState>,
    connection: ConnectionStatus,
    auth_status: [AuthStatus; 5],
    provider_usage: [Option<beale_contracts::v1::ProviderUsageSnapshot>; 2],
    usage_generation: u64,
    auth_loaded: bool,
    lead_provider: Option<Provider>,
    lead_custom_provider_id: String,
    lead_busy: bool,
    lead_error: String,
    native_window_border: bool,
    auth_message: String,
    auth_message_is_error: bool,
    sign_in_prompt: Option<SignInPrompt>,
    api_key_edit: TextEdit,
    api_key_dialog: bool,
    auth_busy: bool,
    source_saving: [bool; 5],
    source_errors: [String; 5],
    daybreak_mode: DaybreakMode,
    daybreak_modes: [DaybreakMode; 6],
    daybreak_research_mode: beale_contracts::workspace_mode::WorkspaceMode,
    daybreak_saving: bool,
    daybreak_error: String,
    model_catalogs: [Option<ModelCatalog>; 10],
    model_catalog_research_modes: [Option<beale_contracts::workspace_mode::WorkspaceMode>; 10],
    model_loading: [bool; 10],
    model_errors: [String; 10],
    model_saving: bool,
    selection_menu: Option<SelectionMenu>,
    menu_cursor: usize,
    menu_reveal_pending: bool,
    rail_tooltip: Option<(&'static str, &'static str)>,
    sidenav_flyout: Option<SidenavFlyout>,
    rail_usage_tooltip: Option<Provider>,
    sidenav_visible: bool,
    /// The sidenav was hidden because the window narrowed, not by the operator.
    sidenav_auto_collapsed: bool,
    /// Whether the last observed window width was below `SIDENAV_AUTO_COLLAPSE_WIDTH`.
    window_narrow: bool,
    sidenav_width: f32,
    canvas_open: bool,
    canvas_subagent: Option<subagent_canvas::SubagentCanvas>,
    canvas_subagent_scroll: SettingsScroll,
    canvas_surface_scroll: SettingsScroll,
    home_scroll: SettingsScroll,
    session_scroll: SettingsScroll,
    sidenav_scrolls: SidenavScrolls,
    settings_scroll: SettingsScroll,
    workspace_scroll: SettingsScroll,
    workspace_surface_graph_scroll: SettingsScroll,
    workspace_surface_hovered: Option<String>,
    swarm_graph_scroll: SettingsScroll,
    findings_lane_scrolls: [SettingsScroll; 5],
}

struct SidenavScrolls {
    home: SettingsScroll,
    settings: SettingsScroll,
    fleet: SettingsScroll,
    automations: SettingsScroll,
    tracking: SettingsScroll,
}

impl Default for SidenavScrolls {
    fn default() -> Self {
        Self {
            home: SettingsScroll::for_key("home-collection"),
            settings: SettingsScroll::for_key("settings-sidenav-scroll"),
            fleet: SettingsScroll::for_key("fleet-sidenav-scroll"),
            automations: SettingsScroll::for_key("automations-runs-scroll"),
            tracking: SettingsScroll::for_key("tracking-sidenav-scroll"),
        }
    }
}

impl SidenavScrolls {
    fn current(&self, view: PrimaryView) -> &SettingsScroll {
        match view {
            PrimaryView::Settings | PrimaryView::Extensions => &self.settings,
            PrimaryView::Fleet => &self.fleet,
            PrimaryView::Automations => &self.automations,
            PrimaryView::Tracking => &self.tracking,
            _ => &self.home,
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            session_questions: session_questions::Questions::default(),
            session_coverage: session_coverage::Viewer::default(),
            primary_view: PrimaryView::Settings,
            automations: automations_view::AutomationState::default(),
            tracking: tracking_view::TrackingState::default(),
            expanded_session_workspaces: std::collections::HashSet::new(),
            new_research_prompt: TextEdit::new(""),
            session_input_history: input_history::InputHistory::default(),
            new_research_workspace_id: None,
            new_research_swarm: new_research::SwarmConfiguration::default(),
            new_research_compute: [None; 4],
            research_workspace_view: None,
            new_research_model: None,
            new_research_effort: new_research::Effort::default(),
            new_research_goal_mode: false,
            new_research_time_limit_minutes: TextEdit::new(""),
            new_research_swarm_max_agents: TextEdit::new(""),
            new_research_capacity_open: false,
            new_research_time_left_open: false,
            session_swarm_limit_open: false,
            session_swarm_limit_edit: TextEdit::new(""),
            session_swarm_limit_busy: false,
            quick_chat_open: false,
            quick_chat_draft: TextEdit::new(""),
            quick_chat_input_history: input_history::InputHistory::default(),
            quick_chat_id: None,
            quick_chat_title: "Quick Chat".to_owned(),
            quick_chat_workspace_id: None,
            quick_chat_workspace_initialized: false,
            quick_chat_messages: Vec::new(),
            quick_chat_pending: None,
            quick_chat_busy: false,
            quick_chat_error: String::new(),
            quick_chat_generation: 0,
            session_summaries: Vec::new(),
            session_checks: home_activity::Checks::default(),
            hovered_session_id: None,
            hovered_workspace_id: None,
            archive_session_id: None,
            archive_session_busy: false,
            archive_session_error: String::new(),
            archive_tab: archive_view::ArchiveTab::default(),
            archive_entries: Vec::new(),
            archive_loaded: false,
            archive_loading: false,
            archive_error: String::new(),
            archive_generation: 0,
            archive_restore_busy: None,
            active_session: None,
            session_loading_id: None,
            session_busy: false,
            session_stop_id: None,
            session_steering_pending: false,
            session_submission: None,
            session_stopping: false,
            session_stop_pending: false,
            session_error: String::new(),
            session_recovery: None,
            session_pending_prompt: None,
            session_pending_prompt_at_ms: 0,
            session_message_hovered: None,
            session_message_footer_focused: None,
            session_steering_messages: Vec::new(),
            session_pending_role: String::new(),
            session_pending_turn: 0,
            session_stream_turn: 0,
            session_generation: 0,
            session_live_events: Vec::new(),
            session_agent_role: "main".to_owned(),
            session_agent_tab_manual: false,
            session_swarm_graph_open: false,
            swarm_layout: swarm_layout::LayoutCache::default(),
            swarm_graph_zoom: None,
            swarm_routes: swarm_routing::RouteCache::default(),
            swarm_hovered_agent: None,
            swarm_hovered_conversation: None,
            canvas_swarm: None,
            canvas_swarm_scroll: SettingsScroll::for_key("swarm-canvas-scroll"),
            swarm_board: swarm_graph::BoardViewer::default(),
            hovered_header_tab: None,
            window_focused: true,
            header_quick_access_open: false,
            header_quick_access_group: research_header::QuickAccessGroup::default(),
            header_quick_access_button_hovered: false,
            header_quick_access_menu_hovered: false,
            header_quick_access_history_hovered: false,
            header_quick_access_workspace_id: None,
            header_quick_access_automation_list: None,
            session_elapsed_ms: 0,
            session_elapsed_base_ms: 0,
            session_turn_started: None,
            session_agent_started_at: std::collections::HashMap::new(),
            session_sidenav_visible: false,
            orchestrator_activity: session_sidenav::ActivityViewer::default(),
            session_findings: session_sidenav::FindingsViewer::default(),
            session_sidenav_triggered: false,
            session_usage_menu: None,
            session_insights_open: false,
            session_insights_filter: tracking_data::AgentFilter::All,
            session_insights_tab: session_insights::Tab::Overview,
            session_insights_metrics: None,
            session_insights_metrics_loading: false,
            session_insights_metrics_error: String::new(),
            session_insights_metrics_generation: 0,
            session_insights_compare_id: None,
            session_insights_compare_metrics: None,
            session_insights_compare_loading: false,
            session_insights_compare_error: String::new(),
            session_insights_compare_generation: 0,
            session_usage_row_hovered: None,
            session_usage_popup_hovered: false,
            session_execution: None,
            session_execution_loading: false,
            session_execution_error: false,
            session_execution_hovered: None,
            session_execution_popup: None,
            session_execution_popup_hovered: false,
            swarm_visual: swarm_graph::VisualActivity::default(),
            session_usage_snapshot_index: 0,
            session_subagent_expanded: [false; 3],
            session_work_expanded: std::collections::HashSet::new(),
            expanded_tool_series_id: None,
            expanded_tool_id: None,
            tool_detail: None,
            tool_detail_busy: false,
            tool_detail_error: String::new(),
            tool_detail_generation: 0,
            composer_menu_open: false,
            composer_menu_navigation: new_research::ModelMenuNavigation::default(),
            workspace_draft: workspace_creation::WorkspaceDraft::default(),
            workspaces: Vec::new(),
            workspace_list_loaded: false,
            workspace_list_error: String::new(),
            pending_workspace_id: None,
            workspace_removal: workspace_registration::Removal::default(),
            workspace_create_busy: false,
            workspace_create_error: String::new(),
            workspace_id: None,
            workspace_tab: workspace_view::WorkspaceTab::default(),
            workspace_guidance_view: workspace_view::GuidanceView::default(),
            workspace_details: None,
            surface_activity: surface_activity::Cache::default(),
            surface_hexagon_phase: 0.0,
            workspace_details_loading: false,
            workspace_details_error: String::new(),
            workspace_findings: findings_view::FindingsBoard::default(),
            findings_visibility: findings_view::VisibilityPreferences::default(),
            workspace_details_generation: 0,
            workspace_foundation_revision: 0,
            workspace_surfaces_revision: 0,
            workspace_surface_revisions: Default::default(),
            workspace_surface_cursor: 0,
            workspace_surface_loading: false,
            workspace_surface_job: None,
            workspace_surface_topology: Default::default(),
            workspace_rules_revision: 0,
            workspace_name_edit: TextEdit::new(""),
            workspace_logo_edit: Vec::new(),
            workspace_name_dialog_open: false,
            workspace_name_dialog_value: TextEdit::new(""),
            workspace_name_dialog_error: String::new(),
            workspace_guidance_edit: TextEdit::new(""),
            workspace_surface_edits: Vec::new(),
            workspace_surface_focus: workspace_surface_layout::Focus::All,
            workspace_surface_query: TextEdit::new(""),
            workspace_surface_explorer: workspace_surface_layout::Explorer::default(),
            workspace_surface_selected: None,
            canvas_surface: surface_canvas::SurfaceCanvas::default(),
            workspace_surface_connecting: None,
            workspace_surface_relationship_target: None,
            workspace_surface_relationship_label: TextEdit::new(""),
            workspace_surface_relationship_type_id: TextEdit::new(""),
            workspace_surface_relationship_error: String::new(),
            workspace_rule_edits: Vec::new(),
            workspace_rule_input: TextEdit::new(""),
            workspace_rule_dialog_open: false,
            workspace_rule_dialog_error: String::new(),
            workspace_rule_delete_index: None,
            workspace_surface_kind: workspace_creation::SurfaceKind::default(),
            workspace_surface_value: TextEdit::new(""),
            workspace_surface_type_id: TextEdit::new(""),
            workspace_surface_name: TextEdit::new(""),
            workspace_surface_locator_kind: TextEdit::new("freeform"),
            workspace_surface_locator_value: TextEdit::new(""),
            workspace_surface_description: TextEdit::new(""),
            workspace_research_question: TextEdit::new(""),
            workspace_research_assumptions: TextEdit::new(""),
            workspace_research_alternatives: TextEdit::new(""),
            workspace_research_plan: TextEdit::new(""),
            workspace_surface_dialog_scope: None,
            workspace_surface_edit_index: None,
            workspace_surface_delete_index: None,
            workspace_surface_error: String::new(),
            workspace_save_busy: None,
            workspace_save_error: String::new(),
            workspace_save_message: String::new(),
            selected: Provider::OpenAi,
            custom_providers: Vec::new(),
            custom_error: String::new(),
            custom_busy: false,
            custom_editor_open: false,
            custom_edit_id: None,
            custom_name_edit: TextEdit::new(""),
            custom_url_edit: TextEdit::new(""),
            custom_models_edit: TextEdit::new(""),
            custom_discovered_models: Vec::new(),
            custom_lead_edit: TextEdit::new(""),
            custom_small_edit: TextEdit::new(""),
            custom_key_edit: TextEdit::new(""),
            custom_reasoning: false,
            custom_delete_id: None,
            extensions_section: extensions_view::ExtensionSection::default(),
            fleet_section: fleet_view::FleetSection::default(),
            fleet: fleet_view::FleetState::default(),
            plugin_tab: extensions_view::PluginTab::default(),
            feature_tab: extensions_view::FeatureTab::default(),
            plugins: extensions_view::bundled_plugins(),
            plugin_loading: false,
            plugin_error: String::new(),
            plugin_installing: None,
            plugin_uninstalling: None,
            plugin_generation: 0,
            features: extensions_view::bundled_features(),
            research_kit_enabled: true,
            bugcrowd_kit_enabled: true,
            research_kit_busy: false,
            research_kit_error: String::new(),
            research_kit_generation: 0,
            feature_loading: false,
            feature_busy: false,
            feature_error: String::new(),
            feature_generation: 0,
            extension_scope_saving: None,
            extension_scope_generation: 0,
            feature_details_id: None,
            feature_details: None,
            feature_details_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
            feature_details_loading: false,
            feature_details_error: String::new(),
            feature_details_generation: 0,
            plugin_add_dialog_open: false,
            plugin_browse_setup_open: false,
            plugin_source_edit: TextEdit::new(""),
            plugin_manifest_name: None,
            plugin_manifest_text: String::new(),
            plugin_manifest_tool_names: Vec::new(),
            plugin_manifest_loading: false,
            plugin_manifest_error: String::new(),
            plugin_manifest_generation: 0,
            settings_section: SettingsSection::Safety,
            appearance_tab: AppearanceTab::Colors,
            permissions_tab: permission_settings::PermissionTab::AutoReview,
            permission_rules: Vec::new(),
            permission_loaded: false,
            permission_loading: false,
            permission_error: String::new(),
            permission_saving: None,
            permission_edit_id: None,
            permission_creating: false,
            permission_name_edit: TextEdit::new(""),
            permission_description_edit: TextEdit::new(""),
            permission_edit_error: String::new(),
            permission_generation: 0,
            view_history: ViewHistory::default(),
            appearance: AppearancePreferences::default(),
            appearance_path: None,
            appearance_error: String::new(),
            heat_edits: std::array::from_fn(|index| {
                TextEdit::new(appearance::HEAT_DEFAULTS[AppearanceTheme::Dark.index()][index])
            }),
            palette_edits: std::array::from_fn(|index| {
                TextEdit::new(
                    AppearancePreferences::default()
                        .palette_color(AppearanceTheme::Dark, PaletteColor::ALL[index]),
                )
            }),
            color_picker: None,
            connection: ConnectionStatus::Connecting,
            auth_status: Default::default(),
            provider_usage: Default::default(),
            usage_generation: 0,
            auth_loaded: false,
            lead_provider: None,
            lead_custom_provider_id: String::new(),
            lead_busy: false,
            lead_error: String::new(),
            native_window_border: false,
            auth_message: String::new(),
            auth_message_is_error: false,
            sign_in_prompt: None,
            api_key_edit: TextEdit::new("").secure(),
            api_key_dialog: false,
            auth_busy: false,
            source_saving: [false; 5],
            source_errors: std::array::from_fn(|_| String::new()),
            daybreak_mode: DaybreakMode::Blue,
            daybreak_modes: [
                DaybreakMode::Blue,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
            ],
            daybreak_research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
            daybreak_saving: false,
            daybreak_error: String::new(),
            model_catalogs: std::array::from_fn(|_| None),
            model_catalog_research_modes: [None; 10],
            model_loading: [false; 10],
            model_errors: std::array::from_fn(|_| String::new()),
            model_saving: false,
            selection_menu: None,
            menu_cursor: 0,
            menu_reveal_pending: false,
            rail_tooltip: None,
            sidenav_flyout: None,
            rail_usage_tooltip: None,
            sidenav_visible: false,
            sidenav_auto_collapsed: false,
            window_narrow: false,
            sidenav_width: SIDENAV_DEFAULT_WIDTH,
            canvas_open: false,
            canvas_subagent: None,
            canvas_subagent_scroll: SettingsScroll::for_key("subagent-transcript-scroll"),
            canvas_surface_scroll: SettingsScroll::for_key("surface-canvas-scroll"),
            home_scroll: SettingsScroll::for_key("home-overview"),
            session_scroll: SettingsScroll::for_key("session-transcript-scroll"),
            sidenav_scrolls: SidenavScrolls::default(),
            settings_scroll: SettingsScroll::default(),
            workspace_scroll: SettingsScroll::for_key("workspace-scroll"),
            workspace_surface_graph_scroll: SettingsScroll::for_key(
                "workspace-surface-network-scroll",
            ),
            workspace_surface_hovered: None,
            swarm_graph_scroll: SettingsScroll::for_key("session-swarm-graph-scroll"),
            findings_lane_scrolls: findings_view::lane_scrolls(),
        }
    }
}

impl State {
    pub(crate) fn workspace_mode(&self) -> beale_contracts::workspace_mode::WorkspaceMode {
        self.workspaces
            .iter()
            .find(|w| self.workspace_id.is_some_and(|id| w.id == id.to_string()))
            .and_then(|w| beale_contracts::workspace_mode::WorkspaceMode::try_from(w.mode).ok())
            .unwrap_or_default()
    }

    /// Collapses the sidenav when the window crosses below the auto-collapse width and restores
    /// it on crossing back, unless the operator toggled it in between. Only crossings act, so
    /// the operator can still open the sidenav in a narrow window.
    fn observe_window_width(&mut self, width: f32) {
        let narrow = width < SIDENAV_AUTO_COLLAPSE_WIDTH;
        if narrow == self.window_narrow {
            return;
        }
        self.window_narrow = narrow;
        if narrow && self.sidenav_visible {
            self.sidenav_visible = false;
            self.sidenav_auto_collapsed = true;
            self.rail_tooltip = None;
        } else if !narrow && self.sidenav_auto_collapsed {
            self.close_sidenav_flyout();
            self.sidenav_visible = true;
            self.sidenav_auto_collapsed = false;
        }
    }

    fn close_sidenav_flyout(&mut self) {
        if self.sidenav_flyout.take().is_some()
            && matches!(self.selection_menu, Some(SelectionMenu::AutomationList))
        {
            self.selection_menu = None;
        }
    }

    fn close_unhovered_sidenav_flyout(&mut self) {
        if !matches!(self.selection_menu, Some(SelectionMenu::AutomationList))
            && self
                .sidenav_flyout
                .as_ref()
                .is_some_and(|flyout| !flyout.icon_hovered && !flyout.panel_hovered)
        {
            self.close_sidenav_flyout();
        }
    }

    fn open_quick_chat(&mut self) {
        if !self.quick_chat_workspace_initialized {
            let selected = match self.primary_view {
                PrimaryView::Workspace => self.workspace_id.map(|id| id.to_string()),
                PrimaryView::NewResearch => self
                    .selected_research_workspace()
                    .map(|workspace| workspace.id.clone()),
                _ => None,
            };
            self.quick_chat_workspace_id = selected;
            self.quick_chat_workspace_initialized = true;
        }
        self.quick_chat_open = true;
    }

    fn close_quick_chat(&mut self) {
        let was_open = self.quick_chat_open;
        self.quick_chat_open = false;
        self.quick_chat_generation = self.quick_chat_generation.wrapping_add(1);
        self.quick_chat_id = None;
        self.quick_chat_title = "Quick Chat".to_owned();
        self.quick_chat_workspace_id = None;
        self.quick_chat_workspace_initialized = false;
        self.quick_chat_messages.clear();
        self.quick_chat_pending = None;
        self.quick_chat_busy = false;
        self.quick_chat_error.clear();
        self.quick_chat_draft.clear();
        self.quick_chat_input_history.reset();
        if self.selection_menu == Some(SelectionMenu::QuickChatWorkspace) {
            self.selection_menu = None;
        }
        if was_open
            && self.primary_view == PrimaryView::Settings
            && self.settings_section == SettingsSection::Archive
            && matches!(self.connection, ConnectionStatus::Connected { .. })
        {
            start_archive_load(self);
        }
    }

    fn load_appearance() -> Self {
        let mut state = Self {
            primary_view: PrimaryView::Home,
            appearance_path: appearance::preference_path(),
            ..Self::default()
        };
        if let Some(path) = &state.appearance_path {
            state.appearance = AppearancePreferences::read(path);
            state.session_checks =
                home_activity::Checks::read(&path.with_file_name("desktop-session-checks.json"));
            state.findings_visibility = findings_view::VisibilityPreferences::read(
                &path.with_file_name("desktop-findings-visibility.json"),
            );
        }
        state.sync_color_edits();
        state
    }

    fn view_location(&self) -> ViewLocation {
        if self.primary_view == PrimaryView::Home {
            return ViewLocation::Home;
        }
        if self.primary_view == PrimaryView::NewResearch {
            return if self.session_swarm_graph_open {
                ViewLocation::Swarm
            } else {
                ViewLocation::NewResearch
            };
        }
        if self.primary_view == PrimaryView::Automations {
            return ViewLocation::Automations;
        }
        if self.primary_view == PrimaryView::Tracking {
            return ViewLocation::Tracking;
        }
        if self.primary_view == PrimaryView::WorkspaceCreation {
            return ViewLocation::WorkspaceCreation(self.workspace_draft.tab);
        }
        if self.primary_view == PrimaryView::Workspace
            && let Some(id) = self.workspace_id
        {
            return ViewLocation::Workspace(id, self.workspace_tab);
        }
        if self.primary_view == PrimaryView::Extensions {
            return ViewLocation::Extensions(
                self.extensions_section,
                self.plugin_tab,
                self.feature_tab,
            );
        }
        if self.primary_view == PrimaryView::Fleet {
            return ViewLocation::Fleet(self.fleet_section, self.fleet.tab);
        }
        match self.settings_section {
            SettingsSection::Providers => ViewLocation::Providers(self.selected),
            SettingsSection::Appearance => ViewLocation::Appearance(self.appearance_tab),
            SettingsSection::Safety => ViewLocation::Safety(self.permissions_tab),
            section => ViewLocation::Settings(section),
        }
    }

    fn check_open_workspace_tab(&mut self) {
        if self.primary_view != PrimaryView::Workspace {
            return;
        }
        let Some(workspace_id) = self.workspace_id else {
            return;
        };
        let kind = match self.workspace_tab {
            workspace_view::WorkspaceTab::Findings => home_activity::Kind::Findings,
            workspace_view::WorkspaceTab::Surfaces => home_activity::Kind::Surfaces,
            _ => return,
        };
        if self.session_checks.mark_workspace(
            &self.session_summaries,
            &workspace_id.to_string(),
            kind,
        ) && let Some(path) = &self.appearance_path
            && let Err(error) = self
                .session_checks
                .write(&path.with_file_name("desktop-session-checks.json"))
        {
            beale_host_log::error!("Could not save checked session activity: {error}");
        }
    }

    fn apply_view_location(&mut self, location: ViewLocation) {
        self.close_sidenav_flyout();
        self.session_insights_open = false;
        self.session_insights_metrics_generation =
            self.session_insights_metrics_generation.wrapping_add(1);
        self.session_insights_metrics = None;
        self.session_insights_metrics_loading = false;
        self.session_insights_metrics_error.clear();
        self.session_insights_compare_generation =
            self.session_insights_compare_generation.wrapping_add(1);
        self.session_insights_compare_id = None;
        self.session_insights_compare_metrics = None;
        self.session_insights_compare_loading = false;
        self.session_insights_compare_error.clear();
        let mut load_workspace = None;
        if location == ViewLocation::NewResearch
            && self.canvas_swarm == Some(swarm_canvas::View::Main)
        {
            self.canvas_swarm = None;
            self.canvas_open =
                self.canvas_subagent.is_some() || self.canvas_surface.active().is_some();
        }
        self.session_swarm_graph_open = location == ViewLocation::Swarm;
        if self.session_swarm_graph_open {
            self.session_sidenav_visible = false;
            self.session_usage_menu = None;
            swarm_graph::start_board_load(self);
        } else {
            self.session_execution_popup = None;
            self.swarm_hovered_agent = None;
            self.swarm_hovered_conversation = None;
            self.session_execution_hovered = None;
            self.session_execution_popup_hovered = false;
        }
        session_sidenav::start_activity_load(self);
        match location {
            ViewLocation::Home => {
                self.primary_view = PrimaryView::Home;
            }
            ViewLocation::Automations => {
                self.primary_view = PrimaryView::Automations;
                self.automations.loaded = false;
            }
            ViewLocation::Tracking => self.primary_view = PrimaryView::Tracking,
            ViewLocation::NewResearch | ViewLocation::Swarm => {
                if self.primary_view == PrimaryView::Workspace {
                    self.research_workspace_view =
                        self.workspace_id.map(|id| (id, self.workspace_tab));
                }
                self.primary_view = PrimaryView::NewResearch;
                self.research_workspace_view = research_header::workspace(self);
                if AUTH_HANDLE.get().is_some() {
                    self.fleet.inventory_view.load();
                }
                new_research::reconcile_compute_selections(self);
                self.reconcile_model_catalog_scope();
            }
            ViewLocation::WorkspaceCreation(tab) => {
                self.primary_view = PrimaryView::WorkspaceCreation;
                self.workspace_draft.tab = if tab == workspace_creation::CreationTab::Surfaces
                    && !extensions_view::surfaces_enabled_for_creation(self)
                {
                    workspace_creation::CreationTab::Rules
                } else {
                    tab
                };
                self.reconcile_model_catalog_scope();
            }
            ViewLocation::Workspace(id, tab) => {
                self.primary_view = PrimaryView::Workspace;
                self.workspace_tab = if tab == workspace_view::WorkspaceTab::Surfaces
                    && !extensions_view::surfaces_enabled(self, &id.to_string())
                {
                    workspace_view::WorkspaceTab::Rules
                } else {
                    tab
                };
                if self.workspace_tab == workspace_view::WorkspaceTab::Findings
                    && !extensions_view::findings_enabled(self, &id.to_string())
                {
                    self.workspace_tab = workspace_view::WorkspaceTab::Rules;
                }
                if self
                    .research_workspace_view
                    .is_some_and(|(workspace, _)| workspace == id)
                {
                    self.research_workspace_view = Some((id, self.workspace_tab));
                }
                if self.workspace_id != Some(id) {
                    self.workspace_guidance_view = workspace_view::GuidanceView::default();
                    if self.canvas_surface.active().is_some() {
                        self.canvas_open = self.canvas_subagent.is_some();
                    }
                    self.canvas_surface.clear();
                    self.workspace_surface_selected = None;
                    self.workspace_id = Some(id);
                    self.workspace_details = None;
                    self.surface_activity = surface_activity::Cache::default();
                    self.workspace_findings.reset();
                    self.workspace_findings
                        .restore_visibility(&self.findings_visibility, id);
                    self.findings_lane_scrolls = findings_view::lane_scrolls();
                    load_workspace = Some(id);
                }
            }
            ViewLocation::Extensions(section, plugin_tab, feature_tab) => {
                self.primary_view = PrimaryView::Extensions;
                self.extensions_section = section;
                self.plugin_tab = plugin_tab;
                self.feature_tab = feature_tab;
            }
            ViewLocation::Fleet(section, tab) => {
                self.primary_view = PrimaryView::Fleet;
                self.fleet_section = section;
                self.fleet.select_tab(section, tab);
            }
            ViewLocation::Providers(provider) => {
                let refresh_models = self.primary_view == PrimaryView::NewResearch
                    || [AuthMethod::Subscription, AuthMethod::ApiKey]
                        .into_iter()
                        .any(|method| {
                            let index = catalog_index(Provider::OpenAi, method);
                            self.model_catalogs[index].is_some()
                                && self.model_catalog_research_modes[index]
                                    != Some(self.daybreak_research_mode)
                        });
                self.primary_view = PrimaryView::Settings;
                self.settings_section = SettingsSection::Providers;
                self.selected = provider;
                if refresh_models {
                    refresh_openai_model_catalogs(self);
                }
            }
            ViewLocation::Appearance(tab) => {
                self.primary_view = PrimaryView::Settings;
                self.settings_section = SettingsSection::Appearance;
                self.appearance_tab = tab;
            }
            ViewLocation::Safety(tab) => {
                self.primary_view = PrimaryView::Settings;
                self.settings_section = SettingsSection::Safety;
                self.permissions_tab = tab;
            }
            ViewLocation::Settings(section) => {
                self.primary_view = PrimaryView::Settings;
                self.settings_section = section;
            }
        }
        self.check_open_workspace_tab();
        self.plugin_add_dialog_open = false;
        self.plugin_browse_setup_open = false;
        self.plugin_source_edit.clear();
        self.plugin_manifest_name = None;
        self.plugin_manifest_text.clear();
        self.plugin_manifest_tool_names.clear();
        self.plugin_manifest_loading = false;
        self.plugin_manifest_error.clear();
        self.plugin_manifest_generation = self.plugin_manifest_generation.wrapping_add(1);
        self.feature_details_id = None;
        self.feature_details = None;
        self.feature_details_mode = beale_contracts::workspace_mode::WorkspaceMode::Security;
        self.feature_details_loading = false;
        self.feature_details_error.clear();
        self.feature_details_generation = self.feature_details_generation.wrapping_add(1);
        self.selection_menu = None;
        self.composer_menu_open = false;
        self.new_research_capacity_open = false;
        self.new_research_time_left_open = false;
        hive_inventory_view::close(self);
        fleet_view::close_edit_vm(self);
        self.color_picker = None;
        self.permission_edit_id = None;
        self.permission_creating = false;
        self.permission_name_edit.clear();
        self.permission_description_edit.clear();
        self.permission_edit_error.clear();
        self.sign_in_prompt = None;
        self.api_key_dialog = false;
        self.api_key_edit.clear();
        self.auth_message.clear();
        self.workspace_surface_dialog_scope = None;
        self.workspace_surface_edit_index = None;
        self.workspace_surface_delete_index = None;
        self.workspace_surface_value.clear();
        self.workspace_surface_error.clear();
        self.workspace_rule_dialog_open = false;
        self.workspace_rule_dialog_error.clear();
        self.workspace_rule_input.clear();
        self.workspace_rule_delete_index = None;
        self.workspace_name_dialog_open = false;
        workspace_registration::close(self);
        self.workspace_name_dialog_error.clear();
        self.workspace_name_dialog_value.clear();
        self.workspace_save_error.clear();
        self.workspace_save_message.clear();
        if self.primary_view != PrimaryView::Workspace
            || self.workspace_tab != workspace_view::WorkspaceTab::Findings
        {
            findings_view::close_record(self);
        }
        if let Some(id) = load_workspace {
            start_workspace_details(self, id);
        }
        if self.primary_view == PrimaryView::Workspace
            && self.workspace_tab == workspace_view::WorkspaceTab::Findings
            && let Some(id) = self.workspace_id
        {
            findings_view::start_load(self, id);
        }
        if self.primary_view == PrimaryView::Settings
            && self.settings_section == SettingsSection::Archive
        {
            start_archive_load(self);
        }
        if self.primary_view == PrimaryView::Settings
            && self.settings_section == SettingsSection::Safety
        {
            permission_settings::start_load(self);
        }
        if self.primary_view == PrimaryView::Extensions {
            extensions_view::start_load(self);
        }
        if self.primary_view == PrimaryView::Fleet {
            fleet_view::start_load(self);
        }
        if self.primary_view == PrimaryView::Automations {
            automations_view::start_load(self);
        }
        if self.primary_view == PrimaryView::Tracking {
            tracking_view::start_load(self);
        }
    }

    fn navigate_to(&mut self, location: ViewLocation) {
        if (self.workspace_create_busy && self.primary_view == PrimaryView::WorkspaceCreation)
            || (self.workspace_save_busy.is_some() && self.primary_view == PrimaryView::Workspace)
        {
            return;
        }
        let current = self.view_location();
        if current != location {
            ViewHistory::push(&mut self.view_history.back, current);
            self.view_history.forward.clear();
        }
        self.apply_view_location(location);
    }

    fn show_section(&mut self, section: SettingsSection) {
        let location = match section {
            SettingsSection::Providers => ViewLocation::Providers(Provider::Anthropic),
            SettingsSection::Appearance => ViewLocation::Appearance(self.appearance_tab),
            SettingsSection::Safety => ViewLocation::Safety(self.permissions_tab),
            section => ViewLocation::Settings(section),
        };
        self.navigate_to(location);
    }

    fn start_workspace_creation(&mut self) {
        self.workspace_draft = workspace_creation::WorkspaceDraft::default();
        self.workspace_create_error.clear();
        self.workspace_scroll = SettingsScroll::for_key("workspace-scroll");
        self.navigate_to(ViewLocation::WorkspaceCreation(
            workspace_creation::CreationTab::Import,
        ));
    }

    fn start_new_research(&mut self) {
        let had_recovery = self.session_recovery.take().is_some();
        self.canvas_subagent = None;
        self.canvas_swarm = None;
        self.canvas_open = self.canvas_surface.active().is_some();
        self.session_input_history.reset();
        self.clear_tool_detail();
        self.session_live_events.clear();
        self.session_steering_messages.clear();
        self.session_message_hovered = None;
        self.session_message_footer_focused = None;
        self.session_steering_pending = false;
        self.session_agent_role = "main".to_owned();
        self.session_agent_tab_manual = false;
        self.session_elapsed_ms = 0;
        self.session_elapsed_base_ms = 0;
        self.session_turn_started = None;
        self.session_agent_started_at.clear();
        self.session_sidenav_visible = false;
        self.session_sidenav_triggered = false;
        self.session_usage_menu = None;
        self.session_usage_row_hovered = None;
        self.session_usage_popup_hovered = false;
        self.session_execution_error = false;
        self.session_execution_popup = None;
        self.session_execution_hovered = None;
        self.session_execution_popup_hovered = false;
        self.swarm_visual.clear();
        self.session_usage_snapshot_index = 0;
        self.session_insights_open = false;
        self.session_subagent_expanded = [false; 3];
        self.session_work_expanded.clear();
        let had_session = self.active_session.take().is_some();
        let was_loading = self.session_loading_id.take().is_some();
        if had_session
            || was_loading
            || had_recovery
            || self.session_busy
            || self.session_submission.is_some()
            || !self.session_error.is_empty()
        {
            self.session_generation = self.session_generation.wrapping_add(1);
            self.session_busy = false;
            self.session_submission = None;
            self.session_stop_id = None;
            self.session_stopping = false;
            self.session_stop_pending = false;
            self.session_pending_prompt = None;
            self.session_pending_role.clear();
            self.session_error.clear();
            self.new_research_prompt.clear();
            self.new_research_goal_mode = false;
            self.new_research_time_limit_minutes.clear();
            self.new_research_swarm_max_agents.clear();
            self.new_research_capacity_open = false;
            self.new_research_time_left_open = false;
            self.session_swarm_limit_open = false;
            self.session_swarm_limit_busy = false;
        }
        self.new_research_workspace_id = if self.primary_view == PrimaryView::Workspace {
            self.workspace_id.map(|id| id.to_string())
        } else {
            self.selected_research_workspace()
                .map(|item| item.id.clone())
        };
        self.navigate_to(ViewLocation::NewResearch);
        refresh_openai_model_catalogs(self);
    }

    fn start_new_research_in_workspace(&mut self, workspace_id: String) {
        let switching_workspace = self.new_research_workspace_id.as_deref() != Some(&workspace_id);
        self.start_new_research();
        if switching_workspace {
            self.new_research_prompt.clear();
        }
        self.new_research_workspace_id = Some(workspace_id);
        refresh_openai_model_catalogs(self);
        new_research::reconcile_compute_selections(self);
    }

    fn finish_session_turn(&mut self, generation: u64, result: Result<SessionDetail, String>) {
        if self.session_generation != generation {
            return;
        }
        self.session_busy = false;
        self.session_submission = None;
        self.session_stop_id = None;
        self.session_stopping = false;
        self.session_stop_pending = false;
        self.session_turn_started = None;
        self.session_agent_started_at.clear();
        self.session_elapsed_ms = 0;
        self.session_elapsed_base_ms = 0;
        match result {
            Ok(detail) => {
                self.open_session_sidenav_for_activity(&detail);
                self.clear_tool_detail();
                self.session_live_events.clear();
                if let Some(summary) = &detail.summary {
                    self.session_summaries.retain(|item| item.id != summary.id);
                    self.session_summaries.insert(0, summary.clone());
                    self.new_research_workspace_id = Some(summary.workspace_id.clone());
                }
                self.active_session = Some(detail);
                if self.session_insights_open {
                    session_insights::refresh(self);
                }
                subagent_canvas::refresh(self);
                self.session_pending_prompt = None;
                self.session_pending_role.clear();
                self.session_error.clear();
            }
            Err(error) => {
                beale_host_log::error!("session turn failed: {error}");
                self.session_error = error;
                if !self.session_live_events.is_empty() {
                    self.session_work_expanded.insert(
                        self.active_session
                            .as_ref()
                            .map_or(0, |detail| detail.messages.len()),
                    );
                }
                if let Some(prompt) = self.session_pending_prompt.take() {
                    self.new_research_prompt = TextEdit::new(prompt);
                }
                self.session_pending_role.clear();
            }
        }
    }

    fn finish_session_load(&mut self, generation: u64, result: Result<SessionDetail, String>) {
        if self.session_generation != generation {
            return;
        }
        self.session_loading_id = None;
        self.session_busy = false;
        self.session_stop_id = None;
        self.session_stopping = false;
        self.session_stop_pending = false;
        self.session_agent_started_at.clear();
        match result {
            Ok(detail) => {
                let has_activity =
                    session_sidenav::has_campaign_activity(&detail) || !detail.subagents.is_empty();
                self.session_live_events.clear();
                self.session_agent_tab_manual = false;
                self.session_work_expanded.clear();
                self.session_usage_menu = None;
                self.session_usage_row_hovered = None;
                self.session_usage_popup_hovered = false;
                self.session_usage_snapshot_index = 0;
                self.session_insights_open = false;
                self.session_subagent_expanded = [false; 3];
                self.clear_tool_detail();
                if let Some(summary) = &detail.summary {
                    self.new_research_workspace_id = Some(summary.workspace_id.clone());
                }
                self.restore_session_model(detail.provider, detail.method, &detail.model);
                self.active_session = Some(detail);
                self.canvas_subagent = None;
                self.canvas_swarm = None;
                self.canvas_open = self.canvas_surface.active().is_some();
                self.set_session_sidenav_after_load(has_activity);
                if let Some(role) = self.active_session.as_ref().and_then(|detail| {
                    detail
                        .messages
                        .iter()
                        .rev()
                        .find(|message| !message.agent_role.is_empty())
                }) {
                    self.session_agent_role = role.agent_role.clone();
                }

                self.new_research_prompt.clear();
                self.session_error.clear();
            }
            Err(error) => {
                self.set_session_sidenav_after_load(false);
                beale_host_log::error!("session load failed: {error}");
                self.session_error = error;
                if !self.session_live_events.is_empty() {
                    self.session_work_expanded.insert(
                        self.active_session
                            .as_ref()
                            .map_or(0, |detail| detail.messages.len()),
                    );
                }
            }
        }
    }

    fn apply_session_progress(&mut self, generation: u64, event: SessionStreamEvent) {
        if self.session_generation != generation || !self.session_busy {
            return;
        }
        if event.turn_number > 0 {
            if self
                .active_session
                .as_ref()
                .is_some_and(|d| event.turn_number <= d.committed_turn_number)
            {
                return;
            }
            if event.turn_number < self.session_stream_turn {
                return;
            }
            self.advance_work_clock(event.turn_number);
        }

        if event.kind == SessionStreamKind::Recovering as i32 {
            if event.text.starts_with("Stop requested.") {
                self.session_stop_pending = true;
            }
            if event.segment_index > 0 {
                self.session_live_events.retain(|item| {
                    !(item.agent_role == event.agent_role
                        && matches!(
                            SessionStreamKind::try_from(item.kind),
                            Ok(SessionStreamKind::MessageDelta | SessionStreamKind::ReasoningDelta)
                        )
                        && item.segment_index >= event.segment_index
                        && item.segment_index < event.segment_index.saturating_add(17))
                });
            }
            self.session_error = event.text;
            return;
        }
        if self.session_error.starts_with("Recovery:") {
            self.session_error.clear();
        }
        if event.kind == SessionStreamKind::AgentStarted as i32 {
            self.session_agent_started_at
                .insert(event.agent_role.clone(), Instant::now());
        } else if event.kind == SessionStreamKind::AgentTurnCompleted as i32 {
            self.session_agent_started_at.remove(&event.agent_role);
        }
        match SessionStreamKind::try_from(event.kind) {
            Ok(SessionStreamKind::FindingRatingUpdated) => {
                if let Some(detail) = &mut self.active_session {
                    detail.finding_score = event.finding_score;
                }
            }
            Ok(
                SessionStreamKind::SessionStarted
                | SessionStreamKind::AgentStarted
                | SessionStreamKind::AgentTurnCompleted,
            ) => {
                let completed_role = event.agent_role.clone();
                if let Some(detail) = event.detail {
                    if self.active_session.as_ref().is_some_and(|current| {
                        current.committed_turn_number > detail.committed_turn_number
                    }) {
                        return;
                    }
                    if let Some(summary) = &detail.summary {
                        self.session_summaries.retain(|item| item.id != summary.id);
                        self.session_summaries.insert(0, summary.clone());
                        self.new_research_workspace_id = Some(summary.workspace_id.clone());
                    }
                    if event.kind == SessionStreamKind::AgentTurnCompleted as i32 {
                        self.session_live_events
                            .retain(|item| item.agent_role != completed_role);
                        if self.session_pending_prompt.as_ref().is_some_and(|prompt| {
                            detail.messages.iter().any(|message| {
                                message.role == beale_contracts::v1::SessionRole::User as i32
                                    && message.agent_role == self.session_pending_role
                                    && message.text == *prompt
                            })
                        }) {
                            self.session_pending_prompt = None;
                            self.session_pending_role.clear();
                        }
                    }
                    self.open_session_sidenav_for_activity(&detail);
                    self.active_session = Some(detail);
                    subagent_canvas::refresh(self);
                }
            }
            Ok(SessionStreamKind::MessageDelta | SessionStreamKind::ReasoningDelta) => {
                if let Some(existing) = self.session_live_events.iter_mut().rev().find(|item| {
                    item.kind == event.kind
                        && item.turn_number == event.turn_number
                        && item.segment_index == event.segment_index
                        && item.agent_role == event.agent_role
                        && item.subagent_id == event.subagent_id
                }) {
                    if existing.text.len().saturating_add(event.text.len()) <= 2_097_152 {
                        existing.text.push_str(&event.text);
                    }
                } else {
                    self.session_live_events.push(event);
                }
            }
            Ok(SessionStreamKind::ToolStarted) => {
                self.session_live_events.push(event);
            }
            Ok(SessionStreamKind::SleepUpdated) => {
                if let Some(sleep) = &event.sleep {
                    if let Some(existing) = self.session_live_events.iter_mut().find(|item| {
                        item.sleep
                            .as_ref()
                            .is_some_and(|prior| prior.tool_id == sleep.tool_id)
                    }) {
                        *existing = event;
                    } else {
                        self.session_live_events.push(event);
                    }
                }
            }
            Ok(SessionStreamKind::ToolFinished) => {
                let visual_agent = self
                    .active_session
                    .as_ref()
                    .and_then(|detail| detail.summary.as_ref())
                    .map(|summary| summary.id.as_str())
                    .filter(|session_id| self.swarm_visual.record_tool(session_id, &event))
                    .map(|_| event.subagent_id.clone());
                if session_sidenav::campaign_activity_event(&event) {
                    self.activate_session_sidenav();
                }
                if let Some(tool_id) = event.tool.as_ref().map(|tool| tool.id.clone()) {
                    if let Some(existing) =
                        self.session_live_events.iter_mut().rev().find(|item| {
                            item.tool.as_ref().is_some_and(|prior| prior.id == tool_id)
                        })
                    {
                        existing.kind = SessionStreamKind::ToolFinished as i32;
                        existing.tool = event.tool.clone();
                        existing.tool_detail = event.tool_detail.clone();
                    } else {
                        self.session_live_events.push(event.clone());
                    }
                    if self.expanded_tool_id.as_deref() == Some(tool_id.as_str()) {
                        self.tool_detail = event.tool_detail;
                        self.tool_detail_busy = false;
                        self.tool_detail_error.clear();
                    }
                }
                if let Some(agent_id) = visual_agent
                    && !swarm_graph::current_execution(self).is_some_and(|snapshot| {
                        snapshot.servers.iter().any(|server| {
                            server.resources.iter().any(|resource| {
                                resource.agents.iter().any(|agent| agent.id == agent_id)
                            })
                        })
                    })
                {
                    session_sidenav::start_execution_load(self);
                }
            }
            Ok(SessionStreamKind::SubagentsSpawned) => self.activate_session_sidenav(),
            Ok(SessionStreamKind::SubagentStarted | SessionStreamKind::SubagentCompleted) => {
                if let Some(summary) = &event.subagent
                    && let Some(view) = self.canvas_subagent.as_mut()
                    && view.summary.id == summary.id
                {
                    view.update_summary(summary);
                }
                self.session_live_events.push(event);
                self.activate_session_sidenav();
                session_sidenav::start_execution_load(self);
            }
            Ok(SessionStreamKind::UsageUpdated) => self.session_live_events.push(event),
            Ok(SessionStreamKind::TurnCompleted) => {
                if let Some(detail) = event.detail {
                    self.clear_tool_detail();
                    self.session_live_events.clear();
                    self.session_elapsed_ms = 0;
                    self.session_elapsed_base_ms = 0;
                    self.session_agent_started_at.clear();
                    self.session_turn_started = Some(Instant::now());
                    self.session_pending_prompt = None;
                    self.session_pending_role.clear();
                    self.open_session_sidenav_for_activity(&detail);
                    if let Some(summary) = &detail.summary {
                        self.session_summaries.retain(|item| item.id != summary.id);
                        self.session_summaries.insert(0, summary.clone());
                        self.new_research_workspace_id = Some(summary.workspace_id.clone());
                    }
                    self.active_session = Some(detail);
                    subagent_canvas::refresh(self);
                    if !self.session_agent_tab_manual
                        && let Some(role) = self.active_session.as_ref().and_then(|detail| {
                            detail
                                .messages
                                .iter()
                                .rev()
                                .find(|message| !message.agent_role.is_empty())
                        })
                    {
                        self.session_agent_role = role.agent_role.clone();
                    }
                }
            }
            _ => {}
        }
    }

    fn activate_session_sidenav(&mut self) {
        if !self.session_sidenav_triggered {
            self.session_sidenav_triggered = true;
            if !self.canvas_open && !self.session_swarm_graph_open {
                self.session_sidenav_visible = true;
            }
        }
        session_sidenav::start_activity_load(self);
    }

    pub(crate) fn session_role_busy(&self) -> bool {
        self.session_busy
    }

    pub(crate) fn session_role_live_ms(&self) -> u64 {
        if self.session_busy {
            self.session_elapsed_ms
        } else {
            0
        }
    }

    fn open_session_sidenav_for_activity(&mut self, detail: &SessionDetail) {
        if session_sidenav::has_campaign_activity(detail) || !detail.subagents.is_empty() {
            self.activate_session_sidenav();
        }
    }

    fn set_session_sidenav_after_load(&mut self, has_activity: bool) {
        if has_activity {
            self.activate_session_sidenav();
        } else {
            self.session_sidenav_visible = false;
            self.session_sidenav_triggered = false;
        }
    }

    fn clear_tool_detail(&mut self) {
        self.expanded_tool_id = None;
        self.tool_detail = None;
        self.tool_detail_busy = false;
        self.tool_detail_error.clear();
        self.tool_detail_generation = self.tool_detail_generation.wrapping_add(1);
    }

    fn finish_tool_detail(
        &mut self,
        generation: u64,
        result: Result<SessionToolDetailPage, String>,
    ) {
        if self.tool_detail_generation != generation {
            return;
        }
        self.tool_detail_busy = false;
        match result {
            Ok(page) if self.expanded_tool_id.as_deref() == Some(&page.id) => {
                self.tool_detail = Some(page);
                self.tool_detail_error.clear();
            }
            Ok(_) => {}
            Err(error) => self.tool_detail_error = error,
        }
    }

    fn selected_research_workspace(&self) -> Option<&WorkspaceSummary> {
        self.new_research_workspace_id
            .as_deref()
            .and_then(|id| self.workspaces.iter().find(|item| item.id == id))
            .or_else(|| {
                self.workspace_id.and_then(|id| {
                    self.workspaces
                        .iter()
                        .find(|item| item.id == id.to_string())
                })
            })
            .or_else(|| self.workspaces.first())
    }

    fn open_workspace(&mut self, id: uuid::Uuid) {
        self.navigate_to(ViewLocation::Workspace(
            id,
            if extensions_view::findings_enabled(self, &id.to_string()) {
                workspace_view::WorkspaceTab::Findings
            } else if extensions_view::surfaces_enabled(self, &id.to_string()) {
                workspace_view::WorkspaceTab::Surfaces
            } else {
                workspace_view::WorkspaceTab::Rules
            },
        ));
    }

    fn cancel_workspace_creation(&mut self) {
        if self.workspace_create_busy || self.workspace_draft.import_pending_id.is_some() {
            return;
        }
        self.leave_workspace_creation();
    }

    fn cancel_workspace_import(&mut self) {
        if let Some(cancel) = self.workspace_draft.import_cancel.take() {
            let _ = cancel.send(());
        }
        self.workspace_draft.import_pending_id = None;
        self.workspace_draft.import_transcript.clear();
    }

    fn leave_workspace_creation(&mut self) {
        self.workspace_draft = workspace_creation::WorkspaceDraft::default();
        self.workspace_create_error.clear();
        self.view_history
            .back
            .retain(|location| !matches!(location, ViewLocation::WorkspaceCreation(_)));
        self.view_history
            .forward
            .retain(|location| !matches!(location, ViewLocation::WorkspaceCreation(_)));
        if self.view_history.back.last() == Some(&ViewLocation::Home) {
            self.view_history.back.pop();
        }
        self.apply_view_location(ViewLocation::Home);
    }

    fn go_back(&mut self) {
        if (self.workspace_create_busy && self.primary_view == PrimaryView::WorkspaceCreation)
            || (self.workspace_save_busy.is_some() && self.primary_view == PrimaryView::Workspace)
        {
            return;
        }
        if let Some(location) = self.view_history.back.pop() {
            let current = self.view_location();
            ViewHistory::push(&mut self.view_history.forward, current);
            self.apply_view_location(location);
        }
    }

    fn go_forward(&mut self) {
        if (self.workspace_create_busy && self.primary_view == PrimaryView::WorkspaceCreation)
            || (self.workspace_save_busy.is_some() && self.primary_view == PrimaryView::Workspace)
        {
            return;
        }
        if let Some(location) = self.view_history.forward.pop() {
            let current = self.view_location();
            ViewHistory::push(&mut self.view_history.back, current);
            self.apply_view_location(location);
        }
    }

    fn finish_workspace_create(&mut self, result: Result<WorkspaceSummary, String>) {
        self.workspace_create_busy = false;
        match result {
            Ok(summary) => {
                self.pending_workspace_id = Some(summary.id.clone());
                if !self.workspaces.iter().any(|item| item.id == summary.id) {
                    self.workspaces.push(summary);
                }
                self.workspace_list_loaded = true;
                self.reconcile_model_catalog_scope();
                new_research::reconcile_compute_selections(self);
                self.workspace_list_error.clear();
                if self.primary_view == PrimaryView::WorkspaceCreation {
                    self.leave_workspace_creation();
                }
            }
            Err(error) => self.workspace_create_error = error,
        }
    }

    fn finish_workspace_import(
        &mut self,
        id: uuid::Uuid,
        result: Result<beale_contracts::v1::WorkspaceImportResult, String>,
        tx: &mut Tx,
    ) {
        if self.workspace_draft.import_pending_id != Some(id) {
            return;
        }
        self.workspace_draft.import_pending_id = None;
        self.workspace_draft.import_cancel = None;
        self.workspace_draft.import_transcript.clear();
        match result {
            Ok(result) => match self.workspace_draft.apply_import(result) {
                Ok(()) => {
                    self.workspace_draft.error = None;
                    self.navigate_to(ViewLocation::WorkspaceCreation(
                        workspace_creation::CreationTab::Foundation,
                    ));
                    tx.scroll_to_y("workspace-scroll", 0.0);
                }
                Err(error) => self.workspace_draft.error = Some(error),
            },
            Err(error) => self.workspace_create_error = error,
        }
    }

    fn apply_workspace_list(&mut self, result: Result<Vec<WorkspaceSummary>, String>) -> bool {
        if self.workspace_create_busy || self.workspace_removal.busy {
            return false;
        }
        match result {
            Ok(workspaces) => {
                if self
                    .workspace_removal
                    .pending_ids
                    .iter()
                    .any(|id| workspaces.iter().any(|item| &item.id == id))
                {
                    return false;
                }
                self.workspace_removal.pending_ids.clear();
                if self
                    .pending_workspace_id
                    .as_ref()
                    .is_some_and(|id| !workspaces.iter().any(|workspace| &workspace.id == id))
                {
                    return false;
                }
                self.pending_workspace_id = None;
                if self.workspace_list_loaded
                    && self.workspace_list_error.is_empty()
                    && self.workspaces == workspaces
                {
                    return false;
                }
                self.workspaces = workspaces;
                if self.primary_view == PrimaryView::NewResearch {
                    self.new_research_workspace_id = self
                        .selected_research_workspace()
                        .map(|item| item.id.clone());
                }
                self.workspace_list_loaded = true;
                self.reconcile_model_catalog_scope();
                new_research::reconcile_compute_selections(self);
                self.workspace_list_error.clear();
            }
            Err(error) => {
                if !self.workspace_list_loaded && self.workspace_list_error == error {
                    return false;
                }
                self.workspace_list_error = error;
            }
        }
        true
    }

    fn finish_workspace_details(
        &mut self,
        id: uuid::Uuid,
        generation: u64,
        result: Result<workspaces::WorkspaceSections, String>,
    ) {
        if self.workspace_id != Some(id) || self.workspace_details_generation != generation {
            return;
        }
        self.workspace_details_loading = false;
        match result {
            Ok(sections) => {
                let _ = sections.campaign.enabled_feature_ids;
                self.workspace_foundation_revision = sections.foundation_revision;
                self.workspace_surfaces_revision = sections.surfaces_revision;
                self.workspace_surface_revisions = sections.surface_revisions;
                self.workspace_surface_cursor = sections.surface_cursor;
                self.workspace_rules_revision = sections.rules_revision;
                self.workspace_name_edit = TextEdit::new(
                    sections
                        .details
                        .summary
                        .as_ref()
                        .map_or("", |summary| &summary.name),
                );
                self.workspace_logo_edit = sections
                    .details
                    .summary
                    .as_ref()
                    .map_or_else(Vec::new, |summary| summary.logo_rgba.clone());
                self.workspace_guidance_edit = TextEdit::new(&sections.details.guidance);
                self.workspace_surface_edits = sections.details.surfaces.clone();
                self.workspace_surface_focus = workspace_surface_layout::Focus::All;
                self.workspace_surface_query.clear();
                self.workspace_surface_explorer = workspace_surface_layout::Explorer::default();
                self.workspace_surface_graph_scroll =
                    SettingsScroll::for_key("workspace-surface-network-scroll");
                surface_canvas::sync(self);
                self.workspace_surface_connecting = None;
                self.workspace_surface_relationship_target = None;
                self.workspace_rule_edits = sections.details.rules.clone();
                self.workspace_rule_delete_index = None;
                if let Some(summary) = &sections.details.summary
                    && let Some(item) = self
                        .workspaces
                        .iter_mut()
                        .find(|item| item.id == summary.id)
                {
                    *item = summary.clone();
                }
                let remaining = sections.surface_total > sections.details.surfaces.len() as u64;
                self.workspace_surface_loading = false;
                self.workspace_surface_job = sections.surface_job;
                self.workspace_details = Some(sections.details);
                self.workspace_details_error.clear();
                self.workspace_save_error.clear();
                self.workspace_save_message.clear();
                if remaining {
                    surface_transport::start_background_load(self, id, generation);
                }
            }
            Err(error) => self.workspace_details_error = error,
        }
    }

    fn finish_workspace_save(
        &mut self,
        id: uuid::Uuid,
        tab: workspace_view::WorkspaceTab,
        result: Result<WorkspaceSaveResult, String>,
    ) {
        if self.workspace_id != Some(id) || self.workspace_save_busy != Some(tab) {
            return;
        }
        self.workspace_save_busy = None;
        match result {
            Ok(WorkspaceSaveResult::Foundation(saved, target)) => {
                self.workspace_foundation_revision = saved.revision;
                if let Some(details) = &mut self.workspace_details {
                    details.summary = saved.summary.clone();
                    details.guidance = saved.guidance.clone();
                }
                if let Some(summary) = saved.summary {
                    if let Some(item) = self
                        .workspaces
                        .iter_mut()
                        .find(|item| item.id == summary.id)
                    {
                        *item = summary.clone();
                    }
                    if target == FoundationSaveTarget::Identity {
                        self.workspace_logo_edit = summary.logo_rgba;
                        self.workspace_name_edit = TextEdit::new(summary.name);
                    }
                }
                if target == FoundationSaveTarget::Agents {
                    self.workspace_guidance_edit = TextEdit::new(saved.guidance);
                }
                self.workspace_save_message = match target {
                    FoundationSaveTarget::Identity => "Identity saved.",
                    FoundationSaveTarget::Agents => "AGENTS.md saved.",
                }
                .to_owned();
            }
            Ok(WorkspaceSaveResult::Surfaces(saved)) => {
                self.workspace_surface_job = None;
                self.workspace_surfaces_revision = saved.revision;
                self.workspace_surface_revisions = saved.revisions;
                self.workspace_surface_cursor = saved.cursor;
                self.workspace_surface_edits = saved.surfaces.clone();
                surface_canvas::sync(self);
                if let Some(details) = &mut self.workspace_details {
                    details.surfaces = saved.surfaces;
                }
                self.workspace_save_message = "Surfaces saved.".to_owned();
            }
            Ok(WorkspaceSaveResult::Rules(saved)) => {
                self.workspace_rules_revision = saved.revision;
                self.workspace_rule_edits = saved.rules.clone();
                if let Some(details) = &mut self.workspace_details {
                    details.rules = saved.rules;
                }
                self.workspace_save_message = "Rules saved.".to_owned();
            }
            Err(error) => {
                if tab == workspace_view::WorkspaceTab::Rules
                    && let Some(details) = &self.workspace_details
                {
                    self.workspace_rule_edits = details.rules.clone();
                }
                self.workspace_save_error = error;
            }
        }
    }

    fn sync_heat_edits(&mut self) {
        self.heat_edits = std::array::from_fn(|index| {
            TextEdit::new(
                self.appearance
                    .heat_color(self.appearance.theme, HeatLevel::ALL[index]),
            )
        });
    }

    fn sync_palette_edits(&mut self) {
        self.palette_edits = std::array::from_fn(|index| {
            TextEdit::new(
                self.appearance
                    .palette_color(self.appearance.theme, PaletteColor::ALL[index]),
            )
        });
    }

    fn sync_color_edits(&mut self) {
        self.sync_heat_edits();
        self.sync_palette_edits();
    }

    fn color_value(&self, target: ColorTarget) -> &str {
        match target {
            ColorTarget::Heat(level) => self.appearance.heat_color(self.appearance.theme, level),
            ColorTarget::Theme(field) => {
                self.appearance.palette_color(self.appearance.theme, field)
            }
        }
    }

    fn set_color_value(&mut self, target: ColorTarget, hex: String) {
        match target {
            ColorTarget::Heat(level) => {
                self.appearance
                    .set_heat_color(self.appearance.theme, level, Some(hex.clone()));
                self.heat_edits[level.index()].text = hex;
            }
            ColorTarget::Theme(field) => {
                self.appearance
                    .set_palette_color(self.appearance.theme, field, Some(hex.clone()));
                self.palette_edits[field.index()].text = hex;
                #[cfg(target_os = "windows")]
                if field == PaletteColor::Border {
                    with_windows_window(|hwnd| {
                        windows_frame::set_border_color(hwnd, &self.appearance);
                    });
                }
            }
        }
    }

    fn save_appearance(&mut self) {
        self.appearance_error = self
            .appearance_path
            .as_ref()
            .and_then(|path| self.appearance.write(path).err())
            .map_or_else(String::new, |_| {
                "Could not save appearance settings on this device.".to_owned()
            });
    }
}

fn toggle_color_picker(state: &mut State, target: ColorTarget) {
    if state
        .color_picker
        .as_ref()
        .is_some_and(|picker| picker.target == target)
    {
        state.color_picker = None;
        return;
    }
    let hex = state.color_value(target).to_owned();
    if let Some(hsv) = Hsv::from_hex(&hex) {
        state.color_picker = Some(ColorPickerState {
            target,
            hsv,
            drag_start_hex: hex,
        });
        state.selection_menu = None;
    }
}

#[derive(Clone, Copy)]
enum PickerAxis {
    Area,
    Hue,
}

fn drag_color_picker(state: &mut State, drag: &mut Drag, tx: &mut Tx, axis: PickerAxis) {
    let Some(target) = state.color_picker.as_ref().map(|picker| picker.target) else {
        return;
    };
    tx.instant();
    if drag.phase == Phase::Down {
        let original = state.color_value(target).to_owned();
        if let Some(picker) = &mut state.color_picker {
            picker.drag_start_hex = original;
        }
    }
    if drag.phase == Phase::Up && drag.cancelled() {
        let original = state.color_picker.as_ref().unwrap().drag_start_hex.clone();
        if let Some(picker) = &mut state.color_picker {
            picker.hsv = Hsv::from_hex(&original).unwrap();
        }
        state.set_color_value(target, original);
        return;
    }
    let hsv = {
        let picker = state.color_picker.as_mut().unwrap();
        match axis {
            PickerAxis::Area => {
                picker.hsv.saturation = (drag.x / drag.w).clamp(0.0, 1.0);
                picker.hsv.value = (1.0 - drag.y / drag.h).clamp(0.0, 1.0);
            }
            PickerAxis::Hue => picker.hsv.hue = (drag.x / drag.w).clamp(0.0, 0.999_999),
        }
        picker.hsv
    };
    state.set_color_value(target, hsv.hex());
    if drag.phase == Phase::Up {
        state.save_appearance();
    }
}

static AUTH_HANDLE: std::sync::OnceLock<rune::AppHandle<State>> = std::sync::OnceLock::new();

fn parse_positive_limit(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() {
        Some(0)
    } else {
        value
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| value.parse::<u64>().ok())
            .flatten()
            .filter(|limit| *limit > 0 && *limit <= i64::MAX as u64)
    }
}

fn parse_swarm_limit(value: &str) -> Option<u32> {
    u32::try_from(parse_positive_limit(value)?)
        .ok()
        .filter(|value| *value <= beale_contracts::MAX_SESSION_SWARM_MAX_AGENTS)
}

fn update_session_swarm_limit(state: &mut State) {
    if state.session_swarm_limit_busy {
        return;
    }
    let Some(id) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.id.clone())
    else {
        return;
    };
    let Some(value) = parse_swarm_limit(&state.session_swarm_limit_edit.text) else {
        state.session_error =
            "Swarm maximum must be 1 to 1024, or blank for unlimited agents.".to_owned();
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.session_swarm_limit_busy = true;
    state.session_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::update_swarm_limit(&client, addr, &id, value))
        })();
        handle.update(move |state, _| {
            if state
                .active_session
                .as_ref()
                .and_then(|detail| detail.summary.as_ref())
                .is_none_or(|summary| summary.id != id)
            {
                return;
            }
            state.session_swarm_limit_busy = false;
            match result {
                Ok(value) => {
                    if let Some(detail) = state.active_session.as_mut() {
                        detail.swarm_max_agents = value;
                    }
                    state.session_swarm_limit_open = false;
                }
                Err(error) => state.session_error = error,
            }
        });
    });
}

fn start_session_turn(state: &mut State) {
    if state.session_recovery.is_some() {
        return;
    }
    if state.session_busy {
        return;
    }
    if state.workspaces.is_empty() {
        state.session_error = "Create a workspace before sending.".to_owned();
        return;
    }
    let prompt = state.new_research_prompt.text.trim().to_owned();
    if prompt.is_empty() {
        return;
    }
    let Some(workspace_id) = state
        .selected_research_workspace()
        .map(|item| item.id.clone())
    else {
        state.session_error = "Choose a workspace before sending.".to_owned();
        return;
    };
    let Some(model) = new_research::selected_model(state) else {
        state.session_error = "Choose an available model before sending.".to_owned();
        return;
    };
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.session_error = "App-server connection is not ready.".to_owned();
        return;
    }
    let Some(_) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    let session_id = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .filter(|summary| summary.workspace_id == workspace_id)
        .map_or_else(String::new, |summary| summary.id.clone());
    let goal_mode = state.new_research_goal_mode
        && extensions_view::goal_mode_enabled(state)
        && session_id.is_empty();
    let time_limit_minutes = if session_id.is_empty() {
        let Some(minutes) = parse_positive_limit(&state.new_research_time_limit_minutes.text)
            .filter(|minutes| *minutes <= beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES)
        else {
            state.session_error =
                "Time limit must be a positive whole number of minutes.".to_owned();
            return;
        };
        minutes
    } else {
        0
    };

    let swarm_max_agents = if session_id.is_empty() && new_research::subagents_selected(state) {
        let Some(value) = parse_swarm_limit(&state.new_research_swarm_max_agents.text) else {
            state.session_error =
                "Swarm maximum must be 1 to 1024, or blank for unlimited agents.".to_owned();
            return;
        };
        value
    } else {
        0
    };

    let request = SubmitSessionTurnRequest {
        time_limit_minutes,
        swarm_max_agents,
        compute: session_id.is_empty().then(|| {
            if new_research::subagents_selected(state) {
                beale_contracts::compute::Selection {
                    phase: (state.new_research_swarm == new_research::SwarmConfiguration::Oai948)
                        .then_some(beale_contracts::coverage::Phase::FindAuditTargets),
                    lead: state.new_research_compute[1],
                    discovery: state.new_research_compute[2],
                    validation: state.new_research_compute[3],
                    swarm_configuration: Some(
                        if state.new_research_swarm == new_research::SwarmConfiguration::Oai948 {
                            beale_contracts::compute::SwarmConfiguration::Oai948
                        } else {
                            beale_contracts::compute::SwarmConfiguration::Subagents
                        },
                    ),
                    ..Default::default()
                }
                .into()
            } else {
                beale_contracts::compute::Selection {
                    agent: state.new_research_compute[0],
                    swarm_configuration: Some(beale_contracts::compute::SwarmConfiguration::None),
                    ..Default::default()
                }
                .into()
            }
        }),
        workspace_id,
        session_id,
        provider: model.provider.id() as i32,
        method: model.method as i32,
        model: model.id,
        prompt: prompt.clone(),
        reasoning_effort: state.new_research_effort.wire() as i32,
        goal_mode,
        goal_max_turns: 0,
        goal_max_duration_minutes: 0,
        repeat_preset: String::new(),
        agent_role: String::new(),
    };

    begin_session_stream(state, request, uuid::Uuid::new_v4().to_string());
}

fn begin_session_stream(state: &mut State, request: SubmitSessionTurnRequest, turn_id: String) {
    begin_session_stream_after(state, request, turn_id, 0, (0, 0));
}

fn begin_session_stream_after(
    state: &mut State,
    request: SubmitSessionTurnRequest,
    turn_id: String,
    after_event: u64,
    work_time: (u64, u64),
) {
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.new_research_workspace_id = Some(request.workspace_id.clone());
    state.restore_session_model(request.provider, request.method, &request.model);
    let prompt = request.prompt.clone();
    state.session_generation = state.session_generation.wrapping_add(1);
    let generation = state.session_generation;
    state.session_busy = true;
    state.session_stop_id = Some(turn_id.clone());
    state.session_steering_pending = false;
    state.session_recovery = None;
    let submission = sessions::SubmissionControl::after_event(after_event);
    state.session_submission = Some(submission.clone());
    state.session_stopping = false;
    state.session_stop_pending = false;
    state.session_error = if after_event > 0 {
        "Recovery: waiting for saved session activity from the app server.".into()
    } else {
        String::new()
    };
    {
        state.session_live_events.clear();
        state.session_agent_tab_manual = false;
        state.session_elapsed_ms = 0;
        state.session_elapsed_base_ms = 0;
        state.session_turn_started = Some(Instant::now());
        state.session_agent_started_at.clear();
        state.session_pending_turn = state
            .active_session
            .as_ref()
            .map_or(1, |d| d.committed_turn_number.saturating_add(1));
        state.restore_work_clock(work_time.0, work_time.1);
        state.session_pending_prompt = Some(prompt);
        state.session_pending_prompt_at_ms = new_research::message_time_now();
        state.session_steering_messages.clear();
        state.session_pending_role = if request.agent_role.is_empty() {
            state.session_agent_role.clone()
        } else {
            request.agent_role.clone()
        };
    }
    state.new_research_prompt.clear();
    state.new_research_capacity_open = false;
    state.new_research_time_left_open = false;
    state.session_input_history.reset();
    let timer_running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let timer_handle = handle.clone();
    let timer_flag = timer_running.clone();
    std::thread::spawn(move || {
        while timer_flag.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(1));
            if !timer_flag.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            timer_handle.update(move |state, _| {
                if state.session_generation == generation && state.session_busy {
                    state.session_elapsed_ms = state.session_elapsed_base_ms.saturating_add(
                        state.session_turn_started.map_or(0, |started| {
                            started.elapsed().as_millis().min(u64::MAX as u128) as u64
                        }),
                    );
                }
            });
        }
    });
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::stream_client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            let progress_handle = handle.clone();
            let stop_handle = handle.clone();
            runtime.block_on(sessions::submit_stream(
                &client,
                addr,
                request,
                &turn_id,
                submission,
                move |event| {
                    progress_handle
                        .update(move |state, _| state.apply_session_progress(generation, event));
                },
                move |error| {
                    stop_handle.update(move |state, _| {
                        if state.session_generation == generation && state.session_busy {
                            state.session_stopping = false;
                            state.session_error = error;
                        }
                    });
                },
            ))
        })();
        timer_running.store(false, std::sync::atomic::Ordering::Relaxed);
        handle.update(move |state, _| {
            let failed = result.is_err();
            state.finish_session_turn(generation, result);
            if failed && state.session_generation == generation {
                session_recovery::check(state, turn_id);
            }
        });
    });
}

fn send_session_steering(state: &mut State) {
    if !state.session_busy || state.session_steering_pending {
        return;
    }
    let Some(turn_id) = state.session_stop_id.clone() else {
        return;
    };
    let message = state.new_research_prompt.text.trim().to_owned();
    if message.is_empty() {
        return;
    }
    if message.len() > beale_contracts::swarm::MAX_STEERING_BYTES {
        state.session_error = "Direction exceeds the 4 KB limit.".into();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".into();
        return;
    };
    let generation = state.session_generation;
    state.session_steering_pending = true;
    let sent_at_ms = new_research::message_time_now();
    state.new_research_prompt.clear();
    state.session_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::steer_turn(
                &client,
                addr,
                &turn_id,
                beale_contracts::swarm::SteeringRequest {
                    id: uuid::Uuid::new_v4().to_string(),
                    message: message.clone(),
                },
            ))
        })();
        handle.update(move |state, _| {
            if state.session_generation != generation {
                return;
            }
            state.session_steering_pending = false;
            match result {
                Ok(()) => {
                    state.session_steering_messages.push((message, sent_at_ms));
                    if state.session_steering_messages.len() > 16 {
                        state.session_steering_messages.remove(0);
                    }
                }
                Err(error) => {
                    if state.new_research_prompt.text.is_empty() {
                        state.new_research_prompt.replace_text(message);
                    }
                    state.session_error = error;
                }
            }
        });
    });
}

fn stop_session_turn(state: &mut State) {
    if !state.session_busy || state.session_stopping {
        return;
    }
    let Some(turn_id) = state.session_stop_id.clone() else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    let generation = state.session_generation;
    state.session_stopping = true;
    if let Some(control) = &state.session_submission {
        // A POST may already be in flight even before its response registers.
        // Signal both paths: the stream replays Stop after admission, and the
        // direct request covers a turn that was admitted without a response.
        control.cancel();
    }
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::stop_turn(&client, addr, &turn_id))
        })();
        handle.update(move |state, _| {
            if state.session_generation != generation || !state.session_busy {
                return;
            }
            match result {
                Ok(()) => {
                    state.session_stop_pending = true;
                    // Stop is an acknowledgment of the request, not proof that
                    // every guest has terminated. Keep Retry available if the
                    // completion stream stays pending.
                    let handle = AUTH_HANDLE.get().cloned();
                    if let Some(handle) = handle {
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(15));
                            handle.update(move |state, _| {
                                if state.session_generation == generation
                                    && state.session_busy
                                    && state.session_stopping
                                {
                                    state.session_stopping = false;
                                    state.session_error = "Stop is still pending. Some agents have not confirmed termination; you can retry Stop.".into();
                                }
                            });
                        });
                    }
                }
                Err(error) => {
                    state.session_stopping = false;
                    state.session_error = error;
                }
            }
        });
    });
}

fn settle_stopped_session_turn(state: &mut State) {
    if !state.session_busy || !state.session_stop_pending || state.session_stopping {
        return;
    }
    let Some(turn_id) = state.session_stop_id.clone() else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".into();
        return;
    };
    let generation = state.session_generation;
    state.session_stopping = true;
    state.session_error = "Fencing unconfirmed assignments...".into();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::settle_stopped_turn(&client, addr, &turn_id))
        })();
        handle.update(move |state, _| {
            if state.session_generation != generation || !state.session_busy {
                return;
            }
            state.session_stopping = false;
            state.session_error = match result {
                Ok(()) => "Unconfirmed assignments were fenced. Waiting for the saved turn to close; external guest processes may still be running.".into(),
                Err(error) => error,
            };
        });
    });
}

fn start_session_load(state: &mut State, id: String) {
    state.session_recovery = None;
    state.session_swarm_limit_open = false;
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.session_error = "App-server connection is not ready.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.session_generation = state.session_generation.wrapping_add(1);
    let generation = state.session_generation;
    state.session_loading_id = Some(id.clone());
    state.session_busy = true;
    state.session_execution_error = false;
    state.session_execution_popup = None;
    state.session_execution_hovered = None;
    state.session_agent_started_at.clear();
    state.session_stop_id = None;
    state.session_steering_pending = false;
    state.session_stopping = false;
    state.session_stop_pending = false;
    state.session_sidenav_triggered = false;
    state.session_usage_menu = None;
    state.session_usage_row_hovered = None;
    state.session_usage_popup_hovered = false;
    state.session_usage_snapshot_index = 0;
    state.session_insights_open = false;
    state.session_insights_metrics_generation =
        state.session_insights_metrics_generation.wrapping_add(1);
    state.session_insights_metrics = None;
    state.session_insights_metrics_loading = false;
    state.session_insights_metrics_error.clear();
    state.session_insights_compare_generation =
        state.session_insights_compare_generation.wrapping_add(1);
    state.session_insights_compare_id = None;
    state.session_insights_compare_metrics = None;
    state.session_insights_compare_loading = false;
    state.session_insights_compare_error.clear();
    state.session_turn_started = None;
    state.session_elapsed_ms = 0;
    state.session_elapsed_base_ms = 0;
    state.session_error.clear();
    state.session_pending_prompt = None;
    state.session_steering_messages.clear();
    state.session_pending_role.clear();
    state.new_research_workspace_id = state
        .session_summaries
        .iter()
        .find(|summary| summary.id == id)
        .map(|summary| summary.workspace_id.clone());
    if state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .is_none_or(|summary| summary.id != id)
    {
        state.active_session = None;
        state.session_swarm_limit_busy = false;
        state.session_live_events.clear();
    }
    state.new_research_prompt.clear();
    state.session_input_history.reset();
    state.navigate_to(ViewLocation::NewResearch);
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(async {
                let recovery = sessions::recovery(&client, addr, &id).await?;
                if recovery.request.is_some() {
                    // A first turn may have no committed transcript yet.
                    let detail = sessions::load(&client, addr, &id).await.ok();
                    Ok((detail, recovery))
                } else {
                    Ok((Some(sessions::load(&client, addr, &id).await?), recovery))
                }
            })
        })();
        handle.update(move |state, _| {
            if state.session_generation != generation {
                return;
            }
            match result {
                Ok((detail, recovery)) => {
                    if !recovery.unresolved_tools.is_empty() {
                        state.active_session = detail;
                        state.session_loading_id = None;
                        let has_activity = state.active_session.as_ref().is_some_and(|detail| {
                            session_sidenav::has_campaign_activity(detail)
                                || !detail.subagents.is_empty()
                        });
                        state.set_session_sidenav_after_load(has_activity);
                        session_recovery::show(state, recovery);
                        return;
                    }
                    if let Some(request) = recovery.request {
                        let stop_requested = recovery.stop_requested;
                        state.active_session = detail;
                        state.session_loading_id = None;
                        let has_activity = state.active_session.as_ref().is_some_and(|detail| {
                            session_sidenav::has_campaign_activity(detail)
                                || !detail.subagents.is_empty()
                        });
                        state.set_session_sidenav_after_load(has_activity);
                        state.new_research_workspace_id = Some(request.workspace_id.clone());
                        begin_session_stream_after(
                            state,
                            request,
                            recovery.turn_id,
                            recovery.after_event,
                            (recovery.work_turn_number, recovery.work_elapsed_ms),
                        );
                        if stop_requested {
                            state.session_stop_pending = true;
                            state.session_error = "Stop remains pending. Guest termination is unconfirmed; saved work is retained.".into();
                        }
                    } else if let Some(detail) = detail {
                        state.finish_session_load(generation, Ok(detail));
                    }
                }
                Err(error) => state.finish_session_load(generation, Err(error)),
            }
        });
    });
}

fn start_session_archive(state: &mut State) {
    let Some(id) = state.archive_session_id.clone() else {
        return;
    };
    if state.archive_session_busy || state.session_busy {
        return;
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.archive_session_error = "App-server connection is not ready.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.archive_session_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.archive_session_busy = true;
    state.archive_session_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::archive(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.archive_session_id.as_deref() != Some(id.as_str()) {
                return;
            }
            state.archive_session_busy = false;
            match result {
                Ok(()) => {
                    state.session_summaries.retain(|summary| summary.id != id);
                    if state
                        .active_session
                        .as_ref()
                        .and_then(|detail| detail.summary.as_ref())
                        .is_some_and(|summary| summary.id == id)
                    {
                        state.session_generation = state.session_generation.wrapping_add(1);
                        state.active_session = None;
                        state.clear_tool_detail();
                        state.navigate_to(ViewLocation::Home);
                    }
                    state.archive_session_id = None;
                    state.archive_session_error.clear();
                }
                Err(error) => state.archive_session_error = error,
            }
        });
    });
}

fn start_archive_load(state: &mut State) {
    if state.archive_loading {
        return;
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        state.archive_error = "App-server connection is not ready.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.archive_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.archive_generation = state.archive_generation.wrapping_add(1);
    let generation = state.archive_generation;
    state.archive_loading = true;
    state.archive_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize archive connection".to_owned())?;
            runtime.block_on(archive_view::list(&client, addr))
        })();
        handle.update(move |state, _| {
            if state.archive_generation != generation {
                return;
            }
            state.archive_loading = false;
            match result {
                Ok(entries) => {
                    state.archive_entries = entries;
                    state.archive_loaded = true;
                    state.archive_error.clear();
                }
                Err(error) => state.archive_error = error,
            }
        });
    });
}

fn start_archive_restore(state: &mut State, id: String) {
    if state.archive_restore_busy.is_some() {
        return;
    }
    let Some(entry) = state
        .archive_entries
        .iter()
        .find(|entry| entry.id == id && !entry.quick_chat)
    else {
        return;
    };
    let summary = SessionSummary {
        agent_name: String::new(),
        id: entry.id.clone(),
        workspace_id: entry.workspace_id.clone(),
        title: entry.title.clone(),
        last_message_at_ms: entry.last_message_at_ms,
        ..Default::default()
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.archive_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.archive_restore_busy = Some(id.clone());
    state.archive_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize archive connection".to_owned())?;
            runtime.block_on(archive_view::restore_session(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.archive_restore_busy.as_deref() != Some(id.as_str()) {
                return;
            }
            state.archive_restore_busy = None;
            match result {
                Ok(()) => {
                    state.archive_entries.retain(|entry| entry.id != id);
                    if !state.session_summaries.iter().any(|item| item.id == id) {
                        state.session_summaries.push(summary);
                    }
                    state.archive_error.clear();
                }
                Err(error) => state.archive_error = error,
            }
        });
    });
}

fn start_quick_chat_restore(state: &mut State, id: String) {
    if state.archive_restore_busy.is_some()
        || !state
            .archive_entries
            .iter()
            .any(|entry| entry.id == id && entry.quick_chat)
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.archive_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.archive_restore_busy = Some(id.clone());
    state.archive_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize archive connection".to_owned())?;
            runtime.block_on(archive_view::load_quick_chat(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.archive_restore_busy.as_deref() != Some(id.as_str()) {
                return;
            }
            state.archive_restore_busy = None;
            match result {
                Ok(detail) => {
                    state.close_quick_chat();
                    state.quick_chat_id = Some(detail.chat_id);
                    state.quick_chat_title = detail.title;
                    state.quick_chat_workspace_id =
                        (!detail.workspace_id.is_empty()).then_some(detail.workspace_id);
                    state.quick_chat_workspace_initialized = true;
                    state.quick_chat_messages = detail.messages;
                    state.quick_chat_open = true;
                    state.archive_error.clear();
                }
                Err(error) => state.archive_error = error,
            }
        });
    });
}

fn toggle_tool_detail(state: &mut State, id: String) {
    if state.expanded_tool_id.as_deref() == Some(&id) {
        state.clear_tool_detail();
        return;
    }
    state.clear_tool_detail();
    state.expanded_tool_id = Some(id.clone());
    if let Some(detail) = state
        .session_live_events
        .iter()
        .rev()
        .find_map(|event| event.tool_detail.as_ref().filter(|detail| detail.id == id))
    {
        state.tool_detail = Some(detail.clone());
    } else {
        load_tool_detail_page(state, id, 0);
    }
}

fn load_tool_detail_page(state: &mut State, id: String, offset: u64) {
    if state.tool_detail_busy {
        return;
    }
    let Some(session_id) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.id.clone())
    else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.tool_detail_busy = true;
    state.tool_detail_error.clear();
    state.tool_detail_generation = state.tool_detail_generation.wrapping_add(1);
    let generation = state.tool_detail_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::load_tool_page(
                &client,
                addr,
                &session_id,
                &id,
                offset,
            ))
        })();
        handle.update(move |state, _| state.finish_tool_detail(generation, result));
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FoundationSaveTarget {
    Identity,
    Agents,
}

enum WorkspaceSaveResult {
    Foundation(WorkspaceFoundation, FoundationSaveTarget),
    Surfaces(surface_transport::Snapshot),
    Rules(WorkspaceRules),
}

fn foundation_request(
    state: &State,
    target: FoundationSaveTarget,
) -> UpdateWorkspaceFoundationRequest {
    let details = state.workspace_details.as_ref().unwrap();
    let current_name = details
        .summary
        .as_ref()
        .map_or(state.workspace_name_edit.text.as_str(), |summary| {
            summary.name.as_str()
        });
    UpdateWorkspaceFoundationRequest {
        logo_rgba: (target == FoundationSaveTarget::Identity)
            .then(|| state.workspace_logo_edit.clone()),
        expected_revision: state.workspace_foundation_revision,
        name: if target == FoundationSaveTarget::Identity {
            state.workspace_name_edit.text.clone()
        } else {
            current_name.to_owned()
        },
        guidance: if target == FoundationSaveTarget::Agents {
            state.workspace_guidance_edit.text.clone()
        } else {
            details.guidance.clone()
        },
    }
}

fn start_workspace_save(state: &mut State, tab: workspace_view::WorkspaceTab) {
    if state.workspace_save_busy.is_some()
        || state.workspace_details_loading
        || state.workspace_details.is_none()
    {
        return;
    }
    let Some(id) = state.workspace_id else {
        return;
    };
    if matches!(
        tab,
        workspace_view::WorkspaceTab::Campaign | workspace_view::WorkspaceTab::Findings
    ) {
        return;
    }
    let foundation_target = if state.workspace_tab == workspace_view::WorkspaceTab::Rules
        && state.workspace_guidance_view == workspace_view::GuidanceView::Agents
    {
        FoundationSaveTarget::Agents
    } else {
        FoundationSaveTarget::Identity
    };
    if tab == workspace_view::WorkspaceTab::Foundation
        && foundation_target == FoundationSaveTarget::Identity
        && state.workspace_name_edit.text.trim().is_empty()
    {
        state.workspace_save_error = "Workspace name is required.".to_owned();
        return;
    }
    if matches!(
        tab,
        workspace_view::WorkspaceTab::Surfaces | workspace_view::WorkspaceTab::Rules
    ) && state.workspace_rule_edits.is_empty()
        && !state.workspace_surface_edits.iter().any(|surface| {
            surface.definition.as_ref().is_some_and(|definition| {
                definition.scope == beale_contracts::v1::SurfaceScope::InScope as i32
            })
        })
    {
        state.workspace_save_error = "Add a rule that records the authorized scope.".to_owned();
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.workspace_save_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    let foundation = (tab == workspace_view::WorkspaceTab::Foundation)
        .then(|| foundation_request(state, foundation_target));
    if tab == workspace_view::WorkspaceTab::Surfaces && state.workspace_surface_loading {
        state.workspace_save_error = "Wait for the map to finish loading before saving.".into();
        return;
    }
    let surfaces = if tab == workspace_view::WorkspaceTab::Surfaces {
        match surface_transport::changes(
            &state.workspace_details.as_ref().unwrap().surfaces,
            &state.workspace_surface_edits,
            &state.workspace_surface_revisions,
        ) {
            Ok(commands) => Some(commands),
            Err(error) => {
                state.workspace_save_error = error;
                return;
            }
        }
    } else {
        None
    };
    let rules = (tab == workspace_view::WorkspaceTab::Rules).then(|| UpdateWorkspaceRulesRequest {
        expected_revision: state.workspace_rules_revision,
        rules: state.workspace_rule_edits.clone(),
    });
    state.workspace_save_busy = Some(tab);
    state.workspace_save_error.clear();
    state.workspace_save_message.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize workspace connection".to_owned())?;
            runtime.block_on(async {
                if let Some(request) = foundation {
                    workspaces::save_foundation(&client, addr, id, request)
                        .await
                        .map(|saved| WorkspaceSaveResult::Foundation(saved, foundation_target))
                } else if let Some(request) = surfaces {
                    surface_transport::save(&client, addr, id, request)
                        .await
                        .map(WorkspaceSaveResult::Surfaces)
                } else if let Some(request) = rules {
                    workspaces::save_rules(&client, addr, id, request)
                        .await
                        .map(WorkspaceSaveResult::Rules)
                } else {
                    Err("Invalid workspace section".to_owned())
                }
            })
        })();
        handle.update(move |state, _| state.finish_workspace_save(id, tab, result));
    });
}

fn start_workspace_details(state: &mut State, id: uuid::Uuid) {
    state.workspace_details_generation = state.workspace_details_generation.wrapping_add(1);
    let generation = state.workspace_details_generation;
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.workspace_details_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.workspace_details_loading = true;
    state.workspace_details_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize workspace connection".to_owned())?;
            runtime.block_on(workspaces::load_sections(&client, addr, id))
        })();
        handle.update(move |state, _| state.finish_workspace_details(id, generation, result));
    });
}

fn start_workspace_import(state: &mut State) {
    if state.workspace_draft.import_pending_id.is_some()
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        state.workspace_draft.error = Some("Connect to the app-server to import this workspace.");
        return;
    }
    let Some(model) = new_research::default_model(state) else {
        state.workspace_draft.error = Some(if state.model_loading.iter().any(|loading| *loading) {
            "Loading provider models. Try importing again in a moment."
        } else if state.model_errors.iter().any(|error| !error.is_empty()) {
            "Could not load provider models. Check Providers and retry."
        } else {
            "Configure a default large model before importing."
        });
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.workspace_draft.error = Some("Desktop connection is not ready.");
        return;
    };
    let id = uuid::Uuid::new_v4();
    let request = beale_contracts::v1::WorkspaceImportRequest {
        mode: state.workspace_draft.mode as i32,
        provider: model.provider.id() as i32,
        method: model.method as i32,
        model: model.id,
        instructions: if state.workspace_draft.import_source
            == workspace_creation::ImportSource::CustomInstructions
        {
            state
                .workspace_draft
                .import_instructions
                .text
                .trim()
                .to_owned()
        } else {
            String::new()
        },
        research_kit_id: if state.workspace_draft.import_source
            == workspace_creation::ImportSource::ResearchKit
        {
            state.workspace_draft.research_kit.id().to_owned()
        } else {
            String::new()
        },
        source_identifier: if state.workspace_draft.import_source
            == workspace_creation::ImportSource::ResearchKit
        {
            state
                .workspace_draft
                .import_identifier
                .text
                .trim()
                .to_owned()
        } else {
            String::new()
        },
    };
    state.workspace_draft.import_pending_id = Some(id);
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    state.workspace_draft.import_cancel = Some(cancel_tx);
    state.workspace_draft.import_transcript.clear();
    state.workspace_draft.error = None;
    state.workspace_create_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::import_client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize import connection".to_owned())?;
            runtime.block_on(workspaces::import_stream(
                &client,
                addr,
                request,
                cancel_rx,
                |kind, message, reasoning_item| {
                    let handle = handle.clone();
                    handle.update(move |state, _| {
                        if state.workspace_draft.import_pending_id == Some(id) {
                            state.workspace_draft.append_import_event(
                                kind,
                                message,
                                reasoning_item,
                            );
                        }
                    });
                },
            ))
        })();
        handle.update(move |state, tx| state.finish_workspace_import(id, result, tx));
    });
}

fn start_workspace_create(state: &mut State) {
    if state.workspace_create_busy
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    let request = match workspaces::request_from_draft(&state.workspace_draft) {
        Ok(request) => request,
        Err(error) => {
            state.workspace_draft.error = Some(error);
            return;
        }
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.workspace_create_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.workspace_draft.error = None;
    state.workspace_create_error.clear();
    state.workspace_create_busy = true;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize workspace connection".to_owned())?;
            runtime.block_on(workspaces::create(&client, addr, request))
        })();
        handle.update(move |state, _| state.finish_workspace_create(result));
    });
}

fn start_auth_action(state: &mut State, action: Action) {
    if state.auth_busy || !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.auth_busy = true;
    state.auth_message.clear();
    state.auth_message_is_error = false;
    state.sign_in_prompt = None;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            runtime.block_on(provider_auth::perform(addr, action))
        })();
        handle.update(move |state, tx| {
            state.auth_busy = false;
            match result {
                Ok(Some(prompt)) => {
                    if let Some(provider) = prompt.external_provider {
                        match provider_auth::launch_official_sign_in(provider) {
                            Ok(message) => {
                                state.auth_message = message.to_owned();
                                state.auth_message_is_error = false;
                            }
                            Err(error) => {
                                state.auth_message = error;
                                state.auth_message_is_error = true;
                            }
                        }
                    } else if let Err(error) = tx.open_url(&prompt.url) {
                        state.auth_message = format!("Could not open browser: {error}");
                        state.auth_message_is_error = true;
                    } else {
                        state.auth_message = "Finish sign-in in your browser.".to_owned();
                        state.auth_message_is_error = false;
                    }
                    if prompt.external_provider.is_none() {
                        state.sign_in_prompt = Some(prompt);
                    }
                }
                Ok(None) => {
                    state.auth_message = "Credential setting saved on the app-server.".to_owned();
                    state.auth_message_is_error = false;
                }
                Err(error) => {
                    state.auth_message = error;
                    state.auth_message_is_error = true;
                }
            }
        });
    });
}

fn start_model_list(state: &mut State, provider: Provider, method: AuthMethod) {
    let index = catalog_index(provider, method);
    if state.model_loading[index]
        || !state.auth_loaded
        || !active_model_method(&state.auth_status[provider.index()], method)
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    let research_mode = state.model_research_mode();
    let requested_daybreak_mode = (provider == Provider::OpenAi)
        .then_some((research_mode, state.daybreak_modes[research_mode as usize]));
    state.model_loading[index] = true;
    state.model_errors[index].clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = provider_models::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize model connection".to_owned())?;
            runtime.block_on(provider_models::list(
                &client,
                addr,
                provider.id(),
                method,
                research_mode,
            ))
        })();
        handle.update(move |state, _| {
            state.model_loading[index] = false;
            let current_research_mode = state.model_research_mode();
            if requested_daybreak_mode.is_some_and(|(research_mode, mode)| {
                research_mode != current_research_mode
                    || mode != state.daybreak_modes[research_mode as usize]
            }) {
                state.model_catalogs[index] = None;
                start_model_list(state, provider, method);
                return;
            }
            if !state.auth_loaded
                || !active_model_method(&state.auth_status[provider.index()], method)
            {
                return;
            }
            match result {
                Ok(catalog) => {
                    state.model_catalogs[index] = Some(catalog);
                    state.model_catalog_research_modes[index] = Some(research_mode);
                }
                Err(error) => state.model_errors[index] = error,
            }
        });
    });
}

fn refresh_openai_model_catalogs(state: &mut State) {
    for method in [AuthMethod::Subscription, AuthMethod::ApiKey] {
        let index = catalog_index(Provider::OpenAi, method);
        state.model_catalogs[index] = None;
        state.model_catalog_research_modes[index] = None;
        let status = &state.auth_status[Provider::OpenAi.index()];
        if active_model_method(status, method) {
            start_model_list(state, Provider::OpenAi, method);
        }
    }
}

fn start_lead_save(state: &mut State, provider: Provider) {
    let configured = &state.auth_status[provider.index()];
    if state.lead_busy || !state.auth_loaded || (!configured.subscription && !configured.api_key) {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.lead_busy = true;
    state.lead_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            runtime.block_on(provider_auth::set_lead(&client, addr, provider.id(), ""))
        })();
        handle.update(move |state, _| {
            state.lead_busy = false;
            match result {
                Ok(()) => {
                    state.lead_provider = Some(provider);
                }
                Err(error) => state.lead_error = error,
            }
        });
    });
}

fn start_custom_lead_save(state: &mut State, id: String) {
    if state.lead_busy
        || !state.auth_loaded
        || !state
            .custom_providers
            .iter()
            .any(|provider| provider.id == id)
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.lead_busy = true;
    state.lead_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            runtime.block_on(provider_auth::set_lead(
                &client,
                addr,
                ProviderId::Custom,
                &id,
            ))
        })();
        handle.update(move |state, _| {
            state.lead_busy = false;
            match result {
                Ok(()) => {
                    state.lead_provider = Some(Provider::Custom);
                    state.lead_custom_provider_id = id;
                }
                Err(error) => state.lead_error = error,
            }
        });
    });
}

fn start_source_save(state: &mut State, provider: Provider, method: AuthMethod) {
    let index = provider.index();
    let auth = &state.auth_status[index];
    if state.source_saving[index]
        || !state.auth_loaded
        || !auth.subscription
        || !auth.api_key
        || !matches!(method, AuthMethod::Subscription | AuthMethod::ApiKey)
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.selection_menu = None;
    state.source_saving[index] = true;
    state.source_errors[index].clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            runtime.block_on(provider_auth::set_source_priority(
                &client,
                addr,
                provider.id(),
                method,
            ))
        })();
        handle.update(move |state, _| {
            state.source_saving[index] = false;
            match result {
                Ok(()) => {
                    state.auth_status[index].source_priority = method;
                    if state.model_catalogs[catalog_index(provider, method)].is_none() {
                        start_model_list(state, provider, method);
                    }
                }
                Err(error) => state.source_errors[index] = error,
            }
        });
    });
}

fn start_daybreak_save(state: &mut State, mode: DaybreakMode) {
    let research_mode = state.daybreak_research_mode;
    if state.daybreak_saving
        || !state.auth_loaded
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
        || !matches!(
            mode,
            DaybreakMode::None | DaybreakMode::Blue | DaybreakMode::Red
        )
        || state.daybreak_modes[research_mode as usize] == mode
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.daybreak_saving = true;
    state.daybreak_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = connection::http_client()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize app-server connection".to_owned())?;
            runtime.block_on(provider_auth::set_daybreak_mode(
                &client,
                addr,
                mode,
                research_mode,
            ))
        })();
        handle.update(move |state, _| {
            state.daybreak_saving = false;
            match result {
                Ok(()) => {
                    state.daybreak_modes[research_mode as usize] = mode;
                    if research_mode == beale_contracts::workspace_mode::WorkspaceMode::Security {
                        state.daybreak_mode = mode;
                    }
                    for method in [AuthMethod::Subscription, AuthMethod::ApiKey] {
                        let index = catalog_index(Provider::OpenAi, method);
                        state.model_catalogs[index] = None;
                        if active_model_method(&state.auth_status[Provider::OpenAi.index()], method)
                        {
                            start_model_list(state, Provider::OpenAi, method);
                        }
                    }
                }
                Err(error) => state.daybreak_error = error,
            }
        });
    });
}

fn start_model_save(
    state: &mut State,
    provider: Provider,
    method: AuthMethod,
    role: ModelRole,
    id: String,
) {
    let index = catalog_index(provider, method);
    if state.model_saving {
        return;
    }
    let Some(catalog) = &state.model_catalogs[index] else {
        return;
    };
    if !catalog.models.iter().any(|model| model.id == id) {
        return;
    }
    let (lead, small) = match role {
        ModelRole::Lead => (id, catalog.small.clone()),
        ModelRole::Small => (catalog.lead.clone(), id),
    };
    let research_mode = state.model_catalog_research_modes[index].unwrap_or_default();
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.selection_menu = None;
    state.model_saving = true;
    state.model_errors[index].clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = provider_models::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize model connection".to_owned())?;
            runtime.block_on(provider_models::save(
                &client,
                addr,
                provider.id(),
                method,
                lead.clone(),
                small.clone(),
                research_mode,
            ))
        })();
        handle.update(move |state, _| {
            state.model_saving = false;
            match result {
                Ok(()) => {
                    if let Some(catalog) = &mut state.model_catalogs[index] {
                        catalog.lead = lead;
                        catalog.small = small;
                    }
                }
                Err(error) => state.model_errors[index] = error,
            }
        });
    });
}

fn selection_menu_items(state: &State, menu: SelectionMenu) -> Vec<in_place_menu::MenuItem> {
    match menu {
        SelectionMenu::WorkspaceMode => beale_contracts::workspace_mode::WorkspaceMode::ALL
            .into_iter()
            .filter(|mode| {
                state.workspace_draft.import_source != workspace_creation::ImportSource::ResearchKit
                    || *mode == beale_contracts::workspace_mode::WorkspaceMode::Security
            })
            .map(|mode| in_place_menu::MenuItem {
                value: (mode as i32).to_string(),
                label: mode.label().to_owned(),
                detail: None,
                selected: state.workspace_draft.mode == mode,
            })
            .collect(),
        SelectionMenu::ResearchCompute(purpose) => new_research::compute_menu_items(state, purpose),
        SelectionMenu::ResearchPhase => vec![in_place_menu::MenuItem {
            value: "find_audit_targets".into(),
            label: "Find Audit Targets".into(),
            detail: None,
            selected: true,
        }],
        SelectionMenu::ResearchSwarm => new_research::swarm_menu_items(state),
        SelectionMenu::ClusterMembers(field) => {
            hive_inventory_view::cluster_member_items(state, field)
        }
        SelectionMenu::Container(field) => hive_inventory_view::container_menu_items(state, field),
        SelectionMenu::AutomationList => automations_view::AutomationList::ALL
            .into_iter()
            .map(|list| in_place_menu::MenuItem {
                value: list.key().to_owned(),
                label: list.label().to_owned(),
                detail: None,
                selected: state.automations.list == list,
            })
            .collect(),
        SelectionMenu::FleetAdd => [
            ("manual", "Manually Add", "Enter a Tailscale HTTPS URL"),
            (
                "tailscale",
                "Tailscale Import",
                "Choose a device on this tailnet",
            ),
        ]
        .into_iter()
        .map(|(value, label, detail)| in_place_menu::MenuItem {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: Some(detail.to_owned()),
            selected: false,
        })
        .collect(),
        SelectionMenu::ResearchKit => workspace_creation::ResearchKit::ALL
            .into_iter()
            .filter(|kit| kit.enabled(state))
            .map(|kit| in_place_menu::MenuItem {
                value: kit.id().to_owned(),
                label: kit.name().to_owned(),
                detail: None,
                selected: state.workspace_draft.research_kit == kit,
            })
            .collect(),
        SelectionMenu::SurfaceFilter => workspace_view::surface_filter_items(state),
        SelectionMenu::FindingsFilter => findings_view::filter_items(state),
        SelectionMenu::ResearchWorkspace | SelectionMenu::ResearchWorkspaceHeading => {
            let selected_id = state
                .selected_research_workspace()
                .map(|item| item.id.as_str());
            state
                .workspaces
                .iter()
                .map(|workspace| in_place_menu::MenuItem {
                    value: workspace.id.clone(),
                    label: workspace.name.clone(),
                    detail: None,
                    selected: selected_id == Some(workspace.id.as_str()),
                })
                .collect()
        }
        SelectionMenu::QuickChatWorkspace => std::iter::once(in_place_menu::MenuItem {
            value: String::new(),
            label: "No Workspace".to_owned(),
            detail: None,
            selected: state.quick_chat_workspace_id.is_none(),
        })
        .chain(
            state
                .workspaces
                .iter()
                .map(|workspace| in_place_menu::MenuItem {
                    value: workspace.id.clone(),
                    label: workspace.name.clone(),
                    detail: None,
                    selected: state.quick_chat_workspace_id.as_deref()
                        == Some(workspace.id.as_str()),
                }),
        )
        .collect(),
        SelectionMenu::SurfaceKind => workspace_creation::SurfaceKind::ALL
            .into_iter()
            .map(|kind| in_place_menu::MenuItem {
                value: kind.key().to_owned(),
                label: kind.label().to_owned(),
                detail: None,
                selected: state.workspace_draft.surface_kind == kind,
            })
            .collect(),
        SelectionMenu::WorkspaceSurfaceKind => workspace_creation::SurfaceKind::ALL
            .into_iter()
            .map(|kind| in_place_menu::MenuItem {
                value: kind.key().to_owned(),
                label: kind.label().to_owned(),
                detail: None,
                selected: state.workspace_surface_kind == kind,
            })
            .collect(),
        SelectionMenu::ColorTheme => AppearanceTheme::ALL
            .into_iter()
            .map(|theme| in_place_menu::MenuItem {
                value: theme.name().to_ascii_lowercase(),
                label: theme.name().to_owned(),
                detail: None,
                selected: state.appearance.theme == theme,
            })
            .collect(),
        SelectionMenu::InterfaceFont => InterfaceFont::ALL
            .into_iter()
            .map(|font| in_place_menu::MenuItem {
                value: font.name().to_ascii_lowercase(),
                label: font.name().to_owned(),
                detail: None,
                selected: state.appearance.interface_font == font,
            })
            .collect(),
        SelectionMenu::TextSize => TextSize::ALL
            .into_iter()
            .map(|size| in_place_menu::MenuItem {
                value: size.key().to_owned(),
                label: size.name().to_owned(),
                detail: None,
                selected: state.appearance.text_size == size,
            })
            .collect(),
        SelectionMenu::PluginWorkspaces { .. } | SelectionMenu::FeatureWorkspaces { .. } => {
            extensions_view::workspace_scope_items(state, menu)
        }
        SelectionMenu::ClusterWorkspaces { id } => {
            hive_inventory_view::cluster_workspace_items(state, id)
        }
        SelectionMenu::SourcePriority { provider } => {
            let status = &state.auth_status[provider.index()];
            if state.selected != provider || !status.subscription || !status.api_key {
                return Vec::new();
            }
            [
                (AuthMethod::Subscription, "subscription", "Subscription"),
                (AuthMethod::ApiKey, "api-key", "API Key"),
            ]
            .into_iter()
            .map(|(method, value, label)| in_place_menu::MenuItem {
                value: value.to_owned(),
                label: label.to_owned(),
                detail: None,
                selected: status.source_priority == method,
            })
            .collect()
        }
        SelectionMenu::Model {
            provider,
            method,
            role,
        } => {
            if state.selected != provider
                || effective_model_method(&state.auth_status[provider.index()]) != method
            {
                return Vec::new();
            }
            state.model_catalogs[catalog_index(provider, method)]
                .as_ref()
                .map(|catalog| {
                    let selected = match role {
                        ModelRole::Lead => &catalog.lead,
                        ModelRole::Small => &catalog.small,
                    };
                    catalog
                        .models
                        .iter()
                        .map(|model| in_place_menu::MenuItem {
                            value: model.id.clone(),
                            label: model.name.clone(),
                            detail: Some(model.id.clone()),
                            selected: model.id == *selected,
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
    }
}

fn selection_menu_anchor(menu: SelectionMenu) -> String {
    match menu {
        SelectionMenu::ResearchCompute(purpose) => purpose.key(),
        SelectionMenu::ResearchSwarm => "new-research-swarm-control",
        SelectionMenu::ResearchPhase => "new-research-phase-control",
        SelectionMenu::PluginWorkspaces { index } => return format!("plugin-scope-{index}"),
        SelectionMenu::FeatureWorkspaces { index } => return format!("feature-scope-{index}"),
        SelectionMenu::ClusterWorkspaces { id } => {
            return hive_inventory_view::cluster_scope_key(id);
        }
        SelectionMenu::AutomationList => "automations-list-control",
        SelectionMenu::FleetAdd => "fleet-add-server",
        SelectionMenu::ClusterMembers(field) => field.key(),
        SelectionMenu::Container(field) => field.key(),
        SelectionMenu::ResearchKit => "workspace-research-kit-control",
        SelectionMenu::WorkspaceMode => "workspace-mode-control",
        SelectionMenu::SurfaceFilter => "workspace-surface-filter-control",
        SelectionMenu::FindingsFilter => "workspace-findings-filter-control",
        SelectionMenu::ResearchWorkspace => "new-research-heading-workspace-control",
        SelectionMenu::ResearchWorkspaceHeading => "new-research-heading-workspace-control",
        SelectionMenu::QuickChatWorkspace => "quick-chat-workspace-control",
        SelectionMenu::SurfaceKind => "workspace-surface-kind-control",
        SelectionMenu::WorkspaceSurfaceKind => "saved-workspace-surface-kind-control",
        SelectionMenu::ColorTheme => "color-theme-control",
        SelectionMenu::InterfaceFont => "appearance-font-control",
        SelectionMenu::TextSize => "appearance-size-control",
        SelectionMenu::SourcePriority { .. } => "source-priority-control",
        SelectionMenu::Model {
            role: ModelRole::Lead,
            ..
        } => "choose-lead-model",
        SelectionMenu::Model {
            role: ModelRole::Small,
            ..
        } => "choose-small-model",
    }
    .to_owned()
}

fn toggle_selection_menu(state: &mut State, menu: SelectionMenu) {
    if matches!(menu, SelectionMenu::Model { .. }) && state.model_saving {
        return;
    }
    if let SelectionMenu::SourcePriority { provider } = menu
        && state.source_saving[provider.index()]
    {
        return;
    }
    if state.selection_menu == Some(menu) {
        state.selection_menu = None;
        return;
    }
    let items = selection_menu_items(state, menu);
    if items.is_empty() {
        return;
    }
    state.menu_cursor = items.iter().position(|item| item.selected).unwrap_or(0);
    state.menu_reveal_pending = true;
    state.selection_menu = Some(menu);
    if matches!(
        menu,
        SelectionMenu::ResearchWorkspace
            | SelectionMenu::ResearchWorkspaceHeading
            | SelectionMenu::ResearchPhase
            | SelectionMenu::ResearchSwarm
            | SelectionMenu::ResearchCompute(_)
            | SelectionMenu::QuickChatWorkspace
            | SelectionMenu::AutomationList
    ) {
        state.composer_menu_open = false;
    }
    state.color_picker = None;
}

fn choose_selection_menu_item(state: &mut State, menu: SelectionMenu, value: String, tx: &mut Tx) {
    if state.selection_menu != Some(menu) {
        return;
    }
    if !selection_menu_items(state, menu)
        .iter()
        .any(|item| item.value == value)
    {
        return;
    }
    if !matches!(
        menu,
        SelectionMenu::PluginWorkspaces { .. }
            | SelectionMenu::FeatureWorkspaces { .. }
            | SelectionMenu::ClusterWorkspaces { .. }
            | SelectionMenu::ClusterMembers(_)
            | SelectionMenu::Container(hive_inventory_view::ContainerField::Host)
            | SelectionMenu::FindingsFilter
    ) && !(menu == SelectionMenu::SurfaceFilter && value == "show_out_of_scope")
    {
        state.selection_menu = None;
    }
    match menu {
        SelectionMenu::AutomationList => {
            if let Some(list) = automations_view::AutomationList::ALL
                .into_iter()
                .find(|list| list.key() == value)
            {
                state.automations.list = list;
            }
        }
        SelectionMenu::FleetAdd => match value.as_str() {
            "manual" => fleet_view::start_manual_add(state),
            "tailscale" => fleet_view::start_import(state),
            _ => {}
        },
        SelectionMenu::ClusterMembers(_) => {
            hive_inventory_view::toggle_cluster_member(state, &value)
        }
        SelectionMenu::Container(field) => {
            hive_inventory_view::select_container_field(state, field, value)
        }
        SelectionMenu::WorkspaceMode => {
            if !state.workspace_create_busy
                && let Ok(value) = value.parse::<i32>()
                && let Ok(mode) = beale_contracts::workspace_mode::WorkspaceMode::try_from(value)
            {
                state.workspace_draft.select_mode(mode);
                if state.primary_view == PrimaryView::WorkspaceCreation {
                    state.reconcile_model_catalog_scope();
                }
            }
        }
        SelectionMenu::ResearchKit => {
            if let Some(kit) = workspace_creation::ResearchKit::ALL
                .into_iter()
                .find(|kit| kit.id() == value && kit.enabled(state))
            {
                state.workspace_draft.select_research_kit(kit);
            }
        }
        SelectionMenu::SurfaceFilter => workspace_view::select_surface_filter(state, &value),
        SelectionMenu::FindingsFilter => findings_view::select_filter(state, &value),
        SelectionMenu::ResearchWorkspace | SelectionMenu::ResearchWorkspaceHeading => {
            state.new_research_workspace_id = Some(value);
            refresh_openai_model_catalogs(state);
            new_research::reconcile_compute_selections(state);
        }
        SelectionMenu::ResearchCompute(purpose) => {
            new_research::select_compute_cluster(state, purpose, &value);
        }
        SelectionMenu::ResearchPhase => {}
        SelectionMenu::ResearchSwarm => {
            new_research::select_swarm_configuration(state, &value);
        }
        SelectionMenu::QuickChatWorkspace => {
            state.quick_chat_workspace_id = if value.is_empty() { None } else { Some(value) };
        }
        SelectionMenu::SurfaceKind => {
            if let Some(kind) = workspace_creation::SurfaceKind::ALL
                .into_iter()
                .find(|kind| kind.key() == value)
            {
                state.workspace_draft.surface_kind = kind;
            }
        }
        SelectionMenu::WorkspaceSurfaceKind => {
            if let Some(kind) = workspace_creation::SurfaceKind::ALL
                .into_iter()
                .find(|kind| kind.key() == value)
            {
                state.workspace_surface_kind = kind;
            }
        }
        SelectionMenu::ColorTheme => {
            if let Some(theme) = AppearanceTheme::ALL
                .into_iter()
                .find(|theme| theme.name().eq_ignore_ascii_case(&value))
            {
                state.appearance.theme = theme;
                state.sync_color_edits();
                state.save_appearance();
                #[cfg(target_os = "windows")]
                with_windows_window(|hwnd| {
                    windows_frame::set_border_color(hwnd, &state.appearance);
                });
            }
        }
        SelectionMenu::InterfaceFont => {
            if let Some(font) = InterfaceFont::ALL
                .into_iter()
                .find(|font| font.name().eq_ignore_ascii_case(&value))
            {
                state.appearance.interface_font = font;
                state.save_appearance();
                let (sans, mono) = desktop_fonts::families(font);
                tx.set_font_families(sans, mono);
            }
        }
        SelectionMenu::TextSize => {
            if let Some(size) = TextSize::ALL.into_iter().find(|size| size.key() == value) {
                state.appearance.text_size = size;
                state.save_appearance();
            }
        }
        SelectionMenu::PluginWorkspaces { .. } | SelectionMenu::FeatureWorkspaces { .. } => {
            if let Some((all, ids)) = extensions_view::next_workspace_scope(state, menu, &value) {
                extensions_view::start_workspace_scope_save(state, menu, all, ids);
            }
        }
        SelectionMenu::ClusterWorkspaces { id } => {
            hive_inventory_view::select_cluster_workspace_scope(state, id, &value);
        }
        SelectionMenu::SourcePriority { provider } => {
            let method = if value == "api-key" {
                AuthMethod::ApiKey
            } else {
                AuthMethod::Subscription
            };
            start_source_save(state, provider, method);
        }
        SelectionMenu::Model {
            provider,
            method,
            role,
        } => start_model_save(state, provider, method, role, value),
    }
}

fn selection_menu_key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if state.header_quick_access_open && matches!(event.key, Key::Escape) {
        research_header::close_quick_access(state);
        return true;
    }
    if state.composer_menu_open {
        if new_research::show_composer_model_selector(state) {
            return new_research::menu_key(state, event, tx);
        }
        state.composer_menu_open = false;
    }
    if state.color_picker.is_some() && matches!(event.key, Key::Escape) {
        state.color_picker = None;
        return true;
    }
    let Some(menu) = state.selection_menu else {
        if state.sidenav_flyout.is_some() && matches!(event.key, Key::Escape) {
            state.close_sidenav_flyout();
            return true;
        }
        return false;
    };
    if menu == SelectionMenu::SurfaceFilter
        && state.workspace_surface_query.focused
        && !matches!(event.key, Key::Escape)
    {
        return false;
    }
    let items = selection_menu_items(state, menu);
    if items.is_empty() {
        state.selection_menu = None;
        return false;
    }
    let last = items.len() - 1;
    match &event.key {
        Key::Escape => {
            state.selection_menu = None;
            true
        }
        Key::Down | Key::Up | Key::Home | Key::End => {
            state.menu_cursor = match &event.key {
                Key::Down => (state.menu_cursor + 1).min(last),
                Key::Up => state.menu_cursor.saturating_sub(1),
                Key::Home => 0,
                Key::End => last,
                _ => state.menu_cursor.min(last),
            };
            if !(menu == SelectionMenu::SurfaceFilter && state.menu_cursor == 4) {
                tx.scroll_into_view_in(
                    "selection-menu-scroll",
                    format!("selection-menu-item-{}", state.menu_cursor),
                );
            }
            true
        }
        Key::Enter => {
            let index = state.menu_cursor.min(last);
            choose_selection_menu_item(state, menu, items[index].value.clone(), tx);
            true
        }
        _ => false,
    }
}

#[cfg(target_os = "windows")]
static MAIN_WINDOW: std::sync::OnceLock<std::sync::Mutex<Option<rune::WindowHandle>>> =
    std::sync::OnceLock::new();

#[cfg(target_os = "windows")]
fn with_windows_window(action: impl FnOnce(windows_sys::Win32::Foundation::HWND)) {
    use raw_window_handle::RawWindowHandle;
    let Some(window) = MAIN_WINDOW.get().and_then(|slot| slot.lock().ok()?.clone()) else {
        return;
    };
    let _ = window.with_raw_handle(|handle| {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            action(win32.hwnd.get() as _);
        }
    });
}

fn minimize_window(tx: &mut Tx) {
    #[cfg(target_os = "windows")]
    {
        let _ = tx;
        with_windows_window(|hwnd| {
            // SAFETY: Rune invokes the button handler on the window's UI thread, and
            // with_raw_handle keeps the native window alive for this callback.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                    hwnd,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
                );
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    tx.minimize();
}

#[cfg(target_os = "windows")]
fn toggle_maximize_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsZoomed, SW_MAXIMIZE, SW_RESTORE, ShowWindow,
    };
    with_windows_window(|hwnd| {
        // SAFETY: Rune invokes the button handler on the window's UI thread, and
        // with_raw_handle keeps the native window alive for this callback.
        unsafe {
            ShowWindow(
                hwnd,
                if IsZoomed(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            );
        }
    });
}

fn header_icon_button(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    theme: ThemeStyle<'_>,
    icon_y_offset: f32,
) -> El {
    let color = |value| theme.color(value);
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(34.0, 34.0)
        .center()
        .radius(11.0)
        .continuous_corners()
        .hover(color("#303030"))
        .child(
            icon(glyph, 16.0)
                .key("header-sidebar-toggle-icon")
                .color(color(NAVIGATION_ICON_COLOR))
                .offset(0.0, icon_y_offset),
        )
}

#[derive(Clone, Copy)]
enum HistoryDirection {
    Back,
    Forward,
}

fn history_button(direction: HistoryDirection, enabled: bool, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let (key, label, glyph) = match direction {
        HistoryDirection::Back => ("header-back", "Back", &ARROW_LEFT),
        HistoryDirection::Forward => ("header-forward", "Forward", &ARROW_RIGHT),
    };
    let button = el()
        .key(key)
        .role("button")
        .label(if enabled {
            label.to_owned()
        } else {
            format!("{label} unavailable")
        })
        .help(label)
        .size(30.0, 34.0)
        .center()
        .radius(11.0)
        .continuous_corners()
        .child(
            icon(glyph, 16.0).color(color(NAVIGATION_ICON_COLOR).alpha(if enabled {
                1.0
            } else {
                0.5
            })),
        );
    if enabled {
        button
            .hover(color("#303030"))
            .on_press(move |state: &mut State| match direction {
                HistoryDirection::Back => state.go_back(),
                HistoryDirection::Forward => state.go_forward(),
            })
    } else {
        button
    }
}

fn window_control(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    let button = el()
        .key(key)
        .role("button")
        .label(label)
        .size(44.0, 38.0)
        .center()
        .hover(if key == "header-close" {
            color("#a83232")
        } else {
            color("#303030")
        })
        .child(
            icon(glyph, if key == "header-maximize" { 14.0 } else { 16.0 }).color(color("#c8c8c8")),
        );
    match key {
        "header-minimize" => button.on_press(|_: &mut State, tx: &mut Tx| minimize_window(tx)),
        "header-maximize" => button.on_press(|_: &mut State| {
            #[cfg(target_os = "windows")]
            toggle_maximize_window();
        }),
        _ => button.on_press(|_: &mut State, tx: &mut Tx| tx.close_window()),
    }
}

fn in_session(state: &State) -> bool {
    state.primary_view == PrimaryView::NewResearch
        && (state.active_session.is_some() || state.session_pending_prompt.is_some())
}

fn session_sidenav_slot(state: &State, theme: ThemeStyle<'_>) -> El {
    col()
        .key("session-sidenav-slot")
        .w(session_sidenav::WIDTH + session_sidenav::INSET)
        .h_full()
        .pt(session_sidenav::INSET)
        .pr(session_sidenav::INSET)
        .fill(theme.content_surface_background())
        .transition(
            Transition::offset(session_sidenav::WIDTH + session_sidenav::INSET, 0.0)
                .combined(Transition::opacity()),
        )
        .child(if state.active_session.is_some() {
            session_sidenav::stack(state, theme)
        } else {
            el()
        })
}

fn session_sidenav_toggle(open: bool, theme: ThemeStyle<'_>) -> El {
    let label = if open {
        "Close Session Sidebar"
    } else {
        "Open Session Sidebar"
    };
    el().key("header-session-sidenav-toggle")
        .role("button")
        .label(label)
        .help(label)
        .size(44.0, 38.0)
        .center()
        .hover(theme.color("#303030"))
        .child(icon(&SESSION_PANEL, 17.0).color(theme.color("#c8c8c8")))
        .on_press(|state: &mut State| {
            state.session_sidenav_visible = state.canvas_open || !state.session_sidenav_visible;
            if state.session_sidenav_visible {
                state.canvas_open = false;
                session_sidenav::start_activity_load(state);
            } else {
                state.session_usage_menu = None;
                state.session_usage_row_hovered = None;
                state.session_usage_popup_hovered = false;
            }
        })
}

fn navigation_shell_width(state: &State) -> f32 {
    NAVIGATION_RAIL_WIDTH
        + if state.sidenav_visible {
            state.sidenav_width
        } else {
            0.0
        }
}

fn navigation_content_offset(state: &State) -> f32 {
    NAVIGATION_SHELL_INSET + navigation_shell_width(state)
}

fn navigation_header_prefix_width(state: &State, macos_controls_visible: bool) -> f32 {
    if macos_controls_visible {
        if state.sidenav_visible {
            NAVIGATION_SHELL_INSET + NAVIGATION_RAIL_WIDTH + state.sidenav_width
        } else {
            MACOS_COLLAPSED_HEADER_WIDTH
        }
    } else {
        navigation_content_offset(state)
    }
}

fn canvas_width(window_width: f32, navigation_width: f32) -> f32 {
    (window_width * 0.5)
        .min((window_width - navigation_width - CANVAS_MIN_CONTENT_WIDTH - 12.0).max(160.0))
}

fn header(state: &State, prefix_width: f32, window_width: f32, macos_controls_visible: bool) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let show_sidenav_header = state.sidenav_visible;
    let mut left = row()
        .key("header-leading")
        .w_full()
        .h_full()
        .center_y()
        .gap(2.0)
        .pt(if macos_controls_visible { 6.0 } else { 8.0 })
        .pl(if macos_controls_visible {
            MACOS_SIDENAV_TOGGLE_LEFT
        } else if state.sidenav_visible {
            8.0 + NAVIGATION_SHELL_INSET
        } else {
            NAVIGATION_SHELL_INSET
        })
        .pr(if show_sidenav_header { 8.0 } else { 0.0 });
    if !show_sidenav_header && !macos_controls_visible {
        left = left.justify_center();
    }
    let toggle = header_icon_button(
        "header-sidebar-toggle",
        if state.sidenav_visible {
            "Hide Sidebar"
        } else {
            "Show Sidebar"
        },
        &SIDEBAR,
        theme,
        if macos_controls_visible { 0.0 } else { -1.0 },
    )
    .on_press(|s: &mut State| {
        s.close_sidenav_flyout();
        s.rail_tooltip = None;
        s.sidenav_visible = !s.sidenav_visible;
        s.sidenav_auto_collapsed = false;
    });
    let toggle = if macos_controls_visible {
        toggle.size(MACOS_SIDENAV_TOGGLE_SIZE, MACOS_SIDENAV_TOGGLE_SIZE)
    } else {
        toggle
    };
    left = left.child(toggle);
    if show_sidenav_header {
        let sidenav_title = match state.primary_view {
            PrimaryView::Settings => "Settings",
            PrimaryView::Extensions => "Settings",
            PrimaryView::Fleet => "Hive",
            PrimaryView::Automations => "Automations",
            PrimaryView::Tracking => "Tracking",
            _ => "Beale",
        };
        left = left.child(el().w(if macos_controls_visible { 8.0 } else { 16.0 }));
        left = left.child(
            text(sidenav_title)
                .key("header-sidenav-title")
                .min_w(0.0)
                .shrink()
                .fade_truncate()
                .font(ui_font(16.0, 600.0))
                .color(color("#aaaaaa"))
                .offset(0.0, -1.0),
        );
        left = left.child(el().grow(1.0));
        left = left
            .child(history_button(
                HistoryDirection::Back,
                !state.view_history.back.is_empty(),
                theme,
            ))
            .child(history_button(
                HistoryDirection::Forward,
                !state.view_history.forward.is_empty(),
                theme,
            ));
    }
    let mut title = row()
        .key("header-view-tab")
        .role("tab")
        .w(research_header::HEADER_TAB_WIDTH)
        .min_w(0.0)
        .max_w(research_header::HEADER_TAB_WIDTH)
        .shrink()
        .h(34.0)
        .px(14.0)
        .center_y()
        .gap(10.0)
        .radius(11.0)
        .continuous_corners()
        .fill(color("#303030"))
        .border(1.0, color("#3a3a3a"))
        .opacity(if state.window_focused {
            1.0
        } else {
            UNFOCUSED_HEADER_OPACITY
        })
        .opacity_motion(rune::Spring::NONE)
        .window_drag();
    if state.primary_view == PrimaryView::Settings {
        title = title
            .child(icon(state.settings_section.icon(), 16.0).color(color("#c8c8c8")))
            .child(
                text("Settings")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text(state.settings_section.label())
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    } else if state.primary_view == PrimaryView::Extensions {
        title = title
            .child(
                icon(state.extensions_section.glyph(), 16.0)
                    .key(format!(
                        "header-extension-icon-{}",
                        state.extensions_section.glyph().name
                    ))
                    .color(color("#c8c8c8")),
            )
            .child(
                text("Settings")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text(state.extensions_section.label())
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    } else if state.primary_view == PrimaryView::Fleet {
        title = title
            .child(icon(&HIVE, 16.0).color(color("#c8c8c8")))
            .child(
                text("Hive")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text(state.fleet_section.label())
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    } else if state.primary_view == PrimaryView::Automations {
        title = title
            .child(icon(&AUTOMATIONS, 16.0).color(color("#c8c8c8")))
            .child(
                text("Automations")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            );
    } else if state.primary_view == PrimaryView::Tracking {
        title = title
            .shrink()
            .min_w(0.0)
            .child(icon(&TRACKING, 16.0).color(color("#c8c8c8")))
            .child(
                text("Tracking")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text("Token Tracking")
                    .min_w(0.0)
                    .shrink()
                    .fade_truncate()
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    } else if state.primary_view == PrimaryView::WorkspaceCreation {
        title = title
            .child(icon(&NEW_RESEARCH, 16.0).color(color("#c8c8c8")))
            .child(
                text("New Workspace")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text(state.workspace_draft.tab.label())
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    } else if state.primary_view == PrimaryView::NewResearch {
        title = title
            .child(icon(&NEW_RESEARCH, 16.0).color(color("#c8c8c8")))
            .child(
                text("New Research")
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            );
    } else if state.primary_view == PrimaryView::Workspace {
        let name = state
            .workspace_id
            .and_then(|id| {
                state
                    .workspaces
                    .iter()
                    .find(|item| item.id == id.to_string())
            })
            .map_or("Workspace", |item| item.name.as_str());
        title = title
            .child(workspace_logo::mark(
                state.workspace_id.and_then(|id| {
                    state
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.id == id.to_string())
                }),
                16.0,
                color("#c8c8c8"),
            ))
            .child(
                text(name)
                    .min_w(0.0)
                    .fade_truncate()
                    .font(ui_font(13.0, 500.0))
                    .color(color("#e2e2e2")),
            )
            .child(
                text(state.workspace_tab.label())
                    .font(ui_font(13.0, 400.0))
                    .color(color("#aaaaaa")),
            );
    }
    let mut title_area = row()
        .key("header-title")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .pl(HEADER_TITLE_INSET)
        .center_y()
        .gap(0.0)
        .window_drag();
    let mut show_quick_access_divider = false;
    if let Some((tabs, show_divider)) = research_header::tabs(state, theme, window_width) {
        title_area = title_area.child(
            tabs.opacity(if state.window_focused {
                1.0
            } else {
                UNFOCUSED_HEADER_OPACITY
            })
            .opacity_motion(rune::Spring::NONE),
        );
        show_quick_access_divider = show_divider;
    } else if state.primary_view != PrimaryView::Home {
        title_area = title_area.child(title);
    }
    title_area = title_area.child(research_header::quick_access_control(
        state,
        theme,
        show_quick_access_divider,
    ));
    let mut bar = row()
        .key("custom-header")
        .role("banner")
        .w_full()
        .h(NAVIGATION_HEADER_HEIGHT)
        .center_y()
        .window_drag()
        .child(el().w(prefix_width).h_full().child(left))
        .child(title_area);
    if in_session(state) {
        bar = bar.child(
            session_sidenav_toggle(state.session_sidenav_visible && !state.canvas_open, theme)
                .opacity(if state.window_focused {
                    1.0
                } else {
                    UNFOCUSED_HEADER_OPACITY
                })
                .opacity_motion(rune::Spring::NONE),
        );
    }
    if cfg!(target_os = "windows") {
        bar = bar.child(
            row()
                .key("header-window-controls")
                .h_full()
                .center_y()
                .opacity(if state.window_focused {
                    1.0
                } else {
                    UNFOCUSED_HEADER_OPACITY
                })
                .opacity_motion(rune::Spring::NONE)
                .child(window_control(
                    "header-minimize",
                    "Minimize",
                    &MINIMIZE,
                    theme,
                ))
                .child(window_control(
                    "header-maximize",
                    "Maximize",
                    &MAXIMIZE,
                    theme,
                ))
                .child(window_control("header-close", "Close", &CLOSE, theme)),
        );
    }
    bar
}

#[cfg(test)]
#[test]
fn macos_header_toggle_follows_traffic_lights_and_collapses_with_sidenav() {
    use rune::{Env, Runtime};

    for view in [
        PrimaryView::Home,
        PrimaryView::Settings,
        PrimaryView::Fleet,
        PrimaryView::Automations,
        PrimaryView::Tracking,
    ] {
        let mut state = visual_preview::fixture("home");
        state.primary_view = view;
        state.sidenav_visible = true;
        let mut runtime = Runtime::new(
            state,
            |state, _| {
                col().size(1040.0, 720.0).child(header(
                    state,
                    navigation_header_prefix_width(state, true),
                    1040.0,
                    true,
                ))
            },
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let toggle = runtime.presented("header-sidebar-toggle").unwrap().0;
        let toggle_icon = runtime.presented("header-sidebar-toggle-icon").unwrap().0;
        let title = runtime.presented("header-sidenav-title").unwrap().0;
        let traffic_center = MACOS_TRAFFIC_LIGHT_ORIGIN.0
            + 3.0 * rune::Chrome::TRAFFIC_PITCH
            + rune::Chrome::TRAFFIC_LIGHT / 2.0;
        assert!((toggle[0] + toggle[2] / 2.0 - traffic_center).abs() < 1.0);
        assert!(
            (toggle[1] + toggle[3] / 2.0
                - (MACOS_TRAFFIC_LIGHT_ORIGIN.1 + rune::Chrome::TRAFFIC_LIGHT / 2.0))
                .abs()
                < 1.0,
            "toggle rect: {toggle:?}"
        );
        assert!(toggle[0] + toggle[2] < title[0]);
        assert!(
            (toggle_icon[1] + toggle_icon[3] / 2.0
                - (MACOS_TRAFFIC_LIGHT_ORIGIN.1 + rune::Chrome::TRAFFIC_LIGHT / 2.0))
                .abs()
                < 1.0,
            "toggle icon rect: {toggle_icon:?}"
        );
        let back = runtime.presented("header-back").unwrap().0;
        assert!(title[0] + title[2] <= back[0]);
        assert!(runtime.find("header-forward").is_some());

        runtime.update(|state, _| state.sidenav_visible = false);
        runtime.frame(0.0);
        assert!(runtime.find("header-sidebar-toggle").is_some());
        assert!(runtime.find("header-sidenav-title").is_none());
        assert!(runtime.find("header-back").is_none());
        assert!(runtime.find("header-forward").is_none());
        assert_eq!(
            navigation_header_prefix_width(&runtime.state, true),
            MACOS_COLLAPSED_HEADER_WIDTH
        );
        let toggle_icon = runtime.presented("header-sidebar-toggle-icon").unwrap().0;
        let right_inset = MACOS_COLLAPSED_HEADER_WIDTH - toggle_icon[0] - toggle_icon[2];
        let left_inset = MACOS_TRAFFIC_LIGHT_ORIGIN.0 - NAVIGATION_SHELL_INSET;
        assert!((right_inset - left_inset).abs() < 1.0);
        if view == PrimaryView::Settings {
            let main_title = runtime.presented("header-title").unwrap().0;
            assert!(main_title[0] >= MACOS_COLLAPSED_HEADER_WIDTH);
        }
    }
}

fn with_sidenav_hover(
    button: El,
    state: &State,
    view: PrimaryView,
    key: &'static str,
    label: &'static str,
) -> El {
    let (enter_delay, leave_delay) = if state.sidenav_visible {
        (Duration::from_millis(350), Duration::ZERO)
    } else {
        (Duration::ZERO, SIDENAV_FLYOUT_LEAVE_DELAY)
    };
    button
        .on_hover_change(move |s: &mut State, inside, _| {
            if inside {
                if s.sidenav_visible {
                    s.rail_tooltip = Some((key, label));
                } else if let Some(flyout) = &mut s.sidenav_flyout
                    && flyout.view == view
                {
                    flyout.icon_hovered = true;
                } else {
                    s.rail_tooltip = None;
                    s.close_sidenav_flyout();
                    s.sidenav_flyout = Some(SidenavFlyout {
                        view,
                        icon_hovered: true,
                        panel_hovered: false,
                    });
                    if view == PrimaryView::Automations {
                        automations_view::start_load(s);
                    }
                }
            } else {
                if s.rail_tooltip.is_some_and(|(active, _)| active == key) {
                    s.rail_tooltip = None;
                }
                if let Some(flyout) = &mut s.sidenav_flyout
                    && flyout.view == view
                {
                    flyout.icon_hovered = false;
                    s.close_unhovered_sidenav_flyout();
                }
            }
        })
        .hover_delays(enter_delay, leave_delay)
}

fn nav_button(
    state: &State,
    view: PrimaryView,
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    let active = state.primary_view.sidenav() == view;
    let glyph = if active {
        match view {
            PrimaryView::Home => &HOME_FILLED,
            PrimaryView::Automations => &AUTOMATIONS_FILLED,
            PrimaryView::Settings => &SETTINGS_FILLED,
            PrimaryView::Tracking => &TRACKING_FILLED,
            _ => glyph,
        }
    } else {
        glyph
    };
    with_sidenav_hover(
        el().key(key)
            .role("button")
            .label(label)
            .size(38.0, 38.0)
            .center()
            .radius(12.0)
            .fill(if active {
                theme.subtle_accent()
            } else {
                Color::TRANSPARENT
            })
            .hover(color("#303030")),
        state,
        view,
        key,
        label,
    )
    .child(icon(glyph, 20.0).color(if active {
        theme.accent()
    } else {
        color(NAVIGATION_ICON_COLOR)
    }))
    .on_press(move |s: &mut State| {
        s.rail_tooltip = None;
        match view {
            PrimaryView::Home => s.navigate_to(ViewLocation::Home),
            PrimaryView::Settings => s.show_section(s.settings_section),
            PrimaryView::Fleet => s.navigate_to(ViewLocation::Fleet(s.fleet_section, s.fleet.tab)),
            PrimaryView::Automations => s.navigate_to(ViewLocation::Automations),
            PrimaryView::Tracking => s.navigate_to(ViewLocation::Tracking),
            _ => {}
        }
    })
}

fn hive_issue(
    connection: &ConnectionStatus,
    local_issue: bool,
    remote_issue: bool,
) -> Option<(&'static str, &'static str)> {
    if local_issue
        || matches!(
            connection,
            ConnectionStatus::Offline
                | ConnectionStatus::Incompatible { .. }
                | ConnectionStatus::InvalidAddress
        )
    {
        Some(("Local app server issue", PROVIDER_ERROR_COLOR))
    } else if remote_issue {
        Some(("Remote app server issue", PROVIDER_WARNING_COLOR))
    } else {
        None
    }
}

fn hive_button(state: &State, theme: ThemeStyle<'_>) -> El {
    let issue = hive_issue(
        &state.connection,
        state.fleet.has_local_issue(),
        state.fleet.has_remote_issue(),
    );
    let label = issue.map_or_else(
        || "Hive".to_owned(),
        |(detail, _)| format!("Hive · {detail}"),
    );
    let mut button =
        nav_button(state, PrimaryView::Fleet, "nav-hive", "Hive", &HIVE, theme).label(label);
    if let Some((_, color)) = issue {
        button = button.child(
            icon(&HEXAGON_FILLED, 8.0)
                .key("hive-issue-hexagon")
                .absolute(28.0, 3.0)
                .color(theme.color(color)),
        );
    }
    button
}

fn rail(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut rail = col()
        .key("navigation")
        .role("navigation")
        .label("Main navigation")
        .w(NAVIGATION_RAIL_WIDTH)
        .h_full()
        .pt(8.0)
        .gap(6.0)
        .items_center()
        .child(nav_button(
            state,
            PrimaryView::Home,
            "nav-home",
            "Home",
            &HOME,
            theme,
        ))
        .child(nav_button(
            state,
            PrimaryView::Automations,
            "nav-automations",
            "Automations",
            &AUTOMATIONS,
            theme,
        ))
        .child(hive_button(state, theme))
        .child(nav_button(
            state,
            PrimaryView::Settings,
            "nav-settings",
            "Settings",
            &SETTINGS,
            theme,
        ));
    rail = rail.child(el().grow(1.0));
    for provider in [Provider::OpenAi, Provider::Xai] {
        if let Some(usage) = &state.provider_usage[provider.index()]
            && !usage.windows.is_empty()
        {
            rail = rail.child(provider_usage::indicator(provider, usage, theme));
        }
    }
    rail.pb(10.0)
}

fn rail_tooltip(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let (anchor, label) = state.rail_tooltip?;
    Some(
        row()
            .key("rail-tooltip")
            .inert()
            .px(10.0)
            .py(6.0)
            .radius(8.0)
            .continuous_corners()
            .fill(theme.color("#292929"))
            .border(1.0, theme.color("#3a3a3a"))
            .shadow(5.0, 16.0, Color::BLACK.alpha(0.45))
            .child(
                text(label)
                    .font(ui_font(12.5, 450.0))
                    .color(theme.color("#eeeeee")),
            )
            .anchored_fit(anchor, Side::Right, Align::Center, 8.0),
    )
}

fn settings_nav_button(spec: &SettingsSectionSpec, active: bool, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let section = spec.section;
    row()
        .key(spec.key)
        .role("button")
        .label(format!("{} settings", spec.label))
        .w_full()
        .h(design::SIDENAV_ROW_HEIGHT)
        .px(8.0)
        .center_y()
        .gap(12.0)
        .radius(8.0)
        .fill(if active {
            theme.subtle_accent()
        } else {
            Color::TRANSPARENT
        })
        .hover(color("#303030"))
        .on_press(move |s: &mut State| {
            s.show_section(section);
        })
        .child(icon(spec.icon, 16.0).color(color(if active {
            design::SIDENAV_ACTIVE_FOREGROUND
        } else {
            "#bdbdbd"
        })))
        .child(
            text(spec.label)
                .font(ui_font(14.0, if active { 550.0 } else { 400.0 }))
                .color(color(if active {
                    design::SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#c8c8c8"
                })),
        )
}

fn settings_sidenav(state: &State, width: f32, theme: ThemeStyle<'_>) -> El {
    let mut sections = col().w_full().gap(2.0);
    for spec in SETTINGS_SECTIONS
        .iter()
        .filter(|spec| spec.section != SettingsSection::Archive)
    {
        sections = sections.child(settings_nav_button(
            spec,
            state.primary_view == PrimaryView::Settings && spec.section == state.settings_section,
            theme,
        ));
    }
    sections = sections.child(extensions_view::sidenav_items(state, theme));
    let archive = SettingsSection::Archive.spec();
    sections = sections.child(settings_nav_button(
        archive,
        state.primary_view == PrimaryView::Settings
            && state.settings_section == SettingsSection::Archive,
        theme,
    ));
    col()
        .key("settings-sidenav")
        .role("navigation")
        .label("Settings sections")
        .w(width)
        .h_full()
        .px(8.0)
        .pt(10.0)
        .gap(2.0)
        .child(sections)
}

fn per_view_sidenav(state: &State, view: PrimaryView, theme: ThemeStyle<'_>) -> El {
    let width = state.sidenav_width;
    let sidenav = match view {
        PrimaryView::Settings | PrimaryView::Extensions => settings_sidenav(state, width, theme),
        PrimaryView::Fleet => fleet_view::sidenav(state, width, theme),
        PrimaryView::Automations => return automations_view::sidenav(state, width, theme),
        PrimaryView::Tracking => tracking_view::sidenav(state, width, theme),
        _ => return home_sidebar::render(state, width, theme),
    };
    let scroll_watch = state.sidenav_scrolls.current(view).clone();
    let scroll_bar = scroll_watch.clone();
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .key(scroll_watch.key())
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(move |state: &mut State, event, tx| {
                    state.sidenav_scrolls.current(view).wheel(event, tx)
                })
                .child(sidenav),
        )
        .child(scroll_bar.bar(theme))
}

fn sidenav_flyout(state: &State, view: PrimaryView, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(
        col()
            .key("sidenav-flyout")
            .pin(
                Some(navigation_content_offset(state)),
                Some(NAVIGATION_HEADER_HEIGHT),
                None,
                Some(NAVIGATION_SHELL_INSET + SIDENAV_BOTTOM_GAP),
            )
            .w(state.sidenav_width),
        content_surface_background(&state.appearance),
    )
    .border(1.0, theme.color(NAVIGATION_DIVIDER_COLOR))
    .on_press(|_: &mut State| {})
    .focusable(false)
    .on_hover_change(move |state: &mut State, inside, _| {
        if let Some(flyout) = &mut state.sidenav_flyout
            && flyout.view == view
        {
            flyout.panel_hovered = inside;
            state.close_unhovered_sidenav_flyout();
        }
    })
    .hover_delays(Duration::ZERO, SIDENAV_FLYOUT_LEAVE_DELAY)
    .child(per_view_sidenav(state, view, theme))
}

fn sidenav_resize_handle(width: f32) -> El {
    el().key("settings-sidenav-resize")
        .role("separator")
        .label("Resize settings sidebar")
        .absolute(width - 3.0, 0.0)
        .w(7.0)
        .h_full()
        .cursor(Cursor::ResizeColumn)
        .help("Drag to resize the sidebar")
        .on_drag(|state: &mut State, drag: &mut Drag, tx: &mut Tx| {
            tx.instant();
            match drag.phase {
                Phase::Down => drag.data = state.sidenav_width,
                Phase::Move => {
                    state.sidenav_width = (drag.data + drag.dx)
                        .clamp(SIDENAV_MIN_WIDTH, SIDENAV_MAX_WIDTH)
                        .round();
                }
                Phase::Up if drag.cancelled() => state.sidenav_width = drag.data,
                Phase::Up => {}
            }
        })
}

fn provider_tab(provider: Provider, selected: bool, configured: bool, theme: ThemeStyle<'_>) -> El {
    let glyph = if provider == Provider::Custom {
        &icons::PLUGINS
    } else {
        provider.logo()
    };
    let mut tab = design::segmented_tab(provider.name(), Some(glyph), selected, true, theme)
        .key(format!("provider-{}", provider.key()))
        .label(format!(
            "{}{}{}",
            provider.name(),
            if configured { ", configured" } else { "" },
            if selected { ", selected" } else { "" }
        ))
        .on_press(move |s: &mut State| s.navigate_to(ViewLocation::Providers(provider)));
    if configured {
        tab = tab.child(
            row()
                .absolute(0.0, 1.0)
                .w_full()
                .pr(1.0)
                .child(el().grow(1.0))
                .child(
                    icon(&HEXAGON_FILLED, 7.0)
                        .key(format!("provider-configured-{}", provider.key()))
                        .color(theme.color(HEALTHY_RING_COLOR)),
                ),
        );
    }
    tab
}

fn appearance_tab_button(tab: AppearanceTab, selected: bool, theme: ThemeStyle<'_>) -> El {
    let glyph = match tab {
        AppearanceTab::Colors => &icons::APPEARANCE,
        AppearanceTab::Typography => &icons::TYPOGRAPHY,
    };
    design::segmented_tab(tab.label(), Some(glyph), selected, true, theme)
        .key(tab.key())
        .on_press(move |s: &mut State| {
            s.navigate_to(ViewLocation::Appearance(tab));
        })
}

fn default_provider_switch(
    key: impl Into<String>,
    selected: bool,
    available: bool,
    on_select: impl Fn(&mut State) + 'static,
    theme: ThemeStyle<'_>,
) -> El {
    let mut button = form_controls::toggle_button(
        key,
        "Default provider",
        selected,
        available && !selected,
        theme,
    )
    .help(if selected {
        "Default provider selected; select another provider to change it"
    } else if available {
        "Make this the default provider"
    } else {
        "Default selection unavailable"
    });
    if available && !selected {
        button = button.on_press(on_select);
    }
    row()
        .center_y()
        .gap(8.0)
        .child(
            text("Default")
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#a8a8a8")),
        )
        .child(button)
}

fn color_theme_controls(state: &State) -> (El, f32) {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let width = rune::text::measure("Theme", &[], ui_font(14.0, 500.0), None).0
        + 7.0
        + selection_button_width(theme.name());
    let control = row()
        .key("color-theme-selector")
        .center_y()
        .gap(7.0)
        .child(
            text("Theme")
                .font(ui_font(14.0, 500.0))
                .color(color("#a8a8a8")),
        )
        .child(
            selection_button(
                theme.name(),
                state.selection_menu == Some(SelectionMenu::ColorTheme),
                |s| toggle_selection_menu(s, SelectionMenu::ColorTheme),
                theme,
            )
            .key("color-theme-control"),
        );
    (control, width.ceil())
}

fn form_button(label: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    row()
        .h(design::CONTROL_HEIGHT)
        .px(12.0)
        .center()
        .gap(6.0)
        .radius(8.0)
        .continuous_corners()
        .fill(color("#242424"))
        .border(1.0, color("#2a2a2a"))
        .hover(color("#414141"))
        .child(
            text(label.into())
                .font(ui_font(13.0, 550.0))
                .min_w(0.0)
                .fade_truncate()
                .color(color("#eeeeee")),
        )
}

fn credential_button(
    label: &'static str,
    action: impl Fn(&mut State) + 'static,
    theme: ThemeStyle<'_>,
) -> El {
    form_button(label, theme).on_press(action)
}

fn selection_button_width(label: &str) -> f32 {
    let text_width = rune::text::measure(label, &[], ui_font(13.0, 550.0), None).0;
    // Match selection_button's padding, border, icon gap, and chevron.
    (text_width + 24.0 + 2.0 + 6.0 + 13.0).min(220.0)
}

fn selection_button(
    label: impl Into<String>,
    open: bool,
    action: impl Fn(&mut State) + 'static,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    form_button(label, theme)
        .max_w(220.0)
        .fill(if open {
            color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, color("#2c2c2c"))
        .child(icon(if open { &CHEVRON_UP } else { &CHEVRON_DOWN }, 13.0).color(color("#b8b8b8")))
        .on_press(action)
}

fn form_item_row() -> El {
    row().w_full().min_h(68.0).py(12.0).center_y().gap(12.0)
}

fn authentication_row(
    provider: Provider,
    status: &AuthStatus,
    loaded: bool,
    busy: bool,
    spec: &AuthRowSpec,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    let subscription = spec.method == AuthMethod::Subscription;
    let configured = if subscription {
        status.subscription
    } else {
        status.api_key
    };
    let status_label = if !loaded {
        "Unavailable"
    } else if subscription && status.in_progress {
        "Signing in"
    } else if configured {
        "Configured"
    } else {
        "Not Configured"
    };
    let action = if subscription {
        if configured && provider == Provider::OpenAi {
            credential_button(
                "Open Codex sign-in",
                move |s| start_auth_action(s, Action::StartSubscription(provider.id())),
                theme,
            )
        } else if configured {
            row()
                .gap(8.0)
                .child(credential_button(
                    "Reconnect",
                    move |s| start_auth_action(s, Action::StartSubscription(provider.id())),
                    theme,
                ))
                .child(credential_button(
                    "Forget",
                    move |s| start_auth_action(s, Action::ForgetSubscription(provider.id())),
                    theme,
                ))
        } else {
            credential_button(
                if provider == Provider::OpenAi {
                    "Sign in to Codex"
                } else {
                    "Sign in"
                },
                move |s| start_auth_action(s, Action::StartSubscription(provider.id())),
                theme,
            )
        }
    } else if configured {
        credential_button(
            "Forget",
            move |s| start_auth_action(s, Action::RemoveApiKey(provider.id())),
            theme,
        )
    } else {
        credential_button(
            "Configure",
            move |s| {
                if !s.auth_busy && matches!(s.connection, ConnectionStatus::Connected { .. }) {
                    s.api_key_edit.clear();
                    s.api_key_dialog = true;
                    s.auth_message.clear();
                }
            },
            theme,
        )
        .key("configure-api-key")
    };
    form_item_row()
        .child(
            col()
                .grow(1.0)
                .gap(4.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(spec.label)
                                .font(form_label_font())
                                .color(color("#e2e2e2")),
                        )
                        .child(text(status_label).font(ui_font(14.0, 400.0)).color(
                            if configured {
                                color("#72b783")
                            } else {
                                color("#929292")
                            },
                        )),
                )
                .child(
                    text(if provider == Provider::OpenAi && subscription {
                        "Use the Codex account signed in on this host."
                    } else {
                        spec.description
                    })
                    .font(ui_font(14.0, 400.0))
                    .color(color("#969696")),
                ),
        )
        .child(if !loaded || busy || (subscription && status.in_progress) {
            el().child(
                text(if loaded { "Please wait" } else { "Unavailable" })
                    .font(ui_font(13.5, 400.0))
                    .color(color("#777777")),
            )
        } else {
            action
        })
}

fn settings_form(spec: FormSpec, rows: impl IntoIterator<Item = El>, theme: ThemeStyle<'_>) -> El {
    settings_form_with_action(spec, rows, None, theme)
}

fn settings_form_card(rows: impl IntoIterator<Item = El>, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let mut items = col()
        .w_full()
        .px(20.0)
        .radius(design::CARD_RADIUS)
        .fill(theme.form_surface())
        .border(1.0, color("#2a2a2a"));
    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            items = items.child(
                el().key(format!("settings-form-divider-{index}"))
                    .w_full()
                    .h(1.0)
                    .fill(color("#2c2c2c")),
            );
        }
        items = items.child(item);
    }
    items
}

fn settings_form_with_action(
    spec: FormSpec,
    rows: impl IntoIterator<Item = El>,
    action: Option<El>,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    let heading = text(spec.heading)
        .font(ui_font(17.0, 600.0))
        .color(color("#f2f2f2"));
    let heading = if let Some(action) = action {
        row()
            .w_full()
            .center_y()
            .child(heading.grow(1.0))
            .child(action)
    } else {
        heading
    };
    col()
        .key(spec.key)
        .w_full()
        .gap(12.0)
        .child(heading)
        .child(settings_form_card(rows, theme))
}

fn source_priority_row(state: &State, provider: Provider, spec: &ModelRowSpec) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let status = &state.auth_status[provider.index()];
    let menu = SelectionMenu::SourcePriority { provider };
    form_item_row()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(spec.label)
                        .font(form_label_font())
                        .color(color("#e2e2e2")),
                )
                .child(
                    text(spec.description)
                        .w_full()
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696")),
                ),
        )
        .child(
            selection_button(
                if status.source_priority == AuthMethod::ApiKey {
                    "API Key"
                } else {
                    "Subscription"
                },
                state.selection_menu == Some(menu),
                move |s| toggle_selection_menu(s, menu),
                theme,
            )
            .key("source-priority-control"),
        )
}

fn model_default_row(
    state: &State,
    provider: Provider,
    method: AuthMethod,
    role: ModelRole,
    spec: &ModelRowSpec,
) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let index = catalog_index(provider, method);
    let catalog = state.model_catalogs[index].as_ref();
    let selected = catalog.map(|catalog| match role {
        ModelRole::Lead => &catalog.lead,
        ModelRole::Small => &catalog.small,
    });
    let value = selected
        .map(|id| {
            catalog
                .and_then(|catalog| {
                    catalog
                        .models
                        .iter()
                        .find(|model| &model.id == id)
                        .map(|model| model.name.as_str())
                })
                .unwrap_or(id)
        })
        .unwrap_or(if state.model_loading[index] {
            "Loading…"
        } else {
            "Unavailable"
        });
    let menu = SelectionMenu::Model {
        provider,
        method,
        role,
    };
    form_item_row()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(spec.label)
                        .font(form_label_font())
                        .color(color("#e2e2e2")),
                )
                .child(
                    text(spec.description)
                        .w_full()
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696")),
                ),
        )
        .child(if catalog.is_some() {
            selection_button(
                value.to_owned(),
                state.selection_menu == Some(menu),
                move |s| toggle_selection_menu(s, menu),
                theme,
            )
            .key(match role {
                ModelRole::Lead => "choose-lead-model",
                ModelRole::Small => "choose-small-model",
            })
        } else {
            text(value.to_owned())
                .font(ui_font(13.5, 450.0))
                .color(color("#bcbcbc"))
        })
}

fn model_settings(state: &State, provider: Provider) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let auth = &state.auth_status[provider.index()];
    let method = effective_model_method(auth);
    let index = catalog_index(provider, method);
    let configured = match method {
        AuthMethod::Subscription => auth.subscription,
        AuthMethod::ApiKey => auth.api_key,
        _ => false,
    };
    let rows = MODEL_ROWS.iter().filter_map(|spec| match spec.kind {
        ModelFormRow::SourcePriority if auth.subscription && auth.api_key => {
            Some(source_priority_row(state, provider, spec))
        }
        ModelFormRow::SourcePriority => None,
        ModelFormRow::Default(role) => Some(model_default_row(state, provider, method, role, spec)),
    });
    let mut section = col()
        .w_full()
        .gap(12.0)
        .child(settings_form(MODEL_FORM, rows, theme));
    if !state.source_errors[provider.index()].is_empty() {
        section = section.child(
            text(state.source_errors[provider.index()].clone())
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
    }
    if !state.model_errors[index].is_empty() {
        section = section.child(
            text(state.model_errors[index].clone())
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
        if configured {
            section = section.child(
                form_button("Retry models", theme)
                    .self_start()
                    .on_press(move |state: &mut State| start_model_list(state, provider, method)),
            );
        }
    } else if !configured {
        section = section.child(
            text("Connect this sign-in method to load its models.")
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_WARNING_COLOR)),
        );
    }
    section
}

fn daybreak_option(state: &State, spec: &DaybreakRowSpec) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let mode = spec.mode;
    let selected = state.daybreak_modes[state.daybreak_research_mode as usize] == mode;
    form_item_row()
        .key(match mode {
            DaybreakMode::None => "daybreak-none",
            DaybreakMode::Blue => "daybreak-blue",
            _ => "daybreak-red",
        })
        .role("radio")
        .label(spec.label)
        .help(spec.description)
        .child(
            col()
                .grow(1.0)
                .gap(4.0)
                .child(
                    text(spec.label)
                        .font(form_label_font())
                        .color(color("#e2e2e2")),
                )
                .child(
                    text(spec.description)
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696")),
                ),
        )
        .child(
            el().size(18.0, 18.0)
                .radius(9.0)
                .center()
                .border(1.0, color(if selected { "#c8c8c8" } else { "#555555" }))
                .child(if selected {
                    el().size(8.0, 8.0).radius(4.0).fill(color("#e2e2e2"))
                } else {
                    el()
                }),
        )
        .on_press(move |s: &mut State| start_daybreak_save(s, mode))
}

fn daybreak_settings(state: &State) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let mut research_modes = design::segmented_control(theme)
        .key("daybreak-research-modes")
        .label("Research mode");
    for mode in beale_contracts::workspace_mode::WorkspaceMode::ALL {
        let selected = state.daybreak_research_mode == mode;
        research_modes = research_modes.child(
            design::segmented_tab(
                mode.label().trim_end_matches(" Mode"),
                None,
                selected,
                true,
                theme,
            )
            .key(format!("daybreak-research-{}", mode as i32))
            .on_press(move |state: &mut State| {
                state.daybreak_research_mode = mode;
                refresh_openai_model_catalogs(state);
            }),
        );
    }
    let mut section = col().w_full().gap(12.0).child(settings_form(
        DAYBREAK_FORM,
        std::iter::once(el().py(16.0).child(research_modes)).chain(
            DAYBREAK_ROWS
                .iter()
                .map(|spec| daybreak_option(state, spec)),
        ),
        theme,
    ));
    if !state.daybreak_error.is_empty() {
        section = section.child(
            text(state.daybreak_error.clone())
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
    }
    section
}

fn provider_detail(state: &State) -> El {
    if state.selected == Provider::Custom {
        return provider_custom::render(state);
    }
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let provider = state.selected;
    let auth = &state.auth_status[provider.index()];
    let name = provider.name();
    let is_default = state.lead_provider == Some(provider);
    let can_select_default =
        state.auth_loaded && !state.lead_busy && (auth.subscription || auth.api_key);
    let default_button = default_provider_switch(
        "provider-default-toggle",
        is_default,
        can_select_default,
        move |s: &mut State| start_lead_save(s, provider),
        theme,
    );
    let title_row = row()
        .w_full()
        .center_y()
        .gap(9.0)
        .child(
            el().key("provider-brand-logo")
                .size(32.0, 32.0)
                .center()
                .child(
                    icon(
                        provider.logo(),
                        if provider == Provider::Xai {
                            32.0
                        } else {
                            26.0
                        },
                    )
                    .color(color("#f2f2f2")),
                ),
        )
        .child(
            text(name)
                .font(ui_font(23.0, 600.0))
                .color(color("#f2f2f2")),
        )
        .child(el().grow(1.0))
        .child(default_button);
    let mut detail = col()
        .key(format!("provider-detail-{}", provider.key()))
        .role("tabpanel")
        .label(format!("{name} provider settings"))
        .w_full()
        .gap(22.0)
        .child(
            col()
                .key("provider-view-header")
                .w_full()
                .gap(7.0)
                .padding(14.0)
                .radius(16.0)
                .continuous_corners()
                .border(1.0, color("#303030"))
                .child(title_row)
                .child(
                    text(provider.description())
                        .w_full()
                        .min_w(0.0)
                        .wrap()
                        .font(ui_font(14.5, 400.0))
                        .color(color("#969696")),
                ),
        )
        .child(settings_form(
            AUTH_FORM,
            AUTH_ROWS
                .iter()
                .filter(|spec| {
                    provider != Provider::OpenRouter || spec.method != AuthMethod::Subscription
                })
                .map(|spec| {
                    authentication_row(
                        provider,
                        auth,
                        state.auth_loaded,
                        state.auth_busy,
                        spec,
                        theme,
                    )
                }),
            theme,
        ));
    if state.api_key_dialog {
        detail = detail.child(
            col()
                .key("api-key-form")
                .w_full()
                .gap(10.0)
                .padding(16.0)
                .radius(10.0)
                .fill(theme.form_surface())
                .child(
                    text(format!("Configure {} API key", provider.name()))
                        .font(ui_font(15.0, 550.0))
                        .color(color("#eeeeee")),
                )
                .child(
                    text_input(&state.api_key_edit, ui_font(15.0, 400.0))
                        .key("api-key-input")
                        .label("API key")
                        .single_line()
                        .secure()
                        .w_full()
                        .h(38.0)
                        .padding(8.0)
                        .radius(6.0)
                        .fill(color("#282828"))
                        .color(color("#e2e2e2"))
                        .placeholder("Paste API key", color("#888888"))
                        .on_edit(|s: &mut State| &mut s.api_key_edit),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(credential_button(
                            "Save",
                            move |s| {
                                let key = s.api_key_edit.text.trim().to_owned();
                                if key.is_empty() {
                                    s.auth_message = "Enter an API key.".to_owned();
                                    s.auth_message_is_error = true;
                                    return;
                                }
                                s.api_key_edit.clear();
                                s.api_key_dialog = false;
                                start_auth_action(s, Action::SetApiKey(provider.id(), key));
                            },
                            theme,
                        ))
                        .child(credential_button(
                            "Cancel",
                            |s| {
                                s.api_key_edit.clear();
                                s.api_key_dialog = false;
                            },
                            theme,
                        )),
                ),
        );
    }
    let message = if auth.error.is_empty() {
        &state.auth_message
    } else {
        &auth.error
    };
    if !message.is_empty() {
        detail = detail.child(
            text(message.clone())
                .font(ui_font(14.0, 400.0))
                .color(color(
                    if !auth.error.is_empty() || state.auth_message_is_error {
                        PROVIDER_ERROR_COLOR
                    } else {
                        "#c8c8c8"
                    },
                )),
        );
    }
    if let Some(prompt) = &state.sign_in_prompt {
        detail = detail.child(
            col()
                .gap(7.0)
                .child(
                    text("Finish sign-in in your browser. Open the link again if needed:")
                        .font(ui_font(14.0, 400.0))
                        .color(color("#b8b8b8")),
                )
                .child(form_button("Open sign-in page", theme).on_press({
                    let url = prompt.url.clone();
                    move |_: &mut State, tx: &mut Tx| {
                        let _ = tx.open_url(&url);
                    }
                }))
                .child(
                    text(if prompt.code.is_empty() {
                        String::new()
                    } else {
                        format!("Device code: {}", prompt.code)
                    })
                    .font(ui_font(15.0, 550.0))
                    .color(color("#eeeeee")),
                ),
        );
    }
    detail = detail.child(model_settings(state, provider));
    if provider == Provider::OpenAi {
        detail = detail.child(daybreak_settings(state));
    }
    detail
}

fn theme_preview(candidate: ThemeStyle<'_>) -> El {
    let p = candidate.palette();
    let fill = |value| rune::color::hex(value).unwrap_or(Color::BLACK);
    col()
        .size(52.0, 34.0)
        .radius(7.0)
        .border(1.0, fill(p.border))
        .fill(fill(p.chrome))
        .child(el().w_full().h(8.0).fill(fill(p.raised)))
        .child(
            row()
                .grow(1.0)
                .child(el().w(15.0).h_full().fill(fill(p.sidebar)))
                .child(
                    el().grow(1.0)
                        .h_full()
                        .padding(5.0)
                        .fill(fill(p.panel))
                        .child(el().w_full().h(3.0).radius(1.5).fill(fill(p.text))),
                ),
        )
}

fn color_picker_menu(state: &State) -> El {
    let picker = state.color_picker.as_ref().unwrap();
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let fill = |hex: &str| rune::color::hex(hex).unwrap_or(Color::BLACK);
    let hue = fill(
        &Hsv {
            hue: picker.hsv.hue,
            saturation: 1.0,
            value: 1.0,
        }
        .hex(),
    );
    let current = state.color_value(picker.target).to_owned();
    let area = el()
        .key("color-picker-area")
        .role("group")
        .label("Saturation and brightness")
        .help("Drag to choose saturation and brightness")
        .size(208.0, 136.0)
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(Color::WHITE)
        .linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [(0.0, Color::WHITE), (1.0, hue)],
        )
        .cursor(Cursor::Crosshair)
        .child(
            el().size(208.0, 136.0)
                .key("color-picker-area-overlay")
                .gradient(Color::TRANSPARENT, Color::BLACK)
                .on_drag(|s: &mut State, drag, tx| {
                    drag_color_picker(s, drag, tx, PickerAxis::Area);
                }),
        )
        .child(
            el().absolute(
                picker.hsv.saturation * 196.0,
                (1.0 - picker.hsv.value) * 124.0,
            )
            .size(12.0, 12.0)
            .radius(6.0)
            .fill(fill(&current))
            .border(2.0, Color::WHITE)
            .shadow(1.0, 4.0, Color::BLACK.alpha(0.65)),
        );
    let hue_stops = [
        (0.0, fill("#ff0000")),
        (1.0 / 6.0, fill("#ffff00")),
        (2.0 / 6.0, fill("#00ff00")),
        (3.0 / 6.0, fill("#00ffff")),
        (4.0 / 6.0, fill("#0000ff")),
        (5.0 / 6.0, fill("#ff00ff")),
        (1.0, fill("#ff0000")),
    ];
    let hue_strip = el()
        .key("color-picker-hue")
        .role("group")
        .label("Hue")
        .help("Drag to choose hue")
        .size(208.0, 16.0)
        .radius(8.0)
        .clip_rounded(8.0)
        .linear_gradient(std::f32::consts::FRAC_PI_2, hue_stops)
        .cursor(Cursor::Crosshair)
        .on_drag(|s: &mut State, drag, tx| {
            drag_color_picker(s, drag, tx, PickerAxis::Hue);
        })
        .child(
            el().absolute(picker.hsv.hue * 200.0, 0.0)
                .size(8.0, 16.0)
                .radius(4.0)
                .border(2.0, Color::WHITE)
                .shadow(1.0, 3.0, Color::BLACK.alpha(0.65)),
        );
    in_place_menu::popup_surface(
        col()
            .key("color-picker-menu")
            .role("dialog")
            .label(format!("{} color selector", picker.target.title()))
            .w(232.0)
            .padding(12.0)
            .gap(10.0),
        color("#242424"),
    )
    .anchored_fit(picker.target.anchor(), Side::Bottom, Align::Start, 6.0)
    .child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                text(picker.target.title())
                    .font(ui_font(14.0, 550.0))
                    .color(color("#eeeeee")),
            )
            .child(el().grow(1.0))
            .child(
                text(current.clone())
                    .font(ui_font(12.5, 400.0))
                    .color(color("#b8b8b8")),
            ),
    )
    .child(area)
    .child(hue_strip)
    .child(
        row()
            .center_y()
            .gap(8.0)
            .child(el().size(20.0, 20.0).radius(5.0).fill(fill(&current)))
            .child(
                text("Use HEX for exact colors.")
                    .font(ui_font(11.5, 400.0))
                    .color(color("#969696")),
            ),
    )
    .modal(true, |s: &mut State| s.color_picker = None)
}

fn appearance_theme_palette_settings(state: &State) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let input_y_padding = (26.0 - 17.5 * state.appearance.text_size.factor()) * 0.5;
    let mut rows = Vec::new();
    for field in PaletteColor::ALL {
        let index = field.index();
        let hex = state
            .appearance
            .palette_color(state.appearance.theme, field);
        let revert = if state
            .appearance
            .palette_color_is_default(state.appearance.theme, field)
        {
            el().size(27.0, 27.0)
        } else {
            el().key(format!("palette-revert-{}", field.key()))
                .role("button")
                .label(format!("Revert {} theme color to default", field.name()))
                .size(27.0, 27.0)
                .center()
                .radius(8.0)
                .continuous_corners()
                .hover(color("#303030"))
                .child(icon(&REVERT, 16.0).color(color("#a8a8a8")))
                .on_press(move |s: &mut State| {
                    s.appearance
                        .set_palette_color(s.appearance.theme, field, None);
                    s.sync_palette_edits();
                    s.save_appearance();
                    #[cfg(target_os = "windows")]
                    if field == PaletteColor::Border {
                        with_windows_window(|hwnd| {
                            windows_frame::set_border_color(hwnd, &s.appearance);
                        });
                    }
                })
        };
        rows.push(
            row()
                .w_full()
                .min_h(62.0)
                .py(8.0)
                .center_y()
                .gap(12.0)
                .key(format!("palette-color-{}", field.key()))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(field.name())
                                .w_full()
                                .wrap()
                                .font(form_label_font())
                                .color(color("#e2e2e2")),
                        )
                        .child(
                            text(field.description())
                                .w_full()
                                .wrap()
                                .font(ui_font(14.0, 400.0))
                                .color(color("#969696")),
                        ),
                )
                .child(revert)
                .child(
                    el().key(format!("palette-swatch-{}", field.key()))
                        .role("button")
                        .label(format!("Choose {} theme color", field.name()))
                        .size(27.0, 27.0)
                        .radius(7.0)
                        .fill(rune::color::hex(hex).unwrap_or(Color::BLACK))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            tx.instant();
                            toggle_color_picker(s, ColorTarget::Theme(field));
                        }),
                )
                .child(
                    text_input(&state.palette_edits[index], ui_font(14.0, 450.0))
                        .key(format!("palette-hex-{}", field.key()))
                        .label(format!("{} theme color", field.name()))
                        .single_line()
                        .w(96.0)
                        .h(26.0)
                        .px(12.0)
                        .py(input_y_padding)
                        .align(Align::Center)
                        .radius(8.0)
                        .continuous_corners()
                        .fill(color("#303030"))
                        .color(color("#e2e2e2"))
                        .on_edit(move |s: &mut State| &mut s.palette_edits[index])
                        .on_input_change(move |s: &mut State, _| {
                            if let Some(value) =
                                appearance::normalize_hex(&s.palette_edits[index].text)
                            {
                                s.appearance.set_palette_color(
                                    s.appearance.theme,
                                    field,
                                    Some(value),
                                );
                                s.save_appearance();
                                #[cfg(target_os = "windows")]
                                if field == PaletteColor::Border {
                                    with_windows_window(|hwnd| {
                                        windows_frame::set_border_color(hwnd, &s.appearance);
                                    });
                                }
                            }
                        }),
                ),
        );
    }
    settings_form(THEME_PALETTE_FORM, rows, theme)
}

fn appearance_colors_settings(state: &State) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let heat_input_y_padding = (26.0 - 17.5 * state.appearance.text_size.factor()) * 0.5;
    let header = row()
        .key("appearance-color-header")
        .w_full()
        .center_y()
        .gap(12.0)
        .padding(14.0)
        .radius(16.0)
        .continuous_corners()
        .border(1.0, color("#303030"))
        .child(theme_preview(theme))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(theme.name())
                        .font(ui_font(23.0, 600.0))
                        .color(color("#f2f2f2")),
                )
                .child(
                    text(theme.description())
                        .w_full()
                        .wrap()
                        .font(ui_font(14.5, 400.0))
                        .color(color("#969696")),
                ),
        );

    let mut heat_rows = Vec::new();
    for level in HeatLevel::ALL {
        let index = level.index();
        let hex = state.appearance.heat_color(state.appearance.theme, level);
        let revert = if state
            .appearance
            .heat_color_is_default(state.appearance.theme, level)
        {
            el().size(27.0, 27.0)
        } else {
            el().key(format!("heat-revert-{}", level.name().to_ascii_lowercase()))
                .role("button")
                .label(format!("Revert {} heat color to default", level.name()))
                .size(27.0, 27.0)
                .center()
                .radius(8.0)
                .continuous_corners()
                .hover(color("#303030"))
                .child(icon(&REVERT, 16.0).color(color("#a8a8a8")))
                .on_press(move |s: &mut State| {
                    s.appearance.set_heat_color(s.appearance.theme, level, None);
                    s.sync_color_edits();
                    s.save_appearance();
                })
        };
        heat_rows.push(
            form_item_row()
                .key(format!("heat-level-{}", level.name().to_ascii_lowercase()))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(level.name())
                                .font(form_label_font())
                                .color(color("#e2e2e2")),
                        )
                        .child(
                            text(level.description())
                                .w_full()
                                .wrap()
                                .font(ui_font(14.0, 400.0))
                                .color(color("#969696")),
                        ),
                )
                .child(revert)
                .child(
                    el().key(format!("heat-swatch-{}", level.name().to_ascii_lowercase()))
                        .role("button")
                        .label(format!("Choose {} heat color", level.name()))
                        .size(27.0, 27.0)
                        .radius(7.0)
                        .fill(rune::color::hex(hex).unwrap_or(Color::BLACK))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            tx.instant();
                            toggle_color_picker(s, ColorTarget::Heat(level));
                        }),
                )
                .child(
                    text_input(&state.heat_edits[index], ui_font(14.0, 450.0))
                        .key(format!("heat-hex-{index}"))
                        .label(format!("{} heat color", level.name()))
                        .single_line()
                        .w(96.0)
                        .h(26.0)
                        .px(12.0)
                        .py(heat_input_y_padding)
                        .align(Align::Center)
                        .radius(8.0)
                        .continuous_corners()
                        .fill(color("#303030"))
                        .color(color("#e2e2e2"))
                        .on_edit(move |s: &mut State| &mut s.heat_edits[index])
                        .on_input_change(move |s: &mut State, _| {
                            if let Some(value) =
                                appearance::normalize_hex(&s.heat_edits[index].text)
                            {
                                s.appearance
                                    .set_heat_color(s.appearance.theme, level, Some(value));
                                s.save_appearance();
                            }
                        }),
                ),
        );
    }
    let mut heat = settings_form(HEAT_FORM, heat_rows, theme);
    if !state.appearance_error.is_empty() {
        heat = heat.child(
            text(state.appearance_error.clone())
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
    }
    col()
        .key("appearance-colors-settings")
        .w_full()
        .gap(22.0)
        .child(header)
        .child(heat)
        .child(appearance_theme_palette_settings(state))
}

fn typography_row(state: &State, spec: &TypographyRowSpec, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let value = match spec.menu {
        SelectionMenu::InterfaceFont => state.appearance.interface_font.name(),
        SelectionMenu::TextSize => state.appearance.text_size.name(),
        _ => unreachable!("typography rows use typography menus"),
    };
    let menu = spec.menu;
    row()
        .key(spec.key)
        .w_full()
        .min_h(62.0)
        .py(8.0)
        .center_y()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(spec.label)
                        .w_full()
                        .wrap()
                        .font(form_label_font())
                        .color(color("#e2e2e2")),
                )
                .child(
                    text(spec.description)
                        .w_full()
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696")),
                ),
        )
        .child(
            selection_button(
                value,
                state.selection_menu == Some(menu),
                move |s| toggle_selection_menu(s, menu),
                theme,
            )
            .key(spec.control_key),
        )
}

fn appearance_text_settings(state: &State) -> El {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let options = settings_form(
        FONT_FORM,
        TYPOGRAPHY_ROWS
            .iter()
            .map(|spec| typography_row(state, spec, theme)),
        theme,
    );
    let sample = col()
        .key("appearance-text-sample")
        .w_full()
        .gap(12.0)
        .child(
            text("Sample")
                .font(ui_font(17.0, 600.0))
                .color(color("#f2f2f2")),
        )
        .child(
            col()
                .key("appearance-sample-card")
                .w_full()
                .padding(16.0)
                .gap(6.0)
                .radius(10.0)
                .fill(color("#191919"))
                .child(
                    text("The quick brown fox jumps over the lazy dog.")
                        .w_full()
                        .wrap()
                        .font(ui_font(16.0, 500.0))
                        .color(color("#e2e2e2")),
                )
                .child(
                    text("A preview of the selected interface font and size.")
                        .w_full()
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696")),
                ),
        );
    let mut content = col()
        .key("appearance-text-settings")
        .w_full()
        .gap(22.0)
        .child(options)
        .child(sample);
    if !state.appearance_error.is_empty() {
        content = content.child(
            text(state.appearance_error.clone())
                .font(ui_font(14.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
    }
    content
}

fn providers_settings_view(state: &State, cx: &mut Cx<State>) -> Vec<El> {
    let theme = state.appearance.style();
    let color = |value| theme.color(value);
    let tabs_width = cx.layout_size("app-surface").map_or(1040.0, |size| size[0])
        - navigation_content_offset(state)
        - 78.0;
    let providers = [
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::OpenRouter,
        Provider::Xai,
        Provider::Zai,
        Provider::Custom,
    ];
    let mut tabs = design::segmented_control(theme)
        .key("provider-tab-group")
        .label("Provider views");
    let available_width = tabs_width.min(760.0);
    let tab_widths = providers.map(|provider| design::segmented_tab_width(provider.name(), true));
    let row_width = design::segmented_group_width(&tab_widths);
    let tabs_available_width =
        (available_width - titled_view_tabs_width("Providers", 0.0)).max(180.0);
    if tabs_available_width < row_width {
        let column_width = tab_widths.iter().copied().fold(0.0_f32, f32::max);
        let columns = if tabs_available_width >= design::segmented_group_width(&[column_width; 3]) {
            3
        } else {
            2
        };
        tabs = tabs.w(tabs_available_width).equal_columns(columns);
    }
    for provider in providers {
        let configured = if provider == Provider::Custom {
            state
                .custom_providers
                .iter()
                .any(|custom| custom.api_key_configured)
        } else {
            let status = &state.auth_status[provider.index()];
            status.subscription || status.api_key
        };
        tabs = tabs.child(provider_tab(
            provider,
            state.selected == provider,
            configured,
            theme,
        ));
    }
    let controls = titled_view_tabs("Providers", tabs, theme).key("provider-view-tabs");
    let mut content = vec![controls];
    if !state.lead_error.is_empty() {
        content.push(
            text(state.lead_error.clone())
                .key("provider-lead-error")
                .font(ui_font(12.0, 400.0))
                .color(color(PROVIDER_ERROR_COLOR)),
        );
    }
    content.push(provider_detail(state).mt(6.0));
    content
}

fn appearance_settings_view(state: &State, cx: &mut Cx<State>) -> Vec<El> {
    let theme = state.appearance.style();
    let mut tabs = crate::design::segmented_control(theme)
        .key("appearance-view-tabs")
        .label("Appearance views");
    for tab in AppearanceTab::ALL {
        tabs = tabs.child(appearance_tab_button(
            tab,
            state.appearance_tab == tab,
            theme,
        ));
    }
    let tabs_width = cx.layout_size("app-surface").map_or(1040.0, |size| size[0])
        - navigation_content_offset(state)
        - 78.0;
    let tab_widths = AppearanceTab::ALL.map(|tab| design::segmented_tab_width(tab.label(), true));
    let (theme_control, theme_width) = color_theme_controls(state);
    let controls = design::tabs_with_control(
        titled_view_tabs("Appearance", tabs, theme),
        titled_view_tabs_width("Appearance", design::segmented_group_width(&tab_widths)),
        theme_control,
        theme_width,
        tabs_width.min(760.0),
    );
    let detail = match state.appearance_tab {
        AppearanceTab::Colors => appearance_colors_settings(state),
        AppearanceTab::Typography => appearance_text_settings(state),
    };
    vec![controls.key("appearance-view-controls"), detail.mt(6.0)]
}

fn archive_settings_view(state: &State, _cx: &mut Cx<State>) -> Vec<El> {
    archive_view::render(state, state.appearance.style())
}

fn safety_settings_view(state: &State, _cx: &mut Cx<State>) -> Vec<El> {
    permission_settings::render(state, state.appearance.style())
}

fn poll_surface_hexagons(state: &mut State, now: f64, tx: &mut Tx) -> bool {
    if state.canvas_open
        || !workspace_view::graph_open(state)
        || state.workspace_surface_explorer.view() != workspace_surface_layout::View::Graph
        || !state
            .surface_activity
            .has_active_subagents(state.workspace_id)
    {
        return false;
    }
    state.surface_hexagon_phase = (now / 2.4).rem_euclid(1.0) as f32;
    tx.wake_after(Duration::from_millis(33));
    true
}

fn poll_app(state: &mut State, now: f64, tx: &mut Tx) -> bool {
    let animated = poll_surface_hexagons(state, now, tx);
    let countdown = state.primary_view == PrimaryView::NewResearch
        && (new_research::sleep_countdown_active(state)
            || state
                .active_session
                .as_ref()
                .is_some_and(|detail| detail.time_limit_soft_ms != 0));
    if countdown && !animated {
        tx.wake_after(Duration::from_secs(1));
    }
    animated || countdown
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let _text_size_scope = RenderTextSizeScope::enter(state.appearance.text_size);
    let theme = state.appearance.style();
    let palette = theme.palette();
    let color = |value| theme.color(value);
    let content_background = content_surface_background(&state.appearance);
    let macos_controls_visible = cfg!(target_os = "macos") && cx.titlebar_inset() > 0.0;
    let window_width = cx.layout_size("app-surface").map_or(1040.0, |size| size[0]);
    let window_height = cx.layout_size("window").map_or(720.0, |size| size[1]);
    let available_width = (window_width - navigation_content_offset(state) - 8.0).max(0.0);
    let compact_auxiliary = available_width < 680.0;
    let text_session =
        state.primary_view == PrimaryView::NewResearch && !state.session_swarm_graph_open;
    let show_session_sidenav = (in_session(state) || state.session_loading_id.is_some())
        && state.session_sidenav_visible
        && !state.canvas_open
        && !compact_auxiliary;
    let mut content = col()
        .key(format!("settings-page-{:?}", state.view_location()))
        .w_full()
        .max_w(match state.primary_view {
            PrimaryView::Settings => 760.0,
            PrimaryView::Tracking => 1100.0,
            PrimaryView::Workspace => f32::MAX,
            _ => 1300.0,
        })
        .self_center()
        .gap(design::PAGE_GAP);
    if state.primary_view == PrimaryView::Settings {
        for item in (state.settings_section.spec().render)(state, cx) {
            content = content.child(item);
        }
    } else if state.primary_view == PrimaryView::Extensions {
        let page_width = cx
            .layout_size("content-surface")
            .map_or(1040.0, |size| (size[0] - 48.0).min(1300.0));
        for item in extensions_view::render(state, theme, page_width) {
            content = content.child(item);
        }
    } else if state.primary_view == PrimaryView::Fleet {
        let page_width = cx
            .layout_size("content-surface")
            .map_or(720.0, |size| size[0] - 48.0);
        for item in fleet_view::render(state, theme, page_width) {
            content = content.child(item);
        }
    } else if state.primary_view == PrimaryView::Automations {
        for item in automations_view::render(state, theme) {
            content = content.child(item);
        }
    } else if state.primary_view == PrimaryView::Tracking {
        let page_width = cx
            .layout_size("content-surface")
            .map_or(880.0, |size| (size[0] - 48.0).min(1100.0));
        for item in tracking_view::render(state, theme, page_width) {
            content = content.child(item);
        }
    } else if state.primary_view == PrimaryView::WorkspaceCreation {
        let page_width = cx
            .layout_size("content-surface")
            .map_or(960.0, |size| (size[0] - 48.0).min(960.0));
        content = content.child(workspace_creation::render(state, theme, page_width));
    } else if state.primary_view == PrimaryView::Workspace && !workspace_view::graph_open(state) {
        let resource_height = cx.layout_size("content-surface").map_or(600.0, |size| {
            if state.workspace_tab == workspace_view::WorkspaceTab::Findings {
                size[1].max(300.0)
            } else {
                (size[1] - 120.0).max(300.0)
            }
        });
        let page_width = cx
            .layout_size("content-surface")
            .map_or(840.0, |size| size[0] - 48.0);
        content = content.child(workspace_view::render(
            state,
            theme,
            resource_height,
            page_width,
        ));
    }
    let mut body = row()
        .key("body")
        .w_full()
        .grow(1.0)
        .pl(NAVIGATION_SHELL_INSET)
        .pr(NAVIGATION_SHELL_INSET)
        .pb(NAVIGATION_SHELL_INSET);
    body = body.child(rail(state, theme));
    let content_corners = if state.sidenav_visible {
        [16.0; 4]
    } else {
        [0.0, 16.0, 16.0, 0.0]
    };
    let mut settings_surface = row()
        .key("settings-surface")
        .min_w(0.0)
        .grow(1.0)
        .h_full()
        .corners(content_corners)
        .clip_corners(content_corners)
        .fill(Color::TRANSPARENT);
    if state.sidenav_visible {
        settings_surface = settings_surface.child(
            col()
                .w(state.sidenav_width)
                .h_full()
                .pb(SIDENAV_BOTTOM_GAP)
                .child(per_view_sidenav(state, state.primary_view, theme)),
        );
    }
    let mut main_content = col()
        .key("content-surface")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(content_background);
    if compact_auxiliary && in_session(state) && state.session_sidenav_visible && !state.canvas_open
    {
        main_content = main_content.child(
            row()
                .key("session-summary-inline")
                .w_full()
                .padding(12.0)
                .child(session_sidenav::stack(state, theme).w_full()),
        );
    }
    if state.primary_view == PrimaryView::NewResearch && state.session_swarm_graph_open {
        let [width, height] = cx.layout_size("content-surface").unwrap_or([840.0, 600.0]);
        main_content = main_content
            .clip_rounded(0.0)
            .child(swarm_graph::render(state, theme, width, height).absolute(0.0, 0.0));
    } else if state.primary_view == PrimaryView::NewResearch {
        let width = cx
            .layout_size("content-surface")
            .map_or(720.0, |size| size[0]);
        let sidenav_width = if show_session_sidenav {
            session_sidenav::WIDTH + session_sidenav::INSET
        } else {
            0.0
        };
        let content_width = (width - sidenav_width - 80.0).max(180.0);
        let composer_height = cx
            .layout_size("new-research-composer-stack")
            .map_or(100.0, |size| size[1]);
        let mut session_area = row()
            .key("session-content-area")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(
                new_research::render(state, theme, content_width, composer_height)
                    .grow(1.0)
                    .shrink(),
            );
        if show_session_sidenav {
            session_area = session_area.child(session_sidenav_slot(state, theme));
        }
        if new_research::transcript_visible(state) {
            session_area = session_area.child(state.session_scroll.bar(theme));
        }
        main_content = main_content.child(session_area);
    } else if state.primary_view == PrimaryView::Home {
        let page_width = cx
            .layout_size("content-surface")
            .map_or(1040.0, |size| size[0]);
        main_content = main_content.child(home_view::render(state, theme, page_width));
    } else if workspace_view::graph_open(state) {
        let [width, height] = cx.layout_size("content-surface").unwrap_or([840.0, 600.0]);
        main_content = main_content
            .clip_rounded(0.0)
            .child(workspace_view::render(state, theme, height, width).absolute(0.0, 0.0));
    } else {
        let scroll_watch = if matches!(
            state.primary_view,
            PrimaryView::Settings
                | PrimaryView::Extensions
                | PrimaryView::Fleet
                | PrimaryView::Automations
                | PrimaryView::Tracking
        ) {
            state.settings_scroll.clone()
        } else {
            state.workspace_scroll.clone()
        };
        let scroll_key = if matches!(
            state.primary_view,
            PrimaryView::Settings
                | PrimaryView::Extensions
                | PrimaryView::Fleet
                | PrimaryView::Automations
                | PrimaryView::Tracking
        ) {
            "settings-scroll"
        } else {
            "workspace-scroll"
        };
        let scroll_bar = scroll_watch.clone();
        let content_inset = match state.primary_view {
            PrimaryView::Settings => col().w_full().padding(36.0),
            PrimaryView::Extensions => col().w_full().px(24.0).pt(36.0).pb(24.0),
            PrimaryView::Fleet => col().w_full().px(24.0).pt(36.0).pb(24.0),
            PrimaryView::Automations => col().w_full().px(24.0).pt(36.0).pb(24.0),
            PrimaryView::Tracking => col().w_full().px(24.0).pt(36.0).pb(24.0),
            PrimaryView::Workspace
                if state.workspace_tab == workspace_view::WorkspaceTab::Findings =>
            {
                col()
                    .w_full()
                    .px(24.0)
                    .pt(25.0)
                    .pb(workspace_view::FINDINGS_BOTTOM_INSET)
            }
            PrimaryView::Workspace => col().w_full().px(24.0).pt(25.0).pb(24.0),
            PrimaryView::WorkspaceCreation => col().w_full().px(24.0).pt(36.0).pb(24.0),
            PrimaryView::Home | PrimaryView::NewResearch => col().w_full(),
        };
        main_content = main_content
            .child(
                col()
                    .key(scroll_key)
                    .grow(1.0)
                    .w_full()
                    .min_w(0.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .scroll_edge_fade(16.0)
                    .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                    .on_wheel(|state: &mut State, event, tx| {
                        if matches!(
                            state.primary_view,
                            PrimaryView::Settings
                                | PrimaryView::Extensions
                                | PrimaryView::Fleet
                                | PrimaryView::Automations
                        ) {
                            state.settings_scroll.wheel(event, tx)
                        } else {
                            state.workspace_scroll.wheel(event, tx)
                        }
                    })
                    .child(content_inset.child(content)),
            )
            .child(scroll_bar.bar(theme));
    }
    if let Some(filter) = workspace_view::floating_filter(state, theme) {
        main_content = main_content.child(filter);
    }
    if !(state.canvas_open && compact_auxiliary) {
        settings_surface = settings_surface.child(main_content);
    }
    if show_session_sidenav && !text_session {
        settings_surface = settings_surface.child(session_sidenav_slot(state, theme));
    }
    if state.canvas_open {
        let window_width = cx.layout_size("app-surface").map_or(1040.0, |size| size[0]);
        let width = if compact_auxiliary {
            (available_width - 1.0).max(0.0)
        } else {
            canvas_width(window_width, navigation_content_offset(state))
        };
        let window_height = cx.layout_size("window").map_or(720.0, |size| size[1]);
        let surface_top = cx.layout("settings-surface").map_or(0.0, |rect| rect[1]);
        let canvas_height = (window_height - surface_top - 6.0).max(0.0);
        let mut canvas_content = col().w_full().h(canvas_height).min_h(0.0);
        let mut tab_height = 0.0;
        if let Some(tabs) = surface_canvas::tab_bar(state, theme)
            .or_else(|| swarm_canvas::tab_bar(state, theme))
            .or_else(|| subagent_canvas::tab_bar(state, theme))
        {
            tab_height = surface_canvas::TAB_BAR_HEIGHT;
            canvas_content = canvas_content.child(tabs);
        }
        canvas_content = canvas_content.child(if state.canvas_surface.active().is_some() {
            surface_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
        } else if state.canvas_swarm.is_some() {
            swarm_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
        } else if state.canvas_subagent.is_some() {
            subagent_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
        } else {
            col()
        });
        settings_surface = settings_surface.child(
            row()
                .key("canvas-panel")
                .w(width + 1.0)
                .h(canvas_height)
                .transition(Transition::offset(width + 1.0, 0.0).combined(Transition::opacity()))
                .child(
                    el().key("canvas-divider")
                        .w(1.0)
                        .h(canvas_height)
                        .fill(color("#2a2a2a")),
                )
                .child(
                    el().key("canvas")
                        .role("region")
                        .label("Canvas")
                        .w(width)
                        .h(canvas_height)
                        .fill(content_background)
                        .child(canvas_content),
                ),
        );
    }
    if state.sidenav_visible {
        settings_surface = settings_surface.child(sidenav_resize_handle(state.sidenav_width));
    }
    body = body.child(settings_surface);
    let mut window = col()
        .key("window")
        .role("window")
        .w_full()
        .h_full()
        .on_window_focus(|state: &mut State, focused, _| state.window_focused = focused);
    if cfg!(target_os = "windows") && !state.native_window_border {
        window = window.padding(1.0).fill(color("#323232"));
    }
    let [background_width, background_height] =
        cx.layout_size("app-surface").unwrap_or([1040.0, 720.0]);
    let header_prefix_width = navigation_header_prefix_width(state, macos_controls_visible);
    let body_prefix_width = navigation_content_offset(state);
    let inverse_corner_x = if macos_controls_visible {
        header_prefix_width
    } else {
        body_prefix_width
    };
    let upper_left_radius = ((background_width * 0.88).hypot(background_height * 0.92)) * 0.43;
    let lower_right_radius = ((background_width * 0.88).hypot(background_height * 0.92)) * 0.48;
    let mut surface = col()
        .key("app-surface")
        .on_layout(|s: &mut State, [_, _, width, _]| s.observe_window_width(width))
        .w_full()
        .grow(1.0)
        .fill(rune::color::hex(palette.chrome).unwrap_or(rune::Color::BLACK))
        .linear_gradient(
            145.0_f32.to_radians(),
            [
                (
                    0.0,
                    rune::color::hex(palette.gradient_middle).unwrap_or(rune::Color::BLACK),
                ),
                (
                    1.0,
                    rune::color::hex(palette.gradient_end).unwrap_or(rune::Color::BLACK),
                ),
            ],
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radial_gradient(
                    [0.88, 0.92],
                    lower_right_radius,
                    [
                        (
                            0.0,
                            rune::color::hex(palette.gradient_middle).unwrap_or(rune::Color::BLACK),
                        ),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radial_gradient(
                    [0.12, 0.08],
                    upper_left_radius,
                    [
                        (
                            0.0,
                            rune::color::hex(palette.gradient_start).unwrap_or(rune::Color::BLACK),
                        ),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        );
    let heat_color = session_heat::window_color(state).and_then(rune::color::hex);
    surface = surface.child(
        el().key("session-heat-background")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radial_gradient(
                [0.5, 0.0],
                background_width.max(background_height) * 0.85,
                [
                    (0.0, heat_color.unwrap_or(Color::TRANSPARENT).alpha(0.88)),
                    (1.0, Color::TRANSPARENT),
                ],
            )
            .opacity(if heat_color.is_some() { 1.0 } else { 0.0 })
            .opacity_motion(rune::Spring::NONE)
            .transition(Transition::none())
            .inert(),
    );
    let surface = surface.child(
        el().key("navigation-shell")
            .pin(
                Some(NAVIGATION_SHELL_INSET),
                Some(NAVIGATION_SHELL_INSET),
                None,
                Some(NAVIGATION_SHELL_INSET),
            )
            .w(navigation_shell_width(state))
            .corners([18.0, 18.0, 0.0, 18.0])
            .continuous_corners()
            .fill(content_background)
            .inert(),
    );
    let surface = if macos_controls_visible && !state.sidenav_visible {
        surface.child(
            el().key("navigation-header-shell")
                .absolute(NAVIGATION_SHELL_INSET, NAVIGATION_SHELL_INSET)
                .size(
                    header_prefix_width - NAVIGATION_SHELL_INSET,
                    NAVIGATION_HEADER_HEIGHT - NAVIGATION_SHELL_INSET,
                )
                .corners([18.0, 18.0, 0.0, 0.0])
                .continuous_corners()
                .fill(content_background)
                .inert(),
        )
    } else {
        surface
    };
    let surface = surface
        .child(
            el().key("navigation-sidenav-inverse-corner")
                .absolute(
                    inverse_corner_x,
                    NAVIGATION_HEADER_HEIGHT - SIDENAV_CORNER_RADIUS,
                )
                .size(SIDENAV_CORNER_RADIUS, SIDENAV_CORNER_RADIUS)
                .radial_gradient(
                    [1.0, 0.0],
                    SIDENAV_CORNER_RADIUS,
                    [
                        (0.0, Color::TRANSPARENT),
                        (0.98, Color::TRANSPARENT),
                        (1.0, content_background),
                    ],
                )
                .inert(),
        )
        .child(header(
            state,
            header_prefix_width,
            window_width,
            macos_controls_visible,
        ))
        .child(body);
    let navigation_border = color(NAVIGATION_DIVIDER_COLOR);
    let flyout = state
        .sidenav_flyout
        .as_ref()
        .filter(|_| !state.sidenav_visible);
    let surface = if state.sidenav_visible {
        surface.child(
            el().key("navigation-sidenav-border")
                .pin(
                    Some(NAVIGATION_SHELL_INSET + NAVIGATION_RAIL_WIDTH),
                    Some(NAVIGATION_HEADER_HEIGHT),
                    None,
                    Some(NAVIGATION_SHELL_INSET + SIDENAV_BOTTOM_GAP),
                )
                .w(state.sidenav_width)
                .corners([SIDENAV_CORNER_RADIUS; 4])
                .continuous_corners()
                .border(1.0, navigation_border)
                .inert(),
        )
    } else if flyout.is_some_and(|flyout| {
        matches!(
            flyout.view,
            PrimaryView::Home
                | PrimaryView::Automations
                | PrimaryView::Tracking
                | PrimaryView::Extensions
                | PrimaryView::Settings
                | PrimaryView::Fleet
        )
    }) {
        surface
    } else {
        surface.child(
            el().key("navigation-rail-divider")
                .pin(
                    Some(body_prefix_width),
                    Some(NAVIGATION_HEADER_HEIGHT + COLLAPSED_DIVIDER_TOP_GAP),
                    None,
                    Some(NAVIGATION_SHELL_INSET + COLLAPSED_DIVIDER_BOTTOM_GAP),
                )
                .w(1.0)
                .fill(navigation_border)
                .inert(),
        )
    };
    window = window.child(if let Some(flyout) = flyout {
        surface.child(sidenav_flyout(state, flyout.view, theme))
    } else {
        surface
    });
    let home_sidenav_visible = (state.sidenav_visible
        && state.primary_view.sidenav() == PrimaryView::Home)
        || flyout.is_some_and(|flyout| flyout.view == PrimaryView::Home);
    if state.quick_chat_open {
        window = window.child(quick_chat::render(state, theme, cx));
    }
    if let Some(tooltip) = rail_tooltip(state, theme) {
        window = window.child(tooltip);
    }
    if let Some(provider) = state.rail_usage_tooltip
        && let Some(usage) = &state.provider_usage[provider.index()]
        && !usage.windows.is_empty()
    {
        window = window.child(provider_usage::tooltip(provider, usage, theme));
    }
    if home_sidenav_visible
        && let Some(tooltip) = home_sidebar::session_tooltip(state, theme)
            .or_else(|| home_sidebar::workspace_tooltip(state, theme))
    {
        window = window.child(tooltip);
    }
    if in_session(state)
        && state.session_sidenav_visible
        && !state.canvas_open
        && let Some(tooltip) = session_sidenav::activity_popup(state, theme)
    {
        window = window.child(tooltip);
    }
    if state.primary_view == PrimaryView::WorkspaceCreation
        && let Some(edit) = state.workspace_draft.basic_dialog
    {
        for layer in workspace_creation::basic_dialog(state, edit, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::WorkspaceCreation
        && let Some(scope) = state.workspace_draft.surface_dialog_scope
    {
        for layer in workspace_creation::surface_dialog(state, scope, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::WorkspaceCreation
        && state.workspace_draft.cancel_dialog_open
    {
        for layer in workspace_creation::cancel_dialog(theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Automations
        && let Some(layers) = automations_view::setup_dialog(state, theme)
    {
        for layer in layers {
            window = window.child(layer);
        }
        if let Some(menu) = automations_view::setup_workspace_menu(state, theme) {
            window = window.child(menu);
        }
        if let Some(menu) = automations_view::setup_model_menu(state, theme) {
            window = window.child(menu);
        }
    }
    if state.primary_view == PrimaryView::Automations
        && let Some(layers) = automations_view::confirmation(state, theme)
    {
        for layer in layers {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace && state.workspace_name_dialog_open {
        for layer in workspace_view::name_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.workspace_removal.id.is_some() {
        for layer in workspace_registration::dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace
        && let Some(scope) = state.workspace_surface_dialog_scope
    {
        for layer in workspace_view::surface_dialog(state, scope, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace
        && state.workspace_surface_delete_index.is_some()
    {
        for layer in workspace_view::surface_delete_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace
        && state.workspace_surface_relationship_target.is_some()
    {
        for layer in workspace_view::relationship_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace
        && state.workspace_tab == workspace_view::WorkspaceTab::Rules
        && state.workspace_rule_dialog_open
    {
        for layer in workspace_view::rule_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Workspace
        && state.workspace_tab == workspace_view::WorkspaceTab::Rules
        && state.workspace_guidance_view == workspace_view::GuidanceView::Rules
        && state.workspace_rule_delete_index.is_some()
    {
        for layer in workspace_view::rule_delete_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if ((state.primary_view == PrimaryView::Workspace
        && state.workspace_tab == workspace_view::WorkspaceTab::Findings)
        || (in_session(state) && findings_view::session_dialog_open(state)))
        && let Some(layers) = findings_view::dialog(state, theme)
    {
        for layer in layers {
            window = window.child(layer);
        }
    }
    if state.archive_session_id.is_some() {
        for layer in home_sidebar::archive_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Settings
        && state.settings_section == SettingsSection::Safety
        && (state.permission_edit_id.is_some() || state.permission_creating)
    {
        for layer in permission_settings::edit_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Extensions && state.plugin_add_dialog_open {
        for layer in extensions_view::add_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Extensions && state.plugin_browse_setup_open {
        for layer in extensions_view::browse_setup_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Extensions && state.plugin_manifest_name.is_some() {
        for layer in extensions_view::manifest_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Extensions && state.feature_details_id.is_some() {
        for layer in extensions_view::feature_details_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.connect_dialog_open {
        for layer in fleet_view::connect_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.add_resource_dialog_open {
        for layer in fleet_view::add_compute_resource_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.editing_vm.is_some() {
        for layer in fleet_view::edit_vm_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.inventory_view.is_editing() {
        for layer in hive_inventory_view::dialog(state, theme) {
            window = window.child(layer);
        }
        if let Some(progress) = hive_inventory_view::render_draft_progress(state, theme, cx) {
            window = window.child(progress);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.import_dialog_open {
        for layer in fleet_view::import_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.details_id.is_some() {
        for layer in fleet_view::details_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet.qr_dialog_open {
        for layer in fleet_view::qr_dialog(state, theme) {
            window = window.child(layer);
        }
    }
    if state.primary_view == PrimaryView::Fleet
        && state.fleet.add_resource_dialog_open
        && state.fleet.resource_type_open
    {
        window = window.child(fleet_view::compute_type_menu(state, theme));
    }
    if state.primary_view == PrimaryView::Fleet
        && state.fleet.add_resource_dialog_open
        && state.fleet.resource_type == fleet_view::ComputeResourceType::HyperV
        && state.fleet.vm_menu_open
    {
        window = window.child(fleet_view::virtual_machine_menu(state, theme));
    }
    if state.primary_view == PrimaryView::WorkspaceCreation
        && state.workspace_draft.import_pending_id.is_some()
    {
        window = window.child(quick_chat::render_import(state, theme, cx));
    }
    if let Some(menu) = state.selection_menu
        && match menu {
            SelectionMenu::WorkspaceMode => {
                state.primary_view == PrimaryView::WorkspaceCreation
                    && matches!(
                        state.workspace_draft.tab,
                        workspace_creation::CreationTab::Foundation
                            | workspace_creation::CreationTab::Import
                    )
                    && state.workspace_draft.import_source
                        != workspace_creation::ImportSource::LocalDirectory
                    && state.workspace_draft.import_pending_id.is_none()
                    && !state.workspace_create_busy
            }
            SelectionMenu::ResearchKit => {
                state.primary_view == PrimaryView::WorkspaceCreation
                    && state.workspace_draft.tab == workspace_creation::CreationTab::Import
                    && state.workspace_draft.import_source
                        == workspace_creation::ImportSource::ResearchKit
                    && state.workspace_draft.import_pending_id.is_none()
            }
            SelectionMenu::SurfaceKind => {
                state.primary_view == PrimaryView::WorkspaceCreation
                    && state.workspace_draft.tab == workspace_creation::CreationTab::Surfaces
            }
            SelectionMenu::WorkspaceSurfaceKind => {
                state.primary_view == PrimaryView::Workspace
                    && state.workspace_tab == workspace_view::WorkspaceTab::Surfaces
                    && state.workspace_surface_dialog_scope.is_some()
            }
            SelectionMenu::SurfaceFilter => {
                state.primary_view == PrimaryView::Workspace && workspace_view::graph_open(state)
            }
            SelectionMenu::FindingsFilter => {
                state.primary_view == PrimaryView::Workspace
                    && state.workspace_tab == workspace_view::WorkspaceTab::Findings
                    && state.workspace_mode()
                        == beale_contracts::workspace_mode::WorkspaceMode::Security
            }
            SelectionMenu::AutomationList => {
                (state.sidenav_visible && state.primary_view == PrimaryView::Automations)
                    || flyout.is_some_and(|flyout| flyout.view == PrimaryView::Automations)
            }
            SelectionMenu::FleetAdd => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::AppServers
            }
            SelectionMenu::ClusterMembers(_) => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::Clusters
                    && state.fleet.inventory_view.is_editing()
            }
            SelectionMenu::Container(_) => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::VirtualMachines
                    && state.fleet.inventory_view.is_editing()
            }
            SelectionMenu::ResearchWorkspace => state.primary_view == PrimaryView::NewResearch,
            SelectionMenu::ResearchWorkspaceHeading | SelectionMenu::ResearchCompute(_) => {
                state.primary_view == PrimaryView::NewResearch && state.active_session.is_none()
            }
            SelectionMenu::ResearchSwarm | SelectionMenu::ResearchPhase => {
                state.primary_view == PrimaryView::NewResearch
                    && state.active_session.is_none()
                    && new_research::swarm_enabled(state)
            }
            SelectionMenu::QuickChatWorkspace => {
                state.quick_chat_open && state.quick_chat_id.is_none() && !state.quick_chat_busy
            }
            SelectionMenu::ColorTheme => state.settings_section == SettingsSection::Appearance,
            SelectionMenu::InterfaceFont | SelectionMenu::TextSize => {
                state.settings_section == SettingsSection::Appearance
                    && state.appearance_tab == AppearanceTab::Typography
            }
            SelectionMenu::PluginWorkspaces { index } => {
                state.primary_view == PrimaryView::Extensions
                    && state.extensions_section == extensions_view::ExtensionSection::Plugins
                    && state
                        .plugins
                        .get(index)
                        .is_some_and(|plugin| plugin.installed)
            }
            SelectionMenu::FeatureWorkspaces { index } => {
                state.primary_view == PrimaryView::Extensions
                    && state.extensions_section == extensions_view::ExtensionSection::Features
                    && state
                        .features
                        .get(index)
                        .is_some_and(|feature| feature.enabled)
            }
            SelectionMenu::ClusterWorkspaces { id } => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::Clusters
                    && hive_inventory_view::cluster_scope(state, id).is_some()
            }
            _ => {
                state.primary_view == PrimaryView::Settings
                    && state.settings_section == SettingsSection::Providers
            }
        }
    {
        if matches!(
            menu,
            SelectionMenu::SurfaceFilter | SelectionMenu::FindingsFilter
        ) {
            let panel = if menu == SelectionMenu::SurfaceFilter {
                workspace_view::surface_filter_menu(state, theme)
            } else {
                findings_view::filter_menu(state, theme)
            };
            window = window.child(panel.modal(true, |s: &mut State| s.selection_menu = None));
        } else {
            let items = selection_menu_items(state, menu);
            if !items.is_empty() {
                let (title, width) = match menu {
                    SelectionMenu::AutomationList => ("Automation list", 170.0),
                    SelectionMenu::FleetAdd => ("Add App Server", 240.0),
                    SelectionMenu::ClusterMembers(field) => (field.label(), 300.0),
                    SelectionMenu::Container(field) => (field.label(), 220.0),
                    SelectionMenu::ResearchKit => ("Research Kit", 170.0),
                    SelectionMenu::WorkspaceMode => ("Workspace Mode", 220.0),
                    SelectionMenu::ResearchWorkspace => ("Workspace", 280.0),
                    SelectionMenu::ResearchWorkspaceHeading => ("Workspace", 280.0),
                    SelectionMenu::ResearchCompute(purpose) => (purpose.label(), 280.0),
                    SelectionMenu::ResearchSwarm => ("Swarm", 220.0),
                    SelectionMenu::ResearchPhase => ("Phase", 240.0),
                    SelectionMenu::QuickChatWorkspace => ("Quick Chat workspace", 280.0),
                    SelectionMenu::SurfaceKind => ("Surface Type", 178.0),
                    SelectionMenu::WorkspaceSurfaceKind => ("Surface Type", 178.0),
                    SelectionMenu::SurfaceFilter => ("Filter surfaces", 190.0),
                    SelectionMenu::FindingsFilter => ("Filter findings", 230.0),
                    SelectionMenu::ColorTheme => ("Theme", 178.0),
                    SelectionMenu::InterfaceFont => ("Interface Font", 178.0),
                    SelectionMenu::TextSize => ("Text Size", 178.0),
                    SelectionMenu::PluginWorkspaces { .. }
                    | SelectionMenu::FeatureWorkspaces { .. }
                    | SelectionMenu::ClusterWorkspaces { .. } => ("Workspaces", 240.0),
                    SelectionMenu::SourcePriority { .. } => ("Source Priority", 178.0),
                    SelectionMenu::Model { .. } => ("Choose model", 380.0),
                };
                let selection_panel = in_place_menu::panel(
                    selection_menu_anchor(menu),
                    in_place_menu::MenuSpec {
                        title,
                        width,
                        item_help: None,
                    },
                    state.menu_cursor.min(items.len() - 1),
                    items,
                    theme,
                    (
                        move |s: &mut State, index| {
                            if s.selection_menu == Some(menu) {
                                s.menu_cursor = index;
                            }
                        },
                        move |s: &mut State, value, tx| {
                            choose_selection_menu_item(s, menu, value, tx);
                        },
                    ),
                );
                let selection_panel = if menu == SelectionMenu::ResearchWorkspace {
                    selection_panel
                        .fill(content_surface_background(&state.appearance))
                        .border(1.0, theme.color("#3a3a3a"))
                } else {
                    selection_panel
                };
                window = window.child(
                    selection_panel
                        .modal(true, move |s: &mut State| {
                            s.selection_menu = None;
                            if matches!(menu, SelectionMenu::AutomationList) {
                                s.close_sidenav_flyout();
                            }
                        })
                        .on_layout_tx(|s: &mut State, _, tx| {
                            if s.menu_reveal_pending {
                                s.menu_reveal_pending = false;
                                tx.scroll_into_view_in(
                                    "selection-menu-scroll",
                                    format!("selection-menu-item-{}", s.menu_cursor),
                                );
                            }
                        }),
                );
            }
        }
    }
    if state.primary_view == PrimaryView::NewResearch
        && state.composer_menu_open
        && new_research::show_composer_model_selector(state)
    {
        window = window.child(new_research::model_menu(state, theme));
    }
    if state.primary_view == PrimaryView::NewResearch && state.session_swarm_limit_open {
        window = window.child(
            new_research::swarm_limit_menu(state, theme).modal(true, |state: &mut State| {
                state.session_swarm_limit_open = false
            }),
        );
    }
    if state.primary_view == PrimaryView::NewResearch && state.new_research_capacity_open {
        window = window.child(new_research::draft_capacity_menu(state, theme).modal(
            true,
            |state: &mut State| {
                state.new_research_capacity_open = false;
            },
        ));
    }
    if state.primary_view == PrimaryView::NewResearch && state.new_research_time_left_open {
        window = window.child(new_research::draft_time_left_menu(state, theme).modal(
            true,
            |state: &mut State| {
                state.new_research_time_left_open = false;
            },
        ));
    }
    if in_session(state)
        && state.session_sidenav_visible
        && !state.canvas_open
        && !state.session_insights_open
        && let Some(menu) = state.session_usage_menu
    {
        window = window.child(session_sidenav::popup(state, menu, theme));
    }
    if in_session(state)
        && state.session_swarm_graph_open
        && !state.canvas_open
        && !state.session_insights_open
        && let Some(menu) = session_sidenav::execution_popup(state, theme)
    {
        window = window.child(menu);
    }
    if state.primary_view == PrimaryView::Settings
        && state.color_picker.is_some()
        && state.settings_section == SettingsSection::Appearance
        && state.appearance_tab == AppearanceTab::Colors
    {
        window = window.child(color_picker_menu(state));
    }
    if in_session(state) && state.session_insights_open {
        for item in session_insights::dialog(state, theme, window_width) {
            window = window.child(item);
        }
    }
    if in_session(state) && state.orchestrator_activity.history_open {
        for item in session_sidenav::history_dialog(state, theme, window_height) {
            window = window.child(item);
        }
    }
    if state.header_quick_access_open {
        window = window.child(research_header::quick_access_menu(state, theme));
        if let Some(history) = research_header::quick_access_history_menu(state, theme) {
            window = window.child(history);
        }
    }
    window
}

#[cfg(test)]
#[test]
fn settings_and_workspace_navigation_preserve_keyed_identity() {
    use rune::{Env, Runtime};
    let mut runtime = Runtime::new(
        visual_preview::fixture("providers"),
        view,
        (1440.0, 1000.0),
        Env::new(true, 1.0),
    );
    runtime.enable_key_warnings();
    runtime.frame(0.0);
    for location in [
        ViewLocation::Appearance(AppearanceTab::Colors),
        ViewLocation::Appearance(AppearanceTab::Typography),
        ViewLocation::Safety(permission_settings::PermissionTab::AutoReview),
        ViewLocation::Providers(Provider::OpenAi),
        ViewLocation::WorkspaceCreation(workspace_creation::CreationTab::Import),
        ViewLocation::WorkspaceCreation(workspace_creation::CreationTab::Foundation),
        ViewLocation::WorkspaceCreation(workspace_creation::CreationTab::Rules),
        ViewLocation::Providers(Provider::Anthropic),
    ] {
        runtime.update(|state, _| state.navigate_to(location));
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime.key_warnings().unwrap().is_empty(),
            "{location:?}: {:?}",
            runtime.key_warnings()
        );
    }
}

#[cfg(test)]
#[test]
fn desktop_editors_expose_accessible_names() {
    use rune::{A11yAuditRule, Env, Runtime};
    for variant in [
        "providers",
        "api-key",
        "appearance",
        "typography",
        "workspace",
        "rules",
        "workspace-name",
        "workspace-rule",
        "surface-add",
        "relationship",
        "custom-editor",
        "fleet-connect",
        "fleet-import",
        "plugin-add",
        "safety-rule",
        "finding-create",
        "automations-schedule",
        "automations-listener",
        "session-question-other",
        "research",
    ] {
        let mut runtime = Runtime::new(
            visual_preview::fixture(variant),
            view,
            (1440.0, 1000.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let unnamed: Vec<_> = runtime
            .a11y_audit()
            .into_iter()
            .filter(|issue| {
                issue.rule == A11yAuditRule::UnnamedControl && issue.role.contains("input")
            })
            .collect();
        assert!(unnamed.is_empty(), "{variant}: {unnamed:?}");
    }
    for tab in [
        workspace_creation::CreationTab::Import,
        workspace_creation::CreationTab::Foundation,
        workspace_creation::CreationTab::Rules,
    ] {
        let mut state = visual_preview::fixture("home");
        state.primary_view = PrimaryView::WorkspaceCreation;
        state.workspace_draft.tab = tab;
        state.workspace_draft.import_source = workspace_creation::ImportSource::CustomInstructions;
        let mut runtime = Runtime::new(state, view, (1440.0, 1000.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let unnamed: Vec<_> = runtime
            .a11y_audit()
            .into_iter()
            .filter(|issue| {
                issue.rule == A11yAuditRule::UnnamedControl && issue.role.contains("input")
            })
            .collect();
        assert!(unnamed.is_empty(), "{tab:?}: {unnamed:?}");
        for edit in [
            workspace_creation::BasicEdit::Name,
            workspace_creation::BasicEdit::Directory,
        ] {
            runtime.update(|state, _| state.workspace_draft.basic_dialog = Some(edit));
            runtime.frame(1.0 / 60.0);
            let unnamed: Vec<_> = runtime
                .a11y_audit()
                .into_iter()
                .filter(|issue| {
                    issue.rule == A11yAuditRule::UnnamedControl && issue.role.contains("input")
                })
                .collect();
            assert!(unnamed.is_empty(), "{tab:?} dialog: {unnamed:?}");
        }
    }
}

#[cfg(test)]
#[test]
fn provider_model_save_can_complete_after_home_navigation() {
    use rune::{Env, Runtime};

    let mut state = visual_preview::fixture("providers");
    state.selected = Provider::OpenAi;
    state.auth_status[Provider::OpenAi.index()].subscription = true;
    state.auth_status[Provider::OpenAi.index()].api_key = false;
    let index = catalog_index(Provider::OpenAi, AuthMethod::Subscription);
    state.model_catalogs[index] = Some(ModelCatalog {
        models: (0..24)
            .map(|i| provider_models::ModelEntry {
                id: format!("example-model-{i}"),
                name: format!("Example research model {i}"),
            })
            .collect(),
        lead: "example-model-0".into(),
        small: "example-model-1".into(),
    });
    let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.5));
    runtime.set_paint_keep_copies(true);
    runtime.frame(0.0);
    runtime.update(|state, _| {
        state.selection_menu = Some(SelectionMenu::Model {
            provider: Provider::OpenAi,
            method: AuthMethod::Subscription,
            role: ModelRole::Lead,
        });
    });
    runtime.frame(1.0 / 60.0);
    runtime.update(|state, _| {
        state.selection_menu = None;
        state.model_saving = true;
    });
    runtime.frame(1.0 / 60.0);
    let (x, y) = runtime.find("nav-home").unwrap();
    runtime.pointer_move(x, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
    assert_eq!(runtime.state.primary_view, PrimaryView::Home);

    // The app-server reply may arrive after the provider page has unmounted.
    runtime.update(|state, _| {
        state.model_saving = false;
        state.model_catalogs[index].as_mut().unwrap().lead = "example-model-2".into();
    });
    runtime.frame_after_gap(5.0);
    runtime.rest();
    runtime.frame(1.0 / 60.0);
    assert_eq!(runtime.state.primary_view, PrimaryView::Home);
    assert_eq!(
        runtime.state.model_catalogs[index].as_ref().unwrap().lead,
        "example-model-2"
    );
    assert!(runtime.find("home-overview").is_some());
}

#[cfg(test)]
mod render_tests;

fn desktop_app(spec: AppSpec<State>) -> rune::App<State> {
    // Retained popup layers can need shader-backed clipping after an isolation-only
    // frame. Register those effects before the first frame, including late flyouts.
    rune::App::new(spec)
        .prewarm_effects(rune::PrewarmEffects::ISOLATION | rune::PrewarmEffects::MASK)
        .chrome(rune::Chrome {
            drag_regions: true,
            traffic_lights: if cfg!(target_os = "macos") {
                Some(MACOS_TRAFFIC_LIGHT_ORIGIN)
            } else {
                None
            },
            ..rune::Chrome::DEFAULT
        })
}

fn main() -> std::process::ExitCode {
    let log_path = match beale_host_log::init("desktop") {
        Ok(path) => path,
        Err(error) => {
            beale_host_log::error!("desktop logging could not start: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    beale_host_log::info!("desktop starting; log file: {}", log_path.display());
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args == ["--check-connection"] {
        return connection::check_cli();
    }
    if args == ["--provider-status"] {
        return provider_auth::check_cli();
    }
    #[cfg(target_os = "macos")]
    if let Err(error) = rune::set_app_icon(include_bytes!("../assets/app-icon.png")) {
        beale_host_log::error!("Beale app icon could not be loaded: {error}");
    }
    #[cfg(target_os = "macos")]
    macos_status::set_process_name();
    let font_spec = desktop_fonts::v1_font_spec();
    let saved_font = visual_preview::initial_state().appearance.interface_font;
    let spec = AppSpec {
        scenes: &[
            ("home", |s: &mut State| s.primary_view = PrimaryView::Home),
            ("workspace-creation", |s: &mut State| {
                s.primary_view = PrimaryView::WorkspaceCreation;
            }),
            ("xai", |s: &mut State| s.selected = Provider::Xai),
            ("appearance-dark", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance.theme = AppearanceTheme::Dark;
                s.sync_color_edits();
            }),
            ("appearance-light", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance.theme = AppearanceTheme::Light;
                s.sync_color_edits();
            }),
            ("appearance-narrow-nav", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.sidenav_width = 420.0;
                s.appearance.theme = AppearanceTheme::Light;
                s.sync_color_edits();
            }),
            ("appearance-narrow-nav-large", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.sidenav_width = SIDENAV_MAX_WIDTH;
                s.appearance.theme = AppearanceTheme::Light;
                s.appearance.text_size = TextSize::Large;
                s.sync_color_edits();
            }),
            ("appearance-custom-heat", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.sidenav_width = SIDENAV_MAX_WIDTH;
                s.appearance.theme = AppearanceTheme::Light;
                s.appearance.text_size = TextSize::Large;
                s.appearance.set_heat_color(
                    AppearanceTheme::Light,
                    HeatLevel::Low,
                    Some("#123456".to_owned()),
                );
                s.appearance.set_heat_color(
                    AppearanceTheme::Light,
                    HeatLevel::High,
                    Some("#654321".to_owned()),
                );
                s.appearance.set_palette_color(
                    AppearanceTheme::Light,
                    PaletteColor::Panel,
                    Some("#f7fafc".to_owned()),
                );
                s.appearance.set_palette_color(
                    AppearanceTheme::Light,
                    PaletteColor::Sidebar,
                    Some("#e6edf2".to_owned()),
                );
                s.sync_color_edits();
            }),
            ("appearance-picker", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.sidenav_width = SIDENAV_MAX_WIDTH;
                s.appearance.theme = AppearanceTheme::Light;
                s.appearance.text_size = TextSize::Large;
                s.sync_color_edits();
                toggle_color_picker(s, ColorTarget::Heat(HeatLevel::Low));
            }),
            ("appearance-cream", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance.theme = AppearanceTheme::Cream;
                s.sync_color_edits();
            }),
            ("appearance-midnight", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance.theme = AppearanceTheme::Midnight;
                s.sync_color_edits();
            }),
            ("appearance-text", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance_tab = AppearanceTab::Typography;
            }),
            ("appearance-text-large", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance_tab = AppearanceTab::Typography;
                s.appearance.text_size = TextSize::Large;
            }),
            ("appearance-text-extra-large", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance_tab = AppearanceTab::Typography;
                s.sidenav_width = SIDENAV_MAX_WIDTH;
                s.appearance.text_size = TextSize::ExtraLarge;
            }),
            ("appearance-text-light", |s: &mut State| {
                s.primary_view = PrimaryView::Settings;
                s.settings_section = SettingsSection::Appearance;
                s.appearance_tab = AppearanceTab::Typography;
                s.sidenav_width = SIDENAV_MAX_WIDTH;
                s.appearance.theme = AppearanceTheme::Light;
                s.appearance.text_size = TextSize::Large;
            }),
            ("providers-light", |s: &mut State| {
                s.appearance.theme = AppearanceTheme::Light
            }),
            ("providers-large", |s: &mut State| {
                s.appearance.text_size = TextSize::Large;
            }),
        ],
        min_size: Some((840.0, 600.0)),
        fonts: font_spec.fonts,
        families: desktop_fonts::families(saved_font),
        poll: Some(poll_app),
        on_key: Some(selection_menu_key),
        ..AppSpec::new(
            "Beale",
            (1040.0, 720.0),
            visual_preview::initial_state,
            view,
        )
    };
    let app = desktop_app(spec);
    #[cfg(target_os = "macos")]
    let app = app.on_window(|_| macos_status::install());
    #[cfg(target_os = "windows")]
    let app = app
        .on_close(|_, _| with_windows_window(window_state::save_now))
        .window_options(rune::WindowOptions::default().borderless(true))
        .on_window(|window| {
            let slot = MAIN_WINDOW.get_or_init(|| std::sync::Mutex::new(None));
            if let Ok(mut current) = slot.lock() {
                *current = Some(window.clone());
            }
            let appearance = State::load_appearance().appearance;
            let native_border = windows_frame::configure(window, &appearance);
            window_state::restore_and_track(window);
            if let Some(handle) = AUTH_HANDLE.get() {
                handle.update(move |state, _| state.native_window_border = native_border);
            }
        });
    if visual_preview::enabled() {
        app.run();
        return std::process::ExitCode::SUCCESS;
    }
    let handle = app.handle();
    let _ = AUTH_HANDLE.set(handle.clone());
    std::thread::spawn(move || {
        let Ok(addr) = connection::configured_addr() else {
            beale_host_log::error!("app-server address is invalid");
            handle.update(|state, _| state.connection = ConnectionStatus::InvalidAddress);
            return;
        };
        let Ok(client) = connection::http_client() else {
            beale_host_log::error!("app-server HTTP client could not start");
            handle.update(|state, _| state.connection = ConnectionStatus::Offline);
            return;
        };
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            beale_host_log::error!("desktop connection runtime could not start");
            handle.update(|state, _| state.connection = ConnectionStatus::Offline);
            return;
        };
        let mut workspace_poll = 0_u8;
        let mut usage_refresh_at = Instant::now() - Duration::from_secs(20 * 60);
        let mut previous_subscriptions = [false; 2];
        let mut usage_generation = 0_u64;
        let mut previous_status = ConnectionStatus::Connecting;
        loop {
            let status = runtime.block_on(connection::probe(&client, addr));
            if status != previous_status {
                beale_host_log::info!("app-server connection: {}", status.label());
                previous_status = status.clone();
            }
            let poll_archive =
                workspace_poll == 0 && matches!(status, ConnectionStatus::Connected { .. });
            let workspace_result =
                if workspace_poll == 0 && matches!(status, ConnectionStatus::Connected { .. }) {
                    let workspace_client = workspaces::client();
                    Some(match workspace_client {
                        Ok(workspace_client) => {
                            runtime.block_on(workspaces::list(&workspace_client, addr))
                        }
                        Err(error) => Err(error),
                    })
                } else {
                    None
                };
            let session_result = if workspace_poll == 0
                && matches!(status, ConnectionStatus::Connected { .. })
            {
                Some(match sessions::client() {
                    Ok(session_client) => runtime.block_on(sessions::list(&session_client, addr)),
                    Err(error) => Err(error),
                })
            } else {
                None
            };

            let custom_result =
                if workspace_poll == 0 && matches!(status, ConnectionStatus::Connected { .. }) {
                    Some(runtime.block_on(provider_custom::list(&client, addr)))
                } else {
                    None
                };
            workspace_poll = (workspace_poll + 1) % 5;
            let auth_result = if matches!(status, ConnectionStatus::Connected { .. }) {
                runtime.block_on(provider_auth::status(&client, addr)).ok()
            } else {
                None
            };
            let auth_loaded = auth_result.is_some();
            let auth_snapshot = auth_result.unwrap_or_default();
            let auth_status = auth_snapshot.providers;
            let subscriptions = [auth_status[0].subscription, auth_status[1].subscription];
            if matches!(status, ConnectionStatus::Connected { .. })
                && (usage_refresh_at.elapsed() >= Duration::from_secs(20 * 60)
                    || subscriptions != previous_subscriptions)
            {
                let refresh = subscriptions != previous_subscriptions;
                usage_refresh_at = Instant::now();
                previous_subscriptions = subscriptions;
                usage_generation = usage_generation.wrapping_add(1);
                let generation = usage_generation;
                handle.update(move |state, _| state.usage_generation = generation);
                let usage_handle = handle.clone();
                let usage_client = client.clone();
                std::thread::spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    let result =
                        runtime.block_on(provider_usage::fetch(&usage_client, addr, refresh));
                    if let Ok(usage) = result {
                        usage_handle.update_if(move |state, _| {
                            if state.usage_generation != generation || state.provider_usage == usage
                            {
                                return false;
                            }
                            state.provider_usage = usage;
                            true
                        });
                    }
                });
            }
            let lead_provider = auth_snapshot.lead.and_then(Provider::from_id);
            let lead_custom_provider_id = auth_snapshot.lead_custom_provider_id;
            let daybreak_mode = auth_loaded.then_some(auth_snapshot.daybreak_mode);
            let daybreak_modes = auth_loaded.then_some(auth_snapshot.daybreak_modes);
            if let Some(result) = workspace_result {
                handle.update_if(move |state, _| state.apply_workspace_list(result));
            }
            if let Some(Ok(summaries)) = session_result {
                handle.update_if(move |state, _| {
                    let summaries: Vec<_> = summaries
                        .into_iter()
                        .filter(|session| {
                            !state
                                .workspace_removal
                                .pending_ids
                                .contains(&session.workspace_id)
                        })
                        .collect();
                    if state.session_summaries == summaries {
                        false
                    } else {
                        state.session_summaries = summaries;
                        state.check_open_workspace_tab();
                        true
                    }
                });
            }

            if let Some(Ok(providers)) = custom_result {
                handle.update_if(move |state, _| {
                    if state.custom_providers == providers {
                        false
                    } else {
                        state.custom_providers = providers;
                        true
                    }
                });
            }
            handle.update_if(move |state, _| {
                if state.connection == status
                    && state.auth_status == auth_status
                    && state.auth_loaded == auth_loaded
                    && state.lead_provider == lead_provider
                    && state.lead_custom_provider_id == lead_custom_provider_id
                    && daybreak_mode
                        .is_none_or(|mode| state.daybreak_saving || state.daybreak_mode == mode)
                    && daybreak_modes
                        .is_none_or(|modes| state.daybreak_saving || state.daybreak_modes == modes)
                {
                    false
                } else {
                    let previous = state.auth_status.clone();
                    let previous_lead = state.lead_provider;
                    let was_connected =
                        matches!(state.connection, ConnectionStatus::Connected { .. });
                    state.connection = status;
                    if !was_connected
                        && matches!(state.connection, ConnectionStatus::Connected { .. })
                        && state.primary_view == PrimaryView::Settings
                        && state.settings_section == SettingsSection::Archive
                    {
                        start_archive_load(state);
                    }
                    state.auth_status = auth_status;
                    state.auth_loaded = auth_loaded;
                    state.lead_provider = lead_provider;
                    state.lead_custom_provider_id = lead_custom_provider_id;
                    if let Some(mode) = daybreak_mode
                        && !state.daybreak_saving
                    {
                        state.daybreak_mode = mode;
                    }
                    if let Some(modes) = daybreak_modes
                        && !state.daybreak_saving
                    {
                        state.daybreak_modes = modes;
                    }
                    if !auth_loaded
                        || (state.lead_provider != Some(Provider::Custom)
                            && state
                                .auth_status
                                .iter()
                                .all(|item| !item.subscription && !item.api_key))
                    {
                        state.selection_menu = None;
                    }
                    if previous_lead != lead_provider {
                        state.lead_error.clear();
                    }
                    for provider in Provider::ALL {
                        for method in [AuthMethod::Subscription, AuthMethod::ApiKey] {
                            let index = catalog_index(provider, method);
                            let old = if method == AuthMethod::Subscription {
                                previous[provider.index()].subscription
                            } else {
                                previous[provider.index()].api_key
                            };
                            let current = if method == AuthMethod::Subscription {
                                state.auth_status[provider.index()].subscription
                            } else {
                                state.auth_status[provider.index()].api_key
                            };
                            if old != current || !auth_loaded {
                                state.model_catalogs[index] = None;
                                state.model_loading[index] = false;
                                state.model_errors[index].clear();
                            }
                            if auth_loaded
                                && active_model_method(&state.auth_status[provider.index()], method)
                                && state.model_catalogs[index].is_none()
                                && !state.model_loading[index]
                                && state.model_errors[index].is_empty()
                            {
                                start_model_list(state, provider, method);
                            }
                        }
                        if previous[provider.index()].subscription
                            != state.auth_status[provider.index()].subscription
                            || previous[provider.index()].api_key
                                != state.auth_status[provider.index()].api_key
                        {
                            state.source_errors[provider.index()].clear();
                        }
                        if state.selection_menu == Some(SelectionMenu::SourcePriority { provider })
                            && (!state.auth_status[provider.index()].subscription
                                || !state.auth_status[provider.index()].api_key)
                        {
                            state.selection_menu = None;
                        }
                    }
                    if state.auth_status[state.selected.index()].subscription
                        && !state.auth_status[state.selected.index()].in_progress
                    {
                        state.sign_in_prompt = None;
                    }
                    true
                }
            });
            handle.update(|state, _| {
                if in_session(state) {
                    session_questions::start_load(state);
                    session_coverage::start_load(state);
                    session_sidenav::start_execution_load(state);
                    swarm_graph::start_board_load(state);
                    session_sidenav::start_activity_load(state);
                }
                if state.primary_view == PrimaryView::Workspace
                    && state.workspace_tab == workspace_view::WorkspaceTab::Surfaces
                    && let Some(id) = state.workspace_id
                    && extensions_view::surfaces_enabled(state, &id.to_string())
                {
                    surface_activity::start_load(state, id);
                }
            });
            if poll_archive {
                handle.update(|state, _| {
                    extensions_view::start_feature_load(state);
                    extensions_view::start_research_kit_load(state);
                    fleet_view::poll_status(state);
                    if state.primary_view == PrimaryView::Settings
                        && state.settings_section == SettingsSection::Archive
                    {
                        start_archive_load(state);
                    }
                    if state.primary_view == PrimaryView::Extensions {
                        extensions_view::start_load(state);
                    }
                    if state.primary_view == PrimaryView::Fleet {
                        fleet_view::start_load(state);
                    }
                    if state.primary_view == PrimaryView::Automations {
                        automations_view::start_load(state);
                    }
                    if state.primary_view == PrimaryView::Tracking {
                        tracking_view::start_load(state);
                    }
                    if state.primary_view == PrimaryView::Workspace
                        && state.workspace_tab == workspace_view::WorkspaceTab::Findings
                        && !state.workspace_findings.loading
                        && let Some(id) = state.workspace_id
                        && extensions_view::findings_enabled(state, &id.to_string())
                    {
                        findings_view::start_load(state, id);
                    }
                });
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    app.run();
    beale_host_log::info!("desktop stopped");
    std::process::ExitCode::SUCCESS
}
