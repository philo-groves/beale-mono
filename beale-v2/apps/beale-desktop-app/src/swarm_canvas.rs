use crate::design::FadeText;
use crate::{State, ThemeStyle, ui_font};
use beale_contracts::swarm::{MessageChannel, board};
use rune::{El, ScrollSpec, col, el, icon, row, text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Main,
    Pair([String; 2]),
    Board(MessageChannel),
}

fn open(state: &mut State, view: View) {
    if state.canvas_swarm.as_ref() != Some(&view) {
        state.canvas_swarm_scroll = crate::SettingsScroll::for_key("swarm-canvas-scroll");
        let generation = state.swarm_board.generation.wrapping_add(1);
        state.swarm_board = crate::swarm_graph::BoardViewer::default();
        state.swarm_board.generation = generation;
        match &view {
            View::Pair(pair) => state.swarm_board.participants = Some(pair.clone()),
            View::Board(channel) => {
                state.swarm_board.channel = *channel;
                state.swarm_board.broadcast_only = true;
            }
            View::Main => {}
        }
    }
    state.canvas_surface.deactivate();
    state.canvas_subagent = None;
    state.canvas_swarm = Some(view);
    state.canvas_open = true;
    state.session_usage_menu = None;
    state.session_execution_popup = None;
    state.clear_tool_detail();
    crate::swarm_graph::start_board_load(state);
}

pub(crate) fn open_main(state: &mut State) {
    state.session_agent_role = "main".into();
    open(state, View::Main);
}
pub(crate) fn open_pair(state: &mut State, mut pair: [String; 2]) {
    pair.sort();
    open(state, View::Pair(pair));
}
pub(crate) fn open_board(state: &mut State, channel: MessageChannel) {
    open(state, View::Board(channel));
}

fn name(state: &State, id: &str) -> String {
    crate::swarm_graph::agents(state)
        .iter()
        .find(|agent| agent.id == id)
        .map_or_else(
            || id.get(..8).unwrap_or(id).into(),
            |agent| crate::swarm_graph::agent_name(&agent.role),
        )
}

fn title(state: &State, view: &View) -> String {
    match view {
        View::Main => "Main Agent".into(),
        View::Pair([a, b]) => format!("{} ↔ {}", name(state, a), name(state, b)),
        View::Board(channel) => match channel {
            MessageChannel::Workspace => "Workspace board",
            MessageChannel::Session => "Session broadcasts",
            MessageChannel::Shout => "Resource Shouts",
        }
        .into(),
    }
}

pub(crate) fn tab_bar(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let view = state.canvas_swarm.as_ref()?;
    Some(
        row()
            .key("swarm-canvas-tab-bar")
            .w_full()
            .h(crate::surface_canvas::TAB_BAR_HEIGHT)
            .px(12.0)
            .center_y()
            .gap(8.0)
            .child(
                text(title(state, view))
                    .min_w(0.0)
                    .fade_truncate()
                    .font(ui_font(13.0, 450.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(el().grow(1.0))
            .child(
                el().key("swarm-canvas-close")
                    .role("button")
                    .label("Close Swarm canvas")
                    .size(26.0, 26.0)
                    .center()
                    .radius(7.0)
                    .hover(theme.color("#303030"))
                    .on_press(|state: &mut State| {
                        state.canvas_swarm = None;
                        state.canvas_open = state.canvas_subagent.is_some()
                            || state.canvas_surface.active().is_some();
                        state.clear_tool_detail();
                    })
                    .child(icon(&crate::icons::CLOSE, 14.0).color(theme.color("#a6a6a6"))),
            ),
    )
}

fn message(state: &State, view: &View, entry: &board::Entry, theme: ThemeStyle<'_>) -> El {
    let right = matches!(view,View::Pair([_,b]) if *b==entry.note.from_agent_id);
    let sender = crate::swarm_graph::agent_name(&entry.note.from_role);
    let recipient = entry
        .recipient_role
        .as_deref()
        .map(crate::swarm_graph::agent_name)
        .unwrap_or_else(|| "All agents".into());
    let mut header = row()
        .w_full()
        .center_y()
        .gap(7.0)
        .child(
            text(sender)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#999999")),
        )
        .child(icon(&crate::icons::ARROW_RIGHT, 13.0).color(theme.color("#999999")))
        .child(
            text(recipient)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#999999")),
        );
    if entry.note.priority == beale_contracts::swarm::MessagePriority::Urgent {
        header = header.child(
            text("Urgent")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#dca15f")),
        );
    }
    let bubble = col()
        .key(format!("swarm-message-{}-container", entry.note.sequence))
        .w_full()
        .padding(14.0)
        .gap(14.0)
        .radius(20.0)
        .continuous_corners()
        .border(1.0, theme.color("#555555"))
        .child(header)
        .child(crate::new_research::transcript_markdown(
            entry.note.message.clone(),
            theme,
            false,
            false,
        ));
    let content = crate::new_research::response_with_footer(
        bubble,
        format!("swarm-message-{}-footer", entry.note.sequence),
        entry.note.message.clone(),
        entry.posted_at_ms,
        state,
        theme,
    );
    row()
        .key(format!("swarm-message-{}", entry.note.sequence))
        .w_full()
        .pl(if right { 48.0 } else { 0.0 })
        .pr(if right { 0.0 } else { 48.0 })
        .child(content)
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, height: f32) -> El {
    let Some(view) = state.canvas_swarm.as_ref() else {
        return col();
    };
    let mut body = if *view == View::Main {
        crate::new_research::session_transcript(state, theme)
    } else {
        col()
            .w_full()
            .max_w(750.0)
            .self_center()
            .px(18.0)
            .py(22.0)
            .gap(14.0)
    };
    if *view != View::Main {
        let viewer = &state.swarm_board;
        if viewer.has_older {
            body = body.child(
                el().key("swarm-conversation-older")
                    .role("button")
                    .label("Load earlier messages")
                    .h(32.0)
                    .center()
                    .on_press(crate::swarm_graph::load_older)
                    .child(
                        text("Load earlier messages")
                            .font(ui_font(13.0, 400.0))
                            .color(theme.accent()),
                    ),
            );
        }
        for entry in &viewer.entries {
            body = body.child(message(state, view, entry, theme));
        }
        if viewer.entries.is_empty() {
            body = body.child(
                text(if viewer.loading {
                    "Loading messages…"
                } else {
                    "No messages in this conversation yet."
                })
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
            );
        }
        if !viewer.error.is_empty() {
            body = body.child(
                text(viewer.error.clone())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#db8b8b")),
            );
        }
    }
    let watch = state.canvas_swarm_scroll.clone();
    el().key("swarm-canvas-view")
        .w_full()
        .h(height)
        .min_h(0.0)
        .min_w(0.0)
        .clip_rounded(0.0)
        .child(
            col()
                .key("swarm-canvas-scroll")
                .w_full()
                .h_full()
                .px(12.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .scroll_edge_fade(16.0)
                .on_scroll_offset(move |position| watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| state.canvas_swarm_scroll.wheel(event, tx))
                .child(body),
        )
        .child(state.canvas_swarm_scroll.bar(theme))
}
