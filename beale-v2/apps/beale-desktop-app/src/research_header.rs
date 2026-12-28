//! Workspace, session, and enabled Swarm destinations share persistent header tabs.
use crate::design::FadeText;
use crate::{
    PrimaryView, SettingsSection, State, ThemeStyle, ViewLocation, automations_view,
    automations_view::AutomationList, extensions_view, fleet_view, icons, in_place_menu, ui_font,
    workspace_view::WorkspaceTab,
};
use beale_contracts::v1::AutomationRunStatus;
use rune::{
    Align, Color, El, Icon, ScrollSpec, Side, Spring, Transition, col, el, icon, row, text,
};
use std::time::Duration;

pub(crate) fn workspace(state: &State) -> Option<(uuid::Uuid, WorkspaceTab)> {
    if state.primary_view == PrimaryView::Workspace {
        return state.workspace_id.map(|id| (id, state.workspace_tab));
    }
    if state.primary_view != PrimaryView::NewResearch {
        return None;
    }
    let id = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.workspace_id.as_str())
        .or_else(|| {
            state
                .selected_research_workspace()
                .map(|workspace| workspace.id.as_str())
        })?;
    let id = uuid::Uuid::parse_str(id).ok()?;
    let tab = state
        .research_workspace_view
        .filter(|(workspace, _)| *workspace == id)
        .map(|(_, tab)| tab)
        .unwrap_or_else(|| {
            if crate::extensions_view::surfaces_enabled(state, &id.to_string()) {
                WorkspaceTab::Surfaces
            } else {
                WorkspaceTab::Rules
            }
        });
    Some((id, tab))
}

const WORKSPACE_TAB_MAX_WIDTH: f32 = 360.0;
pub(crate) const HEADER_TAB_WIDTH: f32 = 220.0;
const TAB_SEPARATOR_INSET: f32 = 3.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum QuickAccessGroup {
    #[default]
    Workspaces,
    Automations,
    Hive,
    Settings,
}

impl QuickAccessGroup {
    const ALL: [Self; 4] = [
        Self::Workspaces,
        Self::Automations,
        Self::Hive,
        Self::Settings,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Workspaces => "workspaces",
            Self::Automations => "automations",
            Self::Hive => "hive",
            Self::Settings => "settings",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Workspaces => "Workspaces",
            Self::Automations => "Automations",
            Self::Hive => "Hive",
            Self::Settings => "Settings",
        }
    }

    fn glyph(self) -> &'static Icon {
        match self {
            Self::Workspaces => &icons::HOME,
            Self::Automations => &icons::AUTOMATIONS,
            Self::Hive => &icons::HIVE,
            Self::Settings => &icons::SETTINGS,
        }
    }

    fn options(self) -> &'static [QuickAccessDestination] {
        use QuickAccessDestination as D;
        match self {
            Self::Workspaces => &[D::NewWorkspace],
            Self::Automations => &[D::ScheduleJob, D::ListenForEvent],
            Self::Hive => &[D::AppServers, D::Clusters, D::Virtualization],
            Self::Settings => &[
                D::Safety,
                D::Appearance,
                D::Providers,
                D::Features,
                D::Plugins,
                D::ResearchKits,
                D::Archive,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QuickAccessDestination {
    NewWorkspace,
    NewResearch,
    QuickChat,
    ScheduleJob,
    ListenForEvent,
    Clusters,
    AppServers,
    Virtualization,
    Safety,
    Appearance,
    Providers,
    Features,
    Plugins,
    ResearchKits,
    Archive,
}

impl QuickAccessDestination {
    fn key(self) -> &'static str {
        match self {
            Self::NewWorkspace => "new-workspace",
            Self::NewResearch => "new-research",
            Self::QuickChat => "quick-chat",
            Self::ScheduleJob => "schedule-job",
            Self::ListenForEvent => "listen-event",
            Self::Clusters => "clusters",
            Self::AppServers => "app-servers",
            Self::Virtualization => "virtualization",
            Self::Safety => "safety",
            Self::Appearance => "appearance",
            Self::Providers => "providers",
            Self::Features => "features",
            Self::Plugins => "plugins",
            Self::ResearchKits => "research-kits",
            Self::Archive => "archive",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::NewWorkspace => "New Workspace",
            Self::NewResearch => "New Research",
            Self::QuickChat => "Quick Chat",
            Self::ScheduleJob => "Schedule a Job",
            Self::ListenForEvent => "Listen for Event",
            Self::Clusters => "Clusters",
            Self::AppServers => "App Servers",
            Self::Virtualization => "Virtualization",
            Self::Safety => "Safety",
            Self::Appearance => "Appearance",
            Self::Providers => "Providers",
            Self::Features => "Features",
            Self::Plugins => "Plugins",
            Self::ResearchKits => "Research Kits",
            Self::Archive => "Archive",
        }
    }

    fn glyph(self) -> &'static Icon {
        match self {
            Self::NewWorkspace => &icons::PLUS,
            Self::NewResearch => &icons::NEW_RESEARCH,
            Self::QuickChat => &icons::QUICK_CHAT,
            Self::ScheduleJob => &icons::AUTOMATIONS,
            Self::ListenForEvent => &icons::AUTOMATION_ACTIVE,
            Self::Clusters => fleet_view::FleetSection::Clusters.glyph(),
            Self::AppServers => fleet_view::FleetSection::AppServers.glyph(),
            Self::Virtualization => fleet_view::FleetSection::VirtualMachines.glyph(),
            Self::Safety => SettingsSection::Safety.icon(),
            Self::Appearance => SettingsSection::Appearance.icon(),
            Self::Providers => SettingsSection::Providers.icon(),
            Self::Features => extensions_view::ExtensionSection::Features.glyph(),
            Self::Plugins => extensions_view::ExtensionSection::Plugins.glyph(),
            Self::ResearchKits => extensions_view::ExtensionSection::ResearchKits.glyph(),
            Self::Archive => SettingsSection::Archive.icon(),
        }
    }

    fn open(self, state: &mut State) {
        close_quick_access(state);
        match self {
            Self::NewWorkspace => state.start_workspace_creation(),
            Self::NewResearch => state.start_new_research(),
            Self::QuickChat => state.open_quick_chat(),
            Self::ScheduleJob => automations_view::open_quick_access_setup(state, false),
            Self::ListenForEvent => automations_view::open_quick_access_setup(state, true),
            Self::Clusters | Self::AppServers | Self::Virtualization => {
                let section = match self {
                    Self::Clusters => fleet_view::FleetSection::Clusters,
                    Self::AppServers => fleet_view::FleetSection::AppServers,
                    _ => fleet_view::FleetSection::VirtualMachines,
                };
                state.navigate_to(ViewLocation::Fleet(section, state.fleet.tab_for(section)));
            }
            Self::Safety => state.show_section(SettingsSection::Safety),
            Self::Appearance => state.show_section(SettingsSection::Appearance),
            Self::Providers => state.show_section(SettingsSection::Providers),
            Self::Archive => state.show_section(SettingsSection::Archive),
            Self::Features | Self::Plugins | Self::ResearchKits => {
                let section = match self {
                    Self::Features => extensions_view::ExtensionSection::Features,
                    Self::Plugins => extensions_view::ExtensionSection::Plugins,
                    _ => extensions_view::ExtensionSection::ResearchKits,
                };
                state.navigate_to(ViewLocation::Extensions(
                    section,
                    state.plugin_tab,
                    state.feature_tab,
                ));
            }
        }
    }
}

struct TabSeparators<'a> {
    left: bool,
    right: bool,
    hovered_key: Option<&'a str>,
    next_key: Option<&'a str>,
}

fn tab(
    key: impl Into<String>,
    label: &str,
    glyph: Option<&'static Icon>,
    active: bool,
    dense: bool,
    separators: TabSeparators<'_>,
    theme: ThemeStyle<'_>,
) -> El {
    let key = key.into();
    let hover_key = key.clone();
    let hovered = separators.hovered_key == Some(key.as_str());
    let mut item = row()
        .key(key.clone())
        .role("tab")
        .label(format!("{label}{}", if active { ", selected" } else { "" }))
        .h(34.0)
        .w(HEADER_TAB_WIDTH)
        .min_w(0.0)
        .max_w(HEADER_TAB_WIDTH)
        .shrink()
        .px(if dense { 7.0 } else { 12.0 })
        .gap(if dense { 5.0 } else { 8.0 })
        .center_y()
        .radius(11.0)
        .continuous_corners()
        .hover(theme.color("#303030").alpha(0.72))
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.hovered_header_tab = Some(hover_key.clone());
            } else if state.hovered_header_tab.as_deref() == Some(hover_key.as_str()) {
                state.hovered_header_tab = None;
            }
        });
    if active {
        item = item
            .fill(theme.color("#303030").alpha(0.6))
            .border(1.0, theme.color("#3a3a3a").alpha(0.7));
    }
    if separators.left {
        item = item.child(
            el().key(format!("{key}-left-separator"))
                .pin(
                    Some(0.0),
                    Some(TAB_SEPARATOR_INSET),
                    None,
                    Some(TAB_SEPARATOR_INSET),
                )
                .w(1.0)
                .fill(theme.color("#3a3a3a"))
                .opacity(if active || hovered { 0.0 } else { 1.0 })
                .opacity_motion(Spring::NONE)
                .transition(Transition::none())
                .inert(),
        );
    }
    let show_right = !active
        && !hovered
        && separators.right
        && separators
            .next_key
            .is_none_or(|next| separators.hovered_key != Some(next));
    item = item.child(
        el().key(format!("{key}-right-separator"))
            .pin(
                None,
                Some(TAB_SEPARATOR_INSET),
                Some(0.0),
                Some(TAB_SEPARATOR_INSET),
            )
            .w(1.0)
            .fill(theme.color("#3a3a3a"))
            .opacity(if show_right { 1.0 } else { 0.0 })
            .opacity_motion(Spring::NONE)
            .transition(Transition::none())
            .inert(),
    );
    if let Some(glyph) = glyph {
        item = item.child(
            icon(glyph, if dense { 14.0 } else { 16.0 }).color(theme.color(if active {
                "#dddddd"
            } else {
                "#aaaaaa"
            })),
        );
    }
    item
}

fn open_quick_access(state: &mut State) {
    if !state.header_quick_access_open {
        state.header_quick_access_group = QuickAccessGroup::Workspaces;
        state.header_quick_access_workspace_id = None;
        state.header_quick_access_automation_list = None;
    }
    state.header_quick_access_open = true;
    state.selection_menu = None;
    state.composer_menu_open = false;
    state.session_swarm_limit_open = false;
}

fn close_unhovered_quick_access(state: &mut State) {
    if !state.header_quick_access_button_hovered
        && !state.header_quick_access_menu_hovered
        && !state.header_quick_access_history_hovered
    {
        close_quick_access(state);
    }
}

pub(crate) fn close_quick_access(state: &mut State) {
    state.header_quick_access_open = false;
    state.header_quick_access_button_hovered = false;
    state.header_quick_access_menu_hovered = false;
    state.header_quick_access_history_hovered = false;
    state.header_quick_access_workspace_id = None;
    state.header_quick_access_automation_list = None;
}

fn select_quick_access_group(state: &mut State, group: QuickAccessGroup) {
    if state.header_quick_access_group != group {
        state.header_quick_access_group = group;
        state.header_quick_access_workspace_id = None;
        state.header_quick_access_automation_list = None;
        state.header_quick_access_history_hovered = false;
        if group == QuickAccessGroup::Automations {
            automations_view::start_load(state);
        }
    }
}

pub(crate) fn quick_access_control(state: &State, theme: ThemeStyle<'_>, show_divider: bool) -> El {
    row()
        .key("header-quick-access-control")
        .h_full()
        .center_y()
        .gap(3.0)
        .child(
            el().key("header-quick-access-divider")
                .w(1.0)
                .h(20.0)
                .fill(theme.color("#3a3a3a"))
                .opacity(if show_divider { 1.0 } else { 0.0 })
                .opacity_motion(Spring::NONE)
                .transition(Transition::none())
                .inert(),
        )
        .child(
            el().key("header-quick-access")
                .role("button")
                .label("Quick access")
                .help("Quick access")
                .size(32.0, 32.0)
                .center()
                .radius(8.0)
                .opacity(if state.window_focused {
                    1.0
                } else {
                    crate::UNFOCUSED_HEADER_OPACITY
                })
                .opacity_motion(Spring::NONE)
                .fill(if state.header_quick_access_open {
                    theme.color("#303030")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_hover_change(|state: &mut State, inside, _| {
                    state.header_quick_access_button_hovered = inside;
                    if inside {
                        open_quick_access(state);
                    } else {
                        close_unhovered_quick_access(state);
                    }
                })
                .hover_delays(Duration::ZERO, Duration::from_millis(220))
                .on_press(open_quick_access)
                .child(icon(&icons::MENU, 17.0).color(theme.color("#c8c8c8"))),
        )
}

fn quick_access_surface(panel: El, state: &State, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(panel, crate::content_surface_background(&state.appearance))
        .border(1.0, theme.color("#3a3a3a"))
}

pub(crate) fn quick_access_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let group = state.header_quick_access_group;
    let workspace_list_height = (state.workspaces.len().clamp(1, 5) as f32) * 36.0 - 2.0;
    let mut groups = col()
        .key("header-quick-access-groups")
        .role("menu")
        .label("Quick access actions and categories")
        .w(166.0)
        .padding(7.0)
        .gap(2.0);
    for destination in [
        QuickAccessDestination::NewResearch,
        QuickAccessDestination::QuickChat,
    ] {
        groups = groups.child(
            row()
                .key(format!("header-quick-access-action-{}", destination.key()))
                .role("menuitem")
                .label(destination.label())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .hover(theme.color("#424242"))
                .on_hover(|state: &mut State| {
                    state.header_quick_access_workspace_id = None;
                    state.header_quick_access_automation_list = None;
                })
                .on_press(move |state: &mut State| destination.open(state))
                .child(icon(destination.glyph(), 16.0).color(theme.color("#bdbdbd")))
                .child(
                    text(destination.label())
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                ),
        );
    }
    groups = groups.child(
        el().key("header-quick-access-action-divider")
            .w_full()
            .h(1.0)
            .my(5.0)
            .fill(theme.color("#3a3a3a"))
            .inert(),
    );
    for choice in QuickAccessGroup::ALL {
        groups = groups.child(
            row()
                .key(format!("header-quick-access-group-{}", choice.key()))
                .role("menuitem")
                .label(choice.label())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .fill(if group == choice {
                    theme.color("#383838")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#424242"))
                .on_hover(move |state: &mut State| select_quick_access_group(state, choice))
                .on_press(move |state: &mut State| select_quick_access_group(state, choice))
                .child(
                    icon(choice.glyph(), 16.0)
                        .key(format!("header-quick-access-group-icon-{}", choice.key()))
                        .color(theme.color(if group == choice {
                            "#eeeeee"
                        } else {
                            "#bdbdbd"
                        })),
                )
                .child(
                    text(choice.label())
                        .grow(1.0)
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(icon(&icons::CHEVRON_RIGHT, 13.0).color(theme.color("#969696"))),
        );
    }
    let mut options = col()
        .key("header-quick-access-options")
        .role("menu")
        .label(format!("{} destinations", group.label()))
        .w(202.0)
        .padding(7.0)
        .gap(2.0);
    for destination in group.options() {
        let destination = *destination;
        options = options.child(
            row()
                .key(format!("header-quick-access-option-{}", destination.key()))
                .role("menuitem")
                .label(destination.label())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .hover(theme.color("#424242"))
                .on_hover(|state: &mut State| {
                    state.header_quick_access_workspace_id = None;
                    state.header_quick_access_automation_list = None;
                })
                .on_press(move |state: &mut State| destination.open(state))
                .child(
                    icon(destination.glyph(), 16.0)
                        .key(format!(
                            "header-quick-access-option-icon-{}",
                            destination.key()
                        ))
                        .color(theme.color("#bdbdbd")),
                )
                .child(
                    text(destination.label())
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                ),
        );
    }
    if group == QuickAccessGroup::Workspaces {
        options = options.child(
            el().key("header-quick-access-workspace-divider")
                .w_full()
                .h(1.0)
                .my(5.0)
                .fill(theme.color("#3a3a3a"))
                .inert(),
        );
        let mut workspace_rows = col().w_full().gap(2.0);
        if state.workspaces.is_empty() {
            workspace_rows = workspace_rows.child(
                row().h(34.0).px(9.0).center_y().child(
                    text("No workspaces")
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#969696")),
                ),
            );
        }
        for workspace in &state.workspaces {
            let workspace_id = workspace.id.clone();
            let selected =
                state.header_quick_access_workspace_id.as_deref() == Some(workspace_id.as_str());
            let mut workspace_row = row()
                .key(format!("header-quick-access-workspace-{workspace_id}"))
                .role("menuitem")
                .label(workspace.name.clone())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .fill(if selected {
                    theme.color("#383838")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#424242"))
                .on_hover({
                    let workspace_id = workspace_id.clone();
                    move |state: &mut State| {
                        state.header_quick_access_workspace_id = Some(workspace_id.clone());
                    }
                })
                .child(crate::workspace_logo::mark(
                    Some(workspace),
                    15.0,
                    theme.color(if selected { "#eeeeee" } else { "#9d9d9d" }),
                ))
                .child(
                    text(workspace.name.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .help_when_truncated(workspace.name.clone())
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(icon(&icons::CHEVRON_RIGHT, 13.0).color(theme.color("#969696")));
            if let Ok(id) = uuid::Uuid::parse_str(&workspace_id) {
                workspace_row = workspace_row.on_press(move |state: &mut State| {
                    close_quick_access(state);
                    state.open_workspace(id);
                });
            }
            workspace_rows = workspace_rows.child(workspace_row);
        }
        options = options.child(
            col()
                .key("header-quick-access-workspace-scroll")
                .w_full()
                .h(workspace_list_height)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(workspace_rows),
        );
    } else if group == QuickAccessGroup::Automations {
        options = options.child(
            el().key("header-quick-access-automation-divider")
                .w_full()
                .h(1.0)
                .my(5.0)
                .fill(theme.color("#3a3a3a"))
                .inert(),
        );
        for list in [
            AutomationList::Past,
            AutomationList::Active,
            AutomationList::Future,
        ] {
            let selected = state.header_quick_access_automation_list == Some(list);
            let label = match list {
                AutomationList::Past => "Past Jobs",
                AutomationList::Active => "Active Jobs",
                AutomationList::Future => "Future Jobs",
            };
            let mark = match list {
                AutomationList::Past => &icons::ARCHIVE,
                AutomationList::Active => &icons::AUTOMATION_ACTIVE,
                AutomationList::Future => &icons::AUTOMATIONS,
            };
            options = options.child(
                row()
                    .key(format!(
                        "header-quick-access-automation-list-{}",
                        list.key()
                    ))
                    .role("menuitem")
                    .label(label)
                    .w_full()
                    .h(34.0)
                    .px(9.0)
                    .center_y()
                    .gap(8.0)
                    .radius(7.0)
                    .fill(if selected {
                        theme.color("#383838")
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(theme.color("#424242"))
                    .on_hover(move |state: &mut State| {
                        state.header_quick_access_automation_list = Some(list);
                    })
                    .on_press(move |state: &mut State| {
                        close_quick_access(state);
                        automations_view::open_quick_access_list(state, list);
                    })
                    .child(icon(mark, 16.0).color(theme.color("#bdbdbd")))
                    .child(
                        text(label)
                            .grow(1.0)
                            .font(ui_font(13.5, 400.0))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(icon(&icons::CHEVRON_RIGHT, 13.0).color(theme.color("#969696"))),
            );
        }
    }
    let groups = quick_access_surface(groups.h(243.0), state, theme);
    let options_height = if group == QuickAccessGroup::Workspaces {
        63.0 + workspace_list_height
    } else if group == QuickAccessGroup::Automations {
        205.0
    } else {
        (group.options().len() as f32 * 36.0) + 14.0
    };
    let options = quick_access_surface(options.h(options_height).min_h(0.0), state, theme);
    row()
        .key("header-quick-access-menu")
        .role("menu")
        .label("Quick access")
        .w(374.0)
        .h(334.0)
        .min_h(0.0)
        .gap(6.0)
        .anchored_fit("header-quick-access", Side::Bottom, Align::Start, 6.0)
        .on_hover_change(|state: &mut State, inside, _| {
            state.header_quick_access_menu_hovered = inside;
            close_unhovered_quick_access(state);
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(400))
        .child(groups.self_start())
        .child(options.self_start())
}

pub(crate) fn quick_access_history_menu(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if state.header_quick_access_group == QuickAccessGroup::Automations {
        return quick_access_automation_history_menu(state, theme);
    }
    if state.header_quick_access_group != QuickAccessGroup::Workspaces {
        return None;
    }
    let workspace_id = state.header_quick_access_workspace_id.as_deref()?;
    state
        .workspaces
        .iter()
        .find(|workspace| workspace.id == workspace_id)?;
    let sessions: Vec<_> = state
        .session_summaries
        .iter()
        .filter(|session| session.workspace_id == workspace_id)
        .collect();
    let list_height = (sessions.len().clamp(1, 8) as f32) * 36.0;
    let mut rows = col().w_full().gap(2.0);
    if sessions.is_empty() {
        rows = rows.child(
            row().h(34.0).px(9.0).center_y().child(
                text("No sessions")
                    .font(ui_font(13.5, 400.0))
                    .color(theme.color("#969696")),
            ),
        );
    }
    for session in sessions {
        let id = session.id.clone();
        let title = if session.title.trim().is_empty() {
            "Untitled session"
        } else {
            session.title.as_str()
        };
        rows = rows.child(
            row()
                .key(format!("header-quick-access-session-{id}"))
                .role("menuitem")
                .label(title.to_owned())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .radius(7.0)
                .hover(theme.color("#424242"))
                .on_press(move |state: &mut State| {
                    close_quick_access(state);
                    if state
                        .active_session
                        .as_ref()
                        .and_then(|detail| detail.summary.as_ref())
                        .is_some_and(|summary| summary.id == id)
                    {
                        state.navigate_to(ViewLocation::NewResearch);
                    } else {
                        crate::start_session_load(state, id.clone());
                    }
                })
                .child(
                    text(title.to_owned())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .help_when_truncated(title.to_owned())
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                ),
        );
    }
    Some(
        quick_access_surface(
            col()
                .key("header-quick-access-history")
                .role("menu")
                .label("Workspace sessions")
                .w(280.0)
                .h(list_height + 14.0)
                .min_h(0.0)
                .padding(7.0)
                .child(
                    col()
                        .key("header-quick-access-history-scroll")
                        .w_full()
                        .h(list_height)
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(rows),
                ),
            state,
            theme,
        )
        .anchored_fit(
            format!("header-quick-access-workspace-{workspace_id}"),
            Side::Right,
            Align::Start,
            6.0,
        )
        .on_hover_change(|state: &mut State, inside, _| {
            state.header_quick_access_history_hovered = inside;
            close_unhovered_quick_access(state);
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(220)),
    )
}

fn quick_access_automation_history_menu(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let list = state.header_quick_access_automation_list?;
    let items: Vec<_> = match list {
        AutomationList::Future => state
            .automations
            .jobs
            .iter()
            .filter(|job| !job.canceled)
            .map(|job| (job.id.clone(), job.title.clone()))
            .collect(),
        AutomationList::Active | AutomationList::Past => state
            .automations
            .runs
            .iter()
            .filter(|run| {
                (run.status == AutomationRunStatus::Active as i32)
                    == (list == AutomationList::Active)
            })
            .map(|run| (run.id.clone(), run.title.clone()))
            .collect(),
    };
    let list_height = (items.len().clamp(1, 8) as f32) * 36.0;
    let mut rows = col().w_full().gap(2.0);
    if items.is_empty() {
        rows = rows.child(
            row().h(34.0).px(9.0).center_y().child(
                text(if list == AutomationList::Future {
                    "No scheduled jobs"
                } else {
                    "No runs"
                })
                .font(ui_font(13.5, 400.0))
                .color(theme.color("#969696")),
            ),
        );
    }
    for (id, title) in items {
        let row_id = id.clone();
        rows = rows.child(
            row()
                .key(format!("header-quick-access-automation-item-{id}"))
                .role("menuitem")
                .label(title.clone())
                .w_full()
                .h(34.0)
                .px(9.0)
                .center_y()
                .radius(7.0)
                .hover(theme.color("#424242"))
                .on_press(move |state: &mut State| {
                    close_quick_access(state);
                    automations_view::open_quick_access_item(state, list, &row_id);
                })
                .child(
                    text(title.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .help_when_truncated(title)
                        .font(ui_font(13.5, 400.0))
                        .color(theme.color("#eeeeee")),
                ),
        );
    }
    Some(
        quick_access_surface(
            col()
                .key("header-quick-access-automation-history")
                .role("menu")
                .label(format!("{} automations", list.label()))
                .w(280.0)
                .h(list_height + 14.0)
                .min_h(0.0)
                .padding(7.0)
                .child(
                    col()
                        .key("header-quick-access-automation-history-scroll")
                        .w_full()
                        .h(list_height)
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(rows),
                ),
            state,
            theme,
        )
        .anchored_fit(
            format!("header-quick-access-automation-list-{}", list.key()),
            Side::Right,
            Align::Start,
            6.0,
        )
        .on_hover_change(|state: &mut State, inside, _| {
            state.header_quick_access_history_hovered = inside;
            close_unhovered_quick_access(state);
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(220)),
    )
}

pub(crate) fn tabs(state: &State, theme: ThemeStyle<'_>, _window_width: f32) -> Option<(El, bool)> {
    let (id, section) = workspace(state)?;
    let name = state
        .workspaces
        .iter()
        .find(|workspace| workspace.id == id.to_string())
        .map_or("Workspace", |workspace| workspace.name.as_str());
    let in_workspace = state.primary_view == PrimaryView::Workspace;
    let workspace_id = id.to_string();
    let active_here = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .is_some_and(|summary| summary.workspace_id == workspace_id);
    let pending_here = state.new_research_workspace_id.as_deref() == Some(&workspace_id)
        && (state.session_busy
            || state.session_loading_id.is_some()
            || state.session_pending_prompt.is_some());
    let started = active_here || (state.active_session.is_none() && pending_here);
    let swarm_enabled = state.features.iter().any(|feature| {
        feature.id == beale_contracts::swarm::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces || feature.workspace_ids.contains(&workspace_id))
    });
    let swarm_selected = if active_here {
        state.active_session.as_ref().is_some_and(|detail| {
            detail.compute.as_ref().is_some_and(|compute| {
                matches!(
                    compute.swarm_configuration.as_str(),
                    "subagents" | "oai_948"
                )
            })
        })
    } else {
        state.new_research_workspace_id.as_deref() == Some(workspace_id.as_str())
            && state.new_research_swarm != crate::new_research::SwarmConfiguration::None
    };
    let show_swarm = swarm_enabled && swarm_selected;

    let session_label = if started {
        "Main Agent"
    } else {
        "New Research"
    };

    let next_tab_active = !in_workspace && !state.session_swarm_graph_open;
    let next_tab_key = Some("header-session-tab".to_owned());
    let workspace_tab_width = {
        let name_width = rune::text::measure(name, &[], ui_font(13.0, 500.0), None).0;
        let section_width = rune::text::measure(section.label(), &[], ui_font(13.0, 400.0), None).0;
        (name_width + section_width + 72.0).clamp(HEADER_TAB_WIDTH, WORKSPACE_TAB_MAX_WIDTH)
    };
    let mut workspace_tab = tab(
        "header-view-tab".to_owned(),
        &format!("{name}, {}", section.label()),
        None,
        in_workspace,
        false,
        TabSeparators {
            left: false,
            right: !next_tab_active,
            hovered_key: state.hovered_header_tab.as_deref(),
            next_key: next_tab_key.as_deref(),
        },
        theme,
    )
    .child(crate::workspace_logo::mark(
        state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == workspace_id),
        16.0,
        theme.color(if in_workspace { "#dddddd" } else { "#aaaaaa" }),
    ))
    // Longer workspace labels can use extra room before the name fades.
    .w(workspace_tab_width)
    .max_w(workspace_tab_width)
    .min_w(0.0);
    {
        workspace_tab = workspace_tab.child(
            text(name)
                .min_w(0.0)
                .shrink()
                .fade_truncate()
                .help_when_truncated(name.to_owned())
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#e2e2e2")),
        );
    }
    {
        workspace_tab = workspace_tab.child(
            text(section.label())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#aaaaaa")),
        );
    }
    let workspace_tab = workspace_tab.on_press(move |state: &mut State| {
        state.research_workspace_view = Some((id, section));
        state.navigate_to(ViewLocation::Workspace(id, section));
    });
    let mut tabs = row()
        .key("header-research-tabs")
        .role("tablist")
        .label("Workspace and agents")
        .min_w(0.0)
        .shrink()
        .h_full()
        .center_y()
        .gap(2.0)
        .child(workspace_tab);
    {
        let title = started
            .then(|| {
                state
                    .active_session
                    .as_ref()
                    .and_then(|detail| detail.summary.as_ref())
                    .map(|summary| summary.title.as_str())
            })
            .flatten()
            .filter(|title| !title.is_empty());
        let accessible_label = title.map_or_else(
            || session_label.to_owned(),
            |title| format!("{session_label}, {title}"),
        );
        tabs = tabs.child(
            tab(
                "header-session-tab".to_owned(),
                &accessible_label,
                Some(if started {
                    &icons::AGENT
                } else {
                    &icons::NEW_RESEARCH
                }),
                !in_workspace && !state.session_swarm_graph_open,
                false,
                TabSeparators {
                    left: false,
                    right: show_swarm && !state.session_swarm_graph_open,
                    hovered_key: state.hovered_header_tab.as_deref(),
                    next_key: show_swarm.then_some("header-swarm-tab"),
                },
                theme,
            )
            .child(
                text(session_label)
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#e2e2e2")),
            )
            .children(title.map(|title| {
                text(title)
                    .key("header-session-title")
                    .min_w(0.0)
                    .shrink()
                    .fade_truncate()
                    .help_when_truncated(title.to_owned())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#aaaaaa"))
            }))
            .on_press(move |state: &mut State| {
                if state.primary_view == PrimaryView::Workspace
                    && !started
                    && (state.active_session.is_some()
                        || state.new_research_workspace_id.as_deref()
                            != Some(workspace_id.as_str()))
                {
                    state.start_new_research_in_workspace(workspace_id.clone());
                } else {
                    if !started && !state.session_busy && state.session_loading_id.is_none() {
                        state.session_error.clear();
                    }
                    state.navigate_to(ViewLocation::NewResearch);
                }
            }),
        );
    }
    if show_swarm {
        let swarm_label = if active_here {
            state
                .active_session
                .as_ref()
                .and_then(|d| d.compute.as_ref())
                .filter(|c| c.swarm_configuration == "oai_948")
                .map_or("Classic Subagents", |_| "OAI 948")
        } else {
            state.new_research_swarm.label()
        };
        tabs = tabs.child(
            tab(
                "header-swarm-tab",
                &format!("Swarm, {swarm_label}"),
                Some(&icons::SWARM),
                state.session_swarm_graph_open,
                false,
                TabSeparators {
                    left: false,
                    right: false,
                    hovered_key: state.hovered_header_tab.as_deref(),
                    next_key: None,
                },
                theme,
            )
            .child(
                text("Swarm")
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#e2e2e2")),
            )
            .child(
                text(swarm_label)
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#aaaaaa")),
            )
            .on_press(|state: &mut State| {
                state.navigate_to(ViewLocation::Swarm);
                crate::session_sidenav::start_execution_load(state);
                crate::swarm_graph::start_board_load(state);
            }),
        );
    }
    let final_tab_active = if show_swarm {
        state.session_swarm_graph_open
    } else {
        !in_workspace
    };
    let final_tab_key = if show_swarm {
        "header-swarm-tab"
    } else {
        "header-session-tab"
    };
    let show_divider =
        !final_tab_active && state.hovered_header_tab.as_deref() != Some(final_tab_key);
    Some((tabs, show_divider))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppearanceTheme, TextSize, UNFOCUSED_HEADER_OPACITY, view, visual_preview};
    use rune::{Env, Runtime, TextEdit};

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
    }

    #[test]
    fn header_tabs_and_icon_buttons_dim_when_window_loses_focus() {
        for variant in ["appearance", "research", "session"] {
            let mut runtime = Runtime::new(
                visual_preview::fixture(variant),
                view,
                (1440.0, 800.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let opacity = |runtime: &Runtime<State>, key: &str| {
                runtime
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some(key))
                    .unwrap()
                    .opacity
            };
            assert_eq!(opacity(&runtime, "header-view-tab"), 1.0);
            assert_eq!(opacity(&runtime, "header-quick-access"), 1.0);
            if variant == "session" {
                assert_eq!(opacity(&runtime, "header-session-sidenav-toggle"), 1.0);
            }
            runtime.window_focus(false);
            runtime.frame(1.0 / 60.0);
            assert!(!runtime.state.window_focused);
            assert!((opacity(&runtime, "header-view-tab") - UNFOCUSED_HEADER_OPACITY).abs() < 0.01);
            assert!(
                (opacity(&runtime, "header-quick-access") - UNFOCUSED_HEADER_OPACITY).abs() < 0.01
            );
            if variant == "session" {
                assert!(
                    (opacity(&runtime, "header-session-sidenav-toggle") - UNFOCUSED_HEADER_OPACITY)
                        .abs()
                        < 0.01
                );
            }
            if cfg!(target_os = "windows") {
                assert!(
                    (opacity(&runtime, "header-window-controls") - UNFOCUSED_HEADER_OPACITY).abs()
                        < 0.01
                );
            }
            runtime.window_focus(true);
            runtime.frame(2.0 / 60.0);
            assert!(runtime.state.window_focused);
            assert!((opacity(&runtime, "header-view-tab") - 1.0).abs() < 0.01);
            assert!((opacity(&runtime, "header-quick-access") - 1.0).abs() < 0.01);
            if variant == "session" {
                assert!((opacity(&runtime, "header-session-sidenav-toggle") - 1.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn quick_access_menu_navigates_between_its_categories() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("home"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        let research = runtime
            .find("header-quick-access-action-new-research")
            .unwrap();
        let chat = runtime
            .find("header-quick-access-action-quick-chat")
            .unwrap();
        let divider = runtime.find("header-quick-access-action-divider").unwrap();
        let workspaces = runtime
            .find("header-quick-access-group-workspaces")
            .unwrap();
        assert!(research.1 < chat.1 && chat.1 < divider.1 && divider.1 < workspaces.1);
        assert!(
            runtime
                .find("header-quick-access-option-new-research")
                .is_none()
        );
        assert!(
            runtime
                .find("header-quick-access-option-quick-chat")
                .is_none()
        );
        for group in QuickAccessGroup::ALL {
            assert!(
                runtime
                    .find(&format!("header-quick-access-group-icon-{}", group.key()))
                    .is_some()
            );
        }
        for destination in QuickAccessGroup::Workspaces.options() {
            assert!(
                runtime
                    .find(&format!(
                        "header-quick-access-option-icon-{}",
                        destination.key()
                    ))
                    .is_some()
            );
        }
        click(&mut runtime, "header-quick-access-group-hive");
        runtime.frame(0.2);
        for destination in QuickAccessGroup::Hive.options() {
            assert!(
                runtime
                    .find(&format!(
                        "header-quick-access-option-icon-{}",
                        destination.key()
                    ))
                    .is_some()
            );
        }
        assert_eq!(
            runtime.state.header_quick_access_group,
            QuickAccessGroup::Hive
        );
        assert!(runtime.state.header_quick_access_open);
        assert!(
            runtime
                .find("header-quick-access-option-virtualization")
                .is_some()
        );
        click(&mut runtime, "header-quick-access-option-virtualization");
        assert_eq!(runtime.state.primary_view, PrimaryView::Fleet);
        assert_eq!(
            runtime.state.fleet_section,
            fleet_view::FleetSection::VirtualMachines
        );
        assert!(!runtime.state.header_quick_access_open);

        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        click(&mut runtime, "header-quick-access-group-settings");
        runtime.frame(0.2);
        for destination in QuickAccessGroup::Settings.options() {
            assert!(
                runtime
                    .find(&format!(
                        "header-quick-access-option-icon-{}",
                        destination.key()
                    ))
                    .is_some()
            );
        }
        assert!(
            runtime
                .find("header-quick-access-option-research-kits")
                .is_some()
        );
        click(&mut runtime, "header-quick-access-option-research-kits");
        assert_eq!(runtime.state.primary_view, PrimaryView::Extensions);
        assert_eq!(
            runtime.state.extensions_section,
            extensions_view::ExtensionSection::ResearchKits
        );
        assert!(!runtime.state.header_quick_access_open);

        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        click(&mut runtime, "header-quick-access-action-quick-chat");
        assert!(runtime.state.quick_chat_open);
        assert!(!runtime.state.header_quick_access_open);

        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        click(&mut runtime, "header-quick-access-action-new-research");
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert!(!runtime.state.header_quick_access_open);
    }

    #[test]
    fn quick_access_automations_open_setup_and_classified_runs() {
        use beale_contracts::v1::AutomationRun;

        let active_id = "10000000-0000-4000-8000-000000000001";
        let past_id = "10000000-0000-4000-8000-000000000002";
        let make_state = || {
            let mut state = visual_preview::fixture("automations");
            state.primary_view = PrimaryView::Home;
            state.automations.runs = vec![
                AutomationRun {
                    id: active_id.into(),
                    job_id: "example-job".into(),
                    title: "Example active run".into(),
                    started_at_ms: 1,
                    status: AutomationRunStatus::Active as i32,
                    ..Default::default()
                },
                AutomationRun {
                    id: past_id.into(),
                    job_id: "example-job".into(),
                    title: "Example completed run".into(),
                    started_at_ms: 1,
                    completed_at_ms: 2,
                    status: AutomationRunStatus::Complete as i32,
                    ..Default::default()
                },
            ];
            state
        };
        for (list, expected_id, other_id) in [
            (AutomationList::Past, past_id, active_id),
            (AutomationList::Active, active_id, past_id),
            (AutomationList::Future, "example-job", active_id),
        ] {
            let mut runtime =
                Runtime::new(make_state(), view, (1440.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            click(&mut runtime, "header-quick-access");
            runtime.frame(0.2);
            click(&mut runtime, "header-quick-access-group-automations");
            runtime.frame(0.2);
            assert_eq!(
                runtime.state.header_quick_access_group,
                QuickAccessGroup::Automations
            );
            assert!(runtime.state.header_quick_access_open);
            assert!(
                runtime
                    .find("header-quick-access-option-schedule-job")
                    .is_some()
            );
            assert!(
                runtime
                    .find("header-quick-access-option-listen-event")
                    .is_some()
            );
            assert!(
                runtime
                    .find("header-quick-access-automation-divider")
                    .is_some()
            );
            let (x, y) = runtime
                .find(&format!(
                    "header-quick-access-automation-list-{}",
                    list.key()
                ))
                .unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.2);
            assert!(
                runtime
                    .find("header-quick-access-automation-history")
                    .is_some()
            );
            assert!(
                runtime
                    .find(&format!(
                        "header-quick-access-automation-item-{expected_id}"
                    ))
                    .is_some()
            );
            assert!(
                runtime
                    .find(&format!("header-quick-access-automation-item-{other_id}"))
                    .is_none()
            );
            click(
                &mut runtime,
                &format!("header-quick-access-automation-item-{expected_id}"),
            );
            assert_eq!(runtime.state.primary_view, PrimaryView::Automations);
            assert_eq!(runtime.state.automations.list, list);
            assert!(!runtime.state.header_quick_access_open);
        }

        for (key, dialog_key) in [
            ("schedule-job", "automations-setup-dialog"),
            ("listen-event", "automations-setup-dialog"),
        ] {
            let mut runtime =
                Runtime::new(make_state(), view, (1440.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            click(&mut runtime, "header-quick-access");
            runtime.frame(0.2);
            click(&mut runtime, "header-quick-access-group-automations");
            runtime.frame(0.2);
            click(&mut runtime, &format!("header-quick-access-option-{key}"));
            assert_eq!(runtime.state.primary_view, PrimaryView::Automations);
            runtime.frame(0.2);
            assert!(runtime.find(dialog_key).is_some());
        }
    }

    #[test]
    fn quick_access_workspaces_show_session_titles_in_a_third_tier() {
        let state = visual_preview::fixture("session");
        let first_workspace = state.workspaces[0].id.clone();
        let second_workspace = state.workspaces[1].id.clone();
        let active_session = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .unwrap()
            .id
            .clone();
        let mut runtime = Runtime::new(state, view, (1440.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        assert_eq!(
            runtime.state.header_quick_access_group,
            QuickAccessGroup::Workspaces
        );
        let (new_workspace, _) = runtime
            .presented("header-quick-access-option-new-workspace")
            .unwrap();
        let (divider, _) = runtime
            .presented("header-quick-access-workspace-divider")
            .unwrap();
        assert!(divider[1] >= new_workspace[1] + new_workspace[3]);
        assert!(
            runtime
                .find("header-quick-access-option-new-workspace")
                .is_some()
        );

        let (x, y) = runtime
            .find(&format!("header-quick-access-workspace-{second_workspace}"))
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("No sessions"))
        );

        let (x, y) = runtime
            .find(&format!("header-quick-access-workspace-{first_workspace}"))
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        let (options, _) = runtime.presented("header-quick-access-options").unwrap();
        let (history, _) = runtime.presented("header-quick-access-history").unwrap();
        assert!(history[0] >= options[0] + options[2] - 2.0);
        assert_eq!(
            runtime.state.header_quick_access_workspace_id.as_deref(),
            Some(first_workspace.as_str())
        );
        for session in &runtime.state.session_summaries {
            assert!(
                runtime
                    .find(&format!("header-quick-access-session-{}", session.id))
                    .is_some()
            );
        }
        let (x, y) = runtime
            .find(&format!("header-quick-access-session-{active_session}"))
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.3);
        runtime.frame(0.6);
        assert!(runtime.state.header_quick_access_open);
        let commits = runtime.present_view_commits();
        let session_keys: Vec<_> = runtime
            .state
            .session_summaries
            .iter()
            .map(|session| format!("header-quick-access-session-{}", session.id))
            .collect();
        for key in session_keys {
            let (x, y) = runtime.find(&key).unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(1.0 / 60.0);
            assert!(runtime.state.header_quick_access_open);
            assert!(runtime.state.header_quick_access_history_hovered);
        }
        assert_eq!(
            runtime.present_view_commits(),
            commits,
            "moving between session rows should only repaint hover styles"
        );
        click(
            &mut runtime,
            &format!("header-quick-access-session-{active_session}"),
        );
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert_eq!(
            runtime
                .state
                .active_session
                .as_ref()
                .unwrap()
                .summary
                .as_ref()
                .unwrap()
                .id,
            active_session
        );
        assert!(!runtime.state.header_quick_access_open);
    }

    #[test]
    fn quick_access_new_workspace_opens_creation() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("home"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        click(&mut runtime, "header-quick-access");
        runtime.frame(0.2);
        click(&mut runtime, "header-quick-access-option-new-workspace");
        assert_eq!(runtime.state.primary_view, PrimaryView::WorkspaceCreation);
        assert!(!runtime.state.header_quick_access_open);
    }

    #[test]
    fn quick_access_hover_opens_separate_panels_and_closes_after_leaving() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("home"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(!runtime.state.header_quick_access_open);
        let (x, y) = runtime.find("header-quick-access").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        assert!(runtime.state.header_quick_access_open);
        let (groups, _) = runtime.presented("header-quick-access-groups").unwrap();
        let (options, _) = runtime.presented("header-quick-access-options").unwrap();
        assert!(groups[3] > options[3]);

        let (x, y) = runtime.find("header-quick-access-group-settings").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        assert_eq!(
            runtime.state.header_quick_access_group,
            QuickAccessGroup::Settings
        );
        let (grown_groups, _) = runtime.presented("header-quick-access-groups").unwrap();
        let (grown_options, _) = runtime.presented("header-quick-access-options").unwrap();
        assert!((grown_groups[3] - groups[3]).abs() < 1.0);
        assert!(grown_options[3] > options[3]);

        runtime.pointer_move(1000.0, 500.0);
        runtime.frame(0.5);
        assert!(!runtime.state.header_quick_access_open);
    }

    #[test]
    fn quick_access_hover_stays_open_under_stationary_pointer() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("home"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("header-quick-access").unwrap();
        runtime.pointer_move(x, y);
        let mut previous_opacity = 0.0;
        for _ in 0..15 {
            runtime.frame(0.1);
            assert!(runtime.state.header_quick_access_open);
            let opacity = runtime.presented("header-quick-access-groups").unwrap().1;
            assert!(opacity + 0.01 >= previous_opacity);
            previous_opacity = opacity;
        }
        assert!(previous_opacity > 0.99);
    }

    #[test]
    fn collapsed_navigation_divider_aligns_with_hovered_flyout() {
        let state = visual_preview::fixture("home");
        assert!(!state.sidenav_visible);
        let mut runtime = Runtime::new(state, view, (1440.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (divider, _) = runtime.presented("navigation-rail-divider").unwrap();
        let (x, y) = runtime.find("nav-hive").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        let (flyout, _) = runtime.presented("sidenav-flyout").unwrap();
        assert!((divider[0] - flyout[0]).abs() < 1.0);
    }

    #[test]
    fn session_tabs_match_width_and_quick_access_follows_the_last_tab() {
        let mut state = visual_preview::fixture("session-swarm");
        state.active_session.as_mut().unwrap().compute =
            Some(beale_contracts::v1::ComputeSelection {
                swarm_configuration: "subagents".into(),
                ..Default::default()
            });
        let mut runtime = Runtime::new(state, view, (1440.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (session, _) = runtime.presented("header-session-tab").unwrap();
        let (swarm, _) = runtime.presented("header-swarm-tab").unwrap();
        let (divider, opacity) = runtime.presented("header-quick-access-divider").unwrap();
        let (button, _) = runtime.presented("header-quick-access").unwrap();
        assert!((session[2] - swarm[2]).abs() < 1.0);
        assert!((divider[0] - (swarm[0] + swarm[2])).abs() < 1.0);
        assert!(opacity > 0.99);
        assert!(button[0] - (divider[0] + divider[2]) <= 3.0);
        let (x, y) = runtime.find("header-swarm-tab").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.1);
        assert!(runtime.presented("header-quick-access-divider").unwrap().1 < 0.01);
        assert!((runtime.presented("header-quick-access").unwrap().0[0] - button[0]).abs() < 1.0);
        runtime.pointer_move(1000.0, 500.0);
        runtime.frame(0.1);
        assert!(runtime.presented("header-quick-access-divider").unwrap().1 > 0.99);
        click(&mut runtime, "header-swarm-tab");
        runtime.frame(0.5);
        assert!(runtime.presented("header-quick-access-divider").unwrap().1 < 0.01);
        let (active_swarm, _) = runtime.presented("header-swarm-tab").unwrap();
        let (active_button, _) = runtime.presented("header-quick-access").unwrap();
        assert!((active_button[0] - button[0]).abs() < 1.0);
        assert!(active_button[0] - (active_swarm[0] + active_swarm[2]) <= 4.0);
    }

    #[test]
    fn standalone_header_tabs_match_session_width_without_a_final_divider() {
        for variant in ["fleet", "appearance", "safety"] {
            let mut runtime = Runtime::new(
                visual_preview::fixture(variant),
                view,
                (1440.0, 800.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let (tab, _) = runtime.presented("header-view-tab").unwrap();
            assert!(
                (tab[2] - HEADER_TAB_WIDTH).abs() < 1.0,
                "{variant}: {}",
                tab[2]
            );
            assert!(runtime.presented("header-quick-access-divider").unwrap().1 < 0.01);
            let (button, _) = runtime.presented("header-quick-access").unwrap();
            assert!(button[0] - (tab[0] + tab[2]) <= 4.0);
        }

        let mut runtime = Runtime::new(
            visual_preview::fixture("workspace"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.presented("header-quick-access-divider").unwrap().1 > 0.99);

        let mut runtime = Runtime::new(
            visual_preview::fixture("session"),
            view,
            (1440.0, 800.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.presented("header-quick-access-divider").unwrap().1 < 0.01);
    }

    #[test]
    fn swarm_tab_requires_enabled_selected_configuration_and_preserves_session() {
        let mut state = visual_preview::fixture("session-swarm");
        let session_id = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .unwrap()
            .id
            .clone();
        state.active_session.as_mut().unwrap().compute =
            Some(beale_contracts::v1::ComputeSelection {
                swarm_configuration: "subagents".into(),
                ..Default::default()
            });
        let mut runtime = Runtime::new(state, view, (1120.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("header-swarm-tab").is_some());
        click(&mut runtime, "header-swarm-tab");
        assert_eq!(runtime.state.view_location(), ViewLocation::Swarm);
        assert!(runtime.find("session-swarm-graph").is_some());
        runtime.state.session_sidenav_triggered = false;
        runtime.state.activate_session_sidenav();
        assert!(!runtime.state.session_sidenav_visible);
        click(&mut runtime, "header-session-tab");
        assert_eq!(runtime.state.view_location(), ViewLocation::NewResearch);
        assert_eq!(
            runtime
                .state
                .active_session
                .as_ref()
                .unwrap()
                .summary
                .as_ref()
                .unwrap()
                .id,
            session_id
        );
        let mut none = visual_preview::fixture("session-swarm");
        none.active_session.as_mut().unwrap().compute =
            Some(beale_contracts::v1::ComputeSelection {
                swarm_configuration: "none".into(),
                ..Default::default()
            });
        none.new_research_swarm = crate::new_research::SwarmConfiguration::None;
        let mut none_runtime = Runtime::new(none, view, (1120.0, 720.0), Env::new(true, 1.0));
        none_runtime.frame(0.0);
        assert!(none_runtime.find("header-swarm-tab").is_none());
        let mut disabled = visual_preview::fixture("session-swarm");
        disabled.active_session.as_mut().unwrap().compute =
            Some(beale_contracts::v1::ComputeSelection {
                swarm_configuration: "subagents".into(),
                ..Default::default()
            });
        disabled.features.clear();
        let mut disabled_runtime =
            Runtime::new(disabled, view, (1120.0, 720.0), Env::new(true, 1.0));
        disabled_runtime.frame(0.0);
        assert!(disabled_runtime.find("header-swarm-tab").is_none());
    }

    #[test]
    fn workspace_and_session_tabs_preserve_origin_draft_and_running_state() {
        for section in [
            WorkspaceTab::Surfaces,
            WorkspaceTab::Findings,
            WorkspaceTab::Rules,
            WorkspaceTab::Foundation,
        ] {
            let mut state = visual_preview::fixture("surfaces");
            let id = state.workspace_id.unwrap();
            state.workspace_tab = section;
            state.start_new_research();
            state.new_research_prompt = TextEdit::new("Review the synthetic example");
            assert_eq!(workspace(&state), Some((id, section)));
            let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            click(&mut runtime, "header-view-tab");
            assert_eq!(
                runtime.state.view_location(),
                ViewLocation::Workspace(id, section)
            );
            click(&mut runtime, "header-session-tab");
            assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
            assert_eq!(
                runtime.state.new_research_prompt.text,
                "Review the synthetic example"
            );
            runtime.state.session_busy = true;
            runtime.state.session_pending_prompt = Some("Synthetic prompt".into());
            runtime.frame(0.0);
            assert!(runtime.find("header-session-tab").is_some());
            click(&mut runtime, "header-view-tab");
            click(&mut runtime, "header-session-tab");
            assert!(runtime.state.session_busy);
            assert_eq!(
                runtime.state.session_pending_prompt.as_deref(),
                Some("Synthetic prompt")
            );
        }
    }

    #[test]
    fn workspace_header_offers_new_research_before_a_session_exists() {
        let mut state = visual_preview::fixture("surfaces");
        let id = state.workspace_id.unwrap();
        state.new_research_workspace_id = None;
        state.research_workspace_view = None;
        state.new_research_prompt = TextEdit::new("Old example draft");
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("header-view-tab").is_some());
        assert!(runtime.find("header-session-tab").is_some());
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("New Research"))
        );

        click(&mut runtime, "header-session-tab");
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(id.to_string().as_str())
        );
        assert!(runtime.state.new_research_prompt.text.is_empty());
        runtime.state.new_research_prompt = TextEdit::new("New example draft");
        click(&mut runtime, "header-view-tab");
        runtime.state.session_error = "Invalid app-server session detail".into();
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Workspace(id, WorkspaceTab::Surfaces)
        );
        click(&mut runtime, "header-session-tab");
        assert_eq!(runtime.state.new_research_prompt.text, "New example draft");
        assert!(runtime.state.session_error.is_empty());
    }

    #[test]
    fn starting_fresh_research_detaches_a_pending_first_turn() {
        let mut state = visual_preview::fixture("surfaces");
        state.session_busy = true;
        state.session_pending_prompt = Some("Synthetic pending prompt".into());
        let generation = state.session_generation;
        state.start_new_research();
        assert_ne!(state.session_generation, generation);
        assert!(!state.session_busy);
        assert!(state.session_pending_prompt.is_none());
        state.finish_session_turn(generation, Err("Invalid app-server session detail".into()));
        assert!(state.session_error.is_empty());
    }

    #[test]
    fn workspace_header_uses_open_workspace_when_another_session_is_active() {
        let mut state = visual_preview::fixture("session");
        let other_id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000002").unwrap();
        let mut other = state.workspaces[0].clone();
        other.id = other_id.to_string();
        other.name = "Example second workspace".to_owned();
        state.workspaces.push(other);
        state.primary_view = PrimaryView::Workspace;
        state.workspace_id = Some(other_id);
        state.workspace_tab = WorkspaceTab::Rules;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert_eq!(
            workspace(&runtime.state),
            Some((other_id, WorkspaceTab::Rules))
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("New Research"))
        );
        click(&mut runtime, "header-session-tab");
        assert!(runtime.state.active_session.is_none());
        assert_eq!(
            runtime.state.new_research_workspace_id.as_deref(),
            Some(other_id.to_string().as_str())
        );
    }

    #[test]
    fn research_header_tabs_fit_all_themes_and_existing_sessions() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            for scene in ["research", "session"] {
                let mut state = visual_preview::fixture(scene);
                state.appearance.theme = theme;
                state.appearance.text_size = TextSize::ExtraLarge;
                let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                let (area, _) = runtime.presented("header-title").unwrap();
                let (left, _) = runtime.presented("header-view-tab").unwrap();
                let (right, _) = runtime.presented("header-session-tab").unwrap();
                assert!(left[0] >= area[0] && left[0] + left[2] <= right[0]);
                assert!(
                    right[0] + right[2] <= area[0] + area[2] + 1.0,
                    "{scene}: {right:?}, {area:?}"
                );
                let label = if scene == "session" {
                    "Main Agent"
                } else {
                    "New Research"
                };
                assert!(
                    runtime
                        .elements()
                        .iter()
                        .any(|item| item.text.as_deref() == Some(label))
                );
                click(&mut runtime, "header-view-tab");
                click(&mut runtime, "header-session-tab");
                assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
                assert_eq!(runtime.state.active_session.is_some(), scene == "session");
            }
        }
    }

    #[test]
    fn main_agent_tab_shows_fading_session_title() {
        let mut state = visual_preview::fixture("session");
        let title = "Synthetic session title that extends well beyond the available tab width";
        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .title = title.to_owned();
        let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (tab, _) = runtime.presented("header-session-tab").unwrap();
        let (text_rect, _) = runtime.presented("header-session-title").unwrap();
        assert!(text_rect[0] >= tab[0]);
        assert!(text_rect[0] + text_rect[2] <= tab[0] + tab[2] + 1.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some(title))
        );
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("Inactive"))
        );
    }

    #[test]
    fn workspace_tab_only_expands_for_long_names() {
        let mut short = visual_preview::fixture("session");
        for workspace in &mut short.workspaces {
            workspace.name = "Example".to_owned();
        }
        let mut short = Runtime::new(short, view, (1100.0, 720.0), Env::new(true, 1.0));
        short.frame(0.0);
        let (short_tab, _) = short.presented("header-view-tab").unwrap();
        assert!((short_tab[2] - HEADER_TAB_WIDTH).abs() < 1.0);

        let mut long = visual_preview::fixture("session");
        for workspace in &mut long.workspaces {
            workspace.name = "Example research workspace with a long name".to_owned();
        }
        let mut long = Runtime::new(long, view, (1100.0, 720.0), Env::new(true, 1.0));
        long.frame(0.0);
        let (long_tab, _) = long.presented("header-view-tab").unwrap();
        let (session_tab, _) = long.presented("header-session-tab").unwrap();
        assert!(long_tab[2] > short_tab[2]);
        assert!(long_tab[2] <= WORKSPACE_TAB_MAX_WIDTH + 1.0);
        assert!(long_tab[0] + long_tab[2] <= session_tab[0]);
    }
}
