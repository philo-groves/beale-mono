//! Session tracking, comparison, and scoped token analysis.
use std::collections::BTreeMap;

use beale_contracts::v1::{
    SessionDetail, SessionMetricsResponse, SessionTokenUsage, SessionUsageSnapshot,
};
use rune::{El, col, el, row, text};

use crate::{
    State, ThemeStyle, design,
    icons::SESSION_TOKENS,
    modal_dialog,
    token_charts::{self, ActivityPoint, exact, muted},
    tracking_data::{AgentFilter, ModelTotal, Totals},
    ui_font,
};

pub(crate) fn open(state: &mut State) {
    state.session_usage_menu = None;
    state.session_usage_row_hovered = None;
    state.session_usage_popup_hovered = false;
    state.session_insights_filter = AgentFilter::All;
    state.session_insights_tab = Tab::Overview;
    state.session_insights_compare_id = comparison_options(state)
        .first()
        .map(|item| item.id.clone());
    state.session_insights_compare_metrics = None;
    state.session_insights_open = true;
    refresh(state);
}

fn close(state: &mut State) {
    state.session_insights_open = false;
    state.session_insights_metrics_loading = false;
    state.session_insights_compare_loading = false;
    state.session_insights_metrics_generation =
        state.session_insights_metrics_generation.wrapping_add(1);
    state.session_insights_compare_generation =
        state.session_insights_compare_generation.wrapping_add(1);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Overview,
    Swarm,
    Tokens,
    Compare,
}

fn comparison_options(state: &State) -> Vec<&beale_contracts::v1::SessionSummary> {
    let Some(current) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return Vec::new();
    };
    state
        .session_summaries
        .iter()
        .filter(|item| item.workspace_id == current.workspace_id && item.id != current.id)
        .collect()
}

fn select_comparison(state: &mut State, forward: bool) {
    let options: Vec<_> = comparison_options(state)
        .iter()
        .map(|item| item.id.clone())
        .collect();
    if options.is_empty() {
        return;
    }
    let current = options
        .iter()
        .position(|id| Some(id.as_str()) == state.session_insights_compare_id.as_deref())
        .unwrap_or(0);
    let next = if forward {
        (current + 1) % options.len()
    } else {
        (current + options.len() - 1) % options.len()
    };
    state.session_insights_compare_id = Some(options[next].clone());
    state.session_insights_compare_metrics = None;
    refresh_comparison(state);
}

fn refresh_comparison(state: &mut State) {
    let Some(id) = state.session_insights_compare_id.clone() else {
        return;
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.session_insights_compare_generation =
        state.session_insights_compare_generation.wrapping_add(1);
    let generation = state.session_insights_compare_generation;
    state.session_insights_compare_loading = true;
    state.session_insights_compare_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = crate::sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(crate::sessions::load_metrics(&client, addr, &id))
        })();
        handle.update(move |state, _| {
            if state.session_insights_compare_generation != generation
                || state.session_insights_compare_id.as_deref() != Some(id.as_str())
            {
                return;
            }
            state.session_insights_compare_loading = false;
            match result {
                Ok(metrics) => {
                    state.session_insights_compare_metrics = Some(metrics);
                    state.session_insights_compare_error.clear();
                }
                Err(error) => {
                    state.session_insights_compare_error = error;
                }
            }
        });
    });
}

pub(crate) fn refresh(state: &mut State) {
    let Some(session_id) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.id.clone())
    else {
        return;
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.session_insights_metrics_generation =
        state.session_insights_metrics_generation.wrapping_add(1);
    let generation = state.session_insights_metrics_generation;
    state.session_insights_metrics_loading = true;
    state.session_insights_metrics_error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = crate::sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(crate::sessions::load_metrics(&client, addr, &session_id))
        })();
        handle.update(move |state, _| {
            if state.session_insights_metrics_generation != generation
                || state
                    .active_session
                    .as_ref()
                    .and_then(|detail| detail.summary.as_ref())
                    .is_none_or(|summary| summary.id != session_id)
            {
                return;
            }
            state.session_insights_metrics_loading = false;
            match result {
                Ok(metrics) => {
                    state.session_insights_metrics = Some(metrics);
                    state.session_insights_metrics_error.clear();
                }
                Err(error) => {
                    state.session_insights_metrics_error = error;
                }
            }
        });
    });
    refresh_comparison(state);
}

fn totals(usage: &SessionTokenUsage) -> Totals {
    Totals {
        input: usage.input_tokens,
        output: usage.output_tokens,
        calls: usage.total_calls,
        measured: usage.measured_calls,
        cached: usage.cache_read_tokens,
        cache_input: usage.cache_input_tokens,
        cache_calls: usage.cache_measured_calls,
    }
}

fn model_totals(detail: &SessionDetail, filter: AgentFilter) -> Vec<ModelTotal> {
    let mut models = BTreeMap::<(i32, i32, String), ModelTotal>::new();
    for source in detail
        .model_usage
        .iter()
        .filter(|source| filter.accepts(&source.role))
    {
        let Some(usage) = &source.usage else {
            continue;
        };
        let model = models
            .entry((source.provider, source.method, source.model.clone()))
            .or_insert_with(|| ModelTotal {
                provider: source.provider,
                method: source.method,
                model: source.model.clone(),
                ..Default::default()
            });
        model.roles.insert(source.role.clone());
        let value = totals(usage);
        model.total.input = model.total.input.saturating_add(value.input);
        model.total.output = model.total.output.saturating_add(value.output);
        model.total.calls = model.total.calls.saturating_add(value.calls);
        model.total.measured = model.total.measured.saturating_add(value.measured);
        model.total.cached = model.total.cached.saturating_add(value.cached);
        model.total.cache_input = model.total.cache_input.saturating_add(value.cache_input);
        model.total.cache_calls = model.total.cache_calls.saturating_add(value.cache_calls);
    }
    let mut models: Vec<_> = models.into_values().collect();
    models.sort_by(|a, b| {
        b.total
            .tokens()
            .cmp(&a.total.tokens())
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.provider.cmp(&b.provider))
            .then_with(|| a.method.cmp(&b.method))
    });
    models
}

fn work_label(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

fn activity_points(snapshots: &[SessionUsageSnapshot], filter: AgentFilter) -> Vec<ActivityPoint> {
    if snapshots.iter().any(|point| match filter {
        AgentFilter::All => false,
        AgentFilter::Main => point.main_usage.is_none(),
        AgentFilter::Subagents => point.subagent_usage.is_none(),
    }) {
        return Vec::new();
    }
    // Select actual cumulative samples, including both endpoints. Never interpolate usage.
    let count = snapshots.len().min(7);
    (0..count).map(|i| {
        let index = i * snapshots.len().saturating_sub(1) / count.saturating_sub(1).max(1);
        let point = &snapshots[index];
        let total = match filter {
            AgentFilter::Main => point.main_usage.as_ref().map(totals).unwrap_or_default(),
            AgentFilter::Subagents => point.subagent_usage.as_ref().map(totals).unwrap_or_default(),
            AgentFilter::All => Totals {
            input: point.input_tokens, output: point.output_tokens,
            calls: point.total_calls, measured: point.measured_calls,
            cached: point.cache_read_tokens, cache_input: point.cache_input_tokens,
            cache_calls: point.cache_measured_calls,
            },
        };
        let label = work_label(point.work_duration_ms);
        let description = if total.tokens_unreported() {
            format!("{label} active work: {} calls. Token counts were not reported.", total.calls)
        } else {
            format!("{label} active work: {} cumulative input, {} output, {} total tokens. {} of {} calls reported tokens.", exact(total.input), exact(total.output), exact(total.tokens()), total.measured, total.calls)
        };
        ActivityPoint { id: point.work_duration_ms, key: format!("session-insights-point-{i}"), label, description, total, selected: false }
    }).collect()
}

fn metric(metrics: &SessionMetricsResponse, name: &str) -> u64 {
    metrics
        .values
        .iter()
        .find(|item| item.name == name)
        .map_or(0, |item| item.value)
}

fn duration(ms: u64) -> String {
    let seconds = ms / 1_000;
    if seconds >= 3_600 {
        format!("{}h {:02}m", seconds / 3_600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn metric_tile(
    key: &'static str,
    label: &'static str,
    value: String,
    note: String,
    theme: ThemeStyle<'_>,
) -> El {
    token_charts::card(theme)
        .key(key)
        .min_h(118.0)
        .gap(8.0)
        .child(
            text(label)
                .font(ui_font(11.0, 550.0))
                .color(theme.color("#a8a8a8")),
        )
        .child(
            text(value)
                .font(ui_font(28.0, 600.0))
                .color(theme.color("#eeeeee")),
        )
        .child(muted(note, theme))
}

fn measure_row(label: &'static str, value: String, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(muted(label, theme))
        .child(el().grow(1.0))
        .child(
            text(value)
                .font(ui_font(13.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
}

#[derive(Default)]
struct TurnMeasures {
    tools: u64,
    errors: u64,
    models: u64,
    duration_ms: u64,
}

fn recorded_turns(metrics: &SessionMetricsResponse) -> Vec<TurnMeasures> {
    let mut turns = Vec::<TurnMeasures>::new();
    for event in &metrics.events {
        if event.name == "turn.committed" {
            turns.push(TurnMeasures::default());
        } else if let Some(turn) = turns.last_mut() {
            match event.name.as_str() {
                "tool.success" => turn.tools = turn.tools.saturating_add(event.value),
                "tool.error" => {
                    turn.tools = turn.tools.saturating_add(event.value);
                    turn.errors = turn.errors.saturating_add(event.value);
                }
                "model.call" => turn.models = turn.models.saturating_add(event.value),
                "turn.duration_ms" => turn.duration_ms = event.value,
                _ => {}
            }
        }
    }
    turns
}

fn overview(metrics: &SessionMetricsResponse, inner: f32, theme: ThemeStyle<'_>) -> El {
    let turns = metric(metrics, "turn.committed");
    let tool_ok = metric(metrics, "tool.success");
    let tool_error = metric(metrics, "tool.error");
    let model_calls = metric(metrics, "model.call");
    let columns = if inner >= 760.0 { 4 } else { 2 };
    let mut cards = row().w_full().gap(12.0).equal_columns(columns);
    for tile in [
        metric_tile(
            "session-insights-turns",
            "COMMITTED TURNS",
            exact(turns),
            "Recorded work units".into(),
            theme,
        ),
        metric_tile(
            "session-insights-active-time",
            "ACTIVE WORK",
            duration(metric(metrics, "turn.duration_ms")),
            "Sum of turn durations".into(),
            theme,
        ),
        metric_tile(
            "session-insights-tool-calls",
            "TOOL CALLS",
            exact(tool_ok.saturating_add(tool_error)),
            format!("{} errors", exact(tool_error)),
            theme,
        ),
        metric_tile(
            "session-insights-model-calls",
            "MODEL CALLS",
            exact(model_calls),
            format!(
                "{} sources",
                exact(metric(metrics, "model.distinct_sources"))
            ),
            theme,
        ),
    ] {
        cards = cards.child(tile);
    }
    let mut body = col().w_full().gap(16.0).child(cards);
    let avg_model = metric(metrics, "model.duration_ms")
        .checked_div(model_calls)
        .map_or_else(|| "—".into(), duration);
    let avg_turn = metric(metrics, "turn.duration_ms")
        .checked_div(turns)
        .map_or_else(|| "—".into(), duration);
    let time = token_charts::card(theme)
        .key("session-insights-time-card")
        .child(
            text("TIME PROFILE")
                .font(ui_font(12.0, 600.0))
                .color(theme.color("#eeeeee")),
        )
        .child(measure_row("Average turn", avg_turn, theme))
        .child(measure_row(
            "Longest turn",
            duration(metric(metrics, "turn.max_duration_ms")),
            theme,
        ))
        .child(measure_row("Average model call", avg_model, theme))
        .child(measure_row(
            "Longest model call",
            duration(metric(metrics, "model.max_duration_ms")),
            theme,
        ))
        .child(muted(
            "Model time can overlap with turn work and is shown separately.",
            theme,
        ));
    let outcomes = token_charts::card(theme)
        .key("session-insights-outcomes-card")
        .child(
            text("WORK OUTCOMES")
                .font(ui_font(12.0, 600.0))
                .color(theme.color("#eeeeee")),
        )
        .child(measure_row("Successful tool calls", exact(tool_ok), theme))
        .child(measure_row("Tool errors", exact(tool_error), theme))
        .child(measure_row(
            "Distinct tools",
            exact(metric(metrics, "tool.distinct_names")),
            theme,
        ))
        .child(measure_row(
            "Subagent reports",
            exact(metric(metrics, "subagent.report")),
            theme,
        ))
        .child(measure_row(
            "Subagent error reports",
            exact(metric(metrics, "subagent.error_report")),
            theme,
        ))
        .child(measure_row(
            "Subagents cancelled",
            exact(metric(metrics, "subagent.cancelled")),
            theme,
        ));
    body = if inner >= 760.0 {
        body.child(
            row()
                .w_full()
                .gap(12.0)
                .equal_columns(2)
                .child(time)
                .child(outcomes),
        )
    } else {
        body.child(time).child(outcomes)
    };
    let recorded = recorded_turns(metrics);
    let mut cadence = token_charts::card(theme)
        .key("session-insights-cadence")
        .child(
            text("RECORDED TURN CADENCE")
                .font(ui_font(12.0, 600.0))
                .color(theme.color("#eeeeee")),
        );
    if recorded.is_empty() {
        cadence = cadence.child(muted(
            "Turn history starts when session metrics collection is enabled.",
            theme,
        ));
    } else {
        let peak = recorded
            .iter()
            .map(|item| item.tools)
            .max()
            .unwrap_or(1)
            .max(1);
        let bar_width = (inner - 215.0).clamp(80.0, 440.0);
        for (index, turn) in recorded.iter().enumerate().rev().take(8).rev() {
            let success = turn.tools.saturating_sub(turn.errors);
            let success_width = bar_width * success as f32 / peak as f32;
            let error_width = bar_width * turn.errors as f32 / peak as f32;
            cadence = cadence.child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(format!("#{:02}", index + 1))
                            .font(ui_font(11.0, 500.0))
                            .color(theme.color("#a8a8a8")),
                    )
                    .child(
                        row()
                            .w(bar_width)
                            .h(8.0)
                            .child(
                                el().w(success_width)
                                    .h(8.0)
                                    .radius(4.0)
                                    .fill(theme.color("#8fbfa2")),
                            )
                            .child(
                                el().w(error_width)
                                    .h(8.0)
                                    .radius(4.0)
                                    .fill(theme.color("#d99d78")),
                            ),
                    )
                    .child(
                        text(format!(
                            "{} tools · {} models · {}",
                            turn.tools,
                            turn.models,
                            duration(turn.duration_ms)
                        ))
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#b8b8b8")),
                    ),
            );
        }
        cadence = cadence.child(muted(
            "Bars show successful tool calls and tool errors for each recorded turn.",
            theme,
        ));
    }
    body.child(cadence)
}

fn swarm(
    metrics: &SessionMetricsResponse,
    max_agents: u32,
    inner: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let runs = metric(metrics, "swarm.run_count");
    if runs == 0 {
        return token_charts::card(theme)
            .key("session-insights-swarm-empty")
            .child(muted("No Swarm run is recorded for this session.", theme));
    }
    let current = metric(metrics, "swarm.agent_count");
    let running = metric(metrics, "swarm.running");
    let sampled_peak = metrics
        .swarm_samples
        .iter()
        .map(|sample| sample.running)
        .max();
    let columns = if inner >= 760.0 { 4 } else { 2 };
    let mut cards = row().w_full().gap(12.0).equal_columns(columns);
    for tile in [
        metric_tile(
            "session-insights-swarm-runs",
            "RUNS",
            exact(runs),
            "In this session".into(),
            theme,
        ),
        metric_tile(
            "session-insights-swarm-agents",
            "AGENTS",
            exact(current),
            "Across recorded runs".into(),
            theme,
        ),
        metric_tile(
            "session-insights-swarm-running",
            "RUNNING",
            exact(running),
            "Current state".into(),
            theme,
        ),
        metric_tile(
            "session-insights-swarm-peak",
            "SAMPLED PEAK / RUN",
            sampled_peak.map_or_else(|| "—".into(), exact),
            if max_agents == 0 {
                "From saved states".into()
            } else {
                format!("{} agent ceiling", exact(u64::from(max_agents)))
            },
            theme,
        ),
    ] {
        cards = cards.child(tile);
    }
    let mut body = col().w_full().gap(16.0).child(cards);
    let mut statuses = token_charts::card(theme)
        .key("session-insights-swarm-status")
        .child(
            text("CURRENT AGENT STATES")
                .font(ui_font(12.0, 600.0))
                .color(theme.color("#eeeeee")),
        );
    let distribution = [
        ("swarm.queued", "#82a7ed"),
        ("swarm.dispatching", "#82bfc7"),
        ("swarm.running", "#8fbfa2"),
        ("swarm.joining", "#c1a0df"),
        ("swarm.uncertain", "#d7c078"),
        ("swarm.completed", "#aab18a"),
        ("swarm.failed", "#d99d78"),
        ("swarm.cancelled", "#d888aa"),
    ];
    let mut bar = row()
        .key("session-insights-swarm-distribution")
        .role("img")
        .label("Current agent state distribution")
        .w_full()
        .h(12.0)
        .radius(6.0);
    for (name, color) in distribution {
        let count = metric(metrics, name);
        if count > 0 {
            bar = bar.child(
                el().w((inner - 40.0) * count as f32 / current.max(1) as f32)
                    .h(12.0)
                    .fill(theme.color(color)),
            );
        }
    }
    statuses = statuses.child(bar);
    for (label, name) in [
        ("Queued", "swarm.queued"),
        ("Dispatching", "swarm.dispatching"),
        ("Running", "swarm.running"),
        ("Joining", "swarm.joining"),
        ("Uncertain", "swarm.uncertain"),
        ("Completed", "swarm.completed"),
        ("Failed", "swarm.failed"),
        ("Cancelled", "swarm.cancelled"),
    ] {
        statuses = statuses.child(measure_row(label, exact(metric(metrics, name)), theme));
    }
    body = body.child(statuses);
    let mut samples = token_charts::card(theme)
        .key("session-insights-swarm-history")
        .child(
            text(if metrics.more_swarm_samples {
                "STATE SAMPLES IN PREVIEW"
            } else {
                "RECENT STATE SAMPLES"
            })
            .font(ui_font(12.0, 600.0))
            .color(theme.color("#eeeeee")),
        );
    if metrics.swarm_samples.is_empty() {
        samples = samples.child(muted(
            "State samples were not recorded for these runs.",
            theme,
        ));
    } else {
        for item in metrics.swarm_samples.iter().rev().take(10) {
            samples = samples.child(measure_row(
                "Lineage revision",
                format!(
                    "{} · r{} · {} running · {} queued · {} finished",
                    item.run_id,
                    item.revision,
                    item.running,
                    item.queued,
                    item.completed + item.failed + item.cancelled
                ),
                theme,
            ));
        }
        samples = samples.child(muted(
            "Each row captures a committed lineage state; time between samples is not inferred.",
            theme,
        ));
    }
    body.child(samples)
}

fn compare_row(label: &'static str, left: String, right: String, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .gap(8.0)
        .equal_columns(3)
        .child(muted(label, theme))
        .child(
            text(left)
                .font(ui_font(13.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(
            text(right)
                .font(ui_font(13.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
}

fn token_metric(metrics: &SessionMetricsResponse, name: &str) -> String {
    if metric(metrics, "model.call") > 0 && metric(metrics, "model.measured_calls") == 0 {
        "—".into()
    } else {
        exact(metric(metrics, name))
    }
}

fn comparison(state: &State, _inner: f32, theme: ThemeStyle<'_>) -> El {
    let options = comparison_options(state);
    let selected = options
        .iter()
        .find(|item| Some(item.id.as_str()) == state.session_insights_compare_id.as_deref());
    let title = selected.map_or("Choose a session", |item| item.title.as_str());
    let mut body = col().w_full().gap(16.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(muted("Compare with", theme))
            .child(el().grow(1.0))
            .child(
                el().key("session-insights-compare-previous")
                    .role("button")
                    .label("Previous comparison session")
                    .size(30.0, 30.0)
                    .center()
                    .radius(7.0)
                    .hover(theme.color("#343434"))
                    .on_press(|state: &mut State| select_comparison(state, false))
                    .child(text("‹").font(ui_font(18.0, 500.0)).color(theme.accent())),
            )
            .child(
                text(title)
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                el().key("session-insights-compare-next")
                    .role("button")
                    .label("Next comparison session")
                    .size(30.0, 30.0)
                    .center()
                    .radius(7.0)
                    .hover(theme.color("#343434"))
                    .on_press(|state: &mut State| select_comparison(state, true))
                    .child(text("›").font(ui_font(18.0, 500.0)).color(theme.accent())),
            ),
    );
    let (Some(current), Some(other)) = (
        state.session_insights_metrics.as_ref(),
        state.session_insights_compare_metrics.as_ref(),
    ) else {
        return body.child(
            token_charts::card(theme)
                .key("session-insights-compare-empty")
                .child(muted(
                    if state.session_insights_metrics_loading {
                        "Loading this session…"
                    } else if !state.session_insights_metrics_error.is_empty() {
                        &state.session_insights_metrics_error
                    } else if state.session_insights_compare_loading {
                        "Loading comparison session…"
                    } else if state.session_insights_compare_error.is_empty() {
                        "Comparison metrics are not available yet."
                    } else {
                        &state.session_insights_compare_error
                    },
                    theme,
                )),
        );
    };
    let error_share = |metrics: &SessionMetricsResponse| {
        let errors = metric(metrics, "tool.error");
        let calls = errors.saturating_add(metric(metrics, "tool.success"));
        if calls == 0 {
            "—".into()
        } else {
            format!(
                "{:.1}% of {}",
                errors as f64 * 100.0 / calls as f64,
                exact(calls)
            )
        }
    };
    let calls_per_turn = |metrics: &SessionMetricsResponse| {
        let turns = metric(metrics, "turn.committed");
        if turns == 0 {
            "—".into()
        } else {
            format!(
                "{:.1} / turn",
                metric(metrics, "model.call") as f64 / turns as f64
            )
        }
    };
    let model_latency = |metrics: &SessionMetricsResponse| {
        let calls = metric(metrics, "model.call");
        metric(metrics, "model.duration_ms")
            .checked_div(calls)
            .map_or_else(|| "—".into(), duration)
    };
    let token_coverage = |metrics: &SessionMetricsResponse| {
        format!(
            "{} / {} calls",
            exact(metric(metrics, "model.measured_calls")),
            exact(metric(metrics, "model.call"))
        )
    };
    let mut table = token_charts::card(theme)
        .key("session-insights-comparison")
        .child(compare_row(
            "MEASURE",
            "THIS SESSION".into(),
            "COMPARISON".into(),
            theme,
        ));
    for (label, left, right) in [
        (
            "Committed turns",
            exact(metric(current, "turn.committed")),
            exact(metric(other, "turn.committed")),
        ),
        (
            "Active work",
            duration(metric(current, "turn.duration_ms")),
            duration(metric(other, "turn.duration_ms")),
        ),
        (
            "Tool calls",
            exact(metric(current, "tool.success") + metric(current, "tool.error")),
            exact(metric(other, "tool.success") + metric(other, "tool.error")),
        ),
        ("Tool error share", error_share(current), error_share(other)),
        (
            "Model calls",
            exact(metric(current, "model.call")),
            exact(metric(other, "model.call")),
        ),
        (
            "Model calls / turn",
            calls_per_turn(current),
            calls_per_turn(other),
        ),
        (
            "Average model call",
            model_latency(current),
            model_latency(other),
        ),
        (
            "Subagent reports",
            exact(metric(current, "subagent.report")),
            exact(metric(other, "subagent.report")),
        ),
        (
            "Subagents cancelled",
            exact(metric(current, "subagent.cancelled")),
            exact(metric(other, "subagent.cancelled")),
        ),
        (
            "Input tokens",
            token_metric(current, "model.input_tokens"),
            token_metric(other, "model.input_tokens"),
        ),
        (
            "Output tokens",
            token_metric(current, "model.output_tokens"),
            token_metric(other, "model.output_tokens"),
        ),
        (
            "Token reporting",
            token_coverage(current),
            token_coverage(other),
        ),
    ] {
        table = table.child(compare_row(label, left, right, theme));
    }
    body = body.child(table);
    body = body.child(muted("Counts describe activity, not research quality. Compare task scope and reporting coverage before interpreting differences.", theme));
    if state.session_busy {
        body = body.child(muted(
            "A turn is running; this session updates after it commits.",
            theme,
        ));
    }
    body
}

pub(crate) fn dialog(state: &State, theme: ThemeStyle<'_>, window_width: f32) -> [El; 2] {
    let width = (window_width - 32.0).clamp(280.0, 1120.0);
    let inner = width - 50.0;
    let live_detail = crate::sessions::detail_for_agent(
        state.active_session.as_ref(),
        &state.session_live_events,
        &state.session_agent_role,
        state.session_role_live_ms(),
    );
    let detail = live_detail.as_ref();
    let title = detail
        .and_then(|d| d.summary.as_ref())
        .map_or("Current session", |s| s.title.as_str());
    let main_label = "Main";
    let mut body = col()
        .key("session-insights-body")
        .w_full()
        .min_w(0.0)
        .gap(20.0)
        .child(
            row()
                .key("session-insights-header")
                .w_full()
                .center_y()
                .child(muted(title, theme).key("session-insights-session-title"))
                .child(el().grow(1.0))
                .child(
                    el().key("session-insights-refresh")
                        .role("button")
                        .label("Refresh session metrics")
                        .padding(7.0)
                        .radius(7.0)
                        .hover(theme.color("#343434"))
                        .on_press(refresh)
                        .child(
                            text("Refresh")
                                .font(ui_font(12.0, 500.0))
                                .color(theme.accent()),
                        ),
                ),
        );
    let mut tabs = design::segmented_control(theme)
        .key("session-insights-tabs")
        .label("Tracking view");
    for (tab, label) in [
        (Tab::Overview, "Overview"),
        (Tab::Swarm, "Swarm"),
        (Tab::Tokens, "Tokens"),
        (Tab::Compare, "Compare"),
    ] {
        if tab == Tab::Swarm
            && state
                .session_insights_metrics
                .as_ref()
                .is_none_or(|metrics| metric(metrics, "swarm.run_count") == 0)
        {
            continue;
        }
        if tab == Tab::Compare && comparison_options(state).is_empty() {
            continue;
        }
        tabs = tabs.child(
            design::segmented_tab(label, None, state.session_insights_tab == tab, true, theme)
                .key(format!("session-insights-tab-{tab:?}"))
                .on_press(move |state: &mut State| state.session_insights_tab = tab),
        );
    }
    body = body.child(tabs);
    if state.session_insights_tab == Tab::Tokens {
        body = body.child(
            design::tabs_with_control(
                token_charts::agent_filters(
                    state.session_insights_filter,
                    main_label,
                    "session-insights",
                    false,
                    |state, filter| state.session_insights_filter = filter,
                    theme,
                ),
                design::segmented_group_width(&AgentFilter::ALL.map(|filter| {
                    design::segmented_tab_width(
                        if filter == AgentFilter::Main {
                            main_label
                        } else {
                            filter.label()
                        },
                        true,
                    )
                })),
                design::badge("All recorded turns", theme),
                145.0,
                inner,
            )
            .key("session-insights-token-filters"),
        );
        let filter = state.session_insights_filter;
        let models = detail
            .map(|detail| model_totals(detail, filter))
            .unwrap_or_default();
        let total = if filter == AgentFilter::All {
            detail
                .and_then(|detail| detail.token_usage.as_ref())
                .map(totals)
                .unwrap_or_default()
        } else {
            models.iter().fold(Totals::default(), |mut sum, model| {
                let value = model.total;
                sum.input = sum.input.saturating_add(value.input);
                sum.output = sum.output.saturating_add(value.output);
                sum.calls = sum.calls.saturating_add(value.calls);
                sum.measured = sum.measured.saturating_add(value.measured);
                sum.cached = sum.cached.saturating_add(value.cached);
                sum.cache_input = sum.cache_input.saturating_add(value.cache_input);
                sum.cache_calls = sum.cache_calls.saturating_add(value.cache_calls);
                sum
            })
        };
        if let Some(detail) = detail.filter(|_| total.calls > 0) {
            let points = activity_points(&detail.usage_snapshots, filter);
            let trend: Vec<_> = points.iter().map(|p| p.total).collect();
            body = body.child(token_charts::metrics(total, &trend, inner, theme));
            let chart_width = if inner >= 900.0 {
                (inner - 16.0) * 0.66
            } else {
                inner
            };
            let activity = if points.is_empty() {
                token_charts::card(theme)
                    .key("tracking-model-card")
                    .w(chart_width)
                    .min_h(350.0)
                    .child(design::empty_state(
                        &SESSION_TOKENS,
                        "Timeline unavailable",
                        "No activity samples were recorded for this selection.",
                        theme,
                    ))
            } else {
                token_charts::activity_chart(
                    &points,
                    "Cumulative tokens · active work time (m:ss or h/m).",
                    None,
                    chart_width,
                    theme,
                )
            };
            if inner >= 900.0 {
                body = body.child(
                    row()
                        .key("session-insights-token-charts")
                        .w_full()
                        .gap(16.0)
                        .child(activity)
                        .child(token_charts::mix_chart(
                            total,
                            inner - 16.0 - chart_width,
                            theme,
                        )),
                );
            } else {
                body = body
                    .child(activity)
                    .child(token_charts::mix_chart(total, inner, theme));
            }
            if models.is_empty() {
                body = body.child(
                    token_charts::card(theme)
                        .key("session-insights-models-unavailable")
                        .child(muted(
                            "Model breakdown is unavailable for this session.",
                            theme,
                        )),
                );
            } else {
                body = body.child(token_charts::model_breakdown(total, &models, inner, theme));
            }
            body = body.child(muted(format!("Reporting coverage · {} of {} calls include token counts. Cache telemetry is available for {} calls. Missing counts are excluded, not estimated.", total.measured, total.calls, total.cache_calls), theme).key("session-insights-token-coverage"));
        } else {
            let (heading, description) = if filter != AgentFilter::All
                && detail.is_some_and(|d| d.token_usage.as_ref().is_some_and(|u| u.total_calls > 0))
            {
                if detail.is_some_and(|d| d.model_usage.is_empty()) {
                    (
                        "Agent breakdown unavailable",
                        "This session has no recorded agent breakdown. Select All agents to see its totals.",
                    )
                } else {
                    (
                        "No calls for this agent group",
                        "This session has no recorded calls for the selected group. Select All agents to see the session totals.",
                    )
                }
            } else {
                (
                    "No recorded usage yet",
                    "Token insights appear after this session completes a model turn.",
                )
            };
            body = body.child(
                design::empty_state(&SESSION_TOKENS, heading, description, theme)
                    .key("session-insights-empty"),
            );
        }
        body = body.child(
            muted(
                if state.session_busy {
                    "A turn is running. These recorded totals update when it completes."
                } else {
                    "Usage from this session only. Cached tokens are included in input."
                },
                theme,
            )
            .key("session-insights-token-note"),
        );
    } else if state.session_insights_tab == Tab::Compare {
        body = body.child(comparison(state, inner, theme).key("session-insights-comparison-view"));
    } else if let Some(metrics) = state.session_insights_metrics.as_ref() {
        body = body.child(
            (if state.session_insights_tab == Tab::Swarm {
                swarm(
                    metrics,
                    detail.map_or(0, |detail| detail.swarm_max_agents),
                    inner,
                    theme,
                )
            } else {
                overview(metrics, inner, theme)
            })
            .key(format!(
                "session-insights-metrics-{:?}",
                state.session_insights_tab
            )),
        );
        let mut notes = Vec::new();
        if !metrics.event_history_complete {
            notes.push("Earlier turns have totals but no event history.");
        }
        if !metrics.swarm_history_complete {
            notes.push("Earlier Swarm runs have incomplete state history.");
        }
        if metrics.more_events || metrics.more_swarm_samples {
            notes.push("History preview reached 8,192 samples; totals are complete.");
        }
        if state.session_busy {
            notes.push("A turn is running; committed totals update when it finishes.");
        }
        for note in notes {
            body = body.child(muted(note, theme).key(format!("session-insights-note-{note}")));
        }
    } else {
        body = body.child(
            token_charts::card(theme)
                .key("session-insights-metrics-empty")
                .child(muted(
                    if state.session_insights_metrics_loading {
                        "Loading session metrics…"
                    } else if state.session_insights_metrics_error.is_empty() {
                        "Session metrics are not available yet."
                    } else {
                        &state.session_insights_metrics_error
                    },
                    theme,
                )),
        );
    }
    let actions = row().w_full().child(el().grow(1.0)).child(
        crate::modal_dialog::footer_button("Done", theme)
            .key("session-insights-done")
            .on_press(close),
    );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "session-insights-dialog",
            title: "Session tracking",
            width,
            focus_return: "session-sidenav-chart-button",
        },
        body,
        actions,
        theme,
        close,
    )
    .map(El::raise)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppearanceTheme, view, visual_preview};
    use rune::{Env, Key, KeyEvent, Runtime, WheelEvent};

    fn click(runtime: &mut Runtime<State>, key: &str) {
        runtime.enable_key_warnings();
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(
            runtime.key_warnings().unwrap().is_empty(),
            "{key}: {:?}",
            runtime.key_warnings()
        );
    }

    #[test]
    fn insights_button_opens_session_only_modal_and_closes_without_hover_dismissal() {
        let mut state = visual_preview::fixture("session-insights");
        state.session_insights_open = false;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        click(&mut runtime, "session-sidenav-chart-button");
        assert!(runtime.find("session-insights-dialog").is_some());
        assert!(runtime.find("session-usage-popup").is_none());
        assert!(runtime.find("session-insights-turns").is_some());
        runtime.frame(0.3);
        click(&mut runtime, "session-insights-tab-Tokens");
        assert_eq!(runtime.state.session_insights_tab, Tab::Tokens);
        assert!(
            runtime
                .elements()
                .into_iter()
                .any(|e| e.key.as_deref() == Some("tracking-metric-value-0")
                    && e.text.as_deref() == Some("35.0K"))
        );
        assert_eq!(
            model_totals(
                runtime.state.active_session.as_ref().unwrap(),
                AgentFilter::All
            )
            .len(),
            3
        );
        runtime.pointer_move(2.0, 2.0);
        runtime.frame(0.6);
        assert!(runtime.state.session_insights_open);
        runtime.update(|state, _| {
            let detail = state.active_session.as_mut().unwrap();
            detail.token_usage.as_mut().unwrap().input_tokens += 1_000;
            detail.model_usage[0].usage.as_mut().unwrap().input_tokens += 1_000;
            detail.usage_snapshots.last_mut().unwrap().input_tokens += 1_000;
        });
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .into_iter()
                .any(|e| e.key.as_deref() == Some("tracking-metric-value-0")
                    && e.text.as_deref() == Some("36.0K"))
        );
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(0.0);
        assert!(!runtime.state.session_insights_open);
        click(&mut runtime, "session-sidenav-chart-button");
        click(&mut runtime, "session-insights-done");
        assert!(!runtime.state.session_insights_open);
        open(&mut runtime.state);
        runtime.state.start_new_research();
        assert!(!runtime.state.session_insights_open);
    }

    #[test]
    fn overview_and_swarm_keep_distinct_measures_and_history_coverage() {
        let state = visual_preview::fixture("session-insights");
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-insights-turns").is_some());
        assert!(runtime.find("session-insights-time-card").is_some());
        assert!(runtime.find("session-insights-outcomes-card").is_some());
        assert!(runtime.find("session-insights-cadence").is_some());
        assert!(runtime.find("session-insights-tab-Swarm").is_none());
        assert_eq!(
            recorded_turns(runtime.state.session_insights_metrics.as_ref().unwrap()).len(),
            12
        );

        runtime.update(|state, _| *state = visual_preview::fixture("session-insights-swarm"));
        runtime.frame(0.0);
        assert!(runtime.find("session-insights-tab-Swarm").is_some());
        assert!(runtime.find("session-insights-swarm-status").is_some());
        assert!(runtime.find("session-insights-swarm-history").is_some());
        runtime.update(|state, _| {
            let metrics = state.session_insights_metrics.as_mut().unwrap();
            metrics.event_history_complete = false;
            metrics.swarm_history_complete = false;
            metrics.more_swarm_samples = true;
        });
        runtime.frame(0.0);
        let text: Vec<_> = runtime
            .elements()
            .into_iter()
            .filter_map(|item| item.text)
            .collect();
        assert!(
            text.iter()
                .any(|item| item.contains("Earlier turns have totals"))
        );
        assert!(text.iter().any(|item| item.contains("Earlier Swarm runs")));
        assert!(
            text.iter()
                .any(|item| item.contains("History preview reached"))
        );
    }

    #[test]
    fn compact_tracking_keeps_summary_and_swarm_controls_in_the_modal() {
        for fixture in [
            "session-insights-compact",
            "session-insights-swarm",
            "session-insights-compare",
        ] {
            let state = visual_preview::fixture(fixture);
            let mut runtime = Runtime::new(state, view, (840.0, 600.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (body, _) = runtime.presented("session-insights-body").unwrap();
            for key in [
                "session-insights-tabs",
                "session-insights-refresh",
                "session-insights-done",
            ] {
                let (rect, _) = runtime.presented(key).unwrap();
                assert!(
                    rect[0] >= 16.0 && rect[0] + rect[2] <= 824.0,
                    "{key}: {rect:?}"
                );
                assert!(
                    rect[1] >= 16.0 && rect[1] + rect[3] <= 584.0,
                    "{key}: {rect:?}"
                );
            }
            runtime.wheel_event(
                WheelEvent::new(0.0, -5_000.0)
                    .at(body[0] + body[2] / 2.0, body[1] + body[3] / 2.0)
                    .precise(true),
            );
            runtime.frame(0.0);
            let key = match fixture {
                "session-insights-swarm" => "session-insights-swarm-history",
                "session-insights-compare" => "session-insights-comparison",
                _ => "session-insights-cadence",
            };
            assert!(runtime.presented(key).is_some());
        }
    }

    #[test]
    fn comparison_uses_another_session_in_the_same_workspace() {
        let mut state = visual_preview::fixture("session-insights-compare");
        state
            .session_summaries
            .push(beale_contracts::v1::SessionSummary {
                id: "session-foreign-example".into(),
                workspace_id: "workspace-foreign-example".into(),
                title: "Foreign example".into(),
                ..Default::default()
            });
        assert_eq!(comparison_options(&state).len(), 2);
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.3);
        assert!(runtime.find("session-insights-comparison").is_some());
        let visible: Vec<_> = runtime
            .elements()
            .into_iter()
            .filter_map(|item| item.text)
            .collect();
        assert!(visible.iter().any(|item| item == "30"));
        assert!(visible.iter().any(|item| item == "19"));
        let prior = runtime.state.session_insights_compare_id.clone();
        click(&mut runtime, "session-insights-compare-next");
        assert_ne!(runtime.state.session_insights_compare_id, prior);
        assert!(runtime.state.session_insights_compare_metrics.is_none());
        assert!(runtime.find("session-insights-compare-empty").is_some());
    }

    #[test]
    fn agent_filters_scope_every_chart_and_reset_when_reopened() {
        let mut state = visual_preview::fixture("session-insights");
        state.tracking.filter = AgentFilter::Main;
        state.session_insights_tab = Tab::Tokens;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for (filter, label, expected, count, rate) in [
            (AgentFilter::Main, "20.4K", 20_400, 1, "66.7%"),
            (AgentFilter::Subagents, "14.6K", 14_600, 2, "50.0%"),
            (AgentFilter::All, "35.0K", 35_000, 3, "60.0%"),
        ] {
            click(&mut runtime, &format!("session-insights-filter-{filter:?}"));
            assert_eq!(runtime.state.session_insights_filter, filter);
            assert_eq!(runtime.state.tracking.filter, AgentFilter::Main);
            let elements = runtime.elements();
            for (key, value) in [
                ("tracking-metric-value-0", label),
                ("tracking-metric-value-3", rate),
            ] {
                assert!(
                    elements
                        .iter()
                        .any(|e| e.key.as_deref() == Some(key) && e.text.as_deref() == Some(value)),
                    "{filter:?}: {key}"
                );
            }
            let detail = runtime.state.active_session.as_ref().unwrap();
            let points = activity_points(&detail.usage_snapshots, filter);
            assert_eq!(points.last().unwrap().total.tokens(), expected);
            assert_eq!(points.last().unwrap().id, detail.total_duration_ms);
            assert_eq!(model_totals(detail, filter).len(), count);
            assert!(
                runtime
                    .find(&format!("tracking-model-row-{}", count - 1))
                    .is_some()
            );
            assert!(
                runtime
                    .find(&format!("tracking-model-row-{count}"))
                    .is_none()
            );
        }
        click(&mut runtime, "session-insights-filter-Subagents");
        runtime.update(|state, _| {
            let detail = state.active_session.as_mut().unwrap();
            detail.model_usage[1].usage.as_mut().unwrap().input_tokens += 1_000;
            detail.token_usage.as_mut().unwrap().input_tokens += 1_000;
            let last = detail.usage_snapshots.last_mut().unwrap();
            last.input_tokens += 1_000;
            last.subagent_usage.as_mut().unwrap().input_tokens += 1_000;
        });
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.session_insights_filter,
            AgentFilter::Subagents
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("tracking-metric-value-0")
                    && e.text.as_deref() == Some("15.6K"))
        );
        click(&mut runtime, "session-insights-done");
        click(&mut runtime, "session-sidenav-chart-button");
        assert_eq!(runtime.state.session_insights_filter, AgentFilter::All);
        assert_eq!(runtime.state.session_insights_tab, Tab::Overview);
    }

    #[test]
    fn filtered_empty_missing_and_legacy_usage_remain_distinct() {
        let mut state = visual_preview::fixture("session-insights-no-subagents");
        state.session_insights_tab = Tab::Tokens;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("No calls for this agent group"))
        );
        click(&mut runtime, "session-insights-filter-Main");
        assert!(runtime.find("tracking-metrics").is_some());
        runtime.update(|state, _| {
            *state = visual_preview::fixture("session-insights-missing");
            state.session_insights_filter = AgentFilter::Subagents;
            state.session_insights_tab = Tab::Tokens;
        });
        runtime.frame(0.0);
        assert!(runtime.find("tracking-metrics").is_some());
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("tracking-metric-value-0")
                    && e.text.as_deref() == Some("—"))
        );
        runtime.update(|state, _| {
            *state = visual_preview::fixture("session-insights");
            state.session_insights_filter = AgentFilter::Main;
            state.session_insights_tab = Tab::Tokens;
            for point in &mut state.active_session.as_mut().unwrap().usage_snapshots {
                point.main_usage = None;
                point.subagent_usage = None;
            }
        });
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Timeline unavailable"))
        );
        assert!(runtime.find("tracking-metrics").is_some());
        runtime.update(|state, _| state.active_session.as_mut().unwrap().model_usage.clear());
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Agent breakdown unavailable"))
        );
        click(&mut runtime, "session-insights-filter-All");
        assert!(runtime.find("tracking-metrics").is_some());
    }

    #[test]
    fn insights_modal_keeps_controls_and_shared_cards_within_bounds() {
        for theme in [
            AppearanceTheme::Light,
            AppearanceTheme::Dark,
            AppearanceTheme::Cream,
            AppearanceTheme::Midnight,
        ] {
            for (width, height, fixture) in [
                (1440.0, 960.0, "session-insights"),
                (840.0, 600.0, "session-insights-compact"),
            ] {
                let mut state = visual_preview::fixture(fixture);
                state.appearance.theme = theme;
                state.session_insights_tab = Tab::Tokens;
                let mut runtime = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
                runtime.frame(0.0);
                let (body, _) = runtime.presented("session-insights-body").unwrap();
                for key in ["session-insights-dialog-close", "session-insights-done"] {
                    let (r, _) = runtime.presented(key).unwrap();
                    assert!(
                        r[0] >= 16.0
                            && r[1] >= 16.0
                            && r[0] + r[2] <= width - 16.0
                            && r[1] + r[3] <= height - 16.0,
                        "{key}: {r:?}"
                    );
                }
                for key in [
                    "session-insights-agent-filters",
                    "session-insights-filter-All",
                    "session-insights-filter-Main",
                    "session-insights-filter-Subagents",
                    "tracking-metrics",
                    "tracking-model-card",
                    "tracking-mix-card",
                    "tracking-model-breakdown",
                ] {
                    let (r, _) = runtime.presented(key).unwrap();
                    assert!(
                        r[0] >= body[0] - 1.0 && r[0] + r[2] <= body[0] + body[2] + 1.0,
                        "{key}: {r:?}, body {body:?}"
                    );
                }
                let (done, _) = runtime.presented("session-insights-done").unwrap();
                runtime.wheel_event(
                    WheelEvent::new(0.0, -5000.0)
                        .at(body[0] + body[2] / 2.0, height / 2.0)
                        .precise(true),
                );
                runtime.frame(0.0);
                let (last_model, _) = runtime.presented("tracking-model-row-2").unwrap();
                assert!(
                    last_model[1] > 60.0 && last_model[1] + last_model[3] < done[1],
                    "model breakdown remains reachable by scrolling: {last_model:?}"
                );
                assert_eq!(runtime.presented("session-insights-done").unwrap().0, done);
            }
        }
    }

    #[test]
    fn session_models_merge_roles_and_keep_sources_and_cache_coverage_separate() {
        let mut state = visual_preview::fixture("session-insights");
        let detail = state.active_session.as_mut().unwrap();
        let mut extra = detail.model_usage[0].clone();
        extra.role = "scout".into();
        let usage = extra.usage.as_mut().unwrap();
        usage.cache_read_tokens = 0;
        usage.cache_input_tokens = 0;
        usage.cache_measured_calls = 0;
        detail.model_usage.push(extra.clone());
        extra.method = 2;
        detail.model_usage.push(extra);
        let models = model_totals(detail, AgentFilter::All);
        assert_eq!(models.len(), 4);
        assert_eq!(models[0].total.input, 36_000);
        assert_eq!(models[0].total.cache_input, 18_000);
        assert_eq!(models[0].total.cache_calls, 9);
        assert_eq!(models[0].roles.len(), 2);
        let points = activity_points(&detail.usage_snapshots, AgentFilter::All);
        assert_eq!(points.first().unwrap().id, 0);
        assert_eq!(points.last().unwrap().total.tokens(), 35_000);
        assert!(activity_points(&[], AgentFilter::All).is_empty());
    }
}
