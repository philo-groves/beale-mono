//! Workspace-scoped task inspection. Desktop reads canonical host records only.
use crate::design::FadeText;
use crate::{AUTH_HANDLE, ConnectionStatus, PrimaryView, State, ThemeStyle, form_button, ui_font};
use beale_contracts::swarm::tasks::{client, *};
use client::sidebar as feed;
use rune::{El, ScrollSpec, col, el, row, text};
#[path = "task_abandon_view.rs"]
mod abandonment;
#[path = "task_cancel_view.rs"]
mod cancellation;
#[path = "task_requeue_view.rs"]
mod requeue;

#[path = "task_artifacts_view.rs"]
mod artifacts;

#[derive(Default)]
pub(crate) struct TasksState {
    pub(crate) form: crate::task_form::Form,
    workspace: Option<String>,
    selected: Option<String>,
    sidebar: Sidebar,
    open: bool,
    detail: Page,
    compute_edits: std::collections::HashMap<String, ComputeEdit>,
    cancellations: std::collections::HashMap<String, cancellation::CancelState>,
    requeues: std::collections::HashMap<String, requeue::RequeueState>,
    abandons: std::collections::HashMap<String, abandonment::AbandonState>,
    downloads: std::collections::HashMap<String, artifacts::Download>,
    expanded_plans: std::collections::BTreeSet<String>,
}
#[derive(Default)]
struct Sidebar {
    filter: feed::Filter,
    value: Option<feed::Response>,
    after: Option<feed::Cursor>,
    back: Vec<Option<feed::Cursor>>,
    scope: Vec<String>,
    loading: bool,
    generation: u64,
    error: String,
}
impl Sidebar {
    fn reset(&mut self) {
        *self = Self {
            filter: self.filter,
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }
}
struct Page {
    artifacts: artifacts::Artifacts,
    query: TaskQuery,
    value: Option<TaskObservation>,
    compute: Option<client::compute::Compute>,
    can_cancel: bool,
    can_requeue: bool,
    can_abandon: bool,
    placement_issue: Option<String>,
    back: Vec<String>,
    generation: u64,
    loading: bool,
    error: String,
}
impl Default for Page {
    fn default() -> Self {
        Self {
            artifacts: artifacts::Artifacts::default(),
            query: TaskQuery {
                task_id: String::new(),
                after_id: String::new(),
                limit: 5,
            },
            value: None,
            compute: None,
            can_cancel: false,
            can_requeue: false,
            can_abandon: false,
            placement_issue: None,
            back: vec![],
            generation: 0,
            loading: false,
            error: String::new(),
        }
    }
}
impl Page {
    fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }
    fn next(&self) -> Option<&str> {
        match &self.value {
            Some(
                TaskObservation::List { next_after_id, .. }
                | TaskObservation::Detail { next_after_id, .. },
            ) => next_after_id.as_deref(),
            None => None,
        }
    }
    fn accept(&mut self, generation: u64, result: Result<client::Response, String>) -> bool {
        if self.generation != generation {
            return false;
        }
        self.loading = false;
        match result {
            Ok(response) => {
                self.can_cancel = response.can_cancel;
                self.can_requeue = response.can_requeue;
                self.can_abandon = response.can_abandon;
                self.placement_issue = response.placement_issue;
                self.compute = response.compute;
                self.value = Some(response.observation);
                self.error.clear();
            }
            Err(error) => self.error = error,
        }
        true
    }
}
#[derive(Default)]
struct ComputeEdit {
    open: bool,
    picker: bool,
    cluster_id: Option<uuid::Uuid>,
    pending: Option<client::compute::Change>,
    busy: bool,
    error: String,
}
fn save_compute(state: &mut State, task: Task) {
    if cancellation::pending(state, &task.id) || requeue::pending(state, &task.id) {
        return;
    }
    let Some(edit) = state.tasks.compute_edits.get_mut(&task.id) else {
        return;
    };
    if edit.busy {
        return;
    }
    let request = edit
        .pending
        .clone()
        .unwrap_or_else(|| client::compute::Change {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            expected_revision: task.revision,
            cluster_id: edit.cluster_id,
        });
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        edit.error = "App server connection unavailable.".into();
        return;
    };
    edit.pending = Some(request.clone());
    edit.busy = true;
    edit.picker = false;
    edit.error.clear();
    // Fence any older detail query while the mutation is in flight.
    state.tasks.detail.generation = state.tasks.detail.generation.wrapping_add(1);
    state.tasks.detail.loading = false;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                crate::task_client::SubmitError::from(
                    "Could not initialize task connection.".to_owned(),
                )
            })
            .and_then(|rt| rt.block_on(crate::task_client::change_compute(&request)));
        handle.update(move |state, _| {
            let Some(edit) = state.tasks.compute_edits.get_mut(&request.task_id) else {
                return;
            };
            if edit.pending.as_ref() != Some(&request) {
                return;
            }
            edit.busy = false;
            match result {
                Ok(_) => {
                    edit.pending = None;
                    edit.open = false;
                    edit.error.clear();
                }
                Err(error) => {
                    edit.error = error.message;
                    if error.uncommitted {
                        edit.pending = None;
                        edit.open = false;
                    }
                }
            }
            if state.tasks.selected.as_deref() == Some(&request.task_id) {
                state.tasks.detail.generation = state.tasks.detail.generation.wrapping_add(1);
                state.tasks.detail.loading = false;
                load_detail(state);
                load_sidebar(state);
            }
        });
    });
}
fn compute_control(state: &State, task: &Task, theme: ThemeStyle<'_>) -> El {
    let Some(compute) = &state.tasks.detail.compute else {
        return field("Compute cluster", "Unavailable", theme);
    };
    let edit = state.tasks.compute_edits.get(&task.id);
    let mut result = col()
        .w_full()
        .gap(8.0)
        .child(field("Compute cluster", &compute.label, theme));
    if compute.inherited {
        result = result.child(copy("Inherited from run compute", theme));
    }
    if let Some(edit) = edit
        && !edit.error.is_empty()
    {
        result = result.child(copy(&edit.error, theme));
    }
    if let Some(edit) = edit
        && edit.pending.is_some()
    {
        return result.child(if edit.busy {
            copy("Saving compute change…", theme)
        } else {
            let task = task.clone();
            form_button("Retry compute change", theme)
                .key("task-compute-retry")
                .on_press(move |s| save_compute(s, task.clone()))
        });
    }
    if !compute.editable
        || task.status != TaskStatus::Queued
        || (cancellation::pending(state, &task.id) || requeue::pending(state, &task.id))
    {
        return result;
    }
    if edit.is_none_or(|e| !e.open) {
        let id = task.id.clone();
        let cluster_id = compute.cluster_id;
        return result.child(
            form_button("Change compute", theme)
                .key("task-compute-edit")
                .on_press(move |s: &mut State| {
                    s.fleet.inventory_view.load();
                    s.tasks.compute_edits.insert(
                        id.clone(),
                        ComputeEdit {
                            open: true,
                            cluster_id,
                            ..ComputeEdit::default()
                        },
                    );
                }),
        );
    }
    let edit = edit.unwrap();
    let clusters = state
        .fleet
        .inventory_view
        .inventory
        .clusters
        .iter()
        .filter(|c| c.available_for(&task.workspace_id))
        .collect::<Vec<_>>();
    let label = match edit.cluster_id {
        None => "Local Only".to_owned(),
        Some(id) => clusters
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Selected cluster unavailable".into()),
    };
    let id = task.id.clone();
    result = result.child(
        crate::selection_button(
            label,
            edit.picker,
            move |s| {
                if let Some(e) = s.tasks.compute_edits.get_mut(&id) {
                    e.picker = !e.picker;
                }
            },
            theme,
        )
        .key("task-compute-selector"),
    );
    if edit.picker {
        let mut options = col().w_full().gap(4.0).max_h(180.0).scroll(ScrollSpec {
            stick_bottom: false,
        });
        for (cluster_id, name) in std::iter::once((None, "Local Only".to_owned()))
            .chain(clusters.iter().map(|c| (Some(c.id), c.name.clone())))
        {
            let id = task.id.clone();
            options = options.child(
                form_button(name, theme)
                    .key(format!(
                        "task-compute-option-{}",
                        cluster_id.map(|id| id.to_string()).unwrap_or_default()
                    ))
                    .on_press(move |s: &mut State| {
                        if let Some(e) = s.tasks.compute_edits.get_mut(&id) {
                            e.cluster_id = cluster_id;
                            e.picker = false;
                        }
                    }),
            );
        }
        result = result.child(options);
    }
    let id = task.id.clone();
    let mut actions =
        row()
            .gap(8.0)
            .child(form_button("Cancel", theme).on_press(move |s: &mut State| {
                s.tasks.compute_edits.remove(&id);
            }));
    if edit
        .cluster_id
        .is_none_or(|id| clusters.iter().any(|c| c.id == id))
    {
        let task = task.clone();
        actions = actions.child(
            form_button("Save compute", theme)
                .key("task-compute-save")
                .on_press(move |s| save_compute(s, task.clone())),
        );
    }
    result.child(actions)
}

pub(crate) fn available(state: &State, id: &str) -> bool {
    state.features.iter().any(|feature| {
        feature.id == beale_contracts::swarm::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces
                || feature
                    .workspace_ids
                    .iter()
                    .any(|workspace| workspace == id))
    }) && state.workspaces.iter().any(|workspace| workspace.id == id)
}
pub(crate) fn is_open(state: &State) -> bool {
    state.primary_view == PrimaryView::Home
        && state.tasks.open
        && state
            .tasks
            .workspace
            .as_ref()
            .is_some_and(|id| available(state, id))
}
pub(crate) fn close(state: &mut State) {
    state.tasks.open = false;
}
pub(crate) fn preview_sidebar(state: &mut State) {
    preview(state, false);
    state.tasks.open = false;
    state
        .workspaces
        .push(beale_contracts::v1::WorkspaceSummary {
            mode: 0,
            id: "workspace-second-example".into(),
            name: "Second example workspace".into(),
            directory: "example-second-workspace".into(),
            logo_rgba: [50, 110, 180, 255].repeat(beale_contracts::workspace_logo::BYTE_LEN / 4),
        });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    let descriptions = [
        "Inspect the example parser",
        "Review the synthetic fixture and compare the recorded assumptions against the current test configuration before scheduling the validation attempt",
        "Validate the example boundary checks",
        "Inspect the saved synthetic report",
        "Review dependencies for the next validation attempt",
        "Summarize the example test results",
    ];
    state.tasks.sidebar.filter = feed::Filter::Queued;
    state.tasks.sidebar.scope = scope(state);
    state.tasks.sidebar.value = Some(feed::Response {
        version: client::VERSION,
        counts: feed::Counts {
            queued: 6,
            working: 1,
            waiting: 2,
            done: 4,
        },
        tasks: descriptions
            .into_iter()
            .enumerate()
            .map(|(index, description)| feed::Summary {
                id: format!("task-example-{index}"),
                workspace_id: state.workspaces[index % 2].id.clone(),
                description: description.into(),
                status: TaskStatus::Queued,
                created_at_ms: now.saturating_sub((index as u64 + 1) * 900_000),
            })
            .collect(),
        next: None,
    });
}
fn scope(state: &State) -> Vec<String> {
    let mut ids: Vec<_> = state
        .workspaces
        .iter()
        .filter(|workspace| available(state, &workspace.id))
        .map(|workspace| workspace.id.clone())
        .collect();
    ids.sort();
    ids
}
pub(crate) fn start_load(state: &mut State) {
    if crate::home_sidebar::collection(state) == crate::home_sidebar::HomeCollection::Tasks
        && (state.primary_view.sidenav() == PrimaryView::Home
            || state
                .sidenav_flyout
                .as_ref()
                .is_some_and(|flyout| flyout.view == PrimaryView::Home))
    {
        load_sidebar(state);
    }
    if state.primary_view == PrimaryView::Home && is_open(state) {
        load_detail(state);
    }
}
fn load_sidebar(state: &mut State) {
    let current_scope = scope(state);
    if current_scope != state.tasks.sidebar.scope {
        state.tasks.sidebar.reset();
        state.tasks.sidebar.scope = current_scope.clone();
    }
    if state.tasks.sidebar.loading
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.tasks.sidebar.loading = true;
    state.tasks.sidebar.generation = state.tasks.sidebar.generation.wrapping_add(1);
    let generation = state.tasks.sidebar.generation;
    let request = feed::Request {
        version: client::VERSION,
        filter: state.tasks.sidebar.filter,
        after: state.tasks.sidebar.after.clone(),
        limit: 30,
    };
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize task connection.".to_owned())
            .and_then(|runtime| runtime.block_on(crate::task_client::sidebar(&request)));
        handle.update(move |state, _| {
            if state.tasks.sidebar.generation != generation {
                return;
            }
            if scope(state) != current_scope || !crate::home_sidebar::tasks_enabled(state) {
                state.tasks.sidebar.reset();
                return;
            }
            state.tasks.sidebar.loading = false;
            match result {
                Ok(response) => {
                    state.tasks.sidebar.value = Some(response);
                    state.tasks.sidebar.error.clear();
                }
                Err(error) => state.tasks.sidebar.error = error,
            }
        });
    });
}
fn load_detail(state: &mut State) {
    if state.tasks.detail.loading || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    let Some(workspace) = state
        .tasks
        .workspace
        .clone()
        .filter(|id| available(state, id))
    else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.tasks.detail.loading = true;
    state.tasks.detail.generation = state.tasks.detail.generation.wrapping_add(1);
    let generation = state.tasks.detail.generation;
    let request = client::Request {
        version: client::VERSION,
        workspace_id: workspace.clone(),
        query: state.tasks.detail.query.clone(),
    };
    let artifact_query = beale_contracts::swarm::artifacts::client::List {
        version: beale_contracts::swarm::artifacts::client::VERSION,
        workspace_id: workspace.clone(),
        task_id: request.query.task_id.clone(),
        after: state.tasks.detail.artifacts.after.clone(),
    };
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize task connection.".to_owned())
            .map(|runtime| {
                runtime.block_on(async {
                    tokio::join!(
                        crate::task_client::fetch(&request),
                        crate::task_artifact_client::list(&artifact_query)
                    )
                })
            });
        let (result, artifacts) = result.unwrap_or_else(|error| (Err(error.clone()), Err(error)));
        let recovered = crate::task_download_journal::root()
            .and_then(|root| {
                crate::task_download_journal::recover(
                    &root,
                    &artifact_query.workspace_id,
                    &artifact_query.task_id,
                )
            })
            .map_err(|_| "Could not load saved downloads. Refresh to retry.".to_owned());
        handle.update(move |state, _| {
            if state.tasks.workspace.as_ref() != Some(&workspace) {
                return;
            }
            if !available(state, &workspace) {
                state.tasks.detail.reset();
                return;
            }
            if state.tasks.detail.accept(generation, result) {
                state.tasks.detail.artifacts.accept(artifacts);
                artifacts::restore(state, recovered);
            }
        });
    });
}
pub(crate) fn select_task(state: &mut State, workspace: String, id: String) {
    if !available(state, &workspace) {
        return;
    }
    state.navigate_to(crate::ViewLocation::Home);
    state.tasks.open = true;
    state.tasks.workspace = Some(workspace);
    state.tasks.selected = Some(id.clone());
    state.tasks.expanded_plans.clear();
    state.tasks.detail.reset();
    state.tasks.detail.query.task_id = id;
    state.fleet.inventory_view.load();
    load_detail(state);
}
fn select_filter(state: &mut State, filter: feed::Filter) {
    if state.tasks.sidebar.filter == filter {
        return;
    }
    // Preserve counts while the new bucket loads; never show old bucket rows.
    let counts = state
        .tasks
        .sidebar
        .value
        .as_ref()
        .map(|value| value.counts.clone());
    state.tasks.sidebar.reset();
    state.tasks.sidebar.scope = scope(state);
    state.tasks.sidebar.filter = filter;
    if let Some(counts) = counts {
        state.tasks.sidebar.value = Some(feed::Response {
            version: client::VERSION,
            counts,
            tasks: vec![],
            next: None,
        });
    }
    load_sidebar(state);
}
fn sidebar_page(state: &mut State, next: bool) {
    let sidebar = &mut state.tasks.sidebar;
    if sidebar.loading {
        return;
    }
    let cursor = if next {
        let Some(cursor) = sidebar.value.as_ref().and_then(|value| value.next.clone()) else {
            return;
        };
        sidebar.back.push(sidebar.after.clone());
        Some(cursor)
    } else {
        let Some(cursor) = sidebar.back.pop() else {
            return;
        };
        cursor
    };
    sidebar.after = cursor;
    if let Some(value) = &mut sidebar.value {
        value.tasks.clear();
        value.next = None;
    }
    load_sidebar(state);
}
fn turn_page(state: &mut State, next: bool) {
    let page = &mut state.tasks.detail;
    if page.loading {
        return;
    }
    page.query.after_id = if next {
        let Some(cursor) = page.next().map(str::to_owned) else {
            return;
        };
        page.back.push(page.query.after_id.clone());
        cursor
    } else {
        let Some(cursor) = page.back.pop() else {
            return;
        };
        cursor
    };
    page.value = None;
    page.error.clear();
    load_detail(state);
}
pub(crate) fn sidebar(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut view = col().w_full().gap(4.0);
    let sidebar = &state.tasks.sidebar;
    if let Some(value) = &sidebar.value {
        for task in value
            .tasks
            .iter()
            .filter(|task| available(state, &task.workspace_id))
        {
            let workspace = state
                .workspaces
                .iter()
                .find(|workspace| workspace.id == task.workspace_id);
            let name = workspace.map_or("Workspace", |workspace| workspace.name.as_str());
            let id = task.id.clone();
            let workspace_id = task.workspace_id.clone();
            let selected = is_open(state) && state.tasks.selected.as_ref() == Some(&id);
            view = view.child(
                col()
                    .key(format!("sidebar-task-{id}"))
                    .w_full()
                    .min_w(0.0)
                    .padding(8.0)
                    .gap(6.0)
                    .radius(8.0)
                    .role("button")
                    .label(format!("{} in {name}", task.description))
                    .fill(if selected {
                        theme.color("#303030")
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(theme.color("#303030"))
                    .on_press(move |state: &mut State| {
                        select_task(state, workspace_id.clone(), id.clone())
                    })
                    .child(
                        text(task.description.clone())
                            .w_full()
                            .min_w(0.0)
                            .font(ui_font(13.0, 500.0))
                            .color(theme.color("#dddddd"))
                            .wrap_anywhere()
                            .max_lines(2),
                    )
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .center_y()
                            .gap(6.0)
                            .child(crate::workspace_logo::mark(
                                workspace,
                                13.0,
                                theme.color("#969696"),
                            ))
                            .child(
                                text(name.to_owned())
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(ui_font(11.0, 400.0))
                                    .color(theme.color("#969696"))
                                    .fade_truncate(),
                            )
                            .child(
                                text(crate::home_sidebar::time_since_last_message(
                                    task.created_at_ms,
                                ))
                                .font(ui_font(11.0, 400.0))
                                .color(theme.color("#969696"))
                                .help(format!("Created {}", time(Some(task.created_at_ms)))),
                            ),
                    ),
            );
        }
        if value.tasks.is_empty() && !sidebar.loading {
            view = view.child(
                copy(
                    format!("No {} tasks.", sidebar.filter.label().to_lowercase()),
                    theme,
                )
                .color(theme.color("#777777")),
            );
        }
        if !sidebar.loading {
            let mut controls = row().gap(6.0);
            if !sidebar.back.is_empty() {
                controls = controls.child(
                    form_button("Previous", theme)
                        .on_press(|state: &mut State| sidebar_page(state, false)),
                );
            }
            if value.next.is_some() {
                controls = controls.child(
                    form_button("Next", theme)
                        .on_press(|state: &mut State| sidebar_page(state, true)),
                );
            }
            view = view.child(controls);
        }
    }
    if sidebar.loading {
        view = view.child(copy("Refreshing tasks…", theme));
    }
    if !sidebar.error.is_empty() {
        view = view.child(copy(&sidebar.error, theme));
    }
    if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        view = view.child(copy("Tasks offline", theme));
    }
    view
}
pub(crate) fn filters(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut view = col().key("task-status-filters").w_full().px(12.0).pb(8.0);
    for filter in feed::Filter::ALL {
        let count = state
            .tasks
            .sidebar
            .value
            .as_ref()
            .map(|value| value.counts.get(filter).to_string())
            .unwrap_or_else(|| "—".into());
        let label = format!("{count} {}", filter.label());
        view = view
            .child(el().w_full().h(1.0).fill(theme.color("#343434")))
            .child(
                row()
                    .key(format!("task-filter-{}", filter.label()))
                    .w_full()
                    .h(34.0)
                    .px(8.0)
                    .center_y()
                    .role("button")
                    .label(label.clone())
                    .hover(theme.color("#303030"))
                    .on_press(move |state: &mut State| select_filter(state, filter))
                    .child(
                        text(label)
                            .font(ui_font(
                                13.0,
                                if state.tasks.sidebar.filter == filter {
                                    600.0
                                } else {
                                    400.0
                                },
                            ))
                            .color(theme.color(if state.tasks.sidebar.filter == filter {
                                "#eeeeee"
                            } else {
                                "#969696"
                            })),
                    ),
            );
    }
    view
}
fn copy(value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    text(value.into())
        .font(ui_font(13.0, 400.0))
        .color(theme.color("#d6d6d6"))
        .wrap()
}
fn heading(value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    text(value.into())
        .font(ui_font(17.0, 600.0))
        .color(theme.color("#eeeeee"))
        .wrap()
}
fn field(label: &str, value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(
            text(label.to_owned())
                .font(ui_font(12.0, 550.0))
                .color(theme.color("#969696")),
        )
        .child(copy(value, theme))
}
fn card() -> El {
    col().w_full().gap(12.0).padding(16.0).radius(10.0)
}
fn time(ms: Option<u64>) -> String {
    ms.and_then(|ms| {
        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms.min(i64::MAX as u64) as i64)
    })
    .map_or_else(
        || "Not recorded".into(),
        |date| {
            date.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        },
    )
}
fn status(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Planned => "Planned",
        TaskStatus::Queued => "Queued",
        TaskStatus::Running => "Running",
        TaskStatus::Blocked => "Blocked",
        TaskStatus::Completed => "Completed",
        TaskStatus::Failed => "Failed",
        TaskStatus::Cancelled => "Cancelled",
        TaskStatus::Invalidated => "Invalidated",
    }
}
fn attempt_status(status: AttemptStatus) -> &'static str {
    match status {
        AttemptStatus::Queued => "Queued",
        AttemptStatus::Dispatching => "Dispatching",
        AttemptStatus::Running => "Running",
        AttemptStatus::Uncertain => "Uncertain — reconciliation required",
        AttemptStatus::Completed => "Completed",
        AttemptStatus::Failed => "Failed",
        AttemptStatus::Cancelled => "Cancelled",
    }
}
fn priority(priority: Priority) -> &'static str {
    match priority {
        Priority::Urgent => "Urgent",
        Priority::High => "High",
        Priority::Normal => "Normal",
        Priority::Low => "Low",
    }
}
fn purpose(purpose: beale_contracts::runner::Purpose) -> &'static str {
    match purpose {
        beale_contracts::runner::Purpose::Discovery => "Discovery",
        beale_contracts::runner::Purpose::Validation => "Validation",
    }
}
fn origin(origin: &Origin) -> String {
    match origin {
        Origin::Operator => "Operator".into(),
        Origin::Assessment {
            task_id,
            attempt_id,
        } => format!("Harness assessment\nTask {task_id}\nAttempt {attempt_id}"),
        Origin::Agent { run_id, agent_id } => format!("Run {run_id}\nAgent {agent_id}"),
    }
}
fn spec(spec: &TaskSpec, theme: ThemeStyle<'_>) -> El {
    col()
        .w_full()
        .gap(10.0)
        .child(field("Instructions", &spec.instructions, theme))
        .child(field(
            "Completion criteria",
            &spec.completion_criteria,
            theme,
        ))
        .child(field(
            "Invalidation condition",
            &spec.invalidation_condition,
            theme,
        ))
        .child(field(
            "Priority / Compute",
            format!("{} / {}", priority(spec.priority), purpose(spec.purpose)),
            theme,
        ))
        .child(field(
            "Dependencies",
            if spec.depends_on.is_empty() {
                "None".into()
            } else {
                spec.depends_on.join("\n")
            },
            theme,
        ))
}
fn assessment_label(task: &Task, decision: &DecisionRecord) -> &'static str {
    match decision.request.decision {
        DecisionKind::Complete => "Completion assessment",
        DecisionKind::Invalidate if task.status == TaskStatus::Invalidated => {
            "Invalidation decision"
        }
        DecisionKind::Invalidate => {
            "Invalidation pending — waiting for cancellation and reconciliation"
        }
    }
}

/// Offline UI fixture, shared with boundary tests. Contains no host data.
pub(crate) fn preview(state: &mut State, pending: bool) {
    let workspace = "workspace-example".to_owned();
    state.workspaces = vec![beale_contracts::v1::WorkspaceSummary {
        mode: 0,
        id: workspace.clone(),
        name: "Example workspace".into(),
        directory: "example-workspace".into(),
        logo_rgba: vec![],
    }];
    state
        .features
        .retain(|feature| feature.id != beale_contracts::swarm::FEATURE_ID);
    state.features.push(crate::extensions_view::FeatureEntry {
        id: beale_contracts::swarm::FEATURE_ID.into(),
        name: "Swarm".into(),
        description: String::new(),
        enabled: true,
        has_prompt_extension: true,
        tool_count: 7,
        workspace_ids: vec![],
        all_workspaces: true,
    });
    state.primary_view = PrimaryView::Home;
    state.home_collection = crate::home_sidebar::HomeCollection::Tasks;
    let task = Task {
        schema_version: SCHEMA_VERSION,
        id: "task-example".into(),
        workspace_id: workspace.clone(),
        revision: 4,
        spec: TaskSpec {
            description: "Inspect the example parser".into(),
            instructions: "Inspect the local synthetic fixture and record the result.".into(),
            invalidation_condition: "The example parser has been removed.".into(),
            completion_criteria: "Record the inspection with supporting evidence.".into(),
            priority: Priority::High,
            purpose: beale_contracts::runner::Purpose::Validation,
            depends_on: vec![],
        },
        origin: Origin::Agent {
            run_id: "run-first-example".into(),
            agent_id: "lead-example".into(),
        },
        status: if pending {
            TaskStatus::Blocked
        } else {
            TaskStatus::Completed
        },
        status_reason: Some(
            if pending {
                "Invalidation recorded; waiting for execution reconciliation."
            } else {
                "The recorded inspection meets the completion criteria."
            }
            .into(),
        ),
        created_at_ms: 1_800_000_000_000,
        updated_at_ms: 1_800_000_120_000,
    };
    let decision = DecisionRecord {
        request: DecideTask {
            task_id: task.id.clone(),
            expected_revision: 3,
            decision: if pending {
                DecisionKind::Invalidate
            } else {
                DecisionKind::Complete
            },
            reason: if pending {
                "The fixture was removed while execution was interrupted."
            } else {
                "The recorded inspection meets the completion criteria."
            }
            .into(),
            evidence_refs: vec!["artifact-example".into()],
        },
        origin: Origin::Agent {
            run_id: "run-second-example".into(),
            agent_id: "reviewer-example".into(),
        },
        recorded_at_ms: task.updated_at_ms,
    };
    let attempts: Vec<AttemptObservation> = (0..2)
        .map(|index| AttemptObservation {
            attempt: Attempt {
                schema_version: SCHEMA_VERSION,
                id: format!("attempt-example-{index}"),
                task_id: task.id.clone(),
                task_revision: index,
                spec: task.spec.clone(),
                run_id: format!("run-example-{index}"),
                agent_id: format!("agent-example-{index}"),
                assignment_id: format!("assignment-example-{index}"),
                status: if index == 0 {
                    AttemptStatus::Failed
                } else if pending {
                    AttemptStatus::Uncertain
                } else {
                    AttemptStatus::Completed
                },
                queued_at_ms: task.created_at_ms,
                started_at_ms: Some(task.created_at_ms + 1000),
                finished_at_ms: if index == 1 && pending {
                    None
                } else {
                    Some(task.updated_at_ms)
                },
                status_reason: None,
            },
            outcome: if index == 1 && pending {
                None
            } else {
                Some(beale_contracts::swarm::Outcome {
                    ending: if index == 0 {
                        beale_contracts::agent_state::Ending::Interrupted
                    } else {
                        beale_contracts::agent_state::Ending::Answer
                    },
                    answer: "Synthetic inspection report.".into(),
                })
            },
        })
        .collect();
    state.tasks.workspace = Some(workspace);
    state.tasks.selected = Some(task.id.clone());
    state.tasks.open = true;
    state.tasks.sidebar.filter = if pending {
        feed::Filter::Waiting
    } else {
        feed::Filter::Done
    };
    state.tasks.sidebar.scope = vec![task.workspace_id.clone()];
    state.tasks.sidebar.value = Some(feed::Response {
        version: client::VERSION,
        counts: feed::Counts {
            queued: 0,
            working: 0,
            waiting: u64::from(pending),
            done: u64::from(!pending),
        },
        tasks: vec![feed::Summary {
            id: task.id.clone(),
            workspace_id: task.workspace_id.clone(),
            description: task.spec.description.clone(),
            status: task.status,
            created_at_ms: task.created_at_ms,
        }],
        next: None,
    });
    state.tasks.detail.query.task_id = task.id.clone();
    state.tasks.detail.can_cancel = false;
    state.tasks.detail.can_requeue = false;
    state.tasks.detail.compute = Some(client::compute::Compute {
        cluster_id: None,
        label: "Local Only".into(),
        inherited: false,
        editable: false,
    });
    state.tasks.detail.artifacts.items = vec![artifacts::example(&task, &attempts[1].attempt)];
    state.tasks.detail.value = Some(TaskObservation::Detail {
        task: Box::new(task),
        attempts,
        decision: Some(decision),
        next_after_id: None,
    });
}

fn pager(page: &Page, theme: ThemeStyle<'_>) -> El {
    let mut controls = row().w_full().gap(8.0);
    if !page.loading {
        if !page.back.is_empty() {
            controls = controls.child(
                form_button("Previous", theme)
                    .on_press(move |state: &mut State| turn_page(state, false)),
            );
        }
        if page.next().is_some() {
            controls = controls.child(
                form_button("Next", theme)
                    .on_press(move |state: &mut State| turn_page(state, true)),
            );
        }
    }
    controls
}
fn page_notice(page: &Page, theme: ThemeStyle<'_>) -> El {
    let mut view = col().w_full().gap(6.0);
    if page.loading {
        view = view.child(copy(
            if page.value.is_some() {
                "Refreshing…"
            } else {
                "Loading…"
            },
            theme,
        ));
    }
    if !page.error.is_empty() {
        view = view.child(copy(
            format!(
                "{}{}",
                page.error,
                if page.value.is_some() {
                    " Showing previously loaded data."
                } else {
                    ""
                }
            ),
            theme,
        ));
    }
    view
}
pub(crate) fn render(state: &State, theme: ThemeStyle<'_>) -> El {
    let workspace = state
        .tasks
        .workspace
        .as_ref()
        .filter(|id| available(state, id));
    let mut page = col()
        .w_full()
        .padding(28.0)
        .gap(16.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    text("Tasks")
                        .font(ui_font(24.0, 600.0))
                        .color(theme.color("#eeeeee")),
                )
                .child(form_button("Refresh", theme).on_press(start_load)),
        )
        .child(copy(
            "Planned work and execution history across Swarm runs",
            theme,
        ));
    if let Some(workspace) = workspace {
        let name = state
            .workspaces
            .iter()
            .find(|item| &item.id == workspace)
            .map_or(workspace.as_str(), |item| item.name.as_str());
        page = page.child(heading(name, theme));
        if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
            page = page.child(copy(
                "App server disconnected. Loaded records may be out of date.",
                theme,
            ));
        }
        page = page.child(page_notice(&state.tasks.detail, theme));
        if let Some(TaskObservation::Detail {
            task,
            attempts,
            decision,
            ..
        }) = &state.tasks.detail.value
        {
            let mut detail = card()
                .key("task-detail")
                .border(1.0, theme.color("#343434"))
                .child(heading(&task.spec.description, theme))
                .child(field(
                    "Task",
                    format!("{} · revision {}", task.id, task.revision),
                    theme,
                ))
                .child(field("Status", status(task.status), theme));
            if cancellation::visible(state, task) {
                detail = detail.child(cancellation::control(state, task, theme));
            }
            if requeue::visible(state, task) {
                detail = detail.child(requeue::control(state, task, theme));
            }
            if abandonment::visible(state, task) {
                detail = detail.child(abandonment::control(state, task, theme));
            }
            if let Some(reason) = &task.status_reason {
                detail = detail.child(field("Status reason", reason, theme));
            }
            if let Some(issue) = &state.tasks.detail.placement_issue {
                detail = detail.child(field("Placement", issue, theme));
            }
            detail = detail
                .child(compute_control(state, task, theme))
                .child(spec(&task.spec, theme))
                .child(field("Created by", origin(&task.origin), theme))
                .child(field(
                    "Created / Updated",
                    format!(
                        "{} / {}",
                        time(Some(task.created_at_ms)),
                        time(Some(task.updated_at_ms))
                    ),
                    theme,
                ));
            if let Some(decision) = decision {
                detail = detail
                    .child(heading(assessment_label(task, decision), theme))
                    .child(field("Reason", &decision.request.reason, theme))
                    .child(field("Recorded by", origin(&decision.origin), theme))
                    .child(field(
                        "Recorded",
                        time(Some(decision.recorded_at_ms)),
                        theme,
                    ))
                    .child(field(
                        "Evidence references",
                        if decision.request.evidence_refs.is_empty() {
                            "None supplied".into()
                        } else {
                            decision.request.evidence_refs.join("\n")
                        },
                        theme,
                    ));
            } else {
                detail = detail.child(copy("No separate assessment record.", theme));
            }
            page = page
                .child(detail)
                .child(artifacts::view(state, theme))
                .child(heading("Execution attempts", theme));
            if attempts.is_empty() {
                page = page.child(copy("No execution attempts on this page.", theme));
            }
            for item in attempts {
                let attempt = &item.attempt;
                let mut view = card()
                    .key(format!("task-attempt-{}", attempt.id))
                    .border(1.0, theme.color("#343434"))
                    .child(heading(attempt_status(attempt.status), theme))
                    .child(field("Attempt", &attempt.id, theme))
                    .child(field(
                        "Run / Agent",
                        format!("{}\n{}", attempt.run_id, attempt.agent_id),
                        theme,
                    ))
                    .child(field("Assignment", &attempt.assignment_id, theme))
                    .child(field(
                        "Queued / Started / Finished",
                        format!(
                            "{} / {} / {}",
                            time(Some(attempt.queued_at_ms)),
                            time(attempt.started_at_ms),
                            time(attempt.finished_at_ms)
                        ),
                        theme,
                    ));
                if let Some(reason) = &attempt.status_reason {
                    view = view.child(field("Reason", reason, theme));
                }
                let expanded = state.tasks.expanded_plans.contains(&attempt.id);
                let id = attempt.id.clone();
                view = view.child(
                    form_button(
                        if expanded {
                            "Hide admitted plan"
                        } else {
                            "Show admitted plan"
                        },
                        theme,
                    )
                    .on_press(move |state: &mut State| {
                        if !state.tasks.expanded_plans.remove(&id) {
                            state.tasks.expanded_plans.insert(id.clone());
                        }
                    }),
                );
                if expanded {
                    view = view
                        .child(heading(
                            format!("Plan at admission · revision {}", attempt.task_revision),
                            theme,
                        ))
                        .child(field("Description", &attempt.spec.description, theme))
                        .child(spec(&attempt.spec, theme));
                }
                if let Some(outcome) = &item.outcome {
                    view = view.child(field("Agent report", &outcome.answer, theme));
                }
                page = page.child(view);
            }
            page = page.child(pager(&state.tasks.detail, theme));
        }
    } else {
        page = page.child(copy(
            "Choose a workspace with Swarm enabled to inspect its tasks.",
            theme,
        ));
    }
    let watch = state.home_scroll.clone();
    let bar = watch.clone();
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .key("home-overview")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset(move |position| watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| state.home_scroll.wheel(event, tx))
                .child(page),
        )
        .child(bar.bar(theme))
}

pub(crate) fn preview_requeue(state: &mut State) {
    preview(state, false);
    if let Some(TaskObservation::Detail { task, decision, .. }) = &mut state.tasks.detail.value {
        task.status = TaskStatus::Failed;
        task.status_reason = Some("Agent execution failed.".into());
        *decision = None;
    }
    state.tasks.detail.can_requeue = true;
}
pub(crate) fn preview_cancel(state: &mut State) {
    preview_compute(state);
    state.tasks.compute_edits.clear();
}
pub(crate) fn preview_compute(state: &mut State) {
    preview(state, false);
    let Some(TaskObservation::Detail {
        task,
        attempts,
        decision,
        ..
    }) = &mut state.tasks.detail.value
    else {
        return;
    };
    task.status = TaskStatus::Queued;
    task.status_reason = None;
    attempts.clear();
    *decision = None;
    state.tasks.detail.can_cancel = true;
    state.tasks.detail.compute.as_mut().unwrap().editable = true;
    state.tasks.sidebar.filter = feed::Filter::Queued;
    if let Some(feed) = &mut state.tasks.sidebar.value {
        feed.counts.queued = 1;
        feed.counts.done = 0;
        for row in &mut feed.tasks {
            row.status = TaskStatus::Queued;
        }
    }
    state.tasks.compute_edits.insert(
        task.id.clone(),
        ComputeEdit {
            open: true,
            ..ComputeEdit::default()
        },
    );
}

pub(crate) fn created(state: &mut State, task: Task) {
    state.tasks.sidebar.reset();
    state.tasks.sidebar.filter = feed::Filter::Queued;
    select_task(state, task.workspace_id, task.id);
    load_sidebar(state);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> State {
        let mut state = State::default();
        preview(&mut state, false);
        state
    }
    #[test]
    fn assessment_origin_identifies_the_reviewed_task_and_attempt() {
        assert_eq!(
            origin(&Origin::Assessment {
                task_id: "task-example".into(),
                attempt_id: "attempt-example".into()
            }),
            "Harness assessment\nTask task-example\nAttempt attempt-example"
        );
    }
    #[test]
    fn collection_and_status_filters_do_not_navigate_or_replace_open_details() {
        let mut state = fixture();
        state.primary_view = PrimaryView::NewResearch;
        let location = state.view_location();
        let detail = state.tasks.detail.value.clone();
        crate::home_sidebar::select_collection(
            &mut state,
            crate::home_sidebar::HomeCollection::Tasks,
        );
        assert_eq!(state.view_location(), location);
        select_filter(&mut state, feed::Filter::Waiting);
        assert_eq!(state.view_location(), location);
        assert_eq!(state.tasks.detail.value, detail);
        crate::home_sidebar::select_collection(
            &mut state,
            crate::home_sidebar::HomeCollection::Workspaces,
        );
        assert_eq!(state.view_location(), location);
        state.primary_view = PrimaryView::Home;
        assert!(is_open(&state));
        close(&mut state);
        crate::home_sidebar::select_collection(
            &mut state,
            crate::home_sidebar::HomeCollection::Tasks,
        );
        assert!(!is_open(&state));
        select_task(
            &mut state,
            "workspace-example".into(),
            "task-example".into(),
        );
        assert!(is_open(&state));
    }
    #[test]
    fn stale_task_reply_cannot_replace_another_selection_and_refresh_error_retains_data() {
        let mut state = fixture();
        let page = &mut state.tasks.detail;
        let old = page.value.clone();
        page.generation = 4;
        page.loading = true;
        assert!(page.accept(4, Err("Temporary connection error".into())));
        assert_eq!(page.value, old);
        assert!(!page.loading);
        page.reset();
        assert!(!page.accept(
            4,
            Ok(client::Response {
                version: client::VERSION,
                workspace_id: "workspace-example".into(),
                can_cancel: false,
                can_requeue: false,
                can_abandon: false,
                placement_issue: None,
                compute: Some(client::compute::Compute {
                    cluster_id: None,
                    label: "Local Only".into(),
                    inherited: false,
                    editable: false
                }),
                observation: old.unwrap()
            })
        ));
        assert!(page.value.is_none());
    }
    #[test]
    fn tasks_are_hidden_when_workspace_removed_or_feature_disabled() {
        let mut state = fixture();
        assert!(available(&state, "workspace-example"));
        state
            .features
            .iter_mut()
            .find(|feature| feature.id == beale_contracts::swarm::FEATURE_ID)
            .unwrap()
            .enabled = false;
        assert!(!available(&state, "workspace-example"));
        assert_eq!(
            crate::home_sidebar::collection(&state),
            crate::home_sidebar::HomeCollection::Workspaces
        );
        preview(&mut state, false);
        state.workspaces.clear();
        assert!(!available(&state, "workspace-example"));
    }
    #[test]
    fn task_client_validates_scope_version_and_page_cursors() {
        let state = fixture();
        let request = client::Request {
            version: client::VERSION,
            workspace_id: "workspace-example".into(),
            query: state.tasks.detail.query.clone(),
        };
        let mut response = client::Response {
            version: client::VERSION,
            workspace_id: request.workspace_id.clone(),
            can_cancel: false,
            can_requeue: false,
            can_abandon: false,
            placement_issue: None,
            compute: Some(client::compute::Compute {
                cluster_id: None,
                label: "Local Only".into(),
                inherited: false,
                editable: false,
            }),
            observation: state.tasks.detail.value.clone().unwrap(),
        };
        assert!(
            crate::task_client::decode(&serde_json::to_vec(&response).unwrap(), &request).is_ok()
        );
        response.can_cancel = true;
        assert!(response.validate(&request).is_err());
        response.can_cancel = false;
        response.can_requeue = true;
        assert!(response.validate(&request).is_err());
        response.can_requeue = false;
        response.workspace_id = "workspace-other".into();
        assert!(
            crate::task_client::decode(&serde_json::to_vec(&response).unwrap(), &request).is_err()
        );
        response.workspace_id = request.workspace_id.clone();
        response.version += 1;
        assert!(response.validate(&request).is_err());
        response.version = client::VERSION;
        if let TaskObservation::Detail { next_after_id, .. } = &mut response.observation {
            *next_after_id = Some("wrong-cursor".into());
        }
        assert!(response.validate(&request).is_err());
    }
    #[test]
    fn pending_invalidation_does_not_display_as_finished() {
        let mut state = fixture();
        preview(&mut state, true);
        let TaskObservation::Detail { task, decision, .. } =
            state.tasks.detail.value.as_ref().unwrap()
        else {
            panic!("expected detail")
        };
        assert!(assessment_label(task, decision.as_ref().unwrap()).contains("pending"));
        assert_eq!(status(task.status), "Blocked");
    }
    #[test]
    fn compute_editor_filters_choices_and_keeps_retry_after_execution_starts() {
        use beale_contracts::compute::*;
        let mut state = fixture();
        let TaskObservation::Detail { task, .. } = state.tasks.detail.value.as_mut().unwrap()
        else {
            panic!("detail")
        };
        task.status = TaskStatus::Queued;
        let task = (**task).clone();
        state.tasks.detail.can_cancel = true;
        state.tasks.detail.compute.as_mut().unwrap().editable = true;
        let eligible = Cluster {
            id: uuid::Uuid::from_u128(22),
            name: "Example validation".into(),
            workspace_scope: WorkspaceScope::default(),
            members: vec![Member {
                id: MemberId::Server {
                    id: "remote-example".into(),
                },
                label: "Example host".into(),
            }],
        };
        let mut wrong = eligible.clone();
        wrong.id = uuid::Uuid::from_u128(23);
        let mut foreign = eligible.clone();
        foreign.id = uuid::Uuid::from_u128(24);
        foreign.workspace_scope = WorkspaceScope {
            all_workspaces: false,
            workspace_ids: vec!["workspace-foreign".into()],
        };
        state.fleet.inventory_view.inventory.clusters =
            vec![eligible.clone(), wrong.clone(), foreign.clone()];
        fn view(state: &State, _: &mut rune::Cx<State>) -> El {
            let TaskObservation::Detail { task, .. } = state.tasks.detail.value.as_ref().unwrap()
            else {
                panic!("detail")
            };
            compute_control(state, task, state.appearance.style())
        }
        let mut rt = rune::Runtime::new(state, view, (800.0, 600.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("task-compute-edit").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0);
        let (x, y) = rt.find("task-compute-selector").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0);
        assert!(rt.find("task-compute-option-").is_some());
        assert!(
            rt.find(&format!("task-compute-option-{}", wrong.id))
                .is_some()
        );
        assert!(
            rt.find(&format!("task-compute-option-{}", foreign.id))
                .is_none()
        );
        let (x, y) = rt
            .find(&format!("task-compute-option-{}", eligible.id))
            .unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.0);
        assert_eq!(
            rt.state.tasks.compute_edits[&task.id].cluster_id,
            Some(eligible.id)
        );
        assert!(rt.find("task-compute-save").is_some());
        let request = client::compute::Change {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "operation-example".into(),
            expected_revision: task.revision,
            cluster_id: Some(eligible.id),
        };
        rt.update(|state, _| {
            state.tasks.compute_edits.get_mut(&task.id).unwrap().pending = Some(request.clone());
            state.tasks.detail.compute.as_mut().unwrap().editable = false;
            let TaskObservation::Detail { task, .. } = state.tasks.detail.value.as_mut().unwrap()
            else {
                panic!("detail")
            };
            task.status = TaskStatus::Running;
        });
        rt.frame(4.0);
        assert!(rt.find("task-compute-retry").is_some());
        assert!(rt.find("task-compute-save").is_none());
        assert_eq!(
            rt.state.tasks.compute_edits[&request.task_id]
                .pending
                .as_ref(),
            Some(&request)
        );
        rt.update(|state, _| state.tasks.compute_edits.clear());
        rt.frame(5.0);
        assert!(rt.find("task-compute-edit").is_none());
    }
}
