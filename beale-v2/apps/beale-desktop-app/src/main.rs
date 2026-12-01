use crate::design::FadeText;
use rune::tok::TextStyle;
use rune::{
    Align, AppSpec, Color, Cursor, Cx, Drag, El, Icon, Key, KeyEvent, Phase, ScrollSpec, Side,
    TextEdit, Transition, Tx, col, el, icon, row, text, text_input,
};
use std::collections::HashMap;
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
mod grid_background;
mod home_sidebar;
mod home_view;
mod icons;
mod in_place_menu;
mod input_history;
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
mod runbook_canvas;
mod session_insights;
mod session_sidenav;
mod sessions;
mod settings_scroll;
mod subagent_canvas;
mod surface_canvas;
mod swarm_controls;
mod token_charts;
mod tracking_data;
mod tracking_view;
mod visual_preview;
mod workspace_creation;
mod workspace_logo;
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
    UpdateWorkspaceFoundationRequest, UpdateWorkspaceRulesRequest, UpdateWorkspaceSurfacesRequest,
    WorkspaceDetails, WorkspaceFoundation, WorkspaceRules, WorkspaceSummary, WorkspaceSurface,
    WorkspaceSurfaceInput, WorkspaceSurfaces,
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
    GoalMode,
    SessionSwarm,
    Repeat,
    ResearchWorkspace,
    ResearchWorkspaceHeading,
    QuickChatWorkspace,
    HomeCollection,
    AutomationList,
    FleetAdd,
    ResearchKit,
    SurfaceFilter,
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
    VirtualMachineWorkspaces {
        index: usize,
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

const DAYBREAK_ROWS: [DaybreakRowSpec; 2] = [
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
const MACOS_TRAFFIC_LIGHT_ORIGIN: (f32, f32) = (15.0, 18.0);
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
const CONTENT_SURFACE_COLOR: &str = "#0d0d0d";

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
    primary_view: PrimaryView,
    automations: automations_view::AutomationState,
    tracking: tracking_view::TrackingState,
    home_collection: home_sidebar::HomeCollection,
    expanded_session_workspaces: std::collections::HashSet<String>,
    new_research_prompt: TextEdit,
    session_input_history: input_history::InputHistory,
    new_research_workspace_id: Option<String>,
    research_workspace_view: Option<(uuid::Uuid, workspace_view::WorkspaceTab)>,
    new_research_model: Option<new_research::ModelSelection>,
    new_research_effort: new_research::Effort,
    new_research_repeat: new_research::RepeatPreset,
    new_research_goal_mode: bool,
    new_research_goal_max_turns: TextEdit,
    new_research_goal_max_duration_minutes: TextEdit,
    new_research_swarm_id: String,
    swarm_controls: swarm_controls::Controls,
    custom_swarm_templates: Vec<beale_contracts::v1::SwarmTemplate>,
    new_research_swarm_models: HashMap<beale_swarms::ProfileId, Vec<new_research::ModelSelection>>,
    swarm_models_group: Option<bool>,
    swarm_editor: Option<new_research::SwarmEditor>,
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
    session_submission: Option<sessions::SubmissionControl>,
    session_stopping: bool,
    /// A background re-read of a running Swarm scan is in flight.
    swarm_refreshing: bool,
    /// The scan whose End scan request is in flight.
    swarm_ending: Option<String>,
    session_error: String,
    session_pending_prompt: Option<String>,
    session_pending_role: String,
    /// A message sent to a running Swarm, restored to the composer if the
    /// host does not accept it.
    session_queued_prompt: Option<String>,
    session_pending_turn: u64,
    session_stream_turn: u64,
    session_generation: u64,
    session_live_events: Vec<SessionStreamEvent>,
    session_agent_role: String,
    session_agent_tab_manual: bool,
    hovered_header_tab: Option<String>,
    session_elapsed_ms: u64,
    session_turn_started: Option<Instant>,
    session_agent_started_at: std::collections::HashMap<String, Instant>,
    session_sidenav_visible: bool,
    session_sidenav_triggered: bool,
    session_usage_menu: Option<session_sidenav::UsageMenu>,
    session_insights_open: bool,
    session_insights_filter: tracking_data::AgentFilter,
    session_usage_row_hovered: Option<session_sidenav::UsageMenu>,
    session_usage_popup_hovered: bool,
    session_usage_snapshot_index: usize,
    session_runbook_expanded: [bool; 3],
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
    workspace_create_busy: bool,
    workspace_create_error: String,
    workspace_id: Option<uuid::Uuid>,
    workspace_tab: workspace_view::WorkspaceTab,
    workspace_guidance_view: workspace_view::GuidanceView,
    workspace_details: Option<WorkspaceDetails>,
    workspace_details_loading: bool,
    workspace_details_error: String,
    workspace_findings: findings_view::FindingsBoard,
    workspace_details_generation: u64,
    workspace_foundation_revision: u64,
    workspace_surfaces_revision: u64,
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
    workspace_surface_kind: workspace_creation::SurfaceKind,
    workspace_surface_value: TextEdit,
    workspace_surface_type_id: TextEdit,
    workspace_surface_name: TextEdit,
    workspace_surface_locator_kind: TextEdit,
    workspace_surface_locator_value: TextEdit,
    workspace_surface_description: TextEdit,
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
    feature_details_loading: bool,
    feature_details_error: String,
    feature_details_generation: u64,
    plugin_add_dialog_open: bool,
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
    daybreak_saving: bool,
    daybreak_error: String,
    model_catalogs: [Option<ModelCatalog>; 10],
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
    canvas_runbook: runbook_canvas::CanvasRunbookState,
    canvas_subagent: Option<subagent_canvas::SubagentCanvas>,
    canvas_scroll: SettingsScroll,
    canvas_surface_scroll: SettingsScroll,
    home_scroll: SettingsScroll,
    sidenav_scrolls: SidenavScrolls,
    settings_scroll: SettingsScroll,
    workspace_scroll: SettingsScroll,
    workspace_surface_graph_scroll: SettingsScroll,
    findings_lane_scrolls: [SettingsScroll; 4],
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
            primary_view: PrimaryView::Settings,
            automations: automations_view::AutomationState::default(),
            tracking: tracking_view::TrackingState::default(),
            home_collection: home_sidebar::HomeCollection::default(),
            expanded_session_workspaces: std::collections::HashSet::new(),
            new_research_prompt: TextEdit::new(""),
            session_input_history: input_history::InputHistory::default(),
            new_research_workspace_id: None,
            research_workspace_view: None,
            new_research_model: None,
            new_research_effort: new_research::Effort::default(),
            new_research_repeat: new_research::RepeatPreset::default(),
            new_research_goal_mode: false,
            new_research_goal_max_turns: TextEdit::new(""),
            new_research_goal_max_duration_minutes: TextEdit::new(""),
            new_research_swarm_id: beale_swarms::BASIC_ID.to_owned(),
            swarm_controls: Default::default(),
            custom_swarm_templates: Vec::new(),
            new_research_swarm_models: HashMap::new(),
            swarm_models_group: None,
            swarm_editor: None,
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
            session_submission: None,
            session_stopping: false,
            swarm_refreshing: false,
            swarm_ending: None,
            session_error: String::new(),
            session_pending_prompt: None,
            session_pending_role: String::new(),
            session_queued_prompt: None,
            session_pending_turn: 0,
            session_stream_turn: 0,
            session_generation: 0,
            session_live_events: Vec::new(),
            session_agent_role: "main".to_owned(),
            session_agent_tab_manual: false,
            hovered_header_tab: None,
            session_elapsed_ms: 0,
            session_turn_started: None,
            session_agent_started_at: std::collections::HashMap::new(),
            session_sidenav_visible: false,
            session_sidenav_triggered: false,
            session_usage_menu: None,
            session_insights_open: false,
            session_insights_filter: tracking_data::AgentFilter::All,
            session_usage_row_hovered: None,
            session_usage_popup_hovered: false,
            session_usage_snapshot_index: 0,
            session_runbook_expanded: [false; 3],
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
            workspace_create_busy: false,
            workspace_create_error: String::new(),
            workspace_id: None,
            workspace_tab: workspace_view::WorkspaceTab::default(),
            workspace_guidance_view: workspace_view::GuidanceView::default(),
            workspace_details: None,
            workspace_details_loading: false,
            workspace_details_error: String::new(),
            workspace_findings: findings_view::FindingsBoard::default(),
            workspace_details_generation: 0,
            workspace_foundation_revision: 0,
            workspace_surfaces_revision: 0,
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
            workspace_surface_kind: workspace_creation::SurfaceKind::default(),
            workspace_surface_value: TextEdit::new(""),
            workspace_surface_type_id: TextEdit::new(""),
            workspace_surface_name: TextEdit::new(""),
            workspace_surface_locator_kind: TextEdit::new("freeform"),
            workspace_surface_locator_value: TextEdit::new(""),
            workspace_surface_description: TextEdit::new(""),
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
            feature_details_loading: false,
            feature_details_error: String::new(),
            feature_details_generation: 0,
            plugin_add_dialog_open: false,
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
            daybreak_saving: false,
            daybreak_error: String::new(),
            model_catalogs: std::array::from_fn(|_| None),
            model_loading: [false; 10],
            model_errors: std::array::from_fn(|_| String::new()),
            model_saving: false,
            selection_menu: None,
            menu_cursor: 0,
            menu_reveal_pending: false,
            rail_tooltip: None,
            sidenav_flyout: None,
            rail_usage_tooltip: None,
            sidenav_visible: true,
            sidenav_auto_collapsed: false,
            window_narrow: false,
            sidenav_width: SIDENAV_DEFAULT_WIDTH,
            canvas_open: false,
            canvas_runbook: runbook_canvas::CanvasRunbookState::default(),
            canvas_subagent: None,
            canvas_scroll: SettingsScroll::for_key("canvas-runbook-scroll"),
            canvas_surface_scroll: SettingsScroll::for_key("surface-canvas-scroll"),
            home_scroll: SettingsScroll::for_key("home-overview"),
            sidenav_scrolls: SidenavScrolls::default(),
            settings_scroll: SettingsScroll::default(),
            workspace_scroll: SettingsScroll::for_key("workspace-scroll"),
            workspace_surface_graph_scroll: SettingsScroll::for_key(
                "workspace-surface-network-scroll",
            ),
            findings_lane_scrolls: findings_view::lane_scrolls(),
        }
    }
}

impl State {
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
            && matches!(
                self.selection_menu,
                Some(SelectionMenu::HomeCollection | SelectionMenu::AutomationList)
            )
        {
            self.selection_menu = None;
        }
    }

    fn close_unhovered_sidenav_flyout(&mut self) {
        if !matches!(
            self.selection_menu,
            Some(SelectionMenu::HomeCollection | SelectionMenu::AutomationList)
        ) && self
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
        }
        state.sync_color_edits();
        state
    }

    fn view_location(&self) -> ViewLocation {
        if self.primary_view == PrimaryView::Home {
            return ViewLocation::Home;
        }
        if self.primary_view == PrimaryView::NewResearch {
            return ViewLocation::NewResearch;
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

    fn apply_view_location(&mut self, location: ViewLocation) {
        self.close_sidenav_flyout();
        self.session_insights_open = false;
        let mut load_workspace = None;
        match location {
            ViewLocation::Home => self.primary_view = PrimaryView::Home,
            ViewLocation::Automations => {
                self.primary_view = PrimaryView::Automations;
                self.automations.loaded = false;
            }
            ViewLocation::Tracking => self.primary_view = PrimaryView::Tracking,
            ViewLocation::NewResearch => {
                if self.primary_view == PrimaryView::Workspace {
                    self.research_workspace_view =
                        self.workspace_id.map(|id| (id, self.workspace_tab));
                }
                self.primary_view = PrimaryView::NewResearch;
                self.research_workspace_view = research_header::workspace(self);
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
                        self.canvas_open =
                            self.canvas_runbook.has_views() || self.canvas_subagent.is_some();
                    }
                    self.canvas_surface.clear();
                    self.workspace_surface_selected = None;
                    self.workspace_id = Some(id);
                    self.workspace_details = None;
                    self.workspace_findings.reset();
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
                self.primary_view = PrimaryView::Settings;
                self.settings_section = SettingsSection::Providers;
                self.selected = provider;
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
        self.plugin_add_dialog_open = false;
        self.plugin_source_edit.clear();
        self.plugin_manifest_name = None;
        self.plugin_manifest_text.clear();
        self.plugin_manifest_tool_names.clear();
        self.plugin_manifest_loading = false;
        self.plugin_manifest_error.clear();
        self.plugin_manifest_generation = self.plugin_manifest_generation.wrapping_add(1);
        self.feature_details_id = None;
        self.feature_details = None;
        self.feature_details_loading = false;
        self.feature_details_error.clear();
        self.feature_details_generation = self.feature_details_generation.wrapping_add(1);
        self.selection_menu = None;
        self.composer_menu_open = false;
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
        self.workspace_name_dialog_open = false;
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
        self.canvas_subagent = None;
        self.session_input_history.reset();
        self.clear_tool_detail();
        self.session_live_events.clear();
        self.session_agent_role = "main".to_owned();
        self.session_agent_tab_manual = false;
        self.session_elapsed_ms = 0;
        self.session_turn_started = None;
        self.session_agent_started_at.clear();
        self.session_sidenav_visible = false;
        self.session_sidenav_triggered = false;
        self.session_usage_menu = None;
        self.session_usage_row_hovered = None;
        self.session_usage_popup_hovered = false;
        self.session_usage_snapshot_index = 0;
        self.session_insights_open = false;
        self.session_runbook_expanded = [false; 3];
        self.session_subagent_expanded = [false; 3];
        self.session_work_expanded.clear();
        let had_session = self.active_session.take().is_some();
        let was_loading = self.session_loading_id.take().is_some();
        if had_session || was_loading {
            self.session_generation = self.session_generation.wrapping_add(1);
            self.session_busy = false;
            self.session_stop_id = None;
            self.session_stopping = false;
            self.session_pending_prompt = None;
            self.session_pending_role.clear();
            self.session_error.clear();
            self.new_research_prompt.clear();
            self.new_research_goal_mode = false;
            self.new_research_goal_max_turns.clear();
            self.new_research_goal_max_duration_minutes.clear();
        }
        self.swarm_controls.discovery_destination = None;
        self.swarm_controls.validation_destination = None;
        self.swarm_controls.selector_open = None;
        self.swarm_controls.pacing.clear();
        self.swarm_controls.notice.clear();
        self.new_research_swarm_models.clear();
        self.swarm_models_group = None;
        self.swarm_editor = None;
        self.new_research_workspace_id = if self.primary_view == PrimaryView::Workspace {
            self.workspace_id.map(|id| id.to_string())
        } else {
            self.selected_research_workspace()
                .map(|item| item.id.clone())
        };
        // Swarms enablement is per workspace: choose the default mode only
        // after the new scan's workspace is known.
        self.reset_new_research_mode();
        self.navigate_to(ViewLocation::NewResearch);
    }

    /// Basic Subagents when Swarms applies to the new scan's workspace,
    /// otherwise No Subagents.
    fn reset_new_research_mode(&mut self) {
        self.new_research_swarm_id = if extensions_view::swarms_enabled(self) {
            beale_swarms::BASIC_ID.to_owned()
        } else {
            String::new()
        };
    }

    fn start_new_research_in_workspace(&mut self, workspace_id: String) {
        let switching_workspace = self.new_research_workspace_id.as_deref() != Some(&workspace_id);
        self.start_new_research();
        if switching_workspace {
            self.new_research_prompt.clear();
        }
        self.new_research_workspace_id = Some(workspace_id);
        self.reset_new_research_mode();
    }

    fn finish_session_turn(&mut self, generation: u64, result: Result<SessionDetail, String>) {
        if self.session_generation != generation {
            return;
        }
        self.session_busy = false;
        self.session_submission = None;
        self.session_stop_id = None;
        self.session_stopping = false;
        self.session_turn_started = None;
        self.session_agent_started_at.clear();
        self.session_elapsed_ms = 0;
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
                subagent_canvas::refresh(self);
                runbook_canvas::refresh(self);
                self.session_pending_prompt = None;
                self.session_queued_prompt = None;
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
                // A message sent to a running Swarm is the one to restore; the
                // earlier prompt's turn belongs to the scan.
                let queued = self.session_queued_prompt.take();
                if let Some(prompt) = queued.or_else(|| self.session_pending_prompt.take()) {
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
        self.session_agent_started_at.clear();
        match result {
            Ok(detail) => {
                self.session_live_events.clear();
                self.session_agent_tab_manual = false;
                self.session_work_expanded.clear();
                self.session_usage_menu = None;
                self.session_usage_row_hovered = None;
                self.session_usage_popup_hovered = false;
                self.session_usage_snapshot_index = 0;
                self.session_insights_open = false;
                self.session_runbook_expanded = [false; 3];
                self.session_subagent_expanded = [false; 3];
                self.open_session_sidenav_for_activity(&detail);
                self.clear_tool_detail();
                if let Some(summary) = &detail.summary {
                    self.new_research_workspace_id = Some(summary.workspace_id.clone());
                }
                if let (Ok(provider), Ok(method)) = (
                    ProviderId::try_from(detail.provider),
                    AuthMethod::try_from(detail.method),
                ) && let Some(provider) = Provider::from_id(provider)
                {
                    self.new_research_model = Some(new_research::ModelSelection {
                        provider,
                        method,
                        id: detail.model.clone(),
                    });
                }
                self.active_session = Some(detail);
                self.canvas_subagent = None;
                if let Some(role) = self.active_session.as_ref().and_then(|detail| {
                    detail
                        .messages
                        .iter()
                        .rev()
                        .find(|message| !message.agent_role.is_empty())
                }) {
                    self.session_agent_role = role.agent_role.clone();
                } else if let Some(role) = self
                    .active_session
                    .as_ref()
                    .and_then(sessions::swarm_definition)
                    .and_then(|graph| graph.entry_role())
                {
                    self.session_agent_role = role.id().to_owned();
                }
                let role = self.session_agent_role.clone();
                research_header::sync_model_for_role(self, &role);
                self.new_research_prompt.clear();
                self.session_error.clear();
            }
            Err(error) => {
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
            if event.turn_number > self.session_stream_turn {
                self.session_stream_turn = event.turn_number;
                self.session_turn_started = Some(Instant::now());
                self.session_elapsed_ms = 0;
            }
        }
        let swarm_id = self
            .active_session
            .as_ref()
            .map_or(self.new_research_swarm_id.as_str(), |detail| {
                detail.swarm_id.as_str()
            });
        if !self.session_agent_tab_manual
            && research_header::swarm_definition(self, swarm_id).is_some_and(|graph| {
                beale_swarms::ProfileId::from_id(&event.agent_role)
                    .is_some_and(|role| graph.is_top_level(role))
            })
        {
            self.session_agent_role = event.agent_role.clone();
            research_header::sync_model_for_role(self, &event.agent_role);
        }
        if event.kind == SessionStreamKind::AgentStarted as i32 {
            self.session_agent_started_at
                .insert(event.agent_role.clone(), Instant::now());
        } else if event.kind == SessionStreamKind::AgentTurnCompleted as i32 {
            self.session_agent_started_at.remove(&event.agent_role);
        }
        match SessionStreamKind::try_from(event.kind) {
            Ok(SessionStreamKind::SwarmUpdated) => {
                if let Some(detail) = event.detail {
                    if self
                        .active_session
                        .as_ref()
                        .and_then(|d| d.summary.as_ref())
                        .zip(detail.summary.as_ref())
                        .is_some_and(|(old, new)| old.id != new.id)
                    {
                        return;
                    }
                    if self
                        .active_session
                        .as_ref()
                        .is_some_and(|old| old.committed_turn_number > detail.committed_turn_number)
                    {
                        return;
                    }
                    if let Some(summary) = &detail.summary {
                        self.session_summaries.retain(|s| s.id != summary.id);
                        self.session_summaries.insert(0, summary.clone());
                    }
                    let committed = detail.committed_turn_number;
                    self.session_live_events
                        .retain(|e| e.turn_number == 0 || e.turn_number > committed);
                    if self.session_pending_turn > 0 && self.session_pending_turn <= committed {
                        self.session_pending_prompt = None;
                        self.session_pending_role.clear();
                    }
                    if self.session_stream_turn > 0 && self.session_stream_turn <= committed {
                        self.session_turn_started = None;
                        self.session_elapsed_ms = 0;
                        self.session_agent_started_at.clear();
                    }
                    // A later turn may already be streaming; retain its output and selection.
                    self.active_session = Some(detail);
                }
            }
            Ok(
                SessionStreamKind::SessionStarted
                | SessionStreamKind::AgentStarted
                | SessionStreamKind::AgentTurnCompleted,
            ) => {
                let completed_role = event.agent_role.clone();
                if let Some(detail) = event.detail {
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
                    if !self.session_agent_tab_manual {
                        research_header::sync_model_for_role(self, &completed_role);
                    }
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
            Ok(SessionStreamKind::ToolFinished) => {
                let refresh_runbook = event
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.name == "runbook_run")
                    && self.canvas_runbook.selected.is_some();
                if event
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.name == "runbook_run")
                {
                    self.session_live_events
                        .retain(|item| item.runbook_progress.is_none());
                }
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
                if refresh_runbook {
                    runbook_canvas::refresh(self);
                }
            }
            Ok(SessionStreamKind::SubagentsSpawned) => self.activate_session_sidenav(),
            Ok(SessionStreamKind::SubagentStarted | SessionStreamKind::SubagentCompleted) => {
                if let Some(summary) = &event.subagent
                    && let Some(view) = self.canvas_subagent.as_mut()
                    && view.summary.id == summary.id
                {
                    view.summary = summary.clone();
                }
                self.session_live_events.push(event);
                self.activate_session_sidenav();
            }
            Ok(SessionStreamKind::UsageUpdated) => self.session_live_events.push(event),
            Ok(SessionStreamKind::RunbookProgress) => {
                self.activate_session_sidenav();
                if let Some(progress) = &event.runbook_progress {
                    self.session_live_events.retain(|prior| {
                        prior
                            .runbook_progress
                            .as_ref()
                            .is_none_or(|prior_progress| {
                                prior_progress.runbook_id != progress.runbook_id
                            })
                    });
                }
                self.session_live_events.push(event);
            }
            Ok(SessionStreamKind::TurnCompleted) => {
                if let Some(detail) = event.detail {
                    self.clear_tool_detail();
                    self.session_live_events.clear();
                    self.session_elapsed_ms = 0;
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
                    runbook_canvas::refresh(self);
                }
            }
            _ => {}
        }
    }

    fn activate_session_sidenav(&mut self) {
        if !self.session_sidenav_triggered {
            self.session_sidenav_triggered = true;
            if !self.canvas_open {
                self.session_sidenav_visible = true;
            }
        }
    }

    pub(crate) fn session_role_busy(&self) -> bool {
        let swarm_id = self
            .active_session
            .as_ref()
            .map_or(self.new_research_swarm_id.as_str(), |detail| {
                detail.swarm_id.as_str()
            });
        if self.active_session.is_some()
            && research_header::swarm_definition(self, swarm_id).is_some()
        {
            self.session_agent_started_at
                .contains_key(&self.session_agent_role)
        } else {
            self.session_busy
        }
    }

    pub(crate) fn session_role_live_ms(&self) -> u64 {
        if !self.session_busy {
            return 0;
        }
        let swarm_id = self
            .active_session
            .as_ref()
            .map_or(self.new_research_swarm_id.as_str(), |detail| {
                detail.swarm_id.as_str()
            });
        if self.active_session.is_some()
            && research_header::swarm_definition(self, swarm_id).is_some()
        {
            self.session_agent_started_at
                .get(&self.session_agent_role)
                .map_or(0, |started| {
                    started.elapsed().as_millis().min(u64::MAX as u128) as u64
                })
        } else {
            self.session_elapsed_ms
        }
    }

    fn open_session_sidenav_for_activity(&mut self, detail: &SessionDetail) {
        if session_sidenav::has_campaign_activity(detail) {
            self.activate_session_sidenav();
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
        if self.workspace_create_busy {
            return false;
        }
        match result {
            Ok(workspaces) => {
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
                if let Some(summary) = &sections.details.summary
                    && let Some(item) = self
                        .workspaces
                        .iter_mut()
                        .find(|item| item.id == summary.id)
                {
                    *item = summary.clone();
                }
                self.workspace_details = Some(sections.details);
                self.workspace_details_error.clear();
                self.workspace_save_error.clear();
                self.workspace_save_message.clear();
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
                self.workspace_surfaces_revision = saved.revision;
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
            Err(error) => self.workspace_save_error = error,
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

pub(crate) const MAX_GOAL_DURATION_MINUTES: u64 = i64::MAX as u64 / 60_000;

fn parse_goal_limit(value: &str) -> Option<u64> {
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

/// Whether a send while busy can join the running Swarm: the host queues the
/// message for the leader and the new stream replaces the current one.
fn swarm_attach_available(state: &State) -> bool {
    state.session_busy
        && !state.session_stopping
        && state.session_loading_id.is_none()
        && state.session_stop_id.is_some()
        && state
            .session_submission
            .as_ref()
            .is_some_and(sessions::SubmissionControl::is_accepted)
        && state.active_session.as_ref().is_some_and(|detail| {
            detail.summary.is_some() && sessions::swarm_definition(detail).is_some()
        })
}

fn start_session_turn(state: &mut State) {
    let attach = swarm_attach_available(state);
    if state.session_busy && !attach {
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
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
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
    let (goal_max_turns, goal_max_duration_minutes) = if goal_mode {
        let Some(turns) = parse_goal_limit(&state.new_research_goal_max_turns.text) else {
            state.session_error = "Max turns must be a positive whole number.".to_owned();
            return;
        };
        let Some(minutes) = parse_goal_limit(&state.new_research_goal_max_duration_minutes.text)
            .filter(|minutes| *minutes <= MAX_GOAL_DURATION_MINUTES)
        else {
            state.session_error =
                "Max duration must be a positive whole number of minutes.".to_owned();
            return;
        };
        (turns, minutes)
    } else {
        (0, 0)
    };
    let repeat_preset =
        if session_id.is_empty() && state.new_research_repeat != new_research::RepeatPreset::None {
            state.new_research_repeat.key().to_owned()
        } else {
            String::new()
        };
    if session_id.is_empty()
        && let Err(error) = swarm_controls::validate_draft(
            &state.new_research_swarm_id,
            extensions_view::swarms_enabled(state),
            state.swarm_controls.discovery_destination.as_ref(),
            state.swarm_controls.validation_destination.as_ref(),
            &state.swarm_controls.pacing,
        )
    {
        state.session_error = error;
        return;
    }
    let is_new_scan = session_id.is_empty();
    let swarm_id = if is_new_scan {
        state.new_research_swarm_id.clone()
    } else {
        String::new()
    };
    if !swarm_id.is_empty() {
        state.session_agent_role = beale_swarms::entry_role(&swarm_id)
            .unwrap_or(beale_swarms::ProfileId::Leader)
            .id()
            .to_owned();
    }
    let swarm_models = if !swarm_id.is_empty() {
        new_research::swarm_model_config(state)
    } else {
        Vec::new()
    };
    let request = SubmitSessionTurnRequest {
        workspace_id,
        session_id,
        provider: model.provider.id() as i32,
        method: model.method as i32,
        model: model.id,
        prompt: prompt.clone(),
        reasoning_effort: state.new_research_effort.wire() as i32,
        goal_mode,
        goal_max_turns,
        goal_max_duration_minutes,
        repeat_preset,
        swarm_id,
        swarm_models,
        swarm_destinations: if is_new_scan {
            state
                .swarm_controls
                .discovery_destination
                .clone()
                .into_iter()
                .collect()
        } else {
            Vec::new()
        },
        swarm_retention: None,
        swarm_pacing: if is_new_scan {
            state.swarm_controls.pacing.clone()
        } else {
            Vec::new()
        },
        swarm_node_concurrency: Vec::new(),
        max_concurrent_workers: 0,
        agent_role: if let Some(detail) = &state.active_session {
            if sessions::swarm_definition(detail).is_some() {
                research_header::selected_role(state, &detail.swarm_id)
            } else {
                String::new()
            }
        } else {
            String::new()
        },
    };
    if attach && let Some(previous) = state.session_submission.take() {
        // The previous stream ends without a stop; the scan keeps running and
        // the new stream follows it to completion.
        previous.detach();
    }
    state.session_generation = state.session_generation.wrapping_add(1);
    let generation = state.session_generation;
    state.session_busy = true;
    let turn_id = uuid::Uuid::new_v4().to_string();
    state.session_stop_id = Some(turn_id.clone());
    let submission = sessions::SubmissionControl::default();
    state.session_submission = Some(submission.clone());
    state.session_stopping = false;
    state.session_error.clear();
    if !attach {
        // A joined Swarm keeps its live activity, timer, and pending turn;
        // the queued message becomes its own leader turn.
        state.session_live_events.clear();
        state.session_agent_tab_manual = false;
        state.session_elapsed_ms = 0;
        state.session_turn_started = Some(Instant::now());
        state.session_agent_started_at.clear();
        state.session_pending_turn = state
            .active_session
            .as_ref()
            .map_or(1, |d| d.committed_turn_number.saturating_add(1));
        state.session_stream_turn = 0;
        state.session_pending_prompt = Some(prompt);
        state.session_queued_prompt = None;
        state.session_pending_role = if request.agent_role.is_empty() {
            state.session_agent_role.clone()
        } else {
            request.agent_role.clone()
        };
    } else {
        state.session_queued_prompt = Some(prompt);
    }
    state.new_research_prompt.clear();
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
                    state.session_elapsed_ms = state.session_turn_started.map_or(0, |started| {
                        started.elapsed().as_millis().min(u64::MAX as u128) as u64
                    });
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
        handle.update(move |state, _| state.finish_session_turn(generation, result));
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
    if state
        .session_submission
        .as_ref()
        .is_some_and(|control| !control.cancel())
    {
        return;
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
            if let Err(error) = result {
                state.session_stopping = false;
                state.session_error = error;
            }
        });
    });
}

fn start_session_load(state: &mut State, id: String) {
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
    state.session_agent_started_at.clear();
    state.session_stop_id = None;
    state.session_stopping = false;
    state.session_sidenav_visible = false;
    state.session_sidenav_triggered = false;
    state.session_usage_menu = None;
    state.session_usage_row_hovered = None;
    state.session_usage_popup_hovered = false;
    state.session_usage_snapshot_index = 0;
    state.session_insights_open = false;
    state.session_turn_started = None;
    state.session_elapsed_ms = 0;
    state.session_error.clear();
    state.session_pending_prompt = None;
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
            runtime.block_on(sessions::load(&client, addr, &id))
        })();
        handle.update(move |state, _| state.finish_session_load(generation, result));
    });
}

/// A Swarm scan overview decoded once per overview change.
pub(crate) struct SwarmOverview {
    /// Whether the scan is open with agents that are still active.
    pub(crate) running: bool,
    /// The full overview, when this build can parse it.
    pub(crate) snapshot: Option<beale_contracts::swarm_ui::ScanOverview>,
}

thread_local! {
    // An overview can reach 2 MiB and renders run on every timer tick and
    // stream delta, so decode it only when its text changes.
    static SWARM_OVERVIEW: std::cell::RefCell<Option<(String, std::rc::Rc<SwarmOverview>)>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    static SWARM_OVERVIEW_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The decoded overview of a Swarm scan detail, cached by its JSON text.
pub(crate) fn swarm_overview(detail: &SessionDetail) -> std::rc::Rc<SwarmOverview> {
    SWARM_OVERVIEW.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((source, overview)) = cache.as_ref()
            && *source == detail.swarm_overview_json
        {
            return overview.clone();
        }
        #[cfg(test)]
        SWARM_OVERVIEW_DECODES.with(|count| count.set(count.get() + 1));
        let overview = std::rc::Rc::new(SwarmOverview {
            running: swarm_running(&detail.swarm_overview_json),
            snapshot: serde_json::from_str(&detail.swarm_overview_json).ok(),
        });
        *cache = Some((detail.swarm_overview_json.clone(), overview.clone()));
        overview
    })
}

/// Whether a Swarm overview shows an open scan with agents that are still
/// active. Reads only the fields it needs, so an overview from a newer host
/// that the full status view cannot parse still reports a running scan.
fn swarm_running(overview: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Overview {
        #[serde(default)]
        ended_at_ms: Option<i64>,
        #[serde(default)]
        agents: Vec<Agent>,
    }
    #[derive(serde::Deserialize)]
    struct Agent {
        summary: Summary,
    }
    #[derive(serde::Deserialize)]
    struct Summary {
        state: String,
    }
    serde_json::from_str::<Overview>(overview).is_ok_and(|overview| {
        overview.ended_at_ms.is_none()
            && overview.agents.iter().any(|agent| {
                matches!(
                    agent.summary.state.as_str(),
                    "queued" | "running" | "waiting" | "suspended"
                )
            })
    })
}

/// Whether an End scan request for the open session is in flight.
pub(crate) fn swarm_ending(state: &State) -> bool {
    state.swarm_ending.is_some()
        && state.swarm_ending.as_deref()
            == state
                .active_session
                .as_ref()
                .and_then(|detail| detail.summary.as_ref())
                .map(|summary| summary.id.as_str())
}

/// Re-reads an open Swarm scan that is still running but has no attached
/// stream (after reopening it or restarting Desktop), so its hierarchy and
/// status keep updating.
fn refresh_running_swarm(state: &mut State) {
    if let Some(id) = running_swarm_to_refresh(state) {
        reload_swarm_detail(state, id);
    }
}

/// The open scan to re-read: a running Swarm scan with no stream, load or
/// re-read in flight, while the scan view is visible.
fn running_swarm_to_refresh(state: &State) -> Option<String> {
    if state.primary_view != PrimaryView::NewResearch
        || state.session_busy
        || state.session_loading_id.is_some()
        || state.swarm_refreshing
    {
        return None;
    }
    let detail = state.active_session.as_ref()?;
    if detail.swarm_id.is_empty() || !swarm_overview(detail).running {
        return None;
    }
    detail.summary.as_ref().map(|summary| summary.id.clone())
}

/// Loads the open session's detail in the background and applies it only if
/// the same session is still open and no turn started meanwhile.
fn reload_swarm_detail(state: &mut State, id: String) {
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.swarm_refreshing = true;
    let generation = state.session_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(sessions::load(&client, addr, &id))
        })();
        handle.update(move |state, _| state.apply_swarm_refresh(generation, &id, result));
    });
}

impl State {
    /// Applies a background re-read of the open scan when the same scan is
    /// still open, no turn or load started meanwhile, and no stream is attached.
    fn apply_swarm_refresh(
        &mut self,
        generation: u64,
        id: &str,
        result: Result<SessionDetail, String>,
    ) {
        self.swarm_refreshing = false;
        let same = self
            .active_session
            .as_ref()
            .and_then(|detail| detail.summary.as_ref())
            .is_some_and(|summary| summary.id == id);
        if self.session_generation != generation || !same || self.session_busy {
            return;
        }
        let Ok(detail) = result else {
            return;
        };
        // No stream is attached, so live events and agent timers are
        // leftovers that would keep finished agents looking active.
        self.session_live_events.clear();
        self.session_agent_started_at.clear();
        if let Some(summary) = &detail.summary
            && !self.session_summaries.contains(summary)
        {
            self.session_summaries.retain(|item| item.id != summary.id);
            self.session_summaries.insert(0, summary.clone());
        }
        // Reloading an open runbook is a request of its own; skip it while the
        // scan's runbooks are unchanged.
        let runbooks_changed = self
            .active_session
            .as_ref()
            .is_none_or(|old| old.runbooks != detail.runbooks);
        self.active_session = Some(detail);
        subagent_canvas::refresh(self);
        if runbooks_changed {
            runbook_canvas::refresh(self);
        }
    }
}

/// Ends the open Swarm scan. An attached stream is stopped through its turn;
/// otherwise the host ends the scan by session ID.
pub(crate) fn end_swarm_scan(state: &mut State) {
    if state.session_busy {
        stop_session_turn(state);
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
    if state.swarm_ending.as_deref() == Some(id.as_str()) {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.session_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.swarm_ending = Some(id.clone());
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
            runtime.block_on(sessions::stop_swarm(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.swarm_ending.as_deref() == Some(id.as_str()) {
                state.swarm_ending = None;
            }
            // The result belongs to the scan it ended, not to whichever
            // session is open now.
            let same = state
                .active_session
                .as_ref()
                .and_then(|detail| detail.summary.as_ref())
                .is_some_and(|summary| summary.id == id);
            match result {
                Ok(()) if same => reload_swarm_detail(state, id),
                Ok(()) => {}
                Err(error) if same => state.session_error = error,
                Err(_) => {}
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
    Surfaces(WorkspaceSurfaces),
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
    let surfaces =
        (tab == workspace_view::WorkspaceTab::Surfaces).then(|| UpdateWorkspaceSurfacesRequest {
            expected_revision: state.workspace_surfaces_revision,
            surfaces: state
                .workspace_surface_edits
                .iter()
                .map(|surface| WorkspaceSurfaceInput {
                    id: surface.id.clone(),
                    relationships: surface.relationships.clone(),
                    definition: surface.definition.clone(),
                })
                .collect(),
        });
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
                    workspaces::save_surfaces(&client, addr, id, request)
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
        state.workspace_draft.error = Some("Configure a default large model before importing.");
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.workspace_draft.error = Some("Desktop connection is not ready.");
        return;
    };
    let id = uuid::Uuid::new_v4();
    let request = beale_contracts::v1::WorkspaceImportRequest {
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
    if state.model_loading[index] || !state.auth_loaded {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    let requested_daybreak_mode = (provider == Provider::OpenAi).then_some(state.daybreak_mode);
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
            runtime.block_on(provider_models::list(&client, addr, provider.id(), method))
        })();
        handle.update(move |state, _| {
            state.model_loading[index] = false;
            if requested_daybreak_mode.is_some_and(|mode| mode != state.daybreak_mode) {
                state.model_catalogs[index] = None;
                start_model_list(state, provider, method);
                return;
            }
            let authenticated = match method {
                AuthMethod::Subscription => state.auth_status[provider.index()].subscription,
                AuthMethod::ApiKey => state.auth_status[provider.index()].api_key,
                _ => false,
            };
            if !state.auth_loaded || !authenticated {
                return;
            }
            match result {
                Ok(catalog) => state.model_catalogs[index] = Some(catalog),
                Err(error) => state.model_errors[index] = error,
            }
        });
    });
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
                Ok(()) => state.auth_status[index].source_priority = method,
                Err(error) => state.source_errors[index] = error,
            }
        });
    });
}

fn start_daybreak_save(state: &mut State, mode: DaybreakMode) {
    if state.daybreak_saving
        || !state.auth_loaded
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
        || !matches!(mode, DaybreakMode::Blue | DaybreakMode::Red)
        || state.daybreak_mode == mode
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
            runtime.block_on(provider_auth::set_daybreak_mode(&client, addr, mode))
        })();
        handle.update(move |state, _| {
            state.daybreak_saving = false;
            match result {
                Ok(()) => {
                    state.daybreak_mode = mode;
                    for method in [AuthMethod::Subscription, AuthMethod::ApiKey] {
                        let index = catalog_index(Provider::OpenAi, method);
                        state.model_catalogs[index] = None;
                        let configured = match method {
                            AuthMethod::Subscription => {
                                state.auth_status[Provider::OpenAi.index()].subscription
                            }
                            AuthMethod::ApiKey => {
                                state.auth_status[Provider::OpenAi.index()].api_key
                            }
                            _ => false,
                        };
                        if configured {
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
        SelectionMenu::HomeCollection => home_sidebar::HomeCollection::ALL
            .into_iter()
            .map(|collection| in_place_menu::MenuItem {
                value: collection.key().to_owned(),
                label: collection.label().to_owned(),
                detail: None,
                selected: state.home_collection == collection,
            })
            .collect(),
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
        SelectionMenu::Repeat => new_research::RepeatPreset::ALL
            .into_iter()
            .map(|preset| in_place_menu::MenuItem {
                value: preset.key().to_owned(),
                label: preset.label().to_owned(),
                detail: None,
                selected: state.new_research_repeat == preset,
            })
            .collect(),
        SelectionMenu::GoalMode => vec![in_place_menu::MenuItem {
            value: "toggle".to_owned(),
            label: "Goal Mode".to_owned(),
            detail: None,
            selected: state.new_research_goal_mode,
        }],
        SelectionMenu::SessionSwarm => [
            (beale_swarms::BASIC_ID, beale_swarms::BASIC_NAME),
            (
                beale_swarms::VDH_VVS_ID,
                beale_swarms::VDH_VVS_SWARM.name.as_str(),
            ),
            (
                beale_swarms::OAI_948_ID,
                beale_swarms::OAI_948_SWARM.name.as_str(),
            ),
            ("", "No Subagents"),
        ]
        .into_iter()
        .map(|(value, label)| in_place_menu::MenuItem {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: None,
            selected: state.new_research_swarm_id == value,
        })
        .chain(
            state
                .custom_swarm_templates
                .iter()
                .map(|template| in_place_menu::MenuItem {
                    value: template.id.clone(),
                    label: template.name.clone(),
                    detail: Some("Custom swarm".to_owned()),
                    selected: state.new_research_swarm_id == template.id,
                }),
        )
        .collect(),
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
        SelectionMenu::VirtualMachineWorkspaces { index } => {
            fleet_view::vm_workspace_scope_items(state, index)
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

fn swarm_option_description(value: &str) -> &'static str {
    if value == beale_swarms::BASIC_ID {
        beale_swarms::BASIC_DESCRIPTION
    } else {
        "Research with one main agent."
    }
}

fn selection_menu_anchor(menu: SelectionMenu) -> String {
    match menu {
        SelectionMenu::PluginWorkspaces { index } => return format!("plugin-scope-{index}"),
        SelectionMenu::FeatureWorkspaces { index } => return format!("feature-scope-{index}"),
        SelectionMenu::VirtualMachineWorkspaces { index } => {
            return format!("fleet-vm-scope-{index}");
        }
        SelectionMenu::HomeCollection => "home-collection-control",
        SelectionMenu::AutomationList => "automations-list-control",
        SelectionMenu::FleetAdd => "fleet-add-server",
        SelectionMenu::ResearchKit => "workspace-research-kit-control",
        SelectionMenu::SurfaceFilter => "workspace-surface-filter-control",
        SelectionMenu::Repeat => "new-research-repeat-control",
        SelectionMenu::GoalMode => "new-research-goal-control",
        SelectionMenu::SessionSwarm => "new-research-swarm-control",
        SelectionMenu::ResearchWorkspace => "new-research-workspace-control",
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
        SelectionMenu::GoalMode
            | SelectionMenu::SessionSwarm
            | SelectionMenu::Repeat
            | SelectionMenu::ResearchWorkspace
            | SelectionMenu::ResearchWorkspaceHeading
            | SelectionMenu::QuickChatWorkspace
            | SelectionMenu::HomeCollection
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
            | SelectionMenu::VirtualMachineWorkspaces { .. }
    ) && !(menu == SelectionMenu::SurfaceFilter && value == "show_out_of_scope")
    {
        state.selection_menu = None;
    }
    match menu {
        SelectionMenu::HomeCollection => {
            if let Some(collection) = home_sidebar::HomeCollection::ALL
                .into_iter()
                .find(|collection| collection.key() == value)
            {
                state.home_collection = collection;
            }
        }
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
        SelectionMenu::ResearchKit => {
            if let Some(kit) = workspace_creation::ResearchKit::ALL
                .into_iter()
                .find(|kit| kit.id() == value && kit.enabled(state))
            {
                state.workspace_draft.select_research_kit(kit);
            }
        }
        SelectionMenu::SurfaceFilter => workspace_view::select_surface_filter(state, &value),
        SelectionMenu::Repeat => {
            if let Some(preset) = new_research::RepeatPreset::ALL
                .into_iter()
                .find(|preset| preset.key() == value)
            {
                state.new_research_repeat = preset;
            }
        }
        SelectionMenu::GoalMode => state.new_research_goal_mode = !state.new_research_goal_mode,
        SelectionMenu::SessionSwarm => {
            swarm_controls::select_mode(state, value);
        }
        SelectionMenu::ResearchWorkspace | SelectionMenu::ResearchWorkspaceHeading => {
            state.new_research_workspace_id = Some(value);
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
        SelectionMenu::VirtualMachineWorkspaces { index } => {
            fleet_view::select_vm_workspace_scope(state, index, &value);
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
    if state
        .swarm_editor
        .as_ref()
        .is_some_and(|editor| editor.model_menu.is_some())
    {
        return new_research::swarm_model_menu_key(state, event);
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
                .offset(0.0, -1.0),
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
        "header-minimize" => button.on_press_tx(|_: &mut State, tx| minimize_window(tx)),
        "header-maximize" => button.on_press(|_: &mut State| {
            #[cfg(target_os = "windows")]
            toggle_maximize_window();
        }),
        _ => button.on_press_tx(|_: &mut State, tx| tx.close_window()),
    }
}

fn canvas_toggle(open: bool, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let label = if open { "Close Canvas" } else { "Open Canvas" };
    el().key("header-canvas-toggle")
        .role("button")
        .label(label)
        .help(label)
        .size(44.0, 38.0)
        .center()
        .hover(color("#303030"))
        .child(icon(if open { &CANVAS_FILLED } else { &CANVAS }, 17.0).color(color("#c8c8c8")))
        .on_press(|state: &mut State| {
            state.canvas_open = !state.canvas_open;
            if state.canvas_open {
                state.session_sidenav_visible = false;
                state.session_usage_menu = None;
                state.session_usage_row_hovered = None;
                state.session_usage_popup_hovered = false;
            }
        })
}

fn in_session(state: &State) -> bool {
    state.primary_view == PrimaryView::NewResearch
        && (state.active_session.is_some() || state.session_pending_prompt.is_some())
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
        .child(icon(&SESSION_SIDENAV, 17.0).color(theme.color("#c8c8c8")))
        .on_press(|state: &mut State| {
            state.session_sidenav_visible = !state.session_sidenav_visible;
            if state.session_sidenav_visible {
                state.canvas_open = false;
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
        NAVIGATION_SHELL_INSET + NAVIGATION_RAIL_WIDTH + state.sidenav_width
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
    let show_sidenav_header = state.sidenav_visible || macos_controls_visible;
    let mut left = row()
        .key("header-leading")
        .w_full()
        .h_full()
        .center_y()
        .gap(2.0)
        .pt(8.0)
        .pl(if macos_controls_visible {
            // Match the Home sidebar's primary-action label start.
            100.0
        } else if state.sidenav_visible {
            8.0 + NAVIGATION_SHELL_INSET
        } else {
            NAVIGATION_SHELL_INSET
        })
        .pr(if show_sidenav_header { 8.0 } else { 0.0 });
    if !show_sidenav_header {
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
    )
    .on_press(|s: &mut State| {
        s.close_sidenav_flyout();
        s.rail_tooltip = None;
        s.sidenav_visible = !s.sidenav_visible;
        s.sidenav_auto_collapsed = false;
    });
    if !macos_controls_visible {
        left = left.child(toggle.clone());
    }
    if show_sidenav_header {
        let sidenav_title = match state.primary_view {
            PrimaryView::Settings => "Settings",
            PrimaryView::Extensions => "Settings",
            PrimaryView::Fleet => "Hive",
            PrimaryView::Automations => "Automations",
            PrimaryView::Tracking => "Tracking",
            _ => "Beale",
        };
        if !macos_controls_visible {
            left = left.child(el().w(16.0));
        }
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
        if macos_controls_visible {
            left = left.child(toggle);
        }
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
        .min_w(160.0)
        .max_w(440.0)
        .h(34.0)
        .px(14.0)
        .center_y()
        .gap(10.0)
        .radius(11.0)
        .continuous_corners()
        .fill(color("#303030"))
        .border(1.0, color("#3a3a3a"))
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
                text("New Research")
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
        .gap(10.0)
        .window_drag();
    if let Some(tabs) = research_header::tabs(state, theme, window_width) {
        title_area = title_area.child(tabs);
    } else if state.primary_view != PrimaryView::Home {
        title_area = title_area.child(title);
    }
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
        bar = bar.child(session_sidenav_toggle(state.session_sidenav_visible, theme));
    }
    bar = bar.child(canvas_toggle(state.canvas_open, theme));
    if cfg!(target_os = "windows") {
        bar = bar.child(
            row()
                .key("header-window-controls")
                .h_full()
                .center_y()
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
                | ConnectionStatus::Incompatible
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
            el().key("hive-issue-dot")
                .absolute(28.0, 3.0)
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(theme.color(color)),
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
        .child(nav_button(
            state,
            PrimaryView::Tracking,
            "nav-tracking",
            "Tracking",
            &TRACKING,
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
        theme.color(CONTENT_SURFACE_COLOR),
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
                    el().key(format!("provider-configured-{}", provider.key()))
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(theme.color(HEALTHY_RING_COLOR)),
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
        .fill(color("#191919"))
        .border(1.0, color("#2a2a2a"));
    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            items = items.child(el().w_full().h(1.0).fill(color("#2c2c2c")));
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
    let selected = state.daybreak_mode == mode;
    form_item_row()
        .key(if mode == DaybreakMode::Blue {
            "daybreak-blue"
        } else {
            "daybreak-red"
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
    let mut section = col().w_full().gap(12.0).child(settings_form(
        DAYBREAK_FORM,
        DAYBREAK_ROWS
            .iter()
            .map(|spec| daybreak_option(state, spec)),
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
                .fill(color("#191919"))
                .child(
                    text(format!("Configure {} API key", provider.name()))
                        .font(ui_font(15.0, 550.0))
                        .color(color("#eeeeee")),
                )
                .child(
                    text_input(&state.api_key_edit, ui_font(15.0, 400.0))
                        .key("api-key-input")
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
                .child(form_button("Open sign-in page", theme).on_press_tx({
                    let url = prompt.url.clone();
                    move |_: &mut State, tx| {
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
                        .on_press_tx(move |s: &mut State, tx| {
                            tx.instant();
                            toggle_color_picker(s, ColorTarget::Theme(field));
                        }),
                )
                .child(
                    text_input(&state.palette_edits[index], ui_font(14.0, 450.0))
                        .key(format!("palette-hex-{}", field.key()))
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
                        .on_press_tx(move |s: &mut State, tx| {
                            tx.instant();
                            toggle_color_picker(s, ColorTarget::Heat(level));
                        }),
                )
                .child(
                    text_input(&state.heat_edits[index], ui_font(14.0, 450.0))
                        .key(format!("heat-hex-{index}"))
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
    let mut content = col().w_full().gap(22.0).child(options).child(sample);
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
    vec![controls, detail.mt(6.0)]
}

fn archive_settings_view(state: &State, _cx: &mut Cx<State>) -> Vec<El> {
    archive_view::render(state, state.appearance.style())
}

fn safety_settings_view(state: &State, _cx: &mut Cx<State>) -> Vec<El> {
    permission_settings::render(state, state.appearance.style())
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let _text_size_scope = RenderTextSizeScope::enter(state.appearance.text_size);
    let theme = state.appearance.style();
    let palette = theme.palette();
    let color = |value| theme.color(value);
    let macos_controls_visible = cfg!(target_os = "macos") && cx.titlebar_inset() > 0.0;
    let window_width = cx.layout_size("app-surface").map_or(1040.0, |size| size[0]);
    let available_width = (window_width - navigation_content_offset(state) - 8.0).max(0.0);
    let compact_auxiliary = available_width < 680.0;
    let mut content = col()
        .key("settings-page")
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
        .fill(color(CONTENT_SURFACE_COLOR));
    if compact_auxiliary && in_session(state) && state.session_sidenav_visible && !state.canvas_open
    {
        main_content = main_content.child(
            row()
                .key("session-summary-inline")
                .w_full()
                .padding(12.0)
                .child(
                    session_sidenav::render(
                        state.active_session.as_ref(),
                        &state.session_live_events,
                        &state.session_agent_role,
                        state.session_role_live_ms(),
                        state.session_usage_menu,
                        theme,
                    )
                    .w_full(),
                ),
        );
    }
    if state.primary_view == PrimaryView::NewResearch {
        let width = cx
            .layout_size("content-surface")
            .map_or(720.0, |size| size[0]);
        let swarm_width = (width - 80.0).max(180.0);
        main_content = main_content.child(new_research::render(state, theme, swarm_width).shrink());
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
    if !(state.canvas_open && compact_auxiliary) {
        settings_surface = settings_surface.child(main_content);
    }
    if in_session(state)
        && state.session_sidenav_visible
        && !state.canvas_open
        && !compact_auxiliary
    {
        settings_surface = settings_surface.child(
            col()
                .key("session-sidenav-slot")
                .w(session_sidenav::WIDTH + session_sidenav::INSET)
                .h_full()
                .pt(session_sidenav::INSET)
                .pr(session_sidenav::INSET)
                .fill(color(CONTENT_SURFACE_COLOR))
                .transition(
                    Transition::offset(session_sidenav::WIDTH + session_sidenav::INSET, 0.0)
                        .combined(Transition::opacity()),
                )
                .child(session_sidenav::render(
                    state.active_session.as_ref(),
                    &state.session_live_events,
                    &state.session_agent_role,
                    state.session_role_live_ms(),
                    state.session_usage_menu,
                    theme,
                )),
        );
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
            .or_else(|| subagent_canvas::tab_bar(state, theme))
            .or_else(|| runbook_canvas::tab_bar(state, theme))
        {
            tab_height = runbook_canvas::TAB_BAR_HEIGHT;
            canvas_content = canvas_content.child(tabs);
        }
        canvas_content = canvas_content.child(if state.canvas_surface.active().is_some() {
            surface_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
        } else if state.canvas_subagent.is_some() {
            subagent_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
        } else {
            runbook_canvas::render(state, theme, (canvas_height - tab_height).max(0.0))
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
                        .fill(color(CONTENT_SURFACE_COLOR))
                        .child(canvas_content),
                ),
        );
    }
    if state.sidenav_visible {
        settings_surface = settings_surface.child(sidenav_resize_handle(state.sidenav_width));
    }
    body = body.child(settings_surface);
    let mut window = col().key("window").role("window").w_full().h_full();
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
    let surface = col()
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
        )
        .child(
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
                .fill(color(CONTENT_SURFACE_COLOR))
                .inert(),
        );
    let surface = if macos_controls_visible && !state.sidenav_visible {
        surface.child(
            el().key("navigation-header-shell")
                .absolute(NAVIGATION_SHELL_INSET, NAVIGATION_SHELL_INSET)
                .size(
                    NAVIGATION_RAIL_WIDTH + state.sidenav_width,
                    NAVIGATION_HEADER_HEIGHT - NAVIGATION_SHELL_INSET,
                )
                .corners([18.0, 18.0, 0.0, 0.0])
                .continuous_corners()
                .fill(color(CONTENT_SURFACE_COLOR))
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
                        (1.0, color(CONTENT_SURFACE_COLOR)),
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
                    Some(body_prefix_width - 1.0),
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
        && state.home_collection == home_sidebar::HomeCollection::Workspaces
        && let Some(tooltip) = home_sidebar::session_tooltip(state, theme)
            .or_else(|| home_sidebar::workspace_tooltip(state, theme))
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
        && state.workspace_tab == workspace_view::WorkspaceTab::Findings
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
    if state.primary_view == PrimaryView::NewResearch
        && state.active_session.is_none()
        && state.swarm_models_group.is_some()
    {
        for layer in new_research::swarm_models_group_dialog(state, theme) {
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
        && state.fleet.usage_menu_open
    {
        window = window.child(fleet_view::compute_usage_menu(state, theme));
    }
    if state.primary_view == PrimaryView::Fleet
        && state.fleet.add_resource_dialog_open
        && state.fleet.resource_type == fleet_view::ComputeResourceType::HyperV
        && state.fleet.vm_menu_open
    {
        window = window.child(fleet_view::virtual_machine_menu(state, theme));
    }
    if state.primary_view == PrimaryView::Fleet
        && state.fleet.add_resource_dialog_open
        && state.swarm_controls.container_host_menu_open
    {
        window = window.child(swarm_controls::container_host_menu(state, theme));
    }
    if state.primary_view == PrimaryView::WorkspaceCreation
        && state.workspace_draft.import_pending_id.is_some()
    {
        window = window.child(quick_chat::render_import(state, theme, cx));
    }
    if let Some(menu) = state.selection_menu
        && match menu {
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
            SelectionMenu::HomeCollection => home_sidenav_visible,
            SelectionMenu::AutomationList => {
                (state.sidenav_visible && state.primary_view == PrimaryView::Automations)
                    || flyout.is_some_and(|flyout| flyout.view == PrimaryView::Automations)
            }
            SelectionMenu::FleetAdd => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::AppServers
            }
            SelectionMenu::GoalMode => {
                state.primary_view == PrimaryView::NewResearch
                    && extensions_view::goal_mode_enabled(state)
            }
            SelectionMenu::Repeat | SelectionMenu::ResearchWorkspace => {
                state.primary_view == PrimaryView::NewResearch
            }
            SelectionMenu::ResearchWorkspaceHeading => {
                state.primary_view == PrimaryView::NewResearch && state.active_session.is_none()
            }
            SelectionMenu::SessionSwarm => {
                state.primary_view == PrimaryView::NewResearch
                    && state.active_session.is_none()
                    && extensions_view::swarms_enabled(state)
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
            SelectionMenu::VirtualMachineWorkspaces { index } => {
                state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == fleet_view::FleetSection::VirtualMachines
                    && state.fleet.vm_scope_enabled(index)
            }
            _ => {
                state.primary_view == PrimaryView::Settings
                    && state.settings_section == SettingsSection::Providers
            }
        }
    {
        if menu == SelectionMenu::GoalMode {
            window = window.child(
                new_research::goal_menu(state, theme)
                    .modal(true, |s: &mut State| s.selection_menu = None),
            );
        } else if menu == SelectionMenu::SurfaceFilter {
            window = window.child(
                workspace_view::surface_filter_menu(state, theme)
                    .modal(true, |s: &mut State| s.selection_menu = None),
            );
        } else {
            let items = selection_menu_items(state, menu);
            if !items.is_empty() {
                let (title, width) = match menu {
                    SelectionMenu::HomeCollection => ("Sidebar collection", 170.0),
                    SelectionMenu::AutomationList => ("Automation list", 170.0),
                    SelectionMenu::FleetAdd => ("Add App Server", 240.0),
                    SelectionMenu::ResearchKit => ("Research Kit", 170.0),
                    SelectionMenu::Repeat => ("Repeat schedule", 190.0),
                    SelectionMenu::GoalMode => ("Goal Mode", 150.0),
                    SelectionMenu::SessionSwarm => ("Swarm", 190.0),
                    SelectionMenu::ResearchWorkspace => ("Workspace", 280.0),
                    SelectionMenu::ResearchWorkspaceHeading => ("Workspace", 280.0),
                    SelectionMenu::QuickChatWorkspace => ("Quick Chat workspace", 280.0),
                    SelectionMenu::SurfaceKind => ("Surface Type", 178.0),
                    SelectionMenu::WorkspaceSurfaceKind => ("Surface Type", 178.0),
                    SelectionMenu::SurfaceFilter => ("Filter surfaces", 190.0),
                    SelectionMenu::ColorTheme => ("Theme", 178.0),
                    SelectionMenu::InterfaceFont => ("Interface Font", 178.0),
                    SelectionMenu::TextSize => ("Text Size", 178.0),
                    SelectionMenu::PluginWorkspaces { .. }
                    | SelectionMenu::FeatureWorkspaces { .. }
                    | SelectionMenu::VirtualMachineWorkspaces { .. } => ("Workspaces", 240.0),
                    SelectionMenu::SourcePriority { .. } => ("Source Priority", 178.0),
                    SelectionMenu::Model { .. } => ("Choose model", 380.0),
                };
                window = window.child(
                    in_place_menu::panel(
                        selection_menu_anchor(menu),
                        in_place_menu::MenuSpec {
                            title,
                            width,
                            item_help: (menu == SelectionMenu::SessionSwarm)
                                .then_some(swarm_option_description),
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
                    )
                    .modal(true, move |s: &mut State| {
                        s.selection_menu = None;
                        if matches!(
                            menu,
                            SelectionMenu::HomeCollection | SelectionMenu::AutomationList
                        ) {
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
    if state.canvas_open
        && let Some(menu) = runbook_canvas::language_popup(state, theme)
    {
        window = window.child(menu);
    }
    if state.canvas_open
        && let Some(menu) = runbook_canvas::name_popup(state, theme)
    {
        window = window.child(menu);
    }
    if in_session(state)
        && state.session_sidenav_visible
        && !state.canvas_open
        && !state.session_insights_open
        && let Some(menu) = state.session_usage_menu
    {
        window = window.child(session_sidenav::popup(state, menu, theme));
    }
    if state.primary_view == PrimaryView::NewResearch
        && state.active_session.is_none()
        && state
            .swarm_editor
            .as_ref()
            .is_some_and(|editor| editor.model_menu.is_some())
    {
        window = window.child(new_research::swarm_editor_model_menu(state, theme));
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
    window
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
        on_key: Some(selection_menu_key),
        ..AppSpec::new(
            "Beale",
            (1040.0, 720.0),
            visual_preview::initial_state,
            view,
        )
    };
    let app = rune::App::new(spec).chrome(rune::Chrome {
        drag_regions: true,
        traffic_lights: if cfg!(target_os = "macos") {
            Some(MACOS_TRAFFIC_LIGHT_ORIGIN)
        } else {
            None
        },
        ..rune::Chrome::DEFAULT
    });
    #[cfg(target_os = "windows")]
    let app = app
        .on_close(|_, _| with_windows_window(window_state::save_now))
        .window_options(rune::WindowOptions {
            borderless: true,
            ..rune::WindowOptions::default()
        })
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
            let swarm_template_result =
                if workspace_poll == 0 && matches!(status, ConnectionStatus::Connected { .. }) {
                    Some(runtime.block_on(sessions::list_swarm_templates(&client, addr)))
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
            if let Some(result) = workspace_result {
                handle.update_if(move |state, _| state.apply_workspace_list(result));
            }
            if let Some(Ok(summaries)) = session_result {
                handle.update_if(move |state, _| {
                    if state.session_summaries == summaries {
                        false
                    } else {
                        state.session_summaries = summaries;
                        true
                    }
                });
            }
            if let Some(Ok(templates)) = swarm_template_result {
                handle.update_if(move |state, _| {
                    if state.custom_swarm_templates == templates {
                        false
                    } else {
                        state.custom_swarm_templates = templates;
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
                                && current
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
            if poll_archive {
                handle.update(|state, _| {
                    refresh_running_swarm(state);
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

#[cfg(test)]
mod tests {
    #[test]
    fn session_swarm_menu_uses_current_names_and_omits_retired_flow() {
        let items = super::selection_menu_items(
            &super::State::default(),
            super::SelectionMenu::SessionSwarm,
        );
        let choices: Vec<_> = items
            .iter()
            .map(|item| (item.value.as_str(), item.label.as_str()))
            .collect();
        assert_eq!(
            choices,
            [
                (beale_swarms::BASIC_ID, "Basic Subagents"),
                (beale_swarms::VDH_VVS_ID, "VDH VVS"),
                (beale_swarms::OAI_948_ID, "OAI 948"),
                ("", "No Subagents"),
            ]
        );
    }

    #[test]
    fn session_swarm_menu_includes_custom_templates() {
        let template = beale_contracts::v1::SwarmTemplate {
            id: "custom:example_review:0123456789abcdef".to_owned(),
            name: "Example Review".to_owned(),
            definition_json: String::new(),
        };
        let state = super::State {
            new_research_swarm_id: template.id.clone(),
            custom_swarm_templates: vec![template.clone()],
            ..Default::default()
        };
        let items = super::selection_menu_items(&state, super::SelectionMenu::SessionSwarm);
        let custom = items.iter().find(|item| item.value == template.id).unwrap();
        assert_eq!(custom.label, template.name);
        assert!(custom.selected);
    }

    fn with_surface_feature(mut state: super::State) -> super::State {
        state.features = super::extensions_view::bundled_features();
        if let Some(feature) = state
            .features
            .iter_mut()
            .find(|item| item.id == beale_surfaces::FEATURE_ID)
        {
            feature.enabled = true;
        }
        state
    }
    use super::*;
    use rune::{Env, Runtime, WheelEvent};

    #[cfg(target_os = "macos")]
    fn show_macos_controls(runtime: &mut Runtime<State>) {
        runtime.set_titlebar_inset(1.0);
    }

    #[test]
    fn automations_navigation_shows_future_details_and_cancel_choice() {
        let mut state = State {
            primary_view: PrimaryView::Home,
            ..State::default()
        };
        state
            .automations
            .jobs
            .push(beale_contracts::v1::AutomationJob {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: uuid::Uuid::new_v4().to_string(),
                workspace_id: uuid::Uuid::new_v4().to_string(),
                title: "Example scheduled research".to_owned(),
                repeat_preset: "day".to_owned(),
                next_run_at_ms: 1_900_000_000_000,
                last_run_at_ms: 1_800_000_000_000,
                canceled: false,
            });
        state
            .automations
            .runs
            .push(beale_contracts::v1::AutomationRun {
                id: uuid::Uuid::new_v4().to_string(),
                job_id: state.automations.jobs[0].id.clone(),
                session_id: String::new(),
                title: "Example active research".to_owned(),
                started_at_ms: 1_800_000_060_000,
                completed_at_ms: 0,
                status: beale_contracts::v1::AutomationRunStatus::Active as i32,
                error: String::new(),
            });
        state
            .automations
            .runs
            .push(beale_contracts::v1::AutomationRun {
                id: uuid::Uuid::new_v4().to_string(),
                job_id: state.automations.jobs[0].id.clone(),
                session_id: uuid::Uuid::new_v4().to_string(),
                title: "Example past research".to_owned(),
                started_at_ms: 1_800_000_000_000,
                completed_at_ms: 1_800_000_030_000,
                status: beale_contracts::v1::AutomationRunStatus::Complete as i32,
                error: String::new(),
            });
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("nav-automations").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Automations);
        assert!(runtime.find("automations-schedule-job").is_some());
        assert!(runtime.find("automations-list-control").is_some());
        assert!(
            runtime
                .find(&format!(
                    "automation-run-active-{}",
                    runtime.state.automations.runs[0].id
                ))
                .is_none()
        );
        assert!(
            runtime
                .find(&format!(
                    "automation-run-past-{}",
                    runtime.state.automations.runs[1].id
                ))
                .is_none()
        );
        let job_key = format!(
            "automation-job-future-{}",
            runtime.state.automations.jobs[0].id
        );
        assert!(runtime.find(&job_key).is_some());
        let (x, y) = runtime.find(&job_key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.automations.selected_id.as_deref(),
            Some(runtime.state.automations.jobs[0].id.as_str()),
        );
        assert!(runtime.find("automations-cancel-series").is_some());
        let (x, y) = runtime.find("automations-cancel-series").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("automations-cancel-dialog").is_some());
    }

    #[test]
    fn automations_selector_shows_one_empty_list_at_a_time() {
        let state = State {
            primary_view: PrimaryView::Automations,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (runs_row, _) = runtime.presented("automations-runs-row").unwrap();
        let (list_control, _) = runtime.presented("automations-list-control").unwrap();
        let (search, _) = runtime.presented("automations-search-runs").unwrap();
        assert_eq!(list_control[0], runs_row[0]);
        assert_eq!(search[0] + search[2], runs_row[0] + runs_row[2]);
        for (index, section) in [(0, "Future"), (1, "Past"), (2, "Active")] {
            runtime.pointer_move(500.0, 500.0);
            runtime.frame(0.0);
            let (x, y) = runtime.find("automations-list-control").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            assert_eq!(
                runtime.state.selection_menu,
                Some(SelectionMenu::AutomationList)
            );
            let (x, y) = runtime
                .find(&format!("selection-menu-item-{index}"))
                .unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            assert_eq!(runtime.state.automations.list.label(), section);
            for other in ["Active", "Future", "Past"] {
                assert_eq!(
                    runtime
                        .find(&format!("automations-{other}-empty"))
                        .is_some(),
                    other == section
                );
            }
            let (row, _) = runtime
                .presented(&format!("automations-{section}-empty"))
                .unwrap();
            let (label, _) = runtime
                .presented(&format!("automations-{section}-empty-label"))
                .unwrap();
            assert_eq!(label[0], row[0] + 29.0);
        }
    }

    #[test]
    fn tracking_rail_destination_is_always_available() {
        let state = State {
            primary_view: PrimaryView::Home,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("nav-tracking").is_some());
        let mut state = State {
            primary_view: PrimaryView::Tracking,
            ..State::default()
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        state.tracking.snapshot = Some(beale_contracts::v1::TrackingResponse {
            subscriptions: vec![beale_contracts::v1::TrackingSubscriptionPoint {
                provider: 1,
                window_id: "weekly".to_owned(),
                label: "Week".to_owned(),
                observed_at_ms: now_ms,
                remaining_percent: 65,
                resets_at_unix: 0,
            }],
            model_days: vec![beale_contracts::v1::TrackingModelDay {
                day_start_ms: now_ms / 86_400_000 * 86_400_000,
                provider: 1,
                method: 1,
                model: "model-example".to_owned(),
                role: "main".to_owned(),
                input_tokens: 100,
                output_tokens: 20,
                duration_ms: 800,
                measured_calls: 1,
                total_calls: 1,
                ..Default::default()
            }],
        });
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("nav-tracking").is_some());
        assert!(runtime.find("tracking-title").is_none());
        assert!(runtime.find("tracking-sidenav").is_some());
        assert!(runtime.find("tracking-tokens-nav").is_some());
        assert!(runtime.find("tracking-metrics").is_some());
        assert!(runtime.find("tracking-agent-filters").is_some());
    }

    #[test]
    fn tracking_day_and_agent_filters_update_the_breakdown() {
        let state = visual_preview::fixture("tracking");
        let mut runtime = Runtime::new(state, view, (1440.0, 1500.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("tracking-model-row-2").is_some());
        let (x, y) = runtime.find("tracking-day-5").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.tracking.selected_day.is_some());
        let selected = runtime.state.tracking.selected_day;
        let (x, y) = runtime.find("tracking-filter-Main").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.tracking.filter,
            tracking_data::AgentFilter::Main
        );
        assert_eq!(runtime.state.tracking.selected_day, selected);
        assert!(runtime.find("tracking-model-row-0").is_some());
        assert!(runtime.find("tracking-model-row-1").is_none());
        let (x, y) = runtime.find("tracking-clear-day").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.tracking.selected_day, None);
        let (x, y) = runtime.find("tracking-filter-Subagents").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("tracking-model-row-1").is_some());
        assert!(runtime.find("tracking-model-row-2").is_none());
        let (x, y) = runtime.find("tracking-day-5").unwrap();
        for _ in 0..2 {
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        }
        assert_eq!(runtime.state.tracking.selected_day, None);
    }

    #[test]
    fn tracking_cards_fit_all_themes_and_responsive_layouts() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            for (width, large) in [(840.0, false), (840.0, true), (1440.0, false)] {
                let mut state = visual_preview::fixture("tracking");
                state.appearance.theme = theme;
                if large {
                    state.appearance.text_size = TextSize::ExtraLarge;
                    state.sidenav_width = SIDENAV_MAX_WIDTH;
                }
                let mut runtime = Runtime::new(state, view, (width, 2400.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                let (header_tab, _) = runtime.presented("header-view-tab").unwrap();
                let (canvas, _) = runtime.presented("header-canvas-toggle").unwrap();
                assert!(
                    header_tab[0] + header_tab[2] <= canvas[0] + 1.0,
                    "Tracking header leaves Canvas reachable at {width}, large={large}"
                );
                let (page, _) = runtime.presented("settings-page").unwrap();
                for key in [
                    "tracking-metrics",
                    "tracking-metric-0",
                    "tracking-metric-3",
                    "tracking-model-card",
                    "tracking-model-chart",
                    "tracking-mix-card",
                    "tracking-model-breakdown",
                    "tracking-agent-filters",
                    "tracking-clear-day",
                ] {
                    let (bounds, _) = runtime.presented(key).unwrap();
                    assert!(
                        bounds[0] >= page[0] - 1.0,
                        "{key} starts inside page at {width}, large={large}"
                    );
                    assert!(
                        bounds[0] + bounds[2] <= page[0] + page[2] + 1.0,
                        "{key} ends inside page at {width}, large={large}: {bounds:?}, page={page:?}"
                    );
                }
                let (trend, _) = runtime.presented("tracking-model-card").unwrap();
                let (mix, _) = runtime.presented("tracking-mix-card").unwrap();
                if width > 1000.0 {
                    assert!((trend[1] - mix[1]).abs() < 1.0);
                } else {
                    assert!(mix[1] >= trend[1] + trend[3]);
                }
            }
        }
    }

    #[test]
    fn titled_view_tabs_fit_with_the_sidenav_open_at_minimum_width() {
        for (scene, title_key, tabs_key) in [
            (
                "tracking",
                "token-tracking-view-title",
                "tracking-agent-filters",
            ),
            ("features", "features-view-title", "feature-view-tabs"),
            ("plugins", "plugins-view-title", "plugin-view-tabs"),
            ("safety", "safety-view-title", "safety-view-tabs"),
            (
                "appearance",
                "appearance-view-title",
                "appearance-view-tabs",
            ),
            ("providers", "providers-view-title", "provider-tab-group"),
            ("archive", "archive-view-title", "archive-view-tabs"),
            ("fleet", "app-servers-view-title", "fleet-view-tabs"),
            ("vms", "compute-resources-view-title", "fleet-view-tabs"),
            (
                "research-tools",
                "research-tools-view-title",
                "fleet-view-tabs",
            ),
        ] {
            let mut state = visual_preview::fixture(scene);
            state.appearance.text_size = TextSize::ExtraLarge;
            state.sidenav_visible = true;
            state.sidenav_width = SIDENAV_MAX_WIDTH;
            let mut runtime = Runtime::new(state, view, (840.0, 900.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (page, _) = runtime.presented("settings-page").unwrap();
            if scene == "vms" {
                let (button, _) = runtime.presented("fleet-add-compute-resource").unwrap();
                assert!(button[0] >= page[0] - 1.0);
                assert!(button[0] + button[2] <= page[0] + page[2] + 1.0);
            }
            for key in [title_key, tabs_key] {
                let (rect, _) = runtime.presented(key).unwrap();
                assert!(
                    rect[0] >= page[0] - 1.0,
                    "{scene}: {key} starts outside page"
                );
                assert!(
                    rect[0] + rect[2] <= page[0] + page[2] + 1.0,
                    "{scene}: {key} ends outside page: {rect:?}, page={page:?}"
                );
            }
            let (title, _) = runtime.presented(title_key).unwrap();
            let (tabs, _) = runtime.presented(tabs_key).unwrap();
            assert!(
                title[0] + title[2] + 8.0 <= tabs[0] || title[1] + title[3] <= tabs[1],
                "{scene}: title overlaps tabs: {title:?}, {tabs:?}"
            );
            let auxiliary = match scene {
                "tracking" => Some("tracking-clear-day"),
                "plugins" => Some("plugin-add-source"),
                "fleet" => Some("fleet-add-server"),
                "appearance" => Some("color-theme-control"),
                _ => None,
            };
            if let Some(key) = auxiliary {
                let (rect, _) = runtime.presented(key).unwrap();
                assert!(
                    rect[0] >= page[0] - 1.0,
                    "{scene}: {key} starts outside page"
                );
                assert!(
                    rect[0] + rect[2] <= page[0] + page[2] + 1.0,
                    "{scene}: {key} ends outside page: {rect:?}, page={page:?}"
                );
            }
        }
    }

    #[test]
    fn automation_sections_show_five_rows_until_expanded() {
        for section in ["active", "future", "past"] {
            let mut state = State {
                primary_view: PrimaryView::Automations,
                ..State::default()
            };
            state.automations.list = match section {
                "active" => automations_view::AutomationList::Active,
                "past" => automations_view::AutomationList::Past,
                _ => automations_view::AutomationList::Future,
            };
            for index in 1..=6 {
                let id = format!("00000000-0000-4000-8000-{index:012x}");
                if section == "future" {
                    state
                        .automations
                        .jobs
                        .push(beale_contracts::v1::AutomationJob {
                            id,
                            session_id: uuid::Uuid::new_v4().to_string(),
                            workspace_id: uuid::Uuid::new_v4().to_string(),
                            title: format!("Example job {index}"),
                            repeat_preset: "day".to_owned(),
                            next_run_at_ms: 1_900_000_000_000,
                            last_run_at_ms: 1_800_000_000_000,
                            canceled: false,
                        });
                } else {
                    let active = section == "active";
                    state
                        .automations
                        .runs
                        .push(beale_contracts::v1::AutomationRun {
                            id,
                            job_id: uuid::Uuid::new_v4().to_string(),
                            session_id: if active {
                                String::new()
                            } else {
                                uuid::Uuid::new_v4().to_string()
                            },
                            title: format!("Example run {index}"),
                            started_at_ms: 1_800_000_000_000,
                            completed_at_ms: if active { 0 } else { 1_800_000_030_000 },
                            status: if active {
                                beale_contracts::v1::AutomationRunStatus::Active as i32
                            } else {
                                beale_contracts::v1::AutomationRunStatus::Complete as i32
                            },
                            error: String::new(),
                        });
                }
            }
            let sixth = format!(
                "automation-{}-{section}-00000000-0000-4000-8000-000000000006",
                if section == "future" { "job" } else { "run" }
            );
            let fifth = format!(
                "automation-{}-{section}-00000000-0000-4000-8000-000000000005",
                if section == "future" { "job" } else { "run" }
            );
            let toggle = format!("automations-{section}-toggle");
            let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert!(runtime.find(&fifth).is_some());
            assert!(runtime.find(&sixth).is_none());
            let (x, y) = runtime.find(&toggle).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);
            assert!(runtime.find(&sixth).is_some());
            let (x, y) = runtime.find(&toggle).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);
            assert!(runtime.find(&sixth).is_none());
        }
    }

    #[test]
    fn safety_tabs_show_editable_host_rules_without_shields() {
        let state = State {
            primary_view: PrimaryView::Settings,
            settings_section: SettingsSection::Safety,
            permission_loaded: true,
            permission_rules: vec![
                beale_contracts::v1::PermissionRule {
                    id: "auto-scope".to_owned(),
                    stage: beale_contracts::v1::ReviewStage::AutoReview as i32,
                    title: "Recorded research scope".to_owned(),
                    instruction: "Deny clear scope violations.".to_owned(),
                    enabled: true,
                },
                beale_contracts::v1::PermissionRule {
                    id: "guardian-risk".to_owned(),
                    stage: beale_contracts::v1::ReviewStage::Guardian as i32,
                    title: "Concrete risk".to_owned(),
                    instruction: "Deny ambiguous deletion.".to_owned(),
                    enabled: false,
                },
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let tabs = runtime.presented("safety-view-tabs").unwrap().0;
        let add = runtime.presented("permission-add-auto-review").unwrap().0;
        let card = runtime.presented("permission-rules-card").unwrap().0;
        assert!(runtime.find("permission-rules-heading").is_none());
        assert!(runtime.find("permission-rules-description").is_none());
        assert!(tabs[0] + tabs[2] <= add[0]);
        assert!((tabs[1] + tabs[3] * 0.5 - add[1] - add[3] * 0.5).abs() < 2.0);
        assert!(add[1] + add[3] <= card[1]);
        assert!(runtime.find("permission-add-auto-review").is_some());
        assert!(runtime.find("permission-add-guardian").is_none());
        assert!(runtime.presented("permission-toggle-auto-scope").is_some());
        assert!(
            runtime
                .presented("permission-toggle-guardian-risk")
                .is_none()
        );
        let (x, y) = runtime.find("safety-guardian").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let tabs = runtime.presented("safety-view-tabs").unwrap().0;
        let card = runtime.presented("permission-rules-card").unwrap().0;
        let (add, _) = runtime.presented("permission-add-guardian").unwrap();
        assert!(tabs[0] + tabs[2] <= add[0]);
        assert!((tabs[1] + tabs[3] * 0.5 - add[1] - add[3] * 0.5).abs() < 2.0);
        assert!(add[1] + add[3] <= card[1]);
        assert!(
            runtime
                .presented("permission-toggle-guardian-risk")
                .is_some()
        );
        assert_eq!(
            runtime
                .presented("permission-edit-guardian-risk")
                .unwrap()
                .0[2],
            30.0
        );
        assert_eq!(
            runtime
                .presented("permission-toggle-guardian-risk")
                .unwrap()
                .0[2],
            38.0
        );
        assert!(
            runtime
                .presented("permission-toggle-guardian-risk-thumb")
                .is_some()
        );
        let (x, y) = runtime.find("permission-edit-guardian-risk").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.permission_name_edit.text, "Concrete risk");
        assert_eq!(
            runtime.state.permission_description_edit.text,
            "Deny ambiguous deletion."
        );
        assert!(runtime.presented("permission-edit-dialog").is_some());
        assert!(runtime.presented("permission-name-input").is_some());
        assert!(runtime.presented("permission-description-input").is_some());
        assert!(runtime.presented("permission-rule-input").is_none());
        assert!(runtime.presented("safety-shields").is_none());
        runtime.update(|state, _| state.permission_name_edit.clear());
        runtime.frame(0.0);
        let (x, y) = runtime.find("permission-edit-save").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.presented("permission-edit-error").is_some());
        let (x, y) = runtime.find("permission-edit-cancel").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.permission_edit_id.is_none());
        let (x, y) = runtime.find("permission-add-guardian").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.permission_creating);
        assert!(runtime.state.permission_name_edit.text.is_empty());
        assert!(runtime.state.permission_description_edit.text.is_empty());
        assert!(runtime.presented("permission-edit-dialog").is_some());
        let (x, y) = runtime.find("permission-edit-cancel").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.permission_creating);
    }

    #[test]
    fn settings_scrollbar_tracks_overflow_and_can_reach_the_bottom() {
        let state = State {
            settings_section: SettingsSection::Appearance,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        let position = runtime.state.settings_scroll.position();
        let metrics = runtime.state.settings_scroll.metrics();
        assert!(position.max[1] > 0.0, "{position:?}");
        assert!(metrics.0 > 0.0 && metrics.1 > 0.0, "{metrics:?}");
        assert!(metrics.2 < metrics.0, "thumb leaves room to travel");
        let (bar, _) = runtime.presented("settings-scrollbar").unwrap();
        let (surface, _) = runtime.presented("content-surface").unwrap();
        assert_eq!(bar[1], surface[1], "bar meets the panel top");
        assert_eq!(
            bar[1] + bar[3],
            surface[1] + surface[3],
            "bar meets the panel bottom"
        );
        assert_eq!(
            bar[0] + bar[2],
            surface[0] + surface[2],
            "bar meets the panel right"
        );
        let (down, _) = runtime.presented("settings-scroll-down").unwrap();
        let (up, _) = runtime.presented("settings-scroll-up").unwrap();
        let (track, _) = runtime.presented("settings-scrollbar-track").unwrap();
        for rect in [up, track, down] {
            runtime.pointer_move(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
            assert_eq!(runtime.cursor(), Cursor::Default);
        }
        let click = |runtime: &mut Runtime<State>, rect: [f32; 4]| {
            let x = rect[0] + rect[2] / 2.0;
            let y = rect[1] + rect[3] / 2.0;
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);
        };
        click(&mut runtime, down);
        assert!(runtime.state.settings_scroll.position().offset[1] > 0.0);
        click(&mut runtime, up);
        assert!(runtime.state.settings_scroll.position().offset[1] < 1.0);
        runtime.pointer_down(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.pointer_up(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime.state.settings_scroll.position().offset[1] > position.max[1] * 0.9,
            "track click jumps near bottom"
        );
        let (thumb, _) = runtime.presented("settings-scrollbar-thumb").unwrap();
        let thumb_x = thumb[0] + thumb[2] / 2.0;
        let thumb_y = thumb[1] + thumb[3] / 2.0;
        runtime.pointer_move(thumb_x, thumb_y);
        assert_eq!(runtime.cursor(), Cursor::Default);
        runtime.pointer_down(thumb_x, thumb_y);
        runtime.pointer_move(thumb_x, track[1] + 6.0);
        runtime.pointer_up(thumb_x, track[1] + 6.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime.state.settings_scroll.position().offset[1] < position.max[1] * 0.1,
            "thumb drag reaches top"
        );
        runtime.update(|state, _| state.settings_section = SettingsSection::Safety);
        runtime.frame(0.0);
        runtime.frame(0.0);
        assert!(runtime.state.settings_scroll.position().max[1] <= 1.0);
        assert_eq!(runtime.state.settings_scroll.metrics().1, 0.0);
    }

    #[test]
    fn settings_wheel_glides_notched_steps_and_preserves_precise_scrolling() {
        let state = State {
            settings_section: SettingsSection::Appearance,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        let (viewport, _) = runtime.presented("settings-scroll").unwrap();
        let x = viewport[0] + viewport[2] / 2.0;
        let y = viewport[1] + viewport[3] / 2.0;
        runtime.wheel_event(WheelEvent::new(0.0, -120.0).at(x, y));
        runtime.frame(1.0 / 60.0);
        let first = runtime.state.settings_scroll.position().offset[1];
        assert!(
            first > 0.0 && first < 120.0,
            "notched wheel glides: {first}"
        );
        for _ in 0..30 {
            runtime.frame(1.0 / 60.0);
        }
        let settled = runtime.state.settings_scroll.position().offset[1];
        assert!((settled - 120.0).abs() < 2.0, "glide settles: {settled}");
        runtime.wheel_event(WheelEvent::new(0.0, -30.0).at(x, y).precise(true));
        runtime.frame(1.0 / 60.0);
        assert!(
            (runtime.state.settings_scroll.position().offset[1] - 150.0).abs() < 2.0,
            "precise wheel follows its delta"
        );
    }

    #[test]
    fn selecting_a_provider_updates_the_detail() {
        let mut runtime = Runtime::new(
            State {
                settings_section: SettingsSection::Providers,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.presented("provider-daybreak-mode").is_some());
        let (x, y) = runtime.find("provider-xai").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.selected, Provider::Xai);
        assert!(runtime.find("provider-detail-xai").is_some());
        assert!(runtime.find("provider-detail-openai").is_none());
        assert!(runtime.find("provider-daybreak-mode").is_none());

        let (x, y) = runtime.find("settings-appearance").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("settings-providers").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.selected, Provider::Anthropic);
        assert!(runtime.find("provider-detail-anthropic").is_some());
    }

    #[test]
    fn appearance_theme_and_heat_color_controls_update_state() {
        let state = State {
            settings_section: SettingsSection::Appearance,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 800.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        assert!(runtime.find("appearance-color-header").is_some());
        assert!(runtime.find("appearance-theme-group").is_none());
        assert!(runtime.find("heat-theme-dark").is_none());
        assert!(runtime.find("heat-reset").is_none());
        assert!(runtime.find("heat-revert-low").is_none());
        let (x, y) = runtime.find("color-theme-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("selection-menu-item-0").is_some());
        runtime.key(KeyEvent {
            key: Key::Home,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        runtime.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert_eq!(runtime.state.appearance.theme, AppearanceTheme::Light);
        assert_eq!(runtime.state.heat_edits[0].text, "#e6ce7f");
        runtime.update(|state, _| {
            let edit = &mut state.heat_edits[0];
            edit.focused = true;
            edit.anchor = 0;
            edit.focus = edit.text.len();
        });
        runtime.frame(0.0);
        runtime.paste("#123456");
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .state
                .appearance
                .heat_color(AppearanceTheme::Light, HeatLevel::Low),
            "#123456"
        );
        assert_eq!(
            runtime
                .state
                .appearance
                .heat_color(AppearanceTheme::Dark, HeatLevel::Low),
            "#857300"
        );
        assert!(runtime.find("heat-revert-low").is_some());
        assert!(runtime.find("heat-revert-medium").is_none());
        runtime.update(|state, _| {
            state.appearance.set_heat_color(
                AppearanceTheme::Light,
                HeatLevel::Medium,
                Some("#123456".to_owned()),
            );
            state.sync_heat_edits();
        });
        runtime.frame(0.0);
        assert!(runtime.find("heat-revert-medium").is_some());
        let (x, y) = runtime.find("heat-revert-low").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .state
                .appearance
                .heat_color(AppearanceTheme::Light, HeatLevel::Low),
            "#e6ce7f"
        );
        assert_eq!(runtime.state.heat_edits[0].text, "#e6ce7f");
        assert!(runtime.find("heat-revert-low").is_none());
        assert!(runtime.find("heat-revert-medium").is_some());
        assert_eq!(
            runtime
                .state
                .appearance
                .heat_color(AppearanceTheme::Light, HeatLevel::Medium),
            "#123456"
        );
    }

    #[test]
    fn appearance_heat_rows_fit_min_window_with_wide_sidenav() {
        let mut state = State {
            settings_section: SettingsSection::Appearance,
            sidenav_width: SIDENAV_MAX_WIDTH,
            appearance: AppearancePreferences {
                theme: AppearanceTheme::Light,
                text_size: TextSize::Large,
                ..AppearancePreferences::default()
            },
            ..State::default()
        };
        state.appearance.set_heat_color(
            AppearanceTheme::Light,
            HeatLevel::Low,
            Some("#123456".to_owned()),
        );
        state.sync_heat_edits();
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (page, _) = runtime.presented("settings-page").unwrap();
        assert!(page[0] + page[2] <= 832.0, "page fits minimum window");
        for level in HeatLevel::ALL {
            let key = format!("heat-level-{}", level.name().to_ascii_lowercase());
            let (row, _) = runtime.presented(&key).unwrap();
            assert!(row[0] + row[2] <= page[0] + page[2], "{key} fits page");
        }
        assert!(runtime.find("heat-revert-low").is_some());
        assert!(runtime.find("heat-revert-medium").is_none());
    }

    #[test]
    fn theme_palette_edit_and_revert_update_active_colors() {
        let mut state = State {
            settings_section: SettingsSection::Appearance,
            appearance: AppearancePreferences {
                theme: AppearanceTheme::Light,
                ..AppearancePreferences::default()
            },
            ..State::default()
        };
        state.sync_color_edits();
        let mut runtime = Runtime::new(state, view, (1040.0, 1300.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("appearance-theme-palette").is_some());
        assert!(runtime.find("palette-revert-panel").is_none());
        runtime.update(|state, _| {
            let edit = &mut state.palette_edits[PaletteColor::Panel.index()];
            edit.focused = true;
            edit.anchor = 0;
            edit.focus = edit.text.len();
        });
        runtime.frame(0.0);
        runtime.paste("#123456");
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .state
                .appearance
                .palette_color(AppearanceTheme::Light, PaletteColor::Panel),
            "#123456"
        );
        assert_eq!(
            runtime.state.appearance.style().color("#0d0d0d"),
            rune::color::hex("#123456").unwrap()
        );
        assert!(runtime.find("palette-revert-panel").is_some());
        assert!(runtime.find("palette-revert-card").is_none());
        let (x, y) = runtime.find("palette-revert-panel").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .state
                .appearance
                .palette_color(AppearanceTheme::Light, PaletteColor::Panel),
            AppearanceTheme::Light.palette().panel
        );
        assert_eq!(
            runtime.state.palette_edits[PaletteColor::Panel.index()].text,
            AppearanceTheme::Light.palette().panel
        );
        assert!(runtime.find("palette-revert-panel").is_none());
    }

    #[test]
    fn color_swatches_open_selector_and_drag_changes_only_the_selected_color() {
        let mut state = State {
            settings_section: SettingsSection::Appearance,
            sidenav_width: SIDENAV_MAX_WIDTH,
            appearance: AppearancePreferences {
                theme: AppearanceTheme::Light,
                ..AppearancePreferences::default()
            },
            ..State::default()
        };
        state.sync_color_edits();
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let (x, y) = runtime.find("heat-swatch-low").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let (menu, _) = runtime.presented("color-picker-menu").unwrap();
        let (page, _) = runtime.presented("settings-page").unwrap();
        assert!(menu[0] >= 8.0 && menu[0] + menu[2] <= 832.0);
        assert!(menu[1] >= 8.0 && menu[1] + menu[3] <= 592.0);
        assert!(menu[0] >= page[0] && menu[0] + menu[2] <= page[0] + page[2]);
        let (area, _) = runtime.presented("color-picker-area").unwrap();
        assert!(runtime.find("color-picker-area-overlay").is_some());
        let before = runtime.state.color_picker.as_ref().unwrap().hsv;
        runtime.pointer_down(area[0] + area[2] * 0.75, area[1] + area[3] * 0.2);
        runtime.pointer_move(area[0] + area[2] * 0.8, area[1] + area[3] * 0.25);
        runtime.frame(0.0);
        assert_ne!(
            runtime.state.color_picker.as_ref().unwrap().hsv,
            before,
            "picker drag changed HSV"
        );
        runtime.pointer_up(area[0] + area[2] * 0.8, area[1] + area[3] * 0.25);
        runtime.frame(0.0);
        let picked = runtime
            .state
            .appearance
            .heat_color(AppearanceTheme::Light, HeatLevel::Low);
        assert_ne!(picked, "#e6ce7f");
        assert_eq!(runtime.state.heat_edits[0].text, picked);
        assert_eq!(
            runtime
                .state
                .appearance
                .heat_color(AppearanceTheme::Light, HeatLevel::Medium),
            "#ce9564"
        );
        assert!(runtime.find("heat-revert-low").is_some());
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("color-picker-menu").is_none());
    }

    #[test]
    fn theme_swatch_picker_updates_palette_and_hex_field() {
        let mut state = State {
            settings_section: SettingsSection::Appearance,
            appearance: AppearancePreferences {
                theme: AppearanceTheme::Light,
                ..AppearancePreferences::default()
            },
            ..State::default()
        };
        state.sync_color_edits();
        let mut runtime = Runtime::new(state, view, (1040.0, 1300.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("palette-swatch-panel").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("color-picker-hue").is_some());
        let (hue, _) = runtime.presented("color-picker-hue").unwrap();
        runtime.pointer_down(hue[0] + hue[2] * 0.65, hue[1] + hue[3] * 0.5);
        runtime.pointer_up(hue[0] + hue[2] * 0.65, hue[1] + hue[3] * 0.5);
        runtime.frame(0.0);
        let (area, _) = runtime.presented("color-picker-area").unwrap();
        runtime.pointer_down(area[0] + area[2] * 0.8, area[1] + area[3] * 0.1);
        runtime.pointer_up(area[0] + area[2] * 0.8, area[1] + area[3] * 0.1);
        runtime.frame(0.0);
        let picked = runtime
            .state
            .appearance
            .palette_color(AppearanceTheme::Light, PaletteColor::Panel);
        assert_ne!(picked, "#ffffff");
        assert_eq!(
            runtime.state.palette_edits[PaletteColor::Panel.index()].text,
            picked
        );
        assert_eq!(
            runtime
                .state
                .appearance
                .palette_color(AppearanceTheme::Dark, PaletteColor::Panel),
            AppearanceTheme::Dark.palette().panel
        );
    }

    #[test]
    fn appearance_text_controls_switch_fonts_and_scale() {
        let state = State {
            settings_section: SettingsSection::Appearance,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 800.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let (x, y) = runtime.find("appearance-tab-typography").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.appearance_tab, AppearanceTab::Typography);
        assert!(runtime.find("appearance-font-options").is_some());
        assert!(runtime.find("appearance-text-sample").is_some());
        assert!(runtime.find("appearance-sample-card").is_some());
        assert!(runtime.find("appearance-font-group").is_none());
        assert!(runtime.find("appearance-color-header").is_none());
        assert!(runtime.find("color-theme-control").is_some());
        for key in ["appearance-font-control", "appearance-size-control"] {
            let (button, _) = runtime.presented(key).unwrap();
            assert!(button[2] < 144.0, "{key} fits its value: {button:?}");
        }

        let (x, y) = runtime.find("appearance-font-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let font_items = selection_menu_items(&runtime.state, SelectionMenu::InterfaceFont);
        assert_eq!(font_items.len(), 2);
        assert!(font_items[0].selected);
        for _ in 0..20 {
            runtime.frame(1.0 / 60.0);
        }
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.appearance.interface_font,
            InterfaceFont::System
        );
        assert_eq!(
            runtime.font_families(),
            desktop_fonts::families(InterfaceFont::System)
        );

        let (x, y) = runtime.find("appearance-size-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let size_items = selection_menu_items(&runtime.state, SelectionMenu::TextSize);
        assert_eq!(
            size_items
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["Extra Small", "Small", "Standard", "Large", "Extra Large"]
        );
        for _ in 0..20 {
            runtime.frame(1.0 / 60.0);
        }
        let (x, y) = runtime.find("selection-menu-item-4").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.appearance.text_size, TextSize::ExtraLarge);
        for (preset, expected) in TextSize::ALL
            .into_iter()
            .zip([11.2, 12.6, 12.88, 15.4, 16.8])
        {
            let _scope = RenderTextSizeScope::enter(preset);
            assert!((ui_font(14.0, 400.0).size - expected).abs() < 0.001);
        }
        assert!((ui_font(14.0, 400.0).size - 12.88).abs() < 0.001);
    }

    #[test]
    fn appearance_text_options_fit_extra_large_at_minimum_width() {
        let state = State {
            settings_section: SettingsSection::Appearance,
            appearance_tab: AppearanceTab::Typography,
            sidenav_width: SIDENAV_MAX_WIDTH,
            appearance: AppearancePreferences {
                text_size: TextSize::ExtraLarge,
                ..AppearancePreferences::default()
            },
            // The operator kept the sidenav open after the window narrowed.
            window_narrow: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        let (page, _) = runtime.presented("settings-page").unwrap();
        let (tabs, _) = runtime.presented("appearance-view-tabs").unwrap();
        let (theme, _) = runtime.presented("color-theme-selector").unwrap();
        let (options, _) = runtime.presented("appearance-font-options").unwrap();
        let (sample, _) = runtime.presented("appearance-text-sample").unwrap();
        assert!(
            tabs[1] + tabs[3] <= theme[1],
            "theme selector clears tabs: page={page:?}, tabs={tabs:?}, theme={theme:?}"
        );
        assert!(theme[0] + theme[2] <= page[0] + page[2]);
        assert!(options[0] + options[2] <= page[0] + page[2]);
        for key in ["appearance-font-control", "appearance-size-control"] {
            let (button, _) = runtime.presented(key).unwrap();
            assert!(
                button[0] + button[2] <= options[0] + options[2],
                "{key} fits form"
            );
        }
        assert!(sample[0] + sample[2] <= page[0] + page[2]);
        assert!(options[1] + options[3] < sample[1]);
    }

    #[test]
    fn provider_details_fill_the_tab_area_at_narrow_and_wide_sizes() {
        for width in [840.0, 1040.0, 1320.0] {
            let state = State {
                selected: Provider::OpenAi,
                settings_section: SettingsSection::Providers,
                appearance: AppearancePreferences {
                    text_size: TextSize::Large,
                    ..AppearancePreferences::default()
                },
                ..State::default()
            };
            let mut runtime = Runtime::new(state, view, (width, 1800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (page, _) = runtime.presented("settings-page").unwrap();
            assert!(page[0] + page[2] <= width - 8.0, "page fits window");
            for key in [
                "provider-detail-openai",
                "provider-view-header",
                "provider-authentication",
                "provider-model-defaults",
                "provider-daybreak-mode",
            ] {
                let (area, _) = runtime.presented(key).unwrap();
                assert!((area[0] - page[0]).abs() < 1.0, "{key} left edge");
                assert!(
                    (area[0] + area[2] - page[0] - page[2]).abs() < 1.0,
                    "{key} right edge"
                );
            }
        }
    }

    #[test]
    fn configured_provider_tabs_show_status_dots() {
        let mut state = visual_preview::fixture("custom");
        state.auth_status[Provider::Anthropic.index()].subscription = true;
        let mut runtime = Runtime::new(state, view, (1440.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for provider in [Provider::OpenAi, Provider::Anthropic, Provider::Custom] {
            let (tab, _) = runtime
                .presented(&format!("provider-{}", provider.key()))
                .unwrap();
            let (dot, _) = runtime
                .presented(&format!("provider-configured-{}", provider.key()))
                .unwrap();
            assert_eq!([dot[2], dot[3]], [7.0, 7.0]);
            assert!(dot[0] + dot[2] <= tab[0] + tab[2]);
            assert!(tab[0] + tab[2] - dot[0] - dot[2] <= 3.0);
            assert!(dot[1] >= tab[1]);
            assert!(dot[1] - tab[1] <= 3.0);
        }
        for provider in [Provider::Xai, Provider::Zai, Provider::OpenRouter] {
            assert!(
                runtime
                    .find(&format!("provider-configured-{}", provider.key()))
                    .is_none()
            );
        }
        let (x, y) = runtime.find("provider-configured-openai").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.selected, Provider::OpenAi);
        runtime.update(|state, _| {
            state.auth_status[Provider::OpenAi.index()].api_key = false;
            state.custom_providers[0].api_key_configured = false;
        });
        runtime.frame(0.0);
        assert!(runtime.find("provider-configured-openai").is_none());
        assert!(runtime.find("provider-configured-custom").is_none());
    }

    #[test]
    fn default_provider_switch_sits_in_the_selected_provider_header() {
        let state = State {
            settings_section: SettingsSection::Providers,
            auth_loaded: true,
            lead_provider: Some(Provider::Xai),
            auth_status: [
                AuthStatus::default(),
                AuthStatus {
                    api_key: true,
                    ..AuthStatus::default()
                },
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (tabs, _) = runtime.presented("provider-view-tabs").unwrap();
        let (header, _) = runtime.presented("provider-view-header").unwrap();
        let (button, _) = runtime.presented("provider-default-toggle").unwrap();
        let (off_thumb, _) = runtime.presented("provider-default-toggle-thumb").unwrap();
        assert!(header[1] - tabs[1] - tabs[3] <= 32.0);
        assert!(button[0] >= header[0] + header[2] / 2.0);
        assert!(button[0] + button[2] <= header[0] + header[2] - 13.0);
        assert!(button[1] >= header[1] + 13.0);
        assert!(button[1] + button[3] <= header[1] + header[3] - 13.0);
        assert!(runtime.find("selection-menu").is_none());
        runtime.update(|state, _| state.lead_provider = Some(Provider::OpenAi));
        runtime.frame(1.0);
        let (on_thumb, _) = runtime.presented("provider-default-toggle-thumb").unwrap();
        assert!(on_thumb[0] > off_thumb[0]);
    }

    #[test]
    fn custom_provider_panel_fits_narrow_window() {
        let state = State {
            settings_section: SettingsSection::Providers,
            selected: Provider::Custom,
            custom_providers: vec![beale_contracts::v1::CustomProvider {
                id: "custom-example".to_owned(),
                name: "Example API".to_owned(),
                base_url: "http://127.0.0.1:12345/v1".to_owned(),
                models: vec![beale_contracts::v1::ModelEntry {
                    id: "example-model".to_owned(),
                    display_name: "Example Model".to_owned(),
                }],
                lead_model: "example-model".to_owned(),
                small_model: "example-model".to_owned(),
                reasoning: false,
                api_key_configured: false,
            }],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (page, _) = runtime.presented("settings-page").unwrap();
        let (detail, _) = runtime.presented("custom-provider-detail").unwrap();
        assert!(page[0] + page[2] <= 832.0);
        assert!((detail[0] - page[0]).abs() < 1.0);
        assert!((detail[0] + detail[2] - page[0] - page[2]).abs() < 1.0);
        assert!(runtime.find("custom-provider-custom-example").is_some());
        let (card, _) = runtime.presented("custom-provider-custom-example").unwrap();
        let (button, _) = runtime
            .presented("custom-provider-default-custom-example")
            .unwrap();
        assert!(
            runtime
                .find("custom-provider-default-custom-example-thumb")
                .is_some()
        );
        assert!(button[0] > card[0] + card[2] / 2.0);
        assert!(button[0] + button[2] <= card[0] + card[2] - 15.0);
        runtime.update(|state, _| {
            state.sidenav_visible = true;
            state.sidenav_width = SIDENAV_MAX_WIDTH;
            state.appearance.text_size = TextSize::ExtraLarge;
        });
        runtime.frame(0.0);
        let (card, _) = runtime.presented("custom-provider-custom-example").unwrap();
        let (button, _) = runtime
            .presented("custom-provider-default-custom-example")
            .unwrap();
        assert!(button[0] + button[2] <= card[0] + card[2] - 15.0);
    }

    #[test]
    fn model_menu_closes_on_escape_and_outside_press() {
        let state = State {
            settings_section: SettingsSection::Providers,
            auth_loaded: true,
            auth_status: [
                AuthStatus {
                    subscription: true,
                    ..AuthStatus::default()
                },
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
            ],
            model_catalogs: [
                Some(ModelCatalog {
                    models: vec![
                        provider_models::ModelEntry {
                            id: "example-lead".to_owned(),
                            name: "Example Lead".to_owned(),
                        },
                        provider_models::ModelEntry {
                            id: "example-small".to_owned(),
                            name: "Example Small".to_owned(),
                        },
                    ],
                    lead: "example-lead".to_owned(),
                    small: "example-small".to_owned(),
                }),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let detail_before = runtime.find("provider-detail-openai").unwrap();
        let (x, y) = runtime.find("choose-lead-model").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("selection-menu-item-1").is_some());
        let (menu_rect, _) = runtime.presented("selection-menu").unwrap();
        assert!(menu_rect[0] >= 0.0 && menu_rect[0] + menu_rect[2] <= 1040.0);
        assert!(menu_rect[1] >= 0.0 && menu_rect[1] + menu_rect[3] <= 720.0);
        assert_eq!(
            runtime.find("provider-detail-openai").unwrap(),
            detail_before
        );
        runtime.key(KeyEvent {
            key: Key::Down,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert_eq!(runtime.state.menu_cursor, 1);
        runtime.key(KeyEvent {
            key: Key::Home,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert_eq!(runtime.state.menu_cursor, 0);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("selection-menu").is_none());
        let (x, y) = runtime.find("choose-lead-model").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.pointer_down(10.0, 300.0);
        runtime.pointer_up(10.0, 300.0);
        runtime.frame(0.0);
        assert!(runtime.find("selection-menu").is_none());
    }

    #[test]
    fn saving_one_model_keeps_both_selectors_in_place() {
        let state = State {
            settings_section: SettingsSection::Providers,
            auth_loaded: true,
            auth_status: [
                AuthStatus {
                    subscription: true,
                    ..AuthStatus::default()
                },
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
            ],
            model_catalogs: [
                Some(ModelCatalog {
                    models: vec![provider_models::ModelEntry {
                        id: "example-model".to_owned(),
                        name: "Example Model".to_owned(),
                    }],
                    lead: "example-model".to_owned(),
                    small: "example-model".to_owned(),
                }),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let lead_before = runtime.presented("choose-lead-model").unwrap().0;
        let small_before = runtime.presented("choose-small-model").unwrap().0;
        let group = runtime.presented("provider-model-defaults").unwrap().0;
        assert!(lead_before[0] + lead_before[2] <= group[0] + group[2]);
        assert!(small_before[0] + small_before[2] <= group[0] + group[2]);

        runtime.update(|state, _| state.model_saving = true);
        runtime.frame(0.0);
        assert_eq!(
            runtime.presented("choose-lead-model").unwrap().0,
            lead_before
        );
        assert_eq!(
            runtime.presented("choose-small-model").unwrap().0,
            small_before
        );

        let (x, y) = runtime.find("choose-small-model").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("selection-menu").is_none());
    }

    #[test]
    fn source_priority_defaults_to_subscription_without_refresh_control() {
        let mut status = AuthStatus {
            api_key: true,
            ..AuthStatus::default()
        };
        assert_eq!(effective_model_method(&status), AuthMethod::ApiKey);
        status.subscription = true;
        assert_eq!(effective_model_method(&status), AuthMethod::Subscription);
        status.source_priority = AuthMethod::ApiKey;
        assert_eq!(effective_model_method(&status), AuthMethod::ApiKey);
        status.api_key = false;
        assert_eq!(effective_model_method(&status), AuthMethod::Subscription);
        status.api_key = true;

        let state = State {
            settings_section: SettingsSection::Providers,
            auth_loaded: true,
            auth_status: std::array::from_fn(|index| {
                if index == 0 {
                    status.clone()
                } else {
                    AuthStatus::default()
                }
            }),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("provider-view-header").is_some());
        assert!(runtime.find("refresh-provider-models").is_none());
        assert!(runtime.find("source-priority-control").is_some());
        let items = selection_menu_items(
            &runtime.state,
            SelectionMenu::SourcePriority {
                provider: Provider::OpenAi,
            },
        );
        assert_eq!(items.len(), 2);
        assert!(!items[0].selected);
        assert!(items[1].selected);
        assert!(runtime.find("choose-lead-model").is_none());
    }

    #[test]
    fn long_model_menu_reveals_selected_item() {
        let models = (0..25)
            .map(|index| provider_models::ModelEntry {
                id: format!("example-model-{index}"),
                name: format!("Example Model {index}"),
            })
            .collect();
        let state = State {
            settings_section: SettingsSection::Providers,
            auth_loaded: true,
            auth_status: [
                AuthStatus {
                    subscription: true,
                    ..AuthStatus::default()
                },
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
            ],
            model_catalogs: [
                Some(ModelCatalog {
                    models,
                    lead: "example-model-20".to_owned(),
                    small: "example-model-0".to_owned(),
                }),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("choose-lead-model").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..3 {
            runtime.frame(0.0);
        }
        assert_eq!(runtime.state.menu_cursor, 20);
        let (menu_rect, _) = runtime.presented("selection-menu").unwrap();
        let (viewport_rect, _) = runtime.presented("selection-menu-scroll").unwrap();
        let (selected_rect, _) = runtime.presented("selection-menu-item-20").unwrap();
        assert!(menu_rect[3] <= 320.0);
        assert!(selected_rect[1] >= viewport_rect[1]);
        assert!(selected_rect[1] + selected_rect[3] <= viewport_rect[1] + viewport_rect[3]);
    }

    #[test]
    fn api_key_configuration_uses_a_masked_field() {
        let state = State {
            settings_section: SettingsSection::Providers,
            connection: ConnectionStatus::Connected { major: 1, minor: 1 },
            auth_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("configure-api-key").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("api-key-input").is_some());
        assert!(runtime.state.api_key_edit.is_secure());
    }

    #[test]
    fn startup_opens_home_with_no_workspace_selected() {
        let state = State::load_appearance();
        assert_eq!(state.primary_view, PrimaryView::Home);
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("home-overview").is_some());
        assert!(runtime.find("settings-sidenav").is_none());
    }

    #[test]
    fn home_scrollbar_appears_for_overflow_and_scrolls_the_main_content() {
        let mut state = visual_preview::fixture("home");
        for index in 0..12 {
            state.workspaces.push(WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: format!("00000000-0000-4000-8000-{:012}", index + 10),
                name: format!("Example workspace {index}"),
                directory: format!("/example/research/workspace-{index}"),
            });
        }
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.home_scroll.position().max[1] > 0.0);
        assert!(runtime.state.home_scroll.metrics().1 > 0.0);
        let (bar, _) = runtime.presented("home-overviewbar").unwrap();
        let (surface, _) = runtime.presented("content-surface").unwrap();
        assert_eq!(bar[0] + bar[2], surface[0] + surface[2]);
        assert_eq!(bar[1], surface[1]);
        assert_eq!(bar[1] + bar[3], surface[1] + surface[3]);
        let (viewport, _) = runtime.presented("home-overview").unwrap();
        runtime.wheel_event(WheelEvent::new(0.0, -120.0).at(
            viewport[0] + viewport[2] / 2.0,
            viewport[1] + viewport[3] / 2.0,
        ));
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.home_scroll.position().offset[1] > 0.0);

        let mut empty = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        empty.frame(0.0);
        empty.frame(1.0 / 60.0);
        assert_eq!(empty.state.home_scroll.metrics().1, 0.0);
    }

    #[test]
    fn home_collection_scrollbar_tracks_long_workspace_lists() {
        let mut state = visual_preview::fixture("home");
        for index in 0..12 {
            state.workspaces.push(WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: format!("00000000-0000-4000-8000-{:012}", index + 20),
                name: format!("Example workspace {index}"),
                directory: format!("/example/research/workspace-{index}"),
            });
        }
        let mut runtime = Runtime::new(state, view, (1040.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.sidenav_scrolls.home.position().max[1] > 0.0);
        assert!(runtime.state.sidenav_scrolls.home.metrics().1 > 0.0);
        let (bar, _) = runtime.presented("home-collectionbar").unwrap();
        let (collection, _) = runtime.presented("home-collection").unwrap();
        let (sidebar, _) = runtime.presented("home-sidenav").unwrap();
        let (bottom_divider, bottom_opacity) =
            runtime.presented("home-collection-bottom-divider").unwrap();
        let (header, _) = runtime.presented("home-collection-header").unwrap();
        assert_eq!(bar[1], collection[1]);
        assert_eq!(bar[1] + bar[3], collection[1] + collection[3]);
        assert_eq!(bar[0] + bar[2], sidebar[0] + sidebar[2]);
        assert!(bottom_opacity > 0.0);
        assert_eq!(bottom_divider[0], sidebar[0]);
        assert_eq!(bottom_divider[2], sidebar[2]);
        assert!((header[1] + header[3] - bottom_divider[1]).abs() < 1.0);
        assert!((bottom_divider[1] + bottom_divider[3] - bar[1]).abs() < 1.0);
        let (down, _) = runtime.presented("home-collection-down").unwrap();
        runtime.pointer_down(down[0] + down[2] / 2.0, down[1] + down[3] / 2.0);
        runtime.pointer_up(down[0] + down[2] / 2.0, down[1] + down[3] / 2.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.sidenav_scrolls.home.position().offset[1] > 0.0);
        assert_eq!(
            runtime.presented("home-collection-header").unwrap().0,
            header
        );

        let mut empty = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        empty.frame(0.0);
        empty.frame(1.0 / 60.0);
        assert_eq!(empty.state.sidenav_scrolls.home.metrics().1, 0.0);
        assert_eq!(
            empty.presented("home-collection-bottom-divider").unwrap().1,
            0.0
        );
    }

    #[test]
    fn automations_sidenav_scrollbar_tracks_expanded_jobs() {
        let mut state = visual_preview::fixture("automations");
        let example = state.automations.jobs[0].clone();
        for index in 0..16 {
            let mut job = example.clone();
            job.id = format!("example-job-{index}");
            job.title = format!("Example scheduled review {index}");
            state.automations.jobs.push(job);
        }
        let mut runtime = Runtime::new(state, view, (1040.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("automations-future-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        let scroll = &runtime.state.sidenav_scrolls.automations;
        assert!(scroll.position().max[1] > 0.0);
        assert!(scroll.metrics().1 > 0.0);
        let (bar, _) = runtime.presented("automations-runs-scrollbar").unwrap();
        let (slot, _) = runtime.presented("automations-runs-scroll").unwrap();
        let (sidebar, _) = runtime.presented("automations-sidenav").unwrap();
        assert_eq!(bar[1], slot[1]);
        assert_eq!(bar[1] + bar[3], slot[1] + slot[3]);
        assert_eq!(bar[0] + bar[2], sidebar[0] + sidebar[2]);
        let (down, _) = runtime.presented("automations-runs-scroll-down").unwrap();
        runtime.pointer_down(down[0] + down[2] / 2.0, down[1] + down[3] / 2.0);
        runtime.pointer_up(down[0] + down[2] / 2.0, down[1] + down[3] / 2.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.sidenav_scrolls.automations.position().offset[1] > 0.0);
    }

    #[test]
    fn top_level_pages_start_without_repeated_breadcrumbs_and_intros() {
        for (primary_view, old_title_key, old_intro, content_key) in [
            (
                PrimaryView::Home,
                None,
                Some("Define your scope. Follow the evidence. Build a defensible finding."),
                "overview-new-research",
            ),
            (
                PrimaryView::Settings,
                Some("settings-view-title"),
                Some("Configure the review rules used before tool execution."),
                "safety-view-tabs",
            ),
            (
                PrimaryView::Extensions,
                Some("extensions-view-title"),
                Some(
                    "Build your research toolkit. Enable capabilities for the workspaces that need them.",
                ),
                "feature-view-tabs",
            ),
            (
                PrimaryView::Tracking,
                Some("tracking-title"),
                Some(
                    "Follow the tokens behind your research. See what went in, what came out, and what was reused.",
                ),
                "tracking-sidenav",
            ),
            (
                PrimaryView::Automations,
                Some("automations-view-title"),
                None,
                "automations-sidenav",
            ),
        ] {
            let mut runtime = Runtime::new(
                State {
                    primary_view,
                    ..State::default()
                },
                view,
                (1040.0, 720.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            assert!(runtime.find(content_key).is_some());
            if let Some(key) = old_title_key {
                assert!(runtime.find(key).is_none());
            }
            let texts = runtime
                .elements()
                .into_iter()
                .filter_map(|element| element.text)
                .collect::<Vec<_>>();
            assert!(!texts.iter().any(|text| text == "Research desk"));
            if let Some(intro) = old_intro {
                assert!(!texts.iter().any(|text| text == intro));
            }
        }
    }

    #[test]
    fn home_uses_its_sidebar_and_exposes_research_actions() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("nav-home").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Home);
        for key in [
            "home-sidenav",
            "header-sidenav-title",
            "home-new-research",
            "home-quick-chat",
            "home-collection-header",
            "home-collection-control",
            "home-search-workspaces",
            "home-add-workspace",
            "home-workspaces-empty",
            "home-overview",
            "content-surface",
        ] {
            assert!(runtime.find(key).is_some(), "{key} is visible");
        }
        assert!(runtime.elements().iter().any(|item| {
            item.key.as_deref() == Some("home-new-research")
                && item.label.as_deref() == Some("New Research")
        }));
        for key in [
            "settings-sidenav",
            "settings-page",
            "settings-scroll",
            "header-divider",
        ] {
            assert!(runtime.find(key).is_none(), "{key} is absent from Home");
        }
        let (surface, _) = runtime.presented("content-surface").unwrap();
        let (message, _) = runtime.presented("home-overview").unwrap();
        let (selector, _) = runtime.presented("home-collection-control").unwrap();
        let (quick_chat, _) = runtime.presented("home-quick-chat").unwrap();
        let (empty_label, _) = runtime.presented("home-workspaces-empty").unwrap();
        let (add, _) = runtime.presented("home-add-workspace").unwrap();
        let (search, _) = runtime.presented("home-search-workspaces").unwrap();
        let center_y = |rect: [f32; 4]| rect[1] + rect[3] * 0.5;
        let midpoint = (center_y(quick_chat) + center_y(empty_label)) * 0.5;
        assert!((center_y(selector) - midpoint).abs() < 0.5);
        assert!(selector[0] + selector[2] < add[0]);
        assert!(add[0] + add[2] <= search[0]);
        assert!((search[0] - add[0] - add[2] - 4.0).abs() < 1.0);
        assert!(message[0] >= surface[0]);
        assert!(message[0] + message[2] <= surface[0] + surface[2] + 1.0);
        assert!(runtime.find("overview-new-research").is_some());
        assert!(runtime.find("overview-new-workspace").is_some());
        let history = runtime.state.view_history.back.len();
        let (x, y) = runtime.find("home-new-research").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert!(runtime.find("home-overview").is_none());
        assert!(runtime.find("new-research-composer-input").is_some());
        assert!(runtime.find("new-research-model-control").is_some());
        assert!(runtime.find("new-research-workspace-control").is_some());
        assert!(runtime.find("new-research-repeat-control").is_some());
        assert!(runtime.find("settings-scroll").is_none());
        let (composer, _) = runtime.presented("new-research-composer").unwrap();
        let (ribbon, _) = runtime.presented("new-research-ribbon").unwrap();
        let (location, _) = runtime.presented("new-research-workspace-control").unwrap();
        let (model, _) = runtime.presented("new-research-model-control").unwrap();
        let (surface, _) = runtime.presented("content-surface").unwrap();
        assert!((composer[3] - 56.0).abs() < 1.0);
        assert!(model[0] >= location[0] + location[2]);
        assert!(model[1] >= ribbon[1] && model[1] + model[3] <= ribbon[1] + ribbon[3]);
        assert!((ribbon[3] - 44.0).abs() < 1.0);
        assert!(ribbon[1] < composer[1]);
        assert!((ribbon[1] + ribbon[3] - composer[1] - 8.0).abs() < 1.0);
        assert!((ribbon[0] - composer[0] - 20.0).abs() < 1.0);
        assert!((composer[0] + composer[2] - ribbon[0] - ribbon[2] - 20.0).abs() < 1.0);
        assert!((location[0] - ribbon[0] - 8.0).abs() < 1.0);
        assert!(composer[1] > surface[1] + surface[3] * 0.5);
        assert!((surface[1] + surface[3] - composer[1] - composer[3] - 6.0).abs() < 1.0);
        assert_eq!(runtime.state.view_history.back.len(), history + 1);
        let (x, y) = runtime.find("header-back").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Home);
        assert_eq!(runtime.state.view_history.back.len(), history);
        let (x, y) = runtime.find("header-back").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Settings);
        assert!(runtime.find("settings-sidenav").is_some());
    }

    #[test]
    fn quick_chat_enters_from_right_and_grows_up_after_first_send() {
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("quick-chat-panel").is_none());
        let (x, y) = runtime.find("home-quick-chat").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let (entering, _) = runtime.presented("quick-chat-panel").unwrap();
        runtime.frame(1.0);
        let (settled, _) = runtime.presented("quick-chat-panel").unwrap();
        assert!(entering[0] >= settled[0]);
        assert!(settled[0] + settled[2] <= 1040.0);
        assert!(runtime.find("quick-chat-input").is_some());
        assert!(runtime.find("quick-chat-content").is_none());
        assert!(runtime.find("quick-chat-workspace-control").is_some());
        assert!(runtime.find("quick-chat-title").is_none());
        let (ribbon_before, _) = runtime.presented("quick-chat-ribbon").unwrap();
        assert!((ribbon_before[0] - settled[0] - 20.0).abs() < 1.0);
        assert!((settled[2] - ribbon_before[2] - 40.0).abs() < 1.0);
        assert!(
            !runtime
                .presented_pose("quick-chat-panel")
                .unwrap()
                .shadows()
                .is_empty()
        );
        runtime.update(|state, _| {
            state.quick_chat_pending = Some("Example question".to_owned());
            state.quick_chat_busy = true;
            state.quick_chat_title = "Example question".to_owned();
        });
        runtime.frame(0.0);
        runtime.frame(0.2);
        let (ribbon_after, _) = runtime.presented("quick-chat-ribbon").unwrap();
        let (content, _) = runtime.presented("quick-chat-content").unwrap();
        assert!(ribbon_after[1] < ribbon_before[1]);
        assert!(runtime.find("quick-chat-workspace-control").is_none());
        assert!(runtime.find("quick-chat-title").is_some());
        assert!(content[3] >= 150.0);
        assert!((content[0] - ribbon_after[0]).abs() < 1.0);
        assert!((content[2] - ribbon_after[2]).abs() < 1.0);
        assert!(runtime.find("quick-chat-content-left-border").is_some());
        assert!(runtime.find("quick-chat-content-right-border").is_some());
        let (x, y) = runtime.find("quick-chat-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(!runtime.state.quick_chat_open);
        assert!(runtime.state.quick_chat_pending.is_none());
        assert!(!runtime.state.quick_chat_busy);
        assert!(runtime.find("quick-chat-panel").is_none());
        let (x, y) = runtime.find("home-quick-chat").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.quick_chat_pending.is_none());
        assert!(runtime.find("quick-chat-content").is_none());
        assert!(runtime.find("quick-chat-workspace-control").is_some());
    }

    #[test]
    fn quick_chat_history_buttons_restore_the_current_draft() {
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                quick_chat_open: true,
                quick_chat_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
                quick_chat_draft: TextEdit::new("Unsent example"),
                quick_chat_messages: vec![
                    beale_contracts::v1::QuickChatMessage {
                        role: beale_contracts::v1::SessionRole::User as i32,
                        text: "First example".to_owned(),
                    },
                    beale_contracts::v1::QuickChatMessage {
                        role: beale_contracts::v1::SessionRole::Assistant as i32,
                        text: "First reply".to_owned(),
                    },
                    beale_contracts::v1::QuickChatMessage {
                        role: beale_contracts::v1::SessionRole::User as i32,
                        text: "Second example".to_owned(),
                    },
                    beale_contracts::v1::QuickChatMessage {
                        role: beale_contracts::v1::SessionRole::Assistant as i32,
                        text: "Second reply".to_owned(),
                    },
                ],
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(1.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        };
        click(&mut runtime, "quick-chat-history-previous");
        assert_eq!(runtime.state.quick_chat_draft.text, "Second example");
        click(&mut runtime, "quick-chat-history-previous");
        assert_eq!(runtime.state.quick_chat_draft.text, "First example");
        click(&mut runtime, "quick-chat-history-next");
        assert_eq!(runtime.state.quick_chat_draft.text, "Second example");
        click(&mut runtime, "quick-chat-history-next");
        assert_eq!(runtime.state.quick_chat_draft.text, "Unsent example");
        click(&mut runtime, "quick-chat-history-previous");
        let (x, y) = runtime.find("quick-chat-input").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.paste(" edited");
        runtime.frame(0.0);
        assert!(!runtime.state.quick_chat_input_history.can_next());
        runtime.state.close_quick_chat();
        assert!(!runtime.state.quick_chat_input_history.can_next());
    }

    #[test]
    fn hovered_home_session_shows_details_beside_the_sidebar() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let last_message_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            - 7_200_000;
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            session_summaries: vec![SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "A complete example session title".to_owned(),
                last_message_at_ms,
            }],
            // The operator kept the sidenav open after the window narrowed.
            window_narrow: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (session_row, _) = runtime
            .presented(&format!("home-session-container-{session_id}"))
            .unwrap();
        let (fade, resting_opacity) = runtime
            .presented(&format!("home-session-archive-fade-{session_id}"))
            .unwrap();
        assert!(resting_opacity < 0.01);
        runtime.pointer_move(session_row[0] + 2.0, session_row[1] + session_row[3] / 2.0);
        runtime.frame(0.3);
        let (_, hovered_opacity) = runtime
            .presented(&format!("home-session-archive-fade-{session_id}"))
            .unwrap();
        assert!(hovered_opacity > 0.99);
        let (archive, _) = runtime
            .presented(&format!("home-archive-session-{session_id}"))
            .unwrap();
        assert!(fade[0] + fade[2] <= archive[0]);
        assert_eq!(
            runtime.state.hovered_session_id.as_deref(),
            Some(session_id)
        );
        let (sidebar, _) = runtime.presented("home-sidenav").unwrap();
        let (tooltip, _) = runtime.presented("home-session-tooltip").unwrap();
        let (title, _) = runtime.presented("home-session-tooltip-title").unwrap();
        let (age, _) = runtime.presented("home-session-tooltip-age").unwrap();
        let (workspace, _) = runtime.presented("home-session-tooltip-workspace").unwrap();
        assert!(
            runtime
                .find("home-session-tooltip-workspace-icon")
                .is_some()
        );
        assert!(
            tooltip[0] >= sidebar[0] + sidebar[2],
            "tooltip={tooltip:?} sidebar={sidebar:?}"
        );
        assert!(title[0] < age[0]);
        assert!(workspace[1] > title[1]);
        let (archive_x, archive_y) = runtime
            .find(&format!("home-archive-session-{session_id}"))
            .unwrap();
        runtime.pointer_move(archive_x, archive_y);
        runtime.frame(0.32);
        runtime.pointer_down(archive_x, archive_y);
        runtime.pointer_up(archive_x, archive_y);
        runtime.frame(0.34);
        assert_eq!(
            runtime.state.archive_session_id.as_deref(),
            Some(session_id)
        );
        runtime.pointer_move(600.0, 300.0);
        runtime.frame(0.36);
        assert!(runtime.find("home-session-tooltip").is_none());
    }

    #[test]
    fn hovered_home_workspace_shows_details_beside_the_sidebar() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "/example/workspaces/a-very-long-synthetic-directory-name/another-synthetic-directory-name/research".to_owned(),
            }],
            session_summaries: vec![SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "Example session".to_owned(),
                last_message_at_ms: 1,
            }],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (workspace_row, _) = runtime
            .presented(&format!("home-workspace-{workspace_id}"))
            .unwrap();
        runtime.pointer_move(
            workspace_row[0] + 2.0,
            workspace_row[1] + workspace_row[3] / 2.0,
        );
        runtime.frame(0.3);
        assert_eq!(
            runtime.state.hovered_workspace_id.as_deref(),
            Some(workspace_id)
        );
        let (sidebar, _) = runtime.presented("home-sidenav").unwrap();
        let (tooltip, _) = runtime.presented("home-workspace-tooltip").unwrap();
        let (name, _) = runtime.presented("home-workspace-tooltip-name").unwrap();
        let (count, _) = runtime
            .presented("home-workspace-tooltip-sessions")
            .unwrap();
        let (directory, _) = runtime
            .presented("home-workspace-tooltip-directory")
            .unwrap();
        let (count_icon, _) = runtime
            .presented("home-workspace-tooltip-sessions-icon")
            .unwrap();
        let (directory_icon, _) = runtime
            .presented("home-workspace-tooltip-directory-icon")
            .unwrap();
        assert!(tooltip[0] >= sidebar[0] + sidebar[2]);
        assert!(name[1] < count[1] && count[1] < directory[1]);
        assert!(count_icon[0] < count[0] && directory_icon[0] < directory[0]);
        assert!(
            directory[3] < 20.0,
            "directory should stay on one line: {directory:?}"
        );
        runtime.pointer_move(600.0, 300.0);
        runtime.frame(0.32);
        assert!(runtime.find("home-workspace-tooltip").is_none());
    }

    #[test]
    fn home_session_archive_opens_confirmation_and_cancel_preserves_session() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            session_summaries: vec![SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "An example research session with a long title".to_owned(),
                last_message_at_ms: 1,
            }],
            // The operator kept the sidenav open after the window narrowed.
            window_narrow: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (sidebar, _) = runtime.presented("home-sidenav").unwrap();
        let (archive, _) = runtime
            .presented(&format!("home-archive-session-{session_id}"))
            .unwrap();
        let (fade, _) = runtime
            .presented(&format!("home-session-archive-fade-{session_id}"))
            .unwrap();
        let (session_row, _) = runtime
            .presented(&format!("home-session-{session_id}"))
            .unwrap();
        assert!(archive[0] + archive[2] <= sidebar[0] + sidebar[2]);
        assert!(session_row[0] + session_row[2] >= archive[0] + archive[2]);
        assert!(fade[0] + fade[2] <= archive[0]);
        let (x, y) = runtime
            .find(&format!("home-archive-session-{session_id}"))
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(2.0 / 60.0);
        assert_eq!(
            runtime.state.archive_session_id.as_deref(),
            Some(session_id)
        );
        assert!(runtime.find("home-session-archive-dialog").is_some());
        let (x, y) = runtime.find("home-session-archive-cancel").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(3.0 / 60.0);
        assert!(runtime.state.archive_session_id.is_none());
        assert!(
            runtime
                .find(&format!("home-session-{session_id}"))
                .is_some()
        );
    }

    #[test]
    fn archive_tabs_show_flat_session_and_quick_chat_rows() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let chat_id = "00000000-0000-4000-8000-000000000003";
        let state = State {
            primary_view: PrimaryView::Settings,
            settings_section: SettingsSection::Archive,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            archive_entries: vec![
                ArchiveEntry {
                    id: session_id.to_owned(),
                    workspace_id: workspace_id.to_owned(),
                    title: "An example session with a long title that should fade before the Restore control".to_owned(),
                    model: "model-example".to_owned(),
                    turn_count: 2,
                    created_at_ms: 1,
                    archived_at_ms: 2,
                    quick_chat: false,
                    last_message_at_ms: 1,
                },
                ArchiveEntry {
                    id: chat_id.to_owned(),
                    workspace_id: String::new(),
                    title: "Example chat".to_owned(),
                    model: "model-example".to_owned(),
                    turn_count: 1,
                    created_at_ms: 1,
                    archived_at_ms: 1,
                    quick_chat: true,
                    last_message_at_ms: 1,
                },
            ],
            archive_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (900.0, 650.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("archive-view-tabs").is_some());
        assert!(runtime.find("archive-refresh").is_none());
        assert!(
            runtime
                .find(&format!("archive-item-{session_id}"))
                .is_some()
        );
        assert!(
            runtime
                .find(&format!("archive-restore-{session_id}"))
                .is_some()
        );
        let (list, _) = runtime.presented("archive-list").unwrap();
        let (restore, _) = runtime
            .presented(&format!("archive-restore-{session_id}"))
            .unwrap();
        assert!(restore[0] + restore[2] <= list[0] + list[2]);
        assert!(runtime.find(&format!("archive-item-{chat_id}")).is_none());
        let (x, y) = runtime.find("archive-tab-quick-chats").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.archive_tab,
            archive_view::ArchiveTab::QuickChats
        );
        assert!(
            runtime
                .find(&format!("archive-item-{session_id}"))
                .is_none()
        );
        assert!(runtime.find(&format!("archive-item-{chat_id}")).is_some());
        runtime.update(|state, _| state.quick_chat_id = Some(chat_id.to_owned()));
        runtime.frame(2.0);
        assert!(runtime.find(&format!("archive-item-{chat_id}")).is_none());
    }

    #[test]
    fn quick_chat_workspace_picker_selects_a_saved_workspace_before_start() {
        let workspace_id = uuid::Uuid::new_v4().to_string();
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                workspaces: vec![WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: workspace_id.clone(),
                    name: "Example Workspace".to_owned(),
                    directory: "example-directory".to_owned(),
                }],
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("home-quick-chat").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("quick-chat-workspace-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::QuickChatWorkspace)
        );
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.quick_chat_workspace_id.as_deref(),
            Some(workspace_id.as_str())
        );
        assert!(runtime.find("quick-chat-workspace-control").is_some());
    }

    #[test]
    fn new_research_without_workspaces_warns_and_disables_composer() {
        let state = State {
            primary_view: PrimaryView::Home,
            workspace_list_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("home-new-research").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("new-research-workspace-warning").is_some());
        assert!(runtime.find("new-research-workspace-control").is_none());
        let (x, y) = runtime.find("new-research-composer-input").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.paste("Example objective");
        runtime.frame(1.0);
        assert!(runtime.state.new_research_prompt.text.is_empty());
        runtime.state.new_research_prompt = TextEdit::new("Example objective");
        start_session_turn(&mut runtime.state);
        assert!(!runtime.state.session_busy);
        assert_eq!(
            runtime.state.session_error,
            "Create a workspace before sending."
        );
    }

    #[test]
    fn new_research_without_provider_warns_instead_of_showing_model_selector() {
        let state = State {
            primary_view: PrimaryView::NewResearch,
            auth_loaded: true,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: "00000000-0000-4000-8000-000000000003".to_owned(),
                name: "Example Workspace".to_owned(),
                directory: std::env::temp_dir()
                    .join("example-workspace")
                    .to_string_lossy()
                    .into_owned(),
            }],
            workspace_list_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-provider-warning").is_some());
        assert!(runtime.find("new-research-model-control").is_none());
        assert!(runtime.find("new-research-workspace-warning").is_none());

        runtime.update(|state, _| {
            state.auth_status[Provider::OpenAi.index()].api_key = true;
        });
        runtime.frame(0.0);
        assert!(runtime.find("new-research-provider-warning").is_none());
        assert!(runtime.find("new-research-model-control").is_some());
    }

    #[test]
    fn home_collection_dropdown_switches_between_workspaces_and_empty_tasks() {
        let workspace_id = "00000000-0000-4000-8000-000000000003";
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: std::env::temp_dir()
                    .join("example-workspace")
                    .to_string_lossy()
                    .into_owned(),
            }],
            workspace_list_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let workspace_key = format!("home-workspace-{workspace_id}");
        let empty_key = format!("home-session-empty-label-{workspace_id}");
        assert!(runtime.find(&workspace_key).is_some());
        assert!(runtime.elements().iter().any(|item| {
            item.key.as_deref() == Some(empty_key.as_str())
                && item.text.as_deref() == Some("No Sessions")
        }));
        let (x, y) = runtime.find("home-collection-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::HomeCollection)
        );
        assert!(runtime.find("selection-menu-item-1").is_some());
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.home_collection,
            home_sidebar::HomeCollection::Tasks
        );
        assert!(runtime.find(&workspace_key).is_none());
        assert!(runtime.find("home-add-workspace").is_none());
        assert!(runtime.find("home-search-workspaces").is_none());
        assert!(runtime.find("home-tasks-empty").is_some());
        assert!(runtime.elements().iter().any(|element| {
            element.key.as_deref() == Some("home-tasks-empty")
                && element.text.as_deref() == Some("No tasks yet.")
        }));
        assert!(runtime.find("home-new-research").is_some());
        let (x, y) = runtime.find("home-collection-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.home_collection,
            home_sidebar::HomeCollection::Workspaces
        );
        assert!(runtime.find(&workspace_key).is_some());
        assert!(runtime.find("home-add-workspace").is_some());
        assert!(runtime.find("home-tasks-empty").is_none());
    }

    #[test]
    fn new_research_repeat_presets_stay_in_the_draft() {
        let state = State {
            primary_view: PrimaryView::NewResearch,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        assert!(runtime.find("new-research-repeat-indicator").is_none());
        let (x, y) = runtime.find("new-research-repeat-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.selection_menu, Some(SelectionMenu::Repeat));
        assert!(runtime.find("selection-menu-item-3").is_some());
        let (x, y) = runtime.find("selection-menu-item-3").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.new_research_repeat,
            new_research::RepeatPreset::Day
        );
        assert!(runtime.find("new-research-repeat-indicator").is_some());
        let (button, _) = runtime.presented("new-research-repeat-control").unwrap();
        let (dot, _) = runtime.presented("new-research-repeat-indicator").unwrap();
        assert!(dot[0] > button[0] + button[2] / 2.0);
        assert!(dot[1] < button[1] + button[3] / 2.0);
        assert!(runtime.state.selection_menu.is_none());
        let (x, y) = runtime.find("new-research-repeat-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.state.selection_menu.is_none());
        assert_eq!(
            runtime.state.new_research_repeat,
            new_research::RepeatPreset::Day
        );
        assert!(runtime.find("new-research-repeat-indicator").is_some());
        let (x, y) = runtime.find("new-research-repeat-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.new_research_repeat,
            new_research::RepeatPreset::None
        );
        assert!(runtime.find("new-research-repeat-indicator").is_none());
    }

    #[test]
    fn goal_mode_is_opt_in_through_the_new_research_ribbon() {
        let disabled_state = State {
            primary_view: PrimaryView::NewResearch,
            ..State::default()
        };
        let mut disabled = Runtime::new(disabled_state, view, (840.0, 600.0), Env::new(true, 1.0));
        disabled.frame(0.0);
        assert!(disabled.find("new-research-goal-control").is_none());
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            ..State::default()
        };
        state.connection = ConnectionStatus::Connected {
            major: 1,
            minor: 30,
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(!runtime.state.new_research_goal_mode);
        assert!(runtime.find("new-research-goal-indicator").is_none());
        let (goal, _) = runtime.presented("new-research-goal-control").unwrap();
        let (repeat, _) = runtime.presented("new-research-repeat-control").unwrap();
        assert!(goal[0] + goal[2] <= repeat[0]);
        let (x, y) = runtime.find("new-research-goal-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        assert_eq!(runtime.state.selection_menu, Some(SelectionMenu::GoalMode));
        let (x, y) = runtime.find("goal-mode-checkbox").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.2);
        assert!(runtime.state.new_research_goal_mode);
        assert!(runtime.find("new-research-goal-indicator").is_some());
        assert_eq!(runtime.state.selection_menu, Some(SelectionMenu::GoalMode));
        assert!(runtime.find("goal-mode-max-turns").is_some());
        assert!(runtime.find("goal-mode-max-duration").is_some());
        let (x, y) = runtime.find("goal-mode-max-turns").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.3);
        assert_eq!(runtime.state.selection_menu, Some(SelectionMenu::GoalMode));
        let (x, y) = runtime.find("goal-mode-checkbox").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.4);
        assert!(!runtime.state.new_research_goal_mode);
        assert!(runtime.find("new-research-goal-indicator").is_none());
    }

    #[test]
    fn swarm_choice_is_shown_before_a_session_and_defaults_to_simple() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: "00000000-0000-4000-8000-000000000010".to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            new_research_workspace_id: Some("00000000-0000-4000-8000-000000000010".to_owned()),
            ..State::default()
        };
        state.connection = ConnectionStatus::Connected {
            major: 1,
            minor: 47,
        };
        state.auth_status[Provider::OpenAi.index()].subscription = true;
        state.auth_status[Provider::Xai.index()].api_key = true;
        state.model_catalogs[catalog_index(Provider::Xai, AuthMethod::ApiKey)] =
            Some(ModelCatalog {
                models: vec![provider_models::ModelEntry {
                    id: "example-other".to_owned(),
                    name: "Example Other".to_owned(),
                }],
                lead: "example-other".to_owned(),
                small: "example-other".to_owned(),
            });
        state.model_catalogs[catalog_index(Provider::OpenAi, AuthMethod::Subscription)] =
            Some(ModelCatalog {
                models: vec![
                    provider_models::ModelEntry {
                        id: "example-lead".to_owned(),
                        name: "Example Lead".to_owned(),
                    },
                    provider_models::ModelEntry {
                        id: "example-small".to_owned(),
                        name: "Example Small".to_owned(),
                    },
                ],
                lead: "example-lead".to_owned(),
                small: "example-small".to_owned(),
            });
        state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_swarms::FEATURE_ID)
            .unwrap()
            .enabled = true;
        let mut runtime = Runtime::new(state, view, (900.0, 700.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert_eq!(runtime.state.new_research_swarm_id, beale_swarms::BASIC_ID);
        let (heading, _) = runtime.presented("new-research-workspace-heading").unwrap();
        let (graph, _) = runtime.presented("new-scan-swarm-row").unwrap();
        let (agents, _) = runtime.presented("new-scan-leader-row").unwrap();
        let (workers, _) = runtime.presented("new-scan-workers-row").unwrap();
        assert!(heading[1] + heading[3] <= graph[1]);
        let (scroll, _) = runtime.presented("new-research-swarm-scroll").unwrap();
        let (form, _) = runtime.presented("new-research-basic-swarm").unwrap();
        let above_heading = heading[1] - scroll[1];
        let below_heading = form[1] - heading[1] - heading[3];
        assert!((above_heading - below_heading).abs() < 1.0);
        let elements = runtime.elements();
        let swarm_control = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("new-research-swarm-control"))
            .unwrap();
        let model_control = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("swarm-editor-model-control-leader"))
            .unwrap();
        assert!((swarm_control.rect[3] - model_control.rect[3]).abs() < 1.0);
        assert_eq!(swarm_control.fill, model_control.fill);
        assert!(graph[1] < agents[1] && agents[1] < workers[1]);
        assert!(runtime.find("new-scan-worker-budget-row").is_none());
        assert!(runtime.find("new-research-model-control").is_none());
        assert!(runtime.find("new-scan-deputies-edit").is_none());
        assert!(
            runtime
                .find("swarm-editor-model-control-research_deputy")
                .is_some()
        );
        assert!(runtime.find("swarm-editor-model-control-leader").is_some());
        assert!(runtime.find("new-scan-workers-edit").is_some());
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("Example Lead"))
        );
        assert!(runtime.elements().iter().any(|item| {
            item.text.as_deref() == Some("Leads the session and coordinates specialist tasks.")
        }));
        let (x, y) = runtime.find("swarm-editor-model-control-leader").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.05);
        assert_eq!(runtime.state.swarm_models_group, None);
        assert!(runtime.find("swarm-models-group-dialog").is_none());
        assert!(runtime.find("swarm-editor-dialog").is_none());
        assert!(
            runtime
                .find("swarm-editor-fixed-max-concurrent-main")
                .is_none()
        );
        assert!(runtime.find("swarm-editor-menu-provider").is_some());
        assert!(runtime.find("swarm-editor-menu-model").is_some());
        let (control, _) = runtime
            .presented("swarm-editor-model-control-leader")
            .unwrap();
        let (main, _) = runtime.presented("swarm-editor-model-main").unwrap();
        let (submenu, _) = runtime.presented("swarm-editor-model-submenu").unwrap();
        assert!(submenu[0] + submenu[2] <= main[0]);
        assert!((main[0] + main[2] - control[0] - control[2]).abs() < 1.0);
        assert!((main[1] - control[1] - control[3] - 4.0).abs() < 1.0);
        assert!((main[1] - submenu[1]).abs() < 1.0);
        let (x, y) = runtime.find("swarm-editor-menu-option-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.09);
        assert_eq!(
            new_research::swarm_model_label(&runtime.state, beale_swarms::ProfileId::Leader),
            "Example Small"
        );
        assert!(runtime.find("swarm-models-group-dialog").is_none());
        assert!(runtime.find("swarm-editor-model-menu").is_none());
        let (x, y) = runtime.find("new-scan-workers-edit").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.11);
        assert_eq!(runtime.state.swarm_models_group, Some(false));
        for role in beale_swarms::BASIC_SWARM
            .nodes
            .iter()
            .filter(|role| !role.is_top_level())
        {
            assert!(
                runtime
                    .find(&format!("swarm-editor-model-control-{}", role.id()))
                    .is_some()
            );
            assert!(
                runtime
                    .find(&format!("swarm-editor-max-concurrent-{}", role.id()))
                    .is_none()
            );
        }
        assert!(runtime.find("swarm-editor-dialog").is_none());
        let (x, y) = runtime.find("swarm-editor-model-control-mapper").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.125);
        assert!(runtime.find("swarm-editor-model-menu").is_some());
        let (x, y) = runtime.find("swarm-editor-menu-option-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.126);
        assert_eq!(
            runtime
                .state
                .new_research_swarm_models
                .get(&beale_swarms::ProfileId::from_id("mapper").unwrap())
                .map(Vec::len),
            Some(2)
        );
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.127);
        assert!(runtime.find("swarm-editor-model-menu").is_none());
        let (x, y) = runtime.find("swarm-models-group-dialog-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.14);
        assert!(runtime.find("swarm-models-group-dialog").is_none());
        runtime.update(|state, _| {
            state.new_research_swarm_models.insert(
                beale_swarms::ProfileId::from_id("mapper").unwrap(),
                vec![new_research::ModelSelection {
                    provider: Provider::OpenAi,
                    method: AuthMethod::Subscription,
                    id: "example-lead".to_owned(),
                }],
            );
        });
        runtime.frame(0.16);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("2 models selected"))
        );
    }

    #[test]
    fn swarm_selector_options_show_descriptions_as_tooltips() {
        let workspace_id = "00000000-0000-4000-8000-000000000010";
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            new_research_workspace_id: Some(workspace_id.to_owned()),
            // The operator kept the sidenav open after the window narrowed.
            window_narrow: true,
            ..State::default()
        };
        state.connection = ConnectionStatus::Connected {
            major: 1,
            minor: 47,
        };
        state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_swarms::FEATURE_ID)
            .unwrap()
            .enabled = true;
        let mut runtime = Runtime::new(state, view, (900.0, 700.0), Env::new(true, 1.0));
        runtime.help_delay = 0.05;
        runtime.frame(0.0);
        assert!(runtime.find("new-research-swarm-description").is_none());
        let (x, y) = runtime.find("new-research-swarm-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let menu = runtime
            .elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some("selection-menu"))
            .unwrap();
        assert_eq!(menu.label.as_deref(), Some("Swarm"));
        for (index, description) in [
            beale_swarms::BASIC_DESCRIPTION,
            "Research with one main agent.",
        ]
        .into_iter()
        .enumerate()
        {
            let key = format!("selection-menu-item-{index}");
            let (x, y) = runtime.find(&key).unwrap();
            let item = runtime
                .elements()
                .into_iter()
                .find(|item| item.key.as_deref() == Some(key.as_str()))
                .unwrap();
            assert_eq!(item.help.as_deref(), Some(description));
            runtime.pointer_move(x, y);
            runtime.frame(0.0);
            runtime.frame(0.1);
            runtime.frame(0.4);
            assert_eq!(runtime.help_tooltip().map(|tip| tip.0), Some(description));
        }
    }

    #[test]
    fn new_scan_background_stays_plain_across_session_and_scope() {
        let first = "00000000-0000-4000-8000-000000000010";
        let second = "00000000-0000-4000-8000-000000000011";
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: [first, second]
                .into_iter()
                .map(|id| WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: id.to_owned(),
                    name: "Example Workspace".to_owned(),
                    directory: "example-directory".to_owned(),
                })
                .collect(),
            new_research_workspace_id: Some(first.to_owned()),
            ..State::default()
        };
        state.connection = ConnectionStatus::Connected {
            major: 1,
            minor: 47,
        };
        let swarms = state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_swarms::FEATURE_ID)
            .unwrap();
        swarms.enabled = true;
        swarms.all_workspaces = false;
        swarms.workspace_ids = vec![first.to_owned()];
        let mut runtime = Runtime::new(state, view, (900.0, 700.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-grid-background").is_none());
        runtime.update(|state, _| {
            state.session_pending_prompt = Some("Example objective".to_owned());
        });
        runtime.frame(0.1);
        assert!(runtime.find("session-pending-message").is_some());
        assert!(runtime.find("new-research-grid-background").is_none());
        runtime.update(|state, _| {
            state.session_pending_prompt = None;
            state.active_session = Some(SessionDetail {
                scoped_review_rules: Vec::new(),
                pacing_warnings: Vec::new(),
                swarm_overview_json: String::new(),
                summary: Some(SessionSummary {
                    agent_name: String::new(),
                    id: "session-example".to_owned(),
                    workspace_id: first.to_owned(),
                    title: "Example session".to_owned(),
                    last_message_at_ms: 1,
                }),
                messages: vec![beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::User as i32,
                    text: "Example objective".to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        });
        runtime.frame(0.1);
        assert!(runtime.find("session-message-0").is_some());
        assert!(runtime.find("new-research-grid-background").is_none());
        runtime.update(|state, _| state.active_session = None);
        runtime.frame(0.1);
        assert!(runtime.find("new-research-grid-background").is_none());
        runtime.update(|state, _| state.new_research_workspace_id = Some(second.to_owned()));
        runtime.frame(0.1);
        assert!(runtime.find("new-research-grid-background").is_none());
        assert!(runtime.find("new-research-swarm-control").is_none());
    }

    #[test]
    fn swarm_profile_rows_stay_inside_the_form_at_narrow_widths() {
        for width in [1200.0, 900.0, 720.0, 600.0] {
            let mut state = State {
                primary_view: PrimaryView::NewResearch,
                workspaces: vec![WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: "00000000-0000-4000-8000-000000000010".to_owned(),
                    name: "Example Workspace".to_owned(),
                    directory: "example-directory".to_owned(),
                }],
                new_research_workspace_id: Some("00000000-0000-4000-8000-000000000010".to_owned()),
                ..State::default()
            };
            state.connection = ConnectionStatus::Connected {
                major: 1,
                minor: 47,
            };
            state
                .features
                .iter_mut()
                .find(|feature| feature.id == beale_swarms::FEATURE_ID)
                .unwrap()
                .enabled = true;
            let mut runtime = Runtime::new(state, view, (width, 700.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            runtime.frame(0.01);
            let (stage, _) = runtime.presented("new-research-basic-swarm").unwrap();
            let (surface, _) = runtime.presented("content-surface").unwrap();
            assert!(stage[0] >= surface[0] - 1.0);
            assert!(stage[0] + stage[2] <= surface[0] + surface[2] + 1.0);
            for key in [
                "new-scan-swarm-row",
                "new-scan-leader-row",
                "new-scan-subagents-heading",
                "new-scan-deputies-row",
                "new-scan-workers-row",
                "swarm-editor-model-control-leader",
            ] {
                let (node, _) = runtime.presented(key).unwrap();
                assert!(node[0] >= stage[0] - 1.0);
                assert!(node[0] + node[2] <= stage[0] + stage[2] + 1.0);
            }
        }
    }

    #[test]
    fn peer_swarm_forms_render_every_role_at_wide_and_narrow_widths() {
        for (variant, graph) in [
            ("swarm-vdh-vvs", &beale_swarms::VDH_VVS_SWARM),
            ("swarm-oai-948", &beale_swarms::OAI_948_SWARM),
        ] {
            for width in [1200.0, 600.0] {
                let state = visual_preview::fixture(variant);
                let mut runtime = Runtime::new(state, view, (width, 1800.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                let (stage, _) = runtime.presented("new-research-workflow-swarm").unwrap();

                assert!(runtime.find("new-scan-deputies-edit").is_some());
                assert!(runtime.find("new-scan-workers-edit").is_some());
                assert!(runtime.find("swarm-editor-model-control-leader").is_some());
                assert!(stage[2] <= 640.0);
                assert_eq!(
                    new_research::swarm_model_config(&runtime.state).len(),
                    graph.nodes.len()
                );
                if width == 1200.0 {
                    let (x, y) = runtime.find("new-scan-deputies-edit").unwrap();
                    runtime.pointer_down(x, y);
                    runtime.pointer_up(x, y);
                    runtime.frame(0.1);
                    assert_eq!(runtime.state.swarm_models_group, Some(true));
                    assert!(runtime.find("swarm-models-group-dialog").is_some());
                    assert!(runtime.find("new-research-swarm-node-leader").is_none());
                    for role in graph
                        .nodes
                        .iter()
                        .filter(|role| role.role() == beale_contracts::swarms::Role::Deputy)
                    {
                        assert!(
                            runtime
                                .find(&format!("new-research-swarm-node-{}", role.id()))
                                .is_some()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn peer_swarm_configs_include_each_top_level_model() {
        for variant in ["swarm-vdh-vvs", "swarm-oai-948"] {
            let state = visual_preview::fixture(variant);
            let graph = beale_swarms::swarm_definition(&state.new_research_swarm_id).unwrap();
            let models = new_research::swarm_model_config(&state);
            assert_eq!(models.len(), graph.nodes.len());
            assert!(
                models
                    .iter()
                    .all(|model| graph.nodes.iter().any(|role| role.id() == model.node_id))
            );
            for role in graph.nodes.iter().filter(|role| role.is_top_level()) {
                assert_eq!(
                    models
                        .iter()
                        .filter(|model| model.node_id == role.id())
                        .count(),
                    1
                );
            }
            assert!(models.iter().all(|model| model.node_id != "main"));
        }
    }

    #[test]
    fn new_research_heading_does_not_require_graphs() {
        let state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: "00000000-0000-4000-8000-000000000011".to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            new_research_workspace_id: Some("00000000-0000-4000-8000-000000000011".to_owned()),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (900.0, 700.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-workspace-heading").is_some());
        assert!(runtime.find("new-research-swarm-control").is_none());
    }

    #[test]
    fn new_research_heading_switches_workspace_in_place() {
        let first_id = "00000000-0000-4000-8000-000000000011";
        let second_id = "00000000-0000-4000-8000-000000000012";
        let state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![
                WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: first_id.to_owned(),
                    name: "Example First".to_owned(),
                    directory: "example-first".to_owned(),
                },
                WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: second_id.to_owned(),
                    name: "Example Second".to_owned(),
                    directory: "example-second".to_owned(),
                },
            ],
            new_research_workspace_id: Some(first_id.to_owned()),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (900.0, 700.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .find("new-research-heading-workspace-chevron")
                .is_some()
        );
        let (prompt, _) = runtime.presented("new-research-heading-prompt").unwrap();
        let (picker, _) = runtime
            .presented("new-research-heading-workspace-control")
            .unwrap();
        let (heading, _) = runtime.presented("new-research-workspace-heading").unwrap();
        assert!(picker[0] >= prompt[0] + prompt[2]);
        assert!((picker[1] - prompt[1]).abs() < 8.0);
        let sentence_center = (prompt[0] + picker[0] + picker[2]) / 2.0;
        let heading_center = heading[0] + heading[2] / 2.0;
        assert!((sentence_center - heading_center).abs() < 2.0);
        let (x, y) = runtime
            .find("new-research-heading-workspace-control")
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::ResearchWorkspaceHeading)
        );
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.2);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(second_id)
        );
        assert_eq!(runtime.state.selection_menu, None);
    }

    #[test]
    fn blank_goal_limits_mean_unlimited_and_invalid_values_are_rejected() {
        assert_eq!(parse_goal_limit(""), Some(0));
        assert_eq!(parse_goal_limit("  "), Some(0));
        assert_eq!(parse_goal_limit("12"), Some(12));
        assert_eq!(parse_goal_limit("0"), None);
        assert_eq!(parse_goal_limit("+1"), None);
        assert_eq!(parse_goal_limit("-1"), None);
        assert_eq!(parse_goal_limit("1.5"), None);
        assert_eq!(parse_goal_limit("9223372036854775808"), None);
    }

    #[test]
    fn running_swarm_accepts_a_queued_message_and_restores_it_on_failure() {
        let saved = beale_swarms::VDH_VVS_SWARM.snapshot.clone();
        let detail = SessionDetail {
            summary: Some(beale_contracts::v1::SessionSummary {
                agent_name: String::new(),
                id: "00000000-0000-4000-8000-000000000012".into(),
                workspace_id: "00000000-0000-4000-8000-000000000011".into(),
                title: "Synthetic swarm".into(),
                last_message_at_ms: 1,
            }),
            swarm_id: saved.id.clone(),
            swarm_template_json: serde_json::to_string(&saved).unwrap(),
            ..Default::default()
        };
        let control = sessions::SubmissionControl::default();
        let mut state = State {
            session_generation: 1,
            session_busy: true,
            session_stop_id: Some("00000000-0000-4000-8000-000000000013".into()),
            session_submission: Some(control.clone()),
            active_session: Some(detail.clone()),
            ..State::default()
        };
        // The running request must be accepted before another can follow it.
        assert!(!swarm_attach_available(&state));
        control.mark_accepted();
        assert!(swarm_attach_available(&state));
        state.session_stopping = true;
        assert!(!swarm_attach_available(&state));
        state.session_stopping = false;
        // Ordinary sessions keep one turn at a time.
        let mut ordinary = detail;
        ordinary.swarm_id.clear();
        ordinary.swarm_template_json.clear();
        state.active_session = Some(ordinary);
        assert!(!swarm_attach_available(&state));
        // A rejected queued message returns to the composer, not the prompt of
        // the turn the scan is still running.
        state.session_pending_prompt = Some("Synthetic first objective".into());
        state.session_queued_prompt = Some("Synthetic follow-up".into());
        state.finish_session_turn(1, Err("Session request failed (409 Conflict)".into()));
        assert_eq!(state.new_research_prompt.text, "Synthetic follow-up");
        assert!(state.session_queued_prompt.is_none());
    }

    #[test]
    fn goal_turn_completion_updates_transcript_without_ending_the_stream() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let mut state = State {
            session_generation: 1,
            session_busy: true,
            session_pending_prompt: Some("Example objective".to_owned()),
            ..State::default()
        };
        let detail = SessionDetail {
            committed_turn_number: 0,
            scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
            summary: Some(SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "Example objective".to_owned(),
                last_message_at_ms: 1,
            }),
            messages: vec![beale_contracts::v1::SessionMessage {
                role: beale_contracts::v1::SessionRole::Assistant as i32,
                text: "First observation".to_owned(),
                ..Default::default()
            }],
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "model-example".to_owned(),
            goal: Some(beale_contracts::v1::SessionGoal {
                objective: "Example objective".to_owned(),
                status: beale_contracts::v1::GoalStatus::Active as i32,
                turns_used: 1,
                required_state: String::new(),
                max_turns: 0,
                max_duration_minutes: 0,
                active_ms: 1,
            }),
            first_turn_number: 1,
            swarm_id: String::new(),
            swarm_models: vec![],
            swarm_node_concurrency: vec![],
            swarm_template_json: String::new(),
            max_concurrent_workers: 0,
            total_duration_ms: 0,
            has_campaign_activity: false,
            token_usage: None,
            usage_snapshots: Vec::new(),
            model_usage: Vec::new(),
            swarm_agents: Vec::new(),
            swarm_handoffs: Vec::new(),
            agent_metrics: Vec::new(),
            subagents: Vec::new(),
            runbook_count: 0,
            active_runbook_count: 0,
            runbooks: Vec::new(),
        };
        state.apply_session_progress(
            1,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::TurnCompleted as i32,
                text: String::new(),
                tool: None,
                detail: Some(detail),
                segment_index: 0,
                ..Default::default()
            },
        );
        assert!(state.session_busy);
        assert!(state.session_pending_prompt.is_none());
        assert_eq!(
            state.active_session.unwrap().messages[0].text,
            "First observation"
        );
        assert_eq!(state.session_summaries[0].id, session_id);
    }

    #[test]
    fn new_research_workspace_selector_keeps_its_draft_choice() {
        let first = "00000000-0000-4000-8000-000000000001";
        let second = "00000000-0000-4000-8000-000000000002";
        let mut state = State {
            primary_view: PrimaryView::Home,
            workspace_id: Some(uuid::Uuid::parse_str(second).unwrap()),
            workspaces: [(first, "Example One"), (second, "Example Two")]
                .into_iter()
                .map(|(id, name)| WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: id.to_owned(),
                    name: name.to_owned(),
                    directory: "example-directory".to_owned(),
                })
                .collect(),
            // The operator kept the sidenav open after the window narrowed.
            window_narrow: true,
            ..State::default()
        };
        state.start_new_research();
        assert_eq!(state.new_research_workspace_id.as_deref(), Some(second));
        // Keep enough room below the ribbon for the menu to overlap the input.
        let draft = "Example draft line\n".repeat(5);
        state.new_research_prompt.replace_text(draft.clone());
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let first_session = format!("home-session-{first}");
        let second_session = format!("home-session-{second}");
        assert!(runtime.find(&second_session).is_some());
        assert!(runtime.find(&first_session).is_none());
        let (workspace_row, _) = runtime
            .presented(&format!("home-workspace-{second}"))
            .unwrap();
        let (session_row, _) = runtime.presented(&second_session).unwrap();
        assert!(session_row[1] >= workspace_row[1] + workspace_row[3]);
        let (x, y) = runtime.find("new-research-workspace-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::ResearchWorkspace)
        );
        assert!(runtime.find("selection-menu-item-0").is_some());
        assert!(runtime.find("selection-menu-item-1").is_some());
        let (item, _) = runtime.presented("selection-menu-item-0").unwrap();
        let (composer, _) = runtime.presented("new-research-composer").unwrap();
        let overlap_left = item[0].max(composer[0]);
        let overlap_right = (item[0] + item[2]).min(composer[0] + composer[2]);
        assert!(overlap_right - overlap_left > 20.0);
        let x = overlap_left + 12.0;
        let y = item[1] + item[3] / 2.0;
        assert!(y > composer[1] && y < composer[1] + composer[3]);
        let top = runtime.element_at(x, y).unwrap();
        assert!(top.path().contains("selection-menu"), "top={top:?}");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(first)
        );
        assert_eq!(runtime.state.new_research_prompt.text, draft);
        assert_eq!(runtime.state.workspace_id.unwrap().to_string(), second);
        assert!(runtime.find(&first_session).is_some());
        assert!(runtime.find(&second_session).is_none());
        let history = runtime.state.view_history.back.len();
        let (x, y) = runtime.find(&first_session).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert_eq!(runtime.state.view_history.back.len(), history);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(first)
        );
        runtime.state.navigate_to(ViewLocation::Home);
        runtime.state.start_new_research();
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(first)
        );

        let mut late = State {
            primary_view: PrimaryView::NewResearch,
            workspace_id: Some(uuid::Uuid::parse_str(second).unwrap()),
            ..State::default()
        };
        assert!(late.apply_workspace_list(Ok(runtime.state.workspaces.clone())));
        assert_eq!(late.new_research_workspace_id.as_deref(), Some(second));
    }

    #[test]
    fn opening_saved_session_keeps_its_sidebar_row_without_a_draft_row() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            session_summaries: vec![SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "Example Session".to_owned(),
                last_message_at_ms: 1,
            }],
            new_research_workspace_id: Some(workspace_id.to_owned()),
            session_loading_id: Some(session_id.to_owned()),
            session_busy: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .find(&format!("home-session-{session_id}"))
                .is_some()
        );
        assert!(
            runtime
                .find(&format!("home-session-{workspace_id}"))
                .is_none()
        );
        assert!(runtime.find("new-research-workspace-control").is_none());
        assert!(runtime.find("new-research-repeat-control").is_none());
    }

    #[test]
    fn failed_reload_keeps_the_open_session_and_live_activity() {
        let session_id = uuid::Uuid::new_v4().to_string();
        let mut state = State {
            session_generation: 1,
            session_loading_id: Some(session_id.clone()),
            session_busy: true,
            active_session: Some(SessionDetail {
                scoped_review_rules: Vec::new(),
                pacing_warnings: Vec::new(),
                swarm_overview_json: String::new(),
                summary: Some(SessionSummary {
                    agent_name: String::new(),
                    id: session_id,
                    workspace_id: uuid::Uuid::new_v4().to_string(),
                    title: "Example Session".to_owned(),
                    last_message_at_ms: 1,
                }),
                ..Default::default()
            }),
            session_live_events: vec![SessionStreamEvent {
                kind: SessionStreamKind::ReasoningDelta as i32,
                text: "Example progress".to_owned(),
                segment_index: 1,
                ..Default::default()
            }],
            ..State::default()
        };
        state.finish_session_load(1, Err("Invalid app-server session detail".to_owned()));
        assert!(state.active_session.is_some());
        assert_eq!(state.session_live_events.len(), 1);
        assert!(state.session_work_expanded.contains(&0));
        assert_eq!(state.session_error, "Invalid app-server session detail");
    }

    #[test]
    fn failed_turn_keeps_live_activity_expanded() {
        let mut state = State {
            session_generation: 1,
            session_busy: true,
            session_live_events: vec![SessionStreamEvent {
                kind: SessionStreamKind::ToolStarted as i32,
                ..Default::default()
            }],
            ..State::default()
        };
        state.finish_session_turn(1, Err("Example provider failure".to_owned()));
        assert!(state.session_work_expanded.contains(&0));
        assert_eq!(state.session_live_events.len(), 1);
        assert_eq!(state.session_error, "Example provider failure");
    }

    #[test]
    fn completed_turn_reuses_the_draft_view_and_replaces_the_new_session_row() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            new_research_workspace_id: Some(workspace_id.to_owned()),
            session_pending_prompt: Some("Echo example".to_owned()),
            session_busy: true,
            session_generation: 1,
            ..State::default()
        };
        let detail = SessionDetail {
            committed_turn_number: 0,
            scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
            summary: Some(SessionSummary {
                agent_name: String::new(),
                id: session_id.to_owned(),
                workspace_id: workspace_id.to_owned(),
                title: "Echo example".to_owned(),
                last_message_at_ms: 1,
            }),
            messages: vec![
                beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::User as i32,
                    text: "Echo example".to_owned(),
                    tools: Vec::new(),
                    reasoning_summaries: Vec::new(),
                    duration_ms: 0,
                    commentary: Vec::new(),
                    agent_role: String::new(),
                },
                beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::Assistant as i32,
                    text: "Echo example".to_owned(),
                    tools: Vec::new(),
                    reasoning_summaries: Vec::new(),
                    duration_ms: 1_234,
                    commentary: Vec::new(),
                    agent_role: "main".to_owned(),
                },
            ],
            provider: ProviderId::Openai as i32,
            method: AuthMethod::Subscription as i32,
            model: "model-example".to_owned(),
            goal: None,
            first_turn_number: 1,
            swarm_id: String::new(),
            swarm_models: vec![],
            swarm_node_concurrency: vec![],
            swarm_template_json: String::new(),
            max_concurrent_workers: 0,
            total_duration_ms: 1_234,
            has_campaign_activity: false,
            token_usage: None,
            usage_snapshots: Vec::new(),
            model_usage: Vec::new(),
            swarm_agents: Vec::new(),
            swarm_handoffs: Vec::new(),
            agent_metrics: Vec::new(),
            subagents: Vec::new(),
            runbook_count: 0,
            active_runbook_count: 0,
            runbooks: Vec::new(),
        };
        state.finish_session_turn(1, Ok(detail));
        assert_eq!(state.primary_view, PrimaryView::NewResearch);
        assert!(!state.session_busy);
        assert!(state.session_pending_prompt.is_none());
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-model-control").is_some());
        assert!(runtime.find("new-research-workspace-control").is_none());
        assert!(
            runtime
                .find(&format!("home-session-{session_id}"))
                .is_some()
        );
        assert!(
            runtime
                .find(&format!("home-session-{workspace_id}"))
                .is_none()
        );
        assert!(runtime.find("session-message-0").is_some());
        assert!(runtime.find("session-message-1").is_some());
        let (user_row, _) = runtime.presented("session-message-0").unwrap();
        let (user_bubble, _) = runtime.presented("session-message-0-bubble").unwrap();
        let (assistant_row, _) = runtime.presented("session-message-1").unwrap();
        assert!(user_bubble[0] > user_row[0] + user_row[2] * 0.4);
        assert!((user_bubble[0] + user_bubble[2] - user_row[0] - user_row[2]).abs() < 1.0);
        assert_eq!(assistant_row[0], user_row[0]);
        let (x, y) = runtime.find("session-message-0-text").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.cursor(), Cursor::Text);
        let clipboard = rune::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        runtime.update(|_, tx| tx.select_text("session-message-0-text", 0..12));
        runtime.frame(2.0 / 60.0);
        assert_eq!(runtime.selected_text().as_deref(), Some("Echo example"));
        runtime.key(KeyEvent {
            key: Key::Command('c'),
            mods: rune::Mods {
                cmd: true,
                ..rune::Mods::default()
            },
        });
        runtime.frame(3.0 / 60.0);
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some("Echo example")
        );
        assert!(runtime.find("new-research-composer").is_some());
        let saved = runtime.state.active_session.clone().unwrap();
        let mut revisited = State {
            primary_view: PrimaryView::NewResearch,
            session_generation: 2,
            session_busy: true,
            ..State::default()
        };
        revisited.finish_session_load(2, Ok(saved));
        let mut reopened = Runtime::new(revisited, view, (840.0, 600.0), Env::new(true, 1.0));
        reopened.frame(0.0);
        assert!(reopened.find("new-research-model-control").is_some());
        assert!(reopened.find("new-research-workspace-control").is_none());
        assert!(reopened.find("new-research-composer").is_some());
    }

    #[test]
    fn session_history_arrow_keys_restore_the_current_draft() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                workspaces: vec![WorkspaceSummary {
                    logo_rgba: Vec::new(),
                    id: workspace_id.to_owned(),
                    name: "Example Workspace".to_owned(),
                    directory: "example-directory".to_owned(),
                }],
                new_research_workspace_id: Some(workspace_id.to_owned()),
                new_research_prompt: TextEdit::new("Unsent example"),
                active_session: Some(SessionDetail {
                    committed_turn_number: 0,
                    scoped_review_rules: Vec::new(),
                    pacing_warnings: Vec::new(),
                    swarm_overview_json: String::new(),
                    summary: Some(SessionSummary {
                        agent_name: String::new(),
                        id: session_id.to_owned(),
                        workspace_id: workspace_id.to_owned(),
                        title: "Example Session".to_owned(),
                        last_message_at_ms: 1,
                    }),
                    messages: vec![
                        beale_contracts::v1::SessionMessage {
                            role: beale_contracts::v1::SessionRole::User as i32,
                            text: "First example".to_owned(),
                            ..Default::default()
                        },
                        beale_contracts::v1::SessionMessage {
                            role: beale_contracts::v1::SessionRole::Assistant as i32,
                            text: "First reply".to_owned(),
                            ..Default::default()
                        },
                        beale_contracts::v1::SessionMessage {
                            role: beale_contracts::v1::SessionRole::User as i32,
                            text: "Second example".to_owned(),
                            ..Default::default()
                        },
                    ],
                    provider: ProviderId::Openai as i32,
                    method: AuthMethod::Subscription as i32,
                    model: "model-example".to_owned(),
                    goal: None,
                    first_turn_number: 1,
                    swarm_id: String::new(),
                    swarm_models: vec![],
                    swarm_node_concurrency: vec![],
                    swarm_template_json: String::new(),
                    max_concurrent_workers: 0,
                    total_duration_ms: 0,
                    has_campaign_activity: false,
                    token_usage: None,
                    usage_snapshots: Vec::new(),
                    model_usage: Vec::new(),
                    swarm_agents: Vec::new(),
                    swarm_handoffs: Vec::new(),
                    agent_metrics: Vec::new(),
                    subagents: Vec::new(),
                    runbook_count: 0,
                    active_runbook_count: 0,
                    runbooks: Vec::new(),
                }),
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("session-history-previous").is_none());
        assert!(runtime.find("session-history-next").is_none());
        let (x, y) = runtime.find("new-research-composer-input").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let press_arrow = |runtime: &mut Runtime<State>, key: Key| {
            runtime.key(KeyEvent {
                key,
                mods: rune::Mods::default(),
            });
            runtime.frame(0.0);
        };
        press_arrow(&mut runtime, Key::Up);
        assert_eq!(runtime.state.new_research_prompt.text, "Second example");
        press_arrow(&mut runtime, Key::Up);
        assert_eq!(runtime.state.new_research_prompt.text, "First example");
        press_arrow(&mut runtime, Key::Down);
        assert_eq!(runtime.state.new_research_prompt.text, "Second example");
        press_arrow(&mut runtime, Key::Down);
        assert_eq!(runtime.state.new_research_prompt.text, "Unsent example");
        runtime
            .state
            .new_research_prompt
            .replace_text("First line\nSecond line");
        runtime.frame(0.0);
        press_arrow(&mut runtime, Key::Up);
        assert_eq!(
            runtime.state.new_research_prompt.text,
            "First line\nSecond line"
        );
        assert_eq!(
            runtime
                .state
                .new_research_prompt
                .line_of_byte(runtime.state.new_research_prompt.focus),
            0
        );
        press_arrow(&mut runtime, Key::Up);
        assert_eq!(runtime.state.new_research_prompt.text, "Second example");
        let (x, y) = runtime.find("new-research-composer-input").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.paste(" edited");
        runtime.frame(0.0);
        assert!(!runtime.state.session_input_history.can_next());
        runtime.state.start_new_research();
        assert!(!runtime.state.session_input_history.can_next());
    }

    #[test]
    fn composer_grows_with_new_lines_and_keeps_the_send_button_centered() {
        let state = visual_preview::fixture("research");
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (initial, _) = runtime.presented("new-research-composer").unwrap();
        let (x, y) = runtime.find("new-research-composer-input").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.paste("First line");
        runtime.frame(0.0);
        runtime.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        runtime.paste("Second line");
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(
            runtime.state.new_research_prompt.text,
            "First line\nSecond line"
        );
        let (expanded, _) = runtime.presented("new-research-composer").unwrap();
        let (send, _) = runtime.presented("new-research-send").unwrap();
        let (input, _) = runtime.presented("new-research-composer-input").unwrap();
        assert!(expanded[3] > initial[3]);
        assert!((expanded[1] + expanded[3] - initial[1] - initial[3]).abs() < 1.0);
        assert!((expanded[1] + expanded[3] * 0.5 - send[1] - send[3] * 0.5).abs() < 1.0);
        assert!(send[0] >= input[0] + input[2]);

        runtime.update(|state, _| state.new_research_prompt.clear());
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        let (cleared, _) = runtime.presented("new-research-composer").unwrap();
        assert!((cleared[3] - initial[3]).abs() < 1.0);
    }

    #[test]
    fn composer_ribbon_slides_down_when_a_session_starts() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("research"),
            view,
            (840.0, 600.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (before, _) = runtime.presented("new-research-ribbon").unwrap();
        runtime.update(|state, _| state.session_busy = true);
        runtime.frame(0.0);
        runtime.frame(0.1);
        let (during, _) = runtime.presented("new-research-ribbon").unwrap();
        let (composer_during, _) = runtime.presented("new-research-composer").unwrap();
        assert!(during[1] > before[1]);
        assert!(during[1] + during[3] > composer_during[1]);
        runtime.frame(1.0);
        assert!(runtime.find("new-research-ribbon").is_none());
        assert!(runtime.find("new-research-workspace-control").is_none());
        assert!(runtime.find("new-research-repeat-control").is_none());
        assert!(runtime.find("new-research-composer").is_some());
    }

    #[test]
    fn session_transcript_formats_completed_and_streaming_markdown() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            active_session: Some(SessionDetail {
                committed_turn_number: 0,
        scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
                summary: Some(SessionSummary {
                    agent_name: String::new(),
                    id: "00000000-0000-4000-8000-000000000002".to_owned(),
                    workspace_id: "00000000-0000-4000-8000-000000000001".to_owned(),
                    title: "Example".to_owned(),
                    last_message_at_ms: 1,
                }),
                messages: vec![beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::Assistant as i32,
                    text: "# Findings\n\n**Checked** `example.txt`.\n\n- First\n- Second\n\n```sh\nprintf ok\n```".to_owned(),
                    tools: Vec::new(),
                    reasoning_summaries: Vec::new(),
                    duration_ms: 1_000,
                    commentary: Vec::new(),
                    agent_role: "main".to_owned(),
                }],
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                goal: None,
                first_turn_number: 1,
                swarm_id: String::new(),
                swarm_models: vec![],
                swarm_node_concurrency: vec![],
                swarm_template_json: String::new(),
            max_concurrent_workers: 0,
                total_duration_ms: 1_000,
                has_campaign_activity: false,
                token_usage: None,
                usage_snapshots: Vec::new(),
            model_usage: Vec::new(),
swarm_agents: Vec::new(),
swarm_handoffs: Vec::new(),
            agent_metrics: Vec::new(),
            subagents: Vec::new(),
runbook_count: 0,
active_runbook_count: 0,
            runbooks: Vec::new(),
            }),
            session_busy: true,
            session_live_events: vec![SessionStreamEvent {
            runbook_progress: None,
                kind: SessionStreamKind::MessageDelta as i32,
                text: "**Streaming** `content` and\n\n```sh\nprintf".to_owned(),
                tool: None,
                detail: None,
                segment_index: 0,
                ..Default::default()
            }],
            ..State::default()
        };
        state.session_work_expanded.insert(0);
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-message-0-markdown").is_some());
        assert!(runtime.find("session-live-message-0-markdown").is_some());
        assert!(runtime.find("session-reasoning-unavailable-0").is_some());
        let text = runtime
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .collect::<Vec<_>>()
            .join("\n");
        for expected in [
            "Findings",
            "Checked",
            "example.txt",
            "First",
            "Second",
            "printf ok",
            "Streaming",
            "content",
            "printf",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in {text:?}");
        }
        assert!(!text.contains("**Checked**"));
        assert!(!text.contains("```sh"));
    }

    #[test]
    fn user_message_wraps_with_canvas_open_at_narrow_width() {
        let state = State {
            primary_view: PrimaryView::NewResearch,
            canvas_open: true,
            active_session: Some(SessionDetail {
                committed_turn_number: 0,
        scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
                summary: None,
                messages: vec![beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::User as i32,
                    text: "Review the example workspace instructions and summarize the steps in a clear, concise response.".to_owned(),
                    tools: Vec::new(),
                    reasoning_summaries: Vec::new(),
                    duration_ms: 0,
                    commentary: Vec::new(),
                    agent_role: String::new(),
                }],
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                goal: None,
                first_turn_number: 1,
                swarm_id: String::new(),
                swarm_models: vec![],
                swarm_node_concurrency: vec![],
                swarm_template_json: String::new(),
            max_concurrent_workers: 0,
                total_duration_ms: 0,
                has_campaign_activity: false,
                token_usage: None,
                usage_snapshots: Vec::new(),
            model_usage: Vec::new(),
swarm_agents: Vec::new(),
swarm_handoffs: Vec::new(),
            agent_metrics: Vec::new(),
            subagents: Vec::new(),
runbook_count: 0,
active_runbook_count: 0,
            runbooks: Vec::new(),
            }),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1032.0, 980.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (main, _) = runtime.presented("content-surface").unwrap();
        let (row, _) = runtime.presented("session-message-0").unwrap();
        let (bubble, _) = runtime.presented("session-message-0-bubble").unwrap();
        let (text, _) = runtime.presented("session-message-0-text").unwrap();
        assert!(bubble[0] >= row[0], "row={row:?} bubble={bubble:?}");
        assert!(
            bubble[0] + bubble[2] <= row[0] + row[2] + 1.0,
            "row={row:?} bubble={bubble:?}"
        );
        assert!(
            bubble[0] + bubble[2] <= main[0] + main[2],
            "main={main:?} bubble={bubble:?}"
        );
        assert!(
            text[0] + text[2] <= bubble[0] + bubble[2] - 12.0,
            "text={text:?} bubble={bubble:?}"
        );
        assert!(text[3] > 40.0, "message did not wrap: {text:?}");
    }

    #[test]
    fn session_tool_details_mount_only_when_expanded() {
        let workspace_id = "00000000-0000-4000-8000-000000000001";
        let session_id = "00000000-0000-4000-8000-000000000002";
        let tool_id = "00000000-0000-4000-8000-000000000003";
        let state = State {
            primary_view: PrimaryView::NewResearch,
            active_session: Some(SessionDetail {
                committed_turn_number: 0,
                scoped_review_rules: Vec::new(),
                pacing_warnings: Vec::new(),
                swarm_overview_json: String::new(),
                summary: Some(SessionSummary {
                    agent_name: String::new(),
                    id: session_id.to_owned(),
                    workspace_id: workspace_id.to_owned(),
                    title: "Example".to_owned(),
                    last_message_at_ms: 1,
                }),
                messages: vec![beale_contracts::v1::SessionMessage {
                    role: beale_contracts::v1::SessionRole::Assistant as i32,
                    text: "Done".to_owned(),
                    tools: vec![
                        beale_contracts::v1::SessionToolSummary {
                            id: tool_id.to_owned(),
                            name: "read".to_owned(),
                            summary: "Read example.txt".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                        beale_contracts::v1::SessionToolSummary {
                            id: "00000000-0000-4000-8000-000000000005".to_owned(),
                            name: "webfetch".to_owned(),
                            summary: "Web view https://example.test/a".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                        beale_contracts::v1::SessionToolSummary {
                            id: "00000000-0000-4000-8000-000000000006".to_owned(),
                            name: "surface_read".to_owned(),
                            summary: "Surface name: Example repository".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                        beale_contracts::v1::SessionToolSummary {
                            id: "00000000-0000-4000-8000-000000000007".to_owned(),
                            name: "findings_read".to_owned(),
                            summary: "Finding title: Example finding".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                        beale_contracts::v1::SessionToolSummary {
                            id: "00000000-0000-4000-8000-000000000008".to_owned(),
                            name: "memory_read".to_owned(),
                            summary: "Memory name: Example service".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                        beale_contracts::v1::SessionToolSummary {
                            id: "00000000-0000-4000-8000-000000000009".to_owned(),
                            name: "runbook_get".to_owned(),
                            summary: "Runbook title: Example procedure".to_owned(),
                            is_error: false,
                            agent_role: "main".to_owned(),
                        },
                    ],
                    reasoning_summaries: vec![beale_contracts::v1::SessionReasoningSummary {
                        text: "Checking the example file.".to_owned(),
                        after_tool_count: 0,
                        agent_role: "main".to_owned(),
                    }],
                    duration_ms: 2_345,
                    commentary: vec![beale_contracts::v1::SessionCommentary {
                        text: "Reading the example file.".to_owned(),
                        after_tool_count: 0,
                        agent_role: "main".to_owned(),
                    }],
                    agent_role: "main".to_owned(),
                }],
                provider: ProviderId::Openai as i32,
                method: AuthMethod::ApiKey as i32,
                model: "model-example".to_owned(),
                goal: None,
                first_turn_number: 1,
                swarm_id: String::new(),
                swarm_models: vec![],
                swarm_node_concurrency: vec![],
                swarm_template_json: String::new(),
                max_concurrent_workers: 0,
                total_duration_ms: 2_345,
                has_campaign_activity: false,
                token_usage: None,
                usage_snapshots: Vec::new(),
                model_usage: Vec::new(),
                swarm_agents: Vec::new(),
                swarm_handoffs: Vec::new(),
                agent_metrics: Vec::new(),
                subagents: Vec::new(),
                runbook_count: 0,
                active_runbook_count: 0,
                runbooks: Vec::new(),
            }),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-work-header-0").is_some());
        assert!(runtime.find("session-message-0").is_some());
        assert!(runtime.find("session-reasoning-0-0").is_none());
        assert!(runtime.find("session-commentary-0-0").is_none());
        assert!(
            runtime
                .find(&format!("session-tool-button-{tool_id}"))
                .is_none()
        );
        let (x, y) = runtime.find("session-work-header-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.5);
        assert!(runtime.find("session-reasoning-0-0").is_some());
        assert!(runtime.find("session-commentary-0-0").is_some());
        let (reasoning_bounds, _) = runtime.presented("session-reasoning-0-0").unwrap();
        assert!(
            runtime
                .find(&format!("session-tool-series-button-{tool_id}"))
                .is_some()
        );
        assert!(
            runtime
                .find(&format!("session-tool-button-{tool_id}"))
                .is_none()
        );
        let (x, y) = runtime
            .find(&format!("session-tool-series-button-{tool_id}"))
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.75);
        let (tool_bounds, _) = runtime
            .presented(&format!("session-tool-button-{tool_id}"))
            .unwrap();
        assert!(reasoning_bounds[1] < tool_bounds[1]);
        assert!(
            runtime
                .presented(&format!("session-tool-button-{tool_id}"))
                .is_some()
        );
        assert!(
            runtime
                .presented(&format!("session-tool-detail-{tool_id}"))
                .is_none()
        );
        let (x, y) = runtime
            .find(&format!("session-tool-button-{tool_id}"))
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.expanded_tool_id.as_deref(), Some(tool_id));
        assert!(
            runtime
                .presented(&format!("session-tool-detail-{tool_id}"))
                .is_some()
        );
    }

    #[test]
    fn live_swarm_commit_retires_only_committed_turn_events_and_usage() {
        use beale_contracts::v1::{
            SessionMessage, SessionModelUsage, SessionRole, SessionTokenUsage,
        };
        let usage = SessionTokenUsage {
            input_tokens: 100,
            measured_calls: 1,
            total_calls: 1,
            ..Default::default()
        };
        let model = SessionModelUsage {
            provider: 1,
            method: 1,
            model: "example-model".into(),
            role: "leader".into(),
            usage: Some(usage.clone()),
        };
        let mut state = State {
            session_busy: true,
            session_generation: 7,
            session_pending_turn: 1,
            session_pending_prompt: Some("Synthetic prompt".into()),
            ..Default::default()
        };
        for number in [1, 2] {
            state.apply_session_progress(
                7,
                SessionStreamEvent {
                    kind: SessionStreamKind::MessageDelta as i32,
                    turn_number: number,
                    segment_index: 1,
                    text: format!("Synthetic answer {number}"),
                    agent_role: "leader".into(),
                    ..Default::default()
                },
            );
            state.apply_session_progress(
                7,
                SessionStreamEvent {
                    kind: SessionStreamKind::UsageUpdated as i32,
                    turn_number: number,
                    usage_delta: Some(model.clone()),
                    ..Default::default()
                },
            );
        }
        let started = state.session_turn_started;
        let detail = SessionDetail {
            committed_turn_number: 1,
            token_usage: Some(usage.clone()),
            model_usage: vec![model.clone()],
            messages: vec![SessionMessage {
                role: SessionRole::Assistant as i32,
                text: "Synthetic answer 1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                kind: SessionStreamKind::SwarmUpdated as i32,
                detail: Some(detail.clone()),
                ..Default::default()
            },
        );
        assert_eq!(state.session_live_events.len(), 2);
        assert!(state.session_live_events.iter().all(|e| e.turn_number == 2));
        assert!(state.session_pending_prompt.is_none());
        assert_eq!(state.session_turn_started, started);
        assert_eq!(
            sessions::detail_with_live_usage(
                state.active_session.as_ref(),
                &state.session_live_events,
                0
            )
            .unwrap()
            .token_usage
            .unwrap()
            .input_tokens,
            200
        );
        // A delayed event from the committed turn cannot revive its usage or text.
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                kind: SessionStreamKind::UsageUpdated as i32,
                turn_number: 1,
                usage_delta: Some(model),
                ..Default::default()
            },
        );
        assert_eq!(state.session_live_events.len(), 2);
        let mut latest = detail.clone();
        latest.committed_turn_number = 2;
        latest.token_usage.as_mut().unwrap().input_tokens = 200;
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                kind: SessionStreamKind::SwarmUpdated as i32,
                detail: Some(latest),
                ..Default::default()
            },
        );
        assert!(state.session_live_events.is_empty());
        assert!(state.session_turn_started.is_none());
        assert_eq!(
            sessions::detail_with_live_usage(
                state.active_session.as_ref(),
                &state.session_live_events,
                0
            )
            .unwrap()
            .token_usage
            .unwrap()
            .input_tokens,
            200
        );
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                kind: SessionStreamKind::SwarmUpdated as i32,
                detail: Some(detail),
                ..Default::default()
            },
        );
        assert_eq!(state.active_session.unwrap().committed_turn_number, 2);
    }

    #[test]
    fn swarm_refresh_updates_summary_and_canvas_and_drops_stale_activity() {
        use beale_contracts::v1::SessionSubagentSummary;
        let child = |status: &str| SessionSubagentSummary {
            id: "child-example".into(),
            parent_role: "research_deputy".into(),
            role: "scout".into(),
            task: "Synthetic task".into(),
            status: status.into(),
            completed_at_ms: if status == "active" { 0 } else { 1000 },
        };
        let mut state = crate::visual_preview::fixture("stage9-status");
        let mut detail = state.active_session.clone().unwrap();
        let id = detail.summary.as_ref().unwrap().id.clone();
        let other = SessionSummary {
            agent_name: String::new(),
            id: "other-session-example".into(),
            ..detail.summary.clone().unwrap()
        };
        state.session_summaries = vec![other.clone(), detail.summary.clone().unwrap()];
        state.session_generation = 4;
        state.swarm_refreshing = true;
        state.session_live_events.push(SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            subagent: Some(child("active")),
            ..Default::default()
        });
        state
            .session_agent_started_at
            .insert("research_deputy".into(), Instant::now());
        state.canvas_subagent = Some(subagent_canvas::SubagentCanvas {
            session_id: id.clone(),
            summary: child("active"),
            detail: None,
            loading: false,
            error: String::new(),
            generation: 0,
        });
        detail.subagents = vec![child("completed")];
        let summary = detail.summary.as_mut().unwrap();
        summary.title = "Synthetic refreshed title".into();
        summary.last_message_at_ms += 1;
        // A stale generation or another open session leaves the scan as is.
        state.apply_swarm_refresh(3, &id, Ok(detail.clone()));
        assert!(!state.swarm_refreshing);
        state.apply_swarm_refresh(4, "other-session-example", Ok(detail.clone()));
        assert_eq!(state.session_live_events.len(), 1);
        assert_ne!(state.active_session.as_ref(), Some(&detail));
        state.apply_swarm_refresh(4, &id, Ok(detail.clone()));
        assert_eq!(state.active_session.as_ref(), Some(&detail));
        assert!(state.session_live_events.is_empty());
        assert!(state.session_agent_started_at.is_empty());
        assert_eq!(
            state.session_summaries,
            [detail.summary.clone().unwrap(), other]
        );
        assert_eq!(
            state.canvas_subagent.as_ref().unwrap().summary.status,
            "completed"
        );
    }

    #[test]
    fn running_swarm_refresh_runs_only_in_the_scan_view() {
        let mut state = crate::visual_preview::fixture("stage9-status");
        let id = state
            .active_session
            .as_ref()
            .and_then(|detail| detail.summary.as_ref())
            .unwrap()
            .id
            .clone();
        state.primary_view = PrimaryView::NewResearch;
        state.session_busy = false;
        state.session_loading_id = None;
        assert_eq!(running_swarm_to_refresh(&state), Some(id));
        for view in [
            PrimaryView::Home,
            PrimaryView::Settings,
            PrimaryView::Fleet,
            PrimaryView::Workspace,
        ] {
            state.primary_view = view;
            assert_eq!(running_swarm_to_refresh(&state), None);
        }
        state.primary_view = PrimaryView::NewResearch;
        state.swarm_refreshing = true;
        assert_eq!(running_swarm_to_refresh(&state), None);
    }

    #[test]
    fn live_swarm_updates_preserve_output_and_reject_old_sessions_and_generations() {
        let mut state = crate::visual_preview::fixture("stage9-status");
        let mut detail = state.active_session.take().unwrap();
        state.session_busy = true;
        state.session_generation = 7;
        state.session_pending_prompt = Some("Synthetic pending prompt".into());
        state.session_agent_role = "leader".into();
        state.session_agent_tab_manual = true;
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                text: "Synthetic live output".into(),
                agent_role: "leader".into(),
                segment_index: 1,
                ..Default::default()
            },
        );
        let live_count = state.session_live_events.len();
        assert!(live_count > 0);
        detail.pacing_warnings = vec!["Synthetic authority warning".into()];
        let event = SessionStreamEvent {
            kind: SessionStreamKind::SwarmUpdated as i32,
            detail: Some(detail.clone()),
            ..Default::default()
        };
        state.apply_session_progress(7, event.clone());
        assert_eq!(state.active_session.as_ref().unwrap(), &detail);
        assert_eq!(state.session_live_events.len(), live_count);
        assert_eq!(
            state.session_pending_prompt.as_deref(),
            Some("Synthetic pending prompt")
        );
        assert_eq!(state.session_agent_role, "leader");
        let mut updated = detail.clone();
        updated.pacing_warnings.clear();
        state.apply_session_progress(
            6,
            SessionStreamEvent {
                detail: Some(updated.clone()),
                ..event.clone()
            },
        );
        assert_eq!(state.active_session.as_ref().unwrap(), &detail);
        updated.summary.as_mut().unwrap().id = uuid::Uuid::new_v4().to_string();
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                detail: Some(updated),
                ..event
            },
        );
        assert_eq!(state.active_session.as_ref().unwrap(), &detail);
    }

    #[test]
    fn streaming_progress_updates_the_visible_work_group() {
        let tool = beale_contracts::v1::SessionToolSummary {
            id: "00000000-0000-4000-8000-000000000003".to_owned(),
            name: "read".to_owned(),
            summary: "Read example.txt".to_owned(),
            is_error: false,
            agent_role: "main".to_owned(),
        };
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            session_busy: true,
            session_stop_id: Some("00000000-0000-4000-8000-000000000004".to_owned()),
            session_generation: 7,
            session_pending_prompt: Some("Inspect example.txt".to_owned()),
            ..State::default()
        };
        for text in ["Checking ", "example"] {
            state.apply_session_progress(
                7,
                SessionStreamEvent {
                    runbook_progress: None,
                    kind: SessionStreamKind::ReasoningDelta as i32,
                    text: text.to_owned(),
                    tool: None,
                    detail: None,
                    segment_index: 1,
                    ..Default::default()
                },
            );
        }
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::ToolStarted as i32,
                text: String::new(),
                tool: Some(tool.clone()),
                detail: None,
                segment_index: 0,
                tool_detail: Some(SessionToolDetailPage {
                    id: "00000000-0000-4000-8000-000000000003".to_owned(),
                    name: "read".to_owned(),
                    arguments: "{\"path\":\"example.txt\"}".to_owned(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        state.apply_session_progress(
            7,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::ToolFinished as i32,
                text: String::new(),
                tool: Some(tool),
                detail: None,
                segment_index: 0,
                tool_detail: Some(SessionToolDetailPage {
                    id: "00000000-0000-4000-8000-000000000003".to_owned(),
                    name: "read".to_owned(),
                    arguments: "{\"path\":\"example.txt\"}".to_owned(),
                    output: "Example result".to_owned(),
                    next_offset: 14,
                    total_bytes: 14,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        state.apply_session_progress(
            6,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::MessageDelta as i32,
                text: "stale".to_owned(),
                tool: None,
                detail: None,
                segment_index: 1,
                ..Default::default()
            },
        );
        assert_eq!(state.session_live_events.len(), 2);
        assert_eq!(state.session_live_events[0].text, "Checking example");
        assert_eq!(
            state.session_live_events[1].kind,
            SessionStreamKind::ToolFinished as i32
        );
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-stop").is_some());
        assert!(runtime.find("session-current-work-header").is_some());
        assert!(runtime.find("session-live-reasoning-0").is_some());
        assert!(
            runtime
                .find("session-tool-00000000-0000-4000-8000-000000000003")
                .is_some()
        );
        let (x, y) = runtime
            .find("session-tool-button-00000000-0000-4000-8000-000000000003")
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.tool_detail.as_ref().unwrap().output,
            "Example result"
        );
    }

    #[test]
    fn new_research_model_selector_changes_only_the_draft() {
        let state = State {
            primary_view: PrimaryView::Home,
            auth_loaded: true,
            lead_provider: Some(Provider::OpenAi),
            auth_status: [
                AuthStatus {
                    subscription: true,
                    ..AuthStatus::default()
                },
                AuthStatus {
                    subscription: true,
                    ..AuthStatus::default()
                },
                AuthStatus::default(),
                AuthStatus::default(),
                AuthStatus::default(),
            ],
            model_catalogs: [
                Some(ModelCatalog {
                    models: vec![
                        provider_models::ModelEntry {
                            id: "example-lead".to_owned(),
                            name: "Example Lead".to_owned(),
                        },
                        provider_models::ModelEntry {
                            id: "example-small".to_owned(),
                            name: "Example Small".to_owned(),
                        },
                    ],
                    lead: "example-lead".to_owned(),
                    small: "example-small".to_owned(),
                }),
                None,
                Some(ModelCatalog {
                    models: vec![provider_models::ModelEntry {
                        id: "example-xai".to_owned(),
                        name: "Example xAI".to_owned(),
                    }],
                    lead: "example-xai".to_owned(),
                    small: "example-xai".to_owned(),
                }),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let (x, y) = runtime.find("home-new-research").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.new_research_model.is_none());
        let (x, y) = runtime.find("new-research-model-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.composer_menu_open);
        assert_eq!(
            runtime.state.composer_menu_navigation.section,
            new_research::MenuSection::Model
        );
        assert!(runtime.find("composer-menu-provider").is_some());
        assert!(runtime.find("composer-menu-model").is_some());
        assert!(runtime.find("composer-menu-effort").is_some());
        assert!(runtime.find("composer-menu-option-1").is_some());
        let (menu, _) = runtime.presented("composer-model-menu").unwrap();
        assert!(menu[0] >= 0.0 && menu[0] + menu[2] <= 840.0);
        assert!(menu[1] >= 0.0 && menu[1] + menu[3] <= 600.0);
        let (main_at_model, _) = runtime.presented("composer-model-main").unwrap();
        let (provider_row, _) = runtime.presented("composer-menu-provider").unwrap();
        let (option_row, _) = runtime.presented("composer-menu-option-0").unwrap();
        assert!((provider_row[3] - option_row[3]).abs() < 1.0);
        assert!((provider_row[1] - main_at_model[1] - 8.0).abs() < 1.0);
        let (control, _) = runtime.presented("new-research-model-control").unwrap();
        assert!((control[1] - (main_at_model[1] + main_at_model[3]) - 6.0).abs() < 1.0);
        let (x, y) = runtime.find("composer-menu-provider").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.composer_menu_navigation.section,
            new_research::MenuSection::Provider
        );
        let (main_at_provider, _) = runtime.presented("composer-model-main").unwrap();
        assert!((main_at_provider[1] - main_at_model[1]).abs() < 1.0);
        assert!(runtime.find("composer-menu-option-1").is_some());
        let (x, y) = runtime.find("composer-menu-option-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(!runtime.state.composer_menu_open);
        assert_eq!(
            runtime.state.new_research_model.as_ref().unwrap().provider,
            Provider::Xai
        );
        assert_eq!(
            runtime.state.new_research_model.as_ref().unwrap().id,
            "example-xai"
        );
        let (x, y) = runtime.find("new-research-model-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.composer_menu_open);
        assert!(runtime.find("composer-menu-option-1").is_none());
        let (x, y) = runtime.find("composer-menu-provider").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("composer-menu-option-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.new_research_model.as_ref().unwrap().provider,
            Provider::OpenAi
        );
        let (x, y) = runtime.find("new-research-model-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("composer-menu-option-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.new_research_model.as_ref().unwrap().id,
            "example-small"
        );
        let (x, y) = runtime.find("new-research-model-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(!runtime.state.composer_menu_open);
        assert_eq!(runtime.state.lead_provider, Some(Provider::OpenAi));
        assert_eq!(
            runtime.state.model_catalogs[0].as_ref().unwrap().lead,
            "example-lead"
        );
        assert_eq!(
            runtime.state.new_research_effort,
            new_research::Effort::High
        );
        let (x, y) = runtime.find("new-research-model-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (main_before, _) = runtime.presented("composer-model-main").unwrap();
        let (x, y) = runtime.find("composer-menu-effort").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.composer_menu_navigation.section,
            new_research::MenuSection::Effort
        );
        let (main_after, _) = runtime.presented("composer-model-main").unwrap();
        let (submenu, _) = runtime.presented("composer-model-submenu").unwrap();
        assert!((main_after[3] - main_before[3]).abs() < 1.0);
        assert!((main_after[1] - main_before[1]).abs() < 1.0);
        assert!(submenu[3] > main_after[3]);
        assert!((submenu[1] + submenu[3] - main_after[1] - main_after[3]).abs() < 1.0);
        let (x, y) = runtime.find("composer-menu-option-2").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.new_research_effort, new_research::Effort::Low);
        assert_eq!(
            runtime.state.new_research_effort.wire(),
            beale_contracts::v1::ReasoningEffort::Low
        );
        assert!(!runtime.state.composer_menu_open);
        assert_eq!(
            runtime.state.new_research_model.as_ref().unwrap().id,
            "example-small"
        );
    }

    #[test]
    fn host_workspaces_appear_in_home_sidebar_and_creation_result_returns_home() {
        let summary = WorkspaceSummary {
            logo_rgba: Vec::new(),
            id: "00000000-0000-4000-8000-000000000001".to_owned(),
            name: "Example Workspace".to_owned(),
            directory: std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy()
                .into_owned(),
        };
        let mut state = State {
            primary_view: PrimaryView::WorkspaceCreation,
            connection: ConnectionStatus::Connected { major: 1, minor: 6 },
            workspace_create_busy: true,
            ..State::default()
        };
        state.workspace_draft.name = TextEdit::new("Draft Workspace");
        state.workspace_draft.tab = workspace_creation::CreationTab::Rules;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("workspace-create-disabled").is_some());
        assert_eq!(runtime.state.primary_view, PrimaryView::WorkspaceCreation);
        runtime
            .state
            .finish_workspace_create(Err("Could not create workspace".to_owned()));
        runtime.frame(1.0 / 60.0);
        assert_eq!(
            runtime.state.workspace_create_error,
            "Could not create workspace"
        );
        assert_eq!(runtime.state.workspace_draft.name.text, "Draft Workspace");
        let mut retry = Runtime::new(runtime.state, view, (1040.0, 720.0), Env::new(true, 1.0));
        retry.frame(0.0);
        assert!(retry.find("workspace-create-error").is_some());
        assert!(retry.find("workspace-create").is_some());
        retry.state.workspace_create_busy = true;
        retry.state.finish_workspace_create(Ok(summary.clone()));
        assert_eq!(retry.state.primary_view, PrimaryView::Home);
        assert_eq!(retry.state.workspaces, vec![summary.clone()]);
        assert!(!retry.state.apply_workspace_list(Ok(Vec::new())));
        assert_eq!(retry.state.workspaces, vec![summary.clone()]);
        assert!(!retry.state.apply_workspace_list(Ok(vec![summary])));
        assert!(retry.state.pending_workspace_id.is_none());
        assert!(retry.state.workspace_draft.name.text.is_empty());
        let mut home = Runtime::new(retry.state, view, (1040.0, 720.0), Env::new(true, 1.0));
        home.frame(0.0);
        assert!(
            home.find("home-workspace-00000000-0000-4000-8000-000000000001")
                .is_some()
        );
        assert!(home.find("home-workspaces-empty").is_none());
        let (workspace, _) = home
            .presented("home-workspace-00000000-0000-4000-8000-000000000001")
            .unwrap();
        let (empty, _) = home
            .presented("home-session-empty-00000000-0000-4000-8000-000000000001")
            .unwrap();
        let (label, _) = home
            .presented("home-session-empty-label-00000000-0000-4000-8000-000000000001")
            .unwrap();
        assert!(empty[1] >= workspace[1] + workspace[3]);
        assert_eq!(label[0], empty[0] + 29.0);
    }

    #[test]
    fn workspace_sessions_show_five_rows_until_expanded() {
        let workspace_id = "00000000-0000-4000-8000-000000000010";
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            session_summaries: (1..=6)
                .map(|index| SessionSummary {
                    agent_name: String::new(),
                    id: format!("00000000-0000-4000-8000-{index:012x}"),
                    workspace_id: workspace_id.to_owned(),
                    title: format!("Example session {index}"),
                    last_message_at_ms: 1_800_000_000_000,
                })
                .collect(),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        let fifth = "home-session-container-00000000-0000-4000-8000-000000000005";
        let sixth = "home-session-container-00000000-0000-4000-8000-000000000006";
        let toggle = format!("home-session-toggle-{workspace_id}");
        runtime.frame(0.0);
        assert!(
            runtime
                .find(&format!("home-session-empty-{workspace_id}"))
                .is_none()
        );
        assert!(runtime.find(fifth).is_some());
        assert!(runtime.find(sixth).is_none());
        let (x, y) = runtime.find(&toggle).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find(sixth).is_some());
        let (x, y) = runtime.find(&toggle).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find(sixth).is_none());
    }

    #[test]
    fn surface_view_toggle_sits_beside_title_at_wide_and_narrow_widths() {
        for (width, compact) in [(840.0, true), (1440.0, false)] {
            let state = visual_preview::fixture("surfaces");
            let mut runtime = Runtime::new(state, view, (width, 1800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (header, _) = runtime.presented("workspace-view-header").unwrap();
            let (title, _) = runtime.presented("workspace-title-squircle").unwrap();
            let (title_text, _) = runtime.presented("workspace-view-title").unwrap();
            let (toggle, _) = runtime.presented("workspace-surface-view-toggle").unwrap();
            let (tabs, _) = runtime.presented("workspace-view-tabs").unwrap();
            assert!((0.0..=24.0).contains(&(toggle[0] - title[0] - title[2])));
            assert!((0.0..=24.0).contains(&(toggle[0] - title_text[0] - title_text[2])));
            assert!(
                (title_text[1] + title_text[3] / 2.0 - toggle[1] - toggle[3] / 2.0).abs() < 2.0
            );
            assert!(toggle[0] + toggle[2] < tabs[0]);
            assert!(toggle[1] >= header[1] && toggle[1] + toggle[3] <= header[1] + header[3]);
            assert!(runtime.find("workspace-surface-sort").is_none());
            let (graph, _) = runtime.presented("workspace-surface-view-Graph").unwrap();
            let (inventory, _) = runtime
                .presented("workspace-surface-view-Inventory")
                .unwrap();
            let left = graph[0] - toggle[0];
            let right = toggle[0] + toggle[2] - inventory[0] - inventory[2];
            assert!((left - right).abs() < 1.0);
            if compact {
                for (button, key) in [
                    (graph, "segmented-tab-icon-graph"),
                    (inventory, "segmented-tab-icon-list"),
                ] {
                    let (glyph, _) = runtime.presented(key).unwrap();
                    assert_eq!(button[2], design::CONTROL_HEIGHT);
                    assert!((button[0] + button[2] / 2.0 - glyph[0] - glyph[2] / 2.0).abs() < 1.0);
                }
            } else {
                assert!(graph[2] > design::CONTROL_HEIGHT);
                assert!(inventory[2] > design::CONTROL_HEIGHT);
            }
        }
    }

    #[test]
    fn dense_workspace_opens_graph_and_can_switch_to_list() {
        let mut state = visual_preview::fixture("surfaces-dense");
        state.workspace_surface_explorer.view = None;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-network").is_some());
        assert!(runtime.find("workspace-surface-inventory").is_none());
        let (x, y) = runtime.find("workspace-surface-view-Inventory").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_surface_explorer.view,
            Some(workspace_surface_layout::View::Inventory)
        );
        assert!(runtime.find("workspace-surface-inventory").is_some());
    }

    #[test]
    fn surface_web_titles_links_and_drills_through_children() {
        let mut state = visual_preview::fixture("surfaces-web");
        let mut nested = state.workspace_surface_edits[7].clone();
        nested.id = "S9".to_owned();
        nested.relationships.clear();
        if let Some(definition) = &mut nested.definition {
            definition.name = "Nested example".to_owned();
        }
        state.workspace_surface_edits.push(nested);
        state.workspace_surface_edits[1].relationships.push(
            beale_contracts::v1::SurfaceRelationship {
                target_id: "S9".to_owned(),
                label: "contains".to_owned(),
                type_id: "contains".to_owned(),
                ..Default::default()
            },
        );
        state.workspace_details.as_mut().unwrap().surfaces = state.workspace_surface_edits.clone();
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for root in [0, 3, 5] {
            assert!(
                runtime
                    .find(&format!("workspace-surface-web-title-{root}"))
                    .is_some()
            );
            assert!(
                runtime
                    .find(&format!("workspace-surface-web-node-{root}"))
                    .is_some()
            );
        }
        assert!(runtime.find("workspace-surface-node-0").is_none());
        assert!(runtime.find("workspace-surface-web-link-0-1-0-5").is_some());
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);
        };
        click(&mut runtime, "workspace-surface-web-node-1");
        assert_eq!(
            runtime.state.workspace_surface_explorer.focus_path,
            vec!["S2"]
        );
        assert!(runtime.find("workspace-surface-web-title-1").is_some());
        assert!(runtime.find("workspace-surface-web-node-8").is_some());
        assert!(runtime.find("workspace-surface-web-title-3").is_none());
        click(&mut runtime, "workspace-surface-web-node-8");
        assert_eq!(
            runtime.state.workspace_surface_explorer.focus_path,
            vec!["S2", "S9"]
        );
        assert!(runtime.find("workspace-surface-web-title-8").is_some());
        click(&mut runtime, "workspace-surface-web-back");
        assert_eq!(
            runtime.state.workspace_surface_explorer.focus_path,
            vec!["S2"]
        );
        click(&mut runtime, "workspace-surface-web-all");
        assert!(
            runtime
                .state
                .workspace_surface_explorer
                .focus_path
                .is_empty()
        );
        assert!(runtime.find("workspace-surface-web-title-3").is_some());
        click(&mut runtime, "workspace-surface-web-title-0");
        assert_eq!(runtime.state.canvas_surface.active(), Some("S1"));
        assert!(runtime.state.canvas_open);
    }

    #[test]
    fn excluded_surface_web_dots_use_the_title_color() {
        let mut state = visual_preview::fixture("surfaces-web");
        state.workspace_surface_explorer.show_out_of_scope = true;
        state.workspace_surface_edits[1]
            .definition
            .as_mut()
            .unwrap()
            .scope = beale_contracts::v1::SurfaceScope::OutOfScope as i32;
        let theme = state.appearance.style();
        let red = theme.color("#e07676").alpha(0.8);
        let muted = theme.color("#969696").alpha(0.85);
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for (key, expected) in [
            ("workspace-surface-web-dot-0", muted),
            ("workspace-surface-web-dot-1", red),
        ] {
            let dot = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(key))
                .unwrap();
            assert_eq!(dot.fill, expected, "{key}");
        }
    }

    #[test]
    fn surface_web_keeps_visible_children_of_hidden_parents_reachable() {
        let mut state = visual_preview::fixture("surfaces-web");
        state.workspace_surface_edits[0]
            .definition
            .as_mut()
            .unwrap()
            .scope = beale_contracts::v1::SurfaceScope::OutOfScope as i32;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-web-title-0").is_none());
        assert!(runtime.find("workspace-surface-web-title-1").is_some());
        let (x, y) = runtime.find("workspace-surface-filter-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("workspace-surface-show-out-of-scope").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("workspace-surface-web-title-0").is_some());
        assert!(runtime.find("workspace-surface-web-node-1").is_some());
    }

    #[test]
    fn narrow_surface_web_scrolls_and_restores_position_after_focus() {
        let state = visual_preview::fixture("surfaces-web-overflow");
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        assert!(runtime.find("workspace-surface-page-count").is_none());
        assert!(runtime.find("workspace-surface-page-next").is_none());
        assert!(runtime.find("workspace-surface-bound-right").is_none());
        assert!(runtime.find("workspace-surface-bound-bottom").is_none());
        assert!(runtime.find("workspace-surface-bound-left").is_none());
        assert!(runtime.find("workspace-surface-bound-top").is_none());
        let (page, _) = runtime.presented("workspace-view-page").unwrap();
        let (graph, _) = runtime.presented("workspace-surface-network").unwrap();
        assert_eq!(graph, page, "the dot grid fills the main content area");
        let (heading, _) = runtime.presented("workspace-view-title").unwrap();
        let (first_web, _) = runtime.presented("workspace-surface-web-title-0").unwrap();
        assert!(first_web[1] >= heading[1] + heading[3] + 12.0);
        let scroll = runtime.state.workspace_surface_graph_scroll.position();
        assert!(scroll.max[1] > 0.0);
        assert!(runtime.state.workspace_surface_graph_scroll.metrics().1 > 0.0);
        let (track, _) = runtime
            .presented("workspace-surface-network-scrollbar-track")
            .unwrap();
        runtime.pointer_down(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.pointer_up(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.frame(1.0);
        assert!(
            runtime
                .state
                .workspace_surface_graph_scroll
                .position()
                .offset[1]
                > scroll.max[1] * 0.9
        );
        let (title, _) = runtime.presented("workspace-surface-web-title-9").unwrap();
        let (viewport, _) = runtime
            .presented("workspace-surface-network-scroll")
            .unwrap();
        assert!(title[1] >= viewport[1] && title[1] < viewport[1] + viewport[3]);
        let (last_node, _) = runtime.presented("workspace-surface-web-node-9").unwrap();
        let (footer, _) = runtime.presented("workspace-surface-actions").unwrap();
        assert!(last_node[1] + last_node[3] + 12.0 <= footer[1]);
        runtime.pointer_down(track[0] + track[2] / 2.0, track[1] + 6.0);
        runtime.pointer_up(track[0] + track[2] / 2.0, track[1] + 6.0);
        runtime.frame(1.0);
        let (viewport, _) = runtime
            .presented("workspace-surface-network-scroll")
            .unwrap();
        runtime
            .wheel_event(WheelEvent::new(0.0, -40.0).at(viewport[0] + 80.0, viewport[1] + 160.0));
        runtime.frame(1.0);
        let before_focus = runtime
            .state
            .workspace_surface_graph_scroll
            .position()
            .offset[1];
        assert!(before_focus > 0.0);
        click(&mut runtime, "workspace-surface-web-node-1");
        assert!(
            runtime
                .state
                .workspace_surface_graph_scroll
                .position()
                .offset[1]
                < 1.0
        );
        click(&mut runtime, "workspace-surface-web-back");
        assert!(
            (runtime
                .state
                .workspace_surface_graph_scroll
                .position()
                .offset[1]
                - before_focus)
                .abs()
                < 1.0
        );
    }

    #[test]
    fn large_surface_web_scrolls_to_the_last_root() {
        let mut state = visual_preview::fixture("surfaces-dense");
        let template = state.workspace_surface_edits[0].clone();
        for index in 40..620 {
            let mut surface = template.clone();
            surface.id = format!("example-surface-{index}");
            surface.relationships.clear();
            state.workspace_surface_edits.push(surface);
        }
        state.workspace_details.as_mut().unwrap().surfaces = state.workspace_surface_edits.clone();
        state.workspace_surface_explorer.view = Some(workspace_surface_layout::View::Graph);
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert!(runtime.find("workspace-surface-page-next").is_none());
        assert!(runtime.find("workspace-surface-bound-bottom").is_none());
        let scroll = runtime.state.workspace_surface_graph_scroll.position();
        assert!(scroll.max[1] > 0.0);
        let (track, _) = runtime
            .presented("workspace-surface-network-scrollbar-track")
            .unwrap();
        runtime.pointer_down(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.pointer_up(track[0] + track[2] / 2.0, track[1] + track[3] - 6.0);
        runtime.frame(2.0);
        assert!(
            runtime
                .state
                .workspace_surface_graph_scroll
                .position()
                .offset[1]
                > scroll.max[1] * 0.9
        );
        let (title, _) = runtime
            .presented("workspace-surface-web-title-619")
            .unwrap();
        let (viewport, _) = runtime
            .presented("workspace-surface-network-scroll")
            .unwrap();
        assert!(title[1] >= viewport[1] && title[1] < viewport[1] + viewport[3]);
    }

    #[test]
    fn saved_workspace_opens_findings_first_and_shows_recorded_forms() {
        use beale_contracts::v1::{
            SurfaceDefinition, SurfaceLocator, SurfaceRevision, SurfaceScope, WorkspaceSurface,
        };
        let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000002").unwrap();
        let summary = WorkspaceSummary {
            logo_rgba: Vec::new(),
            id: id.to_string(),
            name: "Example Workspace".to_owned(),
            directory: std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy()
                .into_owned(),
        };
        let mut state = with_surface_feature(State {
            primary_view: PrimaryView::Home,
            workspaces: vec![summary.clone()],
            workspace_list_loaded: true,
            ..State::default()
        });
        let findings = state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_findings::FEATURE_ID)
            .unwrap();
        findings.enabled = true;
        findings.all_workspaces = true;
        let mut runtime = Runtime::new(state, view, (2200.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find(&format!("home-workspace-{id}")).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Workspace);
        assert_eq!(runtime.state.workspace_id, Some(id));
        assert_eq!(
            runtime.state.workspace_tab,
            workspace_view::WorkspaceTab::Findings
        );
        assert!(runtime.find("workspace-findings-view").is_some());
        assert!(runtime.find("workspace-campaign-empty").is_none());
        for key in [
            "workspace-tab-findings",
            "workspace-tab-surfaces",
            "workspace-tab-identity",
            "workspace-tab-guidance",
        ] {
            assert!(runtime.find(key).is_some(), "{key}");
            let (button, _) = runtime.presented(key).unwrap();
            assert_eq!(button[3], 32.0, "{key} keeps the control height");
            assert!(button[2] > 32.0, "{key} shows its label on a wide page");
        }
        let tab_positions = [
            "workspace-tab-findings",
            "workspace-tab-surfaces",
            "workspace-tab-guidance",
            "workspace-tab-identity",
        ]
        .map(|key| runtime.presented(key).unwrap().0[0]);
        assert!(tab_positions.windows(2).all(|pair| pair[0] < pair[1]));
        let details = WorkspaceDetails {
            summary: Some(summary),
            guidance: "Use only example.test.\n".to_owned(),
            surfaces: vec![WorkspaceSurface {
                id: "surface-example".to_owned(),
                definition: Some(SurfaceDefinition {
                    type_id: "domain".to_owned(),
                    name: "Example domain".to_owned(),
                    locator: Some(SurfaceLocator {
                        kind: "domain".to_owned(),
                        value: "example.test".to_owned(),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    ..Default::default()
                }),
                lineage: vec![SurfaceRevision {
                    number: 1,
                    at_ms: 1,
                    actor: "agent".to_owned(),
                    action: "created".to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            rules: vec!["Stay within scope.".to_owned()],
        };
        let generation = runtime.state.workspace_details_generation;
        runtime.state.finish_workspace_details(
            id,
            generation,
            Ok(workspaces::WorkspaceSections {
                details,
                foundation_revision: 1,
                surfaces_revision: 1,
                rules_revision: 1,
                campaign: beale_contracts::v1::WorkspaceCampaign {
                    enabled_feature_ids: Vec::new(),
                },
            }),
        );
        let mut loaded = Runtime::new(runtime.state, view, (2200.0, 900.0), Env::new(true, 1.0));
        loaded.frame(0.0);
        assert!(loaded.find("workspace-findings-view").is_some());
        let (x, y) = loaded.find("workspace-tab-surfaces").unwrap();
        loaded.pointer_down(x, y);
        loaded.pointer_up(x, y);
        loaded.frame(1.0 / 60.0);
        let (content_rect, _) = loaded.presented("content-surface").unwrap();
        assert!(content_rect[2] > 1300.0);
        assert!(loaded.find("workspace-surface-network").is_some());
        assert!(loaded.find("saved-workspace-in-scope-surfaces").is_none());
        let (header, _) = loaded.presented("workspace-view-header").unwrap();
        let (title_container, _) = loaded.presented("workspace-title-squircle").unwrap();
        let (tabs, _) = loaded.presented("workspace-view-tabs").unwrap();
        assert!((title_container[0] - header[0] + 18.0).abs() < 1.0);
        assert!((tabs[0] + tabs[2] - header[0] - header[2]).abs() < 1.0);
        assert!(title_container[2] < header[2] / 2.0);
        let (workspace_title, _) = loaded.presented("workspace-view-title").unwrap();
        assert!((workspace_title[0] - content_rect[0] - 24.0).abs() < 1.0);
        assert!(workspace_title[1] >= title_container[1]);
        for (tab, expected, expected_title) in [
            (
                "workspace-tab-surfaces",
                "workspace-surface-network",
                "Surfaces",
            ),
            (
                "workspace-tab-findings",
                "workspace-findings-view",
                "Findings",
            ),
            (
                "workspace-tab-guidance",
                "saved-workspace-rules-form",
                "Guidance",
            ),
            (
                "workspace-tab-identity",
                "saved-workspace-details-form",
                "Identity",
            ),
        ] {
            let (x, y) = loaded.find(tab).unwrap();
            loaded.pointer_down(x, y);
            loaded.pointer_up(x, y);
            loaded.frame(1.0 / 60.0);
            assert!(loaded.find(expected).is_some(), "{expected}");
            let (current_title, _) = loaded.presented("workspace-view-title").unwrap();
            assert!((current_title[0] - workspace_title[0]).abs() < 1.0);
            let title = loaded
                .elements()
                .into_iter()
                .find(|item| item.key.as_deref() == Some("workspace-view-title"))
                .unwrap();
            assert_eq!(title.text.as_deref(), Some(expected_title));
            if tab != "workspace-tab-surfaces" {
                assert!(loaded.find("workspace-surface-network").is_none());
            }
            if tab == "workspace-tab-surfaces" {
                assert!(loaded.find("workspace-surface-network").is_some());
                loaded.frame(1.0);
                let (node_x, node_y) = loaded.find("workspace-surface-web-node-0").unwrap();
                loaded.pointer_move(node_x, node_y);
                loaded.frame(1.0 / 60.0);
                assert!(loaded.find("workspace-surface-web-title-0").is_some());
                loaded.pointer_down(node_x, node_y);
                loaded.pointer_up(node_x, node_y);
                loaded.frame(1.0 / 60.0);
                assert!(loaded.find("surface-canvas-details").is_some());
                assert!(loaded.find("workspace-surface-progress-0-0").is_none());
                loaded.frame(1.0);
                let (x, y) = loaded.find("workspace-surface-view-Inventory").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("workspace-surface-inventory").is_some());
                assert!(loaded.find("workspace-surface-management-header").is_none());
                let (x, y) = loaded.find("saved-workspace-add-in-scope-surface").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("saved-workspace-surface-dialog").is_some());
                let (x, y) = loaded.find("saved-workspace-surface-kind-control").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(
                    loaded.state.workspace_surface_dialog_scope,
                    Some(workspace_creation::SurfaceScope::InScope)
                );
                assert_eq!(
                    loaded.state.selection_menu,
                    Some(SelectionMenu::WorkspaceSurfaceKind)
                );
                let (x, y) = loaded.find("selection-menu-item-4").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert_eq!(
                    loaded.state.workspace_surface_kind,
                    workspace_creation::SurfaceKind::Domain
                );
                loaded.state.workspace_surface_value = TextEdit::new("another.example.test");
                let (x, y) = loaded.find("saved-workspace-add-surface").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert_eq!(loaded.state.workspace_surface_edits.len(), 2);
                assert_eq!(
                    loaded.state.workspace_surface_edits[1]
                        .definition
                        .as_ref()
                        .unwrap()
                        .scope,
                    SurfaceScope::InScope as i32
                );
                let (x, y) = loaded.find("workspace-surface-view-Graph").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("workspace-surface-network").is_some());
                let (x, y) = loaded.find("workspace-surface-connect").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                let (x, y) = loaded.find("workspace-surface-web-node-1").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert!(
                    loaded
                        .find("workspace-surface-relationship-dialog")
                        .is_some()
                );
                loaded.state.workspace_surface_relationship_label = TextEdit::new("contains");
                let (x, y) = loaded.find("workspace-surface-relationship-add").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert_eq!(
                    loaded.state.workspace_surface_edits[0].relationships[0].label,
                    "contains"
                );
                let (x, y) = loaded.find("workspace-surface-view-Inventory").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                let (x, y) = loaded.find("saved-workspace-surface-edit-0").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(loaded.state.workspace_surface_edit_index, Some(0));
                assert_eq!(loaded.state.workspace_surface_value.text, "example.test");
                loaded.state.workspace_surface_value = TextEdit::new("another.example.test");
                let (x, y) = loaded.find("saved-workspace-edit-surface").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(
                    loaded
                        .find("saved-workspace-surface-dialog-error")
                        .is_some()
                );
                loaded.state.workspace_surface_value = TextEdit::new("primary.example.test");
                let (x, y) = loaded.find("saved-workspace-edit-surface").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(
                    loaded.state.workspace_surface_edits[0]
                        .definition
                        .as_ref()
                        .unwrap()
                        .locator
                        .as_ref()
                        .unwrap()
                        .value,
                    "primary.example.test"
                );
                assert_eq!(
                    loaded.state.workspace_surface_edits[0]
                        .definition
                        .as_ref()
                        .unwrap()
                        .scope_state,
                    beale_contracts::v1::SurfaceScopeState::Approved as i32
                );
                assert!(loaded.state.workspace_surface_edit_index.is_none());
                let (x, y) = loaded.find("saved-workspace-surface-remove-1").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(
                    loaded
                        .find("saved-workspace-surface-delete-dialog")
                        .is_some()
                );
                assert_eq!(loaded.state.workspace_surface_edits.len(), 2);
                let (x, y) = loaded
                    .find("saved-workspace-surface-delete-cancel")
                    .unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(
                    loaded
                        .find("saved-workspace-surface-delete-dialog")
                        .is_none()
                );
                assert_eq!(loaded.state.workspace_surface_edits.len(), 2);
                let (x, y) = loaded.find("saved-workspace-surface-remove-1").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                loaded.key(KeyEvent {
                    key: Key::Escape,
                    mods: Default::default(),
                });
                loaded.frame(0.0);
                assert!(
                    loaded
                        .find("saved-workspace-surface-delete-dialog")
                        .is_none()
                );
                assert_eq!(loaded.state.workspace_surface_edits.len(), 2);
                let (x, y) = loaded.find("saved-workspace-surface-remove-1").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                let (x, y) = loaded
                    .find("saved-workspace-surface-delete-confirm")
                    .unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(loaded.state.workspace_surface_edits.len(), 1);
                assert!(
                    loaded
                        .find("saved-workspace-surface-delete-dialog")
                        .is_none()
                );
            } else if tab == "workspace-tab-guidance" {
                let (title, _) = loaded.presented("workspace-view-title").unwrap();
                let (toggle, _) = loaded.presented("workspace-guidance-view-toggle").unwrap();
                assert!(title[0] + title[2] < toggle[0]);
                assert_eq!(
                    loaded.state.workspace_guidance_view,
                    workspace_view::GuidanceView::Rules
                );
                assert!(loaded.find("saved-workspace-guidance-input").is_none());
                let (x, y) = loaded.find("workspace-guidance-agents").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert!(loaded.find("saved-workspace-guidance-input").is_some());
                assert!(loaded.find("saved-workspace-rules-form").is_none());
                let (x, y) = loaded.find("workspace-guidance-rules").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0 / 60.0);
                assert!(loaded.find("saved-workspace-rule-editor").is_none());
                assert!(loaded.find("saved-workspace-rule-input").is_none());
                let (x, y) = loaded.find("saved-workspace-add-rule").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("saved-workspace-rule-dialog").is_some());
                let (x, y) = loaded.find("saved-workspace-rule-dialog-add").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("saved-workspace-rule-dialog-error").is_some());
                assert_eq!(loaded.state.workspace_rule_edits.len(), 1);
                let (x, y) = loaded.find("saved-workspace-rule-dialog-cancel").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert!(loaded.find("saved-workspace-rule-dialog").is_none());
                let (x, y) = loaded.find("saved-workspace-add-rule").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                loaded.state.workspace_rule_input = TextEdit::new("Use only example.test.");
                let (x, y) = loaded.find("saved-workspace-rule-dialog-add").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(loaded.state.workspace_rule_edits.len(), 2);
                assert!(loaded.find("saved-workspace-rule-dialog").is_none());
                assert!(loaded.find("saved-workspace-rule-separator-1").is_some());
                let (x, y) = loaded.find("saved-workspace-rule-remove-1").unwrap();
                loaded.pointer_down(x, y);
                loaded.pointer_up(x, y);
                loaded.frame(1.0);
                assert_eq!(loaded.state.workspace_rule_edits.len(), 1);
                assert!(loaded.find("saved-workspace-rule-separator-1").is_none());
            }
        }
        let mut loaded = Runtime::new(loaded.state, view, (2200.0, 900.0), Env::new(true, 1.0));
        loaded.frame(0.0);
        assert!(loaded.find("saved-workspace-name-value").is_some());
        assert!(loaded.find("saved-workspace-name-input").is_none());
        assert!(loaded.find("saved-workspace-directory-edit").is_none());
        assert!(loaded.find("saved-workspace-guidance-input").is_none());
        assert!(loaded.find("saved-workspace-save-disabled").is_some());
        let (x, y) = loaded.find("saved-workspace-name-edit").unwrap();
        loaded.pointer_down(x, y);
        loaded.pointer_up(x, y);
        loaded.frame(1.0);
        assert!(loaded.state.workspace_name_dialog_open);
        assert!(loaded.find("saved-workspace-name-dialog").is_some());
        loaded.state.workspace_name_dialog_value = TextEdit::new("Renamed Example Workspace");
        let (x, y) = loaded.find("saved-workspace-name-dialog-apply").unwrap();
        loaded.pointer_down(x, y);
        loaded.pointer_up(x, y);
        loaded.frame(1.0);
        assert!(loaded.find("saved-workspace-name-dialog").is_none());
        let mut edited = Runtime::new(loaded.state, view, (2200.0, 900.0), Env::new(true, 1.0));
        edited.frame(0.0);
        assert!(edited.find("saved-workspace-save").is_some());
        edited.state.workspace_save_busy = Some(workspace_view::WorkspaceTab::Foundation);
        let mut saved_summary = edited
            .state
            .workspace_details
            .as_ref()
            .and_then(|details| details.summary.clone())
            .unwrap();
        saved_summary.name = "Renamed Example Workspace".to_owned();
        edited.state.finish_workspace_save(
            id,
            workspace_view::WorkspaceTab::Foundation,
            Ok(WorkspaceSaveResult::Foundation(
                WorkspaceFoundation {
                    summary: Some(saved_summary),
                    guidance: "Use only example.test.\n".to_owned(),
                    revision: 2,
                },
                FoundationSaveTarget::Identity,
            )),
        );
        assert_eq!(edited.state.workspace_foundation_revision, 2);
        assert_eq!(edited.state.workspaces[0].name, "Renamed Example Workspace");
    }

    #[test]
    fn workspace_identity_and_agents_saves_keep_other_pending_edits() {
        let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000020").unwrap();
        let summary = WorkspaceSummary {
            logo_rgba: Vec::new(),
            id: id.to_string(),
            name: "Example Workspace".to_owned(),
            directory: "/example/workspace".to_owned(),
        };
        let mut state = State {
            workspace_id: Some(id),
            workspaces: vec![summary.clone()],
            workspace_details: Some(WorkspaceDetails {
                summary: Some(summary.clone()),
                guidance: "Saved instructions".to_owned(),
                ..Default::default()
            }),
            workspace_foundation_revision: 1,
            workspace_logo_edit: vec![100; beale_contracts::workspace_logo::BYTE_LEN],
            workspace_name_edit: TextEdit::new("Pending name"),
            workspace_guidance_edit: TextEdit::new("Pending instructions"),
            ..State::default()
        };
        let identity = foundation_request(&state, FoundationSaveTarget::Identity);
        assert_eq!(
            identity.logo_rgba.as_ref(),
            Some(&state.workspace_logo_edit)
        );
        assert_eq!(identity.name, "Pending name");
        assert_eq!(identity.guidance, "Saved instructions");
        let agents = foundation_request(&state, FoundationSaveTarget::Agents);
        assert!(agents.logo_rgba.is_none());
        assert_eq!(agents.name, "Example Workspace");
        assert_eq!(agents.guidance, "Pending instructions");

        state.workspace_save_busy = Some(workspace_view::WorkspaceTab::Foundation);
        state.finish_workspace_save(
            id,
            workspace_view::WorkspaceTab::Foundation,
            Ok(WorkspaceSaveResult::Foundation(
                WorkspaceFoundation {
                    summary: Some(summary.clone()),
                    guidance: "Pending instructions".to_owned(),
                    revision: 2,
                },
                FoundationSaveTarget::Agents,
            )),
        );
        assert_eq!(state.workspace_name_edit.text, "Pending name");
        assert_eq!(
            state.workspace_logo_edit,
            vec![100; beale_contracts::workspace_logo::BYTE_LEN]
        );
        assert_eq!(state.workspace_save_message, "AGENTS.md saved.");

        state.workspace_guidance_edit = TextEdit::new("Another pending instruction");
        state.workspace_save_busy = Some(workspace_view::WorkspaceTab::Foundation);
        state.finish_workspace_save(
            id,
            workspace_view::WorkspaceTab::Foundation,
            Ok(WorkspaceSaveResult::Foundation(
                WorkspaceFoundation {
                    summary: Some(WorkspaceSummary {
                        logo_rgba: Vec::new(),
                        name: "Pending name".to_owned(),
                        ..summary
                    }),
                    guidance: "Pending instructions".to_owned(),
                    revision: 3,
                },
                FoundationSaveTarget::Identity,
            )),
        );
        assert_eq!(
            state.workspace_guidance_edit.text,
            "Another pending instruction"
        );
        assert_eq!(state.workspace_save_message, "Identity saved.");
    }

    #[test]
    fn workspace_guidance_subviews_keep_their_own_save_state() {
        let state = visual_preview::fixture("rules");
        let mut runtime = Runtime::new(state, view, (1440.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (rules, _) = runtime.presented("workspace-guidance-rules").unwrap();
        let (agents, _) = runtime.presented("workspace-guidance-agents").unwrap();
        let (toggle, _) = runtime.presented("workspace-guidance-view-toggle").unwrap();
        let (title, _) = runtime.presented("workspace-title-squircle").unwrap();
        let (add, _) = runtime.presented("saved-workspace-add-rule").unwrap();
        assert!((toggle[0] - title[0] - title[2] - 12.0).abs() < 1.0);
        assert!(rules[0] + rules[2] <= agents[0]);
        assert!(toggle[0] + toggle[2] < add[0]);
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("Workspace Rules"))
        );
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        assert!(runtime.find("saved-workspace-rules-form").is_some());
        click(&mut runtime, "workspace-guidance-agents");
        assert!(runtime.find("saved-workspace-guidance-form").is_some());
        assert!(runtime.find("saved-workspace-guidance-input").is_some());
        assert!(runtime.find("saved-workspace-rules-form").is_none());
        assert!(runtime.find("saved-workspace-add-rule").is_none());
        let (label, _) = runtime.presented("saved-workspace-guidance-label").unwrap();
        let (description, _) = runtime
            .presented("saved-workspace-guidance-description")
            .unwrap();
        let (input, _) = runtime.presented("saved-workspace-guidance-input").unwrap();
        assert!(label[1] + label[3] <= description[1]);
        assert!(description[1] + description[3] < input[1]);
        runtime.update(|state, _| {
            state.workspace_guidance_edit = TextEdit::new("Example guidance line.\n".repeat(30));
        });
        runtime.frame(1.0);
        let (editor, _) = runtime
            .presented("saved-workspace-guidance-editor")
            .unwrap();
        let (input, _) = runtime.presented("saved-workspace-guidance-input").unwrap();
        assert_eq!(editor[3], 130.0);
        assert!(input[3] > editor[3], "input: {input:?}, editor: {editor:?}");
        runtime.update(|state, _| {
            state.workspace_guidance_edit = TextEdit::new("Revised example instructions");
        });
        runtime.frame(0.0);
        assert!(runtime.find("saved-workspace-save").is_some());
        click(&mut runtime, "workspace-tab-identity");
        assert!(runtime.find("saved-workspace-guidance-input").is_none());
        assert!(runtime.find("saved-workspace-save-disabled").is_some());
        click(&mut runtime, "workspace-tab-guidance");
        assert!(runtime.find("saved-workspace-guidance-input").is_some());
        assert!(runtime.find("saved-workspace-save").is_some());
    }

    #[test]
    fn workspace_guidance_rules_are_flat_and_header_controls_fit_narrow_windows() {
        let mut state = visual_preview::fixture("rules");
        state
            .workspace_rule_edits
            .push("Keep example records separate.".to_owned());
        let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (page, _) = runtime.presented("workspace-view-page").unwrap();
        let (list, _) = runtime.presented("saved-workspace-rules-form").unwrap();
        let (first, _) = runtime.presented("saved-workspace-rule-0").unwrap();
        let (divider, _) = runtime
            .presented("saved-workspace-rule-separator-1")
            .unwrap();
        let (second, _) = runtime.presented("saved-workspace-rule-1").unwrap();
        assert_eq!(list[0], page[0]);
        assert_eq!(list[2], page[2]);
        assert!(first[1] + first[3] <= divider[1]);
        assert!(divider[1] + divider[3] <= second[1]);
        let (toggle, _) = runtime.presented("workspace-guidance-view-toggle").unwrap();
        let (title, _) = runtime.presented("workspace-title-squircle").unwrap();
        let (add, _) = runtime.presented("saved-workspace-add-rule").unwrap();
        let (tabs, _) = runtime.presented("workspace-view-tabs").unwrap();
        assert!((toggle[0] - title[0] - title[2] - 12.0).abs() < 1.0);
        assert!(toggle[0] + toggle[2] < add[0]);
        assert!(add[0] + add[2] < tabs[0]);
        assert!((toggle[1] + toggle[3] / 2.0 - add[1] - add[3] / 2.0).abs() < 1.0);
    }

    #[test]
    fn optional_workspace_features_are_hidden_by_default() {
        let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000004").unwrap();
        let mut state = State::default();
        state.open_workspace(id);
        assert_eq!(state.workspace_tab, workspace_view::WorkspaceTab::Rules);
        state.apply_view_location(ViewLocation::Workspace(
            id,
            workspace_view::WorkspaceTab::Surfaces,
        ));
        assert_eq!(state.workspace_tab, workspace_view::WorkspaceTab::Rules);
        state.apply_view_location(ViewLocation::Workspace(
            id,
            workspace_view::WorkspaceTab::Findings,
        ));
        assert_eq!(state.workspace_tab, workspace_view::WorkspaceTab::Rules);
        let surfaces = state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_surfaces::FEATURE_ID)
            .unwrap();
        surfaces.enabled = true;
        surfaces.all_workspaces = true;
        state.open_workspace(id);
        assert_eq!(state.workspace_tab, workspace_view::WorkspaceTab::Surfaces);
        assert_eq!(
            workspace_creation::CreationTab::Foundation.next(false),
            Some(workspace_creation::CreationTab::Rules)
        );
    }

    #[test]
    fn surface_connections_return_to_inventory_page_and_view_tabs_exit_focus() {
        for (width, height) in [(840.0, 600.0), (1440.0, 960.0)] {
            let mut state = visual_preview::fixture("surfaces-dense");
            state.workspace_surface_explorer.show_out_of_scope = true;
            let template = state.workspace_surface_edits[0].clone();
            for i in 40..65 {
                let mut record = template.clone();
                record.id = format!("example-surface-{i}");
                record.relationships.clear();
                state.workspace_surface_edits.push(record);
            }
            state.workspace_details.as_mut().unwrap().surfaces =
                state.workspace_surface_edits.clone();
            state.workspace_surface_explorer.page = 1;
            let mut runtime = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
            runtime.frame(1.0);
            let click = |runtime: &mut Runtime<State>, key: &str| {
                let (x, y) = runtime.find(key).unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                runtime.frame(1.0);
            };
            for exit in [
                "workspace-surface-web-back",
                "workspace-surface-view-Inventory",
            ] {
                assert!(runtime.find("workspace-surface-row-50").is_some());
                click(&mut runtime, "workspace-surface-neighborhood-50");
                let (back, _) = runtime.presented("workspace-surface-web-back").unwrap();
                assert!(back[0] >= 0.0 && back[0] + back[2] <= width);
                assert!(back[1] >= 0.0 && back[1] + back[3] < height);
                click(&mut runtime, exit);
                assert_eq!(runtime.state.workspace_surface_explorer.page, 1);
                assert!(
                    runtime
                        .state
                        .workspace_surface_explorer
                        .neighborhood
                        .is_none()
                );
                assert!(runtime.state.workspace_surface_explorer.return_to.is_none());
            }
            click(&mut runtime, "workspace-surface-neighborhood-50");
            click(&mut runtime, "workspace-surface-view-Graph");
            assert!(
                runtime
                    .state
                    .workspace_surface_explorer
                    .neighborhood
                    .is_none()
            );
            assert!(runtime.find("workspace-surface-web-node-0").is_some());
            assert!(runtime.find("workspace-surface-web-back").is_none());
        }
    }

    #[test]
    fn surface_inventory_manages_records_without_a_separate_screen() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("surfaces-dense"),
            view,
            (1440.0, 960.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        assert!(runtime.find("workspace-surface-manage").is_none());
        click(&mut runtime, "saved-workspace-surface-edit-0");
        assert_eq!(runtime.state.workspace_surface_edit_index, Some(0));
        assert!(!runtime.state.canvas_open);
        click(&mut runtime, "saved-workspace-surface-dialog-cancel");
        click(&mut runtime, "saved-workspace-surface-remove-0");
        assert_eq!(runtime.state.workspace_surface_delete_index, Some(0));
        click(&mut runtime, "saved-workspace-surface-delete-cancel");
        click(&mut runtime, "saved-workspace-add-in-scope-surface");
        click(&mut runtime, "surface-scope-out");
        runtime.state.workspace_surface_value = TextEdit::new("excluded.example.test");
        click(&mut runtime, "saved-workspace-add-surface");
        assert_eq!(runtime.state.workspace_surface_edits.len(), 41);
        assert_eq!(
            runtime.state.workspace_surface_edits[40]
                .definition
                .as_ref()
                .unwrap()
                .scope,
            beale_contracts::v1::SurfaceScope::OutOfScope as i32
        );
        assert!(runtime.find("workspace-surface-inventory").is_some());
        assert!(runtime.find("saved-workspace-save").is_some());
    }

    #[test]
    fn surface_list_has_readable_flat_rows_at_wide_and_narrow_widths() {
        for (width, row_height) in [(1440.0, 76.0), (840.0, 84.0)] {
            let state = visual_preview::fixture("surface-manage");
            let mut runtime = Runtime::new(state, view, (width, 1800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            if width > 1000.0 {
                assert!(
                    runtime
                        .elements()
                        .iter()
                        .any(|element| element.text.as_deref() == Some("List"))
                );
            }
            assert!(
                !runtime
                    .elements()
                    .iter()
                    .any(|element| element.text.as_deref() == Some("Surface / locator"))
            );
            let (first, _) = runtime.presented("workspace-surface-row-0").unwrap();
            let (divider, _) = runtime
                .presented("workspace-surface-list-separator-1")
                .unwrap();
            let (second, _) = runtime.presented("workspace-surface-row-1").unwrap();
            let (name, _) = runtime
                .presented("workspace-surface-inventory-name-0")
                .unwrap();
            let (meta, _) = runtime.presented("workspace-surface-list-meta-0").unwrap();
            let (connections, _) = runtime
                .presented("workspace-surface-neighborhood-0")
                .unwrap();
            assert_eq!(first[3], row_height);
            assert!(first[1] + first[3] <= divider[1]);
            assert!(divider[1] + divider[3] <= second[1]);
            assert!(name[1] + name[3] <= meta[1]);
            assert!(meta[0] + meta[2] <= connections[0]);
            assert!(runtime.find("workspace-surface-list-separator-0").is_none());
        }
    }

    #[test]
    fn surface_inventory_pages_searches_and_opens_recorded_neighborhoods() {
        let mut state = visual_preview::fixture("surfaces-dense");
        state.workspace_surface_explorer.show_out_of_scope = true;
        let template = state.workspace_surface_edits[0].clone();
        for i in 40..620 {
            let mut record = template.clone();
            record.id = format!("example-surface-{i}");
            record.relationships.clear();
            state.workspace_surface_edits.push(record);
        }
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        assert!(runtime.find("workspace-surface-inventory").is_some());
        assert!(runtime.presented("workspace-surface-row-49").is_some());
        assert!(runtime.presented("workspace-surface-row-50").is_none());
        click(&mut runtime, "workspace-surface-page-next");
        assert!(runtime.presented("workspace-surface-row-0").is_none());
        assert!(runtime.presented("workspace-surface-row-50").is_some());
        click(&mut runtime, "workspace-surface-filter-control");
        click(&mut runtime, "workspace-surface-search");
        runtime.paste("id:example-surface-619");
        runtime.frame(0.0);
        runtime.on_key = Some(selection_menu_key);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-row-619").is_some());
        assert!(runtime.find("workspace-surface-page-next").is_none());
        click(&mut runtime, "workspace-surface-neighborhood-619");
        assert!(
            !runtime.state.canvas_open,
            "Map navigates without opening the row inspector"
        );
        assert!(runtime.find("workspace-surface-web-node-619").is_some());
        assert!(runtime.find("workspace-surface-web-node-0").is_none());
        click(&mut runtime, "workspace-surface-web-back");
        assert_eq!(
            runtime.state.workspace_surface_query.text,
            "id:example-surface-619"
        );
        assert!(runtime.find("workspace-surface-row-619").is_some());
        assert!(
            runtime
                .state
                .workspace_surface_explorer
                .neighborhood
                .is_none()
        );
        click(&mut runtime, "workspace-surface-neighborhood-619");
        click(&mut runtime, "workspace-surface-view-Inventory");
        assert!(
            runtime
                .state
                .workspace_surface_explorer
                .neighborhood
                .is_none()
        );
        assert!(runtime.find("workspace-surface-row-619").is_some());
        click(&mut runtime, "workspace-surface-neighborhood-619");
        click(&mut runtime, "workspace-surface-web-node-619");
        assert_eq!(runtime.state.workspace_surface_selected, Some(619));
        assert!(runtime.state.canvas_open);
    }

    #[test]
    fn surface_filter_menu_filters_records() {
        use workspace_surface_layout::Focus;
        let state = visual_preview::fixture("surfaces");
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        assert!(runtime.find("workspace-surface-overview").is_none());
        let (count, _) = runtime.presented("workspace-surface-match-count").unwrap();
        let (filter, _) = runtime
            .presented("workspace-surface-filter-control")
            .unwrap();
        let (add, _) = runtime
            .presented("saved-workspace-add-in-scope-surface")
            .unwrap();
        let (view_toggle, _) = runtime.presented("workspace-surface-view-toggle").unwrap();
        let (workspace_tabs, _) = runtime.presented("workspace-view-tabs").unwrap();
        assert!(count[0] + count[2] < filter[0]);
        assert!(view_toggle[0] + view_toggle[2] < add[0]);
        assert!(add[0] + add[2] < workspace_tabs[0]);
        assert!(((view_toggle[1] + view_toggle[3] / 2.0) - (add[1] + add[3] / 2.0)).abs() < 1.0);
        assert!(!runtime.state.workspace_surface_explorer.show_out_of_scope);
        assert!(runtime.find("workspace-surface-web-node-4").is_none());
        click(&mut runtime, "workspace-surface-filter-control");
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::SurfaceFilter)
        );
        let options = selection_menu_items(&runtime.state, SelectionMenu::SurfaceFilter);
        assert_eq!(options.len(), 5);
        assert_eq!(options[1].label, "Needs review (3)");
        assert_eq!(options[4].label, "Show excluded");
        assert!(!options[4].selected);
        let (sort, _) = runtime.presented("workspace-surface-sort").unwrap();
        let (top_divider, _) = runtime
            .presented("workspace-surface-filter-top-divider")
            .unwrap();
        let (first_filter, _) = runtime.presented("selection-menu-item-0").unwrap();
        let (last_filter, _) = runtime.presented("selection-menu-item-3").unwrap();
        let (scope_divider, _) = runtime
            .presented("workspace-surface-filter-scope-divider")
            .unwrap();
        let (show_out_of_scope, _) = runtime
            .presented("workspace-surface-show-out-of-scope")
            .unwrap();
        let (bottom_divider, _) = runtime
            .presented("workspace-surface-filter-bottom-divider")
            .unwrap();
        let (search, _) = runtime.presented("workspace-surface-search").unwrap();
        assert!(sort[1] + sort[3] < top_divider[1]);
        assert!(top_divider[1] < first_filter[1]);
        assert!(last_filter[1] + last_filter[3] < scope_divider[1]);
        assert!(scope_divider[1] < show_out_of_scope[1]);
        assert!(show_out_of_scope[1] + show_out_of_scope[3] < bottom_divider[1]);
        assert!(bottom_divider[1] < search[1]);
        click(&mut runtime, "workspace-surface-show-out-of-scope");
        assert!(runtime.state.workspace_surface_explorer.show_out_of_scope);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::SurfaceFilter)
        );
        assert!(runtime.find("workspace-surface-web-node-4").is_some());
        click(&mut runtime, "workspace-surface-show-out-of-scope");
        assert!(!runtime.state.workspace_surface_explorer.show_out_of_scope);
        assert!(runtime.find("workspace-surface-web-node-4").is_none());
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::SurfaceFilter)
        );
        click(&mut runtime, "selection-menu-item-1");
        assert_eq!(runtime.state.workspace_surface_focus, Focus::Review);
        assert!(runtime.presented("workspace-surface-web-title-0").is_none());
        assert!(runtime.presented("workspace-surface-web-node-2").is_some());
        assert!(
            runtime
                .elements()
                .iter()
                .any(|el| el.text.as_deref() == Some("3 / 8 surfaces"))
        );
        click(&mut runtime, "workspace-surface-filter-control");
        click(&mut runtime, "workspace-surface-search");
        runtime.paste("no-such-example");
        runtime.frame(0.0);
        runtime.on_key = Some(selection_menu_key);
        runtime.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-clear-filters").is_some());
        click(&mut runtime, "workspace-surface-clear-filters");
        assert_eq!(runtime.state.workspace_surface_focus, Focus::All);
        assert!(runtime.state.workspace_surface_query.text.is_empty());
        assert!(runtime.find("saved-workspace-save").is_none());

        click(&mut runtime, "workspace-surface-filter-control");
        click(&mut runtime, "selection-menu-item-3");
        assert_eq!(runtime.state.workspace_surface_focus, Focus::Excluded);
        assert!(runtime.state.workspace_surface_explorer.show_out_of_scope);
        click(&mut runtime, "workspace-surface-filter-control");
        click(&mut runtime, "workspace-surface-show-out-of-scope");
        assert_eq!(runtime.state.workspace_surface_focus, Focus::All);
        assert!(!runtime.state.workspace_surface_explorer.show_out_of_scope);
        click(&mut runtime, "workspace-surface-filter-control");

        click(&mut runtime, "workspace-surface-filter-control");
        click(&mut runtime, "workspace-surface-sort");
        assert_eq!(
            runtime.state.workspace_surface_explorer.sort,
            workspace_surface_layout::Sort::Name
        );
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::SurfaceFilter)
        );

        let state = visual_preview::fixture("surfaces");
        let mut narrow = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
        narrow.frame(0.0);
        click(&mut narrow, "workspace-surface-filter-control");
        let (menu, _) = narrow.presented("selection-menu").unwrap();
        assert!(menu[0] >= 0.0 && menu[0] + menu[2] <= 840.0);
        assert!(menu[1] >= 0.0 && menu[1] + menu[3] <= 600.0);
    }

    #[test]
    fn surface_inventory_hides_out_of_scope_until_enabled() {
        let mut state = visual_preview::fixture("surfaces");
        state.workspace_surface_explorer.view = Some(workspace_surface_layout::View::Inventory);
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-row-0").is_some());
        assert!(runtime.find("workspace-surface-row-4").is_none());
        assert!(runtime.find("workspace-surface-row-6").is_none());
        assert!(
            runtime
                .elements()
                .iter()
                .any(|el| el.text.as_deref() == Some("6 / 8 surfaces"))
        );
        let (x, y) = runtime.find("workspace-surface-filter-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        for visible in [true, false] {
            let (x, y) = runtime.find("workspace-surface-show-out-of-scope").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            assert_eq!(runtime.find("workspace-surface-row-4").is_some(), visible);
        }
    }

    #[test]
    fn surface_network_opens_persistent_canvas_tabs() {
        use beale_contracts::v1::{
            SurfaceDefinition, SurfaceLocator, SurfaceScope, WorkspaceSurface,
        };

        let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000004").unwrap();
        let summary = WorkspaceSummary {
            logo_rgba: Vec::new(),
            id: id.to_string(),
            name: "Example Workspace".to_owned(),
            directory: std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy()
                .into_owned(),
        };
        let surfaces = ["S1", "S2"]
            .into_iter()
            .map(|surface_id| WorkspaceSurface {
                id: surface_id.to_owned(),
                definition: Some(SurfaceDefinition {
                    type_id: "repository".to_owned(),
                    locator: Some(SurfaceLocator {
                        kind: "freeform".to_owned(),
                        value: format!("example-{surface_id}"),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let details = WorkspaceDetails {
            summary: Some(summary),
            guidance: String::new(),
            surfaces: surfaces.clone(),
            rules: Vec::new(),
        };
        let state = with_surface_feature(State {
            primary_view: PrimaryView::Workspace,
            workspace_id: Some(id),
            workspace_tab: workspace_view::WorkspaceTab::Surfaces,
            workspace_details: Some(details),
            workspace_surface_edits: surfaces,
            ..State::default()
        });
        let mut runtime = Runtime::new(state, view, (1400.0, 850.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let click = |runtime: &mut Runtime<State>, x: f32, y: f32| {
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        };

        let (x, y) = runtime.find("workspace-surface-web-node-0").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, Some(0));
        assert!(runtime.state.canvas_open);
        runtime.frame(0.06);
        let (entering, _) = runtime.presented("canvas-panel").unwrap();
        runtime.frame(2.0);
        let (settled, _) = runtime.presented("canvas-panel").unwrap();
        assert!(entering[0] > settled[0] + 10.0);
        assert!(runtime.find("surface-canvas-details").is_some());
        let (details, _) = runtime.presented("surface-canvas-details").unwrap();
        let (summary, _) = runtime.presented("surface-canvas-summary").unwrap();
        assert!((summary[0] - details[0] - 20.0).abs() < 1.0);
        assert!(runtime.find("surface-canvas-section-definition").is_some());
        assert!(runtime.find("surface-canvas-tab-0").is_some());
        assert!(runtime.find("workspace-surface-network-details").is_none());

        let (x, y) = runtime.find("workspace-surface-web-node-1").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, Some(1));
        assert!(runtime.find("surface-canvas-tab-0").is_some());
        assert!(runtime.find("surface-canvas-tab-1").is_some());
        let (x, y) = runtime.find("workspace-surface-connect").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_connecting, Some(1));

        let (map, _) = runtime
            .presented("workspace-surface-background-full")
            .unwrap();
        click(&mut runtime, map[0] + 10.0, map[1] + map[3] - 10.0);
        assert_eq!(runtime.state.workspace_surface_selected, Some(1));
        let (x, y) = runtime.find("surface-canvas-tab-0-select").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, Some(0));
        assert_eq!(runtime.state.workspace_surface_connecting, None);
        let (x, y) = runtime.find("workspace-surface-web-node-1").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, Some(1));
        assert!(runtime.find("surface-canvas-tab-2").is_none());
        let (x, y) = runtime.find("surface-canvas-tab-0-close").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, Some(1));
        assert!(runtime.find("surface-canvas-tab-1").is_none());
        let (x, y) = runtime.find("surface-canvas-tab-0-close").unwrap();
        click(&mut runtime, x, y);
        assert_eq!(runtime.state.workspace_surface_selected, None);
        assert!(!runtime.state.canvas_open);
    }

    #[test]
    fn long_workspace_guidance_scrolls_inside_its_editor() {
        let mut state = State {
            primary_view: PrimaryView::WorkspaceCreation,
            ..Default::default()
        };
        state.workspace_draft.tab = workspace_creation::CreationTab::Foundation;
        state.workspace_draft.guidance = TextEdit::new("Example guidance line.\n".repeat(30));
        let mut runtime = Runtime::new(state, view, (1040.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);

        let (editor, _) = runtime.presented("workspace-guidance-editor").unwrap();
        let (input, _) = runtime.presented("workspace-guidance-input").unwrap();
        let (card, _) = runtime.presented("workspace-details-form").unwrap();
        let (actions, _) = runtime.presented("workspace-creation-actions").unwrap();
        assert_eq!(editor[3], 130.0);
        assert!(input[3] > editor[3]);
        assert!(editor[1] + editor[3] <= card[1] + card[3]);
        assert!(actions[1] + actions[3] < card[1]);

        runtime.wheel(editor[0] + 20.0, editor[1] + 40.0, -120.0);
        runtime.frame(0.0);
        let (scrolled_input, _) = runtime.presented("workspace-guidance-input").unwrap();
        let (scrolled_editor, _) = runtime.presented("workspace-guidance-editor").unwrap();
        let (scrolled_actions, _) = runtime.presented("workspace-creation-actions").unwrap();
        assert!(scrolled_input[1] < input[1]);
        assert_eq!(scrolled_editor, editor);
        assert_eq!(scrolled_actions, actions);
    }

    #[test]
    fn new_workspace_draft_moves_through_foundation_surfaces_and_rules() {
        fn click(runtime: &mut Runtime<State>, key: &str) {
            runtime.update(|_, tx| {
                tx.instant();
                tx.scroll_into_view(key);
            });
            runtime.frame(0.0);
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        }
        let mut runtime = Runtime::new(
            with_surface_feature(State::default()),
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        click(&mut runtime, "nav-home");
        click(&mut runtime, "home-add-workspace");
        assert_eq!(runtime.state.primary_view, PrimaryView::WorkspaceCreation);
        assert!(runtime.find("workspace-creation-title").is_some());
        let (creation_title, _) = runtime.presented("workspace-creation-title").unwrap();
        let (header, _) = runtime.presented("workspace-creation-header").unwrap();
        let (tabs, _) = runtime.presented("workspace-creation-tabs").unwrap();
        let (actions, _) = runtime.presented("workspace-creation-actions").unwrap();
        assert!(creation_title[1] >= 60.0);
        assert!(creation_title[3] > 20.0);
        assert!(creation_title[0] + creation_title[2] <= tabs[0]);
        assert!(tabs[0] + tabs[2] <= actions[0], "{tabs:?} {actions:?}");
        assert!((tabs[1] - actions[1]).abs() < 8.0, "{tabs:?} {actions:?}");
        assert!((header[0] + header[2] - actions[0] - actions[2]).abs() < 2.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("New Research"))
        );
        assert!(!runtime.elements().iter().any(|item| item.text.as_deref()
            == Some("Start from existing context or define your research workspace manually.")));
        assert_eq!(
            runtime.state.workspace_draft.tab,
            workspace_creation::CreationTab::Import
        );
        assert!(runtime.find("workspace-import-source-form").is_some());
        assert!(runtime.find("workspace-import-source-None").is_some());
        runtime.state.workspace_draft.import_pending_id = Some(uuid::Uuid::new_v4());
        use beale_contracts::v1::WorkspaceImportEventKind as ImportKind;
        runtime.state.workspace_draft.append_import_event(
            ImportKind::Progress,
            "Fetching example scope…".into(),
            (0, 0),
        );
        runtime.state.workspace_draft.append_import_event(
            ImportKind::ReasoningDelta,
            "Checking the example scope.".into(),
            (0, 0),
        );
        runtime.state.workspace_draft.append_import_event(
            ImportKind::ToolCall,
            "Read example file".into(),
            (0, 0),
        );
        runtime.state.workspace_draft.append_import_event(
            ImportKind::Commentary,
            "Preparing a draft.".into(),
            (0, 0),
        );
        runtime.frame(2.0);
        let (panel, _) = runtime.presented("workspace-import-chat").unwrap();
        let (ribbon, _) = runtime.presented("workspace-import-chat-ribbon").unwrap();
        let (body, _) = runtime.presented("workspace-import-chat-content").unwrap();
        let (composer, _) = runtime.presented("workspace-import-chat-composer").unwrap();
        assert!((panel[2] - ribbon[2] - 40.0).abs() < 1.0);
        assert!((body[2] - ribbon[2]).abs() < 1.0);
        assert!((panel[2] - composer[2]).abs() < 1.0);
        assert!(
            runtime
                .find("workspace-import-chat-content-left-border")
                .is_some()
        );
        assert!(
            runtime
                .find("workspace-import-chat-content-right-border")
                .is_some()
        );
        assert!(runtime.presented("workspace-import-chat-request").is_some());
        let entries: Vec<_> = (0..4)
            .map(|index| {
                runtime
                    .presented(&format!("workspace-import-entry-{index}"))
                    .unwrap()
                    .0
            })
            .collect();
        assert!(
            entries
                .windows(2)
                .all(|pair| pair[0][1] + pair[0][3] < pair[1][1])
        );
        click(&mut runtime, "workspace-import-chat-close");
        assert!(runtime.state.workspace_draft.import_pending_id.is_none());
        click(&mut runtime, "workspace-import-source-Research Kit");
        assert!(runtime.find("workspace-import-details-form").is_some());
        click(&mut runtime, "workspace-next");
        assert!(runtime.find("workspace-creation-error").is_some());
        click(&mut runtime, "workspace-import-source-Custom Instructions");
        assert!(runtime.find("workspace-import-instructions").is_some());
        click(&mut runtime, "workspace-import-source-None");
        click(&mut runtime, "workspace-next");
        assert_eq!(
            runtime.state.workspace_draft.tab,
            workspace_creation::CreationTab::Foundation
        );
        assert!(runtime.find("workspace-name-input").is_none());
        assert!(runtime.find("workspace-directory-input").is_none());
        assert!(runtime.find("workspace-name-edit").is_some());
        assert!(runtime.find("workspace-directory-edit").is_some());
        assert!(runtime.find("workspace-guidance-input").is_some());
        assert!(runtime.find("workspace-research-subject-input").is_none());
        let (name, _) = runtime.presented("workspace-name-value").unwrap();
        let (directory, _) = runtime.presented("workspace-directory-value").unwrap();
        let (name_value, _) = runtime.presented("workspace-name-value-value").unwrap();
        let (name_edit, _) = runtime.presented("workspace-name-edit").unwrap();
        let (directory_value, _) = runtime
            .presented("workspace-directory-value-value")
            .unwrap();
        let (directory_edit, _) = runtime.presented("workspace-directory-edit").unwrap();
        let (picker, _) = runtime.presented("workspace-directory-picker").unwrap();
        let (guidance, _) = runtime.presented("workspace-guidance-row").unwrap();
        assert!(name[1] < directory[1]);
        assert!(name_edit[0] - (name_value[0] + name_value[2]) <= 8.0);
        assert!(directory_edit[0] - (directory_value[0] + directory_value[2]) <= 8.0);
        assert!(picker[0] + picker[2] <= directory[0] + directory[2]);
        assert!(directory[1] < guidance[1]);
        assert!(runtime.find("workspace-guidance-form").is_none());
        click(&mut runtime, "workspace-name-edit");
        assert!(runtime.find("workspace-basic-dialog-input").is_some());
        click(&mut runtime, "workspace-basic-dialog-apply");
        assert!(runtime.find("workspace-basic-dialog-error").is_some());
        runtime.state.workspace_draft.basic_dialog_value = TextEdit::new("Example Workspace");
        click(&mut runtime, "workspace-basic-dialog-apply");
        assert_eq!(runtime.state.workspace_draft.name.text, "Example Workspace");
        assert!(runtime.find("workspace-basic-dialog").is_none());
        click(&mut runtime, "workspace-directory-edit");
        assert!(runtime.find("workspace-basic-dialog-input").is_some());
        runtime.state.workspace_draft.basic_dialog_value = TextEdit::new("relative/example");
        click(&mut runtime, "workspace-basic-dialog-apply");
        assert!(runtime.find("workspace-basic-dialog-error").is_some());
        click(&mut runtime, "workspace-basic-dialog-cancel");
        click(&mut runtime, "workspace-directory-picker");
        assert_eq!(
            runtime.file_dialog().map(|(kind, _)| kind),
            Some(rune::FileDialogKind::Folder)
        );
        let selected_directory = std::env::temp_dir();
        runtime
            .resolve_file_dialog(Some(selected_directory.clone()))
            .unwrap();
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_draft.directory.text,
            selected_directory.to_string_lossy()
        );
        click(&mut runtime, "workspace-directory-picker");
        assert_eq!(
            runtime
                .file_dialog()
                .and_then(|(_, options)| options.directory.as_ref()),
            Some(&selected_directory)
        );
        runtime.resolve_file_dialog(None).unwrap();
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_draft.directory.text,
            selected_directory.to_string_lossy()
        );
        runtime.state.workspace_draft.directory.clear();
        runtime.frame(0.0);
        click(&mut runtime, "workspace-next");
        assert_eq!(
            runtime.state.workspace_draft.tab,
            workspace_creation::CreationTab::Foundation
        );
        assert!(runtime.find("workspace-creation-error").is_some());
        runtime.state.workspace_draft.directory =
            TextEdit::new(selected_directory.to_string_lossy());
        runtime.frame(0.0);
        click(&mut runtime, "workspace-next");
        assert_eq!(
            runtime.state.workspace_draft.tab,
            workspace_creation::CreationTab::Surfaces
        );
        assert!(runtime.find("workspace-surface-dialog").is_none());
        assert!(runtime.find("workspace-add-in-scope-surface").is_some());
        assert!(runtime.find("workspace-add-out-of-scope-surface").is_some());
        click(&mut runtime, "workspace-add-in-scope-surface");
        assert!(runtime.find("workspace-surface-dialog").is_some());
        assert!(runtime.find("workspace-surface-scope-control").is_none());
        assert_eq!(
            runtime.state.workspace_draft.surface_dialog_scope,
            Some(workspace_creation::SurfaceScope::InScope),
        );
        click(&mut runtime, "workspace-add-surface");
        assert!(runtime.find("workspace-surface-dialog-error").is_some());
        click(&mut runtime, "workspace-surface-dialog-cancel");
        assert!(runtime.find("workspace-surface-dialog").is_none());
        assert!(runtime.state.workspace_draft.surfaces.is_empty());
        click(&mut runtime, "workspace-add-in-scope-surface");
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-dialog").is_none());
        click(&mut runtime, "workspace-add-in-scope-surface");
        runtime.pointer_down(10.0, 350.0);
        runtime.pointer_up(10.0, 350.0);
        runtime.frame(0.0);
        assert!(runtime.find("workspace-surface-dialog").is_none());
        click(&mut runtime, "workspace-add-in-scope-surface");
        click(&mut runtime, "workspace-surface-kind-control");
        assert!(runtime.find("selection-menu-item-4").is_some());
        click(&mut runtime, "selection-menu-item-4");
        assert!(runtime.state.selection_menu.is_none());
        assert!(runtime.find("workspace-surface-dialog").is_some());
        runtime.state.workspace_draft.surface_value = TextEdit::new("example.test");
        assert_eq!(
            runtime.state.workspace_draft.surface_kind,
            workspace_creation::SurfaceKind::Domain,
        );
        runtime.frame(0.0);
        click(&mut runtime, "workspace-add-surface");
        assert_eq!(runtime.state.workspace_draft.surfaces.len(), 1);
        assert_eq!(
            runtime.state.workspace_draft.surfaces[0].scope,
            workspace_creation::SurfaceScope::InScope,
        );
        assert!(runtime.find("workspace-surface-dialog").is_none());
        assert_eq!(
            runtime.state.workspace_draft.surfaces[0].created_by,
            workspace_creation::SurfaceCreator::User,
        );
        assert_eq!(
            runtime.state.workspace_draft.surfaces[0].out_of_scope_reason,
            None,
        );
        click(&mut runtime, "workspace-add-out-of-scope-surface");
        assert_eq!(
            runtime.state.workspace_draft.surface_dialog_scope,
            Some(workspace_creation::SurfaceScope::OutOfScope),
        );
        assert!(runtime.find("workspace-surface-scope-control").is_none());
        runtime.state.workspace_draft.surface_value = TextEdit::new("excluded.example.test");
        runtime.frame(0.0);
        click(&mut runtime, "workspace-add-surface");
        assert_eq!(runtime.state.workspace_draft.surfaces.len(), 2);
        assert_eq!(
            runtime.state.workspace_draft.surfaces[1].scope,
            workspace_creation::SurfaceScope::OutOfScope,
        );
        assert_eq!(
            runtime.state.workspace_draft.surfaces[1]
                .out_of_scope_reason
                .as_deref(),
            Some("Set at workspace creation"),
        );
        assert!(runtime.find("workspace-in-scope-surfaces").is_some());
        assert!(runtime.find("workspace-out-of-scope-surfaces").is_some());
        click(&mut runtime, "workspace-next");
        assert_eq!(
            runtime.state.workspace_draft.tab,
            workspace_creation::CreationTab::Rules
        );
        assert!(runtime.find("workspace-create-disabled").is_some());
        runtime.state.workspace_draft.rule_value = TextEdit::new("Use only authorized scope.");
        runtime.frame(0.0);
        click(&mut runtime, "workspace-add-rule");
        assert_eq!(runtime.state.workspace_draft.rules.len(), 1);
        click(&mut runtime, "workspace-cancel");
        assert_eq!(runtime.state.primary_view, PrimaryView::WorkspaceCreation);
        assert!(runtime.find("workspace-cancel-dialog").is_some());
        assert_eq!(runtime.state.workspace_draft.name.text, "Example Workspace");
        click(&mut runtime, "workspace-cancel-keep-editing");
        assert!(runtime.find("workspace-cancel-dialog").is_none());
        assert_eq!(runtime.state.workspace_draft.rules.len(), 1);
        click(&mut runtime, "workspace-cancel");
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(runtime.find("workspace-cancel-dialog").is_none());
        assert_eq!(runtime.state.workspace_draft.surfaces.len(), 2);
        click(&mut runtime, "workspace-cancel");
        click(&mut runtime, "workspace-cancel-discard");
        assert_eq!(runtime.state.primary_view, PrimaryView::Home);
        assert!(runtime.find("workspace-creation-page").is_none());
        assert!(runtime.state.workspace_draft.name.text.is_empty());
    }

    #[test]
    fn new_workspace_header_keeps_tabs_and_actions_inside_narrow_pages() {
        for width in [840.0, 650.0] {
            let mut state = with_surface_feature(State::default());
            state.primary_view = PrimaryView::WorkspaceCreation;
            let mut runtime = Runtime::new(state, view, (width, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (page, _) = runtime.presented("workspace-creation-page").unwrap();
            for key in [
                "workspace-creation-title",
                "workspace-creation-tabs",
                "workspace-creation-actions",
            ] {
                let (rect, _) = runtime.presented(key).unwrap();
                assert!(rect[0] >= page[0] - 1.0, "{width} {key}: {rect:?} {page:?}");
                assert!(
                    rect[0] + rect[2] <= page[0] + page[2] + 1.0,
                    "{width} {key}: {rect:?} {page:?}"
                );
            }
        }
    }

    #[test]
    fn header_history_moves_between_views_and_clears_forward_on_branch() {
        fn click(runtime: &mut Runtime<State>, key: &str) {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        }

        let mut runtime = Runtime::new(
            State {
                settings_section: SettingsSection::Providers,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("header-back").is_some());
        assert!(runtime.find("header-forward").is_some());
        click(&mut runtime, "header-back");
        assert!(runtime.state.view_history.back.is_empty());

        click(&mut runtime, "provider-xai");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Providers(Provider::Xai)
        );
        click(&mut runtime, "settings-appearance");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Appearance(AppearanceTab::Colors)
        );
        click(&mut runtime, "appearance-tab-typography");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Appearance(AppearanceTab::Typography)
        );
        assert_eq!(runtime.state.view_history.back.len(), 3);

        click(&mut runtime, "header-back");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Appearance(AppearanceTab::Colors)
        );
        click(&mut runtime, "header-back");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Providers(Provider::Xai)
        );
        click(&mut runtime, "header-forward");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Appearance(AppearanceTab::Colors)
        );
        click(&mut runtime, "settings-safety");
        assert!(runtime.state.view_history.forward.is_empty());
        click(&mut runtime, "header-forward");
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Safety(permission_settings::PermissionTab::AutoReview)
        );
        assert!(runtime.state.view_history.forward.is_empty());
    }

    #[test]
    fn completed_session_period_restarts_live_counter_without_double_counting() {
        let mut state = State {
            session_generation: 1,
            session_busy: true,
            session_elapsed_ms: 10_000,
            session_turn_started: Some(Instant::now() - Duration::from_secs(10)),
            ..State::default()
        };
        state.apply_session_progress(
            1,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::TurnCompleted as i32,
                detail: Some(SessionDetail {
                    scoped_review_rules: Vec::new(),
                    pacing_warnings: Vec::new(),
                    swarm_overview_json: String::new(),
                    total_duration_ms: 7_000,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert_eq!(state.session_elapsed_ms, 0);
        assert!(state.session_turn_started.unwrap().elapsed() < Duration::from_secs(1));
        assert_eq!(
            session_sidenav::duration_ms(
                state.active_session.as_ref().unwrap(),
                state.session_elapsed_ms
            ),
            7_000
        );
    }

    #[test]
    fn subagent_spawn_event_opens_session_sidenav() {
        let mut state = State {
            session_generation: 1,
            session_busy: true,
            ..State::default()
        };
        state.apply_session_progress(
            1,
            SessionStreamEvent {
                runbook_progress: None,
                kind: SessionStreamKind::SubagentsSpawned as i32,
                ..Default::default()
            },
        );
        assert!(state.session_sidenav_visible);
        assert!(state.session_sidenav_triggered);
    }

    #[test]
    fn session_sidenav_opens_on_activity_and_closes_for_canvas() {
        use beale_contracts::v1::{SessionMessage, SessionRole, SessionToolSummary};

        let detail = SessionDetail {
            scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
            summary: Some(SessionSummary {
                agent_name: String::new(),
                id: uuid::Uuid::from_u128(1).to_string(),
                workspace_id: uuid::Uuid::from_u128(2).to_string(),
                title: "Example session".to_owned(),
                last_message_at_ms: 1,
            }),
            messages: vec![SessionMessage {
                role: SessionRole::Assistant as i32,
                text: "Example response".to_owned(),
                ..Default::default()
            }],
            total_duration_ms: 12_000,
            ..Default::default()
        };
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(detail.clone()),
                session_busy: true,
                session_generation: 1,
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("header-session-sidenav-toggle").is_some());
        assert!(runtime.find("session-sidenav").is_none());
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        };
        click(&mut runtime, "header-session-sidenav-toggle");
        assert!(runtime.find("session-sidenav").is_some());
        click(&mut runtime, "header-session-sidenav-toggle");
        assert!(runtime.find("session-sidenav").is_none());
        runtime.update(|state, _| {
            state.apply_session_progress(
                1,
                SessionStreamEvent {
                    runbook_progress: None,
                    kind: SessionStreamKind::ToolFinished as i32,
                    tool: Some(SessionToolSummary {
                        id: uuid::Uuid::from_u128(3).to_string(),
                        name: "memory_create".to_owned(),
                        summary: "Saved example memory".to_owned(),
                        is_error: false,
                        agent_role: "main".to_owned(),
                    }),
                    ..Default::default()
                },
            );
        });
        runtime.frame(0.0);
        assert!(runtime.find("session-sidenav").is_some());
        let (duration, _) = runtime.presented("session-sidenav-duration").unwrap();
        assert!(duration[2] > 0.0);
        click(&mut runtime, "header-canvas-toggle");
        assert!(runtime.find("session-sidenav").is_none());
        assert!(runtime.find("canvas").is_some());
        click(&mut runtime, "header-canvas-toggle");
        assert!(runtime.find("session-sidenav").is_none());
        click(&mut runtime, "header-session-sidenav-toggle");
        assert!(runtime.find("session-sidenav").is_some());
        click(&mut runtime, "header-session-sidenav-toggle");
        assert!(runtime.find("session-sidenav").is_none());
        let mut narrow = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(detail.clone()),
                session_sidenav_visible: true,
                ..State::default()
            },
            view,
            (840.0, 600.0),
            Env::new(true, 1.0),
        );
        narrow.frame(0.0);
        let (content, _) = narrow.presented("content-surface").unwrap();
        let (sidenav, _) = narrow.presented("session-sidenav").unwrap();
        assert!(content[2] >= 500.0);
        assert!(narrow.presented("session-summary-inline").is_some());
        assert!(sidenav[0] >= content[0]);
        assert!(sidenav[0] + sidenav[2] <= content[0] + content[2]);
        let (transcript, _) = narrow.presented("session-transcript-scroll").unwrap();
        assert!(transcript[1] >= sidenav[1] + sidenav[3]);
        runtime.update(|state, _| state.finish_session_turn(1, Ok(detail)));
        runtime.frame(0.0);
        assert!(runtime.find("session-sidenav").is_none());
    }

    #[test]
    fn session_card_sizes_to_content_and_both_right_panels_slide_in() {
        let mut session = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(SessionDetail {
                    scoped_review_rules: Vec::new(),
                    pacing_warnings: Vec::new(),
                    swarm_overview_json: String::new(),
                    token_usage: Some(beale_contracts::v1::SessionTokenUsage {
                        input_tokens: 123_456,
                        output_tokens: 7_890,
                        measured_calls: 3,
                        total_calls: 4,
                        cache_read_tokens: 67_890,
                        cache_input_tokens: 100_000,
                        cache_measured_calls: 2,
                    }),
                    ..Default::default()
                }),
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        session.frame(0.0);
        let (x, y) = session.find("header-session-sidenav-toggle").unwrap();
        session.pointer_down(x, y);
        session.pointer_up(x, y);
        session.frame(0.0);
        session.frame(0.06);
        let entering = session
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("session-sidenav-slot"))
            .unwrap();
        session.frame(2.0);
        let settled = session
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("session-sidenav-slot"))
            .unwrap();
        assert!(entering.rect[0] > settled.rect[0] + 10.0);
        let (card, _) = session.presented("session-sidenav").unwrap();
        let (surface, _) = session.presented("settings-surface").unwrap();
        let content_fill = session
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("content-surface"))
            .unwrap()
            .fill;
        let slot_fill = session
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("session-sidenav-slot"))
            .unwrap()
            .fill;
        assert_eq!(slot_fill, content_fill);
        assert!(card[1] >= surface[1] + session_sidenav::INSET - 1.0);
        assert!(card[3] >= 100.0 && card[3] < 220.0);
        let (title, _) = session.presented("session-sidenav-title").unwrap();
        let (tokens, _) = session.presented("session-sidenav-tokens").unwrap();
        let space_above_title = title[1] - card[1];
        let space_below_title = tokens[1] - (title[1] + title[3]);
        assert!((space_above_title - space_below_title).abs() < 5.0);
        for (primary, stats) in [
            ("session-sidenav-tokens", "session-sidenav-token-stats"),
            ("session-sidenav-cache-rate", "session-sidenav-cache-stats"),
        ] {
            let (left, _) = session.presented(primary).unwrap();
            let (right, _) = session.presented(stats).unwrap();
            assert!(left[0] + left[2] < right[0]);
            assert!((left[1] - right[1]).abs() < 4.0);
        }
        for (key, expected) in [
            ("session-sidenav-tokens", "131.3k Tokens"),
            ("session-sidenav-token-stats", "123.5k in, 7.9k out"),
            ("session-sidenav-cache-rate", "67.9% Hit Rate"),
            ("session-sidenav-cache-stats", "67.9k Cached"),
        ] {
            assert_eq!(
                session
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some(key))
                    .and_then(|element| element.text)
                    .as_deref(),
                Some(expected)
            );
        }
        assert!(card[1] + card[3] < surface[1] + surface[3] - 40.0);
        session.pointer_down(x, y);
        session.pointer_up(x, y);
        session.frame(0.0);
        session.frame(0.06);
        let leaving = session
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("session-sidenav-slot"))
            .unwrap();
        assert!(leaving.rect[0] > settled.rect[0] + 10.0);

        let mut canvas = Runtime::new(State::default(), view, (1200.0, 800.0), Env::new(true, 1.0));
        canvas.frame(0.0);
        let (x, y) = canvas.find("header-canvas-toggle").unwrap();
        canvas.pointer_down(x, y);
        canvas.pointer_up(x, y);
        canvas.frame(0.0);
        canvas.frame(0.06);
        let entering = canvas
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("canvas-panel"))
            .unwrap();
        canvas.frame(2.0);
        let settled = canvas
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("canvas-panel"))
            .unwrap();
        assert!(entering.rect[0] > settled.rect[0] + 10.0);
        canvas.pointer_down(x, y);
        canvas.pointer_up(x, y);
        canvas.frame(0.0);
        canvas.frame(0.06);
        let leaving = canvas
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("canvas-panel"))
            .unwrap();
        assert!(leaving.rect[0] > settled.rect[0] + 10.0);
    }

    #[test]
    fn session_sidenav_lists_runbook_activity_below_usage() {
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(SessionDetail {
                    scoped_review_rules: Vec::new(),
                    pacing_warnings: Vec::new(),
                    swarm_overview_json: String::new(),
                    runbook_count: 1,
                    active_runbook_count: 0,
                    runbooks: Vec::new(),
                    ..Default::default()
                }),
                session_sidenav_visible: true,
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (cache, _) = runtime.presented("session-sidenav-cache-rate").unwrap();
        let (divider, _) = runtime
            .presented("session-sidenav-feature-divider")
            .unwrap();
        let (runbooks, _) = runtime.presented("session-sidenav-runbooks").unwrap();
        assert!(cache[1] + cache[3] < divider[1]);
        assert!(divider[1] < runbooks[1]);
        for (key, expected) in [
            ("session-sidenav-runbooks", "1 Runbook"),
            ("session-sidenav-runbooks-active", "0 Active"),
        ] {
            assert_eq!(
                runtime
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some(key))
                    .and_then(|element| element.text)
                    .as_deref(),
                Some(expected),
            );
        }
        runtime.update(|state, _| {
            let detail = state.active_session.as_mut().unwrap();
            detail.runbook_count = 2;
            detail.active_runbook_count = 1;
        });
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("session-sidenav-runbooks"))
                .and_then(|element| element.text)
                .as_deref(),
            Some("2 Runbooks"),
        );
    }

    #[test]
    fn runbook_hover_menu_groups_recent_items_and_expands_each_group() {
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        let runbooks = (0..5)
            .map(|index| beale_contracts::v1::SessionRunbook {
                id: format!("R{index}"),
                title: format!("Example prepared {index}"),
                status: "prepared".to_owned(),
                updated_at_ms: 1_700_000_000_000 + index * 1_000,
                ..Default::default()
            })
            .chain([beale_contracts::v1::SessionRunbook {
                id: "R9".to_owned(),
                title: "Example completed".to_owned(),
                status: "done".to_owned(),
                completed_at_ms: 1_700_000_010_000,
                ..Default::default()
            }])
            .collect();
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(SessionDetail {
                    scoped_review_rules: Vec::new(),
                    pacing_warnings: Vec::new(),
                    swarm_overview_json: String::new(),
                    runbook_count: 6,
                    runbooks,
                    ..Default::default()
                }),
                session_sidenav_visible: true,
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("session-sidenav-runbooks-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.3);
        assert!(runtime.find("session-runbooks-popup").is_some());
        assert!(runtime.find("session-runbook-R4").is_some());
        assert!(runtime.find("session-runbook-R3").is_some());
        assert!(runtime.find("session-runbook-R2").is_some());
        assert!(runtime.find("session-runbook-R1").is_none());
        assert!(runtime.find("session-runbook-R9").is_some());
        let (x, y) = runtime.find("session-runbook-prepared-toggle").unwrap();
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("session-runbook-R1").is_some());
        assert!(runtime.state.session_runbook_expanded[1]);
        let (x, y) = runtime.find("session-runbook-prepared-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("session-runbook-R1").is_none());
        assert!(!runtime.state.session_runbook_expanded[1]);
        runtime.update(|state, _| {
            state.session_busy = true;
            state.session_elapsed_ms = 2_000;
            state.session_live_events.push(SessionStreamEvent {
                kind: SessionStreamKind::RunbookProgress as i32,
                runbook_progress: Some(beale_contracts::v1::RunbookProgress {
                    runbook_id: "R1".to_owned(),
                    title: "Example prepared 1".to_owned(),
                    cell_number: 3,
                    cell_name: "Example check".to_owned(),
                }),
                ..Default::default()
            });
        });
        runtime.frame(0.0);
        assert!(runtime.find("session-runbook-running-section").is_some());
        assert_eq!(
            runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("session-runbook-R1-secondary"))
                .and_then(|element| element.text)
                .as_deref(),
            Some("Running Example check..."),
        );
        let (x, y) = runtime.find("session-runbook-R1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.01);
        assert!(runtime.contains("session-runbook-R1", x, y));
        assert_eq!(
            runtime.state.session_usage_menu,
            Some(session_sidenav::UsageMenu::Runbooks)
        );
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.canvas_open);
        assert!(!runtime.state.session_sidenav_visible);
        assert!(runtime.state.session_usage_menu.is_none());
        assert_eq!(
            runtime.state.canvas_runbook.selected.as_ref().unwrap().id,
            "R1"
        );
        assert!(runtime.find("canvas-runbook-status").is_some());
        assert!(runtime.find("canvas-tab-1").is_some());
        runtime.update(|state, _| {
            runbook_canvas::open(
                state,
                beale_contracts::v1::SessionRunbook {
                    id: "R2".to_owned(),
                    title: "Example prepared 2".to_owned(),
                    status: "prepared".to_owned(),
                    ..Default::default()
                },
            );
        });
        runtime.frame(0.0);
        assert!(runtime.find("canvas-tab-1").is_some());
        assert!(runtime.find("canvas-tab-2").is_some());
        assert_eq!(
            runtime.state.canvas_runbook.selected.as_ref().unwrap().id,
            "R2"
        );
        runtime.frame(0.5);
        click(&mut runtime, "canvas-tab-1-select");
        assert_eq!(
            runtime.state.canvas_runbook.selected.as_ref().unwrap().id,
            "R1"
        );
        click(&mut runtime, "canvas-tab-1-close");
        assert!(runtime.find("canvas-tab-1").is_none());
        assert_eq!(
            runtime.state.canvas_runbook.selected.as_ref().unwrap().id,
            "R2"
        );
        click(&mut runtime, "canvas-tab-2-close");
        assert!(runtime.find("canvas-tab-bar").is_none());
        assert!(runtime.state.canvas_runbook.selected.is_none());
        assert!(!runtime.state.canvas_open);
    }

    #[test]
    fn canvas_renders_runbook_cells_status_and_saved_results() {
        use beale_contracts::runbooks::{Cell, CellResult, Document, RunExecution};
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                canvas_open: true,
                canvas_runbook: runbook_canvas::CanvasRunbookState::with_view(
                    runbook_canvas::RunbookView {
                        workspace_id: "workspace-example".to_owned(),
                        selected: Some(beale_contracts::v1::SessionRunbook {
                            id: "R1".to_owned(),
                            title: "Example procedure with several synthetic checks".to_owned(),
                            status: "done".to_owned(),
                            ..Default::default()
                        }),
                        document: Some(Document {
                            id: "R1".to_owned(),
                            workspace_id: "workspace-example".to_owned(),
                            title: "Example procedure with several synthetic checks".to_owned(),
                            purpose: "Synthetic check".to_owned(),
                            cells: vec![
                                Cell::Markdown {
                                    id: "L1".to_owned(),
                                    name: String::new(),
                                    source: "Example guidance".to_owned(),
                                },
                                Cell::Code {
                                    id: "L2".to_owned(),
                                    name: "Read input".to_owned(),
                                    language: "javascript".to_owned(),
                                    source: "const value = 1;\nconsole.log(value)".to_owned(),
                                },
                                Cell::Code {
                                    id: "L3".to_owned(),
                                    name: String::new(),
                                    language: "javascript".to_owned(),
                                    source: "console.log('prepared')".to_owned(),
                                },
                                Cell::Code {
                                    id: "L4".to_owned(),
                                    name: String::new(),
                                    language: "javascript".to_owned(),
                                    source: "process.exit(1)".to_owned(),
                                },
                            ],
                            next_cell_number: 5,
                            created_at_ms: 1_700_000_000_000,
                            updated_at_ms: 1_700_000_000_000,
                            revision: 1,
                        }),
                        runs: vec![RunExecution {
                            id: "run-example".to_owned(),
                            revision: 1,
                            status: "completed".to_owned(),
                            output: "Example result".to_owned(),
                            created_at_ms: 1_700_000_000_000,
                            updated_at_ms: 1_700_000_001_000,
                            current_cell_number: 1,
                        }],
                        cell_results: vec![
                            CellResult {
                                cell_id: "L2".to_owned(),
                                status: "completed".to_owned(),
                                updated_at_ms: 1_700_000_001_000,
                                output: String::new(),
                                exit_code: Some(0),
                                stdout: "Example cell output\n".to_owned(),
                                stderr: String::new(),
                            },
                            CellResult {
                                cell_id: "L4".to_owned(),
                                status: "failed".to_owned(),
                                updated_at_ms: 1_700_000_002_000,
                                output: String::new(),
                                exit_code: Some(1),
                                stdout: String::new(),
                                stderr: "Example cell failure\n".to_owned(),
                            },
                        ],
                        ..Default::default()
                    },
                ),
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        for key in [
            "canvas-runbook-description",
            "canvas-runbook-metadata",
            "canvas-runbook-status",
            "canvas-runbook-revision",
            "canvas-runbook-cell-L1",
            "canvas-runbook-cell-L2",
            "canvas-runbook-cell-L1-play",
            "canvas-runbook-cell-L1-language",
            "canvas-runbook-cell-L1-delete",
            "canvas-runbook-cell-L2-play",
            "canvas-runbook-cell-L2-language",
            "canvas-runbook-cell-L2-delete",
            "canvas-runbook-cell-L2-line-number-1",
            "canvas-runbook-cell-L2-line-number-2",
            "canvas-runbook-cell-L2-source-line-1",
            "canvas-runbook-cell-L2-source-line-2",
            "canvas-runbook-cell-L1-status",
            "canvas-runbook-cell-L2-status",
            "canvas-runbook-cell-L3-status",
            "canvas-runbook-cell-L4-status",
            "canvas-runbook-cell-L2-number",
            "canvas-runbook-cell-L2-result-output",
            "canvas-runbook-cell-L4-result-error",
            "canvas-runbook-cell-L2-exit-code",
            "canvas-runbook-cell-L4-exit-code",
            "canvas-runbook-status-dash-L1",
            "canvas-runbook-status-dash-L2",
            "canvas-runbook-status-dash-L3",
            "canvas-runbook-status-dash-L4",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }
        assert!(
            runtime
                .find("canvas-runbook-result-run-example-output")
                .is_none()
        );
        assert!(!runtime.elements().into_iter().any(|element| {
            matches!(
                element.text.as_deref(),
                Some("Cells" | "Results" | "No runs yet.")
            )
        }));
        assert!(runtime.elements().into_iter().any(|element| {
            element.key.as_deref() == Some("canvas-runbook-cell-L2-line-number-2")
                && element.text.as_deref() == Some("2")
        }));
        assert!(runtime.elements().into_iter().any(|element| {
            element.key.as_deref() == Some("canvas-runbook-cell-L2-number")
                && element.text.as_deref() == Some("Read input")
        }));
        let elements = runtime.elements();
        let tab_bar = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-tab-bar"))
            .unwrap();
        let tab = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-tab-1"))
            .unwrap();
        assert!(tab.rect[2] < tab_bar.rect[2] - 100.0);
        assert!(elements.iter().any(|item| {
            item.key.as_deref() == Some("canvas-tab-1-title")
                && item.text.as_deref() == Some("Example procedure with several synthetic checks")
        }));
        let title = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-tab-1-title"))
            .unwrap();
        assert!(title.rect[2] > 160.0);
        assert!(
            (title.rect[1] + title.rect[3] / 2.0 - tab.rect[1] - tab.rect[3] / 2.0).abs() < 2.0
        );
        let description = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-description"))
            .unwrap();
        let purpose = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-purpose"))
            .unwrap();
        let metadata = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-metadata"))
            .unwrap();
        let status = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-status"))
            .unwrap();
        let revision = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-revision"))
            .unwrap();
        assert!(purpose.rect[1] >= description.rect[1]);
        assert!(metadata.rect[1] >= purpose.rect[1] + purpose.rect[3]);
        assert!(metadata.rect[1] + metadata.rect[3] <= description.rect[1] + description.rect[3]);
        assert!(status.rect[0] < revision.rect[0]);
        assert!(revision.rect[0] + revision.rect[2] <= metadata.rect[0] + metadata.rect[2] + 1.0);
        assert!(
            !elements
                .iter()
                .any(|item| item.key.as_deref() == Some("canvas-runbook-title"))
        );
        let canvas_body = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook"))
            .unwrap();
        assert!(canvas_body.rect[1] >= tab_bar.rect[1] + tab_bar.rect[3] - 1.0);
        let scroll = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-scroll"))
            .unwrap();
        let strip = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-status-strip"))
            .unwrap();
        assert!(scroll.rect[0] + scroll.rect[2] <= strip.rect[0] + 1.0);
        assert!(elements.iter().any(|item| item.key.as_deref()
            == Some("canvas-runbook-cell-L2-result-output")
            && item.text.as_deref() == Some("Example cell output")));
        assert!(elements.iter().any(|item| item.key.as_deref()
            == Some("canvas-runbook-cell-L4-result-error")
            && item.text.as_deref() == Some("Example cell failure")));
        assert!(elements.iter().any(|item| item.key.as_deref()
            == Some("canvas-runbook-cell-L2-exit-code")
            && item.text.as_deref() == Some("Exit Code: 0")));
        for (key, label) in [
            ("canvas-runbook-cell-L1-status", "Untouched"),
            ("canvas-runbook-cell-L3-status", "Prepared"),
        ] {
            assert!(runtime.elements().into_iter().any(|element| {
                element.key.as_deref() == Some(key) && element.label.as_deref() == Some(label)
            }));
        }
        for (key, label) in [
            ("canvas-runbook-cell-L2-status", "Succeeded "),
            ("canvas-runbook-cell-L4-status", "Failed "),
        ] {
            assert!(runtime.elements().into_iter().any(|element| {
                element.key.as_deref() == Some(key)
                    && element
                        .label
                        .as_deref()
                        .is_some_and(|value| value.starts_with(label))
            }));
        }
        let elements = runtime.elements();
        let header = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-cell-L2-header"))
            .unwrap();
        let number = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-cell-L2-number"))
            .unwrap();
        let actions = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-cell-L2-actions"))
            .unwrap();
        assert!((header.rect[0] + header.rect[2] - actions.rect[0] - actions.rect[2]).abs() < 3.0);
        assert!(
            (header.rect[0] + header.rect[2] / 2.0 - number.rect[0] - number.rect[2] / 2.0).abs()
                < 3.0
        );
        let (x, y) = runtime.find("canvas-runbook-cell-L2-name-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("canvas-runbook-name-menu").is_some());
        assert!(runtime.find("canvas-runbook-name-input").is_some());
        runtime.update(|state, _| state.canvas_runbook.name_edit = None);
        runtime.frame(0.0);
        let (x, y) = runtime.find("canvas-runbook-cell-L2-language").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        runtime.frame(0.3);
        assert_eq!(
            runtime.state.canvas_runbook.language_menu_cell.as_deref(),
            Some("L2")
        );
        assert!(runtime.find("canvas-runbook-language-menu").is_some());
        assert!(runtime.find("canvas-runbook-language-python").is_some());
        runtime.set_viewport((700.0, 800.0), 1.0);
        runtime.frame(0.6);
        let elements = runtime.elements();
        let header = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-cell-L2-header"))
            .unwrap();
        let number = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-cell-L2-number"))
            .unwrap();
        let header_center = header.rect[0] + header.rect[2] / 2.0;
        let number_center = number.rect[0] + number.rect[2] / 2.0;
        assert!((header_center - number_center).abs() < 3.0);
        runtime.update(|state, _| {
            state.canvas_runbook.selected.as_mut().unwrap().status = "running".to_owned();
            state
                .canvas_runbook
                .selected
                .as_mut()
                .unwrap()
                .current_cell_number = 2;
        });
        runtime.frame(0.7);
        assert!(runtime.find("canvas-runbook-cell-L2-spinner").is_some());
        assert!(runtime.find("canvas-runbook-cell-L3-spinner").is_none());
        assert!(runtime.elements().into_iter().any(|item| {
            item.key.as_deref() == Some("canvas-runbook-cell-L2-status")
                && item.label.as_deref() == Some("Running")
        }));
        runtime.update(|state, _| state.canvas_runbook.language_menu_cell = None);
        runtime.frame(0.0);
        runtime.set_viewport((1100.0, 450.0), 1.0);
        runtime.frame(0.8);
        runtime.frame(0.0);
        let y_of = |runtime: &Runtime<State>, key: &str| {
            runtime
                .elements()
                .into_iter()
                .find(|item| item.key.as_deref() == Some(key))
                .unwrap()
                .rect[1]
        };
        let strip_y = y_of(&runtime, "canvas-runbook-status-strip");
        let tabs_y = y_of(&runtime, "canvas-tab-bar");
        let purpose_y = y_of(&runtime, "canvas-runbook-purpose");
        let elements = runtime.elements();
        let scroll_height = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-scroll"))
            .unwrap()
            .rect[3];
        let body_height = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("canvas-runbook-body"))
            .unwrap()
            .rect[3];
        assert!(body_height > scroll_height);
        let (scroll_rect, _) = runtime.presented("canvas-runbook-scroll").unwrap();
        let (bar_rect, _) = runtime.presented("canvas-runbook-scrollbar").unwrap();
        let (strip_rect, _) = runtime.presented("canvas-runbook-status-strip").unwrap();
        let (runbook_rect, _) = runtime.presented("canvas-runbook").unwrap();
        let (dash_rect, _) = runtime.presented("canvas-runbook-status-dash-L1").unwrap();
        assert!((bar_rect[1] - runbook_rect[1]).abs() < 1.0);
        assert!((bar_rect[3] - runbook_rect[3]).abs() < 1.0);
        assert!((bar_rect[0] + bar_rect[2] - runbook_rect[0] - runbook_rect[2]).abs() < 1.0);
        assert!(scroll_rect[0] + scroll_rect[2] <= strip_rect[0] + 1.0);
        assert!(dash_rect[0] + dash_rect[2] < bar_rect[0]);
        assert!(runtime.state.canvas_scroll.metrics().1 > 0.0);
        let (x, y) = runtime.find("canvas-runbook-scroll").unwrap();
        assert!(x < 1100.0);
        runtime.wheel_event(WheelEvent::new(0.0, -120.0).at(x, y));
        for _ in 0..5 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(y_of(&runtime, "canvas-runbook-purpose") < purpose_y);
        assert!((strip_y - y_of(&runtime, "canvas-runbook-status-strip")).abs() < 1.0);
        assert!((tabs_y - y_of(&runtime, "canvas-tab-bar")).abs() < 1.0);
        let offset = runtime.state.canvas_scroll.position().offset[1];
        let (down_rect, _) = runtime.presented("canvas-runbook-scroll-down").unwrap();
        let down_x = down_rect[0] + down_rect[2] / 2.0;
        let down_y = down_rect[1] + down_rect[3] / 2.0;
        runtime.pointer_down(down_x, down_y);
        runtime.pointer_up(down_x, down_y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.canvas_scroll.position().offset[1] > offset);
    }

    #[test]
    fn session_usage_rows_hover_left_popouts_with_selectable_work_snapshots() {
        use beale_contracts::v1::{SessionTokenUsage, SessionUsageSnapshot};
        let detail = SessionDetail {
            scoped_review_rules: Vec::new(),
            pacing_warnings: Vec::new(),
            swarm_overview_json: String::new(),
            total_duration_ms: 600_000,
            token_usage: Some(SessionTokenUsage {
                input_tokens: 123_456,
                output_tokens: 7_890,
                measured_calls: 3,
                total_calls: 4,
                cache_read_tokens: 67_890,
                cache_input_tokens: 100_000,
                cache_measured_calls: 2,
            }),
            usage_snapshots: vec![
                SessionUsageSnapshot {
                    work_duration_ms: 0,
                    ..Default::default()
                },
                SessionUsageSnapshot {
                    work_duration_ms: 300_000,
                    input_tokens: 50_000,
                    output_tokens: 2_000,
                    cache_read_tokens: 20_000,
                    cache_input_tokens: 40_000,
                    measured_calls: 1,
                    total_calls: 1,
                    cache_measured_calls: 1,
                    ..Default::default()
                },
                SessionUsageSnapshot {
                    work_duration_ms: 600_000,
                    input_tokens: 123_456,
                    output_tokens: 7_890,
                    cache_read_tokens: 67_890,
                    cache_input_tokens: 100_000,
                    measured_calls: 3,
                    total_calls: 4,
                    cache_measured_calls: 2,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::NewResearch,
                active_session: Some(detail),
                session_sidenav_visible: true,
                ..State::default()
            },
            view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("session-sidenav-token-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.3);
        assert_eq!(
            runtime.state.session_usage_menu,
            Some(session_sidenav::UsageMenu::Tokens)
        );
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.session_usage_menu,
            Some(session_sidenav::UsageMenu::Tokens)
        );
        assert!(runtime.find("session-usage-token-chart").is_some());
        let (popup, _) = runtime.presented("session-usage-popup").unwrap();
        let (card, _) = runtime.presented("session-sidenav").unwrap();
        assert!(
            popup[0] + popup[2] <= card[0],
            "popup={popup:?}, card={card:?}"
        );
        let (x, y) = runtime.find("session-usage-previous").unwrap();
        assert!(runtime.contains("session-usage-previous", x, y));
        runtime.pointer_move(x, y);
        runtime.frame(0.01);
        assert!(runtime.state.session_usage_popup_hovered);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.session_usage_snapshot_index, 1);
        assert!(runtime.elements().into_iter().any(|element| {
            element.key.as_deref() == Some("session-usage-selected-work")
                && element.text.as_deref() == Some("5:00 work")
        }));
        let (x, y) = runtime.find("session-usage-popup-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("session-usage-popup").is_none());
        let (x, y) = runtime.find("session-sidenav-cache-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.6);
        assert!(runtime.find("session-usage-cache-rate-chart").is_some());
        assert!(runtime.find("session-usage-cache-tokens-chart").is_some());
        let (x, y) = runtime.find("session-sidenav-token-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.01);
        assert!(runtime.find("session-usage-token-chart").is_some());
        let (x, y) = runtime.find("session-sidenav-cache-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.01);
        assert!(runtime.find("session-usage-cache-rate-chart").is_some());
        runtime.pointer_move(500.0, 700.0);
        runtime.frame(0.3);
        assert!(runtime.state.session_usage_menu.is_none());
        let (x, y) = runtime.find("session-sidenav-cache-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.3);
        assert_eq!(
            runtime.state.session_usage_menu,
            Some(session_sidenav::UsageMenu::Cache)
        );
        let (x, y) = runtime.find("header-canvas-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.canvas_open);
        assert!(runtime.state.session_usage_menu.is_none());
        assert!(runtime.find("session-usage-popup").is_none());
    }

    #[test]
    fn canvas_stays_open_across_views_and_preserves_main_width() {
        let mut runtime =
            Runtime::new(State::default(), view, (1400.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(!runtime.state.canvas_open);
        assert!(runtime.find("canvas").is_none());
        let (toggle, _) = runtime.presented("header-canvas-toggle").unwrap();
        if cfg!(target_os = "windows") {
            let (minimize, _) = runtime.presented("header-minimize").unwrap();
            assert!(toggle[0] + toggle[2] <= minimize[0]);
        }
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        };
        click(&mut runtime, "header-canvas-toggle");
        runtime.frame(0.0);
        assert!(runtime.state.canvas_open);
        let (canvas, _) = runtime.presented("canvas").unwrap();
        assert!((canvas[2] - 700.0).abs() < 2.0);
        click(&mut runtime, "nav-home");
        assert_eq!(runtime.state.primary_view, PrimaryView::Home);
        assert!(runtime.find("canvas").is_some());
        click(&mut runtime, "nav-settings");
        click(&mut runtime, "extensions-features");
        assert_eq!(runtime.state.primary_view, PrimaryView::Extensions);
        assert!(runtime.find("canvas").is_some());
        click(&mut runtime, "header-canvas-toggle");
        assert!(!runtime.state.canvas_open);
        assert!(runtime.find("canvas").is_none());

        let mut narrow = Runtime::new(
            State {
                canvas_open: true,
                // The operator kept the sidenav open after the window narrowed.
                window_narrow: true,
                ..State::default()
            },
            view,
            (840.0, 720.0),
            Env::new(true, 1.0),
        );
        narrow.frame(0.0);
        narrow.frame(0.0);
        assert!(narrow.presented("content-surface").is_none());
        let (canvas, _) = narrow.presented("canvas").unwrap();
        assert!(canvas[2] >= 500.0);
        assert!(canvas[0] + canvas[2] <= 834.0);
        click(&mut narrow, "header-canvas-toggle");
        assert!(narrow.presented("content-surface").is_some());
    }

    #[test]
    fn workspace_navigation_and_provider_actions_fit_small_windows() {
        for (scene, keys) in [
            (
                "findings",
                ["workspace-view-tabs", "workspace-tab-identity"],
            ),
            (
                "custom",
                [
                    "custom-provider-example-provider",
                    "custom-provider-remove-example-provider",
                ],
            ),
        ] {
            let mut runtime = Runtime::new(
                visual_preview::fixture(scene),
                view,
                (840.0, 600.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            for key in keys {
                let (bounds, _) = runtime.presented(key).unwrap();
                assert!(bounds[0] + bounds[2] <= 834.0, "{key}: {bounds:?}");
            }
        }
    }

    #[test]
    fn tall_editors_keep_their_title_and_actions_inside_small_windows() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            let mut state = visual_preview::fixture("surface-add");
            state.appearance.theme = theme;
            let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            for key in [
                "saved-workspace-surface-dialog",
                "saved-workspace-surface-dialog-close",
                "saved-workspace-add-surface",
            ] {
                let (bounds, _) = runtime.presented(key).unwrap();
                assert!(bounds[0] >= 16.0 && bounds[1] >= 16.0, "{key}: {bounds:?}");
                assert!(
                    bounds[0] + bounds[2] <= 824.0 && bounds[1] + bounds[3] <= 584.0,
                    "{key}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn canvas_preserves_new_research_right_inset() {
        let workspace_id = uuid::Uuid::from_u128(31).to_string();
        let state = State {
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.clone(),
                name: "Example Research Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            new_research_workspace_id: Some(workspace_id),
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1470.0, 1000.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let click = |runtime: &mut Runtime<State>, key: &str| {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
        };
        click(&mut runtime, "header-canvas-toggle");
        click(&mut runtime, "nav-home");
        runtime.state.start_new_research();
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        let (surface, _) = runtime.presented("settings-surface").unwrap();
        let (main, _) = runtime.presented("content-surface").unwrap();
        let (canvas, _) = runtime.presented("canvas").unwrap();
        assert!(surface[0] + surface[2] <= 1464.0, "surface={surface:?}");
        assert!(
            canvas[0] + canvas[2] <= surface[0] + surface[2],
            "canvas={canvas:?} surface={surface:?}"
        );
        assert!(
            main[0] + main[2] <= canvas[0],
            "main={main:?} canvas={canvas:?}"
        );
    }

    #[test]
    fn navigation_tooltips_follow_their_icons() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.help_delay = 0.05;
        runtime.frame(0.0);
        for (key, label) in [
            ("header-sidebar-toggle", "Hide Sidebar"),
            ("header-back", "Back"),
            ("header-forward", "Forward"),
        ] {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.0);
            runtime.frame(0.1);
            let (actual, tip) = runtime.help_tooltip().unwrap();
            let (button, _) = runtime.presented(key).unwrap();
            assert_eq!(actual, label);
            assert!(tip[1] >= button[1] + button[3]);
        }
        for key in ["nav-home", "nav-hive"] {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.4);
            let (button, _) = runtime.presented(key).unwrap();
            let (tooltip, _) = runtime.presented("rail-tooltip").unwrap();
            assert!(tooltip[0] >= button[0] + button[2]);
            assert!(runtime.find("sidenav-flyout").is_none());
            runtime.pointer_move(500.0, 500.0);
            runtime.frame(0.0);
            assert!(runtime.find("rail-tooltip").is_none());
        }
    }

    #[test]
    fn collapsed_rail_hover_shows_the_matching_sidenav_without_moving_content() {
        let state = State {
            primary_view: PrimaryView::Home,
            sidenav_visible: false,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.on_key = Some(selection_menu_key);
        runtime.frame(0.0);
        let (content, _) = runtime.presented("content-surface").unwrap();
        for (icon, row) in [
            ("nav-home", "home-new-research"),
            ("nav-automations", "automations-schedule-job"),
            ("nav-tracking", "tracking-tokens-nav"),
            ("nav-hive", "fleet-app-servers"),
            ("nav-settings", "settings-appearance"),
            ("nav-settings", "extensions-features"),
        ] {
            let (x, y) = runtime.find(icon).unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(1.0 / 60.0);
            let (flyout, _) = runtime.presented("sidenav-flyout").unwrap();
            assert_eq!(&flyout[..2], &content[..2]);
            assert_eq!(flyout[2], SIDENAV_DEFAULT_WIDTH);
            assert!(runtime.find("navigation-rail-divider").is_none());
            assert!(runtime.find(row).is_some());
            assert!(runtime.find("rail-tooltip").is_none());
            assert_eq!(runtime.presented("content-surface").unwrap().0, content);
            assert_eq!(runtime.state.primary_view, PrimaryView::Home);
            assert!(runtime.state.view_history.back.is_empty());
        }

        let (x, y) = runtime.find("settings-appearance").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(
            runtime.find("sidenav-flyout").is_some(),
            "pointer at ({x}, {y})"
        );
        runtime.pointer_move(700.0, 500.0);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.find("sidenav-flyout").is_none());
        assert!(runtime.find("navigation-rail-divider").is_some());

        let (x, y) = runtime.find("nav-settings").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.4);
        assert!(runtime.find("sidenav-flyout").is_none());
        assert!(runtime.find("navigation-rail-divider").is_some());
        runtime.pointer_move(700.0, 500.0);
        runtime.frame(0.4);
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        let (x, y) = runtime.find("settings-appearance").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Settings);
        assert_eq!(runtime.state.settings_section, SettingsSection::Appearance);
        assert_eq!(runtime.state.view_history.back, [ViewLocation::Home]);
        assert!(!runtime.state.sidenav_visible);
        assert!(runtime.find("sidenav-flyout").is_none());
    }

    #[test]
    fn collapsed_fleet_sidenav_stays_open_for_navigation_and_dismisses_on_leave() {
        let state = State {
            primary_view: PrimaryView::Home,
            sidenav_visible: false,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (icon_x, icon_y) = runtime.find("nav-hive").unwrap();
        runtime.pointer_move(icon_x, icon_y);
        runtime.frame(1.0 / 60.0);
        let (x, y) = runtime.find("fleet-virtual-machines").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.find("sidenav-flyout").is_some());
        runtime.pointer_move(700.0, 500.0);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.find("sidenav-flyout").is_none());

        runtime.pointer_move(icon_x, icon_y);
        runtime.frame(1.0 / 60.0);
        let (x, y) = runtime.find("fleet-virtual-machines").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Fleet);
        assert_eq!(
            runtime.state.fleet_section,
            fleet_view::FleetSection::VirtualMachines
        );
        assert_eq!(runtime.state.view_history.back, [ViewLocation::Home]);
        assert!(!runtime.state.sidenav_visible);
        assert!(runtime.find("sidenav-flyout").is_none());
    }

    #[test]
    fn collapsed_home_and_automations_sidenavs_keep_their_actions() {
        let mut state = visual_preview::fixture("automations");
        state.primary_view = PrimaryView::Settings;
        state.sidenav_visible = false;
        state.automations.selected_id = None;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("nav-home").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        let (x, y) = runtime.find("home-collection-control").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.4);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.home_collection,
            home_sidebar::HomeCollection::Tasks
        );
        assert_eq!(runtime.state.primary_view, PrimaryView::Settings);
        assert!(runtime.find("sidenav-flyout").is_some());

        let (x, y) = runtime.find("nav-automations").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        let (x, y) = runtime.find("automations-list-control").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::AutomationList)
        );
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.automations.list,
            automations_view::AutomationList::Past
        );
        assert!(runtime.find("automation-job-future-example-job").is_none());
        assert!(runtime.find("sidenav-flyout").is_some());

        let (x, y) = runtime.find("automations-list-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.automations.list,
            automations_view::AutomationList::Future
        );
        let (x, y) = runtime.find("automation-job-future-example-job").unwrap();
        runtime.pointer_move(x, y);
        for _ in 0..24 {
            runtime.frame(1.0 / 60.0);
        }
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Automations);
        assert_eq!(
            runtime.state.automations.selected_id.as_deref(),
            Some("example-job")
        );
        assert!(!runtime.state.sidenav_visible);
        assert!(runtime.find("sidenav-flyout").is_none());
    }

    #[test]
    fn subscription_circles_anchor_to_rail_bottom_and_show_details() {
        let state = State {
            provider_usage: [
                Some(beale_contracts::v1::ProviderUsageSnapshot {
                    provider: ProviderId::Openai as i32,
                    checked_at_unix: 2_000_000_000,
                    windows: vec![
                        beale_contracts::v1::ProviderUsageWindow {
                            id: "primary".into(),
                            label: "Session Limit".into(),
                            used_percent: 25,
                            resets_at_unix: 2_000_001_000,
                        },
                        beale_contracts::v1::ProviderUsageWindow {
                            id: "secondary".into(),
                            label: "Weekly Limit".into(),
                            used_percent: 40,
                            resets_at_unix: 2_000_002_000,
                        },
                    ],
                }),
                None,
            ],
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (circle, _) = runtime.presented("usage-openai").unwrap();
        let (settings, _) = runtime.presented("nav-settings").unwrap();
        assert!(circle[1] > settings[1] + 200.0);
        assert!(circle[1] + circle[3] <= 720.0);
        let (x, y) = runtime.find("usage-openai").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        assert!(runtime.presented("usage-tooltip").is_some());
        assert!(runtime.presented("usage-xai").is_none());
    }

    #[test]
    fn subscription_circles_open_their_provider_settings() {
        for (provider, circle_key) in [
            (Provider::OpenAi, "usage-openai"),
            (Provider::Xai, "usage-xai"),
        ] {
            let mut usage = [None, None];
            usage[provider.index()] = Some(beale_contracts::v1::ProviderUsageSnapshot {
                provider: provider.id() as i32,
                windows: vec![beale_contracts::v1::ProviderUsageWindow {
                    label: "Weekly Limit".to_owned(),
                    used_percent: 25,
                    ..Default::default()
                }],
                ..Default::default()
            });
            let state = State {
                primary_view: PrimaryView::Home,
                provider_usage: usage,
                ..State::default()
            };
            let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (x, y) = runtime.find(circle_key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert_eq!(runtime.state.primary_view, PrimaryView::Settings);
            assert_eq!(runtime.state.settings_section, SettingsSection::Providers);
            assert_eq!(runtime.state.selected, provider);
            assert!(
                runtime
                    .find(&format!("provider-{}", provider.key()))
                    .is_some()
            );
            assert_eq!(
                runtime.state.view_history.back.last(),
                Some(&ViewLocation::Home)
            );

            let (x, y) = runtime.find("header-back").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert_eq!(runtime.state.primary_view, PrimaryView::Home);
        }
    }

    #[test]
    fn workspace_row_new_research_opens_a_draft_for_that_workspace() {
        let workspace_id = "00000000-0000-4000-8000-000000000003";
        let state = State {
            primary_view: PrimaryView::Home,
            workspaces: vec![WorkspaceSummary {
                logo_rgba: Vec::new(),
                id: workspace_id.to_owned(),
                name: "Example Workspace".to_owned(),
                directory: "example-directory".to_owned(),
            }],
            workspace_list_loaded: true,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (workspace_row, _) = runtime
            .presented(&format!("home-workspace-{workspace_id}"))
            .unwrap();
        let action_key = format!("home-new-research-{workspace_id}");
        let (action, _) = runtime.presented(&action_key).unwrap();
        assert!(action[0] + action[2] <= workspace_row[0] + workspace_row[2]);
        let (x, y) = runtime.find(&action_key).unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(workspace_id)
        );
        assert!(runtime.state.workspace_id.is_none());
    }

    #[test]
    fn header_toggles_navigation_without_application_menus() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for key in ["menu-file", "menu-view", "menu-window", "header-popup"] {
            assert!(runtime.find(key).is_none(), "{key} is removed");
        }
        let (x, y) = runtime.find("header-sidebar-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.sidenav_visible);
        assert!(runtime.find("settings-sidenav").is_none());
        assert!(runtime.find("header-view-tab").is_some());
        assert!(runtime.find("header-divider").is_none());
        if cfg!(target_os = "windows") {
            assert!(runtime.find("header-close").is_some());
        }
    }

    #[test]
    fn navigation_shell_wraps_header_rail_and_sidenav() {
        let state = State {
            primary_view: PrimaryView::Home,
            ..State::default()
        };
        let shell_color = state.appearance.style().color(CONTENT_SURFACE_COLOR);
        let border_color = state.appearance.style().color(NAVIGATION_DIVIDER_COLOR);
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        #[cfg(target_os = "macos")]
        show_macos_controls(&mut runtime);
        runtime.frame(0.0);
        let (app, _) = runtime.presented("app-surface").unwrap();
        let (shell, _) = runtime.presented("navigation-shell").unwrap();
        let (rail, _) = runtime.presented("navigation").unwrap();
        let (sidenav_border, _) = runtime.presented("navigation-sidenav-border").unwrap();
        let (inverse_corner, _) = runtime
            .presented("navigation-sidenav-inverse-corner")
            .unwrap();
        let (sidenav, _) = runtime.presented("home-sidenav").unwrap();
        let (content, _) = runtime.presented("content-surface").unwrap();
        let (toggle, _) = runtime.presented("header-sidebar-toggle").unwrap();
        let (toggle_icon, _) = runtime.presented("header-sidebar-toggle-icon").unwrap();
        let (back, _) = runtime.presented("header-back").unwrap();
        let (forward, _) = runtime.presented("header-forward").unwrap();
        assert_eq!(shell[0], app[0] + NAVIGATION_SHELL_INSET);
        assert_eq!(shell[1], app[1] + NAVIGATION_SHELL_INSET);
        assert_eq!(shell[3], app[3] - NAVIGATION_SHELL_INSET * 2.0);
        assert_eq!(shell[2], NAVIGATION_RAIL_WIDTH + SIDENAV_DEFAULT_WIDTH);
        assert_eq!(rail[0], shell[0]);
        assert_eq!(rail[2], NAVIGATION_RAIL_WIDTH);
        assert_eq!(sidenav_border[0], rail[0] + rail[2]);
        assert_eq!(sidenav_border[1], content[1]);
        assert!(sidenav_border[1] > shell[1]);
        assert_eq!(sidenav_border[2], sidenav[2]);
        assert_eq!(
            sidenav_border[1] + sidenav_border[3],
            shell[1] + shell[3] - SIDENAV_BOTTOM_GAP
        );
        assert_eq!(sidenav, sidenav_border);
        assert_eq!(content[0], sidenav[0] + sidenav[2]);
        assert_eq!(content[0], shell[0] + shell[2]);
        assert_eq!(inverse_corner[0], content[0]);
        assert_eq!(inverse_corner[1] + inverse_corner[3], content[1]);
        assert_eq!(inverse_corner[2], SIDENAV_CORNER_RADIUS);
        assert_eq!(inverse_corner[3], SIDENAV_CORNER_RADIUS);
        if cfg!(target_os = "macos") {
            assert!(toggle[0] + toggle[2] <= back[0]);
            let title = runtime.presented("header-sidenav-title").unwrap().0;
            let label = runtime
                .elements()
                .into_iter()
                .find(|item| item.text.as_deref() == Some("New Research"))
                .unwrap();
            assert_eq!(title[0], label.rect[0]);
        } else {
            assert_eq!(toggle[0] + toggle[2] * 0.5, rail[0] + rail[2] * 0.5);
        }
        assert!(toggle[1] > shell[1]);
        assert_eq!(
            toggle_icon[1] + toggle_icon[3] * 0.5,
            toggle[1] + toggle[3] * 0.5 - 1.0
        );
        assert!(back[0] >= sidenav[0]);
        assert_eq!(forward[0] + forward[2], sidenav[0] + sidenav[2] - 8.0);
        assert_eq!(back[1], forward[1]);
        let elements = runtime.elements();
        let shell_element = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("navigation-shell"))
            .unwrap();
        assert_eq!(shell_element.fill, shell_color);
        assert_eq!(shell_element.radius, 18.0);
        let content_element = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("content-surface"))
            .unwrap();
        assert_eq!(content_element.fill, shell_color);
        let sidenav_border_element = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("navigation-sidenav-border"))
            .unwrap();
        assert_eq!(sidenav_border_element.fill, Color::TRANSPARENT);
        assert_eq!(sidenav_border_element.radius, SIDENAV_CORNER_RADIUS);
        assert!(sidenav_border_element.inert);
        assert!(runtime.find("navigation-rail-divider").is_none());
        assert!(runtime.find("navigation-header-shell").is_none());

        let mut collapsed = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                sidenav_visible: false,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        #[cfg(target_os = "macos")]
        show_macos_controls(&mut collapsed);
        collapsed.frame(0.0);
        let (shell, _) = collapsed.presented("navigation-shell").unwrap();
        let (rail, _) = collapsed.presented("navigation").unwrap();
        let (content, _) = collapsed.presented("content-surface").unwrap();
        let (inverse_corner, _) = collapsed
            .presented("navigation-sidenav-inverse-corner")
            .unwrap();
        let (toggle, _) = collapsed.presented("header-sidebar-toggle").unwrap();
        assert_eq!(shell[2], NAVIGATION_RAIL_WIDTH);
        assert_eq!(rail[0], shell[0]);
        assert_eq!(rail[2], shell[2]);
        if cfg!(target_os = "macos") {
            assert_eq!(content[0], NAVIGATION_SHELL_INSET + NAVIGATION_RAIL_WIDTH);
            assert_eq!(
                collapsed.presented("navigation-header-shell").unwrap().0,
                [
                    NAVIGATION_SHELL_INSET,
                    NAVIGATION_SHELL_INSET,
                    NAVIGATION_RAIL_WIDTH + SIDENAV_DEFAULT_WIDTH,
                    NAVIGATION_HEADER_HEIGHT - NAVIGATION_SHELL_INSET,
                ]
            );
            assert_eq!(
                toggle[0],
                runtime.presented("header-sidebar-toggle").unwrap().0[0]
            );
            assert_eq!(
                collapsed.presented("header-sidenav-title").unwrap().0,
                runtime.presented("header-sidenav-title").unwrap().0
            );
            assert_eq!(collapsed.presented("header-back").unwrap().0, back);
            assert_eq!(collapsed.presented("header-forward").unwrap().0, forward);
            assert_eq!(
                collapsed.presented("header-leading").unwrap().0,
                runtime.presented("header-leading").unwrap().0
            );
        } else {
            assert!(collapsed.find("navigation-header-shell").is_none());
            assert_eq!(toggle[0] + toggle[2] * 0.5, rail[0] + rail[2] * 0.5);
        }
        assert_eq!(content[0], shell[0] + shell[2]);
        if cfg!(target_os = "macos") {
            assert_eq!(
                inverse_corner[0],
                collapsed.presented("header-title").unwrap().0[0]
            );
        } else {
            assert_eq!(inverse_corner[0], content[0]);
        }
        assert_eq!(inverse_corner[1] + inverse_corner[3], content[1]);
        let divider = collapsed
            .elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some("navigation-rail-divider"))
            .unwrap();
        assert_eq!(
            divider.rect,
            [
                content[0] - 1.0,
                content[1] + COLLAPSED_DIVIDER_TOP_GAP,
                1.0,
                content[3] - COLLAPSED_DIVIDER_TOP_GAP - COLLAPSED_DIVIDER_BOTTOM_GAP,
            ]
        );
        assert_eq!(divider.fill, border_color);
        assert!(divider.inert);
        assert!(collapsed.find("home-sidenav").is_none());
        assert!(collapsed.find("navigation-sidenav-border").is_none());
        if !cfg!(target_os = "macos") {
            assert!(collapsed.find("header-sidenav-title").is_none());
            assert!(collapsed.find("header-back").is_none());
            assert!(collapsed.find("header-forward").is_none());
        }

        let mut wide = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                sidenav_width: SIDENAV_MAX_WIDTH,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        wide.frame(0.0);
        let (shell, _) = wide.presented("navigation-shell").unwrap();
        let (sidenav_border, _) = wide.presented("navigation-sidenav-border").unwrap();
        assert_eq!(shell[2], NAVIGATION_RAIL_WIDTH + SIDENAV_MAX_WIDTH);
        assert_eq!(sidenav_border[2], SIDENAV_MAX_WIDTH);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn hidden_macos_controls_use_the_compact_header_and_rail() {
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        show_macos_controls(&mut runtime);
        runtime.frame(0.0);
        let (windowed_title, _) = runtime.presented("header-sidenav-title").unwrap();
        let (windowed_toggle, _) = runtime.presented("header-sidebar-toggle").unwrap();
        assert!(windowed_toggle[0] > windowed_title[0]);
        let title_center = windowed_title[1] + windowed_title[3] * 0.5;
        let control_center = MACOS_TRAFFIC_LIGHT_ORIGIN.1 + rune::Chrome::TRAFFIC_LIGHT * 0.5;
        assert!((title_center - control_center).abs() < 0.5);

        runtime.set_titlebar_inset(0.0);
        runtime.frame(1.0);
        runtime.frame(2.0);
        let (title, _) = runtime.presented("header-sidenav-title").unwrap();
        let (toggle, _) = runtime.presented("header-sidebar-toggle").unwrap();
        assert!(
            toggle[0] + toggle[2] <= title[0],
            "toggle={toggle:?} title={title:?}"
        );

        let (x, y) = runtime.find("header-sidebar-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(3.0);
        assert!(!runtime.state.sidenav_visible);
        let (rail, _) = runtime.presented("navigation").unwrap();
        let (shell, _) = runtime.presented("navigation-shell").unwrap();
        let (title_area, _) = runtime.presented("header-title").unwrap();
        assert_eq!(rail[2], NAVIGATION_RAIL_WIDTH);
        assert_eq!(shell[2], NAVIGATION_RAIL_WIDTH);
        assert_eq!(
            title_area[0],
            NAVIGATION_SHELL_INSET + NAVIGATION_RAIL_WIDTH
        );
        assert!(runtime.find("header-sidenav-title").is_none());
        assert!(runtime.find("header-back").is_none());
        assert!(runtime.find("header-forward").is_none());
        assert!(runtime.find("navigation-header-shell").is_none());

        show_macos_controls(&mut runtime);
        runtime.frame(4.0);
        runtime.frame(5.0);
        assert!(runtime.find("header-sidenav-title").is_some());
        assert!(runtime.find("header-back").is_some());
        assert!(runtime.find("navigation-header-shell").is_some());
        assert_eq!(
            runtime.presented("navigation").unwrap().0[2],
            NAVIGATION_RAIL_WIDTH
        );
    }

    #[test]
    fn active_sidenav_rows_use_the_theme_text_color_for_labels_and_icons() {
        for theme in AppearanceTheme::ALL {
            for (scene, key, has_icon) in [
                ("typography", "settings-appearance", true),
                ("features", "extensions-features", true),
                ("fleet", "fleet-app-servers", true),
                ("tracking", "tracking-tokens-nav", true),
                ("automations", "automation-job-future-example-job", true),
                (
                    "session",
                    "home-session-10000000-0000-4000-8000-000000000001",
                    false,
                ),
                (
                    "workspace",
                    "home-workspace-open-00000000-0000-4000-8000-000000000001",
                    true,
                ),
            ] {
                let mut state = visual_preview::fixture(scene);
                state.appearance.theme = theme;
                let expected = state.appearance.style().color("#f2f2f2");
                let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                let elements = runtime.elements();
                let row = elements
                    .iter()
                    .find(|element| element.key.as_deref() == Some(key))
                    .unwrap();
                let row_path = format!("{}/", row.path);
                let label = elements
                    .iter()
                    .find(|element| element.path.starts_with(&row_path) && element.text.is_some())
                    .unwrap();
                assert_eq!(label.text_color, Some(expected), "{theme:?} {scene}");
                if has_icon {
                    let icon = elements
                        .iter()
                        .find(|element| {
                            element.path.starts_with(&row_path) && element.role == "icon"
                        })
                        .unwrap();
                    assert_eq!(icon.text_color, label.text_color, "{theme:?} {scene} icon");
                }
            }
        }
    }

    #[test]
    fn sidenav_titles_live_in_the_header_above_each_view() {
        for (primary_view, label, sidenav_key, first_row_key) in [
            (
                PrimaryView::Home,
                "Beale",
                "home-sidenav",
                "home-new-research",
            ),
            (
                PrimaryView::Settings,
                "Settings",
                "settings-sidenav",
                "settings-safety",
            ),
            (
                PrimaryView::Extensions,
                "Settings",
                "settings-sidenav",
                "settings-safety",
            ),
            (
                PrimaryView::Fleet,
                "Hive",
                "fleet-sidenav",
                "fleet-app-servers",
            ),
            (
                PrimaryView::Automations,
                "Automations",
                "automations-sidenav",
                "automations-schedule-job",
            ),
            (
                PrimaryView::Tracking,
                "Tracking",
                "tracking-sidenav",
                "tracking-tokens-nav",
            ),
        ] {
            let mut runtime = Runtime::new(
                State {
                    primary_view,
                    ..State::default()
                },
                view,
                (1040.0, 720.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let title = runtime
                .elements()
                .into_iter()
                .find(|item| item.key.as_deref() == Some("header-sidenav-title"))
                .unwrap();
            let (sidenav, _) = runtime.presented(sidenav_key).unwrap();
            let (first_row, _) = runtime.presented(first_row_key).unwrap();
            assert_eq!(title.text.as_deref(), Some(label));
            assert!(title.rect[0] >= sidenav[0]);
            assert!(title.rect[1] + title.rect[3] <= sidenav[1]);
            assert_eq!(first_row[1], sidenav[1] + 10.0);
            assert!(runtime.find("settings-general-heading").is_none());
            assert!(runtime.find("settings-extensions-heading").is_none());
            assert_eq!(first_row[3], 32.0);
        }
    }

    #[test]
    fn header_titles_render_as_wide_tabs_without_close_controls() {
        for primary_view in [
            PrimaryView::Settings,
            PrimaryView::NewResearch,
            PrimaryView::WorkspaceCreation,
            PrimaryView::Workspace,
            PrimaryView::Extensions,
            PrimaryView::Fleet,
            PrimaryView::Automations,
            PrimaryView::Tracking,
        ] {
            let mut runtime = Runtime::new(
                State {
                    primary_view,
                    ..State::default()
                },
                view,
                (1040.0, 720.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let (title_area, _) = runtime.presented("header-title").unwrap();
            let (tab, _) = runtime.presented("header-view-tab").unwrap();
            assert_eq!(tab[3], 34.0, "{primary_view:?}: {tab:?}");
            assert!(tab[2] >= 160.0, "{primary_view:?}: {tab:?}");
            assert!(tab[2] > tab[3] * 3.0, "{primary_view:?}: {tab:?}");
            assert!(
                (tab[0] - title_area[0] - HEADER_TITLE_INSET).abs() < 1.0,
                "{primary_view:?}"
            );
            assert!(
                tab[0] + tab[2] <= title_area[0] + title_area[2],
                "{primary_view:?}: title={title_area:?} tab={tab:?}"
            );
            assert!(runtime.find("header-view-tab-close").is_none());
            assert!(runtime.find("header-divider").is_none());
        }

        let mut home = Runtime::new(
            State {
                primary_view: PrimaryView::Home,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        home.frame(0.0);
        assert!(home.find("header-view-tab").is_none());
        assert!(home.find("header-divider").is_none());
    }

    #[test]
    fn hive_icon_opens_from_upper_rail() {
        let state = State {
            primary_view: PrimaryView::Home,
            connection: ConnectionStatus::Connected { major: 2, minor: 0 },
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (hive, _) = runtime.presented("nav-hive").unwrap();
        let (settings, _) = runtime.presented("nav-settings").unwrap();
        assert!(hive[1] + hive[3] <= settings[1]);
        assert!(runtime.find("hive-issue-dot").is_none());
        assert!(runtime.find("fleet-status-ring").is_none());
        let (x, y) = runtime.find("nav-hive").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Fleet);
        assert!(runtime.find("fleet-app-servers").is_some());
        assert!(runtime.find("fleet-view-tabs").is_some());
        runtime.state.go_back();
        assert_eq!(runtime.state.primary_view, PrimaryView::Home);
    }

    #[test]
    fn hive_status_dot_marks_local_issues() {
        for (connection, expected) in [
            (ConnectionStatus::Connected { major: 2, minor: 0 }, None),
            (ConnectionStatus::Connecting, None),
            (ConnectionStatus::Offline, Some(PROVIDER_ERROR_COLOR)),
            (ConnectionStatus::Incompatible, Some(PROVIDER_ERROR_COLOR)),
            (ConnectionStatus::InvalidAddress, Some(PROVIDER_ERROR_COLOR)),
        ] {
            let state = State {
                connection,
                ..State::default()
            };
            assert_eq!(
                hive_issue(&state.connection, false, false).map(|(_, color)| color),
                expected
            );
            let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert_eq!(runtime.find("hive-issue-dot").is_some(), expected.is_some());
            assert!(runtime.find("fleet-status-ring").is_none());
            if expected.is_some() {
                let (button, _) = runtime.presented("nav-hive").unwrap();
                let (dot, _) = runtime.presented("hive-issue-dot").unwrap();
                assert!(dot[0] > button[0] + button[2] / 2.0);
                assert!(dot[1] < button[1] + button[3] / 2.0);
            }
            let hive = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("nav-hive"))
                .unwrap();
            assert_eq!(
                hive.label.as_deref(),
                Some(if expected.is_some() {
                    "Hive · Local app server issue"
                } else {
                    "Hive"
                })
            );
        }
        assert_eq!(
            hive_issue(
                &ConnectionStatus::Connected { major: 2, minor: 0 },
                false,
                true
            ),
            Some(("Remote app server issue", PROVIDER_WARNING_COLOR))
        );
        assert_eq!(
            hive_issue(&ConnectionStatus::Offline, false, true),
            Some(("Local app server issue", PROVIDER_ERROR_COLOR))
        );
        assert_eq!(
            hive_issue(
                &ConnectionStatus::Connected { major: 2, minor: 0 },
                true,
                true
            ),
            Some(("Local app server issue", PROVIDER_ERROR_COLOR))
        );
    }

    #[test]
    fn fleet_add_menu_opens_the_manual_form() {
        let state = State {
            primary_view: PrimaryView::Fleet,
            ..State::default()
        };
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("fleet-add-server").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.selection_menu, Some(SelectionMenu::FleetAdd));
        let items = selection_menu_items(&runtime.state, SelectionMenu::FleetAdd);
        assert_eq!(items[0].label, "Manually Add");
        assert_eq!(items[1].label, "Tailscale Import");
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.fleet.connect_dialog_open);
        assert!(runtime.find("fleet-connect-dialog").is_some());
    }

    #[test]
    fn sidenav_edge_tracks_header_and_resizes_within_bounds() {
        fn aligned(runtime: &Runtime<State>) {
            let (sidenav, _) = runtime.presented("settings-sidenav").unwrap();
            let (title_area, _) = runtime.presented("header-title").unwrap();
            assert!((sidenav[0] + sidenav[2] - title_area[0]).abs() < 1.0);
        }

        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        #[cfg(target_os = "macos")]
        show_macos_controls(&mut runtime);
        runtime.frame(0.0);
        aligned(&runtime);
        let (x, y) = runtime.find("settings-sidenav-resize").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_move(x + 60.0, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.sidenav_width, SIDENAV_DEFAULT_WIDTH + 60.0);
        aligned(&runtime);
        runtime.pointer_move(x + 300.0, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.sidenav_width, SIDENAV_MAX_WIDTH);
        aligned(&runtime);
        runtime.pointer_move(x - 300.0, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.sidenav_width, SIDENAV_MIN_WIDTH);
        aligned(&runtime);
        runtime.pointer_up(x - 300.0, y);
        runtime.frame(0.0);
        let (expanded_title_area, _) = runtime.presented("header-title").unwrap();

        let (x, y) = runtime.find("header-sidebar-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0);
        let (title_area, _) = runtime.presented("header-title").unwrap();
        let (shell, _) = runtime.presented("navigation-shell").unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(title_area[0], expanded_title_area[0]);
            assert!(runtime.find("header-back").is_some());
            assert!(runtime.find("header-forward").is_some());
        } else {
            assert!(
                (title_area[0] - shell[0] - shell[2]).abs() < 1.0,
                "shell={shell:?}, title={title_area:?}"
            );
            assert!(runtime.find("header-back").is_none());
            assert!(runtime.find("header-forward").is_none());
        }
        assert!(runtime.find("settings-sidenav-resize").is_none());

        let (x, y) = runtime.find("header-sidebar-toggle").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(runtime.state.sidenav_width, SIDENAV_MIN_WIDTH);
        aligned(&runtime);
    }

    #[test]
    fn settings_sidenav_switches_sections_and_returns_to_providers() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert_eq!(runtime.state.settings_section, SettingsSection::Safety);
        assert_eq!(runtime.state.settings_section.label(), "Safety");
        assert_eq!(
            runtime.state.settings_section.icon().name,
            "beale-shield-check"
        );
        assert!(runtime.find("settings-safety").is_some());
        let (x, y) = runtime.find("settings-providers").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("settings-profile").is_none());
        assert!(runtime.find("settings-prompt").is_none());
        assert!(runtime.find("settings-features").is_none());
        let (tabs, _) = runtime.presented("provider-view-tabs").unwrap();
        let (provider_header, _) = runtime.presented("provider-view-header").unwrap();
        let (scroll, _) = runtime.presented("settings-scroll").unwrap();
        assert!(runtime.find("settings-view-title").is_none());
        assert!((tabs[1] - scroll[1] - 36.0).abs() < 1.0);
        let gap_below_tabs = provider_header[1] - (tabs[1] + tabs[3]);
        assert!(gap_below_tabs >= 16.0);
        let (x, y) = runtime.find("settings-appearance").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.settings_section, SettingsSection::Appearance);
        let (appearance_tabs, _) = runtime.presented("appearance-view-tabs").unwrap();
        assert_eq!(appearance_tabs[1], tabs[1]);
        assert!(runtime.find("provider-openai").is_none());
        let (x, y) = runtime.find("settings-providers").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.settings_section, SettingsSection::Providers);
        assert!(runtime.find("provider-openai").is_some());
    }

    #[test]
    fn settings_sidebar_places_extensions_between_providers_and_archive() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (safety, _) = runtime.presented("settings-safety").unwrap();
        let (providers, _) = runtime.presented("settings-providers").unwrap();
        let (features, _) = runtime.presented("extensions-features").unwrap();
        let (kits, _) = runtime.presented("extensions-research-kits").unwrap();
        let (archive, _) = runtime.presented("settings-archive").unwrap();
        assert!(safety[1] < providers[1] && providers[1] < features[1]);
        assert!(features[1] < kits[1] && kits[1] < archive[1]);
        assert!(runtime.find("settings-general-heading").is_none());
        assert!(runtime.find("settings-extensions-heading").is_none());
        assert!(runtime.find("nav-extensions").is_none());

        let (x, y) = runtime.find("extensions-features").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Extensions);
        assert_eq!(runtime.state.primary_view.sidenav(), PrimaryView::Settings);
        assert!(runtime.find("settings-safety").is_some());
        let (x, y) = runtime.find("settings-providers").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Settings);
        assert_eq!(runtime.state.settings_section, SettingsSection::Providers);
        assert!(runtime.find("extensions-features").is_some());
    }

    #[test]
    fn extension_header_uses_the_active_sidenav_icon() {
        for (section, icon_name) in [
            (
                extensions_view::ExtensionSection::Features,
                "beale-features",
            ),
            (extensions_view::ExtensionSection::Plugins, "lucide-plug"),
            (
                extensions_view::ExtensionSection::ResearchKits,
                "beale-research-kits",
            ),
        ] {
            let mut runtime = Runtime::new(
                State {
                    primary_view: PrimaryView::Extensions,
                    extensions_section: section,
                    ..State::default()
                },
                view,
                (1040.0, 720.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            assert_eq!(section.glyph().name, icon_name);
            assert!(
                runtime
                    .find(&format!("header-extension-icon-{icon_name}"))
                    .is_some()
            );
        }
    }

    #[test]
    fn extensions_navigation_opens_features_first_and_keeps_plugin_views() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("extensions-features").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.primary_view, PrimaryView::Extensions);
        assert_eq!(
            runtime.state.extensions_section,
            extensions_view::ExtensionSection::Features
        );
        assert!(runtime.find("header-sidenav-title").is_some());
        assert!(runtime.find("feature-tab-all").is_some());
        let (features, _) = runtime.presented("extensions-features").unwrap();
        let (plugins, _) = runtime.presented("extensions-plugins").unwrap();
        assert!(features[1] < plugins[1]);
        let (x, y) = runtime.find("extensions-plugins").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.extensions_section,
            extensions_view::ExtensionSection::Plugins
        );
        assert_eq!(runtime.state.plugin_tab, extensions_view::PluginTab::All);
        assert!(runtime.find("plugin-tab-all").is_some());
        assert!(runtime.find("plugin-tab-available").is_some());
        assert!(runtime.find("plugin-tab-installed").is_some());
        for name in [
            "apple-security-devices",
            "apple-target-flags",
            "meta-skills",
            "microsoft-security-devices",
        ] {
            assert!(runtime.find(&format!("plugin-item-{name}")).is_some());
        }
        for row in [
            "skills",
            "scripts",
            "references",
            "assets",
            "skill-mcp-divider",
            "mcp-servers",
            "mcp-count",
            "mcp-prompts",
            "mcp-resources",
        ] {
            assert!(
                runtime
                    .find(&format!("plugin-{row}-apple-security-devices"))
                    .is_some()
            );
        }
        let (x, y) = runtime
            .find("plugin-manifest-apple-security-devices")
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("plugin-manifest-dialog").is_some());
        assert!(runtime.state.plugin_manifest_text.contains("\"version\""));
        runtime.update(|state, _| {
            state.plugin_manifest_tool_names = vec!["example_read".to_owned()];
        });
        runtime.frame(0.0);
        assert!(runtime.find("plugin-manifest-tools").is_some());
        let (x, y) = runtime.find("plugin-manifest-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.plugin_manifest_name.is_none());
        let (x, y) = runtime.find("plugin-tab-installed").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.plugin_tab,
            extensions_view::PluginTab::Installed
        );
        assert!(runtime.find("plugin-item-apple-security-devices").is_none());
        let (x, y) = runtime.find("plugin-add-source").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("plugin-source-dialog").is_some());
        let (x, y) = runtime.find("plugin-source-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.plugin_add_dialog_open);
        let (x, y) = runtime.find("extensions-features").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.extensions_section,
            extensions_view::ExtensionSection::Features
        );
        assert!(runtime.find("plugin-tab-all").is_none());
        assert!(runtime.find("plugin-tab-available").is_none());
        assert_eq!(runtime.state.feature_tab, extensions_view::FeatureTab::All);
        assert!(runtime.find("feature-tab-all").is_some());
        assert!(runtime.find("feature-tab-available").is_some());
        assert!(runtime.find("feature-tab-enabled").is_some());
        assert!(runtime.find("feature-item-goal-mode").is_none());
        assert!(runtime.find("feature-item-swarms").is_some());
        assert!(runtime.find("feature-toggle-swarms").is_some());
        assert!(runtime.find("feature-item-fleet").is_none());
        assert!(runtime.find("feature-item-tracking").is_none());
        assert!(runtime.find("feature-item-webfetch").is_some());
        let (x, y) = runtime.find("feature-tab-enabled").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.feature_tab,
            extensions_view::FeatureTab::Enabled
        );
        assert!(runtime.find("feature-item-goal-mode").is_none());
        runtime.state.go_back();
        runtime.frame(0.0);
        assert_eq!(runtime.state.feature_tab, extensions_view::FeatureTab::All);
    }

    #[test]
    fn hackerone_kit_card_controls_new_workspace_availability() {
        let mut runtime =
            Runtime::new(State::default(), view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.update(|state, _| {
            state.navigate_to(ViewLocation::Extensions(
                extensions_view::ExtensionSection::ResearchKits,
                extensions_view::PluginTab::All,
                extensions_view::FeatureTab::All,
            ))
        });
        runtime.frame(0.0);
        assert!(runtime.find("research-kit-item-hackerone").is_some());
        assert!(runtime.find("research-kit-toggle-hackerone").is_some());
        assert!(runtime.find("research-kit-item-bugcrowd").is_some());
        assert!(runtime.find("research-kit-toggle-bugcrowd").is_some());
        runtime.update(|state, _| {
            state.navigate_to(ViewLocation::WorkspaceCreation(
                workspace_creation::CreationTab::Import,
            ))
        });
        runtime.frame(0.0);
        assert!(
            runtime
                .find("workspace-import-source-Research Kit")
                .is_some()
        );
        runtime.update(|state, _| {
            state.research_kit_enabled = false;
            state.bugcrowd_kit_enabled = false;
        });
        runtime.frame(0.0);
        assert!(
            runtime
                .find("workspace-import-source-Research Kit")
                .is_none()
        );
    }

    #[test]
    fn active_extension_cards_show_workspace_scope_controls() {
        let mut state = State {
            primary_view: PrimaryView::Extensions,
            extensions_section: extensions_view::ExtensionSection::Plugins,
            ..State::default()
        };
        state.plugins[0].installed = true;
        state.features[0].enabled = true;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("plugin-scope-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::PluginWorkspaces { index: 0 })
        );
        assert!(runtime.find("selection-menu-item-0").is_some());
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        let (x, y) = runtime.find("extensions-features").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("feature-scope-0").is_some());
    }

    #[test]
    fn feature_details_button_opens_dialog() {
        let mut runtime = Runtime::new(
            State {
                primary_view: PrimaryView::Extensions,
                ..State::default()
            },
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("extensions-features").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        let (x, y) = runtime.find("feature-details-webfetch").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.feature_details_id.as_deref(),
            Some("webfetch")
        );
        assert!(runtime.find("feature-details-dialog").is_some());
        runtime.update(|state, _| {
            state.feature_details = Some(beale_contracts::v1::FeatureDetailsResponse {
                id: "webfetch".to_owned(),
                name: "Webfetch".to_owned(),
                description: "Example feature".to_owned(),
                prompt_extension: "Example prompt extension".to_owned(),
                tool_names: vec!["webfetch".to_owned()],
            });
            state.feature_details_error.clear();
        });
        runtime.frame(0.0);
        assert!(runtime.find("feature-details-prompt").is_some());
        assert!(runtime.find("feature-details-tools").is_some());
        let (x, y) = runtime.find("feature-details-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.feature_details_id.is_none());
    }

    #[test]
    fn plugin_cards_fill_four_to_one_columns_as_content_narrows() {
        let make = |width| {
            let mut runtime = Runtime::new(
                State {
                    primary_view: PrimaryView::Extensions,
                    extensions_section: extensions_view::ExtensionSection::Plugins,
                    ..State::default()
                },
                view,
                (width, 720.0),
                Env::new(true, 1.0),
            );
            runtime.frame(1.0);
            runtime
        };
        for (window_width, columns) in [(1600.0, 4), (1250.0, 3), (980.0, 2), (760.0, 1)] {
            let runtime = make(window_width);
            if columns == 4 {
                for name in [
                    "apple-security-devices",
                    "apple-target-flags",
                    "meta-skills",
                    "microsoft-security-devices",
                ] {
                    assert!(runtime.find(&format!("plugin-mark-badge-{name}")).is_some());
                }
            }
            let (page, _) = runtime.presented("settings-page").unwrap();
            let cards = [
                "apple-security-devices",
                "apple-target-flags",
                "meta-skills",
                "microsoft-security-devices",
            ]
            .map(|name| runtime.presented(&format!("plugin-item-{name}")).unwrap().0);
            let first_row_count = cards
                .iter()
                .take_while(|card| (card[1] - cards[0][1]).abs() < 1.0)
                .count();
            assert_eq!(first_row_count, columns, "window width {window_width}");
            let expected_card_width = (page[2] - 16.0 * (columns - 1) as f32) / columns as f32;
            for card in cards.iter().take(columns) {
                assert!((card[2] - expected_card_width).abs() < 1.0);
            }
            let stat_bottoms = [
                "apple-security-devices",
                "apple-target-flags",
                "meta-skills",
                "microsoft-security-devices",
            ]
            .iter()
            .take(columns)
            .map(|name| {
                let (rect, _) = runtime
                    .presented(&format!("plugin-mcp-count-{name}"))
                    .unwrap();
                rect[1] + rect[3]
            })
            .collect::<Vec<_>>();
            assert!(
                stat_bottoms
                    .iter()
                    .all(|bottom| (bottom - stat_bottoms[0]).abs() < 1.0),
                "stat rows should align at window width {window_width}"
            );
            if columns < 4 {
                assert!(cards[columns][1] > cards[0][1]);
            }
            let (description, _) = runtime
                .presented("plugin-description-apple-security-devices")
                .unwrap();
            assert!(description[3] <= 60.0);
        }
    }

    #[test]
    fn subagent_popup_and_canvas_use_session_components_across_themes() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            let mut popup = visual_preview::fixture("subagent-popup");
            popup.appearance.theme = theme;
            let mut runtime = Runtime::new(popup, view, (1400.0, 850.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert!(runtime.find("session-sidenav-subagents-row").is_some());
            assert!(runtime.find("session-subagents-popup").is_some());
            assert!(
                runtime
                    .find("session-subagent-00000000-0000-4000-8000-000000000099")
                    .is_some()
            );
            let mut canvas = visual_preview::fixture("subagent-canvas");
            canvas.appearance.theme = theme;
            let mut runtime = Runtime::new(canvas, view, (1400.0, 850.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert!(runtime.find("subagent-canvas-view").is_some());
            assert!(runtime.find("subagent-task").is_some());
            assert!(runtime.find("subagent-reasoning-0").is_some());
            assert!(
                runtime
                    .find("session-tool-button-00000000-0000-4000-8000-000000000098")
                    .is_some()
            );
            assert!(runtime.find("subagent-message-2").is_some());
            let (x, y) = runtime
                .find("session-tool-button-00000000-0000-4000-8000-000000000098")
                .unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert!(
                runtime
                    .find("session-tool-detail-00000000-0000-4000-8000-000000000098")
                    .is_some()
            );
            assert_eq!(
                runtime.state.tool_detail.as_ref().unwrap().output,
                "Synthetic fixture content"
            );
            let (x, y) = runtime.find("subagent-canvas-close").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert!(runtime.find("subagent-canvas-view").is_none());
            assert!(runtime.find("session-sidenav-subagents-row").is_some());
        }
    }

    #[test]
    fn peer_sidebar_clock_follows_only_the_selected_top_level_agent() {
        let mut state = visual_preview::fixture("subagent-popup");
        state.session_busy = true;
        state.session_elapsed_ms = 20_000;
        state.session_agent_started_at.insert(
            "validation".to_owned(),
            Instant::now() - Duration::from_secs(5),
        );
        assert!(!state.session_role_busy());
        assert_eq!(state.session_role_live_ms(), 0);
        state.session_agent_started_at.insert(
            "discovery".to_owned(),
            Instant::now() - Duration::from_secs(2),
        );
        assert!(state.session_role_busy());
        assert!(state.session_role_live_ms() >= 2_000);
        state.session_agent_started_at.remove("discovery");
        assert_eq!(state.session_role_live_ms(), 0);
    }

    #[test]
    fn sidenav_collapses_when_the_window_narrows_and_returns_when_it_widens() {
        let mut state = State::default();
        state.observe_window_width(1200.0);
        assert!(state.sidenav_visible);
        state.observe_window_width(840.0);
        assert!(!state.sidenav_visible);
        state.observe_window_width(900.0);
        assert!(!state.sidenav_visible, "only crossings act");
        state.observe_window_width(1200.0);
        assert!(state.sidenav_visible);

        // An operator who reopens the sidenav in a narrow window keeps it.
        state.observe_window_width(840.0);
        state.sidenav_visible = true;
        state.sidenav_auto_collapsed = false;
        state.observe_window_width(860.0);
        assert!(state.sidenav_visible);

        // A sidenav the operator hid stays hidden when the window widens.
        state.sidenav_visible = false;
        state.observe_window_width(1200.0);
        assert!(!state.sidenav_visible);
    }

    #[test]
    fn narrow_window_opens_with_content_instead_of_the_sidenav() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("home"),
            view,
            (840.0, 600.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        for _ in 0..30 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(!runtime.state.sidenav_visible);
        assert!(runtime.presented("home-sidenav").is_none());
        let (toggle_x, toggle_y) = runtime.find("header-sidebar-toggle").unwrap();
        runtime.pointer_down(toggle_x, toggle_y);
        runtime.pointer_up(toggle_x, toggle_y);
        for _ in 0..30 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.state.sidenav_visible, "the operator can reopen it");
        assert!(runtime.presented("home-sidenav").is_some());
    }
}
