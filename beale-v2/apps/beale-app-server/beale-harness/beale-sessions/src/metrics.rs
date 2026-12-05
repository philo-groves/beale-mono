//! Authenticated, bounded metrics projection. Facts remain in their owning tables.
use super::*;
#[cfg(feature = "swarm")]
use beale_contracts::v1::SwarmMetricSample;
use beale_contracts::v1::{SessionMetricEvent, SessionMetricValue, SessionMetricsResponse};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct QueryParams {
    after_event: Option<u64>,
    after_swarm: Option<u64>,
    limit: Option<u32>,
    run_id: Option<String>,
}

fn value(name: &str, unit: &str, value: u64, scope: &str) -> SessionMetricValue {
    SessionMetricValue {
        name: name.into(),
        unit: unit.into(),
        value,
        scope: scope.into(),
    }
}

pub(super) async fn get(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<QueryParams>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = parse_id(&id)?.to_string();
    let limit = query.limit.unwrap_or(128);
    let after_event = query.after_event.unwrap_or(0);
    let after_swarm = query.after_swarm.unwrap_or(0);
    if !(1..=256).contains(&limit) || after_event > i64::MAX as u64 || after_swarm > i64::MAX as u64
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    #[cfg(feature = "swarm")]
    if query
        .run_id
        .as_deref()
        .is_some_and(|run_id| !beale_contracts::swarm::identifier(run_id))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    #[cfg(not(feature = "swarm"))]
    if query.run_id.is_some() {
        return Err(StatusCode::NOT_IMPLEMENTED);
    }
    let db = state
        .db
        .read_snapshot()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let session = db
        .session(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !state.workspaces.contains(&session.session.workspace_id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    let facts = db
        .session_metric_totals(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let events = db
        .session_metric_events(&id, after_event, limit)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let usage = db
        .session_usage_totals(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let count = |number: i64| u64::try_from(number).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    #[allow(unused_mut)]
    let mut values = vec![
        value("turn.committed", "count", facts.turns, "session"),
        value(
            "turn.duration_ms",
            "milliseconds",
            facts.turn_duration_ms,
            "session",
        ),
        value(
            "turn.max_duration_ms",
            "milliseconds",
            facts.longest_turn_ms,
            "session",
        ),
        value(
            "tool.success",
            "count",
            facts.tool_calls.saturating_sub(facts.tool_errors),
            "session",
        ),
        value("tool.error", "count", facts.tool_errors, "session"),
        value(
            "tool.distinct_names",
            "count",
            facts.distinct_tools,
            "session",
        ),
        value("model.call", "count", facts.model_calls, "session"),
        value(
            "model.duration_ms",
            "milliseconds",
            facts.model_duration_ms,
            "session",
        ),
        value(
            "model.max_duration_ms",
            "milliseconds",
            facts.longest_model_call_ms,
            "session",
        ),
        value(
            "model.distinct_sources",
            "count",
            facts.distinct_models,
            "session",
        ),
        value(
            "model.input_tokens",
            "tokens",
            count(usage.input_tokens)?,
            "session",
        ),
        value(
            "model.output_tokens",
            "tokens",
            count(usage.output_tokens)?,
            "session",
        ),
        value(
            "model.cache_read_tokens",
            "tokens",
            count(usage.cache_read_tokens)?,
            "session",
        ),
        value(
            "model.measured_calls",
            "count",
            count(usage.measured_calls)?,
            "session",
        ),
        value(
            "subagent.report",
            "count",
            facts.subagent_reports,
            "session",
        ),
        value(
            "subagent.error_report",
            "count",
            facts.subagent_error_reports,
            "session",
        ),
        value(
            "subagent.cancelled",
            "count",
            facts.subagent_cancelled,
            "session",
        ),
        value(
            "session.activity_span_ms",
            "milliseconds",
            u64::try_from(
                session
                    .session
                    .last_message_at_ms
                    .saturating_sub(session.session.created_at_ms),
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "session",
        ),
    ];
    let event_values = events
        .events
        .into_iter()
        .map(|event| SessionMetricEvent {
            id: event.id,
            at_ms: event.at_ms,
            unit: if event.kind.ends_with("_ms") {
                "milliseconds"
            } else if event.kind.ends_with("_tokens") {
                "tokens"
            } else {
                "count"
            }
            .into(),
            name: event.kind,
            value: event.value,
            role: event.role,
        })
        .collect();
    #[cfg(feature = "swarm")]
    let (swarm_samples, next_swarm_sample_id, more_swarm_samples, swarm_history_complete) = {
        let metrics = beale_swarm::store::session_metrics(
            &db,
            &id,
            query.run_id.as_deref(),
            after_swarm,
            limit,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
        let scope = if query.run_id.is_some() {
            "swarm_run"
        } else {
            "swarm"
        };
        values.extend([
            value("swarm.run_count", "count", metrics.run_count, scope),
            value("swarm.agent_count", "count", metrics.current.total(), scope),
            value("swarm.queued", "count", metrics.current.queued, scope),
            value(
                "swarm.dispatching",
                "count",
                metrics.current.dispatching,
                scope,
            ),
            value("swarm.running", "count", metrics.current.running, scope),
            value("swarm.joining", "count", metrics.current.joining, scope),
            value("swarm.uncertain", "count", metrics.current.uncertain, scope),
            value("swarm.completed", "count", metrics.current.completed, scope),
            value("swarm.failed", "count", metrics.current.failed, scope),
            value("swarm.cancelled", "count", metrics.current.cancelled, scope),
        ]);
        if query.run_id.is_some() {
            values.push(value(
                "swarm.sampled_peak_running",
                "count",
                metrics.sampled_peak_running,
                scope,
            ));
        }
        let swarm_samples = metrics
            .samples
            .into_iter()
            .map(|item| SwarmMetricSample {
                id: item.id,
                run_id: item.run_id,
                revision: item.revision,
                at_ms: item.at_ms,
                queued: item.counts.queued,
                dispatching: item.counts.dispatching,
                running: item.counts.running,
                joining: item.counts.joining,
                uncertain: item.counts.uncertain,
                completed: item.counts.completed,
                failed: item.counts.failed,
                cancelled: item.counts.cancelled,
            })
            .collect();
        (
            swarm_samples,
            metrics.next_id,
            metrics.has_more,
            metrics.history_complete,
        )
    };
    #[cfg(not(feature = "swarm"))]
    let (swarm_samples, next_swarm_sample_id, more_swarm_samples, swarm_history_complete) =
        (Vec::new(), after_swarm, false, true);
    Ok(response(SessionMetricsResponse {
        session_id: id,
        run_id: query.run_id.unwrap_or_default(),
        observed_at_ms: u64::try_from(crate::time_limit::now_ms())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        values,
        events: event_values,
        next_event_id: events.next_id,
        more_events: events.has_more,
        event_history_complete: events.complete_from_start,
        swarm_samples,
        next_swarm_sample_id,
        more_swarm_samples,
        swarm_history_complete,
    }))
}
