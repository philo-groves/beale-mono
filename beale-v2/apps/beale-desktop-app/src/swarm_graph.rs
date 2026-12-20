//! Live execution and shared-storage topology for one Swarm session.
use crate::design::FadeText;
use crate::icons::HEXAGON_FILLED;
use crate::{SettingsScroll, State, ThemeStyle, ui_font, view_title_font};
use beale_contracts::swarm::{MessageChannel, board, execution, objects};
use beale_contracts::v1::{SessionStreamEvent, SessionStreamKind};
use rune::{
    Beat, Color, El, Icon, LoopSpec, ScrollSpec, Sequence, Spring, SpringPair, Transition, col, el,
    icon, row, text,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

const SCROLL_KEY: &str = "session-swarm-graph-scroll";
const SUMMARY_WIDTH: f32 = 208.0;
const CONTENT_TOP: f32 = 95.0;
const HEX_SIZE: f32 = 29.0;
const CLUSTER_HEADER_HEIGHT: f32 = 48.0;
const SERVER_COLORS: [&str; 10] = [
    "#7ba9ef", "#e5a86d", "#8bc98d", "#c997d4", "#d9949b", "#77c5c5", "#d7c277", "#9bace0",
    "#c8a58a", "#a4c17c",
];
const HEXAGON_OUTLINE: Icon = Icon {
    name: "swarm-hexagon-outline",
    view: 24.0,
    body: r#"<path d="M12 1 L21.5 6.5 V17.5 L12 23 L2.5 17.5 V6.5 Z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>"#,
};
const PRODUCE_POP: &[Beat] = &[Beat::new(0.0), Beat::new(0.18).scale(1.25), Beat::new(0.55)];
const RECEIVE_POP: &[Beat] = &[Beat::new(0.0), Beat::new(0.18).scale(0.7), Beat::new(0.55)];
const TRANSFER_FADE: &[Beat] = &[
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.08).opacity(1.0),
    Beat::new(0.7).opacity(1.0),
    Beat::new(1.3).opacity(0.0),
];
const BOARD_SCROLL_KEY: &str = "session-swarm-board-scroll";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Panel {
    #[default]
    Status,
    Messaging,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResourcePanel {
    Findings,
    Surfaces,
    Artifacts,
    Messages,
}

impl ResourcePanel {
    fn card_index(self) -> usize {
        match self {
            Self::Findings => 1,
            Self::Surfaces => 2,
            Self::Artifacts => 3,
            Self::Messages => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TransferDirection {
    Produced,
    Received,
}

struct ResourceActivity {
    id: u64,
    agent_id: String,
    panel: ResourcePanel,
    direction: TransferDirection,
    started_at: Instant,
}

#[derive(Default)]
pub(crate) struct VisualActivity {
    session_id: String,
    next_id: u64,
    seen_tools: VecDeque<String>,
    events: VecDeque<ResourceActivity>,
}

impl VisualActivity {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn record_tool(&mut self, session_id: &str, event: &SessionStreamEvent) -> bool {
        if self.session_id != session_id {
            self.clear();
            self.session_id = session_id.into();
        }
        if event.kind != SessionStreamKind::ToolFinished as i32 || event.subagent_id.is_empty() {
            return false;
        }
        let Some(tool) = event.tool.as_ref().filter(|tool| !tool.is_error) else {
            return false;
        };
        let Some((panel, direction)) = classify_tool(&tool.name) else {
            return false;
        };
        if self.seen_tools.iter().any(|seen| seen == &tool.id)
            || (direction == TransferDirection::Received && !received_content(&tool.name, event))
        {
            return false;
        }
        self.seen_tools.push_back(tool.id.clone());
        if self.seen_tools.len() > 128 {
            self.seen_tools.pop_front();
        }
        self.events
            .retain(|item| item.started_at.elapsed() < Duration::from_secs(2));
        self.next_id = self.next_id.wrapping_add(1);
        self.events.push_back(ResourceActivity {
            id: self.next_id,
            agent_id: event.subagent_id.clone(),
            panel,
            direction,
            started_at: Instant::now(),
        });
        if self.events.len() > 32 {
            self.events.pop_front();
        }
        true
    }

    fn recent(&self, session_id: &str) -> impl Iterator<Item = &ResourceActivity> {
        self.events.iter().filter(move |item| {
            self.session_id == session_id && item.started_at.elapsed() < Duration::from_secs(2)
        })
    }
}

fn classify_tool(name: &str) -> Option<(ResourcePanel, TransferDirection)> {
    use ResourcePanel as P;
    use TransferDirection as D;
    match name {
        "findings_query"
        | "findings_read"
        | "findings_history"
        | "research_findings_query"
        | "research_findings_read"
        | "research_findings_history" => Some((P::Findings, D::Received)),
        "findings_create"
        | "findings_complete_state"
        | "findings_reject"
        | "findings_reopen"
        | "findings_verify"
        | "research_findings_create"
        | "research_findings_update"
        | "research_findings_assess" => Some((P::Findings, D::Produced)),
        name if name.starts_with("findings_update_") => Some((P::Findings, D::Produced)),
        "surface_get" | "surface_query" | "surface_read" | "surface_threat_model_get" => {
            Some((P::Surfaces, D::Received))
        }
        "surface_add"
        | "surface_edit"
        | "surface_save"
        | "surface_threat_model_edit"
        | "surface_threat_model_remove" => Some((P::Surfaces, D::Produced)),
        "swarm_artifact_list" | "swarm_artifact_fetch" => Some((P::Artifacts, D::Received)),
        "swarm_artifact_publish" => Some((P::Artifacts, D::Produced)),
        "swarm_message_read" => Some((P::Messages, D::Received)),
        "swarm_message_post" => Some((P::Messages, D::Produced)),
        _ => None,
    }
}

fn received_content(name: &str, event: &SessionStreamEvent) -> bool {
    let Some(detail) = event.tool_detail.as_ref().filter(|detail| !detail.is_error) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&detail.output) else {
        return detail.total_bytes > detail.output.len() as u64;
    };
    let key = match name {
        "findings_query" | "research_findings_query" => "records",
        "findings_history" => "history",
        "research_findings_history" => "revisions",
        "surface_query" => "surfaces",
        "surface_threat_model_get" => "scenarios",
        "swarm_artifact_list" => "artifacts",
        "swarm_message_read" => "messages",
        "findings_read" | "research_findings_read" => "record",
        "surface_get" => "surface",
        "surface_read" => {
            if value.get("surface").is_some() {
                "surface"
            } else {
                "scenarios"
            }
        }
        "swarm_artifact_fetch" => "artifact",
        _ => return !value.is_null(),
    };
    let item = value
        .get(key)
        .or_else(|| value.get("record").and_then(|record| record.get(key)));
    item.is_some_and(|item| match item {
        serde_json::Value::Array(items) => !items.is_empty(),
        serde_json::Value::Null => false,
        serde_json::Value::Object(_) => true,
        _ => false,
    })
}

pub(crate) struct BoardViewer {
    pub(crate) session_id: Option<String>,
    pub(crate) channel: MessageChannel,
    pub(crate) entries: Vec<board::Entry>,
    pub(crate) has_older: bool,
    pub(crate) loading: bool,
    pub(crate) error: String,
    requested_at: Option<Instant>,
    generation: u64,
    scroll: SettingsScroll,
}

impl Default for BoardViewer {
    fn default() -> Self {
        Self {
            session_id: None,
            channel: MessageChannel::Session,
            entries: Vec::new(),
            has_older: false,
            loading: false,
            error: String::new(),
            requested_at: None,
            generation: 0,
            scroll: SettingsScroll::for_key(BOARD_SCROLL_KEY),
        }
    }
}

#[derive(Clone, Copy)]
enum BoardLoad {
    Latest,
    Older(u64),
    Newer(u64),
}

pub(crate) fn start_board_load(state: &mut State) {
    if state.session_swarm_panel != Panel::Messaging || !state.session_swarm_graph_open {
        return;
    }
    let mode = state
        .swarm_board
        .entries
        .last()
        .map_or(BoardLoad::Latest, |entry| {
            BoardLoad::Newer(entry.note.sequence)
        });
    request_board_load(state, mode, false);
}

fn load_older(state: &mut State) {
    if !state.swarm_board.has_older {
        return;
    }
    if let Some(first) = state.swarm_board.entries.first() {
        request_board_load(state, BoardLoad::Older(first.note.sequence), true);
    }
}

fn select_board_channel(state: &mut State, channel: MessageChannel) {
    if state.swarm_board.channel == channel {
        return;
    }
    let generation = state.swarm_board.generation.wrapping_add(1);
    state.swarm_board = BoardViewer::default();
    state.swarm_board.channel = channel;
    state.swarm_board.generation = generation;
    start_board_load(state);
}

fn request_board_load(state: &mut State, mode: BoardLoad, force: bool) {
    if !state.session_swarm_graph_open {
        return;
    }
    let Some(summary) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
    else {
        return;
    };
    let session_id = summary.id.clone();
    let workspace_id = summary.workspace_id.clone();
    if state.swarm_board.session_id.as_deref() != Some(session_id.as_str()) {
        let generation = state.swarm_board.generation.wrapping_add(1);
        let channel = state.swarm_board.channel;
        state.swarm_board = BoardViewer::default();
        state.swarm_board.channel = channel;
        state.swarm_board.generation = generation;
        state.swarm_board.session_id = Some(session_id.clone());
    }
    if state.swarm_board.loading {
        return;
    }
    if !force
        && state
            .swarm_board
            .requested_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    {
        return;
    }
    let mode = if state.swarm_board.entries.is_empty() {
        BoardLoad::Latest
    } else {
        mode
    };
    let request = board::Request {
        version: board::VERSION,
        workspace_id,
        session_id,
        channel: state.swarm_board.channel,
        before_sequence: match mode {
            BoardLoad::Older(sequence) => Some(sequence),
            _ => None,
        },
        after_sequence: match mode {
            BoardLoad::Newer(sequence) => Some(sequence),
            _ => None,
        },
        limit: beale_contracts::swarm::MAX_BOARD_PAGE,
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let generation = state.swarm_board.generation;
    state.swarm_board.loading = true;
    state.swarm_board.requested_at = Some(Instant::now());
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Message board runtime unavailable".to_owned())
            .and_then(|runtime| runtime.block_on(crate::swarm_client::board(&request)));
        handle.update_if(move |state, _| {
            if state.swarm_board.generation != generation
                || state.swarm_board.session_id.as_deref() != Some(request.session_id.as_str())
            {
                return false;
            }
            state.swarm_board.loading = false;
            match result {
                Ok(page) => apply_board_page(&mut state.swarm_board, mode, page),
                Err(error) => state.swarm_board.error = error,
            }
            true
        });
    });
}

fn apply_board_page(viewer: &mut BoardViewer, mode: BoardLoad, page: board::Response) {
    viewer.error.clear();
    if matches!(mode, BoardLoad::Latest | BoardLoad::Older(_)) {
        viewer.has_older = page.has_more;
    } else if page.has_more {
        viewer.requested_at = Some(Instant::now() - Duration::from_secs(5));
    }
    let mut seen = viewer
        .entries
        .iter()
        .map(|entry| entry.note.sequence)
        .collect::<BTreeSet<_>>();
    viewer.entries.extend(
        page.entries
            .into_iter()
            .filter(|entry| seen.insert(entry.note.sequence)),
    );
    viewer.entries.sort_by_key(|entry| entry.note.sequence);
}

#[derive(Clone)]
struct PlacedAgent {
    agent: execution::Agent,
    server_id: String,
}

struct ClusterGroup {
    id: Option<uuid::Uuid>,
    name: String,
    servers: BTreeSet<String>,
    agents: Vec<PlacedAgent>,
    completed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct StorageSpec {
    id: &'static str,
    title: &'static str,
}

const STORAGE: [StorageSpec; 2] = [
    StorageSpec {
        id: beale_findings::FEATURE_ID,
        title: "Findings",
    },
    StorageSpec {
        id: beale_surfaces::FEATURE_ID,
        title: "Surfaces",
    },
];
const ARTIFACTS: StorageSpec = StorageSpec {
    id: beale_contracts::swarm::FEATURE_ID,
    title: "Artifacts",
};

fn workspace_id(state: &State) -> Option<&str> {
    state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.workspace_id.as_str())
        .or(state.new_research_workspace_id.as_deref())
        .or_else(|| {
            state
                .selected_research_workspace()
                .map(|workspace| workspace.id.as_str())
        })
}

pub(crate) fn current_execution(state: &State) -> Option<&execution::Response> {
    let summary = state.active_session.as_ref()?.summary.as_ref()?;
    state.session_execution.as_ref().filter(|snapshot| {
        snapshot.session_id == summary.id && snapshot.workspace_id == summary.workspace_id
    })
}

pub(crate) fn start_object_counts_load(state: &mut State) {
    if !state.session_swarm_graph_open || state.swarm_object_counts_loading {
        return;
    }
    let Some((workspace_id, session_id)) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| (summary.workspace_id.clone(), summary.id.clone()))
    else {
        return;
    };
    if state.swarm_object_counts.as_ref().is_some_and(|counts| {
        counts.workspace_id == workspace_id && counts.session_id == session_id
    }) && state
        .swarm_object_counts_requested_at
        .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    {
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.swarm_object_counts_loading = true;
    state.swarm_object_counts_requested_at = Some(Instant::now());
    std::thread::spawn(move || {
        let request = objects::Request {
            version: objects::VERSION,
            workspace_id,
            session_id,
        };
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Object count runtime unavailable".to_owned())
            .and_then(|runtime| runtime.block_on(crate::swarm_client::object_counts(&request)));
        handle.update_if(move |state, _| {
            state.swarm_object_counts_loading = false;
            let current = state.session_swarm_graph_open
                && state
                    .active_session
                    .as_ref()
                    .and_then(|detail| detail.summary.as_ref())
                    .is_some_and(|summary| {
                        summary.workspace_id == request.workspace_id
                            && summary.id == request.session_id
                    });
            if !current {
                return false;
            }
            apply_object_counts_result(state, result)
        });
    });
}

fn apply_object_counts_result(
    state: &mut State,
    result: Result<objects::Response, String>,
) -> bool {
    let Ok(counts) = result else {
        return false;
    };
    let changed = state.swarm_object_counts.as_ref() != Some(&counts);
    state.swarm_object_counts = Some(counts);
    changed
}

fn storage_total(state: &State, spec: StorageSpec) -> Option<u64> {
    let counts = state.swarm_object_counts.as_ref()?;
    if Some(counts.workspace_id.as_str()) != workspace_id(state) {
        return None;
    }
    match spec.id {
        beale_findings::FEATURE_ID => counts.findings,
        beale_surfaces::FEATURE_ID => counts.surfaces,
        beale_contracts::swarm::FEATURE_ID => counts.artifacts,
        _ => None,
    }
}

fn storage_session(state: &State, spec: StorageSpec) -> Option<u64> {
    let counts = state.swarm_object_counts.as_ref()?;
    let summary = state.active_session.as_ref()?.summary.as_ref()?;
    if counts.workspace_id != summary.workspace_id || counts.session_id != summary.id {
        return None;
    }
    match spec.id {
        beale_findings::FEATURE_ID => counts.session_findings,
        beale_surfaces::FEATURE_ID => counts.session_surfaces,
        beale_contracts::swarm::FEATURE_ID => counts.session_artifacts,
        _ => None,
    }
}

fn cluster_groups(state: &State) -> Vec<ClusterGroup> {
    let mut groups: BTreeMap<Option<uuid::Uuid>, ClusterGroup> = BTreeMap::new();
    if let Some(snapshot) = current_execution(state) {
        for server in &snapshot.servers {
            for resource in &server.resources {
                for agent in &resource.agents {
                    if agent.role == "main" {
                        continue;
                    }
                    let group = groups
                        .entry(agent.cluster_id)
                        .or_insert_with(|| ClusterGroup {
                            id: agent.cluster_id,
                            name: agent.cluster_name.clone().unwrap_or_else(|| {
                                if agent.cluster_id.is_none() {
                                    "Local Only".into()
                                } else {
                                    "Compute cluster".into()
                                }
                            }),
                            servers: BTreeSet::new(),
                            agents: Vec::new(),
                            completed: false,
                        });
                    group.servers.insert(server.id.clone());
                    group.agents.push(PlacedAgent {
                        agent: agent.clone(),
                        server_id: server.id.clone(),
                    });
                }
            }
        }
    }
    for group in groups.values_mut() {
        if let Some(id) = group.id {
            if let Some(cluster) = state
                .fleet
                .inventory_view
                .inventory
                .clusters
                .iter()
                .find(|cluster| cluster.id == id)
            {
                group.name = cluster.name.clone();
            }
        }
    }
    let mut result: Vec<_> = groups.into_values().collect();
    if let Some(snapshot) = current_execution(state)
        && !snapshot.completed.is_empty()
    {
        let mut completed = ClusterGroup {
            id: None,
            name: "Completed".into(),
            servers: BTreeSet::new(),
            agents: Vec::new(),
            completed: true,
        };
        for item in &snapshot.completed {
            completed.servers.insert(item.server_id.clone());
            completed.agents.push(PlacedAgent {
                agent: item.agent.clone(),
                server_id: item.server_id.clone(),
            });
        }
        result.push(completed);
    }
    result
}

fn server_ids(state: &State, groups: &[ClusterGroup]) -> Vec<String> {
    let mut ids = BTreeSet::new();
    for group in groups {
        ids.extend(group.servers.iter().cloned());
    }
    if let Some(snapshot) = current_execution(state) {
        ids.extend(snapshot.servers.iter().map(|server| server.id.clone()));
    }
    if ids.is_empty() {
        ids.insert(beale_contracts::compute::LOCAL_HOST.into());
    }
    ids.into_iter().collect()
}

fn server_color(server: &str, ids: &[String], theme: ThemeStyle<'_>) -> Color {
    let index = ids.iter().position(|id| id == server).unwrap_or(0);
    theme.color(SERVER_COLORS[index % SERVER_COLORS.len()])
}

fn hex_spiral(count: usize) -> Vec<(i32, i32)> {
    let mut result = Vec::with_capacity(count);
    if count == 0 {
        return result;
    }
    result.push((0, 0));
    let directions = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];
    let mut radius = 1;
    while result.len() < count {
        let (mut q, mut r) = (-radius, radius);
        for (dq, dr) in directions {
            for _ in 0..radius {
                if result.len() == count {
                    return result;
                }
                result.push((q, r));
                q += dq;
                r += dr;
            }
        }
        radius += 1;
    }
    result
}

fn agent_hex(
    agent: &PlacedAgent,
    x: f32,
    y: f32,
    size: f32,
    color: Color,
    completed: bool,
    events: &[&ResourceActivity],
) -> El {
    let id = agent.agent.id.clone();
    let detail = if agent.agent.last_message.is_empty() {
        agent.agent.role.clone()
    } else {
        format!("{}: {}", agent.agent.role, agent.agent.last_message)
    };
    let hover_id = id.clone();
    let mut core = icon(&HEXAGON_OUTLINE, size)
        .key(format!("swarm-agent-border-{id}"))
        .color(color);
    if !completed && let Some(event) = events.iter().rev().find(|event| event.agent_id == id) {
        core = core
            .key(format!("swarm-agent-pop-{}", event.id))
            .sequence(Sequence::new(match event.direction {
                TransferDirection::Produced => PRODUCE_POP,
                TransferDirection::Received => RECEIVE_POP,
            }));
    }
    let mut node = el()
        .key(format!("session-execution-agent-{id}"))
        .absolute(x, y)
        .size(size, size)
        .center()
        .role("button")
        .label(detail.clone())
        .help(detail)
        .on_press({
            let id = id.clone();
            move |state: &mut State| {
                state.session_execution_popup = Some(id.clone());
                state.session_usage_menu = None;
            }
        })
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.session_execution_hovered = Some(hover_id.clone());
                state.session_execution_popup = Some(hover_id.clone());
                state.session_usage_menu = None;
            } else if state.session_execution_hovered.as_deref() == Some(hover_id.as_str()) {
                state.session_execution_hovered = None;
                if !state.session_execution_popup_hovered {
                    state.session_execution_popup = None;
                }
            }
        })
        .hover_delays(Duration::ZERO, Duration::from_millis(250))
        .child(core);
    if !completed {
        node = node.child(
            icon(&HEXAGON_OUTLINE, size)
                .key(format!("swarm-agent-pulse-{id}"))
                .absolute(0.0, 0.0)
                .color(color)
                .looping(LoopSpec::opacity(2.4, 0.0, 0.0, 0.65)),
        );
    }
    node
}

struct HoneycombGeometry {
    points: Vec<(f32, f32)>,
    min_x: f32,
    min_y: f32,
    span_x: f32,
    span_y: f32,
    scale: f32,
}

impl HoneycombGeometry {
    fn for_agents(count: usize, width: f32) -> Self {
        let points = hex_spiral(count)
            .iter()
            .map(|(q, r)| ((*q as f32 + *r as f32 / 2.0) * 27.0, *r as f32 * 23.5))
            .collect::<Vec<_>>();
        let min_x = points.iter().map(|(x, _)| *x).fold(0.0, f32::min);
        let max_x = points.iter().map(|(x, _)| *x).fold(0.0, f32::max);
        let min_y = points.iter().map(|(_, y)| *y).fold(0.0, f32::min);
        let max_y = points.iter().map(|(_, y)| *y).fold(0.0, f32::max);
        let span_x = max_x - min_x + HEX_SIZE;
        let span_y = max_y - min_y + HEX_SIZE;
        let scale = ((width - 24.0) / span_x).min(1.0).max(0.05);
        Self {
            points,
            min_x,
            min_y,
            span_x,
            span_y,
            scale,
        }
    }

    fn height(&self, header_height: f32) -> f32 {
        header_height + self.span_y * self.scale
    }
}

struct ClusterSlot {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    header_height: f32,
    geometry: HoneycombGeometry,
}

impl ClusterSlot {
    fn agent_rect(&self, index: usize) -> Option<(f32, f32, f32)> {
        let (raw_x, raw_y) = *self.geometry.points.get(index)?;
        let x = (self.width - self.geometry.span_x * self.geometry.scale) / 2.0
            + (raw_x - self.geometry.min_x) * self.geometry.scale;
        let y = self.header_height + (raw_y - self.geometry.min_y) * self.geometry.scale;
        Some((x, y, HEX_SIZE * self.geometry.scale))
    }
}

struct ClusterLayout {
    columns: usize,
    slots: Vec<ClusterSlot>,
    content_height: f32,
}

fn legend_items(
    state: &State,
    group: &ClusterGroup,
    width: f32,
) -> (Vec<(String, String, f32, f32, f32)>, f32) {
    let mut rows: Vec<Vec<(String, String, f32)>> = vec![Vec::new()];
    let mut row_width = 0.0;
    for id in &group.servers {
        let name = state.fleet.execution_server_name(id);
        let item_width = (22.0 + name.chars().count() as f32 * 6.5).min(width);
        let next_width = if row_width == 0.0 {
            item_width
        } else {
            row_width + 12.0 + item_width
        };
        if row_width > 0.0 && next_width > width {
            rows.push(Vec::new());
            row_width = 0.0;
        }
        row_width += if row_width == 0.0 {
            item_width
        } else {
            12.0 + item_width
        };
        rows.last_mut()
            .unwrap()
            .push((id.clone(), name, item_width));
    }
    let mut items = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        let row_width =
            row.iter().map(|item| item.2).sum::<f32>() + row.len().saturating_sub(1) as f32 * 12.0;
        let mut x = (width - row_width) / 2.0;
        for (id, name, item_width) in row {
            items.push((
                id.clone(),
                name.clone(),
                x,
                22.0 + row_index as f32 * 19.0,
                *item_width,
            ));
            x += *item_width + 12.0;
        }
    }
    let height = CLUSTER_HEADER_HEIGHT + rows.len().saturating_sub(1) as f32 * 19.0;
    (items, height)
}

fn cluster_layout(
    state: &State,
    groups: &[ClusterGroup],
    width: f32,
    viewport_height: f32,
) -> ClusterLayout {
    if groups.is_empty() {
        return ClusterLayout {
            columns: 0,
            slots: Vec::new(),
            content_height: viewport_height,
        };
    }
    const SIDE: f32 = 12.0;
    const COLUMN_GAP: f32 = 28.0;
    const ROW_GAP: f32 = 28.0;
    const MIN_TILE_WIDTH: f32 = 185.0;
    let usable_width = (width - 2.0 * SIDE).max(1.0);
    let max_columns = ((usable_width + COLUMN_GAP) / (MIN_TILE_WIDTH + COLUMN_GAP))
        .floor()
        .max(1.0) as usize;
    let desired = ((groups.len() as f32 * usable_width / viewport_height.max(1.0))
        .sqrt()
        .ceil() as usize)
        .max(1);
    let columns = desired.min(max_columns).min(groups.len());
    let tile_width = ((usable_width - (columns - 1) as f32 * COLUMN_GAP) / columns as f32).max(1.0);
    let geometries = groups
        .iter()
        .map(|group| HoneycombGeometry::for_agents(group.agents.len(), tile_width))
        .collect::<Vec<_>>();
    let header_heights = groups
        .iter()
        .map(|group| legend_items(state, group, tile_width).1)
        .collect::<Vec<_>>();
    let row_heights = geometries
        .iter()
        .zip(&header_heights)
        .map(|(geometry, header)| geometry.height(*header))
        .collect::<Vec<_>>()
        .chunks(columns)
        .map(|row| row.iter().copied().fold(0.0, f32::max))
        .collect::<Vec<_>>();
    let min_height = row_heights.iter().sum::<f32>()
        + ROW_GAP * row_heights.len().saturating_sub(1) as f32
        + 48.0;
    let extra = (viewport_height - min_height).max(0.0) / (row_heights.len() + 1) as f32;
    let mut y = 24.0 + extra;
    let mut slots = Vec::with_capacity(groups.len());
    for (row_index, row_height) in row_heights.iter().enumerate() {
        let row_count = (groups.len() - row_index * columns).min(columns);
        let row_width = row_count as f32 * tile_width + (row_count - 1) as f32 * COLUMN_GAP;
        let row_x = (width - row_width) / 2.0;
        for column in 0..row_count {
            let index = row_index * columns + column;
            let geometry = HoneycombGeometry::for_agents(groups[index].agents.len(), tile_width);
            let header_height = header_heights[index];
            let height = geometry.height(header_height);
            slots.push(ClusterSlot {
                x: row_x + column as f32 * (tile_width + COLUMN_GAP),
                y: y + (row_height - height) / 2.0,
                width: tile_width,
                height,
                header_height,
                geometry,
            });
        }
        y += row_height + ROW_GAP + extra;
    }
    ClusterLayout {
        columns,
        slots,
        content_height: viewport_height.max(y - ROW_GAP - extra + 24.0),
    }
}

fn cluster_display(
    state: &State,
    group: &ClusterGroup,
    ids: &[String],
    theme: ThemeStyle<'_>,
    slot: &ClusterSlot,
    events: &[&ResourceActivity],
) -> El {
    let width = slot.width;
    let key = if group.completed {
        "completed".into()
    } else {
        group.id.map_or_else(|| "local".into(), |id| id.to_string())
    };
    let heading = el()
        .key(format!("swarm-cluster-heading-{key}"))
        .absolute(0.0, 0.0)
        .size(width, 18.0)
        .center()
        .child(
            text(&group.name)
                .max_w((width - 12.0).max(1.0))
                .fade_truncate()
                .font(ui_font(15.0, 600.0))
                .color(theme.color("#ebebeb")),
        );
    let mut display = el()
        .key(format!("swarm-cluster-{key}"))
        .absolute(slot.x, slot.y)
        .size(width, slot.height)
        .child(heading);
    let (legend, _) = legend_items(state, group, width);
    for (id, name, x, y, item_width) in legend {
        display = display.child(
            row()
                .key(format!("swarm-server-legend-{key}-{id}"))
                .absolute(x, y)
                .size(item_width, 16.0)
                .center_y()
                .gap(6.0)
                .child(icon(&HEXAGON_OUTLINE, 11.0).color(server_color(&id, ids, theme)))
                .child(
                    text(name)
                        .w((item_width - 22.0).max(1.0))
                        .fade_truncate()
                        .font(ui_font(11.0, 450.0))
                        .color(theme.color("#aaaaaa")),
                ),
        );
    }
    for (index, agent) in group.agents.iter().enumerate() {
        let Some((x, y, size)) = slot.agent_rect(index) else {
            continue;
        };
        display = display.child(agent_hex(
            agent,
            x,
            y,
            size,
            if group.completed {
                theme.color("#777777").alpha(0.75)
            } else {
                server_color(&agent.server_id, ids, theme)
            },
            group.completed,
            events,
        ));
    }
    display
}

fn summary_card(
    key: &'static str,
    title: &'static str,
    detail: String,
    session_detail: Option<String>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let label = session_detail.as_ref().map_or_else(
        || format!("{title}: {detail}"),
        |session| format!("{title}: {detail}; {session}"),
    );
    let mut card = col()
        .key(key)
        .role("group")
        .label(label)
        .absolute(x, y)
        .size(width, height)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(theme.color("#0d0d0d"))
        .border(1.0, theme.color("#3b3b3b"))
        .child(
            text(title)
                .font(ui_font(15.0, 570.0))
                .color(theme.color("#f2f2f2")),
        )
        .child(
            text(detail)
                .key(format!("{key}-detail"))
                .w_full()
                .fade_truncate()
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#969696")),
        );
    if let Some(session_detail) = session_detail {
        card = card.child(
            text(session_detail)
                .key(format!("{key}-session"))
                .w_full()
                .fade_truncate()
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    card
}

fn transfer_layer(
    state: &State,
    groups: &[ClusterGroup],
    layout: &ClusterLayout,
    ids: &[String],
    events: &[&ResourceActivity],
    theme: ThemeStyle<'_>,
    dimensions: [f32; 7],
) -> El {
    let [
        width,
        height,
        content_top,
        content_height,
        right_x,
        right_width,
        card_height,
    ] = dimensions;
    let mut layer = el().key("swarm-transfer-layer").size(width, height);
    let scroll_y = state.swarm_graph_scroll.offset_y();
    for event in events {
        let Some((agent_center, server_id)) =
            groups.iter().zip(&layout.slots).find_map(|(group, slot)| {
                if group.completed {
                    return None;
                }
                group.agents.iter().enumerate().find_map(|(index, placed)| {
                    if placed.agent.id != event.agent_id {
                        return None;
                    }
                    let (x, y, size) = slot.agent_rect(index)?;
                    Some((
                        [
                            24.0 + slot.x + x + size / 2.0,
                            content_top + slot.y + y + size / 2.0 - scroll_y,
                        ],
                        placed.server_id.as_str(),
                    ))
                })
            })
        else {
            continue;
        };
        if agent_center[1] < content_top || agent_center[1] > content_top + content_height {
            continue;
        }
        let card_top = 95.0 + event.panel.card_index() as f32 * (card_height + 10.0);
        let panel_center = [right_x + right_width / 2.0, card_top + card_height / 2.0];
        let (from, to) = match event.direction {
            TransferDirection::Produced => (agent_center, panel_center),
            TransferDirection::Received => (panel_center, agent_center),
        };
        layer = layer.child(
            el().key(format!("swarm-transfer-{}", event.id))
                .absolute(to[0] - 5.0, to[1] - 5.0)
                .size(10.0, 10.0)
                .transition(
                    Transition::asymmetric(
                        Transition::offset(from[0] - to[0], from[1] - to[1]),
                        Transition::none(),
                    )
                    .springs(SpringPair::new(Spring::new(0.85, 0.0), Spring::NONE)),
                )
                .child(
                    icon(&HEXAGON_FILLED, 10.0)
                        .color(server_color(server_id, ids, theme))
                        .sequence(Sequence::new(TRANSFER_FADE)),
                ),
        );
    }
    layer
}

fn status_content(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let groups = cluster_groups(state);
    let ids = server_ids(state, &groups);
    let right_width = SUMMARY_WIDTH.min((width * 0.30).max(130.0));
    let right_x = width - right_width - 24.0;
    let left_width = (right_x - 36.0).max(1.0);
    let content_top = CONTENT_TOP;
    let content_height = (height - content_top - 18.0).max(1.0);
    let layout = cluster_layout(state, &groups, left_width, content_height);
    debug_assert_eq!(layout.columns == 0, groups.is_empty());
    let events = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| state.swarm_visual.recent(&summary.id).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut stage = el()
        .key("session-swarm-graph-stage")
        .size(left_width, layout.content_height);
    if groups.is_empty() {
        stage = stage.child(
            text(if current_execution(state).is_none() {
                if state.session_execution_error {
                    "Agent placement unavailable"
                } else {
                    "Agent placement pending"
                }
            } else {
                "No subagents"
            })
            .absolute(12.0, 18.0)
            .font(ui_font(13.0, 400.0))
            .color(theme.color("#969696")),
        );
    }
    for (group, slot) in groups.iter().zip(&layout.slots) {
        stage = stage.child(cluster_display(state, group, &ids, theme, slot, &events));
    }
    let scroll_watch = state.swarm_graph_scroll.clone();
    let scroll_bar = scroll_watch.clone();
    let card_top = 95.0;
    let gap = 10.0;
    let card_height = ((height - card_top - 24.0 - 4.0 * gap) / 5.0).max(56.0);
    let transfers = transfer_layer(
        state,
        &groups,
        &layout,
        &ids,
        &events,
        theme,
        [
            width,
            height,
            content_top,
            content_height,
            right_x,
            right_width,
            card_height,
        ],
    );
    let detail = state.active_session.as_ref();
    let model = detail.map_or("Model pending", |session| {
        if session.model.is_empty() {
            "Model pending"
        } else {
            session.model.as_str()
        }
    });
    let calls = detail
        .and_then(|session| session.token_usage.as_ref())
        .map(|usage| usage.total_calls);
    let inference = calls.map_or_else(
        || model.to_owned(),
        |calls| format!("{model}  /  {calls} calls"),
    );
    let summaries = [
        ("swarm-graph-inference", "Inference", inference, None),
        (
            "swarm-graph-storage-findings",
            "Findings",
            storage_total(state, STORAGE[0])
                .map_or_else(|| "Total unavailable".into(), |n| format!("{n} total")),
            Some(storage_session(state, STORAGE[0]).map_or_else(
                || "Session unavailable".into(),
                |n| format!("{n} this session"),
            )),
        ),
        (
            "swarm-graph-storage-surfaces",
            "Surfaces",
            storage_total(state, STORAGE[1])
                .map_or_else(|| "Total unavailable".into(), |n| format!("{n} total")),
            Some(storage_session(state, STORAGE[1]).map_or_else(
                || "Session unavailable".into(),
                |n| format!("{n} this session"),
            )),
        ),
        (
            "swarm-graph-storage-artifacts",
            "Artifacts",
            storage_total(state, ARTIFACTS)
                .map_or_else(|| "Total unavailable".into(), |n| format!("{n} total")),
            Some(storage_session(state, ARTIFACTS).map_or_else(
                || "Session unavailable".into(),
                |n| format!("{n} this session"),
            )),
        ),
        (
            "swarm-graph-messages",
            "Messages",
            "Workspace  /  Session  /  Shout".into(),
            None,
        ),
    ];
    let mut view = el()
        .key("session-swarm-graph")
        .size(width, height)
        .clip_rounded(0.0)
        .child(
            el().absolute(24.0, content_top)
                .size(left_width, content_height)
                .clip_rounded(0.0)
                .child(
                    col()
                        .key(SCROLL_KEY)
                        .size(left_width, content_height)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .scroll_edge_fade(16.0)
                        .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                        .on_wheel(|state: &mut State, event, tx| {
                            state.swarm_graph_scroll.wheel(event, tx)
                        })
                        .child(stage),
                )
                .child(scroll_bar.bar(theme)),
        )
        .child(transfers);
    for (index, (key, title, detail, session_detail)) in summaries.into_iter().enumerate() {
        let mut card = summary_card(
            key,
            title,
            detail,
            session_detail,
            right_x,
            card_top + index as f32 * (card_height + gap),
            right_width,
            card_height,
            theme,
        );
        if index == 4 {
            card = card.role("button").on_press(|state: &mut State| {
                state.session_swarm_panel = Panel::Messaging;
                start_board_load(state);
            });
        }
        view = view.child(card);
    }
    view
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn agent_name(role: &str) -> String {
    match role {
        "main" => "Main Agent".into(),
        "orchestrator" => "Orchestrator".into(),
        _ => {
            let mut chars = role.chars();
            chars.next().map_or_else(
                || "Agent".into(),
                |first| first.to_uppercase().collect::<String>() + chars.as_str(),
            )
        }
    }
}

fn message_row(entry: &board::Entry, theme: ThemeStyle<'_>) -> El {
    let recipient = entry.note.recipient_agent_id.as_deref().map_or_else(
        || "All agents".to_owned(),
        |_| {
            format!(
                "To {}",
                agent_name(entry.recipient_role.as_deref().unwrap_or("Agent"))
            )
        },
    );
    let reply = entry
        .note
        .reply_to_sequence
        .map_or_else(String::new, |sequence| format!("  /  Reply #{sequence}"));
    col()
        .key(format!("swarm-message-{}", entry.note.sequence))
        .w_full()
        .py(16.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.color("#303030"))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    text(format!(
                        "{}  /  {}",
                        agent_name(&entry.note.from_role),
                        short_id(&entry.note.from_agent_id)
                    ))
                    .font(ui_font(13.0, 600.0))
                    .color(theme.color("#e4e4e4"))
                    .help(format!("Agent {}", entry.note.from_agent_id)),
                )
                .child(
                    text(recipient)
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#999999")),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("#{}{}", entry.note.sequence, reply))
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#888888"))
                        .help(format!("Swarm run {}", entry.run_id)),
                ),
        )
        .child(
            text(entry.note.message.clone())
                .w_full()
                .wrap()
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#d8d8d8")),
        )
}

fn messaging_content(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let viewer = &state.swarm_board;
    let current_session = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.id.as_str());
    let current = viewer.session_id.as_deref() == current_session;
    let scroll_watch = viewer.scroll.clone();
    let scroll_bar = scroll_watch.clone();
    let mut body = col()
        .key("session-swarm-messaging-body")
        .w_full()
        .max_w(900.0)
        .self_center()
        .pt(16.0)
        .pb(16.0)
        .gap(12.0);
    if current && viewer.has_older {
        body = body.child(
            row()
                .key("session-swarm-message-older")
                .role("button")
                .label("Load earlier messages")
                .h(36.0)
                .center_y()
                .on_press(load_older)
                .child(
                    text("Load earlier messages")
                        .font(ui_font(13.0, 500.0))
                        .color(theme.accent()),
                ),
        );
    }
    if current {
        for entry in &viewer.entries {
            body = body.child(message_row(entry, theme));
        }
    }
    if !current || viewer.entries.is_empty() {
        body = body.child(
            text(if viewer.loading {
                "Loading messages…"
            } else {
                "No messages in this channel yet."
            })
            .font(ui_font(14.0, 400.0))
            .color(theme.color("#969696")),
        );
    }
    if current && !viewer.error.is_empty() {
        body = body.child(
            text(viewer.error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#db8b8b")),
        );
    }
    let content_top = 72.0;
    let content_height = (height - content_top).max(1.0);
    el().key("session-swarm-messaging")
        .size(width, height)
        .child(
            el().absolute(0.0, content_top)
                .size(width, content_height)
                .clip_rounded(0.0)
                .child(
                    col()
                        .key(BOARD_SCROLL_KEY)
                        .size(width, content_height)
                        .px(24.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .scroll_edge_fade(16.0)
                        .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                        .on_wheel(|state: &mut State, event, tx| {
                            state.swarm_board.scroll.wheel(event, tx)
                        })
                        .child(body),
                )
                .child(scroll_bar.bar(theme)),
        )
}

fn message_channels(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut channels = crate::design::segmented_control(theme)
        .key("session-swarm-message-channels")
        .label("Message channels");
    for (channel, label) in [
        (MessageChannel::Workspace, "Workspace"),
        (MessageChannel::Session, "Session"),
        (MessageChannel::Shout, "Shout"),
    ] {
        channels = channels.child(
            crate::design::segmented_tab(
                label,
                None,
                state.swarm_board.channel == channel,
                true,
                theme,
            )
            .key(format!("session-swarm-channel-{}", channel.key()))
            .on_press(move |state: &mut State| select_board_channel(state, channel)),
        );
    }
    channels
}

fn header(state: &State, theme: ThemeStyle<'_>, width: f32) -> El {
    let tabs = crate::design::segmented_control(theme)
        .key("session-swarm-view-tabs")
        .label("Swarm views")
        .child(
            crate::design::segmented_tab(
                "Graph",
                None,
                state.session_swarm_panel == Panel::Status,
                true,
                theme,
            )
            .key("session-swarm-status-tab")
            .on_press(|state: &mut State| state.session_swarm_panel = Panel::Status),
        )
        .child(
            crate::design::segmented_tab(
                "Messaging",
                None,
                state.session_swarm_panel == Panel::Messaging,
                true,
                theme,
            )
            .key("session-swarm-messaging-tab")
            .on_press(|state: &mut State| {
                state.session_swarm_panel = Panel::Messaging;
                start_board_load(state);
            }),
        );
    row()
        .key("session-swarm-view-header")
        .absolute(24.0, 25.0)
        .w((width - 48.0).max(1.0))
        .center_y()
        .gap(12.0)
        .child(
            row()
                .key("session-swarm-view-title-wrap")
                .ml(-18.0)
                .pl(18.0)
                .pr(10.0)
                .h(56.0)
                .center_y()
                .child(
                    text("Swarm")
                        .key("session-swarm-view-title")
                        .offset(0.0, -8.0)
                        .font(view_title_font())
                        .color(theme.color("#f2f2f2")),
                ),
        )
        .child(tabs)
        .child(el().grow(1.0))
        .child(if state.session_swarm_panel == Panel::Messaging {
            message_channels(state, theme)
        } else {
            el().size(0.0, 0.0)
        })
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let content = match state.session_swarm_panel {
        Panel::Status => status_content(state, theme, width, height),
        Panel::Messaging => messaging_content(state, theme, width, height),
    };
    el().key("session-swarm-view")
        .size(width, height)
        .child(content)
        .child(header(state, theme, width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual_preview;
    use beale_contracts::v1::{SessionToolDetailPage, SessionToolSummary};
    use rune::{Env, Runtime};

    fn tool_event(id: &str, name: &str, output: &str) -> SessionStreamEvent {
        SessionStreamEvent {
            kind: SessionStreamKind::ToolFinished as i32,
            subagent_id: "agent-example-1".into(),
            tool: Some(SessionToolSummary {
                id: id.into(),
                name: name.into(),
                ..Default::default()
            }),
            tool_detail: Some(SessionToolDetailPage {
                id: id.into(),
                name: name.into(),
                output: output.into(),
                total_bytes: output.len() as u64,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn visual_activity_routes_successful_resource_tools_and_ignores_empty_reads() {
        let mut activity = VisualActivity::default();
        let examples = [
            (
                "findings_create",
                "{}",
                ResourcePanel::Findings,
                TransferDirection::Produced,
            ),
            (
                "research_findings_assess",
                "{}",
                ResourcePanel::Findings,
                TransferDirection::Produced,
            ),
            (
                "surface_add",
                "{}",
                ResourcePanel::Surfaces,
                TransferDirection::Produced,
            ),
            (
                "swarm_artifact_publish",
                "{}",
                ResourcePanel::Artifacts,
                TransferDirection::Produced,
            ),
            (
                "swarm_message_post",
                "{}",
                ResourcePanel::Messages,
                TransferDirection::Produced,
            ),
            (
                "findings_query",
                r#"{"records":[{}]}"#,
                ResourcePanel::Findings,
                TransferDirection::Received,
            ),
            (
                "research_findings_history",
                r#"{"kind":"history","revisions":[{}]}"#,
                ResourcePanel::Findings,
                TransferDirection::Received,
            ),
            (
                "surface_query",
                r#"{"surfaces":[{}]}"#,
                ResourcePanel::Surfaces,
                TransferDirection::Received,
            ),
            (
                "swarm_artifact_fetch",
                r#"{"artifact":{}}"#,
                ResourcePanel::Artifacts,
                TransferDirection::Received,
            ),
            (
                "swarm_message_read",
                r#"{"messages":[{}]}"#,
                ResourcePanel::Messages,
                TransferDirection::Received,
            ),
        ];
        for (index, (name, output, panel, direction)) in examples.into_iter().enumerate() {
            let event = tool_event(&format!("tool-{index}"), name, output);
            assert!(activity.record_tool("session-example", &event));
            let recorded = activity.events.back().unwrap();
            assert_eq!((recorded.panel, recorded.direction), (panel, direction));
            assert!(!activity.record_tool("session-example", &event));
        }
        let count = activity.events.len();
        assert!(!activity.record_tool(
            "session-example",
            &tool_event("empty", "findings_query", r#"{"records":[]}"#)
        ));
        assert!(!activity.record_tool(
            "session-example",
            &tool_event("inference", "inference_complete", "{}")
        ));
        let mut failed = tool_event("failed", "surface_add", "{}");
        failed.tool.as_mut().unwrap().is_error = true;
        assert!(!activity.record_tool("session-example", &failed));
        assert_eq!(activity.events.len(), count);
        assert!(activity.recent("session-other").next().is_none());
        assert!(activity.record_tool("session-other", &tool_event("new", "surface_add", "{}")));
        assert_eq!(activity.events.len(), 1);
    }

    #[test]
    fn motion_view_has_agent_edge_and_directional_transfer_markers() {
        let state = visual_preview::fixture("session-swarm-graph-motion");
        let mut runtime = Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("swarm-agent-pulse-agent-example-1").is_some());
        assert!(runtime.find("swarm-agent-pop-1").is_some());
        assert!(runtime.find("swarm-agent-pop-2").is_some());
        assert!(runtime.find("swarm-transfer-1").is_some());
        assert!(runtime.find("swarm-transfer-2").is_some());
    }

    #[test]
    fn produced_marker_travels_from_agent_toward_resource_card() {
        let state = visual_preview::fixture("session-swarm-graph");
        let session_id = state.session_summaries[0].id.clone();
        let mut runtime = Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.update(|state, _| {
            state.swarm_visual.record_tool(
                &session_id,
                &tool_event("motion-example", "findings_create", "{}"),
            );
        });
        runtime.frame(0.02);
        let first = runtime.presented("swarm-transfer-1").unwrap().0;
        let pop_start = runtime.presented("swarm-agent-pop-1").unwrap().0;
        let agent = runtime
            .presented("session-execution-agent-agent-example-1")
            .unwrap()
            .0;
        let card = runtime.presented("swarm-graph-storage-findings").unwrap().0;
        runtime.frame(0.2);
        let pop_peak = runtime.presented("swarm-agent-pop-1").unwrap().0;
        assert!(pop_peak[2] > pop_start[2]);
        runtime.frame(0.5);
        let later = runtime.presented("swarm-transfer-1").unwrap().0;
        assert!((first[0] - agent[0]).abs() < (first[0] - card[0]).abs());
        assert!(later[0] > first[0] + 100.0);
        assert!(later[0] < card[0] + card[2]);
    }

    #[test]
    fn received_marker_travels_from_resource_card_toward_agent() {
        let state = visual_preview::fixture("session-swarm-graph");
        let session_id = state.session_summaries[0].id.clone();
        let mut runtime = Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.update(|state, _| {
            state.swarm_visual.record_tool(
                &session_id,
                &tool_event("read-example", "swarm_message_read", r#"{"messages":[{}]}"#),
            );
        });
        runtime.frame(0.02);
        let first = runtime.presented("swarm-transfer-1").unwrap().0;
        let pop_start = runtime.presented("swarm-agent-pop-1").unwrap().0;
        let card = runtime.presented("swarm-graph-messages").unwrap().0;
        runtime.frame(0.2);
        let pop_peak = runtime.presented("swarm-agent-pop-1").unwrap().0;
        assert!(pop_peak[2] < pop_start[2]);
        runtime.frame(0.5);
        let later = runtime.presented("swarm-transfer-1").unwrap().0;
        assert!(first[0] > card[0] && first[0] < card[0] + card[2]);
        assert!(later[0] < first[0] - 100.0);
    }

    #[test]
    fn swarm_header_switches_between_status_and_flat_message_list() {
        let state = visual_preview::fixture("session-swarm-messaging");
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let title = runtime.find("session-swarm-view-title").unwrap();
        let status = runtime.find("session-swarm-status-tab").unwrap();
        let channels = runtime.find("session-swarm-message-channels").unwrap();
        assert!(title.0 < status.0);
        let (swarm_title, _) = runtime.presented("session-swarm-view-title").unwrap();
        let (swarm_tabs, _) = runtime.presented("session-swarm-view-tabs").unwrap();
        let swarm_gap = swarm_tabs[0] - (swarm_title[0] + swarm_title[2]);
        let mut findings = Runtime::new(
            visual_preview::fixture("findings"),
            crate::view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        findings.frame(0.0);
        let (findings_title, _) = findings.presented("workspace-view-title").unwrap();
        let (findings_tabs, _) = findings.presented("findings-view-toggle").unwrap();
        let findings_gap = findings_tabs[0] - (findings_title[0] + findings_title[2]);
        assert!((swarm_gap - findings_gap).abs() < 2.0);
        assert!(channels.0 > status.0 + 150.0);
        assert!(title.1 < 100.0);
        assert!(runtime.find("session-swarm-message-refresh").is_none());
        assert!(runtime.find("swarm-message-1").is_some());
        assert!(runtime.find("session-swarm-graph-stage").is_none());
        runtime.pointer_down(status.0, status.1);
        runtime.pointer_up(status.0, status.1);
        runtime.frame(1.0);
        assert_eq!(runtime.state.session_swarm_panel, Panel::Status);
        assert!(runtime.find("session-swarm-graph-stage").is_some());
        let messaging = runtime.find("session-swarm-messaging-tab").unwrap();
        runtime.pointer_down(messaging.0, messaging.1);
        runtime.pointer_up(messaging.0, messaging.1);
        runtime.frame(2.0);
        assert_eq!(runtime.state.session_swarm_panel, Panel::Messaging);
        assert!(runtime.find("swarm-message-2").is_some());
        runtime.state.swarm_board.session_id = Some("session-other".into());
        runtime.frame(3.0);
        assert!(runtime.find("swarm-message-1").is_none());
    }

    #[test]
    fn message_names_and_scroll_surface_are_visible() {
        assert_eq!(agent_name("orchestrator"), "Orchestrator");
        assert_eq!(agent_name("main"), "Main Agent");
        assert_eq!(agent_name("reviewer"), "Reviewer");
        let mut state = visual_preview::fixture("session-swarm-messaging");
        assert_eq!(
            state.swarm_board.entries[1].recipient_role.as_deref(),
            Some("orchestrator")
        );
        let example = state.swarm_board.entries[1].clone();
        for sequence in 3..40 {
            let mut entry = example.clone();
            entry.note.sequence = sequence;
            state.swarm_board.entries.push(entry);
        }
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        let (viewport, _) = runtime.presented(BOARD_SCROLL_KEY).unwrap();
        assert_eq!(
            runtime.state.swarm_board.scroll.overflow_opacity().get(),
            1.0
        );
        assert!(runtime.find(&format!("{BOARD_SCROLL_KEY}bar")).is_some());
        runtime.wheel_event(rune::WheelEvent::new(0.0, -120.0).at(
            viewport[0] + viewport[2] / 2.0,
            viewport[1] + viewport[3] / 2.0,
        ));
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.swarm_board.scroll.offset_y() > 0.0);
    }

    #[test]
    fn board_page_merge_keeps_history_and_deduplicates_refresh() {
        let mut viewer = BoardViewer::default();
        let state = visual_preview::fixture("session-swarm-messaging");
        let entries = state.swarm_board.entries.clone();
        let page = |entries: Vec<board::Entry>, has_more| board::Response {
            version: board::VERSION,
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            entries,
            has_more,
        };
        apply_board_page(&mut viewer, BoardLoad::Latest, page(entries.clone(), true));
        assert!(viewer.has_older);
        apply_board_page(
            &mut viewer,
            BoardLoad::Newer(2),
            page(vec![entries[1].clone()], false),
        );
        assert_eq!(viewer.entries.len(), 2);
        assert!(viewer.has_older);
    }

    #[test]
    fn execution_groups_agents_by_selected_cluster() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let grouped = cluster_groups(&state);
        assert_eq!(grouped.len(), 3);
        assert_eq!(grouped[0].agents.len(), 8);
        assert_eq!(grouped[0].name, "Example Cluster");
        assert!(grouped[0].servers.contains("local"));
        assert!(grouped[0].servers.contains("server-example"));
        assert_eq!(grouped[2].name, "Completed");
        assert_eq!(grouped[2].agents.len(), 2);
        state.session_execution = None;
        assert!(cluster_groups(&state).is_empty());
    }

    #[test]
    fn cached_execution_is_only_shown_for_its_session() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let original_id = state
            .active_session
            .as_ref()
            .unwrap()
            .summary
            .as_ref()
            .unwrap()
            .id
            .clone();
        assert_eq!(cluster_groups(&state)[0].agents.len(), 8);

        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .id = "session-other-example".into();
        assert!(current_execution(&state).is_none());
        assert!(cluster_groups(&state).is_empty());

        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .id = original_id;
        assert_eq!(cluster_groups(&state)[0].agents.len(), 8);
    }

    #[test]
    fn failed_object_count_refresh_keeps_last_totals() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let original = state.swarm_object_counts.clone();
        assert!(original.is_some());

        assert!(!apply_object_counts_result(
            &mut state,
            Err("offline".into())
        ));
        assert_eq!(state.swarm_object_counts, original);
    }

    #[test]
    fn honeycomb_spiral_has_unique_circular_rings() {
        for count in [1, 7, 19, 37, 50] {
            let cells = hex_spiral(count);
            assert_eq!(cells.len(), count);
            assert_eq!(cells.iter().copied().collect::<BTreeSet<_>>().len(), count);
        }
        assert_eq!(hex_spiral(7)[0], (0, 0));
        assert!(
            hex_spiral(7)[1..]
                .iter()
                .all(|(q, r)| q.abs().max(r.abs()).max((q + r).abs()) == 1)
        );
    }

    #[test]
    fn many_clusters_share_rows_and_scroll_when_space_runs_out() {
        let state = visual_preview::fixture("session-swarm-graph-many");
        let groups = cluster_groups(&state);
        assert_eq!(groups.len(), 10);
        for (width, height) in [(1050.0, 800.0), (480.0, 450.0)] {
            let layout = cluster_layout(&state, &groups, width, height);
            assert!(layout.columns >= 2);
            assert_eq!(layout.slots.len(), groups.len());
            assert!(layout.slots.iter().all(|slot| {
                slot.x >= 0.0 && slot.x + slot.width <= width + 0.1 && slot.y >= 0.0
            }));
            for (index, first) in layout.slots.iter().enumerate() {
                for second in layout.slots.iter().skip(index + 1) {
                    assert!(
                        first.x + first.width <= second.x
                            || second.x + second.width <= first.x
                            || first.y + first.height <= second.y
                            || second.y + second.height <= first.y
                    );
                }
            }
        }
        assert!(cluster_layout(&state, &groups, 480.0, 450.0).content_height > 450.0);
    }

    #[test]
    fn status_shows_fixed_summary_stack_and_server_legend() {
        let state = visual_preview::fixture("session-swarm-graph");
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let ids = [
            "swarm-graph-inference",
            "swarm-graph-storage-findings",
            "swarm-graph-storage-surfaces",
            "swarm-graph-storage-artifacts",
            "swarm-graph-messages",
        ];
        let mut positions = Vec::new();
        for id in ids {
            positions.push(runtime.find(id).unwrap());
        }
        assert!(positions.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(
            runtime
                .find("swarm-server-legend-00000000-0000-0000-0000-000000000001-local")
                .is_some()
        );
        assert!(
            runtime
                .find("swarm-server-legend-completed-local")
                .is_some()
        );
        assert!(
            runtime
                .find("swarm-server-legend-completed-server-example")
                .is_some()
        );
        assert!(runtime.find("swarm-cluster-heading-completed").is_some());
        assert!(
            runtime
                .find("swarm-server-legend-00000000-0000-0000-0000-000000000002-local")
                .is_none()
        );
        assert!(
            runtime
                .find("session-execution-agent-agent-example-completed-local")
                .is_some()
        );
        assert!(
            runtime
                .find("swarm-agent-pulse-agent-example-completed-local")
                .is_none()
        );
        assert!(
            runtime
                .find("session-execution-agent-agent-example-1")
                .is_some()
        );
        let first_heading = runtime
            .find("swarm-cluster-heading-00000000-0000-0000-0000-000000000001")
            .unwrap();
        let second_heading = runtime
            .find("swarm-cluster-heading-00000000-0000-0000-0000-000000000002")
            .unwrap();
        assert!((first_heading.0 - second_heading.0).abs() > 100.0);
        let agent = runtime
            .find("session-execution-agent-agent-example-1")
            .unwrap();
        assert!(first_heading.1 < agent.1);
        let legend = runtime
            .find("swarm-server-legend-00000000-0000-0000-0000-000000000001-local")
            .unwrap();
        assert!(first_heading.1 < legend.1 && legend.1 < agent.1);
        let first_legend = runtime
            .presented("swarm-server-legend-00000000-0000-0000-0000-000000000001-local")
            .unwrap()
            .0;
        let second_legend = runtime
            .presented("swarm-server-legend-00000000-0000-0000-0000-000000000001-server-example")
            .unwrap()
            .0;
        let heading_rect = runtime
            .presented("swarm-cluster-heading-00000000-0000-0000-0000-000000000001")
            .unwrap()
            .0;
        let legend_center = (first_legend[0] + second_legend[0] + second_legend[2]) / 2.0;
        let heading_center = heading_rect[0] + heading_rect[2] / 2.0;
        assert!((legend_center - heading_center).abs() < 1.0);
        runtime.pointer_down(agent.0, agent.1);
        runtime.pointer_up(agent.0, agent.1);
        runtime.frame(1.0);
        assert!(runtime.find("session-execution-popup").is_some());
    }

    #[test]
    fn completed_agent_opens_a_popup() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        state.session_execution_popup = Some("agent-example-completed-local".into());
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-execution-popup").is_some());
    }

    #[test]
    fn storage_totals_are_workspace_bound() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        assert_eq!(storage_total(&state, STORAGE[0]), Some(8));
        assert_eq!(storage_total(&state, ARTIFACTS), Some(12));
        assert_eq!(storage_session(&state, STORAGE[0]), Some(3));
        assert_eq!(storage_session(&state, STORAGE[1]), Some(2));
        assert_eq!(storage_session(&state, ARTIFACTS), Some(5));
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for key in [
            "swarm-graph-storage-findings",
            "swarm-graph-storage-surfaces",
            "swarm-graph-storage-artifacts",
        ] {
            let detail = runtime.find(&format!("{key}-detail")).unwrap();
            let session = runtime.find(&format!("{key}-session")).unwrap();
            assert!(session.1 > detail.1);
        }
        state = runtime.state;
        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .id = "session-other".into();
        assert_eq!(storage_session(&state, STORAGE[0]), None);
        state.swarm_object_counts.as_mut().unwrap().workspace_id = "workspace-other".into();
        assert_eq!(storage_total(&state, STORAGE[0]), None);
    }
}
