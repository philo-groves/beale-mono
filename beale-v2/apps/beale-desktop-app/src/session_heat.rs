use crate::{PrimaryView, State, appearance::HeatLevel};
use beale_contracts::findings::Rating;

pub(crate) fn level(state: &State) -> Option<HeatLevel> {
    if state.primary_view != PrimaryView::NewResearch {
        return None;
    }
    let score = state
        .active_session
        .as_ref()?
        .finding_score
        .filter(|score| *score <= 200)?;
    Some(match Rating::from_score(score as u16) {
        Rating::Low => HeatLevel::Low,
        Rating::Medium => HeatLevel::Medium,
        Rating::High => HeatLevel::High,
        Rating::Critical => HeatLevel::Critical,
    })
}

pub(crate) fn window_color(state: &State) -> Option<&str> {
    level(state).map(|level| state.appearance.heat_color(state.appearance.theme, level))
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::{
        SessionDetail, SessionStreamEvent, SessionStreamKind, SessionTokenUsage,
    };
    use rune::{Env, Runtime};

    #[test]
    fn only_findings_activate_heat_and_all_thresholds_are_strict() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            active_session: Some(SessionDetail {
                token_usage: Some(SessionTokenUsage {
                    total_calls: 1000,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(level(&state), None);
        for (score, expected) in [
            (0, HeatLevel::Low),
            (100, HeatLevel::Low),
            (101, HeatLevel::Medium),
            (140, HeatLevel::Medium),
            (141, HeatLevel::High),
            (175, HeatLevel::High),
            (176, HeatLevel::Critical),
            (200, HeatLevel::Critical),
        ] {
            state.active_session.as_mut().unwrap().finding_score = Some(score);
            assert_eq!(level(&state), Some(expected));
        }
        state.primary_view = PrimaryView::Workspace;
        assert_eq!(level(&state), None);
        state.primary_view = PrimaryView::NewResearch;
        state.active_session.as_mut().unwrap().finding_score = None;
        assert_eq!(level(&state), None);
    }

    #[test]
    fn rating_events_apply_and_clear_heat_without_model_calls() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            session_busy: true,
            active_session: Some(SessionDetail::default()),
            ..Default::default()
        };
        for score in [Some(176), Some(100), None] {
            state.apply_session_progress(
                state.session_generation,
                SessionStreamEvent {
                    kind: SessionStreamKind::FindingRatingUpdated as i32,
                    finding_score: score,
                    ..Default::default()
                },
            );
            assert_eq!(state.active_session.as_ref().unwrap().finding_score, score);
        }
    }

    #[test]
    fn workspace_header_switch_hides_heat_on_the_first_frame() {
        let mut state = crate::visual_preview::fixture("session-insights");
        state.session_insights_open = false;
        state.active_session.as_mut().unwrap().finding_score = Some(180);
        let mut runtime = Runtime::new(state, crate::view, (1440.0, 960.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(runtime.presented("session-heat-background").unwrap().1, 1.0);
        let (x, y) = runtime.find("header-view-tab").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for time in [1.0, 1.016, 1.05, 1.2] {
            runtime.frame(time);
            assert_eq!(runtime.state.primary_view, PrimaryView::Workspace);
            assert_eq!(runtime.presented("session-heat-background").unwrap().1, 0.0);
        }
    }

    #[test]
    fn theme_overrides_apply_only_with_a_finding() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            active_session: Some(SessionDetail {
                finding_score: Some(10),
                ..Default::default()
            }),
            ..Default::default()
        };
        state.appearance.set_heat_color(
            crate::AppearanceTheme::Dark,
            HeatLevel::Low,
            Some("#123456".into()),
        );
        assert_eq!(window_color(&state), Some("#123456"));
        state.active_session.as_mut().unwrap().finding_score = None;
        assert_eq!(window_color(&state), None);
    }
}
