use crate::design::FadeText;
use beale_contracts::swarm::execution;
use beale_contracts::v1::{
    SessionDetail, SessionRunbook, SessionStreamEvent, SessionStreamKind, SessionSubagentSummary,
    SessionTokenUsage, SessionUsageSnapshot,
};
use rune::{
    Align, Color, El, Icon, LineCap, ScrollSpec, Shape, Side, canvas, col, el, icon, row, text,
};
use std::collections::BTreeMap;
use std::time::Duration;

use crate::{
    State, ThemeStyle,
    icons::{ARROW_LEFT, ARROW_RIGHT, FLEET, SESSION_CACHE_RATE, SESSION_TOKENS, TRACKING},
    in_place_menu, ui_font,
};

pub(crate) const WIDTH: f32 = 292.0;
pub(crate) const INSET: f32 = 12.0;

fn execution_enabled(state: &State) -> bool {
    let Some(workspace) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.workspace_id.as_str())
    else {
        return false;
    };
    state.features.iter().any(|feature| {
        feature.id == beale_contracts::swarm::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces || feature.workspace_ids.iter().any(|id| id == workspace))
    })
}

pub(crate) fn start_execution_load(state: &mut State) {
    if !execution_enabled(state)
        || (!state.session_sidenav_visible && !state.session_swarm_graph_open)
    {
        state.session_execution = None;
        state.session_execution_error = false;
        state.session_execution_popup = None;
        return;
    }
    if state.session_execution_loading {
        return;
    }
    let Some(summary) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return;
    };
    let request = execution::Request {
        version: execution::VERSION,
        workspace_id: summary.workspace_id.clone(),
        session_id: summary.id.clone(),
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.session_execution_loading = true;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Execution runtime unavailable".to_owned())
            .and_then(|runtime| runtime.block_on(crate::task_client::execution(&request)));
        handle.update_if(move |state, _| {
            state.session_execution_loading = false;
            let current = state
                .active_session
                .as_ref()
                .and_then(|detail| detail.summary.as_ref())
                .is_some_and(|summary| {
                    summary.id == request.session_id && summary.workspace_id == request.workspace_id
                });
            if !current || !execution_enabled(state) {
                return false;
            }
            match result {
                Ok(snapshot) => {
                    let changed = state.session_execution.as_ref() != Some(&snapshot)
                        || state.session_execution_error;
                    state.session_execution_error = false;
                    if state.session_execution_popup.as_ref().is_some_and(|id| {
                        !id.starts_with("swarm-graph-local-")
                            && !snapshot
                                .servers
                                .iter()
                                .flat_map(|server| &server.resources)
                                .any(|resource| &resource.id == id)
                    }) {
                        state.session_execution_popup = None;
                    }
                    state.session_execution = Some(snapshot);
                    changed
                }
                Err(_) => {
                    let changed =
                        state.session_execution.is_some() || !state.session_execution_error;
                    state.session_execution = None;
                    state.session_execution_error = true;
                    state.session_execution_popup = None;
                    changed
                }
            }
        });
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageMenu {
    Tokens,
    Cache,
    Runbooks,
    Subagents,
}

impl UsageMenu {
    fn anchor(self) -> &'static str {
        match self {
            Self::Tokens => "session-sidenav-token-row",
            Self::Cache => "session-sidenav-cache-row",
            Self::Runbooks => "session-sidenav-runbooks-row",
            Self::Subagents => "session-sidenav-subagents-row",
        }
    }
}

fn open_menu(state: &mut State, menu: UsageMenu) {
    state.session_execution_popup = None;
    if state.session_usage_menu != Some(menu) {
        state.session_usage_menu = Some(menu);
        state.session_usage_snapshot_index = state
            .active_session
            .as_ref()
            .map_or(0, |detail| detail.usage_snapshots.len().saturating_sub(1));
    }
}

pub(crate) fn subagent_entries(
    detail: Option<&SessionDetail>,
    live_events: &[SessionStreamEvent],
    role: &str,
) -> Vec<SessionSubagentSummary> {
    let mut entries = BTreeMap::new();
    if let Some(detail) = detail {
        for item in &detail.subagents {
            if item.parent_role == role {
                entries.insert(item.id.clone(), item.clone());
            }
        }
    }
    for event in live_events {
        if let Some(item) = &event.subagent
            && item.parent_role == role
        {
            entries.insert(item.id.clone(), item.clone());
        }
    }
    entries.into_values().collect()
}

fn activates_sidenav(name: &str) -> bool {
    matches!(
        name,
        "memory_create"
            | "memory_save"
            | "lead_create"
            | "finding_create"
            | "findings_create"
            | "claim_create"
            | "runbook_create"
            | "runbook_edit"
            | "runbook_run"
            | "surface_add"
            | "surface_save"
            | "surface_edit"
            | "surface_threat_model_remove"
            | "surface_threat_model_edit"
    )
}

pub(crate) fn has_campaign_activity(detail: &SessionDetail) -> bool {
    detail.has_campaign_activity
        || detail.messages.iter().any(|message| {
            message
                .tools
                .iter()
                .any(|tool| !tool.is_error && activates_sidenav(&tool.name))
        })
}

pub(crate) fn campaign_activity_event(event: &SessionStreamEvent) -> bool {
    event.kind == SessionStreamKind::ToolFinished as i32
        && event
            .tool
            .as_ref()
            .is_some_and(|tool| !tool.is_error && activates_sidenav(&tool.name))
}

pub(crate) fn duration_ms(detail: &SessionDetail, live_ms: u64) -> u64 {
    detail.total_duration_ms.saturating_add(live_ms)
}

fn duration_label(ms: u64) -> String {
    let seconds = ms / 1_000;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn token_count(value: u64) -> String {
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

fn compact_count(value: u64) -> String {
    let (scale, suffix) = if value >= 999_950_000 {
        (1_000_000_000_u64, "b")
    } else if value >= 999_950 {
        (1_000_000_u64, "m")
    } else if value >= 1_000 {
        (1_000_u64, "k")
    } else {
        return value.to_string();
    };
    let tenths = (u128::from(value) * 10 + u128::from(scale) / 2) / u128::from(scale);
    if tenths.is_multiple_of(10) {
        format!("{}{suffix}", tenths / 10)
    } else {
        format!("{}.{:01}{suffix}", tenths / 10, tenths % 10)
    }
}

fn cache_rate(usage: &SessionTokenUsage) -> Option<String> {
    (usage.cache_input_tokens > 0).then(|| {
        let tenths = (u128::from(usage.cache_read_tokens) * 1_000
            + u128::from(usage.cache_input_tokens) / 2)
            / u128::from(usage.cache_input_tokens);
        format!("{}.{:01}%", tenths / 10, tenths % 10)
    })
}

struct UsageRowContent {
    mark: &'static Icon,
    primary: String,
    stats: String,
    accessible: String,
    key: &'static str,
    stats_key: &'static str,
}

fn usage_row(menu: UsageMenu, active: bool, content: UsageRowContent, theme: ThemeStyle<'_>) -> El {
    row()
        .key(menu.anchor())
        .w_full()
        .h(30.0)
        .px(2.0)
        .center_y()
        .gap(8.0)
        .role("group")
        .label(content.accessible)
        .radius(8.0)
        .fill(if active {
            theme.color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.color("#303030"))
        .on_hover(move |state: &mut State| {
            state.session_usage_row_hovered = Some(menu);
            open_menu(state, menu);
        })
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.session_usage_row_hovered = Some(menu);
                open_menu(state, menu);
            } else if state.session_usage_row_hovered == Some(menu) {
                state.session_usage_row_hovered = None;
                if !state.session_usage_popup_hovered && state.session_usage_menu == Some(menu) {
                    state.session_usage_menu = None;
                }
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(250))
        .child(icon(content.mark, 15.0).color(theme.color("#aaaaaa")))
        .child(
            text(content.primary)
                .key(content.key)
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#e7e7e7")),
        )
        .child(row().grow(1.0))
        .child(
            text(content.stats)
                .key(content.stats_key)
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#929292")),
        )
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>) -> El {
    let detail = state.active_session.as_ref();
    let live_events = &state.session_live_events;
    let agent_role = state.session_agent_role.as_str();
    let live_ms = state.session_role_live_ms();
    let active_menu = state.session_usage_menu;
    let sidebar_title = "Session".to_owned();

    let live_detail = crate::sessions::detail_for_agent(detail, live_events, agent_role, live_ms);
    let detail = live_detail.as_ref();
    let has_live_usage = live_events
        .iter()
        .any(|event| event.kind == SessionStreamKind::UsageUpdated as i32);
    let duration = detail.map_or(live_ms, |detail| {
        duration_ms(detail, if has_live_usage { 0 } else { live_ms })
    });
    let usage = detail.and_then(|detail| detail.token_usage.as_ref());
    let tokens = usage.map_or(0, |usage| {
        usage.input_tokens.saturating_add(usage.output_tokens)
    });
    let token_value =
        if usage.is_some_and(|usage| usage.total_calls > 0 && usage.measured_calls == 0) {
            "—".to_owned()
        } else {
            token_count(tokens)
        };
    let token_display = if token_value == "—" {
        token_value.clone()
    } else {
        compact_count(tokens)
    };
    let token_stats = usage.map_or_else(
        || "0 in, 0 out".to_owned(),
        |usage| {
            if usage.total_calls > 0 && usage.measured_calls == 0 {
                "— in, — out".to_owned()
            } else {
                format!(
                    "{} in, {} out",
                    compact_count(usage.input_tokens),
                    compact_count(usage.output_tokens)
                )
            }
        },
    );
    let token_accessible = usage.map_or_else(
        || "No measured calls yet".to_owned(),
        |usage| {
            if usage.total_calls == 0 {
                "No model calls yet".to_owned()
            } else if usage.measured_calls == 0 {
                format!("0/{} calls reported tokens", usage.total_calls)
            } else {
                format!(
                    "{} in · {} out · {}/{} calls",
                    token_count(usage.input_tokens),
                    token_count(usage.output_tokens),
                    usage.measured_calls,
                    usage.total_calls
                )
            }
        },
    );
    let cache_accessible = usage.map_or_else(
        || "No cache telemetry yet".to_owned(),
        |usage| {
            if usage.cache_measured_calls == 0 {
                if usage.total_calls == 0 {
                    "No cache telemetry yet".to_owned()
                } else {
                    format!("No cache telemetry · 0/{} calls", usage.total_calls)
                }
            } else {
                format!(
                    "{} / {} input · {}/{} calls",
                    token_count(usage.cache_read_tokens),
                    token_count(usage.cache_input_tokens),
                    usage.cache_measured_calls,
                    usage.total_calls
                )
            }
        },
    );
    let cache_value = usage.and_then(cache_rate).unwrap_or_else(|| "—".to_owned());
    let cached_stats = usage.map_or_else(
        || "0 Cached".to_owned(),
        |usage| {
            if usage.total_calls > 0 && usage.cache_measured_calls == 0 {
                "— Cached".to_owned()
            } else {
                format!("{} Cached", compact_count(usage.cache_read_tokens))
            }
        },
    );
    let live_run = live_events.iter().any(|event| {
        event.kind == SessionStreamKind::ToolStarted as i32
            && event
                .tool
                .as_ref()
                .is_some_and(|tool| tool.name == "runbook_run")
    });
    let live_touched = live_events.iter().any(|event| {
        event.tool.as_ref().is_some_and(|tool| {
            matches!(
                tool.name.as_str(),
                "runbook_create" | "runbook_edit" | "runbook_run"
            ) && (event.kind == SessionStreamKind::ToolStarted as i32 || !tool.is_error)
        })
    });
    let runbooks = detail
        .map_or(0, |detail| detail.runbook_count)
        .max(u64::from(live_touched));
    let active_runbooks = detail
        .map_or(0, |detail| detail.active_runbook_count)
        .max(u64::from(live_run));
    let subagents = subagent_entries(detail, live_events, agent_role);
    let active_subagents = subagents
        .iter()
        .filter(|item| item.status == "active")
        .count();
    let show_subagents = !subagents.is_empty();
    let mut sidebar = col()
        .key("session-sidenav")
        .role("complementary")
        .label("Session sidebar")
        .w(WIDTH)
        .px(16.0)
        .pt(14.0)
        .pb(14.0)
        .radius(18.0)
        .continuous_corners()
        .fill(theme.color("#1b1b1b"))
        .border(1.0, theme.color("#303030"))
        .shadow(
            2.0,
            12.0,
            Color::BLACK.alpha(if theme.is_dark() { 0.24 } else { 0.12 }),
        )
        .gap(6.0)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .gap(3.0)
                .child(
                    text(sidebar_title)
                        .key("session-sidenav-title")
                        .font(ui_font(14.0, 400.0))
                        .color(theme.color("#aaaaaa")),
                )
                .child(
                    el().key("session-sidenav-chart-button")
                        .role("button")
                        .label("Open session tracking")
                        .help("Open session tracking")
                        .size(24.0, 24.0)
                        .center()
                        .radius(6.0)
                        .hover(theme.color("#303030"))
                        .on_press(crate::session_insights::open)
                        .child(icon(&TRACKING, 14.0).color(theme.color("#aaaaaa"))),
                )
                .child(row().grow(1.0))
                .child(
                    text(duration_label(duration))
                        .key("session-sidenav-duration")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#969696")),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(2.0)
                .role("group")
                .label("Session usage")
                .child(usage_row(
                    UsageMenu::Tokens,
                    active_menu == Some(UsageMenu::Tokens),
                    UsageRowContent {
                        mark: &SESSION_TOKENS,
                        primary: format!("{token_display} Tokens"),
                        stats: token_stats,
                        accessible: format!("{token_value} session tokens. {token_accessible}"),
                        key: "session-sidenav-tokens",
                        stats_key: "session-sidenav-token-stats",
                    },
                    theme,
                ))
                .child(usage_row(
                    UsageMenu::Cache,
                    active_menu == Some(UsageMenu::Cache),
                    UsageRowContent {
                        mark: &SESSION_CACHE_RATE,
                        primary: format!("{cache_value} Hit Rate"),
                        stats: cached_stats,
                        accessible: format!("Cache hit rate {cache_value}. {cache_accessible}"),
                        key: "session-sidenav-cache-rate",
                        stats_key: "session-sidenav-cache-stats",
                    },
                    theme,
                )),
        );
    if runbooks > 0 || show_subagents {
        sidebar = sidebar.child(
            el().key("session-sidenav-feature-divider")
                .role("separator")
                .w_full()
                .h(1.0)
                .my(5.0)
                .fill(theme.color("#303030")),
        );
    }
    if show_subagents {
        let count = subagents.len();
        sidebar = sidebar.child(
            row()
                .key("session-sidenav-subagents-row")
                .w_full()
                .h(30.0)
                .px(2.0)
                .center_y()
                .gap(8.0)
                .role("group")
                .label(format!("{count} subagents, {active_subagents} active"))
                .radius(8.0)
                .fill(if active_menu == Some(UsageMenu::Subagents) {
                    theme.color("#303030")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_hover(|state: &mut State| {
                    state.session_usage_row_hovered = Some(UsageMenu::Subagents);
                    open_menu(state, UsageMenu::Subagents);
                })
                .on_hover_change(|state: &mut State, inside, _| {
                    if inside {
                        state.session_usage_row_hovered = Some(UsageMenu::Subagents);
                        open_menu(state, UsageMenu::Subagents);
                    } else if state.session_usage_row_hovered == Some(UsageMenu::Subagents) {
                        state.session_usage_row_hovered = None;
                        if !state.session_usage_popup_hovered {
                            state.session_usage_menu = None;
                        }
                    }
                })
                .hover_delays(Duration::ZERO, Duration::from_millis(250))
                .child(
                    text(format!("{count} Subagents"))
                        .key("session-sidenav-subagents")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#e7e7e7")),
                )
                .child(row().grow(1.0))
                .child(
                    text(format!("{active_subagents} Active"))
                        .key("session-sidenav-subagents-active")
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    if runbooks > 0 {
        sidebar = sidebar.child(
            row()
                .key("session-sidenav-runbooks-row")
                .w_full()
                .h(30.0)
                .px(2.0)
                .center_y()
                .gap(8.0)
                .role("group")
                .label(format!("{runbooks} runbooks, {active_runbooks} active"))
                .radius(8.0)
                .fill(if active_menu == Some(UsageMenu::Runbooks) {
                    theme.color("#303030")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_hover(|state: &mut State| {
                    state.session_usage_row_hovered = Some(UsageMenu::Runbooks);
                    open_menu(state, UsageMenu::Runbooks);
                })
                .on_hover_change(|state: &mut State, inside, _| {
                    if inside {
                        state.session_usage_row_hovered = Some(UsageMenu::Runbooks);
                        open_menu(state, UsageMenu::Runbooks);
                    } else if state.session_usage_row_hovered == Some(UsageMenu::Runbooks) {
                        state.session_usage_row_hovered = None;
                        if !state.session_usage_popup_hovered {
                            state.session_usage_menu = None;
                        }
                    }
                })
                .hover_delays(Duration::ZERO, Duration::from_millis(250))
                .child(
                    text(format!(
                        "{runbooks} Runbook{}",
                        if runbooks == 1 { "" } else { "s" }
                    ))
                    .key("session-sidenav-runbooks")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#e7e7e7")),
                )
                .child(row().grow(1.0))
                .child(
                    text(format!("{active_runbooks} Active"))
                        .key("session-sidenav-runbooks-active")
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    if execution_enabled(state) {
        sidebar = sidebar.child(execution_rows(state, theme));
    }
    sidebar
}

const RESOURCE_DIAMETER: f32 = 18.0;

fn resource_pie(active: usize, capacity: u32, theme: ThemeStyle<'_>) -> El {
    resource_pie_sized(active, capacity, RESOURCE_DIAMETER, theme)
}

pub(crate) fn resource_pie_sized(
    active: usize,
    capacity: u32,
    diameter: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let center = diameter / 2.0;
    let radius = center - 1.5;
    let capacity = capacity.max(1) as usize;
    let mut shape = Shape::new();
    for index in 0..active.min(capacity) {
        let from = index as f32 / capacity as f32;
        let to = (index + 1) as f32 / capacity as f32;
        let steps = ((to - from) * 64.0).ceil().max(3.0) as usize;
        let mut points = vec![[center, center]];
        for step in 0..=steps {
            let angle = std::f32::consts::TAU * (from + (to - from) * step as f32 / steps as f32)
                - std::f32::consts::FRAC_PI_2;
            points.push([center + radius * angle.cos(), center + radius * angle.sin()]);
        }
        shape = shape.fill(points, theme.accent());
    }
    for index in 1..active.min(capacity) {
        let angle =
            std::f32::consts::TAU * index as f32 / capacity as f32 - std::f32::consts::FRAC_PI_2;
        shape = shape.line(
            [center, center],
            [center + radius * angle.cos(), center + radius * angle.sin()],
            1.0,
            LineCap::Butt,
            theme.color("#1b1b1b"),
        );
    }
    let outline: Vec<_> = (0..48)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / 48.0;
            [center + radius * angle.cos(), center + radius * angle.sin()]
        })
        .collect();
    shape = shape.stroke_with(outline, true, 1.3, LineCap::Round, theme.color("#aaaaaa"));
    canvas(shape.view_box(diameter, diameter)).size(diameter, diameter)
}

fn execution_rows(state: &State, theme: ThemeStyle<'_>) -> El {
    let servers = state
        .session_execution
        .as_ref()
        .map_or(&[][..], |snapshot| snapshot.servers.as_slice());
    if servers.is_empty() && state.session_execution.is_some() {
        return col().w_full();
    }
    let mut section = col().w_full().gap(4.0).child(
        el().key("session-execution-divider")
            .role("separator")
            .w_full()
            .h(1.0)
            .my(5.0)
            .fill(theme.color("#303030")),
    );
    if servers.is_empty() {
        let status = if state.session_execution_error {
            "Swarm execution unavailable"
        } else {
            "Loading Swarm resources…"
        };
        return section.child(
            text(status)
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#929292")),
        );
    }
    for server in servers {
        let mut circles = row().center_y().gap(5.0);
        for resource in &server.resources {
            let id = resource.id.clone();
            let key = format!("session-execution-resource-{id}");
            let active = resource.agents.len();
            let label = format!(
                "{}: {active} of {} agents{}",
                resource.key,
                resource.max_concurrent_agents,
                if resource.prepared { "" } else { ", starting" }
            );
            circles = circles.child(
                el().key(key)
                    .role("button")
                    .label(label)
                    .size(22.0, 26.0)
                    .center()
                    .on_press({
                        let id = id.clone();
                        move |state: &mut State| {
                            state.session_execution_popup = Some(id.clone());
                            state.session_usage_menu = None;
                        }
                    })
                    .on_hover({
                        let id = id.clone();
                        move |state: &mut State| {
                            state.session_execution_hovered = Some(id.clone());
                            state.session_execution_popup = Some(id.clone());
                            state.session_usage_menu = None;
                        }
                    })
                    .on_hover_change(move |state: &mut State, inside, _| {
                        if inside {
                            state.session_execution_hovered = Some(id.clone());
                            state.session_execution_popup = Some(id.clone());
                            state.session_usage_menu = None;
                        } else if state.session_execution_hovered.as_deref() == Some(&id) {
                            state.session_execution_hovered = None;
                            if !state.session_execution_popup_hovered {
                                state.session_execution_popup = None;
                            }
                        }
                    })
                    .hover_delays(Duration::ZERO, Duration::from_millis(250))
                    .child(resource_pie(active, resource.max_concurrent_agents, theme)),
            );
        }
        section = section.child(
            row()
                .w_full()
                .h(30.0)
                .center_y()
                .gap(7.0)
                .child(icon(&FLEET, 14.0).color(theme.color("#aaaaaa")))
                .child(
                    text(state.fleet.execution_server_name(&server.id))
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#e7e7e7"))
                        .max_w(96.0)
                        .fade_truncate(),
                )
                .child(el().grow(1.0))
                .child(circles.max_w(122.0).scroll_x()),
        );
    }
    section
}

pub(crate) fn execution_popup(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let id = state.session_execution_popup.as_ref()?;
    let resource = state
        .session_execution
        .as_ref()?
        .servers
        .iter()
        .flat_map(|server| &server.resources)
        .find(|resource| &resource.id == id)?;
    let mut content = col()
        .w_full()
        .gap(9.0)
        .child(
            text(&resource.key)
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(
            text(format!(
                "{} / {} agents",
                resource.agents.len(),
                resource.max_concurrent_agents
            ))
            .font(ui_font(11.0, 400.0))
            .color(theme.color("#929292")),
        );
    if resource.agents.is_empty() {
        content = content.child(
            text(if resource.prepared {
                "No agents running"
            } else {
                "Starting resource"
            })
            .font(ui_font(12.0, 400.0))
            .color(theme.color("#aaaaaa")),
        );
    }
    for agent in &resource.agents {
        content = content.child(
            col()
                .w_full()
                .gap(3.0)
                .child(
                    text(agent.role.clone())
                        .font(ui_font(12.0, 500.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(
                    text(if agent.last_message.is_empty() {
                        "Working…".to_owned()
                    } else {
                        agent.last_message.clone()
                    })
                    .w_full()
                    .wrap()
                    .font(ui_font(11.0, 400.0))
                    .color(theme.color("#aaaaaa")),
                ),
        );
    }
    let panel = col()
        .key("session-execution-popup")
        .role("dialog")
        .label("Resource agents")
        .w(350.0)
        .padding(14.0)
        .child(content.max_h(480.0).scroll(ScrollSpec {
            stick_bottom: false,
        }));
    Some(
        in_place_menu::popup_surface(panel, theme.color("#242424"))
            .anchored_fit(
                format!("session-execution-resource-{id}"),
                Side::Left,
                Align::Start,
                24.0,
            )
            .on_hover_change(|state: &mut State, inside, _| {
                state.session_execution_popup_hovered = inside;
                if !inside && state.session_execution_hovered.is_none() {
                    state.session_execution_popup = None;
                }
            })
            .hover_delays(Duration::ZERO, Duration::from_millis(250)),
    )
}

const CHART_WIDTH: f32 = 322.0;
const CHART_HEIGHT: f32 = 122.0;

struct ChartSeries {
    color: &'static str,
    value: fn(&SessionUsageSnapshot) -> Option<f32>,
}

fn total_tokens(point: &SessionUsageSnapshot) -> Option<f32> {
    Some(point.input_tokens.saturating_add(point.output_tokens) as f32)
}

fn input_tokens(point: &SessionUsageSnapshot) -> Option<f32> {
    Some(point.input_tokens as f32)
}

fn output_tokens(point: &SessionUsageSnapshot) -> Option<f32> {
    Some(point.output_tokens as f32)
}

fn cached_tokens(point: &SessionUsageSnapshot) -> Option<f32> {
    Some(point.cache_read_tokens as f32)
}

fn hit_rate(point: &SessionUsageSnapshot) -> Option<f32> {
    (point.cache_input_tokens > 0)
        .then(|| point.cache_read_tokens as f32 / point.cache_input_tokens as f32 * 100.0)
}

fn line_chart(
    key: &'static str,
    points: &[SessionUsageSnapshot],
    selected: usize,
    series: &[ChartSeries],
    fixed_max: Option<f32>,
    theme: ThemeStyle<'_>,
) -> El {
    let left = 8.0;
    let right = CHART_WIDTH - 8.0;
    let top = 8.0;
    let bottom = CHART_HEIGHT - 10.0;
    let first_work = points.first().map_or(0, |point| point.work_duration_ms);
    let last_work = points.last().map_or(0, |point| point.work_duration_ms);
    let x = |work: u64| {
        if last_work == first_work {
            right
        } else {
            left + work.saturating_sub(first_work) as f32 / (last_work - first_work) as f32
                * (right - left)
        }
    };
    let max_value = fixed_max
        .unwrap_or_else(|| {
            points
                .iter()
                .flat_map(|point| series.iter().filter_map(|line| (line.value)(point)))
                .fold(0.0_f32, f32::max)
        })
        .max(1.0);
    let y = |value: f32| bottom - (value / max_value).clamp(0.0, 1.0) * (bottom - top);
    let mut shape = Shape::new();
    for fraction in [0.0, 0.5, 1.0] {
        let level = bottom - fraction * (bottom - top);
        shape = shape.line(
            [left, level],
            [right, level],
            0.7,
            LineCap::Butt,
            theme.color("#3b3b3b"),
        );
    }
    if let Some(point) = points.get(selected) {
        let selected_x = x(point.work_duration_ms);
        shape = shape.line(
            [selected_x, top],
            [selected_x, bottom],
            1.0,
            LineCap::Butt,
            theme.color("#666666"),
        );
    }
    for line in series {
        let color = theme.color(line.color);
        let vertices: Vec<[f32; 2]> = points
            .iter()
            .filter_map(|point| {
                (line.value)(point).map(|value| [x(point.work_duration_ms), y(value)])
            })
            .collect();
        if vertices.len() > 1 {
            shape = shape.stroke(vertices.clone(), 2.0, color);
        }
        if let Some(point) = points.get(selected)
            && let Some(value) = (line.value)(point)
        {
            let vertex = [x(point.work_duration_ms), y(value)];
            shape = shape.line(vertex, vertex, 5.0, LineCap::Round, color);
        }
    }
    canvas(shape.view_box(CHART_WIDTH, CHART_HEIGHT))
        .key(key)
        .size(CHART_WIDTH, CHART_HEIGHT)
}

fn menu_step(
    key: &'static str,
    label: &'static str,
    mark: &'static Icon,
    enabled: bool,
    next: bool,
    last: usize,
    theme: ThemeStyle<'_>,
) -> El {
    let mut control = el()
        .key(key)
        .role("button")
        .label(label)
        .size(27.0, 25.0)
        .center()
        .radius(6.0)
        .child(icon(mark, 13.0).color(theme.color(if enabled { "#c8c8c8" } else { "#666666" })));
    if enabled {
        control = control
            .hover(theme.color("#3b3b3b"))
            .on_press(move |state: &mut State| {
                state.session_usage_snapshot_index = if next {
                    (state.session_usage_snapshot_index + 1).min(last)
                } else {
                    state.session_usage_snapshot_index.saturating_sub(1)
                };
            });
    }
    control
}

fn work_label(ms: u64) -> String {
    let minutes = ms / 60_000;
    let seconds = (ms / 1_000) % 60;
    format!("{minutes}:{seconds:02} work")
}

fn runbook_entries(
    detail: Option<&SessionDetail>,
    live_events: &[SessionStreamEvent],
) -> Vec<SessionRunbook> {
    let mut books = detail.map_or_else(Vec::new, |detail| detail.runbooks.clone());
    for progress in live_events
        .iter()
        .filter_map(|event| event.runbook_progress.as_ref())
    {
        if let Some(book) = books.iter_mut().find(|book| book.id == progress.runbook_id) {
            book.title = progress.title.clone();
            book.status = "running".to_owned();
            book.current_cell_number = progress.cell_number;
            book.current_cell_name = progress.cell_name.clone();
        } else {
            books.push(SessionRunbook {
                id: progress.runbook_id.clone(),
                title: progress.title.clone(),
                status: "running".to_owned(),
                current_cell_number: progress.cell_number,
                current_cell_name: progress.cell_name.clone(),
                ..Default::default()
            });
        }
    }
    books
}

fn runbook_date(ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms.min(i64::MAX as u64) as i64)
        .map_or_else(
            || "—".to_owned(),
            |date| {
                date.with_timezone(&chrono::Local)
                    .format("%b %-d, %-I:%M %p")
                    .to_string()
            },
        )
}

fn subagent_popup(
    detail: Option<&SessionDetail>,
    live_events: &[SessionStreamEvent],
    agent_role: &str,
    expanded: [bool; 3],
    theme: ThemeStyle<'_>,
) -> El {
    let entries = subagent_entries(detail, live_events, agent_role);
    let mut content = col().w_full().gap(12.0);
    for (section, status, index) in [
        ("Active", "active", 0),
        ("Completed", "completed", 1),
        ("Failed", "failed", 2),
    ] {
        let mut members = entries
            .iter()
            .filter(|item| match status {
                "active" => matches!(
                    item.status.as_str(),
                    "queued" | "dispatching" | "active" | "uncertain"
                ),
                "failed" => matches!(item.status.as_str(), "failed" | "cancelled"),
                _ => item.status == status,
            })
            .collect::<Vec<_>>();
        members.sort_by(|left, right| {
            right
                .completed_at_ms
                .cmp(&left.completed_at_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut group = col()
            .key(format!("session-subagent-{status}-section"))
            .w_full()
            .gap(5.0)
            .child(
                text(section)
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#929292")),
            );
        if members.is_empty() {
            group = group.child(
                text("None")
                    .font(ui_font(11.0, 400.0))
                    .color(theme.color("#777777")),
            );
        }
        let visible = if expanded[index] {
            members.len()
        } else {
            members.len().min(3)
        };
        for member in members.iter().take(visible) {
            let selected = (*member).clone();
            let role = member.role.clone();
            group = group.child(
                col()
                    .key(format!("session-subagent-{}", member.id))
                    .role("button")
                    .label(format!("Open {role} subagent in Canvas"))
                    .w_full()
                    .padding(6.0)
                    .gap(2.0)
                    .radius(7.0)
                    .hover(theme.color("#3b3b3b"))
                    .on_press(move |state: &mut State| {
                        crate::subagent_canvas::open(state, selected.clone())
                    })
                    .child(
                        text(
                            if member.status == "active"
                                || member.status == "completed"
                                || member.status == "failed"
                            {
                                role
                            } else {
                                format!("{role} · {}", member.status)
                            },
                        )
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#eeeeee")),
                    )
                    .child(
                        text(member.task.clone())
                            .key(format!("session-subagent-{}-task", member.id))
                            .w_full()
                            .font(ui_font(11.0, 400.0))
                            .color(theme.color("#929292"))
                            .fade_truncate(),
                    ),
            );
        }
        if members.len() > 3 {
            group = group.child(
                el().key(format!("session-subagent-{status}-toggle"))
                    .role("button")
                    .label(if expanded[index] {
                        "Show less"
                    } else {
                        "Show more"
                    })
                    .w_full()
                    .h(25.0)
                    .px(4.0)
                    .center_y()
                    .radius(6.0)
                    .hover(theme.color("#3b3b3b"))
                    .on_press(move |state: &mut State| {
                        state.session_subagent_expanded[index] =
                            !state.session_subagent_expanded[index]
                    })
                    .child(
                        text(if expanded[index] {
                            "Show less"
                        } else {
                            "Show more"
                        })
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#b8b8b8")),
                    ),
            );
        }
        content = content.child(group);
    }
    let panel = col()
        .key("session-subagents-popup")
        .role("dialog")
        .label("Agent subagents")
        .w(350.0)
        .padding(14.0)
        .gap(10.0)
        .child(
            text("Subagents")
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(content.max_h(480.0).scroll(ScrollSpec {
            stick_bottom: false,
        }));
    in_place_menu::popup_surface(panel, theme.color("#242424"))
        .anchored_fit(
            UsageMenu::Subagents.anchor(),
            Side::Left,
            Align::Start,
            24.0,
        )
        .on_hover_change(|state: &mut State, inside, _| {
            state.session_usage_popup_hovered = inside;
            if !inside && state.session_usage_row_hovered.is_none() {
                state.session_usage_menu = None;
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(250))
}

fn runbook_popup(
    detail: Option<&SessionDetail>,
    live_events: &[SessionStreamEvent],
    expanded: [bool; 3],
    elapsed_ms: u64,
    theme: ThemeStyle<'_>,
) -> El {
    let books = runbook_entries(detail, live_events);
    let mut content = col().w_full().gap(12.0);
    for (section, status, index) in [
        ("Active", "running", 0),
        ("Prepared", "prepared", 1),
        ("Done", "done", 2),
    ] {
        let mut entries: Vec<_> = books.iter().filter(|book| book.status == status).collect();
        entries.sort_by(|left, right| {
            let time = |book: &SessionRunbook| {
                if status == "done" {
                    book.completed_at_ms
                } else {
                    book.updated_at_ms
                }
            };
            time(right)
                .cmp(&time(left))
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut group = col()
            .key(format!("session-runbook-{status}-section"))
            .w_full()
            .gap(5.0)
            .child(
                text(section)
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#929292")),
            );
        if entries.is_empty() {
            group = group.child(
                text("None")
                    .font(ui_font(11.0, 400.0))
                    .color(theme.color("#777777")),
            );
        }
        let visible = if expanded[index] {
            entries.len()
        } else {
            entries.len().min(3)
        };
        for book in entries.iter().take(visible) {
            let selected = (*book).clone();
            let secondary = match status {
                "running" => {
                    if book.current_cell_name.is_empty() {
                        format!("Running cell #{}", book.current_cell_number.max(1))
                    } else {
                        format!("Running {}...", book.current_cell_name)
                    }
                }
                "prepared" => format!("Updated {}", runbook_date(book.updated_at_ms)),
                _ => format!("Completed {}", runbook_date(book.completed_at_ms)),
            };
            let mut secondary_row = row().center_y().gap(6.0);
            if status == "running" {
                let frame = ["◴", "◷", "◶", "◵"][(elapsed_ms / 1_000) as usize % 4];
                secondary_row = secondary_row
                    .child(text(frame).font(ui_font(13.0, 400.0)).color(theme.accent()));
            }
            secondary_row = secondary_row.child(
                text(secondary)
                    .key(format!("session-runbook-{}-secondary", book.id))
                    .font(ui_font(11.0, 400.0))
                    .color(theme.color("#929292")),
            );
            group = group.child(
                col()
                    .key(format!("session-runbook-{}", book.id))
                    .role("button")
                    .label(format!("Open {} in Canvas", book.title))
                    .w_full()
                    .padding(6.0)
                    .gap(2.0)
                    .radius(7.0)
                    .hover(theme.color("#3b3b3b"))
                    .on_press(move |state: &mut State| {
                        crate::runbook_canvas::open(state, selected.clone())
                    })
                    .child(
                        text(book.title.clone())
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#eeeeee"))
                            .w_full()
                            .wrap(),
                    )
                    .child(secondary_row),
            );
        }
        if entries.len() > 3 {
            group = group.child(
                el().key(format!("session-runbook-{status}-toggle"))
                    .role("button")
                    .label(if expanded[index] {
                        "Show less"
                    } else {
                        "Show more"
                    })
                    .w_full()
                    .h(25.0)
                    .px(4.0)
                    .center_y()
                    .radius(6.0)
                    .hover(theme.color("#3b3b3b"))
                    .on_press(move |state: &mut State| {
                        state.session_runbook_expanded[index] =
                            !state.session_runbook_expanded[index]
                    })
                    .child(
                        text(if expanded[index] {
                            "Show less"
                        } else {
                            "Show more"
                        })
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#b8b8b8")),
                    ),
            );
        }
        content = content.child(group);
    }
    let panel = col()
        .key("session-runbooks-popup")
        .role("dialog")
        .label("Session runbooks")
        .w(350.0)
        .padding(14.0)
        .gap(10.0)
        .child(
            text("Runbooks")
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(content.max_h(480.0).scroll(ScrollSpec {
            stick_bottom: false,
        }));
    in_place_menu::popup_surface(panel, theme.color("#242424"))
        .anchored_fit(UsageMenu::Runbooks.anchor(), Side::Left, Align::Start, 24.0)
        .on_hover_change(|state: &mut State, inside, _| {
            state.session_usage_popup_hovered = inside;
            if !inside && state.session_usage_row_hovered.is_none() {
                state.session_usage_menu = None;
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(250))
}

pub(crate) fn popup(state: &State, menu: UsageMenu, theme: ThemeStyle<'_>) -> El {
    let detail = state.active_session.as_ref();
    let live_events = &state.session_live_events;
    let agent_role = state.session_agent_role.as_str();
    let selected = state.session_usage_snapshot_index;
    let runbook_expanded = state.session_runbook_expanded;
    let subagent_expanded = state.session_subagent_expanded;
    let elapsed_ms = state.session_role_live_ms();
    if menu == UsageMenu::Runbooks {
        return runbook_popup(detail, live_events, runbook_expanded, elapsed_ms, theme);
    }
    if menu == UsageMenu::Subagents {
        return subagent_popup(detail, live_events, agent_role, subagent_expanded, theme);
    }
    let scoped = crate::sessions::detail_for_agent(detail, live_events, agent_role, elapsed_ms);
    let detail = scoped.as_ref();
    let points = detail.map_or(&[][..], |detail| detail.usage_snapshots.as_slice());
    let selected = selected.min(points.len().saturating_sub(1));
    let title = match menu {
        UsageMenu::Tokens => "Session tokens",
        UsageMenu::Cache => "Cache usage",
        UsageMenu::Runbooks | UsageMenu::Subagents => unreachable!(),
    };
    let mut panel = col()
        .key("session-usage-popup")
        .role("dialog")
        .label(title)
        .w(350.0)
        .padding(14.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(title)
                        .font(ui_font(14.0, 550.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("session-usage-popup-close")
                        .role("button")
                        .label("Close usage chart")
                        .size(25.0, 25.0)
                        .center()
                        .radius(6.0)
                        .hover(theme.color("#3b3b3b"))
                        .on_press(|state: &mut State| state.session_usage_menu = None)
                        .child(
                            text("×")
                                .font(ui_font(18.0, 400.0))
                                .color(theme.color("#b8b8b8")),
                        ),
                ),
        )
        .child(
            text("Cumulative snapshots every 5 minutes of active work")
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#929292")),
        );
    if points.is_empty() {
        panel = panel.child(
            text("No completed session work yet.")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#aaaaaa")),
        );
    } else {
        let chart_title = |label: &'static str| {
            text(label)
                .font(ui_font(12.0, 450.0))
                .color(theme.color("#d8d8d8"))
        };
        match menu {
            UsageMenu::Tokens => {
                panel = panel
                    .child(chart_title("Total, input, and output tokens"))
                    .child(line_chart(
                        "session-usage-token-chart",
                        points,
                        selected,
                        &[
                            ChartSeries {
                                color: "#8dabef",
                                value: total_tokens,
                            },
                            ChartSeries {
                                color: "#92c4a8",
                                value: input_tokens,
                            },
                            ChartSeries {
                                color: "#d9a27e",
                                value: output_tokens,
                            },
                        ],
                        None,
                        theme,
                    ))
                    .child(
                        row()
                            .w_full()
                            .gap(14.0)
                            .child(chart_legend("Total", "#8dabef", theme))
                            .child(chart_legend("Input", "#92c4a8", theme))
                            .child(chart_legend("Output", "#d9a27e", theme)),
                    );
            }
            UsageMenu::Cache => {
                panel = panel
                    .child(chart_title("Cache hit rate"))
                    .child(line_chart(
                        "session-usage-cache-rate-chart",
                        points,
                        selected,
                        &[ChartSeries {
                            color: "#bba3e5",
                            value: hit_rate,
                        }],
                        Some(100.0),
                        theme,
                    ))
                    .child(chart_title("Cached input tokens"))
                    .child(line_chart(
                        "session-usage-cache-tokens-chart",
                        points,
                        selected,
                        &[ChartSeries {
                            color: "#92c4a8",
                            value: cached_tokens,
                        }],
                        None,
                        theme,
                    ));
            }
            UsageMenu::Runbooks | UsageMenu::Subagents => unreachable!(),
        }
        let current = &points[selected];
        let detail = match menu {
            UsageMenu::Tokens => format!(
                "{} total · {} in · {} out",
                token_count(current.input_tokens.saturating_add(current.output_tokens)),
                token_count(current.input_tokens),
                token_count(current.output_tokens)
            ),
            UsageMenu::Cache => {
                if current.cache_input_tokens == 0 {
                    "Cache rate unavailable at this point".to_owned()
                } else {
                    format!(
                        "{} cached of {} eligible input",
                        token_count(current.cache_read_tokens),
                        token_count(current.cache_input_tokens)
                    )
                }
            }
            UsageMenu::Runbooks | UsageMenu::Subagents => unreachable!(),
        };
        panel = panel
            .child(
                row()
                    .w_full()
                    .child(
                        text(work_label(points[0].work_duration_ms))
                            .font(ui_font(10.5, 400.0))
                            .color(theme.color("#888888")),
                    )
                    .child(el().grow(1.0))
                    .child(
                        text(work_label(points.last().unwrap().work_duration_ms))
                            .font(ui_font(10.5, 400.0))
                            .color(theme.color("#888888")),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(4.0)
                    .child(menu_step(
                        "session-usage-previous",
                        "Previous snapshot",
                        &ARROW_LEFT,
                        selected > 0,
                        false,
                        points.len() - 1,
                        theme,
                    ))
                    .child(
                        text(work_label(current.work_duration_ms))
                            .key("session-usage-selected-work")
                            .font(ui_font(12.0, 500.0))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(el().grow(1.0))
                    .child(menu_step(
                        "session-usage-next",
                        "Next snapshot",
                        &ARROW_RIGHT,
                        selected + 1 < points.len(),
                        true,
                        points.len() - 1,
                        theme,
                    )),
            )
            .child(
                text(detail)
                    .key("session-usage-selected-detail")
                    .w_full()
                    .wrap()
                    .font(ui_font(11.5, 400.0))
                    .color(theme.color("#aaaaaa")),
            );
    }
    in_place_menu::popup_surface(panel, theme.color("#242424"))
        .anchored_fit(menu.anchor(), Side::Left, Align::Start, 24.0)
        .on_hover_change(|state: &mut State, inside, _| {
            state.session_usage_popup_hovered = inside;
            if !inside && state.session_usage_row_hovered.is_none() {
                state.session_usage_menu = None;
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(250))
}

fn chart_legend(label: &'static str, color: &'static str, theme: ThemeStyle<'_>) -> El {
    row()
        .center_y()
        .gap(5.0)
        .child(el().size(10.0, 2.0).fill(theme.color(color)))
        .child(
            text(label)
                .font(ui_font(10.5, 400.0))
                .color(theme.color("#999999")),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::SessionModelUsage;
    use rune::{Env, Runtime};

    #[test]
    fn queued_swarm_agent_appears_in_session_popup() {
        let mut state = crate::visual_preview::fixture("session");
        let id = uuid::Uuid::new_v4().to_string();
        state.session_sidenav_visible = true;
        state.session_usage_menu = Some(UsageMenu::Subagents);
        state.session_live_events.push(SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            agent_role: "main".into(),
            subagent_id: id.clone(),
            subagent: Some(SessionSubagentSummary {
                id: id.clone(),
                parent_role: "main".into(),
                role: "Example helper".into(),
                task: "Inspect synthetic code".into(),
                status: "queued".into(),
                completed_at_ms: 0,
            }),
            ..Default::default()
        });
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find(&format!("session-subagent-{id}")).is_some());
    }

    #[test]
    fn sidenav_and_insights_include_saved_and_live_subagent_tokens() {
        let mut state = crate::visual_preview::fixture("session-insights");
        state.session_insights_tab = crate::session_insights::Tab::Tokens;
        state.session_agent_role = "reviewer".into();
        state.session_sidenav_visible = true;
        let mut runtime = Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let has_text = |runtime: &Runtime<State>, key: &str, expected: &str| {
            runtime.elements().iter().any(|item| {
                item.key.as_deref() == Some(key) && item.text.as_deref() == Some(expected)
            })
        };
        assert!(has_text(&runtime, "session-sidenav-tokens", "35k Tokens"));
        assert!(has_text(&runtime, "tracking-metric-value-0", "35.0K"));
        runtime.state.session_live_events.push(SessionStreamEvent {
            kind: SessionStreamKind::UsageUpdated as i32,
            usage_delta: Some(SessionModelUsage {
                role: "reviewer".into(),
                model: "Example Analyst".into(),
                provider: beale_contracts::v1::ProviderId::Anthropic as i32,
                method: beale_contracts::v1::AuthMethod::ApiKey as i32,
                usage: Some(SessionTokenUsage {
                    input_tokens: 500,
                    output_tokens: 100,
                    measured_calls: 1,
                    total_calls: 1,
                    ..Default::default()
                }),
            }),
            ..Default::default()
        });
        runtime.frame(1.0);
        assert!(has_text(&runtime, "session-sidenav-tokens", "35.6k Tokens"));
        assert!(has_text(&runtime, "tracking-metric-value-0", "35.6K"));
    }

    #[test]
    fn empty_execution_snapshot_hides_its_section() {
        let mut state = crate::visual_preview::fixture("session");
        let summary = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .unwrap();
        state.features.push(crate::extensions_view::FeatureEntry {
            id: beale_contracts::swarm::FEATURE_ID.into(),
            name: "Swarm".into(),
            description: String::new(),
            enabled: true,
            has_prompt_extension: true,
            tool_count: 0,
            workspace_ids: vec![],
            all_workspaces: true,
        });
        state.session_execution = Some(execution::Response {
            version: execution::VERSION,
            workspace_id: summary.workspace_id.clone(),
            session_id: summary.id.clone(),
            servers: vec![],
        });
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-execution-divider").is_none());
        runtime
            .state
            .session_execution
            .as_mut()
            .unwrap()
            .servers
            .push(execution::Server {
                id: "local".into(),
                resources: vec![],
            });
        runtime.frame(1.0);
        assert!(runtime.find("session-execution-divider").is_some());
    }

    #[test]
    fn execution_section_respects_swarm_toggle_and_workspace_scope() {
        let mut state = crate::visual_preview::fixture("session");
        let workspace = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .unwrap()
            .workspace_id
            .clone();
        state.features.push(crate::extensions_view::FeatureEntry {
            id: beale_contracts::swarm::FEATURE_ID.into(),
            name: "Swarm".into(),
            description: String::new(),
            enabled: true,
            has_prompt_extension: true,
            tool_count: 0,
            workspace_ids: vec![],
            all_workspaces: true,
        });
        assert!(execution_enabled(&state));
        state.features.last_mut().unwrap().all_workspaces = false;
        assert!(!execution_enabled(&state));
        state
            .features
            .last_mut()
            .unwrap()
            .workspace_ids
            .push(workspace);
        assert!(execution_enabled(&state));
        state.features.last_mut().unwrap().enabled = false;
        assert!(!execution_enabled(&state));
        state.session_execution_popup = Some("resource-example".into());
        start_execution_load(&mut state);
        assert!(state.session_execution_popup.is_none());
    }
}
