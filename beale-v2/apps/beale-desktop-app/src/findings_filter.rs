//! Shared filter menu for the findings ledger and plot.
use super::*;
use crate::in_place_menu::MenuItem;
use rune::{Align, Side};

pub(crate) fn filter_items(state: &State) -> Vec<MenuItem> {
    let board = &state.workspace_findings;
    let mut items: Vec<_> = [
        (Status::Reported, "Reported", "lane_reported"),
        (Status::Rejected, "Rejected", "lane_rejected"),
    ]
    .into_iter()
    .map(|(status, label, value)| MenuItem {
        value: value.into(),
        label: label.into(),
        detail: None,
        selected: board.board_stage_visible(status),
    })
    .collect();
    items.extend(
        preferences::Severity::ALL
            .into_iter()
            .map(|severity| MenuItem {
                value: format!("severity_{}", severity.key()),
                label: severity.label().into(),
                detail: None,
                selected: board.severity.selected(severity),
            }),
    );
    items
}

pub(crate) fn select_filter(state: &mut State, value: &str) {
    match value {
        "lane_reported" => toggle_stage(state, Status::Reported),
        "lane_rejected" => toggle_stage(state, Status::Rejected),
        _ => {
            if let Some(severity) = preferences::Severity::ALL
                .into_iter()
                .find(|severity| value == format!("severity_{}", severity.key()))
            {
                state.workspace_findings.severity.toggle(severity);
                state.workspace_findings.plot_selection = None;
                state.workspace_findings.plot_hovered = None;
                save_filters(state);
            }
        }
    }
}

pub(crate) fn filter_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut options = col()
        .key("selection-menu-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    for (index, item) in filter_items(state).into_iter().enumerate() {
        if index == 0 || index == 2 {
            if index == 2 {
                options = options.child(el().w_full().h(1.0).my(4.0).fill(theme.color("#3a3a3a")));
            }
            options = options.child(
                text(if index == 0 {
                    "Optional Lanes"
                } else {
                    "Severity"
                })
                .key(if index == 0 {
                    "findings-filter-lanes-heading"
                } else {
                    "findings-filter-severity-heading"
                })
                .px(10.0)
                .py(4.0)
                .font(ui_font(12.0, 500.0))
                .color(theme.color("#969696")),
            );
        }
        let value = item.value;
        options = options.child(
            row()
                .key(format!("selection-menu-item-{index}"))
                .role("checkbox")
                .label(format!(
                    "{}, {}",
                    item.label,
                    if item.selected {
                        "selected"
                    } else {
                        "not selected"
                    }
                ))
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .radius(6.0)
                .fill(if state.menu_cursor == index {
                    theme.color("#383838")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#424242"))
                .on_hover(move |state: &mut State| state.menu_cursor = index)
                .on_press(move |state: &mut State, tx: &mut rune::Tx| {
                    crate::choose_selection_menu_item(
                        state,
                        crate::SelectionMenu::FindingsFilter,
                        value.clone(),
                        tx,
                    );
                })
                .child(
                    text(item.label)
                        .grow(1.0)
                        .font(ui_font(14.0, if item.selected { 550.0 } else { 400.0 }))
                        .color(theme.color("#eeeeee")),
                )
                .child(if item.selected {
                    icon(&crate::icons::CHECK, 14.0).color(theme.color("#c8c8c8"))
                } else {
                    el().size(14.0, 14.0)
                }),
        );
    }
    crate::in_place_menu::popup_surface(
        col()
            .key("selection-menu")
            .role("dialog")
            .label("Filter findings")
            .w(230.0)
            .h(366.0)
            .min_h(0.0)
            .padding(6.0)
            .child(options),
        theme.content_surface_background(),
    )
    .border(1.0, theme.color("#3a3a3a"))
    .anchored_fit(
        "workspace-findings-filter-control",
        Side::Top,
        Align::End,
        4.0,
    )
}
