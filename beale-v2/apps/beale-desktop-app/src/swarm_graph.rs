//! Live execution and shared-storage topology for one Swarm session.
use crate::design::FadeText;
use crate::{SettingsScroll, State, ThemeStyle, in_place_menu, ui_font, view_title_font};
use beale_contracts::swarm::{board, execution, objects};
use beale_contracts::v1::SessionSubagentSummary;
use rune::{Align, Color, El, LineCap, Path, ScrollSpec, Shape, Side, canvas, col, el, row, text};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const SCROLL_KEY: &str = "session-swarm-graph-scroll";
const SERVER_WIDTH: f32 = 260.0;
const COMPACT_SERVER_WIDTH: f32 = 230.0;
const SERVER_HEIGHT: f32 = 112.0;
const SERVER_STEP: f32 = 190.0;
const CIRCLE_SLOT: f32 = 34.0;
const CIRCLE_GAP: f32 = 8.0;
const SECONDARY_WIDTH: f32 = 190.0;
const COMPACT_SECONDARY_WIDTH: f32 = 160.0;
const STORAGE_HEIGHT: f32 = 88.0;
const BOARD_SCROLL_KEY: &str = "session-swarm-board-scroll";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Panel {
    #[default]
    Status,
    Messaging,
}

pub(crate) struct BoardViewer {
    pub(crate) session_id: Option<String>,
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

fn refresh_board(state: &mut State) {
    if state.session_swarm_panel != Panel::Messaging {
        return;
    }
    let mode = state
        .swarm_board
        .entries
        .last()
        .map_or(BoardLoad::Latest, |entry| {
            BoardLoad::Newer(entry.note.sequence)
        });
    request_board_load(state, mode, true);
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
        state.swarm_board = BoardViewer::default();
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
struct ServerNode {
    id: String,
    name: String,
    resources: Vec<execution::Resource>,
    reported: bool,
    center_y: f32,
}

impl ServerNode {
    fn agent_count(&self) -> usize {
        self.resources
            .iter()
            .map(|resource| resource.agents.len())
            .sum()
    }

    fn height(&self, width: f32) -> f32 {
        let circles = self
            .resources
            .iter()
            .filter(|resource| resource.key != "Host machine")
            .count()
            + 1;
        let rows = circles.div_ceil(circles_per_row(width));
        SERVER_HEIGHT + (rows - 1) as f32 * (CIRCLE_SLOT + CIRCLE_GAP)
    }
}

fn circles_per_row(width: f32) -> usize {
    (((width - 30.0 + CIRCLE_GAP) / (CIRCLE_SLOT + CIRCLE_GAP)).floor() as usize).max(1)
}

fn position_servers(servers: &mut [ServerNode], width: f32) {
    let mut bottom = 258.0 - SERVER_HEIGHT / 2.0;
    for server in servers {
        let height = server.height(width);
        server.center_y = bottom + height / 2.0;
        bottom += height + SERVER_STEP - SERVER_HEIGHT;
    }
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

#[derive(Clone, Copy)]
struct Palette {
    central: Color,
    secondary: Color,
    border: Color,
    ink: Color,
    muted: Color,
    accent: Color,
    line: Color,
}

fn palette(theme: ThemeStyle<'_>) -> Palette {
    Palette {
        central: theme.color("#0d0d0d"),
        secondary: theme.color("#191919"),
        border: theme.color("#3b3b3b"),
        ink: theme.color("#f2f2f2"),
        muted: theme.color("#969696"),
        accent: theme.accent(),
        line: theme.color("#888888"),
    }
}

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

fn feature_enabled(state: &State, id: &str, workspace_id: &str) -> bool {
    state.features.iter().any(|feature| {
        feature.id == id
            && feature.enabled
            && (feature.all_workspaces
                || feature
                    .workspace_ids
                    .iter()
                    .any(|workspace| workspace == workspace_id))
    })
}

fn storage_cards(state: &State) -> Vec<StorageSpec> {
    let Some(workspace_id) = workspace_id(state) else {
        return Vec::new();
    };
    let mut cards = STORAGE
        .into_iter()
        .filter(|spec| feature_enabled(state, spec.id, workspace_id))
        .collect::<Vec<_>>();
    // Artifacts belong to Swarm itself; they have no independent feature toggle.
    if feature_enabled(state, ARTIFACTS.id, workspace_id) {
        cards.push(ARTIFACTS);
    }
    cards
}

pub(crate) fn start_object_counts_load(state: &mut State) {
    if !state.session_swarm_graph_open || state.swarm_object_counts_loading {
        return;
    }
    let Some(workspace_id) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.workspace_id.clone())
    else {
        return;
    };
    if state
        .swarm_object_counts
        .as_ref()
        .is_some_and(|counts| counts.workspace_id == workspace_id)
        && state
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
                    .is_some_and(|summary| summary.workspace_id == request.workspace_id);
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

fn servers(state: &State) -> Vec<ServerNode> {
    let mut result = current_execution(state).map_or_else(Vec::new, |snapshot| {
        snapshot
            .servers
            .iter()
            .map(|server| ServerNode {
                id: server.id.clone(),
                name: state.fleet.execution_server_name(&server.id),
                resources: server.resources.clone(),
                reported: true,
                center_y: 258.0,
            })
            .collect::<Vec<_>>()
    });
    if !result
        .iter()
        .any(|server| server.id == beale_contracts::compute::LOCAL_HOST)
    {
        result.insert(
            0,
            ServerNode {
                id: beale_contracts::compute::LOCAL_HOST.into(),
                name: state
                    .fleet
                    .execution_server_name(beale_contracts::compute::LOCAL_HOST),
                resources: Vec::new(),
                reported: false,
                center_y: 258.0,
            },
        );
    }
    result
}

fn active_fraction(state: &State) -> (usize, u32) {
    let mut summaries = BTreeMap::<String, SessionSubagentSummary>::new();
    if let Some(detail) = &state.active_session {
        for summary in &detail.subagents {
            summaries.insert(summary.id.clone(), summary.clone());
        }
    }
    for event in &state.session_live_events {
        if let Some(summary) = &event.subagent {
            summaries.insert(summary.id.clone(), summary.clone());
        }
    }
    let active = current_execution(state).map_or_else(
        || {
            summaries
                .values()
                .filter(|summary| {
                    matches!(summary.status.as_str(), "active" | "stopping" | "uncertain")
                })
                .count()
        },
        |snapshot| {
            snapshot
                .servers
                .iter()
                .flat_map(|server| &server.resources)
                .map(|resource| resource.agents.len())
                .sum()
        },
    );
    let saved_max = state
        .active_session
        .as_ref()
        .map_or(0, |detail| detail.swarm_max_agents);
    let max = if saved_max == 0 {
        state
            .new_research_swarm_max_agents
            .text
            .parse::<u32>()
            .unwrap_or(beale_contracts::DEFAULT_SESSION_SWARM_MAX_AGENTS)
    } else {
        saved_max
    };
    (active, max.max(1))
}

fn secondary_card(
    key: impl Into<String>,
    title: &str,
    detail: &str,
    x: f32,
    y: f32,
    width: f32,
    p: Palette,
) -> El {
    col()
        .key(key)
        .role("group")
        .label(format!("{title}: {detail}"))
        .absolute(x, y)
        .size(width, STORAGE_HEIGHT)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(p.secondary)
        .border(1.0, p.border.alpha(0.75))
        .child(text(title).font(ui_font(15.0, 570.0)).color(p.ink))
        .child(
            text(detail)
                .w_full()
                .fade_truncate()
                .font(ui_font(11.0, 400.0))
                .color(p.muted),
        )
}

fn inference_card(state: &State, x: f32, width: f32, p: Palette) -> El {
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
    let mut card = col()
        .key("swarm-graph-inference")
        .role("group")
        .label(format!("Inference, model {model}"))
        .absolute(x, 150.0)
        .size(width, 126.0)
        .padding(13.0)
        .gap(9.0)
        .radius(10.0)
        .fill(p.secondary)
        .border(1.0, p.border.alpha(0.75))
        .child(text("Inference").font(ui_font(15.0, 570.0)).color(p.ink))
        .child(
            text(model)
                .w_full()
                .fade_truncate()
                .font(ui_font(11.0, 400.0))
                .color(p.muted),
        );
    if let Some(calls) = calls {
        card = card.child(
            text(format!("{calls} model calls"))
                .font(ui_font(11.0, 400.0))
                .color(p.muted),
        );
    }
    card
}

fn resource_circle(
    resource: Option<&execution::Resource>,
    server_id: &str,
    theme: ThemeStyle<'_>,
) -> El {
    let (active, capacity, detail) = resource.map_or_else(
        || (0, 1, "No local placement reported".to_owned()),
        |resource| {
            (
                resource.agents.len(),
                resource.max_concurrent_agents,
                format!(
                    "{}: {} of {} agents{}",
                    resource.key,
                    resource.agents.len(),
                    resource.max_concurrent_agents,
                    if resource.prepared { "" } else { ", starting" }
                ),
            )
        },
    );
    let id = resource.map_or_else(
        || format!("swarm-graph-local-{server_id}"),
        |resource| resource.id.clone(),
    );
    el().key(format!("session-execution-resource-{id}"))
        .w(34.0)
        .h(34.0)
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
        .child(crate::session_sidenav::resource_pie_sized(
            active, capacity, 27.0, theme,
        ))
}

fn server_card(
    state: &State,
    server: &ServerNode,
    x: f32,
    width: f32,
    theme: ThemeStyle<'_>,
    p: Palette,
) -> El {
    let active = server.agent_count();
    let count = if !server.reported && current_execution(state).is_none() {
        if state.session_execution_error {
            "Agent placement unavailable"
        } else {
            "Agent placement pending"
        }
        .to_owned()
    } else {
        format!("{active} agent{}", if active == 1 { "" } else { "s" })
    };
    let mut circles = col().gap(CIRCLE_GAP);
    let local = server
        .resources
        .iter()
        .find(|resource| resource.key == "Host machine");
    let resources = std::iter::once(local)
        .chain(
            server
                .resources
                .iter()
                .filter(|resource| resource.key != "Host machine")
                .map(Some),
        )
        .collect::<Vec<_>>();
    for chunk in resources.chunks(circles_per_row(width)) {
        let mut circle_row = row().h(CIRCLE_SLOT).center_y().gap(CIRCLE_GAP);
        for resource in chunk {
            circle_row = circle_row.child(resource_circle(*resource, &server.id, theme));
        }
        circles = circles.child(circle_row);
    }
    col()
        .key(format!("swarm-graph-server-{}", server.id))
        .role("group")
        .label(format!("{}: {count}", server.name))
        .absolute(x, server.center_y - server.height(width) / 2.0)
        .size(width, server.height(width))
        .padding(15.0)
        .gap(9.0)
        .radius(11.0)
        .fill(p.central)
        .border(1.0, p.border)
        .child(
            text(&server.name)
                .w_full()
                .fade_truncate()
                .font(ui_font(16.0, 600.0))
                .color(p.ink),
        )
        .child(
            text(count)
                .w_full()
                .fade_truncate()
                .font(ui_font(11.0, 400.0))
                .color(p.muted),
        )
        .child(circles)
}

pub(crate) fn local_popup(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let id = state.session_execution_popup.as_deref()?;
    let server_id = id.strip_prefix("swarm-graph-local-")?;
    if !servers(state).iter().any(|server| server.id == server_id) {
        return None;
    }
    let panel = col()
        .key("swarm-graph-local-popup")
        .role("dialog")
        .label("Local resource agents")
        .w(300.0)
        .padding(14.0)
        .gap(8.0)
        .child(
            text("Host machine")
                .font(ui_font(14.0, 550.0))
                .color(theme.color("#eeeeee")),
        )
        .child(
            text("No local placement reported")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#aaaaaa")),
        );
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

fn curve(shape: Shape, from: [f32; 2], to: [f32; 2], color: Color) -> Shape {
    let mid = (from[0] + to[0]) / 2.0;
    let path = Path::new()
        .move_to(from)
        .cubic_to([mid, from[1]], [mid, to[1]], to);
    shape.stroke_path(&path, 1.1, LineCap::Round, color)
}

fn storage_position(index: usize, left_x: f32, right_x: f32) -> (f32, f32) {
    const SLOTS: [(bool, f32); 5] = [
        (false, 120.0),
        (true, 340.0),
        (false, 240.0),
        (true, 460.0),
        (false, 360.0),
    ];
    let (left, y) = SLOTS[index.min(SLOTS.len() - 1)];
    (if left { left_x } else { right_x }, y)
}

fn status_content(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let p = palette(theme);
    let world = width.min(960.0);
    let compact = world < 780.0;
    let server_width = if compact {
        COMPACT_SERVER_WIDTH
    } else {
        SERVER_WIDTH
    };
    let secondary_width = if compact {
        COMPACT_SECONDARY_WIDTH
    } else {
        SECONDARY_WIDTH
    };
    let origin = (width - world) / 2.0;
    let left_x = origin + 24.0;
    let server_x = origin + (world - server_width) / 2.0;
    let right_x = origin + world - 24.0 - secondary_width;
    let mut servers = servers(state);
    position_servers(&mut servers, server_width);
    let storage = storage_cards(state);
    let server_bottom = servers.last().map_or(0.0, |server| {
        server.center_y + server.height(server_width) / 2.0
    });
    let storage_bottom = storage
        .iter()
        .enumerate()
        .map(|(index, _)| storage_position(index, left_x, right_x).1 + STORAGE_HEIGHT)
        .fold(0.0_f32, f32::max);
    let content_height = height.max(server_bottom.max(storage_bottom).max(276.0) + 48.0);
    let mut lines = Shape::new();
    let origin_server = &servers[0];
    let server_left = [server_x, origin_server.center_y];
    let server_right = [server_x + server_width, origin_server.center_y];
    lines = curve(
        lines,
        [left_x + secondary_width, 213.0],
        server_left,
        p.accent.alpha(0.48),
    );
    for (index, _) in storage.iter().enumerate() {
        let (x, y) = storage_position(index, left_x, right_x);
        let center_y = y + STORAGE_HEIGHT / 2.0;
        lines = if x == left_x {
            curve(
                lines,
                [x + secondary_width, center_y],
                server_left,
                p.line.alpha(0.30),
            )
        } else {
            curve(lines, server_right, [x, center_y], p.line.alpha(0.30))
        };
    }
    for pair in servers.windows(2) {
        lines = lines.line(
            [
                server_x + server_width / 2.0,
                pair[0].center_y + pair[0].height(server_width) / 2.0,
            ],
            [
                server_x + server_width / 2.0,
                pair[1].center_y - pair[1].height(server_width) / 2.0,
            ],
            1.1,
            LineCap::Round,
            p.line.alpha(0.4),
        );
    }
    let mut stage = el()
        .key("session-swarm-graph-stage")
        .size(width, content_height)
        .child(
            canvas(crate::grid_background::dots(
                width,
                content_height,
                theme.color("#303030"),
            ))
            .absolute(0.0, 0.0)
            .size(width, content_height),
        )
        .child(canvas(lines).absolute(0.0, 0.0).size(width, content_height))
        .child(inference_card(state, left_x, secondary_width, p));
    for server in &servers {
        stage = stage.child(server_card(state, server, server_x, server_width, theme, p));
    }
    for (index, spec) in storage.iter().enumerate() {
        let (x, y) = storage_position(index, left_x, right_x);
        stage = stage.child(secondary_card(
            format!("swarm-graph-storage-{}", spec.id),
            spec.title,
            &storage_total(state, *spec).map_or_else(
                || "Total unavailable".to_owned(),
                |count| format!("{count} total"),
            ),
            x,
            y,
            secondary_width,
            p,
        ));
    }
    let scroll_watch = state.swarm_graph_scroll.clone();
    let scroll_bar = scroll_watch.clone();
    el().key("session-swarm-graph")
        .size(width, height)
        .clip_rounded(0.0)
        .child(
            col()
                .key(SCROLL_KEY)
                .size(width, height)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| state.swarm_graph_scroll.wheel(event, tx))
                .child(stage),
        )
        .child(scroll_bar.bar(theme))
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn message_row(entry: &board::Entry, theme: ThemeStyle<'_>) -> El {
    let recipient = entry.note.recipient_agent_id.as_deref().map_or_else(
        || "All agents".to_owned(),
        |id| format!("To {}", short_id(id)),
    );
    let reply = entry
        .note
        .reply_to_sequence
        .map_or_else(String::new, |sequence| format!(" · Reply #{sequence}"));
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
                        "{} · {}",
                        entry.note.from_role,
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
        .pt(112.0)
        .pb(32.0);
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
                "No Swarm messages yet."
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
    el().key("session-swarm-messaging")
        .size(width, height)
        .child(
            col()
                .key(BOARD_SCROLL_KEY)
                .size(width, height)
                .px(24.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| state.swarm_board.scroll.wheel(event, tx))
                .child(body),
        )
        .child(scroll_bar.bar(theme))
}

fn header(state: &State, theme: ThemeStyle<'_>, width: f32) -> El {
    let (active, max) = active_fraction(state);
    let tabs = crate::design::segmented_control(theme)
        .key("session-swarm-view-tabs")
        .label("Swarm views")
        .child(
            crate::design::segmented_tab(
                "Status",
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
        .child(
            text(format!("{active} / {max}"))
                .font(ui_font(13.0, 450.0))
                .color(theme.color("#969696")),
        )
        .child(if state.session_swarm_panel == Panel::Messaging {
            row()
                .key("session-swarm-message-refresh")
                .role("button")
                .label("Refresh messages")
                .h(30.0)
                .px(8.0)
                .center_y()
                .hover(theme.color("#303030"))
                .on_press(refresh_board)
                .child(
                    text("Refresh")
                        .font(ui_font(12.0, 500.0))
                        .color(theme.color("#b8b8b8")),
                )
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
    use rune::{Env, Runtime};

    #[test]
    fn swarm_header_switches_between_status_and_flat_message_list() {
        let state = visual_preview::fixture("session-swarm-messaging");
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let title = runtime.find("session-swarm-view-title").unwrap();
        let status = runtime.find("session-swarm-status-tab").unwrap();
        assert!(title.0 < status.0);
        assert!(title.1 < 100.0);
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
    fn execution_groups_resources_and_keeps_local_circle_when_unreported() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let grouped = servers(&state);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].agent_count(), 1);
        assert_eq!(grouped[0].resources.len(), 2);
        state.session_execution = None;
        let pending = servers(&state);
        assert_eq!(pending.len(), 1);
        assert!(!pending[0].reported);
    }

    #[test]
    fn header_counts_placed_agents_without_adding_a_queued_lead() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let sample = state
            .session_execution
            .as_ref()
            .unwrap()
            .servers
            .iter()
            .flat_map(|server| &server.resources)
            .flat_map(|resource| &resource.agents)
            .next()
            .unwrap()
            .clone();
        let snapshot = state.session_execution.as_mut().unwrap();
        for resource in snapshot
            .servers
            .iter_mut()
            .flat_map(|server| &mut server.resources)
        {
            resource.agents.clear();
        }
        snapshot.servers[0].resources[0].agents = (0..22)
            .map(|index| execution::Agent {
                id: format!("agent-example-{index}"),
                ..sample.clone()
            })
            .collect();
        let detail = state.active_session.as_mut().unwrap();
        detail.swarm_max_agents = 30;
        detail.subagents = (0..22)
            .map(|index| SessionSubagentSummary {
                id: format!("agent-example-{index}"),
                parent_role: "orchestrator".into(),
                role: "worker".into(),
                task: "Inspect a synthetic fixture".into(),
                status: "active".into(),
                completed_at_ms: 0,
            })
            .collect();
        state.session_busy = true;
        assert_eq!(servers(&state)[0].agent_count(), 22);
        assert_eq!(active_fraction(&state), (22, 30));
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
        assert_eq!(servers(&state)[0].agent_count(), 1);

        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .id = "session-other-example".into();
        assert!(current_execution(&state).is_none());
        assert!(!servers(&state)[0].reported);

        state
            .active_session
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .id = original_id;
        assert_eq!(servers(&state)[0].agent_count(), 1);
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
    fn server_cards_grow_for_stacked_resources_and_keep_vertical_spacing() {
        let state = visual_preview::fixture("session-swarm-graph");
        let mut nodes = servers(&state);
        let resource = nodes[0].resources[0].clone();
        nodes[0]
            .resources
            .extend((0..7).map(|index| execution::Resource {
                id: format!("resource-example-{index}"),
                ..resource.clone()
            }));
        nodes.push(nodes[0].clone());
        assert_eq!(circles_per_row(SERVER_WIDTH), 5);
        assert_eq!(circles_per_row(COMPACT_SERVER_WIDTH), 4);
        position_servers(&mut nodes, COMPACT_SERVER_WIDTH);
        assert_eq!(
            nodes[0].height(COMPACT_SERVER_WIDTH),
            SERVER_HEIGHT + 2.0 * (CIRCLE_SLOT + CIRCLE_GAP)
        );
        assert_eq!(
            nodes[1].center_y
                - nodes[1].height(COMPACT_SERVER_WIDTH) / 2.0
                - (nodes[0].center_y + nodes[0].height(COMPACT_SERVER_WIDTH) / 2.0),
            SERVER_STEP - SERVER_HEIGHT
        );
    }

    #[test]
    fn storage_cards_follow_workspace_feature_scope() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let names = storage_cards(&state)
            .iter()
            .map(|card| card.title)
            .collect::<Vec<_>>();
        assert_eq!(names, ["Findings", "Surfaces", "Artifacts"]);
        let findings = state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_findings::FEATURE_ID)
            .unwrap();
        findings.all_workspaces = false;
        findings.workspace_ids.clear();
        assert!(
            !storage_cards(&state)
                .iter()
                .any(|card| card.title == "Findings")
        );
        state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_contracts::swarm::FEATURE_ID)
            .unwrap()
            .enabled = false;
        assert!(
            !storage_cards(&state)
                .iter()
                .any(|card| card.title == "Artifacts")
        );
    }

    #[test]
    fn storage_totals_are_workspace_bound() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        assert_eq!(storage_total(&state, STORAGE[0]), Some(8));
        assert_eq!(storage_total(&state, ARTIFACTS), Some(12));
        state.swarm_object_counts.as_mut().unwrap().workspace_id = "workspace-other".into();
        assert_eq!(storage_total(&state, STORAGE[0]), None);
    }
}
