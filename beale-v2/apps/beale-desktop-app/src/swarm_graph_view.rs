use super::*;
use beale_contracts::swarm::execution::LineageAgent;

pub(crate) fn agents(state: &State) -> Vec<LineageAgent> {
    let mut agents = BTreeMap::new();
    if let Some(snapshot) = current_execution(state) {
        for agent in &snapshot.lineage {
            agents.insert(agent.id.clone(), agent.clone());
        }
        for (agent, status) in snapshot
            .servers
            .iter()
            .flat_map(|server| &server.resources)
            .flat_map(|resource| &resource.agents)
            .map(|agent| (agent, "running"))
            .chain(
                snapshot
                    .completed
                    .iter()
                    .map(|item| (&item.agent, "completed")),
            )
        {
            agents
                .entry(agent.id.clone())
                .or_insert_with(|| LineageAgent {
                    id: agent.id.clone(),
                    parent_agent_id: None,
                    role: agent.role.clone(),
                    status: status.into(),
                });
        }
    }
    for agent in crate::session_sidenav::subagent_entries(
        state.active_session.as_ref(),
        &state.session_live_events,
    ) {
        if agent.role == "main" && !agents.contains_key(&agent.id) {
            continue;
        }
        let status = match agent.status.as_str() {
            "active" => "running",
            "stopping" => "uncertain",
            value => value,
        };
        agents
            .entry(agent.id.clone())
            .or_insert_with(|| LineageAgent {
                id: agent.id,
                parent_agent_id: None,
                role: agent.role,
                status: status.into(),
            });
    }
    if !agents.values().any(|agent| agent.role == "main") && state.active_session.is_some() {
        agents.insert(
            "main-1".into(),
            LineageAgent {
                id: "main-1".into(),
                role: "main".into(),
                parent_agent_id: None,
                status: if state.session_busy {
                    "running"
                } else {
                    "completed"
                }
                .into(),
            },
        );
    }
    agents.into_values().collect()
}

pub(crate) fn agent_name(role: &str) -> String {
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

fn active(status: &str) -> bool {
    matches!(
        status,
        "running" | "joining" | "dispatching" | "uncertain" | "active"
    )
}

pub(crate) fn open_agent(state: &mut State, id: &str) {
    let Some(agent) = agents(state).into_iter().find(|agent| agent.id == id) else {
        return;
    };
    state.session_execution_popup = None;
    state.session_execution_hovered = None;
    if agent.role == "main" {
        crate::swarm_canvas::open_main(state);
        return;
    }
    let summary = crate::session_sidenav::subagent_entries(
        state.active_session.as_ref(),
        &state.session_live_events,
    )
    .into_iter()
    .find(|summary| summary.id == id)
    .unwrap_or_else(|| beale_contracts::v1::SessionSubagentSummary {
        id: agent.id,
        role: agent.role,
        status: if active(&agent.status) {
            "active".into()
        } else {
            agent.status
        },
        ..Default::default()
    });
    state.canvas_swarm = None;
    crate::subagent_canvas::open(state, summary);
}

#[derive(Clone)]
enum Focus {
    Agent(String),
    Pair([String; 2]),
}
impl Focus {
    fn includes(&self, pair: &[String; 2]) -> bool {
        match self {
            Self::Agent(id) => pair.contains(id),
            Self::Pair(selected) => selected == pair,
        }
    }
}
fn focus(state: &State, agents: &[LineageAgent]) -> Option<Focus> {
    let known = |id: &str| agents.iter().any(|agent| agent.id == id);
    if let Some(pair) = state
        .swarm_hovered_conversation
        .as_ref()
        .filter(|pair| known(&pair[0]) && known(&pair[1]))
    {
        return Some(Focus::Pair(pair.clone()));
    }
    if let Some(id) = state.swarm_hovered_agent.as_ref().filter(|id| known(id)) {
        return Some(Focus::Agent(id.clone()));
    }
    if let Some(crate::swarm_canvas::View::Pair(pair)) = &state.canvas_swarm {
        return Some(Focus::Pair(pair.clone()));
    }
    if let Some(view) = state
        .canvas_subagent
        .as_ref()
        .filter(|view| known(&view.summary.id))
    {
        return Some(Focus::Agent(view.summary.id.clone()));
    }
    if state.canvas_swarm == Some(crate::swarm_canvas::View::Main) {
        return agents
            .iter()
            .find(|agent| agent.role == "main")
            .map(|agent| Focus::Agent(agent.id.clone()));
    }
    None
}

fn node(
    state: &State,
    node: &crate::swarm_layout::Node,
    tracing: bool,
    relevant: bool,
    dense: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let id = node.agent.id.clone();
    let color = if !active(&node.agent.status) && node.agent.status != "queued" {
        theme.color("#777777")
    } else {
        theme.color("#7ba9ef")
    };
    let name = agent_name(&node.agent.role);
    let label = format!(
        "{name} · {} · {} direct subagents",
        node.agent.status, node.direct_children
    );
    let [width, height] = node.hit_size();
    let top = (height - node.size) / 2.0;
    let hover_id = id.clone();
    let press_id = id.clone();
    let mut group = el()
        .key(format!("swarm-agent-group-{id}"))
        .absolute(
            node.center[0] - width / 2.0,
            node.center[1] - node.size / 2.0 - top,
        )
        .size(width, height)
        .role("button")
        .label(label)
        .opacity(if tracing && !relevant { 0.32 } else { 1.0 })
        .on_press(move |state: &mut State| open_agent(state, &press_id))
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.swarm_hovered_agent = Some(hover_id.clone());
                state.swarm_hovered_conversation = None;
            } else if state.swarm_hovered_agent.as_deref() == Some(hover_id.as_str()) {
                state.swarm_hovered_agent = None;
            }
        });
    if node.hub || (tracing && relevant) {
        group = group.child(
            icon(&crate::icons::HEXAGON_FILLED, node.size + 8.0)
                .absolute((width - node.size) / 2.0 - 4.0, top - 4.0)
                .color(
                    theme
                        .accent()
                        .alpha(if tracing && relevant { 0.08 } else { 0.035 }),
                )
                .occludes(false),
        );
    }
    let symbol = if dense && active(&node.agent.status) {
        &crate::icons::HEXAGON_FILLED
    } else {
        &HEXAGON_OUTLINE
    };
    let mut core = icon(symbol, node.size).color(color);
    if let Some(event) = (!dense)
        .then(|| {
            state.swarm_visual.events.iter().rev().find(|event| {
                event.agent_id == id && event.started_at.elapsed() < Duration::from_secs(2)
            })
        })
        .flatten()
    {
        core = core
            .key(format!("swarm-agent-pop-{}", event.id))
            .sequence(Sequence::new(match event.direction {
                TransferDirection::Produced => PRODUCE_POP,
                TransferDirection::Received => RECEIVE_POP,
            }));
    }
    let mut hex = el()
        .key(format!("session-execution-agent-{id}"))
        .absolute((width - node.size) / 2.0, top)
        .size(node.size, node.size)
        .center()
        .child(core);
    if active(&node.agent.status) && !dense {
        hex = hex.child(
            icon(&HEXAGON_OUTLINE, node.size)
                .absolute(0.0, 0.0)
                .color(color)
                .looping(LoopSpec::opacity(2.4, 0.0, 0.0, 0.65)),
        );
    }
    if node.direct_children > 0 && node.size >= 28.0 {
        hex = hex.child(
            el().absolute(0.0, 0.0)
                .size(node.size, node.size)
                .center()
                .child(
                    text(node.direct_children.to_string())
                        .font(ui_font(12.0, 450.0))
                        .color(color),
                ),
        );
    }
    group.child(hex)
}

struct TraceStyle {
    tracing: bool,
    relevant: bool,
    all_segments: bool,
    compact: bool,
    draw_track: bool,
}
fn connection(
    names: &str,
    conversation: &execution::Conversation,
    route: &crate::swarm_routing::Route,
    style: TraceStyle,
    theme: ThemeStyle<'_>,
    dimensions: [f32; 2],
) -> El {
    let [width, height] = dimensions;
    let bright = style.tracing && style.relevant;
    let color = if bright {
        theme.accent().alpha(0.85)
    } else {
        theme
            .color("#8c9bad")
            .alpha(if style.tracing { 0.055 } else { 0.24 })
    };
    let mut layer = el().size(0.0, 0.0);
    if style.draw_track {
        let shape = rune::Shape::new().stroke(
            route.points.clone(),
            if bright && !style.compact { 1.8 } else { 1.15 },
            color,
        );
        layer = layer.child(
            rune::canvas(shape)
                .absolute(0.0, 0.0)
                .size(width, height)
                .occludes(false),
        );
    }
    let primary = route
        .points
        .windows(2)
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            (a[1][0] - a[0][0])
                .hypot(a[1][1] - a[0][1])
                .total_cmp(&(b[1][0] - b[0][0]).hypot(b[1][1] - b[0][1]))
        })
        .map_or(0, |(index, _)| index);
    for (index, points) in route.points.windows(2).enumerate() {
        if !style.all_segments && index != primary {
            continue;
        }
        let dx = points[1][0] - points[0][0];
        let dy = points[1][1] - points[0][1];
        let length = dx.hypot(dy);
        if length < 0.1 {
            continue;
        }
        let center = [
            (points[0][0] + points[1][0]) / 2.0,
            (points[0][1] + points[1][1]) / 2.0,
        ];
        let pair = route.pair.clone();
        let hover_pair = pair.clone();
        let key = if index == primary {
            format!("swarm-conversation-{}-{}", pair[0], pair[1])
        } else {
            format!("swarm-route-{}-{}-{index}", pair[0], pair[1])
        };
        let mut hit = el()
            .key(key)
            .absolute(center[0] - length / 2.0, center[1] - 6.0)
            .size(length, 12.0)
            .rotate(dy.atan2(dx))
            .radius(6.0)
            .hover(theme.accent().alpha(0.09))
            .help(format!(
                "{names} · {} messages. Open conversation",
                conversation.message_count
            ))
            .on_press(move |state: &mut State| crate::swarm_canvas::open_pair(state, pair.clone()))
            .on_hover_change(move |state: &mut State, inside, _| {
                if inside {
                    state.swarm_hovered_conversation = Some(hover_pair.clone());
                    state.swarm_hovered_agent = None;
                } else if state.swarm_hovered_conversation.as_ref() == Some(&hover_pair) {
                    state.swarm_hovered_conversation = None;
                }
            });
        if index == primary {
            hit = hit
                .role("button")
                .label(format!("{names} · {} messages", conversation.message_count));
        }
        layer = layer.child(hit);
    }
    layer
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let agents = agents(state);
    let session = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .map_or("", |summary| summary.id.as_str());
    let snapshot = current_execution(state);
    let conversations = snapshot.map_or(&[][..], |snapshot| snapshot.conversations.as_slice());
    let viewport = [(width - 48.0).max(1.0), (height - 82.0).max(120.0)];
    let layout = state.swarm_layout.layout(
        session,
        &agents,
        conversations,
        viewport,
        state.swarm_graph_zoom,
    );
    let zoom = layout.zoom;
    let dense = zoom < 0.7 || agents.len() > 100;
    let mut stage = el()
        .key("swarm-unified-stage")
        .size((width - 48.0).max(1.0), layout.height);
    let focus = focus(state, &agents);
    let visible_conversations = conversations
        .iter()
        .filter(|conversation| {
            agents.len() <= 100
                || focus.as_ref().is_some_and(|focus| {
                    focus.includes(&[conversation.agent_a.clone(), conversation.agent_b.clone()])
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    let routes = state.swarm_routes.routes(
        &layout.nodes,
        &visible_conversations,
        (width - 48.0).max(1.0),
        layout.height,
    );
    let mut highlighted = BTreeSet::new();
    if let Some(Focus::Agent(id)) = &focus {
        highlighted.insert(id.clone());
    }
    if let Some(Focus::Pair(pair)) = &focus {
        highlighted.extend(pair.iter().cloned());
    }
    for route in routes.iter() {
        if focus
            .as_ref()
            .is_some_and(|focus| focus.includes(&route.pair))
        {
            highlighted.extend(route.pair.iter().cloned());
        }
    }
    let mut ordered = routes.iter().collect::<Vec<_>>();
    if routes.len() > 64 {
        let mut shape = rune::Shape::new();
        for route in routes.iter() {
            shape = shape.stroke(route.points.clone(), 1.15, theme.accent().alpha(0.6));
        }
        stage = stage.child(
            rune::canvas(shape)
                .key("swarm-shared-tracks")
                .absolute(0.0, 0.0)
                .size(viewport[0], layout.height)
                .occludes(false),
        );
    }
    let conversation_index = visible_conversations
        .iter()
        .map(|conversation| {
            (
                (conversation.agent_a.as_str(), conversation.agent_b.as_str()),
                conversation,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let agent_index = agents
        .iter()
        .map(|agent| (agent.id.as_str(), agent))
        .collect::<BTreeMap<_, _>>();
    ordered.sort_by_key(|route| {
        focus
            .as_ref()
            .is_some_and(|focus| focus.includes(&route.pair))
    });
    for route in ordered {
        if let Some(conversation) =
            conversation_index.get(&(route.pair[0].as_str(), route.pair[1].as_str()))
        {
            let names = route
                .pair
                .iter()
                .filter_map(|id| agent_index.get(id.as_str()))
                .map(|agent| agent_name(&agent.role))
                .collect::<Vec<_>>()
                .join(" ↔ ");
            stage = stage.child(connection(
                &names,
                conversation,
                route,
                TraceStyle {
                    tracing: focus.is_some(),
                    relevant: focus
                        .as_ref()
                        .is_some_and(|focus| focus.includes(&route.pair)),
                    all_segments: routes.len() <= 64,
                    compact: dense,
                    draw_track: routes.len() <= 64,
                },
                theme,
                [(width - 48.0).max(1.0), layout.height],
            ));
        }
    }
    for item in &layout.nodes {
        stage = stage.child(node(
            state,
            item,
            focus.is_some(),
            highlighted.contains(&item.agent.id),
            dense,
            theme,
        ));
    }
    {
        let detail_ids = if let Some(id) = &state.swarm_hovered_agent {
            vec![id.as_str()]
        } else if let Some(pair) = &state.swarm_hovered_conversation {
            pair.iter().map(String::as_str).collect()
        } else {
            Vec::new()
        };
        let detail_nodes = detail_ids
            .iter()
            .filter_map(|id| layout.nodes.iter().find(|node| node.agent.id == *id))
            .collect::<Vec<_>>();
        let card_x = detail_nodes.iter().map(|node| node.center[0]).sum::<f32>()
            / detail_nodes.len().max(1) as f32;
        let card_top = (detail_nodes
            .iter()
            .map(|node| node.center[1] - node.size / 2.0)
            .fold(layout.height, f32::min)
            - 64.0 * detail_nodes.len() as f32)
            .max(0.0);
        for (index, node) in detail_nodes.into_iter().enumerate() {
            let id = &node.agent.id;
            let card_width = 180.0_f32.min(viewport[0]);
            stage = stage.child(
                col()
                    .key(format!("swarm-agent-detail-{id}"))
                    .absolute(
                        (card_x - card_width / 2.0).clamp(0.0, (viewport[0] - card_width).max(0.0)),
                        card_top + index as f32 * 64.0,
                    )
                    .w(card_width)
                    .px(10.0)
                    .py(7.0)
                    .gap(3.0)
                    .radius(8.0)
                    .fill(theme.content_surface_background())
                    .border(1.0, theme.color("#3a3a3a"))
                    .occludes(false)
                    .child(
                        text(agent_name(&node.agent.role))
                            .wrap_anywhere()
                            .max_lines(2)
                            .font(ui_font(12.0, 400.0))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(
                        text(format!(
                            "{} · {} direct subagents",
                            node.agent.status, node.direct_children
                        ))
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#969696")),
                    ),
            );
        }
    }
    if agents.is_empty() {
        stage = stage.child(
            text("Agents and their conversations will appear here.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    let count = snapshot.map_or(0, |snapshot| snapshot.conversations.len());
    let mut title = col()
        .min_w(0.0)
        .gap(4.0)
        .child(
            text("Swarm")
                .font(view_title_font())
                .color(theme.color("#eeeeee")),
        )
        .child(
            text(format!(
                "{} agents · {} active · {count} {}",
                agents.len(),
                agents.iter().filter(|agent| active(&agent.status)).count(),
                if count == 1 {
                    "conversation"
                } else {
                    "conversations"
                }
            ))
            .key("swarm-agent-counts")
            .min_w(0.0)
            .fade_truncate()
            .font(ui_font(12.0, 400.0))
            .color(theme.color("#969696")),
        );
    if snapshot.is_some_and(|snapshot| snapshot.conversations_truncated) {
        title = title.child(
            text("Recent conversations shown")
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    let mut header = row()
        .key("session-swarm-header")
        .w_full()
        .h(82.0)
        .px(24.0)
        .center_y()
        .gap(6.0)
        .child(title.grow(1.0));
    for (channel, label) in [
        (MessageChannel::Workspace, "Workspace"),
        (MessageChannel::Session, "Broadcasts"),
        (MessageChannel::Shout, "Shouts"),
    ] {
        header = header.child(
            row()
                .key(format!("session-swarm-channel-{}", channel.key()))
                .role("button")
                .label(format!("Open {label} board"))
                .help(format!("Open {label} board"))
                .h(32.0)
                .px(9.0)
                .center_y()
                .radius(10.0)
                .border(1.0, theme.color("#3a3a3a"))
                .hover(theme.color("#303030"))
                .on_press(move |state: &mut State| crate::swarm_canvas::open_board(state, channel))
                .child(if width < 600.0 {
                    icon(
                        match channel {
                            MessageChannel::Workspace => &crate::icons::FOLDER_OPEN,
                            MessageChannel::Session => &crate::icons::CHAT_BUBBLE,
                            MessageChannel::Shout => &crate::icons::SWARM,
                        },
                        14.0,
                    )
                    .color(theme.color("#bdbdbd"))
                } else {
                    text(label)
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#bdbdbd"))
                }),
        );
    }
    let mut zoom_controls = row()
        .key("swarm-zoom-controls")
        .pin(Some(24.0), None, None, Some(24.0))
        .size(164.0, 38.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .radius(12.0)
        .fill(theme.content_surface_background())
        .border(1.0, theme.color("#2a2a2a"));
    for (key, label, factor) in [
        ("swarm-zoom-out", "−", 1.0 / 1.2),
        ("swarm-zoom-in", "+", 1.2),
    ] {
        zoom_controls = zoom_controls.child(
            el().key(key)
                .role("button")
                .label(if factor < 1.0 { "Zoom out" } else { "Zoom in" })
                .size(28.0, 28.0)
                .center()
                .radius(8.0)
                .hover(theme.color("#303030"))
                .on_press(move |state: &mut State| {
                    state.swarm_graph_zoom = Some(
                        (zoom * factor)
                            .clamp(crate::swarm_layout::MIN_ZOOM, crate::swarm_layout::MAX_ZOOM),
                    )
                })
                .child(
                    text(label)
                        .font(ui_font(16.0, 400.0))
                        .color(theme.color("#bdbdbd")),
                ),
        );
    }
    zoom_controls = zoom_controls.child(
        el().key("swarm-zoom-auto")
            .role("button")
            .label("Automatically fit the swarm")
            .help("Fit agents to the available space as the swarm grows")
            .h(26.0)
            .px(8.0)
            .center()
            .radius(7.0)
            .fill(if state.swarm_graph_zoom.is_none() {
                theme.accent().alpha(0.08)
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(theme.color("#303030"))
            .on_press(|state: &mut State| state.swarm_graph_zoom = None)
            .child(text("Auto").font(ui_font(12.0, 400.0)).color(theme.color(
                if state.swarm_graph_zoom.is_none() {
                    "#eeeeee"
                } else {
                    "#969696"
                },
            ))),
    );
    zoom_controls = zoom_controls.child(
        text(format!("{}%", (zoom * 100.0).round() as u32))
            .key("swarm-zoom-percent")
            .w(40.0)
            .align(rune::Align::Center)
            .font(ui_font(12.0, 400.0))
            .color(theme.color("#969696")),
    );
    let watch = state.swarm_graph_scroll.clone();
    col()
        .key("session-swarm-graph")
        .size(width, height)
        .child(header)
        .child(
            el().key("swarm-graph-viewport")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(
                    col()
                        .key(SCROLL_KEY)
                        .w_full()
                        .h_full()
                        .px(24.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .scroll_edge_fade(16.0)
                        .on_scroll_offset(move |position| watch.watch_scroll(position))
                        .on_wheel(|state: &mut State, event, tx| {
                            state.swarm_graph_scroll.wheel(event, tx)
                        })
                        .child(stage),
                )
                .child(state.swarm_graph_scroll.bar(theme))
                .child(zoom_controls),
        )
}
