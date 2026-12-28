use beale_contracts::{
    PROTOBUF_CONTENT_TYPE, PROTOBUF_STREAM_CONTENT_TYPE, SESSION_ARCHIVE_PATH,
    SESSION_DETAIL_MAX_TOOL_SUMMARIES, SESSION_DETAIL_PATH, SESSION_METRICS_PATH,
    SESSION_STREAM_MAX_FRAME_BYTES, SESSION_SUBAGENT_DETAIL_PATH, SESSION_SWARM_LIMIT_PATH,
    SESSION_TOOL_DETAIL_PATH, SESSION_TURN_ID_HEADER, SESSION_TURN_SETTLE_PATH,
    SESSION_TURN_STOP_PATH, SESSION_TURN_STREAM_PATH, SESSIONS_PATH,
    v1::{
        GoalStatus, ListSessionsResponse, SessionDetail, SessionMetricsResponse, SessionRole,
        SessionStreamEvent, SessionStreamKind, SessionSubagentDetail, SessionSubagentSummary,
        SessionSummary, SessionToolDetailPage, SubmitSessionTurnRequest,
        UpdateSessionSwarmLimitRequest,
    },
};
use prost::Message;
use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
use std::{net::SocketAddr, time::Duration};

const MAX_REPLY_BYTES: usize = 4_500_000;

#[derive(Default)]
struct StreamDecoder {
    pending: Vec<u8>,
}

impl StreamDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<SessionStreamEvent>, String> {
        self.pending.extend_from_slice(chunk);
        let mut events = Vec::new();
        loop {
            if self.pending.len() < 4 {
                break;
            }
            let length = u32::from_be_bytes(
                self.pending[..4]
                    .try_into()
                    .map_err(|_| "Invalid session stream frame")?,
            ) as usize;
            if length == 0 || length > SESSION_STREAM_MAX_FRAME_BYTES {
                return Err("Invalid session stream frame".to_owned());
            }
            if self.pending.len() < length + 4 {
                break;
            }
            let event = SessionStreamEvent::decode(&self.pending[4..length + 4])
                .map_err(|_| "Invalid session stream event".to_owned())?;
            self.pending.drain(..length + 4);
            events.push(event);
        }
        if self.pending.len() > SESSION_STREAM_MAX_FRAME_BYTES + 4 {
            return Err("Session stream frame is too large".to_owned());
        }
        Ok(events)
    }
}

pub(crate) fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(30))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize session connection".to_owned())
}

pub(crate) fn stream_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        // Assigned turns can run for minutes without a stream event. The
        // durable cursor resumes after an actual transport disconnect.
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize session connection".to_owned())
}

fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{path}")
}

pub(crate) async fn decode<T: Message + Default>(response: reqwest::Response) -> Result<T, String> {
    if response.status() != StatusCode::OK {
        return Err(match response.status() {
            StatusCode::NOT_FOUND => "Workspace or session is unavailable.".to_owned(),
            StatusCode::NOT_IMPLEMENTED => {
                "This app-server build does not support this session operation.".to_owned()
            }
            StatusCode::CONFLICT => "Session changed or reached its turn limit.".to_owned(),
            StatusCode::BAD_REQUEST => "The session request is invalid.".to_owned(),
            StatusCode::BAD_GATEWAY => "The provider could not complete this turn.".to_owned(),
            _ => format!("Session request failed ({})", response.status()),
        });
    }
    if response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Invalid app-server session response".to_owned());
    }
    let bytes = read_bounded(response, MAX_REPLY_BYTES).await?;
    T::decode(bytes.as_slice()).map_err(|_| "Invalid app-server session response".to_owned())
}

/// Reads a reply body chunk by chunk and stops once it exceeds `limit`, so an
/// oversized reply is never buffered whole.
pub(crate) async fn read_bounded(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    const TOO_LARGE: &str = "Session response is too large";
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(TOO_LARGE.to_owned());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read session response".to_owned())?
    {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(TOO_LARGE.to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn usage_values(usage: &beale_contracts::v1::SessionTokenUsage) -> [u128; 7] {
    [
        usage.input_tokens,
        usage.output_tokens,
        usage.measured_calls,
        usage.total_calls,
        usage.cache_read_tokens,
        usage.cache_input_tokens,
        usage.cache_measured_calls,
    ]
    .map(u128::from)
}

fn add_usage(
    total: &mut beale_contracts::v1::SessionTokenUsage,
    delta: &beale_contracts::v1::SessionTokenUsage,
) {
    total.input_tokens = total.input_tokens.saturating_add(delta.input_tokens);
    total.output_tokens = total.output_tokens.saturating_add(delta.output_tokens);
    total.measured_calls = total.measured_calls.saturating_add(delta.measured_calls);
    total.total_calls = total.total_calls.saturating_add(delta.total_calls);
    total.cache_read_tokens = total
        .cache_read_tokens
        .saturating_add(delta.cache_read_tokens);
    total.cache_input_tokens = total
        .cache_input_tokens
        .saturating_add(delta.cache_input_tokens);
    total.cache_measured_calls = total
        .cache_measured_calls
        .saturating_add(delta.cache_measured_calls);
}

pub(crate) fn detail_with_live_usage(
    detail: Option<&SessionDetail>,
    events: &[SessionStreamEvent],
    live_ms: u64,
) -> Option<SessionDetail> {
    use beale_contracts::v1::{SessionTokenUsage, SessionUsageSnapshot};
    let mut detail = detail?.clone();
    let deltas: Vec<_> = events
        .iter()
        .filter(|event| event.kind == SessionStreamKind::UsageUpdated as i32)
        .filter_map(|event| event.usage_delta.as_ref())
        .collect();
    if deltas.is_empty() {
        return Some(detail);
    }
    let mut total = detail.token_usage.take().unwrap_or_default();
    let mut main = detail
        .usage_snapshots
        .last()
        .and_then(|p| p.main_usage.clone())
        .unwrap_or_default();
    let mut subagents = detail
        .usage_snapshots
        .last()
        .and_then(|p| p.subagent_usage.clone())
        .unwrap_or_default();
    for delta in deltas {
        let Some(usage) = &delta.usage else { continue };
        add_usage(&mut total, usage);
        let scope = if delta.role == "main" || delta.role.is_empty() {
            &mut main
        } else {
            &mut subagents
        };
        add_usage(scope, usage);
        if let Some(existing) = detail.model_usage.iter_mut().find(|item| {
            (
                item.provider,
                item.method,
                item.model.as_str(),
                item.role.as_str(),
            ) == (
                delta.provider,
                delta.method,
                delta.model.as_str(),
                delta.role.as_str(),
            )
        }) {
            add_usage(
                existing
                    .usage
                    .get_or_insert_with(SessionTokenUsage::default),
                usage,
            );
        } else {
            detail.model_usage.push((*delta).clone());
        }
    }
    detail.token_usage = Some(total.clone());
    detail.total_duration_ms = detail.total_duration_ms.saturating_add(live_ms).max(
        detail
            .usage_snapshots
            .last()
            .map_or(0, |point| point.work_duration_ms.saturating_add(1)),
    );
    detail.usage_snapshots.push(SessionUsageSnapshot {
        work_duration_ms: detail.total_duration_ms,
        input_tokens: total.input_tokens,
        output_tokens: total.output_tokens,
        measured_calls: total.measured_calls,
        total_calls: total.total_calls,
        cache_read_tokens: total.cache_read_tokens,
        cache_input_tokens: total.cache_input_tokens,
        cache_measured_calls: total.cache_measured_calls,
        main_usage: Some(main),
        subagent_usage: Some(subagents),
    });
    Some(detail)
}

pub(crate) fn detail_for_agent(
    detail: Option<&SessionDetail>,
    events: &[SessionStreamEvent],
    role: &str,
    live_ms: u64,
) -> Option<SessionDetail> {
    let _ = role;
    detail_with_live_usage(detail, events, live_ms)
}

fn valid_model_usage(detail: &SessionDetail) -> bool {
    if detail.model_usage.len() > 1024 {
        return false;
    }
    let mut total = [0u128; 7];
    let mut sources = std::collections::BTreeSet::new();
    for model in &detail.model_usage {
        let Some(usage) = &model.usage else {
            return false;
        };
        if !(1..=6).contains(&model.provider)
            || !(1..=2).contains(&model.method)
            || model.model.is_empty()
            || model.model.len() > 200
            || model.role.len() > beale_contracts::MAX_ID_BYTES
            || !sources.insert((model.provider, model.method, &model.model, &model.role))
            || usage.measured_calls > usage.total_calls
            || usage.cache_measured_calls > usage.measured_calls
            || usage.cache_read_tokens > usage.cache_input_tokens
            || usage.cache_input_tokens > usage.input_tokens
            || (usage.cache_measured_calls == 0 && usage.cache_input_tokens != 0)
        {
            return false;
        }
        for (sum, value) in total.iter_mut().zip(usage_values(usage)) {
            *sum += value;
        }
    }
    // An omitted breakdown remains readable; a supplied breakdown must reconcile.
    detail.model_usage.is_empty()
        || detail
            .token_usage
            .as_ref()
            .is_some_and(|usage| usage_values(usage) == total)
}

fn valid_scoped_snapshots(detail: &SessionDetail) -> bool {
    use beale_contracts::v1::SessionTokenUsage;
    // Legacy samples omit both scopes. Never infer their values from overall usage.
    if detail
        .usage_snapshots
        .iter()
        .all(|p| p.main_usage.is_none() && p.subagent_usage.is_none())
    {
        return true;
    }
    let mut previous = [[0u128; 7]; 2];
    for point in &detail.usage_snapshots {
        let (Some(main), Some(subagents)) = (&point.main_usage, &point.subagent_usage) else {
            return false;
        };
        let all = usage_values(&SessionTokenUsage {
            input_tokens: point.input_tokens,
            output_tokens: point.output_tokens,
            measured_calls: point.measured_calls,
            total_calls: point.total_calls,
            cache_read_tokens: point.cache_read_tokens,
            cache_input_tokens: point.cache_input_tokens,
            cache_measured_calls: point.cache_measured_calls,
        });
        let scopes = [usage_values(main), usage_values(subagents)];
        if [main, subagents].iter().any(|usage| {
            usage.measured_calls > usage.total_calls
                || usage.cache_measured_calls > usage.measured_calls
                || usage.cache_read_tokens > usage.cache_input_tokens
                || usage.cache_input_tokens > usage.input_tokens
                || (usage.cache_measured_calls == 0 && usage.cache_input_tokens != 0)
        }) || (0..7).any(|i| {
            scopes[0][i] + scopes[1][i] > all[i]
                || scopes[0][i] < previous[0][i]
                || scopes[1][i] < previous[1][i]
        }) {
            return false;
        }
        previous = scopes;
    }
    let mut expected = [[0u128; 7]; 2];
    for source in &detail.model_usage {
        let index = if source.role.is_empty() {
            continue;
        } else if source.role == "main" {
            0
        } else {
            1
        };
        let Some(usage) = &source.usage else {
            return false;
        };
        for (sum, value) in expected[index].iter_mut().zip(usage_values(usage)) {
            *sum += value;
        }
    }
    previous == expected
}

pub(crate) fn valid_detail(detail: &SessionDetail) -> bool {
    if detail.swarm_max_agents > beale_contracts::MAX_SESSION_SWARM_MAX_AGENTS
        || detail.time_limit_minutes > beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES
        || detail.finding_score.is_some_and(|score| score > 200)
        || detail.committed_turn_number > i64::MAX as u64
        || (detail.committed_turn_number > 0
            && detail.committed_turn_number < detail.first_turn_number)
    {
        return false;
    }

    let Some(summary) = &detail.summary else {
        return false;
    };
    uuid::Uuid::parse_str(&summary.id).is_ok()
        && uuid::Uuid::parse_str(&summary.workspace_id).is_ok()
        && !summary.title.is_empty()
        && summary.last_message_at_ms > 0
        && detail.messages.len() <= 128
        && detail.first_turn_number > 0
        && matches!(
            beale_contracts::v1::ProviderId::try_from(detail.provider),
            Ok(beale_contracts::v1::ProviderId::Openai
                | beale_contracts::v1::ProviderId::Xai
                | beale_contracts::v1::ProviderId::Anthropic
                | beale_contracts::v1::ProviderId::Zai
                | beale_contracts::v1::ProviderId::Openrouter
                | beale_contracts::v1::ProviderId::Custom)
        )
        && matches!(
            beale_contracts::v1::AuthMethod::try_from(detail.method),
            Ok(beale_contracts::v1::AuthMethod::Subscription
                | beale_contracts::v1::AuthMethod::ApiKey)
        )
        && !detail.model.is_empty()
        && detail.total_duration_ms
            >= detail
                .messages
                .iter()
                .map(|message| message.duration_ms)
                .fold(0_u64, u64::saturating_add)
        && detail.token_usage.as_ref().is_none_or(|usage| {
            usage.measured_calls <= usage.total_calls
                && usage.cache_measured_calls <= usage.measured_calls
                && usage.cache_read_tokens <= usage.cache_input_tokens
                && usage.cache_input_tokens <= usage.input_tokens
        })
        && valid_model_usage(detail)
        && valid_scoped_snapshots(detail)
        && detail.subagents.len() <= 1_024
        && detail.subagents.iter().all(valid_subagent_summary)
        && detail.agent_metrics.len() <= 64
        && detail.agent_metrics.iter().all(|item| {
            !item.role.is_empty()
                && item.role.len() <= beale_contracts::MAX_ID_BYTES
                && item
                    .token_usage
                    .as_ref()
                    .is_some_and(|usage| usage.measured_calls <= usage.total_calls)
                && item.usage_snapshots.len() <= 2_048
        })
        && detail.usage_snapshots.len() <= 2_048
        && detail.usage_snapshots.iter().all(|point| {
            point.work_duration_ms <= detail.total_duration_ms
                && point.measured_calls <= point.total_calls
                && point.cache_measured_calls <= point.measured_calls
                && point.cache_read_tokens <= point.cache_input_tokens
                && point.cache_input_tokens <= point.input_tokens
        })
        && detail.usage_snapshots.windows(2).all(|pair| {
            pair[0].work_duration_ms < pair[1].work_duration_ms
                && pair[0].input_tokens <= pair[1].input_tokens
                && pair[0].output_tokens <= pair[1].output_tokens
                && pair[0].cache_read_tokens <= pair[1].cache_read_tokens
                && pair[0].cache_input_tokens <= pair[1].cache_input_tokens
        })
        && detail.usage_snapshots.last().is_none_or(|last| {
            last.work_duration_ms == detail.total_duration_ms
                && detail.token_usage.as_ref().is_some_and(|usage| {
                    last.input_tokens == usage.input_tokens
                        && last.output_tokens == usage.output_tokens
                        && last.cache_read_tokens == usage.cache_read_tokens
                        && last.cache_input_tokens == usage.cache_input_tokens
                })
        })
        && detail.goal.as_ref().is_none_or(|goal| {
            !goal.objective.trim().is_empty()
                && goal.objective.len() <= 16_384
                && goal.turns_used > 0
                && matches!(
                    GoalStatus::try_from(goal.status),
                    Ok(GoalStatus::Active
                        | GoalStatus::Complete
                        | GoalStatus::Waiting
                        | GoalStatus::Paused)
                )
                && (goal.status == GoalStatus::Waiting as i32) != goal.required_state.is_empty()
                && goal.required_state.len() <= 1_024
        })
        && detail.messages.iter().all(|message| {
            matches!(
                SessionRole::try_from(message.role),
                Ok(SessionRole::User | SessionRole::Assistant)
            ) && !message.text.is_empty()
                && (message.role == SessionRole::Assistant as i32
                    || (message.tools.is_empty()
                        && message.reasoning_summaries.is_empty()
                        && message.commentary.is_empty()
                        && message.duration_ms == 0))
                && message.tools.len() <= SESSION_DETAIL_MAX_TOOL_SUMMARIES
                && message.duration_ms <= i64::MAX as u64
                && message.reasoning_summaries.len() <= 8_193
                && message.commentary.len() <= 8_449
                && message.commentary.iter().all(|item| {
                    !item.text.trim().is_empty()
                        && item.text.len() <= 2_097_152
                        && item.after_tool_count as usize <= message.tools.len()
                })
                && message
                    .commentary
                    .windows(2)
                    .all(|pair| pair[0].after_tool_count <= pair[1].after_tool_count)
                && message.reasoning_summaries.iter().all(|summary| {
                    !summary.text.trim().is_empty()
                        && summary.text.len() <= 16_384
                        && summary.after_tool_count as usize <= message.tools.len()
                })
                && message
                    .reasoning_summaries
                    .windows(2)
                    .all(|pair| pair[0].after_tool_count <= pair[1].after_tool_count)
                && message.tools.iter().all(|tool| {
                    uuid::Uuid::parse_str(&tool.id).is_ok()
                        && !tool.name.is_empty()
                        && tool.name.len() <= 128
                        && !tool.summary.is_empty()
                        && tool.summary.len() <= 512
                })
        })
}

fn valid_subagent_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
        || id.strip_prefix("orchestrator-").is_some_and(|suffix| {
            suffix.len() == 24 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

fn valid_subagent_summary(item: &SessionSubagentSummary) -> bool {
    valid_subagent_id(&item.id)
        && !item.parent_role.is_empty()
        && item.parent_role.len() <= beale_contracts::MAX_ID_BYTES
        && !item.role.is_empty()
        && item.role.len() <= beale_contracts::MAX_ID_BYTES
        && !item.task.is_empty()
        && item.task.len() <= 16_384
        && matches!(
            item.status.as_str(),
            "queued"
                | "dispatching"
                | "active"
                | "stopping"
                | "uncertain"
                | "completed"
                | "failed"
                | "cancelled"
        )
        && matches!(
            item.status.as_str(),
            "queued" | "dispatching" | "active" | "stopping" | "uncertain"
        ) == (item.completed_at_ms == 0)
}

fn valid_stream_event(event: &SessionStreamEvent) -> bool {
    if event.finding_score.is_some_and(|score| score > 200)
        || (event.finding_score.is_some()
            && event.kind != SessionStreamKind::FindingRatingUpdated as i32)
        || event.turn_number > i64::MAX as u64
    {
        return false;
    }
    if !event.subagent_id.is_empty() && !valid_subagent_id(&event.subagent_id) {
        return false;
    }
    if event.subagent.is_some()
        && !matches!(
            SessionStreamKind::try_from(event.kind),
            Ok(SessionStreamKind::SubagentStarted | SessionStreamKind::SubagentCompleted)
        )
    {
        return false;
    }
    if event.kind != SessionStreamKind::UsageUpdated as i32 && event.usage_delta.is_some() {
        return false;
    }
    if event.kind != SessionStreamKind::SleepUpdated as i32 && event.sleep.is_some() {
        return false;
    }

    match SessionStreamKind::try_from(event.kind) {
        Ok(SessionStreamKind::SleepUpdated) => {
            event.text.is_empty()
                && event.tool.is_none()
                && event.detail.is_none()
                && event.tool_detail.is_none()
                && event.sleep.as_ref().is_some_and(|sleep| {
                    uuid::Uuid::parse_str(&sleep.tool_id).is_ok()
                        && sleep.deadline_ms > 0
                        && sleep.deadline_ms <= i64::MAX as u64
                        && matches!(
                            sleep.phase.as_str(),
                            "waiting" | "polling" | "pending" | "urgent" | "finished"
                        )
                })
        }
        Ok(SessionStreamKind::FindingRatingUpdated) => {
            event.text.is_empty()
                && event.tool.is_none()
                && event.detail.is_none()
                && event.tool_detail.is_none()
                && event.subagent_id.is_empty()
        }
        Ok(SessionStreamKind::MessageDelta | SessionStreamKind::ReasoningDelta) => {
            !event.text.is_empty()
                && event.text.len() <= 1_048_576
                && event.tool.is_none()
                && event.detail.is_none()
                && event.segment_index > 0
        }
        Ok(SessionStreamKind::ToolStarted | SessionStreamKind::ToolFinished) => {
            event.text.is_empty()
                && event.detail.is_none()
                && event.tool.as_ref().is_some_and(|tool| {
                    uuid::Uuid::parse_str(&tool.id).is_ok()
                        && !tool.name.is_empty()
                        && tool.name.len() <= 128
                        && !tool.summary.is_empty()
                        && tool.summary.len() <= 512
                })
        }
        Ok(
            SessionStreamKind::Completed
            | SessionStreamKind::TurnCompleted
            | SessionStreamKind::SessionStarted
            | SessionStreamKind::AgentStarted
            | SessionStreamKind::AgentTurnCompleted,
        ) => {
            event.text.is_empty()
                && event.tool.is_none()
                && event.detail.as_ref().is_some_and(valid_detail)
        }
        Ok(SessionStreamKind::Failed | SessionStreamKind::Recovering) => {
            !event.text.is_empty()
                && event.text.len() <= 512
                && event.tool.is_none()
                && event.detail.is_none()
        }
        Ok(SessionStreamKind::SubagentsSpawned) => {
            event.text.is_empty() && event.tool.is_none() && event.detail.is_none()
        }
        Ok(SessionStreamKind::SubagentStarted | SessionStreamKind::SubagentCompleted) => {
            event.text.is_empty()
                && event.tool.is_none()
                && event.detail.is_none()
                && event.subagent.as_ref().is_some_and(|item| {
                    valid_subagent_summary(item)
                        && item.id == event.subagent_id
                        && item.parent_role == event.agent_role
                        && (event.kind == SessionStreamKind::SubagentStarted as i32)
                            == matches!(
                                item.status.as_str(),
                                "queued" | "dispatching" | "active" | "stopping" | "uncertain"
                            )
                })
        }
        Ok(SessionStreamKind::UsageUpdated) => {
            event.text.is_empty()
                && event.tool.is_none()
                && event.detail.is_none()
                && event.usage_delta.as_ref().is_some_and(|model| {
                    (1..=6).contains(&model.provider)
                        && (1..=2).contains(&model.method)
                        && !model.model.is_empty()
                        && model.model.len() <= 200
                        && model.role.len() <= beale_contracts::MAX_ID_BYTES
                        && model.usage.as_ref().is_some_and(|usage| {
                            usage.total_calls == 1
                                && usage.measured_calls <= 1
                                && usage.cache_measured_calls <= usage.measured_calls
                                && usage.cache_read_tokens <= usage.cache_input_tokens
                                && usage.cache_input_tokens <= usage.input_tokens
                        })
                })
        }
        Ok(SessionStreamKind::Unspecified) | Err(_) => false,
    }
}

fn normalize_legacy_assigned_commentary(event: &mut SessionStreamEvent, cursor: u64) {
    // Assigned-compute hosts previously stored main-agent commentary without
    // a segment index. Use its durable stream position to keep steps distinct.
    if event.kind == SessionStreamKind::MessageDelta as i32
        && event.segment_index == 0
        && event.turn_number > 0
        && event.agent_role == "main"
        && event.subagent_id.is_empty()
        && let Some(index) = u32::try_from(cursor)
            .ok()
            .and_then(|position| position.checked_mul(17))
    {
        event.segment_index = index;
    }
}

fn normalize_legacy_truncated_activity(event: &mut SessionStreamEvent) {
    let Some(detail) = event.detail.as_mut() else {
        return;
    };
    for message in &mut detail.messages {
        if message.tools.len() != SESSION_DETAIL_MAX_TOOL_SUMMARIES {
            continue;
        }
        // Older hosts capped the visible tool list but retained absolute
        // positions for commentary and reasoning. Keep those entries visible
        // after the last retained tool when their original position is lost.
        let visible = message.tools.len() as u32;
        for item in &mut message.commentary {
            item.after_tool_count = item.after_tool_count.min(visible);
        }
        for item in &mut message.reasoning_summaries {
            item.after_tool_count = item.after_tool_count.min(visible);
        }
    }
}

pub(crate) async fn load_tool_page(
    client: &Client,
    addr: SocketAddr,
    session_id: &str,
    tool_id: &str,
    offset: u64,
) -> Result<SessionToolDetailPage, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_TOOL_DETAIL_PATH
        .replace("{id}", session_id)
        .replace("{tool_id}", tool_id);
    let reply: SessionToolDetailPage = decode(
        client
            .get(url(addr, &format!("{path}?offset={offset}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load tool details".to_owned())?,
    )
    .await?;
    if reply.id != tool_id
        || reply.name.is_empty()
        || reply.arguments.len() > 65_536
        || reply.output.len() > 8_000
        || reply.offset != offset
        || reply.next_offset < offset
        || reply.next_offset > reply.total_bytes
    {
        return Err("Invalid app-server tool details".to_owned());
    }
    Ok(reply)
}

pub(crate) async fn load_subagent(
    client: &Client,
    addr: SocketAddr,
    session_id: &str,
    agent_id: &str,
    offset: u64,
) -> Result<SessionSubagentDetail, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_SUBAGENT_DETAIL_PATH
        .replace("{id}", session_id)
        .replace("{agent_id}", agent_id);
    let reply: SessionSubagentDetail = decode(
        client
            .get(url(addr, &format!("{path}?offset={offset}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load subagent".to_owned())?,
    )
    .await?;
    if !reply.summary.as_ref().is_some_and(|summary| {
        valid_subagent_summary(summary)
            && summary.id == agent_id
            && matches!(
                summary.status.as_str(),
                "completed" | "failed" | "cancelled"
            )
    }) || reply.items.len() > 64
        || reply.offset != offset
        || reply.next_offset != offset.saturating_add(reply.items.len() as u64)
        || reply.next_offset > reply.total_items
        || (reply.items.is_empty() && reply.next_offset < reply.total_items)
        || reply.result.len() > 65_536
        || reply.task.is_empty()
        || reply.task.len() > 16_384
        || reply.items.iter().any(|item| {
            !matches!(item.kind.as_str(), "message" | "reasoning" | "tool")
                || item.text.len() > 65_536
                || (item.kind == "tool") != item.tool.is_some()
                || item
                    .tool
                    .as_ref()
                    .is_some_and(|tool| uuid::Uuid::parse_str(&tool.id).is_err())
        })
    {
        return Err("Invalid app-server subagent detail".to_owned());
    }
    Ok(reply)
}

pub(crate) async fn list(client: &Client, addr: SocketAddr) -> Result<Vec<SessionSummary>, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let reply: ListSessionsResponse = decode(
        client
            .get(url(addr, SESSIONS_PATH))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not list sessions".to_owned())?,
    )
    .await?;
    if reply.sessions.len() > 1_024
        || reply.sessions.iter().any(|session| {
            uuid::Uuid::parse_str(&session.id).is_err()
                || uuid::Uuid::parse_str(&session.workspace_id).is_err()
                || session.title.is_empty()
                || session.title.len() > 512
                || session.last_message_at_ms == 0
        })
    {
        return Err("Invalid app-server session list".to_owned());
    }
    Ok(reply.sessions)
}

pub(crate) async fn archive(client: &Client, addr: SocketAddr, id: &str) -> Result<(), String> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err("Invalid session ID".to_owned());
    }
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_ARCHIVE_PATH.replace("{id}", id);
    let response = client
        .post(url(addr, &path))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not archive session".to_owned())?;
    match response.status() {
        StatusCode::NO_CONTENT => Ok(()),
        StatusCode::NOT_FOUND => Err("Session is no longer available".to_owned()),
        _ => Err(format!("Could not archive session ({})", response.status())),
    }
}

pub(crate) async fn load(
    client: &Client,
    addr: SocketAddr,
    id: &str,
) -> Result<SessionDetail, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_DETAIL_PATH.replace("{id}", id);
    let reply: SessionDetail = decode(
        client
            .get(url(addr, &path))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not load session".to_owned())?,
    )
    .await?;
    if !valid_detail(&reply)
        || reply
            .summary
            .as_ref()
            .is_none_or(|summary| summary.id != id)
    {
        return Err("Invalid app-server session detail".to_owned());
    }
    Ok(reply)
}

pub(crate) async fn load_metrics(
    client: &Client,
    addr: SocketAddr,
    id: &str,
) -> Result<SessionMetricsResponse, String> {
    const PAGE: usize = 256;
    const MAX_SAMPLES: usize = 8_192;
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_METRICS_PATH.replace("{id}", id);
    let mut result: Option<SessionMetricsResponse> = None;
    loop {
        let after_event = result.as_ref().map_or(0, |page| page.next_event_id);
        let after_swarm = result.as_ref().map_or(0, |page| page.next_swarm_sample_id);
        let request =
            format!("{path}?after_event={after_event}&after_swarm={after_swarm}&limit={PAGE}");
        let page: SessionMetricsResponse = decode(
            client
                .get(url(addr, &request))
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|_| "Could not load session metrics".to_owned())?,
        )
        .await?;
        if page.session_id != id
            || !page.run_id.is_empty()
            || page.events.len() > PAGE
            || page.swarm_samples.len() > PAGE
        {
            return Err("Invalid app-server session metrics".to_owned());
        }
        if let Some(all) = &mut result {
            if (all.more_events && page.next_event_id <= after_event)
                || (all.more_swarm_samples && page.next_swarm_sample_id <= after_swarm)
            {
                return Err("Session metrics did not advance".to_owned());
            }
            all.events.extend(page.events);
            all.swarm_samples.extend(page.swarm_samples);
            all.values = page.values;
            all.observed_at_ms = page.observed_at_ms;
            all.next_event_id = page.next_event_id;
            all.next_swarm_sample_id = page.next_swarm_sample_id;
            all.more_events = page.more_events;
            all.more_swarm_samples = page.more_swarm_samples;
            all.event_history_complete &= page.event_history_complete;
            all.swarm_history_complete &= page.swarm_history_complete;
        } else {
            result = Some(page);
        }
        let all = result.as_ref().unwrap();
        if (!all.more_events && !all.more_swarm_samples)
            || all.events.len() >= MAX_SAMPLES
            || all.swarm_samples.len() >= MAX_SAMPLES
        {
            break;
        }
    }
    result.ok_or_else(|| "Session metrics are unavailable".to_owned())
}

pub(crate) async fn update_swarm_limit(
    client: &Client,
    addr: SocketAddr,
    id: &str,
    max_agents: u32,
) -> Result<u32, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_SWARM_LIMIT_PATH.replace("{id}", id);
    let request = UpdateSessionSwarmLimitRequest { max_agents };
    let reply: UpdateSessionSwarmLimitRequest = decode(
        client
            .post(url(addr, &path))
            .bearer_auth(token)
            .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
            .body(request.encode_to_vec())
            .send()
            .await
            .map_err(|_| "Could not update Swarm maximum".to_owned())?,
    )
    .await?;
    if reply.max_agents != max_agents {
        return Err("Invalid app-server Swarm maximum response".to_owned());
    }
    Ok(reply.max_agents)
}

pub(crate) async fn recovery(
    client: &Client,
    addr: SocketAddr,
    id: &str,
) -> Result<beale_contracts::v1::SessionRecovery, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = beale_contracts::SESSION_RECOVERY_PATH.replace("{id}", id);
    let result: beale_contracts::v1::SessionRecovery = decode(
        client
            .get(url(addr, &path))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not check session recovery")?,
    )
    .await?;
    if let Some(request) = &result.request
        && (uuid::Uuid::parse_str(&result.turn_id).is_err()
            || uuid::Uuid::parse_str(&request.workspace_id).is_err()
            || (!request.session_id.is_empty() && request.session_id != id))
    {
        return Err("Invalid session recovery response".into());
    }
    Ok(result)
}

/// Cancellation remains owned by Desktop until the host has accepted the turn.
#[derive(Clone)]
pub(crate) struct SubmissionControl {
    after_event: u64,
    canceled: tokio::sync::watch::Sender<bool>,
    registered: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Default for SubmissionControl {
    fn default() -> Self {
        Self {
            after_event: 0,
            canceled: tokio::sync::watch::channel(false).0,
            registered: Default::default(),
        }
    }
}
impl SubmissionControl {
    pub(crate) fn after_event(cursor: u64) -> Self {
        Self {
            after_event: cursor,
            ..Self::default()
        }
    }
    pub(crate) fn cancel(&self) -> bool {
        self.canceled.send_replace(true);
        self.registered.load(std::sync::atomic::Ordering::SeqCst)
    }
    async fn prepare<T>(
        &self,
        future: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let mut canceled = self.canceled.subscribe();
        if *canceled.borrow() {
            return Err("Session canceled before submission.".into());
        }
        tokio::select! { biased;
            _ = canceled.changed() => Err("Session canceled before submission.".into()),
            result = future => result,
        }
    }
    fn accepted(&self) -> bool {
        self.registered
            .store(true, std::sync::atomic::Ordering::SeqCst);
        *self.canceled.borrow()
    }
}

pub(crate) async fn submit_stream(
    client: &Client,
    addr: SocketAddr,
    request: SubmitSessionTurnRequest,
    turn_id: &str,
    control: SubmissionControl,
    on_progress: impl FnMut(SessionStreamEvent),
    on_stop_error: impl FnMut(String),
) -> Result<SessionDetail, String> {
    let token = control
        .prepare(async { crate::provider_auth::authenticated_token(client, addr).await })
        .await?;
    submit_authenticated_stream(
        client,
        addr,
        request,
        turn_id,
        control,
        token,
        on_progress,
        on_stop_error,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn submit_authenticated_stream(
    client: &Client,
    addr: SocketAddr,
    request: SubmitSessionTurnRequest,
    turn_id: &str,
    control: SubmissionControl,
    token: String,
    mut on_progress: impl FnMut(SessionStreamEvent),
    mut on_stop_error: impl FnMut(String),
) -> Result<SessionDetail, String> {
    if *control.canceled.borrow() {
        return Err("Session canceled before submission.".into());
    }
    let mut cursor = control.after_event;
    let mut failures = 0u32;
    let mut recovery_supported = true;
    'reconnect: loop {
        if failures > 0 {
            on_progress(SessionStreamEvent {
                kind: SessionStreamKind::Recovering as i32,
                text: "Recovery: reconnecting to the app server; saved work is retained.".into(),
                ..Default::default()
            });
            let delay = Duration::from_millis(250u64.saturating_mul(1u64 << failures.min(6)));
            tokio::time::sleep(delay).await;
        }
        let opened = client
            .post(url(addr, SESSION_TURN_STREAM_PATH))
            .bearer_auth(&token)
            .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
            .header(SESSION_TURN_ID_HEADER, turn_id)
            .header(
                beale_contracts::SESSION_EVENT_CURSOR_HEADER,
                cursor.to_string(),
            )
            .body(request.encode_to_vec())
            .send()
            .await;
        let mut response = match opened {
            Ok(response) if response.status() == StatusCode::OK => response,
            Ok(response)
                if response.status().is_server_error()
                    || response.status() == StatusCode::TOO_MANY_REQUESTS
                    || response.status() == StatusCode::REQUEST_TIMEOUT =>
            {
                failures = failures.saturating_add(1);
                continue;
            }
            Ok(response) => return Err(format!("Session request failed ({})", response.status())),
            Err(_) => {
                failures = failures.saturating_add(1);
                continue;
            }
        };
        recovery_supported = recovery_supported
            && response
                .headers()
                .get(beale_contracts::SESSION_RECOVERY_HEADER)
                .is_some_and(|v| v == "1");
        // Replay cancellation alongside response consumption. A completed response
        // wins even if Stop is late, slow, or temporarily unavailable.
        let mut replay_active = control.accepted();
        let replay = async {
            let mut result = Ok(());
            for attempt in 0..3 {
                result = stop_authenticated(client, addr, turn_id, &token).await;
                if result.is_ok() {
                    break;
                }
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
            result
        };
        tokio::pin!(replay);
        if response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_STREAM_CONTENT_TYPE)
        {
            return Err("Invalid app-server session stream".to_owned());
        }
        let mut decoder = StreamDecoder::default();
        loop {
            let chunk = tokio::select! {
                result = &mut replay, if replay_active => {
                    replay_active = false;
                    if let Err(error) = result { on_stop_error(format!("{error}. Stop can be retried; the session stream is still connected.")); }
                    continue;
                }
                chunk = response.chunk() => match chunk {
                    Ok(chunk) => chunk,
                    Err(_) if recovery_supported => { failures = failures.saturating_add(1); continue 'reconnect; }
                    Err(_) => return Err("Session stream was interrupted".into()),
                },
            };
            let Some(chunk) = chunk else {
                break;
            };
            for mut event in decoder.push(&chunk)? {
                cursor = cursor.checked_add(1).ok_or("Session cursor overflow")?;
                failures = 0;
                // A newer host may send event kinds this build does not know.
                // Skip them rather than abandoning a scan that keeps running.
                if SessionStreamKind::try_from(event.kind).is_err() {
                    continue;
                }
                normalize_legacy_assigned_commentary(&mut event, cursor);
                normalize_legacy_truncated_activity(&mut event);
                if !valid_stream_event(&event) {
                    beale_host_log::error!(
                        "session event rejected: kind={} turn={} tool_present={} detail_present={} sleep_present={} subagent_present={}",
                        event.kind,
                        event.turn_number,
                        event.tool.is_some(),
                        event.detail.is_some(),
                        event.sleep.is_some(),
                        !event.subagent_id.is_empty(),
                    );
                    return Err("Invalid app-server session stream event".to_owned());
                }
                match SessionStreamKind::try_from(event.kind) {
                    Ok(SessionStreamKind::TurnCompleted) => {
                        if event.detail.as_ref().is_none_or(|detail| {
                            detail.summary.as_ref().is_none_or(|summary| {
                                summary.workspace_id != request.workspace_id
                                    || (!request.session_id.is_empty()
                                        && summary.id != request.session_id)
                            })
                        }) {
                            return Err("Invalid app-server session detail".to_owned());
                        }
                        on_progress(event);
                    }
                    Ok(SessionStreamKind::Completed) => {
                        let detail = event.detail.ok_or("Missing session detail".to_owned())?;
                        if detail.summary.as_ref().is_none_or(|summary| {
                            summary.workspace_id != request.workspace_id
                                || (!request.session_id.is_empty()
                                    && summary.id != request.session_id)
                        }) {
                            return Err("Invalid app-server session detail".to_owned());
                        }
                        return Ok(detail);
                    }
                    Ok(SessionStreamKind::Failed) => return Err(event.text),
                    _ => on_progress(event),
                }
            }
        }
        if !recovery_supported {
            return Err("Session stream ended before completion".to_owned());
        }
        failures = failures.saturating_add(1);
    }
}

pub(crate) async fn stop_turn(
    client: &Client,
    addr: SocketAddr,
    turn_id: &str,
) -> Result<(), String> {
    if uuid::Uuid::parse_str(turn_id).is_err() {
        return Err("Invalid turn ID".to_owned());
    }
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    stop_authenticated(client, addr, turn_id, &token).await
}

pub(crate) async fn steer_turn(
    client: &Client,
    addr: SocketAddr,
    turn_id: &str,
    request: beale_contracts::swarm::SteeringRequest,
) -> Result<(), String> {
    if uuid::Uuid::parse_str(turn_id).is_err() {
        return Err("Invalid turn ID".into());
    }
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = beale_contracts::swarm::STEER_PATH.replace("{id}", turn_id);
    let response = client
        .post(url(addr, &path))
        .bearer_auth(token)
        .json(&request)
        .send()
        .await
        .map_err(|_| "Could not send direction to the main agent".to_owned())?;
    match response.status() {
        StatusCode::ACCEPTED => Ok(()),
        StatusCode::CONFLICT => Err("The active Swarm turn can no longer accept direction.".into()),
        StatusCode::BAD_REQUEST => Err("Direction is too long or invalid.".into()),
        StatusCode::NOT_FOUND | StatusCode::NOT_IMPLEMENTED => {
            Err("This app-server build does not support Swarm direction.".into())
        }
        status => Err(format!(
            "Could not send direction to the main agent ({status})"
        )),
    }
}

pub(crate) async fn settle_stopped_turn(
    client: &Client,
    addr: SocketAddr,
    turn_id: &str,
) -> Result<(), String> {
    if uuid::Uuid::parse_str(turn_id).is_err() {
        return Err("Invalid turn ID".into());
    }
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let path = SESSION_TURN_SETTLE_PATH.replace("{id}", turn_id);
    let response = client
        .post(url(addr, &path))
        .timeout(Duration::from_secs(30))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach the app server to close the stopped turn".to_owned())?;
    match response.status() {
        StatusCode::NO_CONTENT => Ok(()),
        StatusCode::CONFLICT => Err(
            "Execution may still be live, or Stop has not been recorded. Try again after the leases expire."
                .into(),
        ),
        status => Err(format!("Could not close the stopped turn ({status})")),
    }
}
async fn stop_authenticated(
    client: &Client,
    addr: SocketAddr,
    turn_id: &str,
    token: &str,
) -> Result<(), String> {
    let path = SESSION_TURN_STOP_PATH.replace("{id}", turn_id);
    let response = client
        .post(url(addr, &path))
        .timeout(Duration::from_secs(3))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not stop session turn".to_owned())?;
    match response.status() {
        StatusCode::NO_CONTENT | StatusCode::NOT_FOUND => Ok(()),
        _ => Err(format!(
            "Could not stop session turn ({})",
            response.status()
        )),
    }
}

#[cfg(test)]
#[path = "sessions_transport_tests.rs"]
mod transport_tests;

#[cfg(test)]
mod finding_rating_tests {
    use super::*;
    #[test]
    fn streamed_ratings_are_bounded_and_only_valid_on_rating_events() {
        let mut event = SessionStreamEvent {
            kind: SessionStreamKind::FindingRatingUpdated as i32,
            ..Default::default()
        };
        for score in [None, Some(0), Some(100), Some(200)] {
            event.finding_score = score;
            assert!(valid_stream_event(&event));
        }
        event.finding_score = Some(201);
        assert!(!valid_stream_event(&event));
        event.finding_score = Some(100);
        event.kind = SessionStreamKind::SubagentsSpawned as i32;
        assert!(!valid_stream_event(&event));
    }
}

#[cfg(test)]
mod assigned_swarm_tests {
    use super::*;

    #[test]
    fn first_turn_session_start_can_identify_live_swarm_before_commit() {
        let event = SessionStreamEvent {
            kind: SessionStreamKind::SessionStarted as i32,
            detail: Some(SessionDetail {
                summary: Some(SessionSummary {
                    id: uuid::Uuid::new_v4().to_string(),
                    workspace_id: uuid::Uuid::new_v4().to_string(),
                    title: "Synthetic research".into(),
                    last_message_at_ms: 1,
                    ..Default::default()
                }),
                provider: 1,
                method: 1,
                model: "example-model".into(),
                first_turn_number: 1,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(valid_stream_event(&event));
    }

    #[test]
    fn queued_subagent_event_is_valid_and_visible_in_session_sidebar() {
        let id = uuid::Uuid::new_v4().to_string();
        let mut event = SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            agent_role: "main".into(),
            subagent_id: id.clone(),
            subagent: Some(SessionSubagentSummary {
                id,
                parent_role: "main".into(),
                role: "Example helper".into(),
                task: "Inspect the synthetic fixture".into(),
                status: "queued".into(),
                completed_at_ms: 0,
            }),
            ..Default::default()
        };
        assert!(valid_stream_event(&event));
        assert_eq!(
            crate::session_sidenav::subagent_entries(None, &[event.clone()])[0].status,
            "queued"
        );
        event.subagent.as_mut().unwrap().task = "x".repeat(beale_contracts::swarm::MAX_TASK_BYTES);
        assert!(valid_stream_event(&event));
        assert_eq!(
            crate::session_sidenav::subagent_entries(None, &[event.clone()])[0]
                .task
                .len(),
            beale_contracts::swarm::MAX_TASK_BYTES
        );
        event.subagent.as_mut().unwrap().status = "stopping".into();
        assert!(valid_stream_event(&event));
        assert_eq!(
            crate::session_sidenav::subagent_entries(None, &[event])[0].status,
            "stopping"
        );
    }

    #[test]
    fn saved_orchestrator_stream_id_remains_readable() {
        let id = "orchestrator-0123456789abcdef01234567";
        let mut event = SessionStreamEvent {
            kind: SessionStreamKind::SubagentStarted as i32,
            agent_role: "main".into(),
            subagent_id: id.into(),
            subagent: Some(SessionSubagentSummary {
                id: id.into(),
                parent_role: "main".into(),
                role: "orchestrator".into(),
                task: "Coordinate synthetic work".into(),
                status: "queued".into(),
                completed_at_ms: 0,
            }),
            ..Default::default()
        };
        assert!(valid_stream_event(&event));
        event.subagent_id = "orchestrator-invalid".into();
        assert!(!valid_stream_event(&event));
    }
}

#[cfg(test)]
mod assigned_commentary_tests {
    use super::*;

    #[test]
    fn saved_zero_segment_assigned_commentary_remains_readable() {
        let mut event = SessionStreamEvent {
            kind: SessionStreamKind::MessageDelta as i32,
            text: "Synthetic progress".into(),
            turn_number: 1,
            agent_role: "main".into(),
            ..Default::default()
        };
        assert!(!valid_stream_event(&event));
        normalize_legacy_assigned_commentary(&mut event, 2);
        assert_eq!(event.segment_index, 34);
        assert!(valid_stream_event(&event));

        event.segment_index = 0;
        event.agent_role = "reviewer".into();
        normalize_legacy_assigned_commentary(&mut event, 3);
        assert!(!valid_stream_event(&event));
    }
}
