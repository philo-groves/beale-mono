use beale_contracts::v1::{SessionStreamKind, SessionSubagentDetail, SessionSubagentSummary};
use rune::{El, ScrollSpec, col, el, icon, row, text};

use crate::{
    AUTH_HANDLE, State, ThemeStyle,
    icons::{BRAIN, CLOSE},
    ui_font,
};

pub(crate) struct SubagentCanvas {
    pub session_id: String,
    pub summary: SessionSubagentSummary,
    pub detail: Option<SessionSubagentDetail>,
    pub loading: bool,
    pub error: String,
    pub generation: u64,
}

impl SubagentCanvas {
    pub(crate) fn update_summary(&mut self, summary: &SessionSubagentSummary) {
        if summary.status != self.summary.status
            || summary.completed_at_ms != self.summary.completed_at_ms
        {
            self.detail = None;
            self.loading = false;
            self.error.clear();
            self.generation = self.generation.wrapping_add(1);
        }
        self.summary = summary.clone();
    }
}

pub(crate) fn open(state: &mut State, summary: SessionSubagentSummary) {
    state.canvas_surface.deactivate();
    state.canvas_swarm = None;
    let Some(session_id) = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map(|summary| summary.id.clone())
    else {
        return;
    };
    let reused = state
        .canvas_subagent
        .as_ref()
        .is_some_and(|view| view.session_id == session_id && view.summary.id == summary.id);
    if !reused {
        state.canvas_subagent_scroll = crate::SettingsScroll::for_key("subagent-transcript-scroll");
        state.canvas_subagent = Some(SubagentCanvas {
            session_id,
            summary,
            detail: None,
            loading: false,
            error: String::new(),
            generation: 0,
        });
        state.clear_tool_detail();
    }
    state.canvas_open = true;
    state.session_work_expanded.insert(usize::MAX);
    state.session_usage_menu = None;
    state.session_usage_row_hovered = None;
    state.session_usage_popup_hovered = false;
    refresh(state);
}

pub(crate) fn refresh(state: &mut State) {
    let Some(view) = state.canvas_subagent.as_mut() else {
        return;
    };
    let saved = state.active_session.as_ref().and_then(|detail| {
        detail
            .subagents
            .iter()
            .find(|item| item.id == view.summary.id)
    });
    let live = state
        .session_live_events
        .iter()
        .rev()
        .filter_map(|event| event.subagent.as_ref())
        .find(|summary| summary.id == view.summary.id);
    let current = live.or(saved);
    let has_saved_detail = saved.zip(current).is_some_and(|(saved, current)| {
        saved.status == current.status && saved.completed_at_ms == current.completed_at_ms
    });
    if let Some(current) = current {
        view.update_summary(current);
    }
    if matches!(
        view.summary.status.as_str(),
        "queued" | "dispatching" | "active" | "stopping" | "uncertain"
    ) || view.loading
        || view.detail.is_some()
        || !has_saved_detail
    {
        return;
    }
    load_page(state, 0);
}

fn load_more(state: &mut State) {
    let Some(view) = state.canvas_subagent.as_ref() else {
        return;
    };
    if view.loading {
        return;
    }
    let Some(detail) = view.detail.as_ref() else {
        return;
    };
    if detail.next_offset >= detail.total_items {
        return;
    }
    load_page(state, detail.next_offset);
}

fn load_page(state: &mut State, offset: u64) {
    let Some(view) = state.canvas_subagent.as_mut() else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        view.error = "Desktop connection is not ready.".to_owned();
        return;
    };
    view.generation = view.generation.wrapping_add(1);
    let generation = view.generation;
    let session_id = view.session_id.clone();
    let agent_id = view.summary.id.clone();
    view.loading = true;
    view.error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = crate::sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize session connection".to_owned())?;
            runtime.block_on(crate::sessions::load_subagent(
                &client,
                addr,
                &session_id,
                &agent_id,
                offset,
            ))
        })();
        handle.update(move |state, _| {
            let Some(view) = state.canvas_subagent.as_mut() else {
                return;
            };
            if view.generation != generation
                || view.summary.id != agent_id
                || view.session_id != session_id
            {
                return;
            }
            view.loading = false;
            match result {
                Ok(detail) => {
                    view.summary = detail.summary.clone().unwrap_or(view.summary.clone());
                    if offset == 0 {
                        view.detail = Some(detail);
                    } else if let Some(current) = view.detail.as_mut() {
                        current.items.extend(detail.items);
                        current.next_offset = detail.next_offset;
                        current.total_items = detail.total_items;
                        if !detail.result.is_empty() {
                            current.result = detail.result;
                        }
                    }
                    view.error.clear();
                }
                Err(error) => view.error = error,
            }
        });
    });
}

pub(crate) fn tab_bar(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let view = state.canvas_subagent.as_ref()?;
    let role = view.summary.role.clone();
    Some(
        row()
            .key("subagent-canvas-tab-bar")
            .w_full()
            .h(crate::surface_canvas::TAB_BAR_HEIGHT)
            .px(12.0)
            .center_y()
            .child(
                row()
                    .key("subagent-canvas-tab")
                    .h(34.0)
                    .px(9.0)
                    .center_y()
                    .gap(7.0)
                    .radius(11.0)
                    .border(1.0, theme.color("#555555"))
                    .child(icon(&BRAIN, 16.0).color(theme.color("#d8d8d8")))
                    .child(
                        text(role)
                            .font(ui_font(13.0, 500.0))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(
                        el().key("subagent-canvas-close")
                            .role("button")
                            .label("Close subagent view")
                            .size(20.0, 20.0)
                            .center()
                            .radius(6.0)
                            .hover(theme.color("#484848"))
                            .on_press(|state: &mut State| {
                                state.canvas_subagent = None;
                                state.canvas_open = state.canvas_surface.active().is_some();
                                state.clear_tool_detail();
                            })
                            .child(icon(&CLOSE, 12.0).color(theme.color("#a6a6a6"))),
                    ),
            ),
    )
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, height: f32) -> El {
    let Some(view) = state.canvas_subagent.as_ref() else {
        return col().w_full().h(height);
    };
    let response = |key: String, content: String, at_ms: u64, streaming: bool| {
        crate::new_research::response_with_footer(
            crate::new_research::transcript_message(
                key.clone(),
                content.clone(),
                false,
                streaming,
                theme,
            ),
            format!("{key}-footer-{}", view.summary.id),
            content,
            at_ms,
            state,
            theme,
        )
        .key(format!("{key}-response"))
    };
    let mut transcript = col()
        .key("subagent-transcript")
        .w_full()
        .max_w(750.0)
        .self_center()
        .gap(14.0)
        .px(14.0)
        .pt(22.0)
        .pb(24.0)
        .child(crate::new_research::transcript_message(
            "subagent-task".to_owned(),
            view.detail
                .as_ref()
                .map_or(view.summary.task.clone(), |detail| detail.task.clone()),
            true,
            false,
            theme,
        ))
        .child(
            text(format!("Status: {}", view.summary.status))
                .font(crate::ui_font(12.0, 400.0))
                .color(theme.color("#929292")),
        );
    let active = view.summary.status == "active";
    transcript = transcript.child(crate::new_research::work_header(
        "subagent-work-header".to_owned(),
        usize::MAX,
        0,
        active,
        state.session_work_expanded.contains(&usize::MAX),
        theme,
    ));
    if let Some(detail) = &view.detail
        && state.session_work_expanded.contains(&usize::MAX)
    {
        let last_message = detail.items.iter().rposition(|item| item.kind == "message");
        let final_message = last_message.filter(|&index| {
            detail.next_offset >= detail.total_items
                && (detail.result.is_empty()
                    || detail.items[index].text.trim() == detail.result.trim())
        });
        let mut grouped_through = 0;
        for (index, item) in detail.items.iter().enumerate() {
            if index < grouped_through {
                continue;
            }
            transcript = match item.kind.as_str() {
                "message" => transcript.child(response(
                    format!("subagent-message-{index}"),
                    item.text.clone(),
                    if final_message == Some(index) {
                        view.summary.completed_at_ms
                    } else {
                        0
                    },
                    false,
                )),
                "reasoning" => transcript.child(crate::new_research::transcript_reasoning(
                    item.text.clone(),
                    format!("subagent-reasoning-{index}"),
                    false,
                    theme,
                )),
                "tool" => match item.tool.as_ref() {
                    Some(tool) => {
                        let mut end = index + 1;
                        if crate::new_research::series_tool(tool) {
                            while let Some(next) = detail.items.get(end) {
                                if next.kind != "tool"
                                    || next.tool.as_ref().is_none_or(|next_tool| {
                                        !crate::new_research::series_tool(next_tool)
                                            || next_tool.agent_role != tool.agent_role
                                    })
                                {
                                    break;
                                }
                                end += 1;
                            }
                        }
                        grouped_through = end;
                        let series: Vec<_> = detail.items[index..end]
                            .iter()
                            .filter_map(|item| item.tool.as_ref())
                            .collect();
                        transcript.child(crate::new_research::transcript_tool_series(
                            &series, false, true, state, theme,
                        ))
                    }
                    None => transcript,
                },
                _ => transcript,
            };
        }
        if !detail.result.is_empty()
            && !detail
                .items
                .iter()
                .rev()
                .find(|item| item.kind == "message")
                .is_some_and(|item| item.text.trim() == detail.result.trim())
        {
            transcript = transcript.child(response(
                "subagent-result".to_owned(),
                detail.result.clone(),
                view.summary.completed_at_ms,
                false,
            ));
        }
        if detail.next_offset < detail.total_items {
            transcript = transcript.child(
                el().key("subagent-load-more")
                    .role("button")
                    .label("Load more subagent activity")
                    .h(32.0)
                    .px(10.0)
                    .center_y()
                    .radius(8.0)
                    .hover(theme.color("#303030"))
                    .on_press(load_more)
                    .child(
                        text("Load more activity")
                            .font(ui_font(12.0, 450.0))
                            .color(theme.color("#b8b8b8")),
                    ),
            );
        }
    } else {
        let events: Vec<_> = state
            .session_live_events
            .iter()
            .enumerate()
            .filter(|(_, event)| event.subagent_id == view.summary.id)
            .collect();
        let mut grouped_through = 0;
        let last_message = events
            .iter()
            .rposition(|(_, event)| event.kind == SessionStreamKind::MessageDelta as i32);
        for (position, &(index, event)) in events.iter().enumerate() {
            if position < grouped_through {
                continue;
            }
            transcript = match SessionStreamKind::try_from(event.kind) {
                Ok(SessionStreamKind::MessageDelta) => transcript.child(response(
                    format!("subagent-live-message-{index}"),
                    event.text.clone(),
                    if last_message == Some(position) {
                        view.summary.completed_at_ms
                    } else {
                        0
                    },
                    true,
                )),
                Ok(SessionStreamKind::ReasoningDelta) => {
                    transcript.child(crate::new_research::transcript_reasoning(
                        event.text.clone(),
                        format!("subagent-live-reasoning-{index}"),
                        true,
                        theme,
                    ))
                }
                Ok(SessionStreamKind::ToolStarted | SessionStreamKind::ToolFinished) => {
                    match event.tool.as_ref() {
                        Some(tool) => {
                            let mut end = position + 1;
                            if crate::new_research::series_tool(tool) {
                                while let Some((_, next)) = events.get(end) {
                                    if !matches!(
                                        SessionStreamKind::try_from(next.kind),
                                        Ok(SessionStreamKind::ToolStarted
                                            | SessionStreamKind::ToolFinished)
                                    ) || next.tool.as_ref().is_none_or(|next_tool| {
                                        !crate::new_research::series_tool(next_tool)
                                            || next_tool.agent_role != tool.agent_role
                                    }) {
                                        break;
                                    }
                                    end += 1;
                                }
                            }
                            grouped_through = end;
                            let series: Vec<_> = events[position..end]
                                .iter()
                                .filter_map(|(_, event)| event.tool.as_ref())
                                .collect();
                            let active = events[position..end].iter().any(|(_, event)| {
                                event.kind == SessionStreamKind::ToolStarted as i32
                            });
                            transcript.child(crate::new_research::transcript_tool_series(
                                &series, active, false, state, theme,
                            ))
                        }
                        None => transcript,
                    }
                }
                _ => transcript,
            };
        }
    }
    if view.loading {
        transcript = transcript.child(
            text("Loading subagent transcript…")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    if !view.error.is_empty() {
        transcript = transcript.child(
            text(view.error.clone())
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let scroll_watch = state.canvas_subagent_scroll.clone();
    col()
        .key("subagent-canvas-view")
        .w_full()
        .h(height)
        .min_w(0.0)
        .min_h(0.0)
        .child(
            col()
                .key("subagent-transcript-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .scroll_edge_fade(16.0)
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| {
                    state.canvas_subagent_scroll.wheel(event, tx)
                })
                .child(col().w_full().px(20.0).pb(6.0).child(transcript)),
        )
        .child(state.canvas_subagent_scroll.bar(theme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn settle(runtime: &mut Runtime<State>) {
        for _ in 0..8 {
            runtime.frame(0.05);
        }
    }

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        settle(runtime);
    }

    fn helper(id: &str) -> SessionSubagentSummary {
        SessionSubagentSummary {
            id: id.into(),
            parent_role: "main".into(),
            role: "Example helper".into(),
            task: "Inspect a synthetic fixture".into(),
            status: "active".into(),
            ..Default::default()
        }
    }

    #[test]
    fn canvas_close_preserves_sidebar_choice_across_agents_and_canvas_views() {
        for width in [640.0, 1440.0] {
            for was_open in [false, true] {
                let mut state = crate::visual_preview::fixture("session");
                state.session_sidenav_visible = was_open;
                state.session_sidenav_triggered = true;
                let mut runtime =
                    Runtime::new(state, crate::view, (width, 960.0), Env::new(true, 1.0));
                runtime.set_system_reduced_motion(true);
                settle(&mut runtime);
                assert_eq!(runtime.find("session-sidenav").is_some(), was_open);
                runtime.update(|state, _| open(state, helper("helper-first-example")));
                settle(&mut runtime);
                assert!(runtime.state.canvas_open);
                assert_eq!(runtime.state.session_sidenav_visible, was_open);
                assert!(runtime.find("session-sidenav").is_none());
                runtime.update(|state, _| crate::swarm_canvas::open_main(state));
                settle(&mut runtime);
                click(&mut runtime, "swarm-canvas-close");
                assert!(!runtime.state.canvas_open);
                assert_eq!(runtime.state.session_sidenav_visible, was_open);
                assert_eq!(runtime.find("session-sidenav").is_some(), was_open);
                runtime.update(|state, _| open(state, helper("helper-second-example")));
                settle(&mut runtime);
                runtime.update(|state, _| open(state, helper("helper-first-example")));
                settle(&mut runtime);
                click(&mut runtime, "subagent-canvas-close");
                assert!(!runtime.state.canvas_open);
                assert_eq!(runtime.state.session_sidenav_visible, was_open);
                assert_eq!(runtime.find("session-sidenav").is_some(), was_open);
            }
        }
    }

    #[test]
    fn header_sidebar_toggle_uses_visible_state_while_canvas_hides_the_preference() {
        for was_open in [false, true] {
            let mut state = crate::visual_preview::fixture("session");
            state.session_sidenav_visible = was_open;
            state.session_sidenav_triggered = true;
            open(&mut state, helper("helper-example"));
            let mut runtime =
                Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
            runtime.set_system_reduced_motion(true);
            settle(&mut runtime);
            click(&mut runtime, "header-session-sidenav-toggle");
            assert!(!runtime.state.canvas_open);
            assert!(runtime.state.session_sidenav_visible);
            assert!(runtime.find("session-sidenav").is_some());
            click(&mut runtime, "header-session-sidenav-toggle");
            assert!(!runtime.state.session_sidenav_visible);
            runtime.update(|state, _| open(state, helper("helper-example")));
            settle(&mut runtime);
            click(&mut runtime, "subagent-canvas-close");
            assert!(!runtime.state.session_sidenav_visible);
            assert!(runtime.find("session-sidenav").is_none());
        }
    }

    #[test]
    fn response_footers_copy_saved_and_live_text_without_moving_or_inventing_times() {
        for mode in ["result", "duplicate", "partial", "unknown", "live"] {
            let mut state = crate::visual_preview::fixture("subagent-canvas");
            let view = state.canvas_subagent.as_mut().unwrap();
            let agent_id = view.summary.id.clone();
            let detail = view.detail.as_mut().unwrap();
            detail.items = ["Example earlier response.", "Example final response."]
                .into_iter()
                .map(|text| beale_contracts::v1::SessionSubagentItem {
                    kind: "message".into(),
                    text: text.into(),
                    ..Default::default()
                })
                .collect();
            detail.next_offset = 2;
            detail.total_items = 2;
            detail.result = if mode == "result" {
                "Example additional result."
            } else {
                "Example final response."
            }
            .into();
            if mode == "partial" {
                detail.items.truncate(1);
                detail.next_offset = 1;
                detail.result.clear();
            }
            if matches!(mode, "unknown" | "live") {
                view.summary.completed_at_ms = 0;
            }
            if mode == "live" {
                view.summary.status = "active".into();
                view.detail = None;
                state.session_live_events = vec![beale_contracts::v1::SessionStreamEvent {
                    kind: SessionStreamKind::MessageDelta as i32,
                    subagent_id: agent_id.clone(),
                    text: "Example live response.".into(),
                    ..Default::default()
                }];
            }
            let (message, content) = match mode {
                "result" => ("subagent-result", "Example additional result."),
                "partial" => ("subagent-message-0", "Example earlier response."),
                "live" => ("subagent-live-message-0", "Example live response."),
                _ => ("subagent-message-1", "Example final response."),
            };
            let footer = format!("{message}-footer-{agent_id}");
            let mut runtime =
                Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(true, 1.0));
            runtime.set_system_reduced_motion(true);
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            assert_eq!(
                runtime.find(&format!("{footer}-time")).is_some(),
                matches!(mode, "result" | "duplicate")
            );
            assert!(
                runtime
                    .find(&format!("subagent-message-0-footer-{agent_id}-time"))
                    .is_none()
            );
            if mode == "duplicate" {
                assert!(runtime.find("subagent-result-response").is_none());
            }
            let bounds = runtime.presented(&format!("{message}-response")).unwrap().0;
            let footer_bounds = runtime.presented(&footer).unwrap().0;
            assert!(runtime.presented(&format!("{footer}-cover")).is_some());
            let (x, y) = runtime.find(message).unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.1);
            runtime.frame(0.0);
            assert!(runtime.presented(&format!("{footer}-cover")).is_none());
            assert_eq!(
                runtime.presented(&format!("{message}-response")).unwrap().0,
                bounds
            );
            assert_eq!(runtime.presented(&footer).unwrap().0, footer_bounds);
            let (x, y) = runtime.find(&format!("{footer}-copy")).unwrap();
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert_eq!(runtime.take_copy_request().as_deref(), Some(content));
            runtime.pointer_leave();
            runtime.frame(0.1);
            runtime.frame(0.0);
            assert!(runtime.presented(&format!("{footer}-cover")).is_some());
            runtime.update(|_, tx| tx.focus("new-research-composer-input", true));
            runtime.frame(0.1);
            runtime.update(|_, tx| tx.focus(format!("{footer}-copy"), true));
            runtime.frame(0.1);
            runtime.frame(0.0);
            assert!(runtime.presented(&format!("{footer}-cover")).is_none());
            assert_eq!(runtime.presented(&footer).unwrap().0, footer_bounds);
        }
    }

    #[test]
    fn saved_and_live_transcripts_scroll_at_the_canvas_edge_and_hide_the_bar_when_they_fit() {
        for width in [640.0, 840.0, 1440.0] {
            for live in [false, true] {
                let mut state = crate::visual_preview::fixture("subagent-canvas");
                if live {
                    let view = state.canvas_subagent.as_mut().unwrap();
                    view.summary.status = "active".into();
                    view.detail = None;
                    state.session_live_events = vec![beale_contracts::v1::SessionStreamEvent {
                        kind: SessionStreamKind::MessageDelta as i32,
                        subagent_id: view.summary.id.clone(),
                        text: "Synthetic live subagent paragraph.\n\n".repeat(80),
                        ..Default::default()
                    }];
                }
                let mut runtime =
                    Runtime::new(state, crate::view, (width, 960.0), Env::new(true, 1.0));
                runtime.set_system_reduced_motion(true);
                for _ in 0..8 {
                    runtime.frame(0.05);
                }
                let canvas = runtime.presented("canvas").unwrap().0;
                let viewport = runtime.presented("subagent-transcript-scroll").unwrap().0;
                let bar = runtime
                    .presented("subagent-transcript-scrollbar")
                    .unwrap()
                    .0;
                let tab = runtime.presented("subagent-canvas-tab-bar").unwrap().0;
                assert!((bar[0] + bar[2] - canvas[0] - canvas[2]).abs() < 1.0);
                assert!((bar[1] - viewport[1]).abs() < 1.0);
                assert!((bar[3] - viewport[3]).abs() < 1.0);
                assert!(viewport[1] >= tab[1] + tab[3] - 1.0);
                let position = runtime.state.canvas_subagent_scroll.position();
                assert!(position.max[1] > 48.0);
                assert!((position.offset[1] - position.max[1]).abs() < 1.0);
                assert!(
                    runtime
                        .state
                        .canvas_subagent_scroll
                        .overflow_opacity()
                        .get()
                        > 0.99
                );
                let (x, y) = runtime.find("subagent-transcript-scroll-up").unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                for _ in 0..8 {
                    runtime.frame(0.05);
                }
                assert!(
                    runtime.state.canvas_subagent_scroll.offset_y() < position.offset[1] - 40.0
                );
                assert_eq!(runtime.presented("subagent-canvas-tab-bar").unwrap().0, tab);
                runtime.update(|state, _| {
                    if live {
                        state.session_live_events[0].text = "Example live result.".into();
                    } else {
                        state
                            .canvas_subagent
                            .as_mut()
                            .unwrap()
                            .detail
                            .as_mut()
                            .unwrap()
                            .result = "Example saved result.".into();
                    }
                });
                for _ in 0..8 {
                    runtime.frame(0.05);
                }
                assert!(runtime.state.canvas_subagent_scroll.position().max[1] <= 1.0);
                assert_eq!(
                    runtime
                        .state
                        .canvas_subagent_scroll
                        .overflow_opacity()
                        .get(),
                    0.0
                );
            }
        }
    }

    #[test]
    fn restarted_coordinator_discards_old_detail_and_fences_pending_pages() {
        let mut view = SubagentCanvas {
            session_id: "session-example".into(),
            summary: SessionSubagentSummary {
                id: "coordinator-example".into(),
                status: "completed".into(),
                completed_at_ms: 10,
                ..Default::default()
            },
            detail: Some(SessionSubagentDetail::default()),
            loading: true,
            error: "Old page error".into(),
            generation: 5,
        };
        let mut current = view.summary.clone();
        current.status = "active".into();
        current.completed_at_ms = 0;
        view.update_summary(&current);
        assert!(view.detail.is_none() && !view.loading && view.error.is_empty());
        assert_eq!(view.generation, 6);
        view.update_summary(&current);
        assert_eq!(view.generation, 6);
    }
}
