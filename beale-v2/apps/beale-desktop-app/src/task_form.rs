//! Operator task entry; canonical admission and dispatch stay on the app server.
use crate::{
    AUTH_HANDLE, SelectionMenu, State, ThemeStyle, form_button, form_label_font, modal_dialog,
    settings_form_card, ui_font,
    workspace_creation::{field, row_with_control},
};
use beale_contracts::{
    runner::Purpose,
    swarm::tasks::{
        Priority, TaskSpec,
        client::{VERSION, operator::*},
    },
};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text, text_input};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picker {
    Workspace,
    Priority,
    Purpose,
    Compute,
}

impl Picker {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Workspace => "new-task-workspace",
            Self::Priority => "new-task-priority",
            Self::Purpose => "new-task-compute-purpose",
            Self::Compute => "new-task-compute-cluster",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Workspace => "Workspace",
            Self::Priority => "Priority",
            Self::Purpose => "Compute purpose",
            Self::Compute => "Compute cluster",
        }
    }
}

#[derive(Default)]
pub(crate) struct Form {
    open: bool,
    workspace: String,
    description: TextEdit,
    instructions: TextEdit,
    invalidation: TextEdit,
    completion: TextEdit,
    priority: Priority,
    validation: bool,
    cluster_id: Option<uuid::Uuid>,
    generation: u64,
    busy: bool,
    pending: Option<Submit>,
    error: String,
}
impl Form {
    fn request(&self, queue: bool) -> Result<Submit, String> {
        if let Some(pending) = &self.pending {
            return Ok(pending.clone());
        }
        let spec = TaskSpec {
            description: self.description.text.trim().into(),
            instructions: self.instructions.text.trim().into(),
            invalidation_condition: self.invalidation.text.trim().into(),
            completion_criteria: self.completion.text.trim().into(),
            priority: self.priority,
            purpose: if self.validation {
                Purpose::Validation
            } else {
                Purpose::Discovery
            },
            depends_on: vec![],
        };
        for (name, value, limit) in [
            ("Short description", &spec.description, 240),
            ("Instructions", &spec.instructions, 16384),
            ("Invalidation condition", &spec.invalidation_condition, 4096),
            ("Completion criteria", &spec.completion_criteria, 4096),
        ] {
            if value.is_empty() || value.len() > limit {
                return Err(format!(
                    "{name} is required and must be at most {limit} bytes."
                ));
            }
        }
        let request = Submit {
            version: VERSION,
            workspace_id: self.workspace.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            spec,
            queue,
            cluster_id: self.cluster_id,
        };
        request.validate().map_err(str::to_owned)?;
        Ok(request)
    }
}
pub(crate) fn is_open(state: &State) -> bool {
    state.tasks.form.open && crate::home_sidebar::tasks_enabled(state)
}
pub(crate) fn open(state: &mut State) {
    if !crate::home_sidebar::tasks_enabled(state) {
        return;
    }
    state.fleet.inventory_view.load();
    state.selection_menu = None;
    state.tasks.form.open = true;
    if state.tasks.form.pending.is_some() {
        return;
    }
    if !crate::tasks_view::available(state, &state.tasks.form.workspace) {
        state.tasks.form.workspace = state
            .workspaces
            .iter()
            .find(|w| crate::tasks_view::available(state, &w.id))
            .map(|w| w.id.clone())
            .unwrap_or_default();
        reconcile_cluster(state);
    }
}
fn available_clusters(state: &State) -> Vec<&beale_contracts::compute::Cluster> {
    let form = &state.tasks.form;
    let purpose = if form.validation {
        Purpose::Validation
    } else {
        Purpose::Discovery
    };
    let inventory = &state.fleet.inventory_view.inventory;
    inventory
        .clusters
        .iter()
        .filter(|cluster| cluster.available_for(&form.workspace, purpose))
        .collect()
}
// Only explicit workspace/purpose changes reset the draft selection. Inventory
// changes must not silently redirect an already selected or submitted task.
fn reconcile_cluster(state: &mut State) {
    if state.tasks.form.pending.is_none()
        && state
            .tasks
            .form
            .cluster_id
            .is_some_and(|id| !available_clusters(state).iter().any(|c| c.id == id))
    {
        state.tasks.form.cluster_id = None;
    }
}
fn cluster_label(state: &State) -> String {
    match state.tasks.form.cluster_id {
        None => beale_contracts::compute::LOCAL_ONLY.into(),
        Some(id) => available_clusters(state)
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Selected cluster unavailable".into()),
    }
}
fn close_picker(state: &mut State) {
    if matches!(state.selection_menu, Some(SelectionMenu::Task(_))) {
        state.selection_menu = None;
    }
}
pub(crate) fn menu_items(state: &State, picker: Picker) -> Vec<crate::in_place_menu::MenuItem> {
    if !is_open(state) || state.tasks.form.pending.is_some() {
        return vec![];
    }
    let form = &state.tasks.form;
    let (options, selected): (Vec<(String, String)>, String) = match picker {
        Picker::Workspace => (
            state
                .workspaces
                .iter()
                .filter(|w| crate::tasks_view::available(state, &w.id))
                .map(|w| (w.id.clone(), w.name.clone()))
                .collect(),
            form.workspace.clone(),
        ),
        Picker::Compute => (
            std::iter::once((String::new(), beale_contracts::compute::LOCAL_ONLY.into()))
                .chain(
                    available_clusters(state)
                        .into_iter()
                        .map(|c| (c.id.to_string(), c.name.clone())),
                )
                .collect(),
            form.cluster_id.map(|id| id.to_string()).unwrap_or_default(),
        ),
        Picker::Priority => (
            ["Urgent", "High", "Normal", "Low"]
                .map(|s| (s.into(), s.into()))
                .to_vec(),
            format!("{:?}", form.priority),
        ),
        Picker::Purpose => (
            ["Discovery", "Validation"]
                .map(|s| (s.into(), s.into()))
                .to_vec(),
            if form.validation {
                "Validation"
            } else {
                "Discovery"
            }
            .into(),
        ),
    };
    options
        .into_iter()
        .map(|(value, label)| crate::in_place_menu::MenuItem {
            selected: value == selected,
            value,
            label,
            detail: None,
        })
        .collect()
}
pub(crate) fn select(state: &mut State, picker: Picker, value: String) {
    if !menu_items(state, picker)
        .iter()
        .any(|item| item.value == value)
    {
        return;
    }
    let f = &mut state.tasks.form;
    match picker {
        Picker::Workspace => f.workspace = value,
        Picker::Priority => {
            f.priority = match value.as_str() {
                "Urgent" => Priority::Urgent,
                "High" => Priority::High,
                "Low" => Priority::Low,
                _ => Priority::Normal,
            }
        }
        Picker::Purpose => f.validation = value == "Validation",
        Picker::Compute => f.cluster_id = uuid::Uuid::parse_str(&value).ok(),
    }
    if matches!(picker, Picker::Workspace | Picker::Purpose) {
        reconcile_cluster(state);
    }
}
fn close(state: &mut State) {
    state.tasks.form.open = false;
    close_picker(state);
}
fn submit(state: &mut State, queue: bool) {
    if state.tasks.form.busy {
        return;
    }
    if !crate::tasks_view::available(state, &state.tasks.form.workspace) {
        state.tasks.form.error = "Choose a workspace with Swarm enabled.".into();
        return;
    }
    if state.tasks.form.pending.is_none()
        && state
            .tasks
            .form
            .cluster_id
            .is_some_and(|id| !available_clusters(state).iter().any(|c| c.id == id))
    {
        state.tasks.form.error =
            "Choose an available compute cluster for this workspace and purpose.".into();
        return;
    }
    let request = match state.tasks.form.request(queue) {
        Ok(request) => request,
        Err(error) => {
            state.tasks.form.error = error;
            return;
        }
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.tasks.form.error = "App server connection unavailable.".into();
        return;
    };
    state.tasks.form.pending = Some(request.clone());
    state.tasks.form.busy = true;
    close_picker(state);
    state.tasks.form.error.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                crate::task_client::SubmitError::from(
                    "Could not initialize task connection.".to_owned(),
                )
            })
            .and_then(|runtime| runtime.block_on(crate::task_client::submit(&request)));
        handle.update(move |state, _| {
            if state.tasks.form.pending.as_ref().map(|p| &p.operation_id)
                != Some(&request.operation_id)
            {
                return;
            }
            state.tasks.form.busy = false;
            match result {
                Ok(response) => {
                    let generation = state.tasks.form.generation.wrapping_add(1);
                    state.tasks.form = Form {
                        generation,
                        ..Form::default()
                    };
                    crate::tasks_view::created(state, response.task);
                }
                Err(error) => {
                    if error.uncommitted {
                        state.tasks.form.pending = None;
                    }
                    state.tasks.form.error = error.message;
                }
            }
        });
    });
}
fn label(value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    text(value.into())
        .font(ui_font(13.0, 400.0))
        .color(theme.color("#bdbdbd"))
}
fn input(
    state: &State,
    title: &'static str,
    key: &'static str,
    multiline: bool,
    theme: ThemeStyle<'_>,
    access: fn(&mut State) -> &mut TextEdit,
    value: &TextEdit,
) -> El {
    if !multiline {
        let control = if state.tasks.form.pending.is_some() {
            label(value.text.clone(), theme).w(220.0).wrap_anywhere()
        } else {
            field(value, key, title, theme, access)
                .w(220.0)
                .label(title)
        };
        return row_with_control(
            title,
            "A brief summary shown in the task list.",
            control,
            theme,
        );
    }
    let control = if state.tasks.form.pending.is_some() {
        label(value.text.clone(), theme)
            .padding(10.0)
            .wrap_anywhere()
    } else {
        text_input(value, ui_font(14.0, 400.0))
            .key(key)
            .label(title)
            .w_full()
            .padding(10.0)
            .color(theme.color("#e2e2e2"))
            .placeholder(title, theme.color("#888888"))
            .on_edit(access)
    };
    col()
        .w_full()
        .py(12.0)
        .gap(8.0)
        .child(
            text(title)
                .font(form_label_font())
                .color(theme.color("#e2e2e2")),
        )
        .child(
            col()
                .w_full()
                .h(70.0)
                .radius(8.0)
                .clip_rounded(8.0)
                .fill(theme.color("#282828"))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(control),
        )
}

fn selector(
    state: &State,
    picker: Picker,
    title: &'static str,
    value: String,
    theme: ThemeStyle<'_>,
) -> El {
    let form = &state.tasks.form;
    let control = if form.pending.is_some() {
        label(value, theme)
    } else {
        crate::selection_button(
            value.clone(),
            state.selection_menu == Some(SelectionMenu::Task(picker)),
            move |s| crate::toggle_selection_menu(s, SelectionMenu::Task(picker)),
            theme,
        )
        .key(picker.key())
        .role("button")
        .label(title)
        .help(value)
    };
    let description = match picker {
        Picker::Workspace => "The workspace this task belongs to.",
        Picker::Priority => "The order in which queued work is considered.",
        Picker::Purpose => "The kind of compute this task needs.",
        Picker::Compute => "The infrastructure available to run this task.",
    };
    row_with_control(title, description, control, theme)
}

pub(crate) fn dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let f = &state.tasks.form;
    let workspace = state
        .workspaces
        .iter()
        .find(|w| w.id == f.workspace)
        .map(|w| w.name.clone())
        .unwrap_or_else(|| "Choose workspace".into());
    let rows = vec![
        selector(state, Picker::Workspace, "Workspace", workspace, theme),
        input(
            state,
            "Short description",
            "new-task-description",
            false,
            theme,
            |s| &mut s.tasks.form.description,
            &f.description,
        ),
        input(
            state,
            "Instructions",
            "new-task-instructions",
            true,
            theme,
            |s| &mut s.tasks.form.instructions,
            &f.instructions,
        ),
        input(
            state,
            "Invalidation condition",
            "new-task-invalidation",
            true,
            theme,
            |s| &mut s.tasks.form.invalidation,
            &f.invalidation,
        ),
        input(
            state,
            "Completion criteria",
            "new-task-completion",
            true,
            theme,
            |s| &mut s.tasks.form.completion,
            &f.completion,
        ),
        selector(
            state,
            Picker::Priority,
            "Priority",
            format!("{:?}", f.priority),
            theme,
        ),
        selector(
            state,
            Picker::Purpose,
            "Compute purpose",
            if f.validation {
                "Validation"
            } else {
                "Discovery"
            }
            .into(),
            theme,
        ),
        selector(
            state,
            Picker::Compute,
            "Compute cluster",
            cluster_label(state),
            theme,
        ),
    ];
    let mut body = col().w_full().gap(12.0)
        .child(settings_form_card(rows, theme))
        .child(label("Queued tasks start automatically when the selected compute is available, using the app server's default research model.", theme).wrap_anywhere());
    if !f.error.is_empty() {
        body = body.child(
            label(&f.error, theme)
                .color(theme.color("#e07676"))
                .wrap_anywhere(),
        );
    }
    let mut actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(form_button("Cancel", theme).on_press(close));
    if f.busy {
        actions = actions.child(label("Saving…", theme));
    } else if f.pending.is_some() {
        actions = actions.child(
            form_button("Retry", theme)
                .key("new-task-retry")
                .on_press(|s| submit(s, false)),
        );
    } else {
        actions = actions.child(
            form_button("Create Task", theme)
                .key("new-task-create")
                .on_press(|s| submit(s, false)),
        );
        {
            actions = actions.child(
                form_button("Create & Queue", theme)
                    .key("new-task-queue")
                    .on_press(|s| submit(s, true)),
            );
        }
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "new-task-dialog",
            title: "New Task",
            width: 640.0,
            focus_return: "home-add-task",
        },
        body,
        actions,
        theme,
        close,
    )
}

pub(crate) fn preview(state: &mut State) {
    crate::tasks_view::preview_sidebar(state);
    state.tasks.form = Form {
        open: true,
        workspace: state.workspaces[0].id.clone(),
        description: TextEdit::new("Inspect the example parser"),
        instructions: TextEdit::new(
            "Inspect the synthetic fixture and record the observed behavior.",
        ),
        invalidation: TextEdit::new("The example parser has been removed."),
        completion: TextEdit::new("Record the inspection with supporting evidence."),
        ..Form::default()
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(runtime: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
    }
    fn key(runtime: &mut rune::Runtime<State>, key: rune::Key) {
        // Match the app-level handler installed by AppSpec.
        runtime.on_key = Some(crate::selection_menu_key);
        runtime.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        runtime.frame(1.0);
    }
    #[test]
    fn task_popups_do_not_reflow_form_and_dismiss_without_closing_dialog() {
        let mut state = State::default();
        preview(&mut state);
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (1100.0, 1100.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let description = runtime.find("new-task-description").unwrap();
        let actions = runtime.find("new-task-queue").unwrap();
        for picker in [
            Picker::Workspace,
            Picker::Priority,
            Picker::Purpose,
            Picker::Compute,
        ] {
            click(&mut runtime, picker.key());
            assert_eq!(
                runtime.state.selection_menu,
                Some(SelectionMenu::Task(picker))
            );
            assert!(runtime.find("selection-menu").is_some());
            assert_eq!(runtime.find("new-task-description"), Some(description));
            assert_eq!(runtime.find("new-task-queue"), Some(actions));
            let items = menu_items(&runtime.state, picker);
            assert!(items[runtime.state.menu_cursor].selected);
            key(&mut runtime, rune::Key::Escape);
            assert!(runtime.state.selection_menu.is_none());
            assert!(is_open(&runtime.state));
            assert!(runtime.find("selection-menu").is_none());
        }
        click(&mut runtime, Picker::Priority.key());
        // Outside the popup but inside the parent dialog dismisses only the popup.
        runtime.pointer_down(description.0, description.1);
        runtime.pointer_up(description.0, description.1);
        runtime.frame(0.0);
        assert!(runtime.state.selection_menu.is_none());
        assert!(is_open(&runtime.state));
    }
    #[test]
    fn task_popups_select_by_keyboard_and_pointer_and_lock_pending_requests() {
        let mut state = State::default();
        preview(&mut state);
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (1100.0, 1100.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        click(&mut runtime, Picker::Priority.key());
        key(&mut runtime, rune::Key::Home);
        key(&mut runtime, rune::Key::Enter);
        assert_eq!(runtime.state.tasks.form.priority, Priority::Urgent);
        assert!(runtime.state.selection_menu.is_none());
        click(&mut runtime, Picker::Purpose.key());
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::Task(Picker::Purpose))
        );
        click(&mut runtime, "selection-menu-item-1");
        assert!(
            runtime.state.tasks.form.validation,
            "menu after selection: {:?}",
            runtime.state.selection_menu
        );
        click(&mut runtime, Picker::Compute.key());
        click(&mut runtime, "selection-menu-item-0");
        assert_eq!(runtime.state.tasks.form.cluster_id, None);
        click(&mut runtime, Picker::Workspace.key());
        let items = menu_items(&runtime.state, Picker::Workspace);
        let expected = items.last().unwrap().value.clone();
        key(&mut runtime, rune::Key::End);
        key(&mut runtime, rune::Key::Enter);
        assert_eq!(runtime.state.tasks.form.workspace, expected);
        let request = runtime.state.tasks.form.request(true).unwrap();
        runtime.update(|s, _| s.tasks.form.pending = Some(request.clone()));
        runtime.frame(0.0);
        for picker in [
            Picker::Workspace,
            Picker::Priority,
            Picker::Purpose,
            Picker::Compute,
        ] {
            assert!(menu_items(&runtime.state, picker).is_empty());
            assert!(runtime.find(picker.key()).is_none());
        }
        select(&mut runtime.state, Picker::Priority, "Low".into());
        assert_eq!(runtime.state.tasks.form.priority, Priority::Urgent);
        assert_eq!(runtime.state.tasks.form.request(false).unwrap(), request);
        close(&mut runtime.state);
        assert!(runtime.state.selection_menu.is_none());
    }
    #[test]
    fn task_form_validates_plan_and_retains_exact_request_after_response_loss() {
        let mut state = State::default();
        preview(&mut state);
        let form = &mut state.tasks.form;
        let plan = form.request(false).unwrap();
        assert!(!plan.queue);
        assert_eq!(plan.spec.priority, Priority::Normal);
        assert_eq!(plan.spec.purpose, Purpose::Discovery);
        form.validation = true;
        let queued = form.request(true).unwrap();
        assert!(queued.queue);
        assert_eq!(queued.spec.purpose, Purpose::Validation);
        form.pending = Some(queued.clone());
        form.description.replace_text("Unsaved edit");
        assert_eq!(form.request(false).unwrap(), queued);
        close(&mut state);
        open(&mut state);
        assert_eq!(state.tasks.form.request(false).unwrap(), queued);
        state.tasks.form.pending = None;
        assert!(state.tasks.form.request(true).is_ok());
        state.tasks.form.completion.replace_text(String::new());
        assert!(state.tasks.form.request(false).is_err());
    }
    #[test]
    fn new_task_sidebar_button_opens_form_without_changing_main_view() {
        let mut state = State::default();
        crate::tasks_view::preview_sidebar(&mut state);
        state.primary_view = crate::PrimaryView::NewResearch;
        let mut runtime = rune::Runtime::new(
            state,
            crate::view,
            (1100.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("home-add-task").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("new-task-dialog").is_some());
        assert_eq!(runtime.state.primary_view, crate::PrimaryView::NewResearch);
        assert!(runtime.find("new-task-create").is_some());
        assert!(runtime.find("new-task-queue").is_some());
    }
    #[test]
    fn task_clusters_filter_workspace_and_purpose_and_preserve_pending_selection() {
        use beale_contracts::compute::*;
        let mut state = State::default();
        preview(&mut state);
        let cluster = Cluster {
            id: uuid::Uuid::from_u128(10),
            name: "Example discovery".into(),
            used_for: ClusterUsage {
                discovery: true,
                validation: false,
            },
            workspace_scope: WorkspaceScope {
                all_workspaces: false,
                workspace_ids: vec![state.tasks.form.workspace.clone()],
            },
            members: vec![Member {
                id: MemberId::Server {
                    id: "remote-example".into(),
                },
                label: "Example host".into(),
            }],
        };
        let mut validation = cluster.clone();
        validation.id = uuid::Uuid::from_u128(11);
        validation.name = "Example validation".into();
        validation.used_for = ClusterUsage {
            discovery: false,
            validation: true,
        };
        validation.workspace_scope = WorkspaceScope::default();
        let mut foreign = cluster.clone();
        foreign.id = uuid::Uuid::from_u128(12);
        foreign.workspace_scope.workspace_ids = vec!["workspace-foreign".into()];
        let mut empty = cluster.clone();
        empty.id = uuid::Uuid::from_u128(13);
        empty.members.clear();
        state.fleet.inventory_view.inventory.clusters =
            vec![cluster.clone(), validation.clone(), foreign, empty];
        assert_eq!(
            available_clusters(&state)
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>(),
            vec![cluster.id]
        );
        assert_eq!(cluster_label(&state), LOCAL_ONLY);
        state.tasks.form.cluster_id = Some(cluster.id);
        let request = state.tasks.form.request(true).unwrap();
        assert_eq!(request.cluster_id, Some(cluster.id));
        state.tasks.form.validation = true;
        reconcile_cluster(&mut state);
        assert_eq!(state.tasks.form.cluster_id, None);
        assert_eq!(
            available_clusters(&state)
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>(),
            vec![validation.id]
        );
        state.tasks.form.validation = false;
        state.tasks.form.cluster_id = Some(cluster.id);
        state.tasks.form.workspace = "workspace-foreign".into();
        reconcile_cluster(&mut state);
        assert_eq!(state.tasks.form.cluster_id, None);
        state.tasks.form.workspace = request.workspace_id.clone();
        state.tasks.form.cluster_id = Some(cluster.id);
        state.fleet.inventory_view.inventory.clusters.clear();
        assert_eq!(cluster_label(&state), "Selected cluster unavailable");
        submit(&mut state, true);
        assert!(
            state
                .tasks
                .form
                .error
                .contains("Choose an available compute cluster")
        );
        assert!(state.tasks.form.pending.is_none());
        state.tasks.form.pending = Some(request.clone());
        reconcile_cluster(&mut state);
        assert_eq!(state.tasks.form.cluster_id, Some(cluster.id));
        assert_eq!(state.tasks.form.request(true).unwrap(), request);
    }
}
