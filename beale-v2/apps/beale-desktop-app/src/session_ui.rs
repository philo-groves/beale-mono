//! Restore session presentation from the host, not provider defaults or attach time.
use crate::*;
use beale_contracts::workspace_mode::WorkspaceMode;

impl State {
    pub(super) fn model_research_mode(&self) -> WorkspaceMode {
        if self.primary_view == PrimaryView::NewResearch {
            self.workspaces
                .iter()
                .find(|workspace| {
                    self.new_research_workspace_id.as_deref() == Some(workspace.id.as_str())
                })
                .and_then(|workspace| WorkspaceMode::try_from(workspace.mode).ok())
                .unwrap_or_default()
        } else if self.primary_view == PrimaryView::WorkspaceCreation {
            self.workspace_draft.mode
        } else {
            self.daybreak_research_mode
        }
    }

    pub(super) fn reconcile_model_catalog_scope(&mut self) {
        let mode = self.model_research_mode();
        for method in [AuthMethod::Subscription, AuthMethod::ApiKey] {
            let index = catalog_index(Provider::OpenAi, method);
            if self.model_catalog_research_modes[index].is_some_and(|saved| saved != mode) {
                self.model_catalogs[index] = None;
                self.model_catalog_research_modes[index] = None;
                self.model_errors[index].clear();
            }
            if self.model_catalogs[index].is_none() {
                start_model_list(self, Provider::OpenAi, method);
            }
        }
    }

    pub(super) fn restore_session_model(&mut self, provider: i32, method: i32, model: &str) {
        if let (Ok(provider), Ok(method)) =
            (ProviderId::try_from(provider), AuthMethod::try_from(method))
            && let Some(provider) = Provider::from_id(provider)
            && !model.is_empty()
        {
            self.new_research_model = Some(new_research::ModelSelection {
                provider,
                method,
                id: model.into(),
            });
        }
        self.reconcile_model_catalog_scope();
    }

    pub(super) fn restore_work_clock(&mut self, turn: u64, elapsed: u64) {
        let elapsed = if turn > 0
            && self
                .active_session
                .as_ref()
                .is_some_and(|detail| detail.committed_turn_number >= turn)
        {
            0
        } else {
            elapsed
        };
        self.session_stream_turn = turn;
        self.session_elapsed_base_ms = elapsed;
        self.session_elapsed_ms = elapsed;
        self.session_turn_started = Some(Instant::now());
    }

    pub(super) fn advance_work_clock(&mut self, turn: u64) {
        if turn > self.session_stream_turn {
            self.restore_work_clock(turn, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_restores_the_model_without_requiring_a_committed_transcript() {
        let mut state = State::default();
        state.restore_session_model(
            ProviderId::Openai as i32,
            AuthMethod::Subscription as i32,
            "example-model-alpha",
        );
        assert_eq!(
            state.new_research_model.as_ref().unwrap().id,
            "example-model-alpha"
        );
        assert_eq!(
            state.new_research_model.as_ref().unwrap().method,
            AuthMethod::Subscription
        );
    }

    #[test]
    fn stale_catalog_is_cleared_on_context_change() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            new_research_workspace_id: Some("workspace-example".into()),
            workspaces: vec![WorkspaceSummary {
                id: "workspace-example".into(),
                mode: WorkspaceMode::Ciphers as i32,
                ..Default::default()
            }],
            ..State::default()
        };
        let index = catalog_index(Provider::OpenAi, AuthMethod::Subscription);
        state.model_catalog_research_modes[index] = Some(WorkspaceMode::Security);
        state.model_catalogs[index] = Some(provider_models::ModelCatalog {
            models: vec![],
            lead: "example-model-beta".into(),
            small: "example-small".into(),
        });
        state.reconcile_model_catalog_scope();
        assert!(state.model_catalogs[index].is_none());
        assert!(state.model_catalog_research_modes[index].is_none());
        assert_eq!(state.daybreak_research_mode, WorkspaceMode::Security);
        assert_eq!(state.model_research_mode(), WorkspaceMode::Ciphers);
    }

    #[test]
    fn workspace_import_uses_the_draft_mode_for_model_catalogs() {
        let mut state = State {
            primary_view: PrimaryView::NewResearch,
            new_research_workspace_id: Some("workspace-example".into()),
            workspaces: vec![WorkspaceSummary {
                id: "workspace-example".into(),
                mode: WorkspaceMode::Ciphers as i32,
                ..Default::default()
            }],
            daybreak_research_mode: WorkspaceMode::Ciphers,
            lead_provider: Some(Provider::OpenAi),
            ..State::default()
        };
        state.auth_status[Provider::OpenAi.index()].subscription = true;
        let index = catalog_index(Provider::OpenAi, AuthMethod::Subscription);
        state.model_catalog_research_modes[index] = Some(WorkspaceMode::Ciphers);
        state.model_catalogs[index] = Some(provider_models::ModelCatalog {
            models: vec![provider_models::ModelEntry {
                id: "example-model".into(),
                name: "Example Model".into(),
            }],
            lead: "example-model".into(),
            small: "example-model".into(),
        });
        assert_eq!(state.model_research_mode(), WorkspaceMode::Ciphers);
        state.start_workspace_creation();
        assert_eq!(state.model_research_mode(), WorkspaceMode::Security);
        assert!(state.model_catalogs[index].is_none());
        assert!(state.model_catalog_research_modes[index].is_none());

        state.model_catalogs[index] = Some(provider_models::ModelCatalog {
            models: vec![provider_models::ModelEntry {
                id: "example-model".into(),
                name: "Example Model".into(),
            }],
            lead: "example-model".into(),
            small: "example-model".into(),
        });
        state.model_catalog_research_modes[index] = Some(WorkspaceMode::Security);
        assert_eq!(
            new_research::default_model(&state).unwrap().id,
            "example-model"
        );

        state.workspace_draft.select_mode(WorkspaceMode::History);
        state.reconcile_model_catalog_scope();
        assert_eq!(state.model_research_mode(), WorkspaceMode::History);
        assert!(state.model_catalogs[index].is_none());
    }

    #[test]
    fn replay_cannot_reset_the_recovered_work_clock() {
        let mut state = State::default();
        state.restore_work_clock(3, 3_600_000);
        state.advance_work_clock(1);
        state.advance_work_clock(3);
        assert_eq!(state.session_elapsed_ms, 3_600_000);
        assert_eq!(state.session_elapsed_base_ms, 3_600_000);
        state.advance_work_clock(4);
        assert_eq!(state.session_elapsed_ms, 0);
        assert_eq!(state.session_elapsed_base_ms, 0);
    }

    #[test]
    fn replayed_start_preserves_committed_time_and_the_current_timer() {
        let mut state = State {
            session_busy: true,
            active_session: Some(SessionDetail {
                committed_turn_number: 2,
                total_duration_ms: 90_000,
                ..Default::default()
            }),
            ..State::default()
        };
        state.restore_work_clock(3, 3_600_000);
        state.apply_session_progress(
            0,
            SessionStreamEvent {
                kind: SessionStreamKind::SessionStarted as i32,
                detail: Some(SessionDetail::default()),
                ..Default::default()
            },
        );
        state.apply_session_progress(
            0,
            SessionStreamEvent {
                kind: SessionStreamKind::MessageDelta as i32,
                turn_number: 3,
                text: "Example progress".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            state.active_session.as_ref().unwrap().total_duration_ms,
            90_000
        );
        assert_eq!(state.session_elapsed_ms, 3_600_000);
        state.active_session.as_mut().unwrap().committed_turn_number = 3;
        state.restore_work_clock(3, 3_600_000);
        assert_eq!(
            state.session_elapsed_ms, 0,
            "already committed work must not be added twice"
        );
    }
}
