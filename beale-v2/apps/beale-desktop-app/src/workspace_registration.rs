use rune::{El, TextEdit, col, el, row, text};
use uuid::Uuid;

use crate::{State, ThemeStyle, ViewLocation, modal_dialog, ui_font, workspaces};

pub(crate) struct Removal {
    pub(crate) id: Option<Uuid>,
    name: String,
    confirmation: TextEdit,
    error: String,
    pub(crate) busy: bool,
    pub(crate) pending_ids: std::collections::HashSet<String>,
}

impl Default for Removal {
    fn default() -> Self {
        Self {
            id: None,
            name: String::new(),
            confirmation: TextEdit::new(""),
            error: String::new(),
            busy: false,
            pending_ids: Default::default(),
        }
    }
}

pub(crate) fn open(state: &mut State) {
    if state.workspace_save_busy.is_some()
        || state.workspace_details_loading
        || state.workspace_removal.busy
    {
        return;
    }
    let Some(id) = state.workspace_id else {
        return;
    };
    let Some(summary) = state
        .workspaces
        .iter()
        .find(|item| item.id == id.to_string())
    else {
        return;
    };
    state.workspace_removal.id = Some(id);
    state.workspace_removal.name = summary.name.clone();
    state.workspace_removal.confirmation.clear();
    state.workspace_removal.error.clear();
}

pub(crate) fn close(state: &mut State) {
    if !state.workspace_removal.busy {
        state.workspace_removal.id = None;
        state.workspace_removal.confirmation.clear();
        state.workspace_removal.error.clear();
    }
}

fn confirmed(state: &State) -> bool {
    let removal = &state.workspace_removal;
    removal.id.is_some()
        && !removal.busy
        && !removal.name.is_empty()
        && removal.confirmation.text == removal.name
}

fn finish_remove(state: &mut State, id: Uuid, result: Result<(), String>) {
    state.workspace_removal.busy = false;
    if let Err(error) = result {
        state.workspace_removal.error = error;
        return;
    }
    close(state);
    let id_text = id.to_string();
    state.workspace_removal.pending_ids.insert(id_text.clone());
    if state.pending_workspace_id.as_ref() == Some(&id_text) {
        state.pending_workspace_id = None;
    }
    let session_removed = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.summary.as_ref())
        .is_some_and(|summary| summary.workspace_id == id_text)
        || state.session_loading_id.as_ref().is_some_and(|loading| {
            state
                .session_summaries
                .iter()
                .any(|session| &session.id == loading && session.workspace_id == id_text)
        })
        || (state.session_busy && state.new_research_workspace_id.as_ref() == Some(&id_text));
    state.workspaces.retain(|item| item.id != id_text);
    state
        .session_summaries
        .retain(|item| item.workspace_id != id_text);
    state
        .archive_entries
        .retain(|item| item.workspace_id != id_text);
    state.expanded_session_workspaces.remove(&id_text);
    state
        .view_history
        .back
        .retain(|item| !matches!(item, ViewLocation::Workspace(saved, _) if *saved == id));
    state
        .view_history
        .forward
        .retain(|item| !matches!(item, ViewLocation::Workspace(saved, _) if *saved == id));
    if state.new_research_workspace_id.as_ref() == Some(&id_text) {
        state.new_research_workspace_id = None;
    }
    if state.quick_chat_workspace_id.as_ref() == Some(&id_text) {
        state.quick_chat_workspace_id = None;
    }
    if state
        .research_workspace_view
        .is_some_and(|(workspace, _)| workspace == id)
    {
        state.research_workspace_view = None;
    }
    if session_removed {
        state.active_session = None;
        state.session_generation = state.session_generation.wrapping_add(1);
        state.session_loading_id = None;
        state.session_busy = false;
        state.session_stop_id = None;
        state.session_stopping = false;
        state.session_stop_pending = false;
        state.session_pending_prompt = None;
        state.session_live_events.clear();
        state.clear_tool_detail();
    }
    if state.workspace_id == Some(id) {
        state.workspace_id = None;
        state.workspace_details = None;
        state.workspace_findings.reset();
        state.canvas_surface.clear();
        state.workspace_details_generation = state.workspace_details_generation.wrapping_add(1);
        state.apply_view_location(ViewLocation::Home);
    }
    crate::new_research::reconcile_compute_selections(state);
}

fn start_remove(state: &mut State) {
    if !confirmed(state) {
        return;
    }
    let Some(id) = state.workspace_removal.id else {
        return;
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        state.workspace_removal.error = "Desktop connection is not ready.".to_owned();
        return;
    };
    let name = state.workspace_removal.name.clone();
    state.workspace_removal.busy = true;
    state.workspace_removal.error.clear();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize workspace connection".to_owned())?;
            runtime.block_on(workspaces::remove(&client, addr, id, name))
        })();
        handle.update(move |state, _| finish_remove(state, id, result));
    });
}

pub(crate) fn start_local_import(state: &mut State) {
    if state.workspace_create_busy
        || state.workspace_draft.import_source
            != crate::workspace_creation::ImportSource::LocalDirectory
    {
        return;
    }
    let directory = state.workspace_draft.local_directory.text.trim().to_owned();
    if directory.is_empty()
        || directory.len() > 4_096
        || !std::path::Path::new(&directory).is_absolute()
    {
        state.workspace_draft.error =
            Some("Choose an absolute path to an existing Beale workspace directory.");
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        state.workspace_create_error = "Desktop connection is not ready.".to_owned();
        return;
    };
    state.workspace_create_busy = true;
    state.workspace_create_error.clear();
    state.workspace_draft.error = None;
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid local app-server address".to_owned())?;
            let client = workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize workspace connection".to_owned())?;
            runtime.block_on(workspaces::register(&client, addr, directory))
        })();
        handle.update(move |state, _| {
            if let Ok(summary) = &result {
                state.workspace_removal.pending_ids.remove(&summary.id);
            }
            state.finish_workspace_create(result);
        });
    });
}

pub(crate) fn dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let removal = &state.workspace_removal;
    let mut body = col().w_full().gap(12.0)
        .child(text("This removes the workspace from Beale. Its files and saved research data will be kept. You can re-add it using Local Directory in New Workspace.").wrap().font(ui_font(14.0, 400.0)).color(theme.color("#bdbdbd")))
        .child(text(format!("Type {} to confirm.", removal.name)).wrap().font(ui_font(14.0, 500.0)).color(theme.color("#e2e2e2")))
        .child(crate::workspace_creation::field(&removal.confirmation, "workspace-remove-name", "Workspace name", "Workspace name", theme, |state| &mut state.workspace_removal.confirmation).w_full().disabled(removal.busy));
    if !removal.error.is_empty() {
        body = body.child(
            text(removal.error.clone())
                .wrap()
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            modal_dialog::footer_button("Cancel", theme)
                .key("workspace-remove-cancel")
                .disabled(removal.busy)
                .on_press(close),
        )
        .child(
            modal_dialog::footer_button(
                if removal.busy {
                    "Removing…"
                } else {
                    "Remove Workspace"
                },
                theme,
            )
            .key("workspace-remove-confirm")
            .disabled(!confirmed(state))
            .on_press(start_remove),
        );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "workspace-remove-dialog",
            title: "Remove Workspace?",
            width: 560.0,
            focus_return: "workspace-remove",
        },
        body,
        actions,
        theme,
        close,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::{SessionSummary, WorkspaceDetails, WorkspaceSummary};
    use rune::{Env, Runtime};

    fn identity_state() -> State {
        let id = Uuid::parse_str("00000000-0000-4000-8000-000000000003").unwrap();
        let summary = WorkspaceSummary {
            mode: 0,
            id: id.to_string(),
            name: "Example Workspace".into(),
            directory: std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy()
                .into_owned(),
            logo_rgba: Vec::new(),
        };
        State {
            primary_view: crate::PrimaryView::Workspace,
            workspace_tab: crate::workspace_view::WorkspaceTab::Foundation,
            workspace_id: Some(id),
            workspaces: vec![summary.clone()],
            workspace_list_loaded: true,
            workspace_name_edit: TextEdit::new(&summary.name),
            workspace_details: Some(WorkspaceDetails {
                summary: Some(summary),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
    }

    #[test]
    fn identity_removal_is_left_of_save_and_requires_exact_saved_name() {
        let mut runtime = Runtime::new(
            identity_state(),
            crate::view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (remove, _) = runtime.presented("workspace-remove").unwrap();
        let (save, _) = runtime.presented("saved-workspace-save-disabled").unwrap();
        assert!(remove[0] + remove[2] < save[0]);
        assert!((remove[1] - save[1]).abs() < 1.0);
        // Unsaved edits must not change the name used for confirmation.
        runtime.state.workspace_name_edit = TextEdit::new("Unsaved Name");
        click(&mut runtime, "workspace-remove");
        assert!(runtime.find("workspace-remove-name").is_some());
        for name in [
            "",
            "Example",
            "example workspace",
            "Example Workspace ",
            "Unsaved Name",
        ] {
            runtime.state.workspace_removal.confirmation = TextEdit::new(name);
            assert!(!confirmed(&runtime.state));
        }
        runtime.state.workspace_removal.confirmation = TextEdit::new("Example Workspace");
        assert!(confirmed(&runtime.state));
        runtime.state.workspace_removal.busy = true;
        assert!(!confirmed(&runtime.state));
        close(&mut runtime.state);
        assert!(runtime.state.workspace_removal.id.is_some());
        runtime.state.workspace_removal.busy = false;
        click(&mut runtime, "workspace-remove-cancel");
        assert!(runtime.state.workspace_removal.id.is_none());
        assert_eq!(runtime.state.workspaces.len(), 1);
    }

    #[test]
    fn failed_removal_is_retryable_and_success_clears_navigation_and_stale_lists() {
        let mut state = identity_state();
        let id = state.workspace_id.unwrap();
        let stale_list = state.workspaces.clone();
        state.session_summaries = vec![SessionSummary {
            id: "session-example".into(),
            workspace_id: id.to_string(),
            ..Default::default()
        }];
        state.new_research_workspace_id = Some(id.to_string());
        state.session_busy = true;
        state.session_pending_prompt = Some("Example research request".into());
        let generation = state.session_generation;
        state.quick_chat_workspace_id = Some(id.to_string());
        state.view_history.back = vec![
            ViewLocation::Home,
            ViewLocation::Workspace(id, crate::workspace_view::WorkspaceTab::Rules),
        ];
        state.view_history.forward = vec![ViewLocation::Workspace(
            id,
            crate::workspace_view::WorkspaceTab::Foundation,
        )];
        open(&mut state);
        state.workspace_removal.confirmation = TextEdit::new("Example Workspace");
        state.workspace_removal.busy = true;
        finish_remove(&mut state, id, Err("Example connection error".into()));
        assert!(confirmed(&state));
        assert_eq!(state.workspaces, stale_list);
        assert!(!state.workspace_removal.error.is_empty());
        finish_remove(&mut state, id, Ok(()));
        assert!(state.workspaces.is_empty());
        assert!(state.session_summaries.is_empty());
        assert!(state.session_pending_prompt.is_none());
        assert!(!state.session_busy);
        assert_ne!(state.session_generation, generation);
        assert_eq!(state.primary_view, crate::PrimaryView::Home);
        assert!(state.new_research_workspace_id.is_none());
        assert!(state.quick_chat_workspace_id.is_none());
        assert!(state.view_history.forward.is_empty());
        assert_eq!(state.view_history.back, vec![ViewLocation::Home]);
        assert!(!state.apply_workspace_list(Ok(stale_list)));
        assert!(state.workspaces.is_empty());
        state.apply_workspace_list(Ok(Vec::new()));
        assert!(state.workspace_removal.pending_ids.is_empty());
    }

    #[test]
    fn local_directory_source_uses_import_action_and_correct_workspace_title() {
        let mut state = State::default();
        state.start_workspace_creation();
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 820.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        click(&mut runtime, "workspace-import-source-Local Directory");
        assert!(
            runtime
                .elements()
                .iter()
                .any(|item| item.text.as_deref() == Some("New Workspace"))
        );
        assert!(runtime.find("workspace-local-directory").is_some());
        assert!(runtime.presented("workspace-local-import").is_some());
        assert!(runtime.find("workspace-next").is_none());
        assert!(runtime.find("workspace-tab-foundation").is_none());
        assert!(runtime.find("workspace-research-kit-identifier").is_none());
        start_local_import(&mut runtime.state);
        assert!(runtime.state.workspace_draft.error.is_some());
        assert!(!runtime.state.workspace_create_busy);
        click(&mut runtime, "workspace-local-directory-picker");
        let directory = std::env::temp_dir().join("example-workspace");
        runtime
            .resolve_file_dialog(Some(directory.clone()))
            .unwrap();
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_draft.local_directory.text,
            directory.to_string_lossy()
        );
        assert!(runtime.state.workspace_draft.error.is_none());
        click(&mut runtime, "workspace-import-source-None");
        assert!(runtime.find("workspace-next").is_some());
        assert!(runtime.find("workspace-local-directory").is_none());
    }
}
