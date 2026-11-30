//! Workspace and session destinations share a persistent pair of header tabs.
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
        .hover(theme.color("#303030"))
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.hovered_header_tab = Some(hover_key.clone());
            } else if state.hovered_header_tab.as_deref() == Some(hover_key.as_str()) {
                state.hovered_header_tab = None;
            }
        });
    if active {
        item = item
            .fill(theme.color("#303030"))
            .border(1.0, theme.color("#3a3a3a"));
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

fn role_tab_label(role: beale_swarms::ProfileId, narrow: bool) -> &'static str {
    match role {
        beale_swarms::ProfileId::DiscoveryHarness | beale_swarms::ProfileId::Discovery => {
            if narrow { "Disc" } else { "Discovery" }
        }
        beale_swarms::ProfileId::ValidationSystem | beale_swarms::ProfileId::Validation => {
            if narrow { "Valid" } else { "Validation" }
        }
        beale_swarms::ProfileId::Reporter => {
            if narrow {
                "Report"
            } else {
                "Reporter"
            }
        }
        beale_swarms::ProfileId::PatchGeneration => "Patch",
        _ => role.label(),
    }
}

pub(crate) fn swarm_definition(
    state: &State,
    swarm_id: &str,
) -> Option<std::sync::Arc<beale_swarms::SwarmDefinition>> {
    match state
        .active_session
        .as_ref()
        .filter(|detail| detail.swarm_id == swarm_id)
    {
        Some(detail) => crate::sessions::swarm_definition(detail),
        None => beale_swarms::swarm_definition(swarm_id),
    }
}

pub(crate) fn selected_role(state: &State, swarm_id: &str) -> String {
    let Some(graph) = swarm_definition(state, swarm_id) else {
        return "main".to_owned();
    };
    graph
        .nodes
        .iter()
        .copied()
        .filter(|role| graph.is_top_level(*role))
        .find(|role| role.id() == state.session_agent_role)
        .or_else(|| graph.entry_role())
        .unwrap_or(beale_swarms::ProfileId::Leader)
        .id()
        .to_owned()
}

pub(crate) fn sync_model_for_role(state: &mut State, role: &str) {
    let model = state.active_session.as_ref().and_then(|detail| {
        detail
            .swarm_models
            .iter()
            .find(|model| model.node_id == role)
            .or_else(|| {
                crate::sessions::swarm_definition(detail)
                    .and_then(|graph| graph.entry_role())
                    .and_then(|entry| {
                        detail
                            .swarm_models
                            .iter()
                            .find(|model| model.node_id == entry.id())
                    })
            })
            .cloned()
    });
    if let Some(model) = model
        && let (Ok(provider_id), Ok(method)) = (
            beale_contracts::v1::ProviderId::try_from(model.provider),
            beale_contracts::v1::AuthMethod::try_from(model.method),
        )
        && let Some(provider) = crate::Provider::from_id(provider_id)
    {
        state.new_research_model = Some(crate::new_research::ModelSelection {
            provider,
            method,
            id: model.model,
        });
    }
}

fn agent_activity_label(state: &State, role: &str, working: bool) -> String {
    let active_subagents = crate::session_sidenav::subagent_entries(
        state.active_session.as_ref(),
        &state.session_live_events,
        role,
    )
    .iter()
    .filter(|item| item.status == "active")
    .count();
    if working || state.session_agent_started_at.contains_key(role) || active_subagents > 0 {
        if active_subagents == 1 {
            "1 Subagent".to_owned()
        } else {
            format!("{active_subagents} Subagents")
        }
    } else {
        "Inactive".to_owned()
    }
}

pub(crate) fn tabs(state: &State, theme: ThemeStyle<'_>, window_width: f32) -> Option<El> {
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
    let swarm_id = state
        .active_session
        .as_ref()
        .filter(|_| active_here)
        .map(|session| session.swarm_id.as_str())
        .unwrap_or(&state.new_research_swarm_id);
    let saved = swarm_definition(state, swarm_id);
    let graph = saved.as_deref();
    let peer_graph = active_here && graph.is_some();
    let session_label = if started {
        "Main Agent"
    } else {
        "New Research"
    };
    let compact = peer_graph && window_width < 1250.0;
    let narrow = peer_graph && window_width < 950.0;
    let selected_role = peer_graph.then(|| selected_role(state, swarm_id));
    let next_tab_active = !in_workspace
        && if peer_graph {
            graph
                .and_then(|graph| graph.nodes.iter().find(|role| graph.is_top_level(**role)))
                .is_some_and(|role| selected_role.as_deref() == Some(role.id()))
        } else {
            true
        };
    let next_tab_key = if peer_graph {
        graph
            .and_then(|graph| graph.nodes.iter().find(|role| graph.is_top_level(**role)))
            .map(|role| format!("header-agent-tab-{}", role.id()))
    } else {
        Some("header-session-tab".to_owned())
    };
    let workspace_tab_max_width = if compact {
        DEFAULT_TAB_MAX_WIDTH
    } else {
        let name_width = rune::text::measure(name, &[], ui_font(13.0, 500.0), None).0;
        let section_width = rune::text::measure(section.label(), &[], ui_font(13.0, 400.0), None).0;
        (name_width + section_width + 72.0).clamp(DEFAULT_TAB_MAX_WIDTH, WORKSPACE_TAB_MAX_WIDTH)
    };
    let mut workspace_tab = tab(
        "header-view-tab".to_owned(),
        &format!("{name}, {}", section.label()),
        None,
        in_workspace,
        peer_graph,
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
        if peer_graph { 14.0 } else { 16.0 },
        theme.color(if in_workspace { "#dddddd" } else { "#aaaaaa" }),
    ))
    // Longer workspace labels can use extra room before the name fades.
    .max_w(workspace_tab_max_width)
    .min_w(0.0);
    if !compact {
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
    if !narrow {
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
    if peer_graph {
        if let Some(graph) = graph {
            let roles: Vec<_> = graph
                .nodes
                .iter()
                .copied()
                .filter(|role| graph.is_top_level(*role))
                .collect();
            for (index, role) in roles.iter().copied().enumerate() {
                let role_id = role.id().to_owned();
                let next_key = roles
                    .get(index + 1)
                    .map(|next| format!("header-agent-tab-{}", next.id()));
                let next_active = !in_workspace
                    && roles
                        .get(index + 1)
                        .is_some_and(|next| selected_role.as_deref() == Some(next.id()));
                let label = role.label();
                let tab_label = role_tab_label(role, narrow);
                let working = state.active_session.as_ref().is_some_and(|detail| {
                    crate::sessions::profile_status(detail, &role_id)
                        == Some(crate::sessions::ProfileStatus::Active)
                });
                let activity_label = agent_activity_label(state, &role_id, working);
                tabs = tabs.child(
                    tab(
                        format!("header-agent-tab-{role_id}"),
                        &format!("{label}, {activity_label}"),
                        (!narrow).then_some(&icons::AGENT),
                        !in_workspace && selected_role.as_deref() == Some(role_id.as_str()),
                        true,
                        TabSeparators {
                            left: false,
                            right: !next_active,
                            hovered_key: state.hovered_header_tab.as_deref(),
                            next_key: next_key.as_deref(),
                        },
                        theme,
                    )
                    .child(
                        text(tab_label)
                            .min_w(0.0)
                            .shrink()
                            .fade_truncate()
                            .font(ui_font(13.0, 500.0))
                            .color(theme.color("#e2e2e2")),
                    )
                    .child(
                        text(activity_label.clone())
                            .min_w(0.0)
                            .shrink()
                            .fade_truncate()
                            .help_when_truncated(activity_label)
                            .font(ui_font(13.0, 400.0))
                            .color(theme.color("#aaaaaa")),
                    )
                    .on_press(move |state: &mut State| {
                        state.session_agent_role = role_id.clone();
                        state.session_agent_tab_manual = true;
                        sync_model_for_role(state, &role_id);
                        state.clear_tool_detail();
                        state.navigate_to(ViewLocation::NewResearch);
                    }),
                );
            }
        }
    } else {
        let activity_label =
            started.then(|| agent_activity_label(state, "main", state.session_busy));
        let accessible_label = activity_label.as_ref().map_or_else(
            || session_label.to_owned(),
            |activity| format!("{session_label}, {activity}"),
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
                !in_workspace,
                false,
                TabSeparators {
                    left: false,
                    right: true,
                    hovered_key: state.hovered_header_tab.as_deref(),
                    next_key: None,
                },
                theme,
            )
            .child(
                text(session_label)
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#e2e2e2")),
            )
            .children(activity_label.map(|activity| {
                text(activity)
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
    Some(tabs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppearanceTheme, TextSize, view, visual_preview};
    use beale_contracts::v1::{
        SessionStreamEvent, SessionStreamKind, SessionSubagentSummary, SessionSwarmAgent,
        SessionToolSummary,
    };
    use rune::{Env, Runtime, TextEdit};

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
    }

    fn agent_tab_texts(runtime: &Runtime<State>) -> Vec<(String, String, [f32; 4])> {
        runtime
            .elements()
            .into_iter()
            .filter(|item| {
                item.path.contains("header-agent-tab-") && item.text.is_some() && !item.exiting
            })
            .map(|item| (item.text.unwrap(), item.path, item.rect))
            .collect()
    }

    #[test]
    fn header_tabs_read_host_agent_states_and_any_active_agent_wins() {
        let agent = |id: &str, status: &str| SessionSwarmAgent {
            id: id.to_owned(),
            parent_id: String::new(),
            agent_kind: "deputy".to_owned(),
            role: "discovery".to_owned(),
            status: status.to_owned(),
        };
        let discovery_texts = |agents: Vec<SessionSwarmAgent>| {
            let mut state = visual_preview::fixture("graph-session");
            state.active_session.as_mut().unwrap().swarm_agents = agents;
            let mut runtime = Runtime::new(state, view, (1500.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            agent_tab_texts(&runtime)
                .into_iter()
                .filter(|(_, path, _)| path.contains("header-agent-tab-discovery"))
                .map(|(text, _, _)| text)
                .collect::<Vec<_>>()
        };
        // A finished agent listed first does not hide a later running one.
        for active in ["running", "waiting", "suspended"] {
            let texts = discovery_texts(vec![
                agent("agent-example-1", "completed"),
                agent("agent-example-2", active),
            ]);
            assert!(
                texts.contains(&"0 Subagents".to_owned()),
                "{active}: {texts:?}"
            );
        }
        for inactive in ["queued", "completed", "blocked", "stopped", "working"] {
            let texts = discovery_texts(vec![agent("agent-example-1", inactive)]);
            assert!(
                texts.contains(&"Inactive".to_owned()),
                "{inactive}: {texts:?}"
            );
        }
    }

    #[test]
    fn header_activity_labels_follow_live_role_scoped_subagents() {
        let mut state = visual_preview::fixture("graph-session");
        assert_eq!(agent_activity_label(&state, "discovery", false), "Inactive");
        state.active_session.as_mut().unwrap().swarm_agents = vec![SessionSwarmAgent {
            id: String::new(),
            parent_id: String::new(),
            agent_kind: String::new(),
            role: "discovery".to_owned(),
            status: "running".to_owned(),
        }];
        assert_eq!(
            agent_activity_label(&state, "discovery", true),
            "0 Subagents"
        );
        let child = |id: &str, status: &str| SessionSubagentSummary {
            id: id.to_owned(),
            parent_role: "discovery".to_owned(),
            role: "scout".to_owned(),
            task: "Inspect example boundary".to_owned(),
            status: status.to_owned(),
            completed_at_ms: 0,
        };
        state.active_session.as_mut().unwrap().subagents = vec![
            child("child-example-1", "active"),
            child("child-example-2", "active"),
        ];
        assert_eq!(
            agent_activity_label(&state, "discovery", true),
            "2 Subagents"
        );
        assert_eq!(
            agent_activity_label(&state, "validation", false),
            "Inactive"
        );
        state.session_live_events.push(SessionStreamEvent {
            kind: SessionStreamKind::SubagentCompleted as i32,
            subagent: Some(child("child-example-1", "completed")),
            ..Default::default()
        });
        assert_eq!(
            agent_activity_label(&state, "discovery", true),
            "1 Subagent"
        );
        let mut runtime = Runtime::new(state, view, (1500.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let labels: Vec<_> = runtime
            .elements()
            .into_iter()
            .filter_map(|item| item.text)
            .collect();
        assert!(labels.contains(&"1 Subagent".to_owned()));
        assert!(labels.contains(&"Inactive".to_owned()));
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
    fn pipeline_roles_have_distinct_navigable_tabs() {
        let mut state = visual_preview::fixture("session");
        state.active_session.as_mut().unwrap().swarm_id = beale_swarms::OAI_948_ID.to_owned();
        state.active_session.as_mut().unwrap().swarm_template_json =
            beale_swarms::template_snapshot(beale_swarms::OAI_948_ID).unwrap();
        let workspace_id = state.workspace_id.unwrap();
        let mut runtime = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for role in [
            beale_swarms::ProfileId::Discovery,
            beale_swarms::ProfileId::Validation,
            beale_swarms::ProfileId::Reporter,
            beale_swarms::ProfileId::PatchGeneration,
        ] {
            assert!(
                runtime
                    .find(&format!("header-agent-tab-{}", role.id()))
                    .is_some()
            );
        }
        assert!(runtime.find("header-session-tab").is_none());
        click(&mut runtime, "header-agent-tab-validation");
        assert_eq!(runtime.state.session_agent_role, "validation");
        assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
        click(&mut runtime, "header-view-tab");
        assert_eq!(runtime.state.primary_view, PrimaryView::Workspace);
        click(&mut runtime, "header-agent-tab-reporter");
        assert_eq!(runtime.state.session_agent_role, "reporter");
        assert_eq!(runtime.state.workspace_id, Some(workspace_id));
    }

    #[test]
    fn saved_swarm_views_validate_and_render_their_own_snapshot() {
        let mut state = visual_preview::fixture("session");
        let mut saved = beale_swarms::VDH_VVS_SWARM.snapshot.clone();
        // Simulate a saved bundle with a different topology and profile revision.
        saved.id = beale_swarms::BASIC_ID.into();
        saved.revision = 2;
        let mut definition = beale_swarms::VDH_VVS_SWARM.snapshot.workflow().unwrap();
        definition.id = saved.id.clone();
        definition.revision = 2;
        definition.name = "Saved Example Swarm".into();
        for node in &mut definition.nodes {
            node.profile.revision = 2;
        }
        saved.definition = serde_json::to_value(definition).unwrap();
        for profile in &mut saved.profiles {
            profile.profile.revision = 2;
            profile.instruction = "Saved example research instructions".into();
        }
        saved.leader_rule.revision = 2;
        saved.leader_rule.instruction = "Saved example coordinator rule".into();
        let mut detail = beale_contracts::v1::SessionDetail {
            scoped_review_rules: Vec::new(),
            summary: state.active_session.as_ref().unwrap().summary.clone(),
            provider: 1,
            method: 1,
            model: "example-model".into(),
            first_turn_number: 1,
            swarm_id: saved.id.clone(),
            swarm_template_json: serde_json::to_string(&saved).unwrap(),
            swarm_agents: vec![SessionSwarmAgent {
                id: String::new(),
                parent_id: String::new(),
                agent_kind: String::new(),
                role: "discovery_harness".into(),
                status: "idle".into(),
            }],
            ..Default::default()
        };
        assert!(crate::sessions::valid_detail(&detail));
        assert_eq!(
            crate::sessions::swarm_definition(&detail).unwrap().snapshot,
            saved
        );
        let valid_json = detail.swarm_template_json.clone();
        for malformed in ["", "{}"] {
            detail.swarm_template_json = malformed.into();
            assert!(!crate::sessions::valid_detail(&detail));
        }
        detail.swarm_template_json = valid_json;
        let mut invalid = saved.clone();
        invalid.profiles[0].profile.revision = 3;
        detail.swarm_template_json = serde_json::to_string(&invalid).unwrap();
        assert!(!crate::sessions::valid_detail(&detail));
        detail.swarm_template_json = serde_json::to_string(&saved).unwrap();
        state.active_session = Some(detail);
        let mut runtime = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("header-agent-tab-discovery_harness").is_some());
        assert!(runtime.find("header-agent-tab-research_deputy").is_none());
        let label = runtime
            .elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some("session-swarm-label"))
            .unwrap();
        assert_eq!(label.text.as_deref(), Some("Saved Example Swarm"));
        click(&mut runtime, "header-agent-tab-validation_system");
        assert_eq!(runtime.state.session_agent_role, "validation_system");
        // Switching to another scan with the same bundle ID resolves its own view.
        let detail = runtime.state.active_session.as_mut().unwrap();
        detail.swarm_template_json =
            beale_swarms::template_snapshot(beale_swarms::BASIC_ID).unwrap();
        detail.swarm_agents.clear();
        assert!(crate::sessions::valid_detail(detail));
        let mut runtime = Runtime::new(
            std::mem::take(&mut runtime.state),
            view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("header-agent-tab-research_deputy").is_some());
        assert_eq!(
            selected_role(&runtime.state, beale_swarms::BASIC_ID),
            "leader"
        );
        assert_eq!(beale_swarms::BASIC_SWARM.name, "Basic Subagents");
    }

    #[test]
    fn two_stage_swarm_has_one_tab_per_peer() {
        let mut state = visual_preview::fixture("session");
        state.active_session.as_mut().unwrap().swarm_id = beale_swarms::VDH_VVS_ID.to_owned();
        state.active_session.as_mut().unwrap().swarm_template_json =
            beale_swarms::template_snapshot(beale_swarms::VDH_VVS_ID).unwrap();
        let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("header-agent-tab-discovery_harness").is_some());
        assert!(runtime.find("header-agent-tab-validation_system").is_some());
        assert!(runtime.find("header-session-tab").is_none());
        click(&mut runtime, "header-agent-tab-validation_system");
        assert_eq!(runtime.state.session_agent_role, "validation_system");
    }

    #[test]
    fn pipeline_tabs_show_their_own_live_tools() {
        let mut state = visual_preview::fixture("session");
        state.active_session.as_mut().unwrap().swarm_id = beale_swarms::OAI_948_ID.to_owned();
        state.active_session.as_mut().unwrap().swarm_template_json =
            beale_swarms::template_snapshot(beale_swarms::OAI_948_ID).unwrap();
        state.session_busy = true;
        for role in ["discovery", "validation"] {
            state.session_live_events.push(SessionStreamEvent {
                kind: SessionStreamKind::ToolStarted as i32,
                agent_role: role.to_owned(),
                tool: Some(SessionToolSummary {
                    id: format!("{role}-example"),
                    name: "read".to_owned(),
                    summary: "Read example.txt".to_owned(),
                    is_error: false,
                    agent_role: role.to_owned(),
                }),
                ..Default::default()
            });
        }
        let mut runtime = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        click(&mut runtime, "header-agent-tab-discovery");
        assert!(runtime.find("session-tool-discovery-example").is_some());
        assert!(runtime.find("session-tool-validation-example").is_none());
        click(&mut runtime, "header-agent-tab-validation");
        assert!(runtime.find("session-tool-discovery-example").is_none());
        assert!(runtime.find("session-tool-validation-example").is_some());
    }

    #[test]
    fn compact_pipeline_tabs_fit_header() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            let mut state = visual_preview::fixture("graph-session");
            state.appearance.theme = theme;
            let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (header, _) = runtime.presented("header-title").unwrap();
            for role in ["discovery", "validation", "reporter", "patch_generation"] {
                let (area, _) = runtime
                    .presented(&format!("header-agent-tab-{role}"))
                    .unwrap();
                assert!(
                    area[0] >= header[0] && area[0] + area[2] <= header[0] + header[2] + 1.0,
                    "{theme:?} {role}: {area:?} outside {header:?}"
                );
            }
            let activity_text: Vec<_> = runtime
                .elements()
                .into_iter()
                .filter(|item| {
                    item.path.contains("header-agent-tab-")
                        && item.text.as_deref() == Some("Inactive")
                })
                .collect();
            assert_eq!(activity_text.len(), 6);
            assert!(
                activity_text.iter().all(|item| item.visible[2] > 0.0),
                "{theme:?}: {activity_text:?}"
            );
        }
    }

    #[test]
    fn header_tabs_expand_then_shrink_with_tab_count() {
        let mut sparse = Runtime::new(
            visual_preview::fixture("session"),
            view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        sparse.frame(0.0);
        let (sparse_workspace, _) = sparse.presented("header-view-tab").unwrap();
        let (sparse_session, _) = sparse.presented("header-session-tab").unwrap();
        assert!(sparse.find("header-view-tab-left-separator").is_none());
        assert!(sparse_workspace[2] >= 200.0);
        assert!(sparse_session[2] >= 200.0);

        let mut crowded = Runtime::new(
            visual_preview::fixture("graph-session"),
            view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        crowded.frame(0.0);
        let (header, _) = crowded.presented("header-title").unwrap();
        let (crowded_workspace, _) = crowded.presented("header-view-tab").unwrap();
        assert!(crowded_workspace[2] < sparse_workspace[2]);
        for role in ["discovery", "validation", "reporter", "patch_generation"] {
            let (area, _) = crowded
                .presented(&format!("header-agent-tab-{role}"))
                .unwrap();
            assert!(area[0] >= header[0]);
            assert!(area[0] + area[2] <= header[0] + header[2] + 1.0);
        }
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

    #[test]
    fn hovered_inactive_tab_hides_adjacent_separators() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("graph-session"),
            view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(0.3);
        let before_texts = agent_tab_texts(&runtime);
        assert_eq!(
            runtime
                .presented("header-agent-tab-validation-right-separator")
                .unwrap()
                .1,
            1.0
        );
        assert_eq!(
            runtime
                .presented("header-agent-tab-reporter-right-separator")
                .unwrap()
                .1,
            1.0
        );
        let (x, y) = runtime.find("header-agent-tab-reporter").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        assert_eq!(agent_tab_texts(&runtime), before_texts);
        runtime.frame(0.2);
        assert_eq!(agent_tab_texts(&runtime), before_texts);
        let elements = runtime.elements();
        let active = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("header-agent-tab-discovery"))
            .unwrap();
        let hovered = elements
            .iter()
            .find(|item| item.key.as_deref() == Some("header-agent-tab-reporter"))
            .unwrap();
        assert!(hovered.hover > 0.0);
        assert_eq!(hovered.radius, active.radius);
        assert_eq!(
            runtime
                .presented("header-agent-tab-validation-right-separator")
                .unwrap()
                .1,
            0.0
        );
        assert_eq!(
            runtime
                .presented("header-agent-tab-reporter-right-separator")
                .unwrap()
                .1,
            0.0
        );
        assert_eq!(
            runtime
                .presented("header-agent-tab-patch_generation-right-separator")
                .unwrap()
                .1,
            1.0
        );
        runtime.pointer_move(0.0, 0.0);
        runtime.frame(0.0);
        assert_eq!(agent_tab_texts(&runtime), before_texts);
        assert_eq!(
            runtime
                .presented("header-agent-tab-validation-right-separator")
                .unwrap()
                .1,
            1.0
        );
        assert_eq!(
            runtime
                .presented("header-agent-tab-reporter-right-separator")
                .unwrap()
                .1,
            1.0
        );
    }

    #[test]
    fn switching_session_tabs_keeps_positions_and_separators_still() {
        let mut runtime = Runtime::new(
            visual_preview::fixture("graph-session"),
            view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(0.3);
        let keys = [
            "header-view-tab",
            "header-agent-tab-discovery",
            "header-agent-tab-validation",
            "header-agent-tab-reporter",
            "header-agent-tab-patch_generation",
        ];
        let before: Vec<_> = keys
            .iter()
            .map(|key| runtime.presented(key).unwrap().0)
            .collect();
        let before_texts = agent_tab_texts(&runtime);
        click(&mut runtime, "header-agent-tab-reporter");
        let after: Vec<_> = keys
            .iter()
            .map(|key| runtime.presented(key).unwrap().0)
            .collect();
        assert_eq!(before, after, "tab positions changed after selection");
        assert_eq!(agent_tab_texts(&runtime), before_texts);
        let animated_separators: Vec<_> = runtime
            .elements()
            .into_iter()
            .filter(|item| {
                item.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("header-") && key.ends_with("-separator"))
                    && (item.exiting || (item.opacity > 0.01 && item.opacity < 0.99))
            })
            .map(|item| item.key.unwrap())
            .collect();
        assert!(
            animated_separators.is_empty(),
            "separators animate after tab selection: {animated_separators:?}"
        );
    }

    #[test]
    fn live_handoffs_follow_the_active_role_until_a_tab_is_selected() {
        let mut state = visual_preview::fixture("graph-session");
        state.session_busy = true;
        state.session_generation = 1;
        state.apply_session_progress(
            1,
            SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                text: "Example validation update".to_owned(),
                agent_role: "validation".to_owned(),
                segment_index: 1,
                ..Default::default()
            },
        );
        assert_eq!(state.session_agent_role, "validation");
        state.session_agent_tab_manual = true;
        state.apply_session_progress(
            1,
            SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                text: "Example report update".to_owned(),
                agent_role: "reporter".to_owned(),
                segment_index: 2,
                ..Default::default()
            },
        );
        assert_eq!(state.session_agent_role, "validation");
    }
}
