//! Live execution and shared-storage topology for one Swarm session.
use crate::design::FadeText;
use crate::{State, ThemeStyle, ui_font, view_title_font};
use beale_contracts::swarm::{MessageChannel, board, execution};
use beale_contracts::v1::{SessionStreamEvent, SessionStreamKind};
use rune::{Beat, El, Icon, LoopSpec, ScrollSpec, Sequence, col, el, icon, row, text};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

const SCROLL_KEY: &str = "session-swarm-graph-scroll";
const HEXAGON_OUTLINE: Icon = Icon {
    name: "swarm-hexagon-outline",
    view: 24.0,
    body: r#"<path d="M12 1 L21.5 6.5 V17.5 L12 23 L2.5 17.5 V6.5 Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
const PRODUCE_POP: &[Beat] = &[Beat::new(0.0), Beat::new(0.18).scale(1.25), Beat::new(0.55)];
const RECEIVE_POP: &[Beat] = &[Beat::new(0.0), Beat::new(0.18).scale(0.7), Beat::new(0.55)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResourcePanel {
    Findings,
    Surfaces,
    Artifacts,
    Messages,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TransferDirection {
    Produced,
    Received,
}

struct ResourceActivity {
    id: u64,
    agent_id: String,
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
        let Some((_panel, direction)) = classify_tool(&tool.name) else {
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
            direction,
            started_at: Instant::now(),
        });
        if self.events.len() > 32 {
            self.events.pop_front();
        }
        true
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
    pub(crate) generation: u64,
    pub(crate) participants: Option<[String; 2]>,
    pub(crate) broadcast_only: bool,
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
            participants: None,
            broadcast_only: false,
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
    if !matches!(
        state.canvas_swarm,
        Some(crate::swarm_canvas::View::Pair(_) | crate::swarm_canvas::View::Board(_))
    ) {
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

pub(crate) fn load_older(state: &mut State) {
    if !state.swarm_board.has_older {
        return;
    }
    if let Some(first) = state.swarm_board.entries.first() {
        request_board_load(state, BoardLoad::Older(first.note.sequence), true);
    }
}

fn request_board_load(state: &mut State, mode: BoardLoad, force: bool) {
    if state.canvas_swarm.is_none() {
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
        let participants = state.swarm_board.participants.clone();
        let broadcast_only = state.swarm_board.broadcast_only;
        state.swarm_board = BoardViewer::default();
        state.swarm_board.channel = channel;
        state.swarm_board.participants = participants;
        state.swarm_board.broadcast_only = broadcast_only;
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
        participants: state.swarm_board.participants.clone(),
        broadcast_only: state.swarm_board.broadcast_only,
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

pub(crate) fn current_execution(state: &State) -> Option<&execution::Response> {
    let summary = state.active_session.as_ref()?.summary.as_ref()?;
    state.session_execution.as_ref().filter(|snapshot| {
        snapshot.session_id == summary.id && snapshot.workspace_id == summary.workspace_id
    })
}

#[path = "swarm_graph_view.rs"]
mod graph;
pub(crate) use graph::{agent_name, agents};
pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    graph::render(state, theme, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{view, visual_preview};
    use rune::{Env, Runtime};

    fn runtime(variant: &str, width: f32) -> Runtime<State> {
        let mut runtime = Runtime::new(
            visual_preview::fixture(variant),
            view,
            (width, 900.0),
            Env::new(true, 1.0),
        );
        runtime.set_system_reduced_motion(true);
        for _ in 0..4 {
            runtime.frame(0.05);
        }
        runtime
    }
    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..4 {
            runtime.frame(0.05);
        }
    }
    #[test]
    fn unified_swarm_opens_agent_sessions_including_main_and_pair_conversations() {
        let mut runtime = runtime("session-swarm-graph", 1440.0);
        assert!(runtime.find("session-swarm-view-tabs").is_none());
        let main = runtime
            .presented("session-execution-agent-agent-example-main")
            .unwrap()
            .0;
        let worker = runtime
            .presented("session-execution-agent-agent-example-2")
            .unwrap()
            .0;
        assert!(main[2] > worker[2]);
        click(&mut runtime, "session-execution-agent-agent-example-2");
        assert_eq!(
            runtime.state.canvas_subagent.as_ref().unwrap().summary.id,
            "agent-example-2"
        );
        click(&mut runtime, "session-execution-agent-agent-example-main");
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Main)
        );
        assert!(runtime.find("swarm-canvas-view").is_some());
        assert!(runtime.find("session-transcript").is_some());
        click(
            &mut runtime,
            "swarm-conversation-agent-example-1-agent-example-2",
        );
        assert_eq!(
            runtime.state.swarm_board.participants,
            Some(["agent-example-1".into(), "agent-example-2".into()])
        );
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Pair([
                "agent-example-1".into(),
                "agent-example-2".into()
            ]))
        );
    }
    #[test]
    fn busy_swarm_hover_traces_an_agent_without_moving_it_and_tracks_remain_clickable() {
        let mut runtime = runtime("session-swarm-graph-busy", 1440.0);
        assert_eq!(agents(&runtime.state).len(), 31);
        assert_eq!(
            current_execution(&runtime.state)
                .unwrap()
                .conversations
                .len(),
            29
        );
        let key = "session-execution-agent-agent-example-12";
        let before = runtime.presented(key).unwrap().0;
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        assert_eq!(
            runtime.state.swarm_hovered_agent.as_deref(),
            Some("agent-example-12")
        );
        assert_eq!(runtime.presented(key).unwrap().0, before);
        let track = "swarm-conversation-agent-example-1-agent-example-12";
        let (x, y) = runtime.find(track).unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        assert_eq!(
            runtime.state.swarm_hovered_conversation,
            Some(["agent-example-1".into(), "agent-example-12".into()])
        );
        click(&mut runtime, track);
        runtime.pointer_move(20.0, 20.0);
        runtime.frame(0.05);
        assert!(runtime.state.swarm_hovered_agent.is_none());
        assert!(runtime.state.swarm_hovered_conversation.is_none());
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Pair([
                "agent-example-1".into(),
                "agent-example-12".into()
            ]))
        );
    }
    #[test]
    fn thousand_agent_overview_reveals_hover_details_and_preserves_manual_zoom() {
        let mut runtime = runtime("session-swarm-graph-thousand", 1440.0);
        assert_eq!(agents(&runtime.state).len(), 1000);
        assert!(runtime.state.swarm_graph_zoom.is_none());
        assert!(runtime.find("swarm-agent-label-agent-example-12").is_none());
        let track = "swarm-conversation-agent-example-1-agent-example-12";
        assert!(runtime.find(track).is_none());
        let (x, y) = runtime
            .find("session-execution-agent-agent-example-12")
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        assert_eq!(
            runtime.state.swarm_hovered_agent.as_deref(),
            Some("agent-example-12")
        );
        assert!(
            runtime
                .find("swarm-agent-detail-agent-example-12")
                .is_some()
        );
        assert!(runtime.find(track).is_some());
        let (x, y) = runtime.find(track).unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        click(&mut runtime, track);
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Pair([
                "agent-example-1".into(),
                "agent-example-12".into()
            ]))
        );
        click(&mut runtime, "swarm-canvas-close");
        click(&mut runtime, "swarm-zoom-in");
        let manual = runtime.state.swarm_graph_zoom.unwrap();
        let mut additional = current_execution(&runtime.state)
            .unwrap()
            .lineage
            .last()
            .unwrap()
            .clone();
        additional.id = "agent-example-additional".into();
        runtime
            .state
            .session_execution
            .as_mut()
            .unwrap()
            .lineage
            .push(additional);
        runtime.frame(0.05);
        assert_eq!(runtime.state.swarm_graph_zoom, Some(manual));
        click(&mut runtime, "swarm-zoom-auto");
        assert!(runtime.state.swarm_graph_zoom.is_none());
    }
    #[test]
    fn floating_zoom_stays_at_the_viewport_bottom_when_the_graph_scrolls() {
        let mut state = visual_preview::fixture("session-swarm-graph-thousand");
        state.swarm_graph_zoom = Some(1.0);
        let mut runtime = Runtime::new(state, view, (840.0, 900.0), Env::new(true, 1.0));
        runtime.set_system_reduced_motion(true);
        for _ in 0..4 {
            runtime.frame(0.05);
        }
        let viewport = runtime.presented("swarm-graph-viewport").unwrap().0;
        let before = runtime.presented("swarm-zoom-controls").unwrap().0;
        assert!((before[0] - viewport[0] - 24.0).abs() < 1.0);
        assert!((viewport[1] + viewport[3] - before[1] - before[3] - 24.0).abs() < 1.0);
        assert!(runtime.find("swarm-resource-counts").is_none());
        assert!(runtime.find("swarm-agent-counts").is_some());
        runtime.update(|_, tx| tx.scroll_to_y(SCROLL_KEY, f32::MAX));
        for _ in 0..4 {
            runtime.frame(0.05);
        }
        assert!(runtime.state.swarm_graph_scroll.position().offset[1] > 0.0);
        assert_eq!(runtime.presented("swarm-zoom-controls").unwrap().0, before);
        click(&mut runtime, "swarm-zoom-out");
        assert!(
            runtime
                .state
                .swarm_graph_zoom
                .is_some_and(|zoom| zoom < 1.0)
        );
        click(&mut runtime, "swarm-zoom-auto");
        assert!(runtime.state.swarm_graph_zoom.is_none());
        assert_eq!(runtime.presented("swarm-zoom-controls").unwrap().0, before);
    }
    #[test]
    fn names_are_hover_only_and_main_is_smaller_than_the_orchestrator() {
        let mut runtime = runtime("session-swarm-graph-branches", 1440.0);
        let main = runtime
            .presented("session-execution-agent-agent-example-main")
            .unwrap()
            .0;
        let coordinator = runtime
            .presented("session-execution-agent-agent-example-1")
            .unwrap()
            .0;
        assert!(main[2] < coordinator[2]);
        assert!((main[0] + main[2] / 2.0 - coordinator[0] - coordinator[2] / 2.0).abs() < 1.0);
        assert!(main[1] < coordinator[1]);
        assert!(
            runtime
                .find("swarm-agent-label-agent-example-main")
                .is_none()
        );
        assert!(
            runtime
                .find("swarm-agent-detail-agent-example-main")
                .is_none()
        );
        let (x, y) = runtime
            .find("session-execution-agent-agent-example-main")
            .unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        assert!(
            runtime
                .find("swarm-agent-detail-agent-example-main")
                .is_some()
        );
        for _ in 0..90 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(
            runtime.help_tooltip().is_none(),
            "the custom agent card must not also show a native tooltip"
        );
        let card = runtime
            .presented("swarm-agent-detail-agent-example-main")
            .unwrap()
            .0;
        let hexagon = runtime
            .presented("session-execution-agent-agent-example-main")
            .unwrap()
            .0;
        assert!(card[1] + card[3] <= hexagon[1]);
        click(&mut runtime, "session-execution-agent-agent-example-main");
        runtime.pointer_move(20.0, 20.0);
        runtime.frame(0.05);
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Main)
        );
        assert!(
            runtime
                .find("swarm-agent-detail-agent-example-main")
                .is_none()
        );
    }
    #[test]
    fn conversation_bubbles_use_opposite_sides_and_channel_changes_clear_the_pair() {
        let mut runtime = runtime("session-swarm-messaging", 1440.0);
        let left = runtime.presented("swarm-message-1-container").unwrap().0;
        let right = runtime.presented("swarm-message-2-container").unwrap().0;
        assert!(right[0] > left[0] + 40.0);
        assert!(right[0] + right[2] > left[0] + left[2] + 40.0);
        assert!(runtime.find("swarm-canvas-scrollbar").is_some());
        click(&mut runtime, "session-swarm-channel-workspace");
        assert_eq!(
            runtime.state.canvas_swarm,
            Some(crate::swarm_canvas::View::Board(MessageChannel::Workspace))
        );
        assert!(runtime.state.swarm_board.participants.is_none());
        assert!(runtime.state.swarm_board.broadcast_only);
        assert!(runtime.state.swarm_board.entries.is_empty());
        assert!(runtime.find("swarm-message-1-container").is_none());
    }
    #[test]
    fn nodes_and_channel_controls_fit_compact_and_large_swarm_views() {
        for width in [500.0, 840.0, 1440.0] {
            let runtime = runtime("session-swarm-graph", width);
            let header = runtime.presented("session-swarm-header").unwrap().0;
            let last = runtime.presented("session-swarm-channel-shout").unwrap().0;
            assert!(last[0] + last[2] <= header[0] + header[2]);
            assert!(
                runtime
                    .key_warnings()
                    .is_none_or(|warnings| warnings.is_empty()),
                "{:?}",
                runtime.key_warnings()
            );
        }
    }
    #[test]
    fn execution_data_from_another_session_does_not_create_conversation_lines() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        state.session_execution.as_mut().unwrap().session_id = "session-other-example".into();
        assert!(current_execution(&state).is_none());
        assert!(
            agents(&state)
                .iter()
                .all(|agent| agent.parent_agent_id.is_none())
        );
    }
    #[test]
    fn saved_and_live_main_turn_summaries_do_not_create_extra_main_nodes() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        let historical = beale_contracts::v1::SessionSubagentSummary {
            id: "main-historical-example".into(),
            role: "main".into(),
            status: "completed".into(),
            ..Default::default()
        };
        state
            .active_session
            .as_mut()
            .unwrap()
            .subagents
            .push(historical.clone());
        state
            .session_live_events
            .push(beale_contracts::v1::SessionStreamEvent {
                subagent: Some(historical),
                ..Default::default()
            });
        let projected = agents(&state);
        assert_eq!(
            projected
                .iter()
                .filter(|agent| agent.role == "main")
                .count(),
            1
        );
        assert!(
            !projected
                .iter()
                .any(|agent| agent.id == "main-historical-example")
        );
        state.session_execution = None;
        let fallback = agents(&state);
        assert_eq!(
            fallback.iter().filter(|agent| agent.role == "main").count(),
            1
        );
        assert_eq!(
            fallback
                .iter()
                .find(|agent| agent.role == "main")
                .unwrap()
                .id,
            "main-1"
        );
    }
    #[test]
    fn saved_transcript_status_does_not_override_current_execution_lineage() {
        let mut state = visual_preview::fixture("session-swarm-graph");
        state.active_session.as_mut().unwrap().subagents.push(
            beale_contracts::v1::SessionSubagentSummary {
                id: "agent-example-1".into(),
                status: "completed".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            agents(&state)
                .iter()
                .find(|agent| agent.id == "agent-example-1")
                .unwrap()
                .status,
            "running"
        );
    }
}
