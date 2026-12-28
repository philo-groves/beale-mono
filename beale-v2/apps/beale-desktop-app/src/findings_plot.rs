//! Exact finding coordinates: missing ratings never become zero-valued observations.
use super::*;
use crate::design::FadeText;
use rune::{Align, LineCap, Shape, Side, canvas};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) fn scores(record: &Summary) -> Option<(u8, u8)> {
    let impact = record.impact_score.filter(|score| *score <= 100)?;
    let reachability = record.reachability_score.filter(|score| *score <= 100)?;
    Some((impact, reachability))
}

fn close_selection(state: &mut State) {
    state.workspace_findings.plot_selection = None;
}

pub(super) fn selection_dialog(state: &State, theme: ThemeStyle<'_>) -> Option<[El; 2]> {
    let board = &state.workspace_findings;
    let pair = board.plot_selection?;
    let records: Vec<_> = board
        .records
        .iter()
        .filter(|record| board.plot_record_visible(record) && scores(record) == Some(pair))
        .collect();
    if records.len() < 2 {
        return None;
    }
    let mut list = col().w_full();
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            list = list.child(finding_separator(&record.id, theme));
        }
        list = list.child(finding_row(record, theme));
    }
    let body = col()
        .w_full()
        .max_h(560.0)
        .min_h(0.0)
        .gap(12.0)
        .child(
            text(format!(
                "Impact {}/100 · Reachability {}/100",
                pair.0, pair.1
            ))
            .font(ui_font(13.0, 500.0))
            .color(theme.color("#a4a4a4")),
        )
        .child(list);
    let actions = row().w_full().child(el().grow(1.0)).child(
        crate::modal_dialog::footer_button("Close", theme)
            .key("findings-plot-selection-close")
            .on_press(close_selection),
    );
    Some(crate::modal_dialog::render(
        crate::modal_dialog::DialogSpec {
            key: "findings-plot-selection-dialog",
            title: "Findings at this point",
            width: 640.0,
            focus_return: "workspace-tab-findings",
        },
        body,
        actions,
        theme,
        close_selection,
    ))
}

fn coordinate(impact: u8, reachability: u8, bounds: [f32; 4]) -> [f32; 2] {
    [
        bounds[0] + bounds[2] * f32::from(reachability) / 100.0,
        bounds[1] + bounds[3] * (1.0 - f32::from(impact) / 100.0),
    ]
}

fn status_color(status: Status, theme: ThemeStyle<'_>) -> rune::Color {
    theme.color(
        std::iter::once(REJECTED_LANE)
            .chain(LANES)
            .find(|lane| lane.0 == status)
            .map_or("#999999", |lane| lane.2),
    )
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] + 4.0
        && a[0] + a[2] + 4.0 > b[0]
        && a[1] < b[1] + b[3] + 4.0
        && a[1] + a[3] + 4.0 > b[1]
}

pub(super) fn render(state: &State, theme: ThemeStyle<'_>, width: f32, height: f32) -> El {
    let board = &state.workspace_findings;
    let mut groups: BTreeMap<(u8, u8), Vec<&Summary>> = BTreeMap::new();
    let mut unrated = Vec::new();
    for record in board
        .records
        .iter()
        .filter(|record| board.plot_record_visible(record))
    {
        if let Some(pair) = scores(record) {
            groups.entry(pair).or_default().push(record);
        } else {
            unrated.push(record);
        }
    }
    let graph_width = (width - 88.0).max(80.0);
    let mut legend_rows = 1;
    let mut legend_row_width = 0.0;
    let legend_stages: Vec<_> = std::iter::once(REJECTED_LANE)
        .filter(|_| board.show_rejected)
        .chain(LANES)
        .collect();
    for &(status, label, _) in &legend_stages {
        let count = board
            .records
            .iter()
            .filter(|record| {
                record.status == status
                    && board.severity.matches(record)
                    && scores(record).is_some()
            })
            .count();
        let item_width = 43.0
            + rune::text::measure(label, &[], ui_font(11.0, 500.0), None).0
            + rune::text::measure(&count.to_string(), &[], ui_font(10.0, 500.0), None).0;
        let next_width =
            legend_row_width + if legend_row_width > 0.0 { 8.0 } else { 0.0 } + item_width;
        if legend_row_width > 0.0 && next_width > width {
            legend_rows += 1;
            legend_row_width = item_width;
        } else {
            legend_row_width = next_width;
        }
    }
    // Plot chrome: 66px above the graph, 85px below, then a 12px gap and wrapped legend.
    // A collapsed unrated section adds another 12px gap and 44px row.
    let unrated_height = if unrated.is_empty() { 0.0 } else { 56.0 };
    let graph_height =
        (height - 195.0 - (legend_rows - 1) as f32 * 40.0 - unrated_height).max(160.0);
    let bounds = [52.0, 66.0, graph_width, graph_height];
    let [left, top, w, h] = bounds;
    let right = left + w;
    let bottom = top + h;
    let plot_height = bottom + 85.0;
    let middle = [left + w / 2.0, top + h / 2.0];
    let reach_label = "Reach →";
    let reach_label_width = rune::text::measure(reach_label, &[], ui_font(13.0, 600.0), None).0;
    let mut graph = el()
        .key("findings-plot")
        .size(width, plot_height)
        .child(
            text("Impact ↑")
                .absolute(left, 21.0)
                .font(ui_font(13.0, 600.0))
                .color(theme.color("#dddddd")),
        )
        .child(
            text(format!(
                "{} rated",
                groups.values().map(Vec::len).sum::<usize>()
            ))
            .key("findings-plot-rated-count")
            .absolute((right - 90.0).max(left), 22.0)
            .w(90.0)
            .font(ui_font(11.0, 500.0))
            .color(theme.color("#999999")),
        );
    for (x, y, label) in [
        (left, top, "Higher impact\nLower reachability"),
        (middle[0], top, "Higher impact\nHigher reachability"),
        (left, middle[1], "Lower impact\nLower reachability"),
        (middle[0], middle[1], "Lower impact\nHigher reachability"),
    ] {
        graph = graph.child(
            text(label)
                .absolute(x + 12.0, y + 12.0)
                .w(w / 2.0 - 24.0)
                .wrap()
                .font(ui_font(10.0, 500.0))
                .color(theme.color("#888888").alpha(0.8)),
        );
    }
    let mut grid = Shape::new()
        .line(
            [middle[0], top],
            [middle[0], bottom],
            1.2,
            LineCap::Butt,
            theme.color("#555555"),
        )
        .line(
            [left, middle[1]],
            [right, middle[1]],
            1.2,
            LineCap::Butt,
            theme.color("#555555"),
        );
    for tick in [0, 25, 50, 75, 100] {
        let x = left + w * tick as f32 / 100.0;
        let y = bottom - h * tick as f32 / 100.0;
        graph = graph
            .child(
                text(tick.to_string())
                    .absolute(x - 10.0, bottom + 10.0)
                    .w(30.0)
                    .font(ui_font(10.0, 500.0))
                    .color(theme.color("#999999")),
            )
            .child(
                text(tick.to_string())
                    .absolute(18.0, y - 6.0)
                    .w(28.0)
                    .font(ui_font(10.0, 500.0))
                    .color(theme.color("#999999")),
            );
    }
    grid = grid
        .fill(
            vec![
                [middle[0], top - 5.0],
                [middle[0] - 3.5, top + 2.0],
                [middle[0] + 3.5, top + 2.0],
            ],
            theme.color("#777777"),
        )
        .fill(
            vec![
                [right + 5.0, middle[1]],
                [right - 2.0, middle[1] - 3.5],
                [right - 2.0, middle[1] + 3.5],
            ],
            theme.color("#777777"),
        );
    graph = graph
        .child(canvas(grid).absolute(0.0, 0.0).size(width, plot_height))
        .child(
            text(reach_label)
                .absolute((right - reach_label_width).max(left), bottom + 36.0)
                .font(ui_font(13.0, 600.0))
                .color(theme.color("#dddddd")),
        )
        .child(
            text("Scores · 0–100")
                .absolute(left, bottom + 38.0)
                .font(ui_font(11.0, 400.0))
                .color(theme.color("#888888")),
        );
    let mut labels = Vec::<[f32; 4]>::new();
    let positions: Vec<_> = groups
        .keys()
        .map(|&(impact, reach)| coordinate(impact, reach, bounds))
        .collect();
    let mut hover_card = None;
    for (&pair, records) in &groups {
        let (impact, reachability) = pair;
        let [x, y] = coordinate(impact, reachability, bounds);
        let count = records.len();
        let first = records[0];
        let color = if records.iter().all(|record| record.status == first.status) {
            status_color(first.status, theme)
        } else {
            theme.accent()
        };
        let label = if count == 1 {
            format!("{} · {}", first.id, first.title)
        } else {
            format!("{count} findings at this point")
        };
        let stage = if records.iter().all(|record| record.status == first.status) {
            let name = std::iter::once(REJECTED_LANE)
                .chain(LANES)
                .find(|lane| lane.0 == first.status)
                .map_or("Unknown", |lane| lane.1);
            if matches!(first.status, Status::Candidate | Status::Validated) {
                format!("{name} · draft ratings")
            } else {
                name.to_owned()
            }
        } else {
            "Mixed stages".to_owned()
        };
        let description =
            format!("{label}\nImpact {impact}/100 · Reachability {reachability}/100\n{stage}");
        let id = first.id.clone();
        let selected = board.plot_selection == Some(pair);
        let mut marker = el()
            .key(format!("finding-point-{impact}-{reachability}"))
            .role("button")
            .label(description.clone())
            .absolute(x - 13.0, y - 13.0)
            .size(26.0, 26.0)
            .center()
            .radius(13.0)
            .hover(color.alpha(0.18))
            .child(
                el().size(26.0, 26.0)
                    .center()
                    .child(
                        icon(
                            &HEXAGON_FILLED,
                            if count > 1 {
                                if selected { 24.0 } else { 21.0 }
                            } else {
                                13.0
                            },
                        )
                        .key(format!("finding-point-{impact}-{reachability}-hexagon"))
                        .color(color),
                    )
                    .child(if count > 1 {
                        el().absolute(0.0, 0.0).size(26.0, 26.0).center().child(
                            text(count.to_string())
                                .font(ui_font(10.0, 650.0))
                                .color(theme.color("#111111")),
                        )
                    } else {
                        el()
                    }),
            )
            .on_hover_change(move |state: &mut State, inside, _| {
                if inside {
                    state.workspace_findings.plot_hovered = Some(pair);
                } else if state.workspace_findings.plot_hovered == Some(pair) {
                    state.workspace_findings.plot_hovered = None;
                }
            })
            .hover_delays(Duration::from_millis(500), Duration::ZERO);
        if board.plot_hovered == Some(pair) {
            let font = ui_font(12.0, 400.0);
            let font = font.lh(font.size * 1.5);
            let mut card = col()
                .key("findings-plot-point-hover-card")
                .inert()
                .w(300.0)
                .px(10.0)
                .py(8.0)
                .gap(8.0)
                .radius(8.0)
                .continuous_corners()
                .fill(crate::content_surface_background(&state.appearance))
                .border(1.0, theme.color("#3a3a3a"));
            for (row, line) in description.lines().enumerate() {
                card = card.child(
                    text(line.to_owned())
                        .key(format!("findings-plot-point-hover-detail-{row}"))
                        .w_full()
                        .wrap()
                        .font(font)
                        .color(theme.color("#eeeeee")),
                );
            }
            hover_card = Some(card.anchored_fit(
                format!("finding-point-{impact}-{reachability}"),
                Side::Bottom,
                Align::Start,
                6.0,
            ));
        }
        marker = marker.on_press(move |state: &mut State| {
            if count == 1 {
                open_record(state, id.clone());
            } else {
                state.workspace_findings.plot_selection = Some(pair);
            }
        });
        graph = graph.child(marker);
        if count == 1 {
            let label_width =
                rune::text::measure(&first.id, &[], ui_font(10.5, 600.0), None).0 + 10.0;
            let label_height = 20.0 * state.appearance.text_size.factor();
            for [dx, dy] in [
                [15.0, -10.0],
                [-label_width - 15.0, -10.0],
                [-label_width / 2.0, 15.0],
                [15.0, -label_height - 4.0],
                [-label_width - 15.0, 4.0],
            ] {
                let rect = [x + dx, y + dy, label_width, label_height];
                if rect[0] < left
                    || rect[0] + rect[2] > right
                    || rect[1] < top
                    || rect[1] + rect[3] > bottom
                    || labels.iter().any(|other| overlaps(rect, *other))
                    || positions
                        .iter()
                        .any(|p| overlaps(rect, [p[0] - 10.0, p[1] - 10.0, 20.0, 20.0]))
                {
                    continue;
                }
                labels.push(rect);
                graph = graph.child(
                    text(first.id.clone())
                        .absolute(rect[0], rect[1])
                        .size(rect[2], rect[3])
                        .px(5.0)
                        .py(3.0)
                        .font(ui_font(10.5, 600.0))
                        .color(color),
                );
                break;
            }
        }
    }
    if let Some(card) = hover_card {
        graph = graph.child(card);
    }
    if groups.is_empty() {
        let all_hidden = std::iter::once(REJECTED_LANE)
            .chain(LANES)
            .all(|lane| !board.plot_stage_visible(lane.0));
        let (title, description) = if all_hidden {
            (
                "No stages selected",
                "Use the legend below to show findings.",
            )
        } else if !board.hidden_plot_stages.is_empty() {
            (
                "No rated findings in visible stages",
                "Show another stage or record impact and reachability scores during screening.",
            )
        } else {
            (
                "No rated findings yet",
                "Record impact and reachability scores during screening to place findings here.",
            )
        };
        graph = graph.child(
            col()
                .key("findings-plot-empty")
                .absolute(left + 16.0, middle[1] - 38.0)
                .w(w - 32.0)
                .padding(16.0)
                .gap(7.0)
                .child(
                    text(title)
                        .w_full()
                        .wrap()
                        .font(ui_font(16.0, 600.0))
                        .color(theme.color("#dddddd")),
                )
                .child(
                    text(description)
                        .w_full()
                        .wrap()
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#999999")),
                ),
        );
    }
    let mut legend = row()
        .key("findings-plot-legend")
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(8.0);
    for (status, label, color) in legend_stages {
        let visible = board.plot_stage_visible(status);
        let color = theme.color(color);
        let count = board
            .records
            .iter()
            .filter(|record| {
                record.status == status
                    && board.severity.matches(record)
                    && scores(record).is_some()
            })
            .count();
        legend = legend.child(
            row()
                .key(format!("findings-plot-stage-{}", label.to_lowercase()))
                .role("switch")
                .label(format!(
                    "{label}, {}, {count} rated findings",
                    if visible { "shown" } else { "hidden" }
                ))
                .help(format!(
                    "{} {label} findings",
                    if visible { "Hide" } else { "Show" }
                ))
                .h(32.0)
                .px(10.0)
                .gap(7.0)
                .center_y()
                .radius(8.0)
                .child(
                    icon(&HEXAGON_FILLED, 9.0)
                        .key(format!(
                            "findings-plot-stage-{}-hexagon",
                            label.to_lowercase()
                        ))
                        .color(if visible {
                            color
                        } else {
                            theme.color("#777777")
                        }),
                )
                .child(
                    text(label)
                        .font(ui_font(11.0, 500.0))
                        .color(theme.color(if visible { "#dddddd" } else { "#777777" })),
                )
                .child(
                    text(count.to_string())
                        .font(ui_font(10.0, 500.0))
                        .color(theme.color(if visible { "#dddddd" } else { "#777777" })),
                )
                .on_press(move |state: &mut State| toggle_stage(state, status)),
        );
    }
    let mut content = col().w_full().gap(12.0).child(graph).child(legend);
    if !unrated.is_empty() {
        content = content.child(
            row()
                .key("findings-unrated-toggle")
                .role("button")
                .label(format!(
                    "{} unrated findings, {}",
                    unrated.len(),
                    if board.unrated_expanded {
                        "expanded"
                    } else {
                        "collapsed"
                    }
                ))
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .gap(10.0)
                .radius(10.0)
                .fill(theme.color("#171717"))
                .hover(theme.color("#222222"))
                .child(
                    text(format!("Unrated · {}", unrated.len()))
                        .font(ui_font(13.0, 550.0))
                        .color(theme.color("#b8b8b8")),
                )
                .child(
                    text("Missing one or both scores")
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .font(ui_font(11.0, 400.0))
                        .color(theme.color("#888888")),
                )
                .child(
                    text(if board.unrated_expanded {
                        "Hide"
                    } else {
                        "Show"
                    })
                    .font(ui_font(12.0, 500.0))
                    .color(theme.accent()),
                )
                .on_press(|state: &mut State| {
                    state.workspace_findings.unrated_expanded =
                        !state.workspace_findings.unrated_expanded
                }),
        );
        if board.unrated_expanded {
            let mut list = col().key("findings-unrated-list").w_full();
            for (index, record) in unrated.into_iter().enumerate() {
                if index > 0 {
                    list = list.child(finding_separator(&record.id, theme));
                }
                list = list.child(finding_row(record, theme));
            }
            content = content.child(list);
        }
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_hover_shows_spaced_card_then_clears_on_leave() {
        let mut state = crate::visual_preview::fixture("findings");
        state.workspace_findings.mode = FindingsMode::Plot;
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (1440.0, 1100.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("finding-point-88-86").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("findings-plot-point-hover-card").is_none());
        runtime.frame(0.6);
        assert!(runtime.find("findings-plot-point-hover-card").is_some());
        for row in 0..3 {
            assert!(
                runtime
                    .find(&format!("findings-plot-point-hover-detail-{row}"))
                    .is_some()
            );
        }
        let (first, _) = runtime
            .presented("findings-plot-point-hover-detail-0")
            .unwrap();
        let (second, _) = runtime
            .presented("findings-plot-point-hover-detail-1")
            .unwrap();
        assert!(second[1] - (first[1] + first[3]) >= 7.5);
        runtime.pointer_move(2.0, 2.0);
        runtime.frame(0.7);
        assert!(runtime.find("findings-plot-point-hover-card").is_none());
    }

    #[test]
    fn axes_place_high_reachability_and_impact_in_the_upper_right() {
        let bounds = [10.0, 20.0, 400.0, 300.0];
        assert_eq!(coordinate(100, 100, bounds), [410.0, 20.0]);
        assert_eq!(coordinate(0, 0, bounds), [10.0, 320.0]);
        assert_eq!(coordinate(50, 50, bounds), [210.0, 170.0]);
    }
}
