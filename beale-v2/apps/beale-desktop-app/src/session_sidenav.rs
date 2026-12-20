use crate::design::FadeText;
use beale_contracts::findings::{self, Rating, SessionFinding, SessionPage, SessionRequest};
use beale_contracts::swarm::{activity, execution};
use beale_contracts::v1::{
    SessionDetail, SessionStreamEvent, SessionStreamKind, SessionSubagentSummary,
    SessionTokenUsage, SessionUsageSnapshot,
};
use rune::{
    Align, Color, El, Icon, LineCap, ScrollSpec, Shape, Side, canvas, col, el, icon, row, text,
};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::{
    State, ThemeStyle,
    icons::{
        AGENT, ARROW_LEFT, ARROW_RIGHT, CHAT_BUBBLE, CHECK, CLOCK, CLOSE, SESSION_CACHE_RATE,
        SESSION_FINDINGS, SESSION_TOKENS, SESSION_TRACKING, STOP, VIEW,
    },
    in_place_menu, ui_font,
};

pub(crate) const WIDTH: f32 = 292.0;
pub(crate) const INSET: f32 = 12.0;

#[derive(Default)]
pub(crate) struct FindingsViewer {
    session_id: Option<String>,
    pub(crate) records: Vec<SessionFinding>,
    loading: bool,
    requested_at: Option<Instant>,
    generation: u64,
    error: String,
}

async fn query_session_findings(
    workspace_id: &str,
    session_id: &str,
) -> Result<Vec<SessionFinding>, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address".to_owned())?;
    let client = crate::workspaces::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let mut records = Vec::new();
    let mut offset = 0_u32;
    loop {
        let response = client
            .post(format!("http://{addr}{}", findings::SESSION_PATH))
            .bearer_auth(&token)
            .json(&SessionRequest {
                workspace_id: workspace_id.to_owned(),
                session_id: session_id.to_owned(),
                offset,
                limit: 50,
            })
            .send()
            .await
            .map_err(|_| "Could not load session findings.".to_owned())?;
        if !response.status().is_success() {
            return Err(format!(
                "Could not load session findings ({}).",
                response.status()
            ));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| "Could not read session findings.".to_owned())?;
        if bytes.len() > 1_000_000 {
            return Err("Session findings response is too large.".to_owned());
        }
        let page: SessionPage = serde_json::from_slice(&bytes)
            .map_err(|_| "Invalid session findings response.".to_owned())?;
        records.extend(page.records);
        if records.len() > 10_000 {
            return Err("Session findings exceed the display limit.".to_owned());
        }
        match page.next_offset {
            Some(next) if next > offset => offset = next,
            Some(_) => return Err("Invalid session findings pagination.".to_owned()),
            None => return Ok(records),
        }
    }
}

fn start_findings_load(state: &mut State) {
    if !state.session_sidenav_visible || state.canvas_open {
        return;
    }
    let Some(summary) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return;
    };
    if !crate::extensions_view::findings_enabled(state, &summary.workspace_id) {
        return;
    }
    let session_id = summary.id.clone();
    let workspace_id = summary.workspace_id.clone();
    if state.session_findings.session_id.as_deref() != Some(session_id.as_str()) {
        let generation = state.session_findings.generation.wrapping_add(1);
        state.session_findings = FindingsViewer {
            session_id: Some(session_id.clone()),
            generation,
            ..Default::default()
        };
    }
    let viewer = &mut state.session_findings;
    if viewer.loading
        || viewer
            .requested_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    {
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let generation = viewer.generation;
    viewer.loading = true;
    viewer.requested_at = Some(Instant::now());
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Session findings runtime unavailable".to_owned())
            .and_then(|runtime| {
                runtime.block_on(query_session_findings(&workspace_id, &session_id))
            });
        handle.update_if(move |state, _| {
            let viewer = &mut state.session_findings;
            if viewer.generation != generation
                || viewer.session_id.as_deref() != Some(session_id.as_str())
            {
                return false;
            }
            viewer.loading = false;
            match result {
                Ok(records) => {
                    viewer.records = records;
                    viewer.error.clear();
                }
                Err(error) => viewer.error = error,
            }
            if viewer.records.is_empty()
                && viewer.error.is_empty()
                && state.session_usage_menu == Some(UsageMenu::Findings)
            {
                state.session_usage_menu = None;
            }
            true
        });
    });
}

pub(crate) struct ActivityViewer {
    pub(crate) session_id: Option<String>,
    pub(crate) entries: Vec<activity::Entry>,
    loading: bool,
    initial_load_finished: bool,
    error: String,
    requested_at: Option<Instant>,
    generation: u64,
    pub(crate) history_open: bool,
    history_entries: Option<Vec<activity::Entry>>,
    history_loading: bool,
    history_error: String,
    hovered_sequence: Option<u64>,
    hovered_row_sequence: Option<u64>,
    popup_hovered: bool,
}

impl Default for ActivityViewer {
    fn default() -> Self {
        Self {
            session_id: None,
            entries: Vec::new(),
            loading: false,
            initial_load_finished: false,
            error: String::new(),
            requested_at: None,
            generation: 0,
            history_open: false,
            history_entries: None,
            history_loading: false,
            history_error: String::new(),
            hovered_sequence: None,
            hovered_row_sequence: None,
            popup_hovered: false,
        }
    }
}

pub(crate) fn start_activity_load(state: &mut State) {
    start_findings_load(state);
    if !state.session_sidenav_visible || state.canvas_open || !execution_enabled(state) {
        return;
    }
    let Some(summary) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return;
    };
    if !subagent_entries(state.active_session.as_ref(), &state.session_live_events)
        .iter()
        .any(|agent| agent.role == "orchestrator")
    {
        return;
    }
    let session_id = summary.id.clone();
    let workspace_id = summary.workspace_id.clone();
    if state.orchestrator_activity.session_id.as_deref() != Some(session_id.as_str()) {
        let generation = state.orchestrator_activity.generation.wrapping_add(1);
        state.orchestrator_activity = ActivityViewer::default();
        state.orchestrator_activity.session_id = Some(session_id.clone());
        state.orchestrator_activity.generation = generation;
    }
    let viewer = &mut state.orchestrator_activity;
    if viewer.loading
        || viewer
            .requested_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    {
        return;
    }
    let request = activity::Request {
        version: activity::VERSION,
        workspace_id,
        session_id,
        after_sequence: viewer.entries.last().map(|entry| entry.sequence),
        limit: beale_contracts::swarm::MAX_BOARD_PAGE,
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let generation = viewer.generation;
    viewer.loading = true;
    viewer.requested_at = Some(Instant::now());
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Activity runtime unavailable".to_owned())
            .and_then(|runtime| runtime.block_on(crate::swarm_client::activity(&request)));
        handle.update_if(move |state, _| {
            let viewer = &mut state.orchestrator_activity;
            if viewer.generation != generation
                || viewer.session_id.as_deref() != Some(&request.session_id)
            {
                return false;
            }
            viewer.loading = false;
            viewer.initial_load_finished = true;
            match result {
                Ok(page) => {
                    viewer.error.clear();
                    if let Some(history) = viewer.history_entries.as_mut() {
                        let last_sequence = history.last().map_or(0, |entry| entry.sequence);
                        history.extend(
                            page.entries
                                .iter()
                                .filter(|entry| entry.sequence > last_sequence)
                                .cloned(),
                        );
                    }
                    viewer.entries.extend(page.entries);
                    if viewer.entries.len() > 50 {
                        viewer.entries.drain(..viewer.entries.len() - 50);
                    }
                    if page.has_more && request.after_sequence.is_some() {
                        viewer.requested_at = Some(Instant::now() - Duration::from_secs(5));
                    }
                }
                Err(error) => viewer.error = error,
            }
            true
        });
    });
}

fn start_history_load(state: &mut State) {
    let Some(summary) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return;
    };
    let viewer = &mut state.orchestrator_activity;
    if viewer.session_id.as_deref() != Some(summary.id.as_str())
        || viewer.history_loading
        || viewer.history_entries.is_some()
    {
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let session_id = summary.id.clone();
    let workspace_id = summary.workspace_id.clone();
    let generation = viewer.generation;
    viewer.history_loading = true;
    viewer.history_error.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Activity runtime unavailable".to_owned())
            .and_then(|runtime| {
                runtime.block_on(async {
                    let mut entries = Vec::new();
                    let mut after_sequence = 0;
                    loop {
                        let request = activity::Request {
                            version: activity::VERSION,
                            workspace_id: workspace_id.clone(),
                            session_id: session_id.clone(),
                            after_sequence: Some(after_sequence),
                            limit: beale_contracts::swarm::MAX_BOARD_PAGE,
                        };
                        let page = crate::swarm_client::activity(&request).await?;
                        if page.has_more && page.entries.is_empty() {
                            return Err("Orchestrator history did not advance".into());
                        }
                        if let Some(last) = page.entries.last() {
                            after_sequence = last.sequence;
                        }
                        entries.extend(page.entries);
                        if !page.has_more {
                            break;
                        }
                    }
                    Ok::<_, String>(entries)
                })
            });
        handle.update_if(move |state, _| {
            let viewer = &mut state.orchestrator_activity;
            if viewer.generation != generation
                || viewer.session_id.as_deref() != Some(session_id.as_str())
            {
                return false;
            }
            viewer.history_loading = false;
            match result {
                Ok(mut entries) => {
                    let last_sequence = entries.last().map_or(0, |entry| entry.sequence);
                    entries.extend(
                        viewer
                            .entries
                            .iter()
                            .filter(|entry| entry.sequence > last_sequence)
                            .cloned(),
                    );
                    viewer.history_entries = Some(entries);
                    viewer.history_error.clear();
                }
                Err(error) => viewer.history_error = error,
            }
            true
        });
    });
}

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
    if !execution_enabled(state) || !state.session_swarm_graph_open {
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
            .and_then(|runtime| runtime.block_on(crate::swarm_client::execution(&request)));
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
            apply_execution_result(state, result)
        });
    });
}

fn apply_execution_result(state: &mut State, result: Result<execution::Response, String>) -> bool {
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
                        .any(|resource| {
                            &resource.id == id
                                || resource.agents.iter().any(|agent| &agent.id == id)
                        })
                    && !snapshot.completed.iter().any(|item| &item.agent.id == id)
            }) {
                state.session_execution_popup = None;
            }
            state.session_execution = Some(snapshot);
            changed
        }
        Err(_) => {
            let changed = !state.session_execution_error;
            state.session_execution_error = true;
            changed
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageMenu {
    Tokens,
    Cache,
    Subagents,
    Findings,
}

impl UsageMenu {
    fn anchor(self) -> &'static str {
        match self {
            Self::Tokens => "session-sidenav-token-row",
            Self::Cache => "session-sidenav-cache-row",
            Self::Subagents => "session-sidenav-subagents-row",
            Self::Findings => "session-sidenav-findings-row",
        }
    }
}

fn finding_rating_summary(records: &[SessionFinding]) -> String {
    let mut critical = 0;
    let mut high = 0;
    let mut medium = 0;
    let mut low = 0;
    for record in records {
        match record.rating {
            Rating::Critical => critical += 1,
            Rating::High => high += 1,
            Rating::Medium => medium += 1,
            Rating::Low => low += 1,
        }
    }
    let medium_or_lower = medium + low;
    let compact = critical > 0 && high > 0 && medium_or_lower > 0;
    let mut parts = Vec::new();
    if critical > 0 {
        parts.push(format!(
            "{critical} {}",
            if compact { "Crit" } else { "Critical" }
        ));
    }
    if high > 0 {
        parts.push(format!("{high} High"));
    }
    if medium_or_lower > 0 {
        let label = if medium > 0 {
            if compact { "Med" } else { "Medium" }
        } else {
            "Low"
        };
        parts.push(format!(
            "{medium_or_lower} {label}{}",
            if medium > 0 && low > 0 { "-" } else { "" }
        ));
    }
    parts.join(", ")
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
) -> Vec<SessionSubagentSummary> {
    let mut entries = BTreeMap::new();
    if let Some(detail) = detail {
        for item in &detail.subagents {
            entries.insert(item.id.clone(), item.clone());
        }
    }
    for event in live_events {
        if let Some(item) = &event.subagent {
            entries.insert(item.id.clone(), item.clone());
        }
    }
    entries.into_values().collect()
}

fn activates_sidenav(name: &str) -> bool {
    matches!(
        name,
        "lead_create"
            | "finding_create"
            | "findings_create"
            | "claim_create"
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
        .child(icon(content.mark, 16.0).color(theme.color("#aaaaaa")))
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
    let subagents = subagent_entries(detail, live_events);
    let active_subagents = subagents
        .iter()
        .filter(|item| item.status == "active")
        .count();
    let unconfirmed_subagents = subagents
        .iter()
        .filter(|item| matches!(item.status.as_str(), "stopping" | "uncertain"))
        .count();
    let show_subagents = !subagents.is_empty();
    let findings = &state.session_findings;
    let show_findings = detail
        .and_then(|detail| detail.summary.as_ref())
        .is_some_and(|summary| {
            findings.session_id.as_deref() == Some(summary.id.as_str())
                && crate::extensions_view::findings_enabled(state, &summary.workspace_id)
                && (!findings.records.is_empty() || !findings.error.is_empty())
        });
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
        .fill(Color::TRANSPARENT)
        .border(1.0, theme.color("#303030"))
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
                        .child(icon(&SESSION_TRACKING, 16.0).color(theme.color("#aaaaaa"))),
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
    if show_subagents || show_findings {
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
                .label(if state.session_stop_pending {
                    format!("{count} subagents, stop pending")
                } else {
                    format!("{count} subagents, {active_subagents} active, {unconfirmed_subagents} unconfirmed")
                })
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
                .child(icon(&AGENT, 16.0).color(theme.color("#aaaaaa")))
                .child(
                    text(format!("{count} Subagents"))
                        .key("session-sidenav-subagents")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#e7e7e7")),
                )
                .child(row().grow(1.0))
                .child(
                    text(if state.session_stop_pending {
                        "Stop pending".to_owned()
                    } else if unconfirmed_subagents > 0 {
                        format!("{active_subagents} Active, {unconfirmed_subagents} Unconfirmed")
                    } else {
                        format!("{active_subagents} Active")
                    })
                        .key("session-sidenav-subagents-active")
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    if show_findings {
        let count = findings.records.len();
        let breakdown = finding_rating_summary(&findings.records);
        let rating_display = if findings.error.is_empty() {
            breakdown.clone()
        } else {
            "Unavailable".to_owned()
        };
        sidebar = sidebar.child(
            row()
                .key("session-sidenav-findings-row")
                .w_full()
                .h(30.0)
                .px(2.0)
                .center_y()
                .gap(8.0)
                .role("group")
                .label(if findings.error.is_empty() {
                    format!("{count} findings. {breakdown}")
                } else {
                    "Session findings unavailable".to_owned()
                })
                .radius(8.0)
                .fill(if active_menu == Some(UsageMenu::Findings) {
                    theme.color("#303030")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_hover(|state: &mut State| {
                    state.session_usage_row_hovered = Some(UsageMenu::Findings);
                    open_menu(state, UsageMenu::Findings);
                })
                .on_hover_change(|state: &mut State, inside, _| {
                    if inside {
                        state.session_usage_row_hovered = Some(UsageMenu::Findings);
                        open_menu(state, UsageMenu::Findings);
                    } else if state.session_usage_row_hovered == Some(UsageMenu::Findings) {
                        state.session_usage_row_hovered = None;
                        if !state.session_usage_popup_hovered {
                            state.session_usage_menu = None;
                        }
                    }
                })
                .hover_delays(Duration::ZERO, Duration::from_millis(250))
                .child(icon(&SESSION_FINDINGS, 16.0).color(theme.color("#aaaaaa")))
                .child(
                    text(if findings.error.is_empty() {
                        format!("{count} Findings")
                    } else {
                        "— Findings".to_owned()
                    })
                    .key("session-sidenav-findings")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#e7e7e7")),
                )
                .child(row().grow(1.0))
                .child(
                    text(rating_display.clone())
                        .key("session-sidenav-findings-ratings")
                        .min_w(0.0)
                        .shrink()
                        .fade_truncate()
                        .help_when_truncated(rating_display)
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    sidebar
}

fn activity_agent_label(id: &str, agents: &[SessionSubagentSummary]) -> String {
    if id == "operator" {
        return "User".into();
    }
    agents.iter().find(|agent| agent.id == id).map_or_else(
        || format!("Agent {}", id.get(..8).unwrap_or(id)),
        |agent| {
            if agent.role == "orchestrator" {
                "Orchestrator".into()
            } else {
                format!("{} · {}", agent.role, id.get(..8).unwrap_or(id))
            }
        },
    )
}

fn activity_kind_icon(kind: activity::Kind) -> &'static Icon {
    match kind {
        activity::Kind::Spawned => &AGENT,
        activity::Kind::CancellationRequested => &CLOCK,
        activity::Kind::Message => &CHAT_BUBBLE,
        activity::Kind::Steered => &ARROW_RIGHT,
        activity::Kind::Completed => &CHECK,
        activity::Kind::Failed => &CLOSE,
        activity::Kind::Cancelled => &STOP,
    }
}

fn activity_title(entry: &activity::Entry, agents: &[SessionSubagentSummary]) -> String {
    let actor = activity_agent_label(&entry.actor_id, agents);
    let target = entry
        .target_id
        .as_deref()
        .map(|id| activity_agent_label(id, agents));
    match entry.kind {
        activity::Kind::Spawned => format!("Spawned {}", entry.detail),
        activity::Kind::CancellationRequested => {
            format!("Cancel requested for {}", target.unwrap_or_default())
        }
        activity::Kind::Message => format!(
            "{actor} messaged {}",
            target.unwrap_or_else(|| "all agents".into())
        ),
        activity::Kind::Steered => format!("{actor} sent direction"),
        activity::Kind::Completed => format!("{actor} completed"),
        activity::Kind::Failed => format!("{actor} failed"),
        activity::Kind::Cancelled => format!("{actor} cancelled"),
    }
}

fn activity_row(
    entry: &activity::Entry,
    agents: &[SessionSubagentSummary],
    theme: ThemeStyle<'_>,
    in_card: bool,
) -> El {
    let show_detail = matches!(
        entry.kind,
        activity::Kind::Message | activity::Kind::Steered
    );
    let title = text(activity_title(entry, agents))
        .min_w(0.0)
        .font(ui_font(12.0, 400.0))
        .color(theme.color("#e7e7e7"));
    let title = if in_card {
        title.fade_truncate()
    } else {
        title.wrap()
    };
    let heading = row()
        .w_full()
        .min_h(30.0)
        .px(if in_card { 2.0 } else { 0.0 })
        .center_y()
        .gap(8.0)
        .child(icon(activity_kind_icon(entry.kind), 15.0).color(theme.color("#aaaaaa")))
        .child(title.grow(1.0));
    let mut line = col()
        .key(format!(
            "orchestrator-{}-{}",
            if in_card { "activity" } else { "history" },
            entry.sequence
        ))
        .w_full()
        .py(if in_card { 0.0 } else { 9.0 })
        .gap(4.0)
        .border_sides(
            if in_card {
                [0.0; 4]
            } else {
                [0.0, 0.0, 1.0, 0.0]
            },
            theme.color("#303030"),
        )
        .child(heading);
    if show_detail && !in_card {
        line = line.child(
            text(entry.detail.clone())
                .w_full()
                .pl(23.0)
                .wrap()
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#a6a6a6")),
        );
    }
    if in_card {
        let sequence = entry.sequence;
        line = line
            .on_hover_change(move |state: &mut State, inside, _| {
                let viewer = &mut state.orchestrator_activity;
                if inside {
                    viewer.hovered_sequence = Some(sequence);
                    viewer.hovered_row_sequence = Some(sequence);
                } else if viewer.hovered_row_sequence == Some(sequence) {
                    viewer.hovered_row_sequence = None;
                    if !viewer.popup_hovered && viewer.hovered_sequence == Some(sequence) {
                        viewer.hovered_sequence = None;
                    }
                }
            })
            .hover_delays(Duration::ZERO, Duration::from_millis(350));
    }
    line
}

fn activity_time(at_ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at_ms.min(i64::MAX as u64) as i64)
        .map_or_else(
            || "Time unavailable".into(),
            |time| {
                time.with_timezone(&chrono::Local)
                    .format("%b %-d, %Y · %-I:%M:%S %p")
                    .to_string()
            },
        )
}

fn activity_detail_row(label: &'static str, value: String, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(
            text(label)
                .w(64.0)
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#929292")),
        )
        .child(
            text(value)
                .grow(1.0)
                .min_w(0.0)
                .wrap()
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#dddddd")),
        )
}

pub(crate) fn activity_popup(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if state.orchestrator_activity.history_open {
        return None;
    }
    let sequence = state.orchestrator_activity.hovered_sequence?;
    let entry = state
        .orchestrator_activity
        .entries
        .iter()
        .find(|entry| entry.sequence == sequence)?;
    let agents = subagent_entries(state.active_session.as_ref(), &state.session_live_events);
    let kind = match entry.kind {
        activity::Kind::Spawned => "Spawned",
        activity::Kind::CancellationRequested => "Cancellation requested",
        activity::Kind::Message => "Message",
        activity::Kind::Steered => "Direction",
        activity::Kind::Completed => "Completed",
        activity::Kind::Failed => "Failed",
        activity::Kind::Cancelled => "Cancelled",
    };
    let actor = format!(
        "{} · {}",
        activity_agent_label(&entry.actor_id, &agents),
        entry.actor_id
    );
    let mut details = col()
        .w_full()
        .gap(9.0)
        .child(activity_detail_row("Event", kind.to_owned(), theme))
        .child(activity_detail_row(
            "Time",
            activity_time(entry.at_ms),
            theme,
        ))
        .child(activity_detail_row("Actor", actor, theme));
    if let Some(target_id) = entry.target_id.as_deref() {
        details = details.child(activity_detail_row(
            "Target",
            format!("{} · {target_id}", activity_agent_label(target_id, &agents)),
            theme,
        ));
    }
    details = details
        .child(activity_detail_row("Run", entry.run_id.clone(), theme))
        .child(activity_detail_row(
            "Sequence",
            entry.sequence.to_string(),
            theme,
        ));
    Some(
        sidenav_popup_surface(
            col()
                .key("orchestrator-activity-popup")
                .role("dialog")
                .label("Orchestrator event details")
                .w(350.0)
                .padding(14.0)
                .gap(10.0)
                .child(
                    text(activity_title(entry, &agents))
                        .w_full()
                        .wrap()
                        .font(ui_font(14.0, 550.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(
                    col()
                        .w_full()
                        .max_h(420.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(
                            details.child(
                                col()
                                    .w_full()
                                    .gap(4.0)
                                    .child(
                                        text("Details")
                                            .font(ui_font(11.0, 400.0))
                                            .color(theme.color("#929292")),
                                    )
                                    .child(
                                        text(entry.detail.clone())
                                            .key("orchestrator-activity-popup-detail")
                                            .w_full()
                                            .wrap()
                                            .font(ui_font(12.0, 400.0))
                                            .color(theme.color("#dddddd")),
                                    ),
                            ),
                        ),
                ),
            state,
            theme,
        )
        .on_hover_change(|state: &mut State, inside, _| {
            let viewer = &mut state.orchestrator_activity;
            viewer.popup_hovered = inside;
            if !inside && viewer.hovered_row_sequence.is_none() {
                viewer.hovered_sequence = None;
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(350))
        .anchored_fit(
            format!("orchestrator-activity-{sequence}"),
            Side::Left,
            Align::Start,
            24.0,
        ),
    )
}

pub(crate) fn close_history(state: &mut State) {
    state.orchestrator_activity.history_open = false;
}

pub(crate) fn history_dialog(state: &State, theme: ThemeStyle<'_>, window_height: f32) -> [El; 2] {
    let agents = subagent_entries(state.active_session.as_ref(), &state.session_live_events);
    let viewer = &state.orchestrator_activity;
    let entries = viewer.history_entries.as_ref().unwrap_or(&viewer.entries);
    let mut body = col().key("orchestrator-history-events").w_full();
    for entry in entries.iter().rev() {
        body = body.child(activity_row(entry, &agents, theme, false));
    }
    if entries.is_empty() {
        body = body.child(
            text(if viewer.history_loading || viewer.loading {
                "Loading activity…"
            } else {
                "No recorded events yet."
            })
            .font(ui_font(12.0, 400.0))
            .color(theme.color("#969696")),
        );
    }
    if viewer.history_loading {
        body = body.child(
            text("Loading full history…")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    if !viewer.history_error.is_empty() {
        body = body.child(
            text(viewer.history_error.clone())
                .w_full()
                .wrap()
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#db8b8b")),
        );
    }
    crate::modal_dialog::render(
        crate::modal_dialog::DialogSpec {
            key: "orchestrator-history-dialog",
            title: "Orchestrator activity",
            width: 620.0,
            focus_return: "orchestrator-show-more",
        },
        body.max_h((window_height - 220.0).clamp(180.0, 700.0)),
        row().w_full().child(el().grow(1.0)).child(
            crate::modal_dialog::footer_button("Done", theme)
                .key("orchestrator-history-done")
                .on_press(close_history),
        ),
        theme,
        close_history,
    )
    .map(El::raise)
}

pub(crate) fn orchestrator_card(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let agents = subagent_entries(state.active_session.as_ref(), &state.session_live_events);
    let orchestrator = agents.iter().find(|agent| agent.role == "orchestrator")?;
    let session_id = state.active_session.as_ref()?.summary.as_ref()?.id.as_str();
    let viewer = &state.orchestrator_activity;
    let current = viewer.session_id.as_deref() == Some(session_id);
    let mut rows = col().w_full().gap(2.0);
    if current {
        for entry in viewer.entries.iter().rev().take(5) {
            rows = rows.child(activity_row(entry, &agents, theme, true));
        }
    }
    if !current || viewer.entries.is_empty() {
        rows = rows.child(
            text(if viewer.loading && !viewer.initial_load_finished {
                "Loading activity…"
            } else {
                "No recorded events yet."
            })
            .key("session-orchestrator-empty")
            .font(ui_font(12.0, 400.0))
            .color(theme.color("#969696")),
        );
    }
    if current && !viewer.error.is_empty() {
        rows = rows.child(
            text(viewer.error.clone())
                .w_full()
                .wrap()
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#db8b8b")),
        );
    }
    if current && viewer.entries.len() > 5 {
        rows = rows.child(
            el().key("orchestrator-show-more")
                .role("button")
                .label("Show full orchestrator activity")
                .w_full()
                .h(30.0)
                .pl(25.0)
                .center_y()
                .radius(8.0)
                .hover(theme.color("#303030"))
                .on_press(|state: &mut State| {
                    state.orchestrator_activity.history_open = true;
                    state.orchestrator_activity.hovered_sequence = None;
                    state.orchestrator_activity.hovered_row_sequence = None;
                    state.orchestrator_activity.popup_hovered = false;
                    start_history_load(state);
                })
                .child(
                    text("Show more")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    let mut status = orchestrator.status.chars();
    let status = status.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(status).collect()
    });
    let selected_orchestrator = orchestrator.clone();
    Some(
        col()
            .key("session-orchestrator-card")
            .role("group")
            .label("Orchestrator activity")
            .w(WIDTH)
            .px(16.0)
            .pt(14.0)
            .pb(12.0)
            .gap(8.0)
            .radius(18.0)
            .continuous_corners()
            .fill(Color::TRANSPARENT)
            .border(1.0, theme.color("#303030"))
            .child(
                row()
                    .w_full()
                    .h(24.0)
                    .center_y()
                    .gap(3.0)
                    .child(
                        text("Orchestrator")
                            .key("session-orchestrator-title")
                            .font(ui_font(14.0, 400.0))
                            .color(theme.color("#aaaaaa")),
                    )
                    .child(
                        el().key("session-orchestrator-view")
                            .role("button")
                            .label("View orchestrator session in Canvas")
                            .help("View orchestrator session in Canvas")
                            .size(24.0, 24.0)
                            .center()
                            .radius(6.0)
                            .hover(theme.color("#303030"))
                            .on_press(move |state: &mut State| {
                                crate::subagent_canvas::open(state, selected_orchestrator.clone())
                            })
                            .child(icon(&VIEW, 15.0).color(theme.color("#aaaaaa"))),
                    )
                    .child(el().grow(1.0))
                    .child(
                        text(status)
                            .key("session-orchestrator-status")
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#969696")),
                    ),
            )
            .child(rows.key("session-orchestrator-events")),
    )
}

pub(crate) fn stack(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut cards = col()
        .key("session-sidenav-cards")
        .w(WIDTH)
        .gap(12.0)
        .child(render(state, theme));
    if let Some(card) = orchestrator_card(state, theme) {
        cards = cards.child(card);
    }
    cards
}

fn sidenav_popup_surface(panel: El, state: &State, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(panel, crate::content_surface_background(&state.appearance))
        .border(1.0, theme.color("#3a3a3a"))
}

pub(crate) fn execution_popup(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let id = state.session_execution_popup.as_ref()?;
    let snapshot = crate::swarm_graph::current_execution(state)?;
    if let Some(item) = snapshot.completed.iter().find(|item| &item.agent.id == id) {
        let panel = col()
            .key("session-execution-popup")
            .role("dialog")
            .label("Completed agent")
            .w(350.0)
            .padding(14.0)
            .gap(8.0)
            .child(
                text(&item.agent.role)
                    .font(ui_font(14.0, 550.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text(format!(
                    "Completed / {}",
                    state.fleet.execution_server_name(&item.server_id)
                ))
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#aaaaaa")),
            );
        return Some(
            sidenav_popup_surface(panel, state, theme)
                .anchored_fit(
                    format!("session-execution-agent-{id}"),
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
        );
    }
    let resource = snapshot
        .servers
        .iter()
        .flat_map(|server| &server.resources)
        .find(|resource| {
            &resource.id == id || resource.agents.iter().any(|agent| &agent.id == id)
        })?;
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
        sidenav_popup_surface(panel, state, theme)
            .anchored_fit(
                if resource.id == *id {
                    format!("session-execution-resource-{id}")
                } else {
                    format!("session-execution-agent-{id}")
                },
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

fn subagent_popup(
    state: &State,
    detail: Option<&SessionDetail>,
    live_events: &[SessionStreamEvent],
    expanded: [bool; 3],
    theme: ThemeStyle<'_>,
) -> El {
    let entries = subagent_entries(detail, live_events);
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
                    "queued" | "dispatching" | "active" | "stopping" | "uncertain"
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
    sidenav_popup_surface(panel, state, theme)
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

fn findings_popup(state: &State, theme: ThemeStyle<'_>) -> El {
    let viewer = &state.session_findings;
    let mut content = col().w_full().gap(2.0);
    for record in &viewer.records {
        let id = record.id.clone();
        content = content.child(
            row()
                .key(format!("session-finding-{}", record.id))
                .role("button")
                .label(format!("Open finding: {}", record.title))
                .w_full()
                .h(34.0)
                .px(6.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .hover(theme.color("#3b3b3b"))
                .on_press(move |state: &mut State| {
                    state.session_usage_menu = None;
                    state.session_usage_row_hovered = None;
                    state.session_usage_popup_hovered = false;
                    crate::findings_view::open_session_record(state, id.clone());
                })
                .child(
                    text(record.title.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .help_when_truncated(record.title.clone())
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(
                    text(record.rating.name())
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#929292")),
                ),
        );
    }
    if !viewer.error.is_empty() {
        content = content.child(
            text(viewer.error.clone())
                .w_full()
                .wrap()
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#db8b8b")),
        );
    }
    let panel = col()
        .key("session-findings-popup")
        .role("dialog")
        .label("Session findings")
        .w(350.0)
        .padding(14.0)
        .gap(10.0)
        .child(
            text("Findings")
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(content.max_h(480.0).scroll(ScrollSpec {
            stick_bottom: false,
        }));
    sidenav_popup_surface(panel, state, theme)
        .anchored_fit(UsageMenu::Findings.anchor(), Side::Left, Align::Start, 24.0)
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
    let subagent_expanded = state.session_subagent_expanded;
    let elapsed_ms = state.session_role_live_ms();
    if menu == UsageMenu::Subagents {
        return subagent_popup(state, detail, live_events, subagent_expanded, theme);
    }
    if menu == UsageMenu::Findings {
        return findings_popup(state, theme);
    }
    let scoped = crate::sessions::detail_for_agent(detail, live_events, agent_role, elapsed_ms);
    let detail = scoped.as_ref();
    let points = detail.map_or(&[][..], |detail| detail.usage_snapshots.as_slice());
    let selected = selected.min(points.len().saturating_sub(1));
    let title = match menu {
        UsageMenu::Tokens => "Session tokens",
        UsageMenu::Cache => "Cache usage",
        UsageMenu::Subagents => unreachable!(),
        UsageMenu::Findings => unreachable!(),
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
            UsageMenu::Subagents => unreachable!(),
            UsageMenu::Findings => unreachable!(),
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
            UsageMenu::Subagents => unreachable!(),
            UsageMenu::Findings => unreachable!(),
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
    sidenav_popup_surface(panel, state, theme)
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
    use rune::{Env, Runtime, WheelEvent};

    #[test]
    fn switching_between_sessions_with_sidenavs_keeps_content_width() {
        let mut state = crate::visual_preview::fixture("session");
        state.session_sidenav_visible = true;
        let mut next = state.active_session.clone().unwrap();
        next.summary.as_mut().unwrap().id = "session-next-example".into();
        next.has_campaign_activity = true;
        let generation = state.session_generation;
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let before = runtime.presented("content-surface").unwrap().0[2];
        assert!(runtime.find("session-sidenav-slot").is_some());

        runtime.state.active_session = None;
        runtime.state.session_loading_id = Some("session-next-example".into());
        runtime.state.session_busy = true;
        runtime.frame(1.0 / 60.0);
        let loading = runtime.presented("content-surface").unwrap().0[2];
        assert!(runtime.find("session-sidenav-slot").is_some());
        assert!((loading - before).abs() < 0.1);

        runtime.state.finish_session_load(generation, Ok(next));
        runtime.frame(2.0 / 60.0);
        let after = runtime.presented("content-surface").unwrap().0[2];
        assert!(runtime.find("session-sidenav-slot").is_some());
        assert!((after - before).abs() < 0.1);
    }

    #[test]
    fn session_findings_show_slim_ratings_and_open_a_sidenav_popup() {
        let mut state = crate::visual_preview::fixture("session");
        state.features.push(crate::extensions_view::FeatureEntry {
            id: beale_findings::FEATURE_ID.into(),
            name: "Findings".into(),
            description: String::new(),
            enabled: true,
            has_prompt_extension: true,
            tool_count: 0,
            min_tool_count: 0,
            max_tool_count: 0,
            workspace_ids: vec![],
            all_workspaces: true,
        });
        state.session_findings.session_id = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .map(|s| s.id.clone());
        state.session_findings.records =
            [Rating::Critical, Rating::High, Rating::Medium, Rating::Low]
                .into_iter()
                .enumerate()
                .map(|(index, rating)| SessionFinding {
                    id: format!("F{}", index + 1),
                    title: format!("Synthetic finding {}", index + 1),
                    rating,
                })
                .collect();
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let elements = runtime.elements();
        let ratings = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("session-sidenav-findings-ratings"))
            .unwrap();
        assert_eq!(ratings.text.as_deref(), Some("1 Crit, 1 High, 2 Med-"));
        let (x, y) = runtime.find("session-sidenav-findings-row").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        assert!(runtime.find("session-findings-popup").is_some());
        assert!(runtime.find("session-finding-F1").is_some());
        assert!(!runtime.state.canvas_open);

        let (x, y) = runtime.find("session-finding-F1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.25);
        assert!(runtime.find("session-findings-popup").is_some());
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.3);
        assert!(crate::findings_view::session_dialog_open(&runtime.state));
        assert!(runtime.find("session-findings-popup").is_none());
        assert!(runtime.find("finding-detail-dialog").is_some());
    }

    #[test]
    fn orchestrator_activity_is_a_separate_session_card() {
        let state = crate::visual_preview::fixture("session-orchestrator-activity");
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-sidenav").is_some());
        assert!(runtime.find("session-orchestrator-card").is_some());
        assert!(runtime.find("orchestrator-activity-3").is_some());
        let session = runtime.find("session-sidenav").unwrap();
        let activity = runtime.find("session-orchestrator-card").unwrap();
        assert!(activity.1 > session.1);
        assert!(!runtime.elements().iter().any(|element| {
            element.text.as_deref() == Some("I am reviewing the synthetic parser boundary.")
        }));

        let mut classic = Runtime::new(
            crate::visual_preview::fixture("session"),
            crate::view,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        classic.frame(0.0);
        assert!(classic.find("session-orchestrator-card").is_none());
    }

    #[test]
    fn orchestrator_event_kinds_have_distinct_visible_icons() {
        let kinds = [
            activity::Kind::Spawned,
            activity::Kind::CancellationRequested,
            activity::Kind::Message,
            activity::Kind::Steered,
            activity::Kind::Completed,
            activity::Kind::Failed,
            activity::Kind::Cancelled,
        ];
        let names = kinds
            .into_iter()
            .map(|kind| activity_kind_icon(kind).name)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(names.len(), kinds.len());
        for kind in kinds {
            let coverage = rune::text::icon_coverage(activity_kind_icon(kind), 15);
            assert!(coverage.iter().filter(|&&pixel| pixel > 0).count() > 8);
        }
    }

    #[test]
    fn orchestrator_card_opens_its_session_in_canvas() {
        let state = crate::visual_preview::fixture("session-orchestrator-activity");
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-orchestrator-status").is_some());
        let (x, y) = runtime.find("session-orchestrator-view").unwrap();
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.canvas_open);
        let canvas = runtime.state.canvas_subagent.as_ref().unwrap();
        assert_eq!(canvas.summary.role, "orchestrator");
        assert_eq!(canvas.summary.id, "agent-orchestrator-example");
    }

    #[test]
    fn empty_orchestrator_activity_stays_stable_during_refresh() {
        let mut state = crate::visual_preview::fixture("session-orchestrator-activity");
        state.orchestrator_activity.entries.clear();
        state.orchestrator_activity.loading = true;
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("Loading activity…"))
        );

        runtime.state.orchestrator_activity.loading = false;
        runtime.state.orchestrator_activity.initial_load_finished = true;
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("No recorded events yet."))
        );

        runtime.state.orchestrator_activity.loading = true;
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("No recorded events yet."))
        );
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("Loading activity…"))
        );
    }

    #[test]
    fn orchestrator_card_shows_five_events_with_full_history_dialog_and_event_popup() {
        let mut state = crate::visual_preview::fixture("session-orchestrator-activity");
        let example = state.orchestrator_activity.entries.last().unwrap().clone();
        let full_detail = "Synthetic event detail with a complete explanation. ".repeat(5);
        for sequence in 4..=7 {
            state.orchestrator_activity.entries.push(activity::Entry {
                sequence,
                at_ms: 1_800_000_000_000 + sequence * 1_000,
                detail: full_detail.clone(),
                ..example.clone()
            });
        }
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("orchestrator-activity-7").is_some());
        assert!(runtime.find("orchestrator-activity-3").is_some());
        assert!(runtime.find("orchestrator-activity-2").is_none());
        assert!(runtime.find("orchestrator-show-more").is_some());

        let (x, y) = runtime.find("orchestrator-activity-7").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("orchestrator-activity-popup").is_some());
        assert_eq!(
            runtime
                .elements()
                .iter()
                .find(|item| item.key.as_deref() == Some("orchestrator-activity-popup-detail"))
                .and_then(|item| item.text.as_deref()),
            Some(full_detail.as_str())
        );
        runtime.frame(0.2);
        let (popup_x, popup_y) = runtime.find("orchestrator-activity-popup").unwrap();
        runtime.pointer_move(popup_x, popup_y);
        runtime.frame(0.05);
        assert!(runtime.state.orchestrator_activity.popup_hovered);
        runtime.frame(0.4);
        assert!(runtime.find("orchestrator-activity-popup").is_some());

        let (x, y) = runtime.find("orchestrator-show-more").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        let full_history = runtime.state.orchestrator_activity.entries.clone();
        runtime.state.orchestrator_activity.entries.drain(..2);
        runtime.state.orchestrator_activity.history_entries = Some(full_history);
        runtime.frame(0.0);
        assert!(runtime.find("orchestrator-history-dialog").is_some());
        assert!(runtime.find("orchestrator-history-1").is_some());
        assert!(runtime.find("orchestrator-history-7").is_some());
        assert!(runtime.find("orchestrator-activity-popup").is_none());
    }

    #[test]
    fn long_orchestrator_history_keeps_dialog_actions_inside_a_short_window() {
        let mut state = crate::visual_preview::fixture("session-orchestrator-activity");
        let example = state.orchestrator_activity.entries.last().unwrap().clone();
        for sequence in 4..=40 {
            state.orchestrator_activity.entries.push(activity::Entry {
                sequence,
                at_ms: 1_800_000_000_000 + sequence * 1_000,
                ..example.clone()
            });
        }
        state.orchestrator_activity.history_entries =
            Some(state.orchestrator_activity.entries.clone());
        state.orchestrator_activity.history_open = true;
        let mut runtime = Runtime::new(state, crate::view, (900.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        let (dialog, _) = runtime.presented("orchestrator-history-dialog").unwrap();
        assert!(
            dialog[1] >= 16.0 && dialog[1] + dialog[3] <= 584.0,
            "{dialog:?}"
        );
        let (body, _) = runtime.presented("orchestrator-history-events").unwrap();
        let (x, y) = runtime.find("orchestrator-history-done").unwrap();
        assert!(y > 0.0 && y < 600.0);
        runtime.wheel_event(
            WheelEvent::new(0.0, -5_000.0)
                .at(body[0] + body[2] / 2.0, body[1] + body[3] / 2.0)
                .precise(true),
        );
        runtime.frame(0.0);
        let (oldest, _) = runtime.presented("orchestrator-history-1").unwrap();
        assert!(oldest[1] >= body[1] && oldest[1] + oldest[3] <= body[1] + body[3]);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.find("orchestrator-history-dialog").is_none());
    }

    #[test]
    fn saved_subagent_opens_session_sidenav_by_default() {
        let mut state = crate::visual_preview::fixture("session-swarm");
        state.session_sidenav_visible = false;
        state.session_sidenav_triggered = false;
        let detail = state.active_session.as_mut().unwrap();
        detail.subagents.push(SessionSubagentSummary {
            id: "agent-example-1".into(),
            parent_role: "main".into(),
            role: "Example helper".into(),
            task: "Inspect a synthetic fixture".into(),
            status: "active".into(),
            completed_at_ms: 0,
        });
        let detail = detail.clone();
        state.open_session_sidenav_for_activity(&detail);
        assert!(state.session_sidenav_visible);
        assert!(state.session_sidenav_triggered);
    }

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
    fn session_sidenav_counts_orchestrator_and_its_workers() {
        let mut state = crate::visual_preview::fixture("session-swarm");
        let coordinator_id = uuid::Uuid::new_v4().to_string();
        let worker_id = uuid::Uuid::new_v4().to_string();
        state.active_session.as_mut().unwrap().subagents = vec![SessionSubagentSummary {
            id: coordinator_id,
            parent_role: "main".into(),
            role: "orchestrator".into(),
            task: "Coordinate synthetic work".into(),
            status: "active".into(),
            completed_at_ms: 0,
        }];
        state.session_live_events = vec![SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            agent_role: "orchestrator".into(),
            subagent_id: worker_id.clone(),
            subagent: Some(SessionSubagentSummary {
                id: worker_id.clone(),
                parent_role: "orchestrator".into(),
                role: "worker".into(),
                task: "Inspect a synthetic fixture".into(),
                status: "active".into(),
                completed_at_ms: 0,
            }),
            ..Default::default()
        }];
        state.session_usage_menu = Some(UsageMenu::Subagents);
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert_eq!(
            runtime
                .elements()
                .iter()
                .find(|item| item.key.as_deref() == Some("session-sidenav-subagents"))
                .and_then(|item| item.text.as_deref()),
            Some("2 Subagents")
        );
        assert!(
            runtime
                .find(&format!("session-subagent-{worker_id}"))
                .is_some()
        );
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
    fn swarm_sidenav_keeps_subagent_count_without_execution_rows() {
        let mut state = crate::visual_preview::fixture("session-swarm");
        state
            .active_session
            .as_mut()
            .unwrap()
            .subagents
            .push(SessionSubagentSummary {
                id: "agent-example-1".into(),
                parent_role: "main".into(),
                role: "Example helper".into(),
                task: "Inspect synthetic code".into(),
                status: "active".into(),
                completed_at_ms: 0,
            });
        state
            .active_session
            .as_mut()
            .unwrap()
            .subagents
            .push(SessionSubagentSummary {
                id: "agent-example-2".into(),
                parent_role: "main".into(),
                role: "Example reviewer".into(),
                task: "Review synthetic results".into(),
                status: "uncertain".into(),
                completed_at_ms: 0,
            });
        let mut runtime = Runtime::new(state, crate::view, (1200.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-sidenav-subagents").is_some());
        assert!(runtime.elements().iter().any(|item| {
            item.key.as_deref() == Some("session-sidenav-subagents-active")
                && item.text.as_deref() == Some("1 Active, 1 Unconfirmed")
        }));
        runtime.state.session_stop_pending = true;
        runtime.state.session_busy = true;
        runtime.state.session_stop_id = Some(uuid::Uuid::new_v4().to_string());
        runtime.frame(1.0);
        assert!(runtime.elements().iter().any(|item| {
            item.key.as_deref() == Some("session-sidenav-subagents-active")
                && item.text.as_deref() == Some("Stop pending")
        }));
        assert!(runtime.find("session-settle-stop").is_some());
        assert!(runtime.find("session-execution-divider").is_none());
        assert!(
            runtime
                .find("session-execution-resource-resource-example-1")
                .is_none()
        );
    }

    #[test]
    fn execution_load_respects_swarm_toggle_and_workspace_scope() {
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
            min_tool_count: 0,
            max_tool_count: 0,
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

    #[test]
    fn failed_execution_refresh_keeps_last_placements() {
        let mut state = crate::visual_preview::fixture("session-swarm-graph");
        let original = state.session_execution.clone().unwrap();
        state.session_execution_popup = Some("resource-example-1".into());

        assert!(apply_execution_result(&mut state, Err("timeout".into())));
        assert!(state.session_execution_error);
        assert_eq!(state.session_execution, Some(original.clone()));
        assert_eq!(
            state.session_execution_popup.as_deref(),
            Some("resource-example-1")
        );
        assert!(!apply_execution_result(&mut state, Err("timeout".into())));

        assert!(apply_execution_result(&mut state, Ok(original)));
        assert!(!state.session_execution_error);
    }

    #[test]
    fn hiding_swarm_keeps_the_last_execution_snapshot() {
        let mut state = crate::visual_preview::fixture("session-swarm-graph");
        let snapshot = state.session_execution.clone();
        state.session_swarm_graph_open = false;
        state.session_execution_popup = Some("resource-example-1".into());

        start_execution_load(&mut state);

        assert_eq!(state.session_execution, snapshot);
        assert!(state.session_execution_popup.is_none());
    }
}
