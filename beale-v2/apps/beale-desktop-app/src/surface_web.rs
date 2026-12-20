//! Surface-only overview and recursive parent web.
use super::*;
use crate::workspace_surface_layout::{self as atlas, Focus};
use rune::{Align, InlineIcon, LineCap, ScrollSpec, Shape, Side, Span, canvas, rich};
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

const CELL_WIDTH: f32 = 360.0;
const CELL_HEIGHT: f32 = 280.0;
const WEB_CENTER_Y: f32 = 170.0;
const CONTENT_TOP_PADDING: f32 = 124.0;
const CONTENT_BOTTOM_PADDING: f32 = 72.0;
const SCROLL_KEY: &str = "workspace-surface-network-scroll";

struct GraphLayout {
    columns: usize,
    content_height: f32,
    offset: [f32; 2],
}

impl GraphLayout {
    fn new(count: usize, viewport: [f32; 2]) -> Self {
        let columns = ((viewport[0] / CELL_WIDTH).floor() as usize)
            .max(1)
            .min(count.max(1));
        let rows = count.div_ceil(columns);
        let world_width = columns as f32 * CELL_WIDTH;
        let world_height = rows as f32 * CELL_HEIGHT;
        let available_height =
            (viewport[1] - CONTENT_TOP_PADDING - CONTENT_BOTTOM_PADDING).max(120.0);
        Self {
            columns,
            content_height: CONTENT_TOP_PADDING
                + world_height.max(available_height)
                + CONTENT_BOTTOM_PADDING,
            offset: [
                (viewport[0] - world_width).max(0.0) / 2.0,
                CONTENT_TOP_PADDING + (available_height - world_height).max(0.0) / 2.0,
            ],
        }
    }
}

fn detail(surface: &WorkspaceSurface) -> String {
    let Some(definition) = surface.definition.as_ref() else {
        return surface.id.clone();
    };
    let locator = definition
        .locator
        .as_ref()
        .map_or("", |value| value.value.as_str());
    format!(
        "{} · {} · {}\n{}\n{}",
        definition.name, surface.id, definition.type_id, locator, definition.description
    )
}

fn node_hover_card(state: &State, theme: ThemeStyle<'_>, index: usize) -> El {
    let surface = &state.workspace_surface_edits[index];
    let (agents, subagents) = state
        .surface_activity
        .count(state.workspace_id, &surface.id);
    let font = ui_font(12.0, 400.0);
    let font = font.lh(font.size * 1.5);
    let mut card = col()
        .key("workspace-surface-node-hover-card")
        .inert()
        .w(300.0)
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .radius(8.0)
        .continuous_corners()
        .fill(crate::content_surface_background(&state.appearance))
        .border(1.0, theme.color("#3a3a3a"));
    for (row, line) in detail(surface)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
    {
        card = card.child(
            text(line.to_owned())
                .key(format!("workspace-surface-node-hover-detail-{row}"))
                .w_full()
                .wrap()
                .font(font)
                .color(theme.color("#eeeeee")),
        );
    }
    card.child(
        text(format!("{agents} active agents; {subagents} subagents"))
            .key("workspace-surface-node-hover-activity")
            .w_full()
            .wrap()
            .font(font)
            .color(theme.color("#888888")),
    )
    .anchored_fit(
        format!("workspace-surface-web-node-{index}"),
        Side::Bottom,
        Align::Start,
        6.0,
    )
}

fn hexagon_vertices(size: f32) -> [[f32; 2]; 6] {
    let center = size / 2.0;
    let side = size * 10.392 / 24.0;
    [
        [center, 0.0],
        [center + side, size / 4.0],
        [center + side, size * 3.0 / 4.0],
        [center, size],
        [center - side, size * 3.0 / 4.0],
        [center - side, size / 4.0],
    ]
}

fn hexagon_edge_point(vertices: &[[f32; 2]; 6], position: f32) -> [f32; 2] {
    let position = position.rem_euclid(6.0);
    let edge = position.floor() as usize;
    let fraction = position.fract();
    let from = vertices[edge];
    let to = vertices[(edge + 1) % 6];
    [
        from[0] + (to[0] - from[0]) * fraction,
        from[1] + (to[1] - from[1]) * fraction,
    ]
}

fn activity_edge(size: f32, phase: f32, track: Color, highlight: Color) -> Shape {
    let vertices = hexagon_vertices(size);
    let start = phase * 6.0;
    let glint = (0..=8)
        .map(|step| hexagon_edge_point(&vertices, start + step as f32 * 0.1))
        .collect::<Vec<_>>();
    Shape::new()
        .stroke_with(vertices.to_vec(), true, 1.0, LineCap::Butt, track)
        .stroke(glint, 1.8, highlight)
}

fn marker(
    state: &State,
    theme: ThemeStyle<'_>,
    index: usize,
    center: [f32; 2],
    is_center: bool,
) -> El {
    let surface = &state.workspace_surface_edits[index];
    let marker_size = if is_center { 18.0 } else { 14.0 };
    let excluded = atlas::out_of_scope(surface);
    let (agents, subagents) = state
        .surface_activity
        .count(state.workspace_id, &surface.id);
    let blue = theme.color(if matches!(theme.name(), "Light" | "Cream") {
        "#2563eb"
    } else {
        "#78b4f0"
    });
    let dot_color = if agents > 0 {
        blue
    } else if excluded {
        theme.color("#e07676")
    } else {
        theme.color("#969696")
    };
    let mut marker = el()
        .key(format!("workspace-surface-web-node-{index}"))
        .role("button")
        .label(format!(
            "{}\n{agents} active agents; {subagents} subagents",
            detail(surface)
        ))
        .absolute(center[0] - 12.0, center[1] - 12.0)
        .size(24.0, 24.0)
        .center()
        .child(
            icon(&crate::icons::HEXAGON_FILLED, marker_size)
                .key(format!("workspace-surface-web-hexagon-{index}"))
                .color(dot_color.alpha(if agents > 0 {
                    1.0
                } else if is_center {
                    0.85
                } else if excluded {
                    0.8
                } else {
                    0.62
                })),
        )
        .on_hover_change({
            let id = surface.id.clone();
            move |state: &mut State, inside, _| {
                if inside {
                    state.workspace_surface_hovered = Some(id.clone());
                } else if state.workspace_surface_hovered.as_deref() == Some(id.as_str()) {
                    state.workspace_surface_hovered = None;
                }
            }
        })
        .hover_delays(Duration::from_millis(500), Duration::ZERO)
        .on_press_tx(move |state: &mut State, tx| {
            if let Some(source) = state.workspace_surface_connecting.take() {
                if source != index {
                    state.workspace_surface_relationship_target = Some(index);
                    state.workspace_surface_relationship_label = TextEdit::new("");
                    state.workspace_surface_relationship_type_id = TextEdit::new("");
                    state.workspace_surface_relationship_error.clear();
                    state.workspace_surface_selected = Some(source);
                }
                return;
            }
            if is_center {
                crate::surface_canvas::open(state, index);
            } else {
                state
                    .workspace_surface_explorer
                    .focus_scroll
                    .push(state.workspace_surface_graph_scroll.offset_y());
                state
                    .workspace_surface_explorer
                    .focus_path
                    .push(state.workspace_surface_edits[index].id.clone());
                tx.scroll_to_y(SCROLL_KEY, 0.0);
            }
        });
    if subagents > 0 {
        let highlight = theme.color(if matches!(theme.name(), "Light" | "Cream") {
            "#174a82"
        } else {
            "#e0f1ff"
        });
        marker = marker.child(
            canvas(activity_edge(
                marker_size,
                state.surface_hexagon_phase,
                blue.alpha(0.7),
                highlight,
            ))
            .key(format!("workspace-surface-activity-edge-{index}"))
            .absolute(12.0 - marker_size / 2.0, 12.0 - marker_size / 2.0)
            .size(marker_size, marker_size),
        );
        marker = marker.child(
            el().key(format!("workspace-surface-agent-count-{index}"))
                .label(format!("{subagents} active subagents"))
                .absolute(19.0, -12.0)
                .min_w(18.0)
                .h(16.0)
                .px(4.0)
                .center()
                .radius(8.0)
                .fill(blue)
                .child(
                    text(subagents.to_string())
                        .font(ui_font(10.0, 600.0))
                        .color(theme.color("#0d0d0d")),
                ),
        );
    }
    marker
}

fn title(state: &State, theme: ThemeStyle<'_>, index: usize, center_x: f32, top: f32) -> El {
    let surface = &state.workspace_surface_edits[index];
    let name = atlas::name(surface).to_owned();
    let kind = surface_kind(surface);
    let type_name = surface
        .definition
        .as_ref()
        .map_or("Unspecified", |d| d.type_id.as_str())
        .to_owned();
    let content = format!("{name} {}", surface.id);
    let id_start = name.len() + 1;
    let id_end = content.len();
    let heading_color = if surface_scope(surface) == SurfaceScope::OutOfScope as i32 {
        theme.color("#e07676")
    } else {
        theme.color("#eeeeee")
    };
    row()
        .absolute(center_x - 150.0, top)
        .w(300.0)
        .h(72.0)
        .center()
        .center_y()
        .child(
            row()
                .key(format!("workspace-surface-web-title-{index}"))
                .role("button")
                .label(format!("Open {name} details"))
                .help(format!("Type: {type_name}"))
                .shrink()
                .min_h(32.0)
                .px(8.0)
                .center_y()
                .on_press(move |state: &mut State| crate::surface_canvas::open(state, index))
                .child(
                    rich(
                        content,
                        vec![
                            Span::new(id_start, id_end)
                                .weight(400.0)
                                .size(12.0)
                                .color(theme.color("#888888")),
                        ],
                    )
                    .inline_icon(0, InlineIcon::glyph(surface_icon(kind)).size(17.0).gap(6.0))
                    .max_w(270.0)
                    .shrink()
                    .max_lines(3)
                    .wrap_anywhere()
                    .align(Align::Center)
                    .font(ui_font(14.0, 550.0))
                    .color(heading_color),
                ),
        )
}

fn button(label: &str, theme: ThemeStyle<'_>) -> El {
    form_button(label, theme)
        .fill(theme.color("#0d0d0d"))
        .border(1.0, theme.color("#2a2a2a").alpha(0.65))
}

pub(super) fn render(
    state: &State,
    theme: ThemeStyle<'_>,
    width: f32,
    height: f32,
    header: El,
) -> El {
    let surfaces = &state.workspace_surface_edits;
    let explorer = &state.workspace_surface_explorer;
    let topology = state.workspace_surface_topology.get(surfaces);
    let analysis = &topology.analysis;
    let matches = if explorer.focus_path.is_empty() {
        analysis.matching(
            surfaces,
            state.workspace_surface_focus,
            &state.workspace_surface_query.text,
            explorer,
        )
    } else {
        (0..surfaces.len())
            .filter(|&index| explorer.show_out_of_scope || !atlas::out_of_scope(&surfaces[index]))
            .collect()
    };
    let matching: HashSet<_> = matches.iter().copied().collect();
    let hierarchy = &topology.hierarchy;
    let mut branches = matching.clone();
    for &index in &matching {
        let mut ancestor = hierarchy.parent[index];
        while let Some(parent) = ancestor {
            if !explorer.show_out_of_scope && atlas::out_of_scope(&surfaces[parent]) {
                break;
            }
            if !branches.insert(parent) {
                break;
            }
            ancestor = hierarchy.parent[parent];
        }
    }
    let focused = explorer
        .focus_path
        .last()
        .and_then(|id| analysis.indices.get(id))
        .copied()
        .filter(|index| matching.contains(index));
    let roots: Vec<_> = if let Some(index) = focused {
        vec![index]
    } else {
        (0..surfaces.len())
            .filter(|index| {
                branches.contains(index)
                    && hierarchy.parent[*index].is_none_or(|parent| !branches.contains(&parent))
            })
            .collect()
    };
    let viewport = [width, height];
    let layout = GraphLayout::new(roots.len(), viewport);
    let mut points = BTreeMap::new();
    let mut titles = Vec::new();
    for (slot, &root) in roots.iter().enumerate() {
        let column = slot % layout.columns;
        let row = slot / layout.columns;
        let cx = (column as f32 + 0.5) * CELL_WIDTH + layout.offset[0];
        let cy = row as f32 * CELL_HEIGHT + WEB_CENTER_Y + layout.offset[1];
        titles.push(title(state, theme, root, cx, cy - 132.0));
        points.insert(root, [cx, cy]);
        let children: Vec<_> = hierarchy.children[root]
            .iter()
            .copied()
            .filter(|index| branches.contains(index))
            .collect();
        for (position, child) in children.iter().enumerate() {
            let angle = (position as f32 * 2.399_963_1) - std::f32::consts::FRAC_PI_2;
            let ring = (position / 8) as f32;
            let radius = (55.0 + 28.0 * ring).min(95.0);
            points.insert(
                *child,
                [cx + radius * angle.cos(), cy + radius * angle.sin()],
            );
        }
    }
    let mut lines = Shape::new();
    let mut line_tips = Vec::new();
    for (&source, &from) in &points {
        for (number, relationship) in surfaces[source].relationships.iter().enumerate() {
            let Some(&target) = analysis.indices.get(&relationship.target_id) else {
                continue;
            };
            let Some(&to) = points.get(&target) else {
                continue;
            };
            if source == target {
                continue;
            }
            let color = theme
                .color("#969696")
                .alpha(if relationship.type_id == "contains" {
                    0.32
                } else {
                    0.45
                });
            lines = lines.line(from, to, 1.0, LineCap::Round, color);
            let tooltip = format!(
                "{} → {}\n{} · {}\n{} evidence references",
                atlas::name(&surfaces[source]),
                atlas::name(&surfaces[target]),
                relationship.type_id,
                relationship.label,
                relationship.evidence_refs.len()
            );
            for sample in 2..=8 {
                let t = sample as f32 / 10.0;
                let x = from[0] + (to[0] - from[0]) * t;
                let y = from[1] + (to[1] - from[1]) * t;
                line_tips.push(
                    el().key(format!(
                        "workspace-surface-web-link-{source}-{target}-{number}-{sample}"
                    ))
                    .role("img")
                    .label(tooltip.clone())
                    .help(tooltip.clone())
                    .absolute(x - 6.0, y - 6.0)
                    .size(12.0, 12.0),
                );
            }
        }
    }
    let mut stage = el()
        .key("workspace-surface-network-content")
        .size(viewport[0], layout.content_height)
        .child(
            el().key("workspace-surface-background-full")
                .absolute(0.0, 0.0)
                .size(viewport[0], layout.content_height)
                .on_press(|state: &mut State| state.workspace_surface_connecting = None),
        )
        .child(
            canvas(lines)
                .absolute(0.0, 0.0)
                .size(viewport[0], layout.content_height),
        );
    for item in line_tips {
        stage = stage.child(item);
    }
    for (&index, &center) in &points {
        stage = stage.child(marker(state, theme, index, center, roots.contains(&index)));
    }
    for item in titles {
        stage = stage.child(item);
    }
    let scroll_watch = state.workspace_surface_graph_scroll.clone();
    let scroll_bar = scroll_watch.clone();
    let graph = el()
        .key("workspace-surface-network")
        .absolute(0.0, 0.0)
        .size(viewport[0], viewport[1])
        .clip_rounded(0.0)
        .child(
            col()
                .key(SCROLL_KEY)
                .absolute(0.0, 0.0)
                .size(viewport[0], viewport[1])
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| {
                    state.workspace_surface_graph_scroll.wheel(event, tx)
                })
                .child(stage),
        )
        .child(scroll_bar.bar(theme));
    let mut page_el = el()
        .key("workspace-view-page")
        .size(width, height)
        .child(graph)
        .child(header.absolute(24.0, 25.0).w((width - 48.0).max(1.0)));
    if focused.is_some() {
        page_el = page_el.child(
            row()
                .absolute(24.0, 89.0)
                .gap(8.0)
                .child(
                    button("‹ Back", theme)
                        .key("workspace-surface-web-back")
                        .on_press_tx(|state: &mut State, tx| {
                            if state.workspace_surface_explorer.focus_path.len() == 1
                                && state.workspace_surface_explorer.return_to.is_some()
                            {
                                super::surface_graph::back_to_surfaces(state);
                            } else {
                                state.workspace_surface_explorer.focus_path.pop();
                                let scroll = state
                                    .workspace_surface_explorer
                                    .focus_scroll
                                    .pop()
                                    .unwrap_or(0.0);
                                tx.scroll_to_y(SCROLL_KEY, scroll);
                            }
                        }),
                )
                .child(
                    button(
                        &format!("All {}", state.workspace_mode().map_items_label()),
                        theme,
                    )
                    .key("workspace-surface-web-all")
                    .on_press_tx(|state: &mut State, tx| {
                        if state.workspace_surface_explorer.return_to.is_some() {
                            super::surface_graph::back_to_surfaces(state);
                        } else {
                            state.workspace_surface_explorer.focus_path.clear();
                            let scroll = state
                                .workspace_surface_explorer
                                .focus_scroll
                                .first()
                                .copied()
                                .unwrap_or(0.0);
                            state.workspace_surface_explorer.focus_scroll.clear();
                            tx.scroll_to_y(SCROLL_KEY, scroll);
                        }
                    }),
                ),
        );
    }
    if roots.is_empty() {
        page_el = page_el.child(
            text(if surfaces.is_empty() {
                "Add an item to start the map"
            } else {
                "No items match the filter"
            })
            .absolute(24.0, 145.0)
            .color(theme.color("#999999")),
        );
        if !surfaces.is_empty() {
            page_el = page_el.child(
                button("Clear filters", theme)
                    .key("workspace-surface-clear-filters")
                    .absolute(24.0, 175.0)
                    .on_press_tx(|state: &mut State, tx| {
                        state.workspace_surface_focus = Focus::All;
                        state.workspace_surface_query.clear();
                        state.workspace_surface_explorer.focus_path.clear();
                        state.workspace_surface_explorer.focus_scroll.clear();
                        tx.scroll_to_y(SCROLL_KEY, 0.0);
                    }),
            );
        }
    }
    let mut footer = row()
        .key("workspace-surface-actions")
        .absolute(24.0, height - 56.0)
        .w((width - 48.0).max(1.0))
        .h(32.0)
        .center_y()
        .gap(6.0);
    footer = footer.child(el().grow(1.0));
    let dirty = state
        .workspace_details
        .as_ref()
        .is_some_and(|details| surfaces.as_slice() != details.surfaces.as_slice());
    let saving = state.workspace_save_busy == Some(WorkspaceTab::Surfaces);
    if dirty || saving {
        let save = button(if saving { "Saving…" } else { "Save Changes" }, theme).key(if saving {
            "saved-workspace-save-disabled"
        } else {
            "saved-workspace-save"
        });
        footer = footer.child(if dirty && !saving && !state.workspace_details_loading {
            save.on_press(|state: &mut State| {
                crate::start_workspace_save(state, WorkspaceTab::Surfaces)
            })
        } else {
            save
        });
    }
    footer = footer
        .child(
            text(format!(
                "{} / {} {}",
                matches.len(),
                surfaces.len(),
                state.workspace_mode().map_items_label()
            ))
            .key("workspace-surface-match-count")
            .font(ui_font(12.0, 550.0))
            .color(theme.color("#b8b8b8")),
        )
        .child(
            el().key("workspace-surface-filter-control")
                .role("button")
                .label(format!(
                    "Filter {}",
                    state.workspace_mode().map_items_label()
                ))
                .help(format!(
                    "Filter {}",
                    state.workspace_mode().map_items_label()
                ))
                .size(30.0, 30.0)
                .center()
                .radius(8.0)
                .fill(theme.color("#0d0d0d"))
                .border(1.0, theme.color("#2a2a2a").alpha(0.65))
                .child(icon(&crate::icons::FILTER, 16.0).color(
                    if state.workspace_surface_focus != Focus::All
                        || state.workspace_surface_explorer.show_out_of_scope
                    {
                        theme.accent()
                    } else {
                        theme.color("#bdbdbd")
                    },
                ))
                .on_press(|state: &mut State| {
                    toggle_selection_menu(state, SelectionMenu::SurfaceFilter)
                }),
        );
    page_el = page_el.child(footer);
    if let Some(index) = state.workspace_surface_hovered.as_deref().and_then(|id| {
        points
            .keys()
            .copied()
            .find(|&index| surfaces[index].id == id)
    }) {
        page_el = page_el.child(node_hover_card(state, theme, index));
    }
    page_el
}

#[cfg(test)]
mod tests {
    use super::{GraphLayout, hexagon_edge_point, hexagon_vertices};

    #[test]
    fn scrolling_graph_keeps_link_and_marker_order_stable() {
        let state = crate::visual_preview::fixture("surfaces-web-overflow");
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (900.0, 650.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let scroll = runtime
            .presented("workspace-surface-network-scroll")
            .unwrap()
            .0;
        assert!(runtime.state.workspace_surface_graph_scroll.position().max[1] > 1.0);
        let order = |runtime: &rune::Runtime<crate::State>| {
            runtime
                .elements()
                .into_iter()
                .filter_map(|element| element.key)
                .filter(|key| {
                    key.starts_with("workspace-surface-web-link-")
                        || key.starts_with("workspace-surface-web-node-")
                })
                .collect::<Vec<_>>()
        };
        let expected = order(&runtime);
        assert!(
            expected
                .iter()
                .any(|key| key.starts_with("workspace-surface-web-link-"))
        );
        assert!(
            expected
                .iter()
                .any(|key| key.starts_with("workspace-surface-web-node-"))
        );
        for frame in 1..=12 {
            runtime.wheel_event(
                rune::WheelEvent::new(0.0, -120.0)
                    .at(scroll[0] + scroll[2] / 2.0, scroll[1] + scroll[3] / 2.0),
            );
            runtime.frame(frame as f64 / 60.0);
            assert_eq!(order(&runtime), expected);
        }
        assert!(
            runtime
                .state
                .workspace_surface_graph_scroll
                .position()
                .offset[1]
                > 0.0
        );
    }

    #[test]
    fn node_hover_card_spaces_detail_rows_and_clears_on_leave() {
        let state = crate::visual_preview::fixture("surfaces-web");
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (1200.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("workspace-surface-web-node-0").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("workspace-surface-node-hover-card").is_none());
        runtime.frame(0.6);
        assert!(runtime.find("workspace-surface-node-hover-card").is_some());
        assert!(
            runtime
                .find("workspace-surface-node-hover-detail-0")
                .is_some()
        );
        assert!(
            runtime
                .find("workspace-surface-node-hover-activity")
                .is_some()
        );
        runtime.pointer_move(2.0, 2.0);
        runtime.frame(0.7);
        assert!(runtime.find("workspace-surface-node-hover-card").is_none());
    }

    #[test]
    fn activity_glint_stays_on_hexagon_edges_and_wraps() {
        let vertices = hexagon_vertices(18.0);
        for (edge, vertex) in vertices.into_iter().enumerate() {
            assert_eq!(hexagon_edge_point(&vertices, edge as f32), vertex);
        }
        assert_eq!(hexagon_edge_point(&vertices, 6.0), vertices[0]);
        assert_ne!(
            hexagon_edge_point(&vertices, 0.35),
            hexagon_edge_point(&vertices, 3.35)
        );
    }

    #[test]
    fn activity_edge_advances_only_while_subagents_are_active() {
        use super::*;
        use beale_contracts::v1::{SurfaceActivity, WorkspaceSurfaceActivity, WorkspaceSurfaces};
        let mut state = crate::visual_preview::fixture("surfaces-web");
        assert!(crate::workspace_view::graph_open(&state));
        let id = state.workspace_id.unwrap();
        let surfaces = state.workspace_surface_edits.clone();
        state.workspace_surfaces_revision = 1;
        state.workspace_details.as_mut().unwrap().surfaces = surfaces.clone();
        crate::surface_activity::apply(
            &mut state,
            id,
            WorkspaceSurfaceActivity {
                revision: 1,
                workspace_id: id.to_string(),
                surfaces: Some(WorkspaceSurfaces {
                    surfaces,
                    revision: 1,
                }),
                activity: vec![SurfaceActivity {
                    surface_id: "S1".into(),
                    active_agents: 1,
                    active_subagents: 1,
                }],
            },
        )
        .unwrap();
        let mut runtime = rune::Runtime::new(
            state,
            |_, _| el().w_full().h_full(),
            (300.0, 200.0),
            rune::Env::new(true, 1.0),
        );
        runtime.poll = Some(crate::poll_surface_hexagons);
        runtime.frame(0.0);
        let initial = runtime.state.surface_hexagon_phase;
        runtime.frame(1.0);
        let advanced = runtime.state.surface_hexagon_phase;
        assert_ne!(initial, advanced);
        runtime.update(|state, _| {
            state.surface_activity = crate::surface_activity::Cache::default();
        });
        runtime.frame(1.0);
        assert_eq!(runtime.state.surface_hexagon_phase, advanced);
    }

    #[test]
    fn active_subagent_badge_is_above_and_right_of_the_hexagon() {
        use super::*;
        use beale_contracts::v1::{SurfaceActivity, WorkspaceSurfaceActivity, WorkspaceSurfaces};
        let id = uuid::Uuid::new_v4();
        let mut state = State {
            workspace_id: Some(id),
            workspace_surface_edits: vec![WorkspaceSurface {
                id: "S1".into(),
                ..Default::default()
            }],
            ..State::default()
        };
        let surfaces = state.workspace_surface_edits.clone();
        crate::surface_activity::apply(
            &mut state,
            id,
            WorkspaceSurfaceActivity {
                revision: 1,
                workspace_id: id.to_string(),
                surfaces: Some(WorkspaceSurfaces {
                    surfaces,
                    revision: 1,
                }),
                activity: vec![SurfaceActivity {
                    surface_id: "S1".into(),
                    active_agents: 3,
                    active_subagents: 2,
                }],
            },
        )
        .unwrap();
        let mut runtime = rune::Runtime::new(
            state,
            |state: &State, _: &mut rune::Cx<State>| {
                el().w_full().h_full().child(marker(
                    state,
                    state.appearance.style(),
                    0,
                    [100.0, 100.0],
                    false,
                ))
            },
            (300.0, 200.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (hexagon, _) = runtime
            .presented("workspace-surface-web-hexagon-0")
            .unwrap();
        assert!(runtime.find("workspace-surface-activity-edge-0").is_some());
        let (badge, _) = runtime
            .presented("workspace-surface-agent-count-0")
            .unwrap();
        assert!(
            badge[0] > hexagon[0] + hexagon[2] / 2.0,
            "hexagon {hexagon:?}; badge {badge:?}"
        );
        assert!(badge[1] + badge[3] <= hexagon[1]);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("2"))
        );
        runtime
            .update(|state, _| state.surface_activity = crate::surface_activity::Cache::default());
        runtime.frame(1.0);
        assert!(runtime.find("workspace-surface-agent-count-0").is_none());
        assert!(runtime.find("workspace-surface-activity-edge-0").is_none());
    }
    #[test]
    fn columns_fit_the_content_width_without_a_fixed_cap() {
        for (width, expected) in [
            (359.0, 1),
            (360.0, 1),
            (719.0, 1),
            (720.0, 2),
            (1439.0, 3),
            (1440.0, 4),
            (2880.0, 8),
        ] {
            let layout = GraphLayout::new(8, [width, 600.0]);
            assert_eq!(layout.columns, expected, "width {width}");
        }
        assert_eq!(GraphLayout::new(2, [2880.0, 600.0]).columns, 2);
    }
}
