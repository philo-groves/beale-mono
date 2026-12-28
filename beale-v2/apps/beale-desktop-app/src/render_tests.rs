//! Native renderer regressions using only offline synthetic UI fixtures.
use crate::*;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};

#[test]
fn returning_to_session_keeps_the_composer_fade_below_controls() {
    for sidenav in [false, true] {
        let mut state = visual_preview::fixture("session-swarm-graph");
        state.session_swarm_graph_open = false;
        state.session_sidenav_visible = sidenav;
        state.active_session.as_mut().unwrap().messages[1].text =
            "Synthetic session content for scrolling.\n\n".repeat(80);
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        for destination in [
            None,
            Some("header-swarm-tab"),
            Some("header-view-tab"),
            Some("header-swarm-tab"),
            Some("header-view-tab"),
        ] {
            if let Some(key) = destination {
                let (x, y) = runtime.find(key).unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                for _ in 0..45 {
                    runtime.frame(1.0 / 60.0);
                }
                let core = runtime.core_mut();
                core.trim_after_view_close();
                core.compact_layout_and_tree(
                    rune::runtime::commit::compact::CompactMode::TrimAtRest,
                );
                let (x, y) = runtime.find("header-session-tab").unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
            }
            for _ in 0..45 {
                runtime.frame(1.0 / 60.0);
            }
            let core = runtime.core();
            let order: Vec<_> = if core.paint.layer_paint_order().is_empty() {
                core.tree
                    .walk_nodes()
                    .map(|(slot, _)| slot as u32)
                    .collect()
            } else {
                core.paint.layer_paint_order().to_vec()
            };
            let rank = |key: &str| {
                let path = core.tree.key_path(key).unwrap();
                let slot = core.tree.index_of_path(&path).unwrap() as u32;
                order.iter().position(|&item| item == slot).unwrap()
            };
            let background = rank("session-composer-background");
            for key in [
                "new-research-composer",
                "session-transcript-scrollbar",
                "navigation-rail-divider",
            ] {
                assert!(
                    background < rank(key),
                    "composer background covers {key} after {destination:?}"
                );
            }
            assert!(runtime.find("new-research-composer-input").is_some());
            let position = runtime.state.session_scroll.position();
            assert!(position.max[1] > 1.0);
            assert!((position.max[1] - position.offset[1]).abs() < 1.0);
        }
    }
}

#[test]
fn stopped_session_opens_new_research_from_hover_sidenav() {
    let mut compacted = false;
    for scene in [
        "session-activity",
        "session-swarm",
        "session-orchestrator-activity",
    ] {
        for scale in [1.0, 1.5] {
            for hover_frames in [1, 30] {
                let mut state = visual_preview::fixture(scene);
                state.session_busy = false;
                let detail = state.active_session.as_mut().unwrap();
                let example = detail.messages.first().unwrap().clone();
                detail.messages.extend((0..48).map(|index| {
                    let mut message = example.clone();
                    message.text = format!("Synthetic saved research turn {index}.");
                    message
                }));
                let mut runtime = Runtime::new(state, view, (1200.0, 800.0), Env::new(true, scale));
                runtime.frame(0.0);
                let (x, y) = runtime.find("nav-home").unwrap();
                runtime.pointer_move(x, y);
                for _ in 0..hover_frames {
                    runtime.frame(1.0 / 60.0);
                }
                let (x, y) = runtime.find("home-new-research").unwrap();
                runtime.pointer_move(x, y);
                runtime.frame(1.0 / 60.0);
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                for frame in 0..90 {
                    runtime.frame(1.0 / 60.0);
                    if [0, 15, 45].contains(&frame) {
                        // Native windows trim between animation frames; Runtime::frame
                        // alone does not exercise that host lifecycle step.
                        let core = runtime.core_mut();
                        let before = core.tree.slot_cap();
                        core.trim_after_view_close();
                        core.compact_layout_and_tree(
                            rune::runtime::commit::compact::CompactMode::TrimAtRest,
                        );
                        compacted |= core.tree.slot_cap() < before;
                    }
                    let core = runtime.core();
                    assert!(
                        core.paint
                            .layer_paint_order()
                            .iter()
                            .all(|&slot| core.tree.is_alive(slot as usize)),
                        "paint order contains a retired slot"
                    );
                }
                assert_eq!(runtime.state.primary_view, PrimaryView::NewResearch);
                assert!(runtime.state.active_session.is_none());
                assert!(runtime.state.sidenav_flyout.is_none());
                assert!(runtime.find("new-research-setup").is_some());
            }
        }
    }
    assert!(compacted, "fixture must exercise UI-tree compaction");
}

#[test]
fn session_stop_settles_with_a_hover_sidenav_and_exiting_content() {
    for scene in [
        "session-activity",
        "session-swarm",
        "session-orchestrator-activity",
    ] {
        for copies in [false, true] {
            let mut state = visual_preview::fixture(scene);
            state.session_busy = true;
            state.session_stop_id = Some("turn-example".into());
            let mut runtime = Runtime::new(state, view, (1200.0, 800.0), Env::new(true, 1.0));
            runtime.set_paint_keep_strict(true);
            runtime.set_paint_keep_copies(copies);
            runtime.frame(0.0);
            let (x, y) = runtime.find("nav-hive").unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(1.0 / 60.0);
            assert!(runtime.find("sidenav-flyout").is_some());
            assert!(runtime.find("new-research-stop").is_some());

            runtime.update(|state, _| state.session_stopping = true);
            runtime.frame(1.0 / 60.0);
            runtime.update(|state, _| state.session_stop_pending = true);
            runtime.frame(1.0 / 60.0);
            runtime.update(|state, _| state.session_stopping = false);
            runtime.frame(1.0 / 60.0);
            assert!(runtime.find("session-settle-stop").is_some());

            runtime.update(|state, _| {
                let mut detail = state.active_session.clone().unwrap();
                for agent in &mut detail.subagents {
                    agent.status = "cancelled".into();
                }
                state.finish_session_turn(state.session_generation, Ok(detail));
            });
            runtime.pointer_move(900.0, 650.0);
            for _ in 0..90 {
                runtime.frame(1.0 / 60.0);
            }
            assert!(!runtime.state.session_busy);
            assert!(runtime.state.active_session.is_some());
            assert!(runtime.find("new-research-send").is_some());
            assert!(runtime.find("new-research-stop").is_none());
            assert!(runtime.find("session-settle-stop").is_none());
            assert!(runtime.state.sidenav_flyout.is_none());
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run this test alone to exercise cold renderer hooks"]
fn collapsed_sidenav_flyouts_render_on_a_cold_gpu() {
    let _app = desktop_app(AppSpec::new(
        "Example",
        (1200.0, 800.0),
        || visual_preview::fixture("home"),
        view,
    ));
    let gpu = Gpu::headless();
    let size = (1200, 800);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    renderer.attach_gpu(&gpu);
    let target = Offscreen::new(&gpu.device, size.0, size.1);
    let mut paint = |runtime: &mut Runtime<State>, dt| {
        runtime.frame(dt);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, runtime);
        assert_eq!(
            target.read(&gpu.device).len(),
            (size.0 * size.1 * 4) as usize
        );
    };
    for scene in ["home", "session-orchestrator-activity"] {
        let mut runtime = Runtime::new(
            visual_preview::fixture(scene),
            view,
            (size.0 as f32, size.1 as f32),
            Env::new(true, 1.0),
        );
        assert!(!runtime.state.sidenav_visible);
        paint(&mut runtime, 0.0);
        if scene == "session-orchestrator-activity" {
            let sequence = runtime
                .state
                .orchestrator_activity
                .entries
                .last()
                .unwrap()
                .sequence;
            let (x, y) = runtime
                .find(&format!("orchestrator-activity-{sequence}"))
                .unwrap();
            runtime.pointer_move(x, y);
            paint(&mut runtime, 0.1);
            assert!(runtime.find("orchestrator-activity-popup").is_some());
        }
        for key in ["nav-hive", "nav-settings", "nav-home", "nav-hive"] {
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_move(x, y);
            for _ in 0..4 {
                paint(&mut runtime, 0.1);
            }
            let (x, y) = runtime.find("sidenav-flyout").unwrap();
            runtime.pointer_move(x, y);
            paint(&mut runtime, 0.1);
            runtime.pointer_move(900.0, 650.0);
            for _ in 0..6 {
                paint(&mut runtime, 0.1);
            }
            assert!(runtime.state.sidenav_flyout.is_none());
        }
    }
}
