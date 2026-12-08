//! Workspace, session, and enabled Swarm destinations share persistent header tabs.
use crate::design::FadeText;
use crate::{
    PrimaryView, State, ThemeStyle, ViewLocation, icons, ui_font, workspace_view::WorkspaceTab,
};
use rune::{El, Icon, Spring, Transition, el, icon, row, text};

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

const DEFAULT_TAB_MAX_WIDTH: f32 = 240.0;
const WORKSPACE_TAB_MAX_WIDTH: f32 = 360.0;
const TAB_SEPARATOR_INSET: f32 = 3.0;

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
        .grow(1.0)
        .max_w(DEFAULT_TAB_MAX_WIDTH)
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

pub(crate) fn tabs(state: &State, theme: ThemeStyle<'_>, _window_width: f32) -> Option<El> {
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
            detail
                .compute
                .as_ref()
                .is_some_and(|compute| compute.swarm_configuration == "subagents")
        })
    } else {
        state.new_research_workspace_id.as_deref() == Some(workspace_id.as_str())
            && state.new_research_swarm == crate::new_research::SwarmConfiguration::Subagents
    };
    let show_swarm = swarm_enabled && swarm_selected;

    let session_label = if started {
        "Main Agent"
    } else {
        "New Research"
    };

    let next_tab_active = !in_workspace && !state.session_swarm_graph_open;
    let next_tab_key = Some("header-session-tab".to_owned());
    let workspace_tab_max_width = {
        let name_width = rune::text::measure(name, &[], ui_font(13.0, 500.0), None).0;
        let section_width = rune::text::measure(section.label(), &[], ui_font(13.0, 400.0), None).0;
        (name_width + section_width + 72.0).clamp(DEFAULT_TAB_MAX_WIDTH, WORKSPACE_TAB_MAX_WIDTH)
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
    .max_w(workspace_tab_max_width)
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
        .grow(1.0)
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
                    state.navigate_to(ViewLocation::NewResearch);
                }
            }),
        );
    }
    if show_swarm {
        tabs = tabs.child(
            tab(
                "header-swarm-tab",
                "Swarm, Classic Subagents",
                Some(&icons::AGENT),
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
                text("Classic Subagents")
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#aaaaaa")),
            )
            .on_press(|state: &mut State| {
                state.navigate_to(ViewLocation::Swarm);
                crate::session_sidenav::start_execution_load(state);
                crate::swarm_graph::start_object_counts_load(state);
                crate::swarm_graph::start_board_load(state);
            }),
        );
    }
    Some(tabs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppearanceTheme, TextSize, view, visual_preview};
    use rune::{Env, Runtime, TextEdit};

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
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
        assert_eq!(
            runtime.state.view_location(),
            ViewLocation::Workspace(id, WorkspaceTab::Surfaces)
        );
        click(&mut runtime, "header-session-tab");
        assert_eq!(runtime.state.new_research_prompt.text, "New example draft");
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
        assert!(short_tab[2] <= DEFAULT_TAB_MAX_WIDTH + 1.0);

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
