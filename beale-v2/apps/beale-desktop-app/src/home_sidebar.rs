use crate::design::{FadeText, SIDENAV_ACTIVE_FOREGROUND};
use rune::{Align, Color, El, Icon, ScrollSpec, Side, col, el, icon, row, text};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::icons::{
    ARCHIVE, CHAT_BUBBLE, CHEVRON_DOWN, CHEVRON_UP, FOLDER_OPEN, NEW_RESEARCH, PLUS, QUICK_CHAT,
    SEARCH,
};
use crate::{
    SelectionMenu, State, ThemeStyle, design::SIDENAV_ROW_HEIGHT, form_button, modal_dialog,
    start_session_archive, start_session_load, toggle_selection_menu, ui_font,
    workspace_creation::display_directory,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum HomeCollection {
    #[default]
    Workspaces,
    Tasks,
}

impl HomeCollection {
    pub(crate) const ALL: [Self; 2] = [Self::Workspaces, Self::Tasks];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Workspaces => "workspaces",
            Self::Tasks => "tasks",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Workspaces => "Workspaces",
            Self::Tasks => "Tasks",
        }
    }
}

pub(crate) fn tasks_enabled(state: &State) -> bool {
    state
        .features
        .iter()
        .any(|feature| feature.id == beale_contracts::swarm::FEATURE_ID && feature.enabled)
}

pub(crate) fn collection(state: &State) -> HomeCollection {
    if tasks_enabled(state) {
        state.home_collection
    } else {
        HomeCollection::Workspaces
    }
}
pub(crate) fn select_collection(state: &mut State, value: HomeCollection) {
    state.home_collection = value;
    crate::tasks_view::start_load(state);
}

struct SidebarAction {
    key: &'static str,
    label: &'static str,
    icon: &'static Icon,
    action: Option<fn(&mut State)>,
}

const PRIMARY_ACTIONS: [SidebarAction; 2] = [
    SidebarAction {
        key: "home-new-research",
        label: "New Research",
        icon: &NEW_RESEARCH,
        action: Some(State::start_new_research),
    },
    SidebarAction {
        key: "home-quick-chat",
        label: "Quick Chat",
        icon: &QUICK_CHAT,
        action: Some(State::open_quick_chat),
    },
];

const SEARCH_WORKSPACES: SidebarAction = SidebarAction {
    key: "home-search-workspaces",
    label: "Search sessions",
    icon: &SEARCH,
    action: None,
};

const NEW_TASK: SidebarAction = SidebarAction {
    key: "home-add-task",
    label: "New Task",
    icon: &PLUS,
    action: Some(crate::task_form::open),
};

const NEW_WORKSPACE: SidebarAction = SidebarAction {
    key: "home-add-workspace",
    label: "New Workspace",
    icon: &PLUS,
    action: Some(State::start_workspace_creation),
};

struct HomeSidebarSpec {
    empty_workspaces: &'static str,
}

const HOME_SIDEBAR: HomeSidebarSpec = HomeSidebarSpec {
    empty_workspaces: "No workspaces yet",
};

fn primary_action(spec: &SidebarAction, state: &State, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let available = spec.action.is_some();
    let selected = spec.key == "home-new-research"
        && state.primary_view == crate::PrimaryView::NewResearch
        && (collection(state) != HomeCollection::Workspaces
            || state.selected_research_workspace().is_none());
    let mut button = row()
        .key(spec.key)
        .role("button")
        .label(if available {
            spec.label.to_owned()
        } else {
            format!("{} unavailable", spec.label)
        })
        .w_full()
        .h(SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(12.0)
        .radius(8.0)
        .fill(if selected {
            color("#303030")
        } else {
            rune::Color::TRANSPARENT
        })
        .child(icon(spec.icon, 16.0).color(color(if selected {
            SIDENAV_ACTIVE_FOREGROUND
        } else if available {
            "#bdbdbd"
        } else {
            "#777777"
        })))
        .child(
            text(spec.label)
                .font(ui_font(14.0, if selected { 550.0 } else { 400.0 }))
                .color(color(if selected {
                    SIDENAV_ACTIVE_FOREGROUND
                } else if available {
                    "#dddddd"
                } else {
                    "#888888"
                })),
        );
    if let Some(action) = spec.action {
        button = button.hover(color("#282828")).on_press(action);
    }
    button
}

fn workspace_action(spec: &SidebarAction, theme: ThemeStyle<'_>) -> El {
    let mut button = row()
        .key(spec.key)
        .role("button")
        .label(if spec.action.is_some() {
            spec.label.to_owned()
        } else {
            format!("{} unavailable", spec.label)
        })
        .size(26.0, 26.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .child(
            icon(spec.icon, 15.0).color(theme.color(if spec.action.is_some() {
                "#bdbdbd"
            } else {
                "#777777"
            })),
        );
    if let Some(action) = spec.action {
        button = button.hover(theme.color("#414141")).on_press(action);
    }
    button
}

fn session_row(key: String, label: &str, italic: bool, active: bool, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let font = ui_font(14.0, if active { 550.0 } else { 400.0 });
    let label_text = text(label.to_owned())
        .font(if italic { font.italic() } else { font })
        .color(color(if active {
            SIDENAV_ACTIVE_FOREGROUND
        } else {
            "#b8b8b8"
        }))
        .min_w(0.0)
        .fade_truncate()
        .help_when_truncated(label.to_owned());
    row()
        .key(key)
        .role("button")
        .label(label.to_owned())
        .w_full()
        .h(SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(10.0)
        .radius(8.0)
        .continuous_corners()
        .fill(if active {
            color("#303030")
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(color("#282828"))
        .child(el().size(15.0, 15.0))
        .child(label_text)
}

fn activity_pill(
    key: String,
    count: u32,
    singular: &'static str,
    plural: &'static str,
    workspace_id: uuid::Uuid,
    tab: crate::workspace_view::WorkspaceTab,
    theme: ThemeStyle<'_>,
) -> El {
    let label = format!("+{count} {}", if count == 1 { singular } else { plural });
    el().key(key)
        .role("button")
        .label(format!("Open {label}"))
        .help(label.clone())
        .h(20.0)
        .px(6.0)
        .center()
        .radius(7.0)
        .continuous_corners()
        .fill(theme.color("#254d3a"))
        .hover(theme.color("#32694d"))
        .on_press(move |state: &mut State| {
            state.navigate_to(crate::ViewLocation::Workspace(workspace_id, tab));
        })
        .child(
            text(label)
                .font(ui_font(10.0, 600.0))
                .color(theme.color("#e4f5e9")),
        )
}

pub(crate) fn render(state: &State, width: f32, theme: ThemeStyle<'_>) -> El {
    let color = |value| theme.color(value);
    let collection_header_height = 28.0;
    let mut primary = col().w_full().mb(5.0).gap(2.0);
    for spec in &PRIMARY_ACTIONS {
        primary = primary.child(primary_action(spec, state, theme));
    }
    let collection_open = state.selection_menu == Some(SelectionMenu::HomeCollection);
    let collection_control = row()
        .key("home-collection-control")
        .role("button")
        .label(format!(
            "Choose sidebar collection: {}",
            collection(state).label()
        ))
        .h(26.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .radius(8.0)
        .continuous_corners()
        .fill(if collection_open {
            color("#303030")
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(color("#414141"))
        .child(
            text(collection(state).label())
                .font(ui_font(13.0, 400.0))
                .color(color("#969696")),
        )
        .child(
            icon(
                if collection_open {
                    &CHEVRON_UP
                } else {
                    &CHEVRON_DOWN
                },
                13.0,
            )
            .color(color("#969696")),
        )
        .on_press(|state| {
            if tasks_enabled(state) {
                toggle_selection_menu(state, SelectionMenu::HomeCollection);
            }
        });
    let collection_control = if tasks_enabled(state) {
        collection_control
    } else {
        row()
            .key("home-workspaces-label")
            .h(26.0)
            .px(8.0)
            .center_y()
            .child(
                text("Workspaces")
                    .font(ui_font(13.0, 400.0))
                    .color(color("#969696")),
            )
    };
    let mut header = row()
        .key("home-collection-header")
        .w_full()
        .h(collection_header_height)
        .center_y()
        .child(collection_control)
        .child(el().grow(1.0));
    if collection(state) == HomeCollection::Workspaces {
        header = header
            .gap(4.0)
            .child(workspace_action(&NEW_WORKSPACE, theme))
            .child(workspace_action(&SEARCH_WORKSPACES, theme));
    } else {
        header = header.child(workspace_action(&NEW_TASK, theme));
    }
    let selected_collection = collection(state);
    let mut collection = col()
        .key("home-collection")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pr(12.0)
        .pt(6.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(6.0);
    if selected_collection == HomeCollection::Workspaces && state.workspaces.is_empty() {
        let label = if !state.workspace_list_error.is_empty() {
            "Workspaces unavailable"
        } else if state.workspace_list_loaded {
            HOME_SIDEBAR.empty_workspaces
        } else if matches!(state.connection, crate::ConnectionStatus::Connected { .. }) {
            "Loading workspaces…"
        } else {
            HOME_SIDEBAR.empty_workspaces
        };
        collection = collection.child(
            row().h(collection_header_height).center_y().pl(8.0).child(
                text(label)
                    .key("home-workspaces-empty")
                    .font(ui_font(13.0, 400.0))
                    .color(color("#969696")),
            ),
        );
    } else if selected_collection == HomeCollection::Workspaces {
        let new_session_workspace = (state.primary_view == crate::PrimaryView::NewResearch
            && state.active_session.is_none()
            && state.session_loading_id.is_none())
        .then(|| {
            state
                .selected_research_workspace()
                .map(|item| item.id.as_str())
        })
        .flatten();
        for workspace in &state.workspaces {
            let id = uuid::Uuid::parse_str(&workspace.id).ok();
            let selected =
                state.primary_view == crate::PrimaryView::Workspace && state.workspace_id == id;
            let mut opener = row()
                .key(format!("home-workspace-open-{}", workspace.id))
                .role("button")
                .label(format!("Open {}", workspace.name))
                .grow(1.0)
                .min_w(0.0)
                .h(SIDENAV_ROW_HEIGHT)
                .center_y()
                .gap(10.0)
                .child(crate::workspace_logo::mark(
                    Some(workspace),
                    15.0,
                    color(if selected {
                        SIDENAV_ACTIVE_FOREGROUND
                    } else {
                        "#9d9d9d"
                    }),
                ))
                .child(
                    text(workspace.name.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .font(ui_font(14.0, if selected { 550.0 } else { 400.0 }))
                        .color(color(if selected {
                            SIDENAV_ACTIVE_FOREGROUND
                        } else {
                            "#dddddd"
                        }))
                        .fade_truncate(),
                );
            if let Some(id) = id {
                opener = opener.on_press(move |state: &mut State| state.open_workspace(id));
            }
            let item = row()
                .key(format!("home-workspace-{}", workspace.id))
                .role("group")
                .label(workspace.name.clone())
                .w_full()
                .h(SIDENAV_ROW_HEIGHT)
                .px(4.0)
                .center_y()
                .gap(4.0)
                .radius(8.0)
                .continuous_corners()
                .hover_group()
                .on_hover_change({
                    let workspace_id = workspace.id.clone();
                    move |state: &mut State, inside, _| {
                        if inside {
                            state.hovered_workspace_id = Some(workspace_id.clone());
                            state.hovered_session_id = None;
                        } else if state.hovered_workspace_id.as_deref()
                            == Some(workspace_id.as_str())
                        {
                            state.hovered_workspace_id = None;
                        }
                    }
                })
                .hover_delays(Duration::from_millis(250), Duration::ZERO)
                .hover(color("#282828"))
                .fill(if selected {
                    color("#303030")
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(opener)
                .child(
                    el().key(format!("home-new-research-{}", workspace.id))
                        .role("button")
                        .label(format!("Start new research in {}", workspace.name))
                        .help("New Research")
                        .size(26.0, 26.0)
                        .center()
                        .radius(8.0)
                        .continuous_corners()
                        .group_opacity(0.0, 1.0)
                        .hover(color("#303030"))
                        .on_press({
                            let workspace_id = workspace.id.clone();
                            move |state: &mut State| {
                                state.start_new_research_in_workspace(workspace_id.clone())
                            }
                        })
                        .child(icon(&NEW_RESEARCH, 14.0).color(color("#bdbdbd"))),
                );
            let mut group = col().w_full().gap(1.0).child(item);
            if new_session_workspace == Some(workspace.id.as_str()) {
                group = group.child(
                    session_row(
                        format!("home-session-{}", workspace.id),
                        "New Research",
                        true,
                        true,
                        theme,
                    )
                    .label(format!("New Research in {}", workspace.name))
                    .on_press(State::start_new_research),
                );
            }
            let sessions: Vec<_> = state
                .session_summaries
                .iter()
                .filter(|session| session.workspace_id == workspace.id)
                .collect();
            if sessions.is_empty() {
                group = group.child(
                    row()
                        .key(format!("home-session-empty-{}", workspace.id))
                        .inert()
                        .w_full()
                        .h(SIDENAV_ROW_HEIGHT)
                        .px(4.0)
                        .center_y()
                        .gap(10.0)
                        .child(el().size(15.0, 15.0))
                        .child(
                            text("No Sessions")
                                .key(format!("home-session-empty-label-{}", workspace.id))
                                .font(ui_font(13.0, 400.0))
                                .color(color("#777777")),
                        ),
                );
            }
            let expanded = state.expanded_session_workspaces.contains(&workspace.id);
            for session in sessions.iter().take(if expanded { usize::MAX } else { 5 }) {
                let session_id = session.id.clone();
                let active = state.primary_view == crate::PrimaryView::NewResearch
                    && (state.session_loading_id.as_deref() == Some(session.id.as_str())
                        || state
                            .active_session
                            .as_ref()
                            .and_then(|detail| detail.summary.as_ref())
                            .is_some_and(|summary| summary.id == session.id));
                let opener = session_row(
                    format!("home-session-{}", session.id),
                    &session.title,
                    false,
                    active,
                    theme,
                )
                .grow(1.0)
                .min_w(0.0)
                .fill(Color::TRANSPARENT)
                .hover(Color::TRANSPARENT)
                .on_press(move |state: &mut State| {
                    if state
                        .active_session
                        .as_ref()
                        .and_then(|detail| detail.summary.as_ref())
                        .is_some_and(|summary| summary.id == session_id)
                    {
                        state.navigate_to(crate::ViewLocation::NewResearch);
                    } else {
                        start_session_load(state, session_id.clone());
                    }
                });
                let archive_id = session.id.clone();
                let hover_id = session.id.clone();
                let mut session_container = row()
                    .key(format!("home-session-container-{}", session.id))
                    .w_full()
                    .center_y()
                    .gap(3.0)
                    .radius(8.0)
                    .continuous_corners()
                    .fill(if active {
                        color("#303030")
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(color("#282828"))
                    .hover_group()
                    .on_hover_change(move |state: &mut State, inside, _| {
                        if inside {
                            state.hovered_session_id = Some(hover_id.clone());
                            state.hovered_workspace_id = None;
                        } else if state.hovered_session_id.as_deref() == Some(hover_id.as_str()) {
                            state.hovered_session_id = None;
                        }
                    })
                    .hover_delays(Duration::from_millis(250), Duration::ZERO)
                    .child(opener);
                if let Some(id) = id {
                    let findings = if crate::extensions_view::findings_enabled(state, &workspace.id)
                    {
                        state
                            .session_checks
                            .unread(session, crate::home_activity::Kind::Findings)
                    } else {
                        0
                    };
                    let surfaces = if crate::extensions_view::surfaces_enabled(state, &workspace.id)
                    {
                        state
                            .session_checks
                            .unread(session, crate::home_activity::Kind::Surfaces)
                    } else {
                        0
                    };
                    if findings > 0 {
                        session_container = session_container.child(activity_pill(
                            format!("home-session-findings-{}", session.id),
                            findings,
                            "Finding",
                            "Findings",
                            id,
                            crate::workspace_view::WorkspaceTab::Findings,
                            theme,
                        ));
                    }
                    if surfaces > 0 {
                        session_container = session_container.child(activity_pill(
                            format!("home-session-surfaces-{}", session.id),
                            surfaces,
                            "Surface",
                            "Surfaces",
                            id,
                            crate::workspace_view::WorkspaceTab::Surfaces,
                            theme,
                        ));
                    }
                }
                if state.hovered_session_id.as_deref() == Some(session.id.as_str()) {
                    session_container = session_container.child(
                        el().key(format!("home-archive-session-{}", session.id))
                            .role("button")
                            .label(format!("Archive {}", session.title))
                            .help("Archive Session")
                            .size(26.0, 26.0)
                            .center()
                            .radius(8.0)
                            .continuous_corners()
                            .fill(color("#282828"))
                            .hover(color("#303030"))
                            .on_press(move |state: &mut State| {
                                state.archive_session_id = Some(archive_id.clone());
                                state.archive_session_error.clear();
                            })
                            .child(icon(&ARCHIVE, 15.0).color(color("#bdbdbd"))),
                    );
                }
                group = group.child(session_container);
            }
            if sessions.len() > 5 {
                let workspace_id = workspace.id.clone();
                let label = if expanded { "Show less" } else { "Show more" };
                group = group.child(
                    row()
                        .key(format!("home-session-toggle-{}", workspace.id))
                        .role("button")
                        .label(label)
                        .w_full()
                        .h(SIDENAV_ROW_HEIGHT)
                        .px(4.0)
                        .center_y()
                        .gap(10.0)
                        .radius(8.0)
                        .hover(color("#282828"))
                        .on_press(move |state: &mut State| {
                            if !state.expanded_session_workspaces.remove(&workspace_id) {
                                state
                                    .expanded_session_workspaces
                                    .insert(workspace_id.clone());
                            }
                        })
                        .child(el().size(15.0, 15.0))
                        .child(
                            text(label)
                                .font(ui_font(13.0, 400.0))
                                .color(color("#969696")),
                        ),
                );
            }
            collection = collection.child(group);
        }
    } else {
        collection = collection.child(crate::tasks_view::sidebar(state, theme));
    }
    if selected_collection == HomeCollection::Workspaces && !state.workspace_list_error.is_empty() {
        collection = collection.child(
            text(state.workspace_list_error.clone())
                .key("home-workspaces-error")
                .font(ui_font(13.0, 400.0))
                .color(color("#e07676"))
                .ml(8.0)
                .wrap(),
        );
    }
    let scroll_watch = state.sidenav_scrolls.home.clone();
    let scroll_bar = scroll_watch.clone();
    col()
        .key("home-sidenav")
        .role("navigation")
        .label("Home sidebar")
        .w(width)
        .h_full()
        .pt(10.0)
        .child(primary.pl(12.0).pr(12.0))
        .child(header.pl(12.0).pr(12.0))
        .child(
            el().key("home-collection-bottom-divider")
                .w_full()
                .h(1.0)
                .fill(color("#3a3a3a"))
                .live_opacity(scroll_watch.overflow_opacity()),
        )
        .child(
            col()
                .key("home-collection-shell")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pl(12.0)
                .child(
                    collection
                        .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                        .on_wheel(|state: &mut State, event, tx| {
                            state.sidenav_scrolls.home.wheel(event, tx)
                        }),
                )
                .child(scroll_bar.bar(theme)),
        )
        .child(if selected_collection == HomeCollection::Tasks {
            crate::tasks_view::filters(state, theme)
        } else {
            el()
        })
}

pub(crate) fn time_since_last_message(last_message_at_ms: u64) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let seconds = now_ms.saturating_sub(u128::from(last_message_at_ms)) / 1_000;
    match seconds {
        0..60 => "now".to_owned(),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        86_400..604_800 => format!("{}d", seconds / 86_400),
        _ => format!("{}w", seconds / 604_800),
    }
}

pub(crate) fn session_tooltip(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let session_id = state.hovered_session_id.as_deref()?;
    let session = state
        .session_summaries
        .iter()
        .find(|item| item.id == session_id)?;
    let workspace = state
        .workspaces
        .iter()
        .find(|item| item.id == session.workspace_id)?;
    Some(
        col()
            .key("home-session-tooltip")
            .inert()
            .w(320.0)
            .gap(7.0)
            .px(12.0)
            .py(10.0)
            .radius(12.0)
            .continuous_corners()
            .fill(theme.color("#292929"))
            .shadow(5.0, 16.0, Color::BLACK.alpha(0.45))
            .child(
                row()
                    .w_full()
                    .items_start()
                    .gap(12.0)
                    .child(
                        text(session.title.clone())
                            .key("home-session-tooltip-title")
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap()
                            .font(ui_font(13.0, 550.0))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(
                        text(time_since_last_message(session.last_message_at_ms))
                            .key("home-session-tooltip-age")
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#b8b8b8")),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        crate::workspace_logo::mark(Some(workspace), 13.0, theme.color("#b8b8b8"))
                            .key("home-session-tooltip-workspace-icon"),
                    )
                    .child(
                        text(workspace.name.clone())
                            .key("home-session-tooltip-workspace")
                            .grow(1.0)
                            .min_w(0.0)
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#b8b8b8"))
                            .wrap(),
                    ),
            )
            .anchored_fit(
                format!("home-session-{session_id}"),
                Side::Right,
                Align::Start,
                20.0,
            ),
    )
}

pub(crate) fn workspace_tooltip(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let workspace_id = state.hovered_workspace_id.as_deref()?;
    let workspace = state
        .workspaces
        .iter()
        .find(|item| item.id == workspace_id)?;
    let session_count = state
        .session_summaries
        .iter()
        .filter(|session| session.workspace_id == workspace_id)
        .count();
    Some(
        col()
            .key("home-workspace-tooltip")
            .inert()
            .w(320.0)
            .gap(7.0)
            .px(12.0)
            .py(10.0)
            .radius(12.0)
            .continuous_corners()
            .fill(theme.color("#292929"))
            .shadow(5.0, 16.0, Color::BLACK.alpha(0.45))
            .child(
                text(workspace.name.clone())
                    .key("home-workspace-tooltip-name")
                    .w_full()
                    .wrap()
                    .font(ui_font(13.0, 550.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        icon(&CHAT_BUBBLE, 13.0)
                            .key("home-workspace-tooltip-sessions-icon")
                            .color(theme.color("#b8b8b8")),
                    )
                    .child(
                        text(format!(
                            "{session_count} {}",
                            if session_count == 1 {
                                "session"
                            } else {
                                "sessions"
                            }
                        ))
                        .key("home-workspace-tooltip-sessions")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#b8b8b8")),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        icon(&FOLDER_OPEN, 13.0)
                            .key("home-workspace-tooltip-directory-icon")
                            .color(theme.color("#b8b8b8")),
                    )
                    .child(
                        text(display_directory(&workspace.directory))
                            .key("home-workspace-tooltip-directory")
                            .grow(1.0)
                            .min_w(0.0)
                            .fade_truncate()
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#b8b8b8")),
                    ),
            )
            .anchored_fit(
                format!("home-workspace-{workspace_id}"),
                Side::Right,
                Align::Start,
                20.0,
            ),
    )
}

fn close_archive_dialog(state: &mut State) {
    if !state.archive_session_busy {
        state.archive_session_id = None;
        state.archive_session_error.clear();
    }
}

pub(crate) fn archive_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let title = state
        .archive_session_id
        .as_deref()
        .and_then(|id| {
            state
                .session_summaries
                .iter()
                .find(|session| session.id == id)
        })
        .map_or("This session", |session| session.title.as_str());
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            text(title.to_owned())
                .w_full()
                .fade_truncate()
                .font(ui_font(14.0, 500.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            text("Archive this session? It will leave the workspace sidebar.")
                .w_full()
                .wrap()
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#b8b8b8")),
        );
    if !state.archive_session_error.is_empty() {
        body = body.child(
            text(state.archive_session_error.clone())
                .w_full()
                .wrap()
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let mut actions = row().w_full().gap(8.0).child(el().grow(1.0)).child(
        form_button("Cancel", theme)
            .key("home-session-archive-cancel")
            .on_press(close_archive_dialog),
    );
    let mut confirm = form_button(
        if state.archive_session_busy {
            "Archiving..."
        } else {
            "Archive Session"
        },
        theme,
    )
    .key("home-session-archive-confirm")
    .fill(theme.color("#e07676").alpha(0.14))
    .hover(theme.color("#e07676").alpha(0.22));
    if !state.archive_session_busy {
        confirm = confirm.on_press(start_session_archive);
    }
    actions = actions.child(confirm);
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "home-session-archive-dialog",
            title: "Archive Session?",
            width: 480.0,
            focus_return: "home-collection-control",
        },
        body,
        actions,
        theme,
        close_archive_dialog,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn session_activity_pills_sit_right_of_title_and_open_independent_views() {
        let mut state = crate::visual_preview::fixture("home");
        let session_id = state.session_summaries[0].id.clone();
        state.session_summaries[0].finding_creations = 1;
        state.session_summaries[0].surface_creations = 2;
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let title_key = format!("home-session-{session_id}");
        let findings_key = format!("home-session-findings-{session_id}");
        let surfaces_key = format!("home-session-surfaces-{session_id}");
        let (title, _) = runtime.presented(&title_key).unwrap();
        let (findings, _) = runtime.presented(&findings_key).unwrap();
        let (surfaces, _) = runtime.presented(&surfaces_key).unwrap();
        assert!(findings[0] >= title[0] + title[2]);
        assert!(surfaces[0] >= findings[0] + findings[2]);
        assert!((findings[1] - title[1]).abs() < SIDENAV_ROW_HEIGHT);

        let (x, y) = runtime.find(&findings_key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_tab,
            crate::workspace_view::WorkspaceTab::Findings
        );
        assert_eq!(
            runtime.state.session_checks.unread(
                &runtime.state.session_summaries[0],
                crate::home_activity::Kind::Findings
            ),
            0
        );
        assert_eq!(
            runtime.state.session_checks.unread(
                &runtime.state.session_summaries[0],
                crate::home_activity::Kind::Surfaces
            ),
            2
        );
        runtime.state.navigate_to(crate::ViewLocation::Home);
        runtime.frame(2.0);
        assert!(runtime.find(&findings_key).is_none());
        assert!(runtime.find(&surfaces_key).is_some());
        let (x, y) = runtime.find(&surfaces_key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(3.0);
        assert_eq!(
            runtime.state.workspace_tab,
            crate::workspace_view::WorkspaceTab::Surfaces
        );
        assert_eq!(
            runtime.state.session_checks.unread(
                &runtime.state.session_summaries[0],
                crate::home_activity::Kind::Surfaces
            ),
            0
        );
    }

    #[test]
    fn session_activity_pills_respect_each_optional_feature() {
        let render_keys = |findings_enabled: bool, surfaces_enabled: bool| {
            let mut state = crate::visual_preview::fixture("home");
            let session_id = state.session_summaries[0].id.clone();
            state.session_summaries[0].finding_creations = 1;
            state.session_summaries[0].surface_creations = 1;
            state
                .features
                .iter_mut()
                .find(|feature| feature.id == beale_findings::FEATURE_ID)
                .unwrap()
                .enabled = findings_enabled;
            state
                .features
                .iter_mut()
                .find(|feature| feature.id == beale_surfaces::FEATURE_ID)
                .unwrap()
                .enabled = surfaces_enabled;
            let mut runtime =
                Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            (
                runtime
                    .find(&format!("home-session-findings-{session_id}"))
                    .is_some(),
                runtime
                    .find(&format!("home-session-surfaces-{session_id}"))
                    .is_some(),
            )
        };
        assert_eq!(render_keys(true, true), (true, true));
        assert_eq!(render_keys(false, true), (false, true));
        assert_eq!(render_keys(false, false), (false, false));
        assert_eq!(render_keys(true, false), (true, false));
    }

    #[test]
    fn tasks_selector_requires_enabled_swarm_and_stale_selection_shows_workspaces() {
        let mut state = State {
            home_collection: HomeCollection::Tasks,
            ..Default::default()
        };
        state.features.clear();
        assert_eq!(collection(&state), HomeCollection::Workspaces);
        assert!(crate::selection_menu_items(&state, SelectionMenu::HomeCollection).is_empty());
        state.features.push(crate::extensions_view::FeatureEntry {
            id: beale_contracts::swarm::FEATURE_ID.into(),
            name: "Swarm".into(),
            description: String::new(),
            enabled: true,
            has_prompt_extension: true,
            tool_count: 3,
            workspace_ids: vec![],
            all_workspaces: true,
        });
        assert_eq!(collection(&state), HomeCollection::Tasks);
        assert_eq!(
            crate::selection_menu_items(&state, SelectionMenu::HomeCollection).len(),
            2
        );
        state.features[0].enabled = false;
        assert_eq!(collection(&state), HomeCollection::Workspaces);
        assert!(crate::selection_menu_items(&state, SelectionMenu::HomeCollection).is_empty());
    }

    #[test]
    fn last_message_age_is_compact() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert_eq!(time_since_last_message(now), "now");
        assert_eq!(time_since_last_message(now - 7_800_000), "2h");
        assert_eq!(time_since_last_message(now - 259_200_000), "3d");
    }
}
