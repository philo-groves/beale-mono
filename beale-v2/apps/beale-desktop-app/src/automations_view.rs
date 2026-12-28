use crate::design::{FadeText, SIDENAV_ACTIVE_FOREGROUND};
use beale_contracts::{
    AUTOMATIONS_BUILD_LISTENER_PATH, AUTOMATIONS_CANCEL_PATH, AUTOMATIONS_CREATE_PATH,
    AUTOMATIONS_PATH, PROTOBUF_CONTENT_TYPE,
    v1::{
        AutomationJob, AutomationRun, AutomationRunStatus, BuildEventListenerRequest,
        CancelAutomationRequest, CreateAutomationRequest, ListAutomationJobsResponse,
    },
};
use prost::Message;
use reqwest::{StatusCode, header::CONTENT_TYPE};
use rune::{
    Align, Color, El, Icon, ScrollSpec, Side, TextEdit, auto_grow, col, el, icon, row, text,
    text_input,
};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    AUTH_HANDLE, ConnectionStatus, PrimaryView, SelectionMenu, State, ThemeStyle, ViewLocation,
    design::SIDENAV_ROW_HEIGHT,
    form_button, form_label_font,
    icons::{
        ARCHIVE, AUTOMATION_ACTIVE, AUTOMATIONS, CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, CHEVRON_UP,
        SEARCH,
    },
    in_place_menu, selection_button, settings_form_card, start_session_load, toggle_selection_menu,
    ui_font,
    workspace_creation::{field, row_with_control},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum AutomationList {
    #[default]
    Future,
    Past,
    Active,
}

impl AutomationList {
    pub(crate) const ALL: [Self; 3] = [Self::Future, Self::Past, Self::Active];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Future => "Future",
            Self::Past => "Past",
            Self::Active => "Active",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Future => "future",
            Self::Past => "past",
            Self::Active => "active",
        }
    }
}

#[derive(Default)]
pub(crate) struct AutomationState {
    pub(crate) list: AutomationList,
    pub(crate) jobs: Vec<AutomationJob>,
    pub(crate) runs: Vec<AutomationRun>,
    pub(crate) selected_id: Option<String>,
    selected_run_id: Option<String>,
    pub(crate) loaded: bool,
    last_loaded_at: Option<std::time::Instant>,
    loading: bool,
    busy: bool,
    error: String,
    generation: u64,
    confirm_series: Option<bool>,
    active_expanded: bool,
    future_expanded: bool,
    past_expanded: bool,
    setup: Option<SetupKind>,
    setup_workspace_id: Option<String>,
    setup_model: Option<crate::new_research::ModelSelection>,
    setup_model_provider: Option<crate::new_research::ModelSelection>,
    setup_prompt: TextEdit,
    setup_schedule: TextEdit,
    setup_time_limit: TextEdit,
    setup_model_open: bool,
    setup_workspace_open: bool,
    setup_error: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SetupKind {
    Schedule,
    Listener,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis().min(u64::MAX as u128) as u64)
}

struct AutomationSnapshot {
    jobs: Vec<AutomationJob>,
    runs: Vec<AutomationRun>,
}

async fn load_jobs() -> Result<AutomationSnapshot, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address".to_owned())?;
    let client = crate::sessions::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let response = client
        .get(format!("http://{addr}{AUTOMATIONS_PATH}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not load automation jobs".to_owned())?;
    read_jobs(response).await
}

async fn read_jobs(response: reqwest::Response) -> Result<AutomationSnapshot, String> {
    if !response.status().is_success() {
        let message = response.text().await.unwrap_or_default();
        return Err(if message.len() <= 512 && !message.trim().is_empty() {
            message
        } else {
            "Could not save automation.".into()
        });
    }
    if response.status() != StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Could not load automation jobs".to_owned());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "Could not read automation jobs".to_owned())?;
    if bytes.len() > 1_048_576 {
        return Err("Automation response is too large".to_owned());
    }
    let reply = ListAutomationJobsResponse::decode(bytes)
        .map_err(|_| "Invalid automation response".to_owned())?;
    let jobs = reply.jobs;
    let runs = reply.runs;
    if jobs.len() > 4_096
        || jobs.iter().any(|job| {
            uuid::Uuid::parse_str(&job.id).is_err()
                || (!job.session_id.is_empty() && uuid::Uuid::parse_str(&job.session_id).is_err())
                || uuid::Uuid::parse_str(&job.workspace_id).is_err()
                || job.title.is_empty()
                || job.title.len() > 512
                || (job.kind == "schedule"
                    && !job.session_id.is_empty()
                    && !matches!(
                        job.repeat_preset.as_str(),
                        "minute" | "hour" | "day" | "week" | "month"
                    ))
                || !matches!(job.kind.as_str(), "schedule" | "event")
                || job.schedule.len() > 128
                || job.listener_rule.len() > 8_192
                || job.last_error.len() > 512
                || job.next_run_at_ms == 0
        })
    {
        return Err("Invalid automation jobs".to_owned());
    }
    if runs.len() > 4_096
        || runs.iter().any(|run| {
            uuid::Uuid::parse_str(&run.id).is_err()
                || uuid::Uuid::parse_str(&run.job_id).is_err()
                || (!run.session_id.is_empty() && uuid::Uuid::parse_str(&run.session_id).is_err())
                || run.title.is_empty()
                || run.title.len() > 512
                || run.error.len() > 512
                || run.started_at_ms == 0
                || !matches!(
                    AutomationRunStatus::try_from(run.status),
                    Ok(AutomationRunStatus::Active
                        | AutomationRunStatus::Complete
                        | AutomationRunStatus::Failed
                        | AutomationRunStatus::Interrupted)
                )
                || (run.status == AutomationRunStatus::Active as i32) == (run.completed_at_ms > 0)
        })
    {
        return Err("Invalid automation runs".to_owned());
    }
    Ok(AutomationSnapshot { jobs, runs })
}

async fn cancel_job(id: String, series: bool) -> Result<AutomationSnapshot, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address".to_owned())?;
    let client = crate::sessions::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let request = CancelAutomationRequest { id, series };
    let response = client
        .post(format!("http://{addr}{AUTOMATIONS_CANCEL_PATH}"))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(request.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Could not change automation job".to_owned())?;
    read_jobs(response).await
}

fn open_setup(state: &mut State, kind: SetupKind) {
    state.automations.setup = Some(kind);
    state.automations.setup_workspace_id = state
        .selected_research_workspace()
        .map(|workspace| workspace.id.clone());
    let model = crate::new_research::selected_model(state);
    state.automations.setup_model_provider = model.clone();
    state.automations.setup_model = model;
    state.automations.setup_prompt = TextEdit::new("");
    state.automations.setup_schedule = TextEdit::new("0 9 * * *");
    state.automations.setup_time_limit = TextEdit::new("");
    state.automations.setup_model_open = false;
    state.automations.setup_workspace_open = false;
    state.automations.setup_error.clear();
}

pub(crate) fn open_quick_access_setup(state: &mut State, listener: bool) {
    if state.primary_view != PrimaryView::Automations {
        state.navigate_to(ViewLocation::Automations);
    }
    open_setup(
        state,
        if listener {
            SetupKind::Listener
        } else {
            SetupKind::Schedule
        },
    );
}

pub(crate) fn open_quick_access_list(state: &mut State, list: AutomationList) {
    if state.primary_view != PrimaryView::Automations {
        state.navigate_to(ViewLocation::Automations);
    }
    state.automations.list = list;
    state.automations.selected_id = None;
    state.automations.selected_run_id = None;
}

pub(crate) fn open_quick_access_item(state: &mut State, list: AutomationList, id: &str) {
    match list {
        AutomationList::Future => {
            if state
                .automations
                .jobs
                .iter()
                .any(|job| job.id == id && !job.canceled)
            {
                open_quick_access_list(state, list);
                open_details(state, Some(id.to_owned()), None);
            }
        }
        AutomationList::Active | AutomationList::Past => {
            let Some(run) = state.automations.runs.iter().find(|run| run.id == id) else {
                return;
            };
            let session_id = run.session_id.clone();
            if session_id.is_empty() {
                open_quick_access_list(state, list);
                open_details(state, None, Some(id.to_owned()));
            } else {
                start_session_load(state, session_id);
            }
        }
    }
}

pub(crate) fn preview_setup(state: &mut State, listener: bool) {
    open_setup(
        state,
        if listener {
            SetupKind::Listener
        } else {
            SetupKind::Schedule
        },
    );
    state.automations.setup_prompt = TextEdit::new(if listener {
        "When https://example.test/api/status changes to ready, inspect the project status and summarize the result."
    } else {
        "Review the synthetic project status and summarize any changes."
    });
}

fn close_setup(state: &mut State) {
    if !state.automations.busy {
        state.automations.setup = None;
    }
}

async fn create_setup(
    kind: SetupKind,
    workspace_id: String,
    prompt: String,
    model: crate::new_research::ModelSelection,
    schedule: String,
    time_limit: u64,
) -> Result<AutomationSnapshot, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address".to_owned())?;
    let client = crate::sessions::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let (path, body) = match kind {
        SetupKind::Schedule => (
            AUTOMATIONS_CREATE_PATH,
            CreateAutomationRequest {
                workspace_id,
                prompt,
                provider: model.provider.id() as i32,
                method: model.method as i32,
                model: model.id,
                schedule,
                time_limit_minutes: time_limit,
            }
            .encode_to_vec(),
        ),
        SetupKind::Listener => (
            AUTOMATIONS_BUILD_LISTENER_PATH,
            BuildEventListenerRequest {
                workspace_id,
                prompt,
                provider: model.provider.id() as i32,
                method: model.method as i32,
                model: model.id,
            }
            .encode_to_vec(),
        ),
    };
    let response = client
        .post(format!("http://{addr}{path}"))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(body)
        .timeout(std::time::Duration::from_secs(115))
        .send()
        .await
        .map_err(|_| "Could not save automation.".to_owned())?;
    read_jobs(response).await
}

fn start_setup(state: &mut State) {
    if state.automations.busy {
        return;
    }
    let Some(kind) = state.automations.setup else {
        return;
    };
    let Some(workspace_id) = state.automations.setup_workspace_id.clone() else {
        state.automations.setup_error = "Select a workspace.".into();
        return;
    };
    let Some(model) = state.automations.setup_model.clone() else {
        state.automations.setup_error = "Select a model.".into();
        return;
    };
    let prompt = state.automations.setup_prompt.text.trim().to_owned();
    if prompt.is_empty() {
        state.automations.setup_error = "Enter a prompt.".into();
        return;
    }
    let schedule = state.automations.setup_schedule.text.trim().to_owned();
    let time_limit = if kind == SetupKind::Schedule
        && !state.automations.setup_time_limit.text.trim().is_empty()
    {
        match state
            .automations
            .setup_time_limit
            .text
            .trim()
            .parse::<u64>()
        {
            Ok(value) if value <= beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES => value,
            _ => {
                state.automations.setup_error = "Enter a valid time limit in minutes.".into();
                return;
            }
        }
    } else {
        0
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.automations.busy = true;
    state.automations.setup_error.clear();
    state.automations.generation = state.automations.generation.wrapping_add(1);
    let generation = state.automations.generation;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize automation connection".to_owned())
            .and_then(|runtime| {
                runtime.block_on(create_setup(
                    kind,
                    workspace_id,
                    prompt,
                    model,
                    schedule,
                    time_limit,
                ))
            });
        handle.update(move |state, _| {
            if state.automations.generation != generation {
                return;
            }
            state.automations.busy = false;
            match result {
                Ok(snapshot) => {
                    state.automations.jobs = snapshot.jobs;
                    state.automations.runs = snapshot.runs;
                    state.automations.loaded = true;
                    state.automations.last_loaded_at = Some(std::time::Instant::now());
                    state.automations.setup = None;
                    state.automations.list = AutomationList::Future;
                    state.automations.error.clear();
                }
                Err(error) => state.automations.setup_error = error,
            }
        });
    });
}

pub(crate) fn start_load(state: &mut State) {
    if state.automations.loading
        || state.automations.busy
        || !matches!(state.connection, ConnectionStatus::Connected { .. })
    {
        return;
    }
    if state.automations.loaded
        && state
            .automations
            .last_loaded_at
            .is_some_and(|time| time.elapsed() < std::time::Duration::from_secs(5))
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.automations.loading = true;
    state.automations.generation = state.automations.generation.wrapping_add(1);
    let generation = state.automations.generation;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize automation connection".to_owned())
            .and_then(|runtime| runtime.block_on(load_jobs()));
        handle.update(move |state, _| {
            if state.automations.generation != generation {
                return;
            }
            state.automations.loading = false;
            match result {
                Ok(snapshot) => {
                    state.automations.jobs = snapshot.jobs;
                    state.automations.runs = snapshot.runs;
                    state.automations.loaded = true;
                    state.automations.last_loaded_at = Some(std::time::Instant::now());
                    state.automations.error.clear();
                }
                Err(error) => state.automations.error = error,
            }
        });
    });
}

fn start_cancel(state: &mut State) {
    if state.automations.busy {
        return;
    }
    let Some(id) = state.automations.selected_id.clone() else {
        return;
    };
    let Some(series) = state.automations.confirm_series else {
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.automations.busy = true;
    state.automations.error.clear();
    state.automations.generation = state.automations.generation.wrapping_add(1);
    let generation = state.automations.generation;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize automation connection".to_owned())
            .and_then(|runtime| runtime.block_on(cancel_job(id, series)));
        handle.update(move |state, _| {
            if state.automations.generation != generation {
                return;
            }
            state.automations.busy = false;
            match result {
                Ok(snapshot) => {
                    state.automations.jobs = snapshot.jobs;
                    state.automations.runs = snapshot.runs;
                    state.automations.loaded = true;
                    state.automations.last_loaded_at = Some(std::time::Instant::now());
                    state.automations.confirm_series = None;
                    state.automations.error.clear();
                }
                Err(error) => state.automations.error = error,
            }
        });
    });
}

fn selected_job(state: &State) -> Option<&AutomationJob> {
    let id = state.automations.selected_id.as_deref()?;
    state.automations.jobs.iter().find(|job| job.id == id)
}

fn selected_run(state: &State) -> Option<&AutomationRun> {
    let id = state.automations.selected_run_id.as_deref()?;
    state.automations.runs.iter().find(|run| run.id == id)
}

fn open_details(state: &mut State, job_id: Option<String>, run_id: Option<String>) {
    if state.primary_view != PrimaryView::Automations {
        state.navigate_to(ViewLocation::Automations);
    }
    if state.primary_view == PrimaryView::Automations {
        state.close_sidenav_flyout();
        state.automations.selected_id = job_id;
        state.automations.selected_run_id = run_id;
    }
}

fn list_row(job: &AutomationJob, future: bool, selected: bool, theme: ThemeStyle<'_>) -> El {
    let id = job.id.clone();
    let session_id = job.session_id.clone();
    let label = job.title.clone();
    let mut item = row()
        .key(format!(
            "automation-job-{}-{}",
            if future { "future" } else { "past" },
            job.id
        ))
        .role("button")
        .label(label.clone())
        .w_full()
        .h(crate::design::SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .gap(10.0)
        .center_y()
        .radius(8.0)
        .continuous_corners()
        .fill(if selected {
            theme.color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.color("#282828"))
        .child(icon(&AUTOMATIONS, 15.0).color(theme.color(if selected {
            SIDENAV_ACTIVE_FOREGROUND
        } else {
            "#9d9d9d"
        })))
        .child(
            text(label)
                .grow(1.0)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(14.0, if selected { 550.0 } else { 400.0 }))
                .color(theme.color(if selected {
                    SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#b8b8b8"
                })),
        );
    if future {
        item = item.on_press(move |state: &mut State| {
            open_details(state, Some(id.clone()), None);
        });
    } else {
        item =
            item.on_press(move |state: &mut State| start_session_load(state, session_id.clone()));
    }
    item
}

fn run_row(run: &AutomationRun, active: bool, selected: bool, theme: ThemeStyle<'_>) -> El {
    let id = run.id.clone();
    let session_id = run.session_id.clone();
    row()
        .key(format!(
            "automation-run-{}-{id}",
            if active { "active" } else { "past" }
        ))
        .role("button")
        .label(run.title.clone())
        .w_full()
        .h(crate::design::SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(10.0)
        .radius(8.0)
        .continuous_corners()
        .fill(if selected {
            theme.color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.color("#282828"))
        .on_press(move |state: &mut State| {
            if session_id.is_empty() {
                open_details(state, None, Some(id.clone()));
            } else {
                start_session_load(state, session_id.clone());
            }
        })
        .child(
            icon(if active { &AUTOMATION_ACTIVE } else { &ARCHIVE }, 15.0).color(theme.color(
                if selected {
                    SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#9d9d9d"
                },
            )),
        )
        .child(
            text(run.title.clone())
                .grow(1.0)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(14.0, if selected { 550.0 } else { 400.0 }))
                .color(theme.color(if selected {
                    SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#b8b8b8"
                })),
        )
}

fn section_toggle(
    key: &'static str,
    expanded: bool,
    theme: ThemeStyle<'_>,
    toggle: fn(&mut State),
) -> El {
    let label = if expanded { "Show less" } else { "Show more" };
    row()
        .key(key)
        .role("button")
        .label(label)
        .w_full()
        .h(crate::design::SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(10.0)
        .radius(8.0)
        .hover(theme.color("#282828"))
        .on_press(toggle)
        .child(el().size(15.0, 15.0))
        .child(
            text(label)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        )
}

fn sidenav_action(
    key: &'static str,
    label: &'static str,
    mark: &'static Icon,
    kind: SetupKind,
    theme: ThemeStyle<'_>,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .w_full()
        .h(SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(12.0)
        .radius(8.0)
        .fill(Color::TRANSPARENT)
        .hover(theme.color("#282828"))
        .child(icon(mark, 16.0).color(theme.color("#bdbdbd")))
        .child(
            text(label)
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#dddddd")),
        )
        .on_press(move |state: &mut State| open_setup(state, kind))
}

pub(crate) fn sidenav(state: &State, width: f32, theme: ThemeStyle<'_>) -> El {
    let scroll_watch = state.sidenav_scrolls.automations.clone();
    let scroll_bar = scroll_watch.clone();
    let mut list = col().w_full().gap(2.0);
    let future: Vec<_> = state
        .automations
        .jobs
        .iter()
        .filter(|job| !job.canceled)
        .collect();
    let active: Vec<_> = state
        .automations
        .runs
        .iter()
        .filter(|run| run.status == AutomationRunStatus::Active as i32)
        .collect();
    let past: Vec<_> = state
        .automations
        .runs
        .iter()
        .filter(|run| run.status != AutomationRunStatus::Active as i32)
        .collect();
    if state.automations.list == AutomationList::Active && active.is_empty() {
        list = list.child(empty_section("Active", theme));
    }
    for run in active
        .iter()
        .take(if state.automations.list != AutomationList::Active {
            0
        } else if state.automations.active_expanded {
            usize::MAX
        } else {
            5
        })
    {
        list = list.child(run_row(
            run,
            true,
            state.automations.selected_run_id.as_deref() == Some(run.id.as_str()),
            theme,
        ));
    }
    if state.automations.list == AutomationList::Active && active.len() > 5 {
        list = list.child(section_toggle(
            "automations-active-toggle",
            state.automations.active_expanded,
            theme,
            |state| state.automations.active_expanded = !state.automations.active_expanded,
        ));
    }
    if state.automations.list == AutomationList::Future && future.is_empty() {
        list = list.child(empty_section("Future", theme));
    }
    for job in future
        .iter()
        .take(if state.automations.list != AutomationList::Future {
            0
        } else if state.automations.future_expanded {
            usize::MAX
        } else {
            5
        })
    {
        list = list.child(list_row(
            job,
            true,
            state.automations.selected_id.as_deref() == Some(job.id.as_str()),
            theme,
        ));
    }
    if state.automations.list == AutomationList::Future && future.len() > 5 {
        list = list.child(section_toggle(
            "automations-future-toggle",
            state.automations.future_expanded,
            theme,
            |state| state.automations.future_expanded = !state.automations.future_expanded,
        ));
    }
    if state.automations.list == AutomationList::Past && past.is_empty() {
        list = list.child(empty_section("Past", theme));
    }
    for run in past
        .iter()
        .take(if state.automations.list != AutomationList::Past {
            0
        } else if state.automations.past_expanded {
            usize::MAX
        } else {
            5
        })
    {
        list = list.child(run_row(
            run,
            false,
            state.automations.selected_run_id.as_deref() == Some(run.id.as_str()),
            theme,
        ));
    }
    if state.automations.list == AutomationList::Past && past.len() > 5 {
        list = list.child(section_toggle(
            "automations-past-toggle",
            state.automations.past_expanded,
            theme,
            |state| state.automations.past_expanded = !state.automations.past_expanded,
        ));
    }
    col()
        .key("automations-sidenav")
        .role("navigation")
        .label("Automations sidebar")
        .w(width)
        .h_full()
        .pl(12.0)
        .pt(10.0)
        .child(
            col()
                .w(width - 24.0)
                .mb(5.0)
                .gap(2.0)
                .child(sidenav_action(
                    "automations-schedule-job",
                    "Schedule a Job",
                    &AUTOMATIONS,
                    SetupKind::Schedule,
                    theme,
                ))
                .child(sidenav_action(
                    "automations-listen-event",
                    "Listen for Event",
                    &AUTOMATION_ACTIVE,
                    SetupKind::Listener,
                    theme,
                )),
        )
        .child(
            row()
                .key("automations-runs-row")
                .w(width - 24.0)
                .h(28.0)
                .center_y()
                .child(
                    row()
                        .key("automations-list-control")
                        .role("button")
                        .label(format!(
                            "Choose automation list: {}",
                            state.automations.list.label()
                        ))
                        .h(26.0)
                        .px(8.0)
                        .center_y()
                        .gap(6.0)
                        .radius(8.0)
                        .continuous_corners()
                        .fill(
                            if state.selection_menu == Some(SelectionMenu::AutomationList) {
                                theme.color("#303030")
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .hover(theme.color("#414141"))
                        .child(
                            text(state.automations.list.label())
                                .font(ui_font(13.0, 400.0))
                                .color(theme.color("#969696")),
                        )
                        .child(
                            icon(
                                if state.selection_menu == Some(SelectionMenu::AutomationList) {
                                    &CHEVRON_UP
                                } else {
                                    &CHEVRON_DOWN
                                },
                                13.0,
                            )
                            .color(theme.color("#969696")),
                        )
                        .on_press(|state: &mut State| {
                            toggle_selection_menu(state, SelectionMenu::AutomationList)
                        }),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("automations-search-runs")
                        .role("button")
                        .label("Search runs unavailable")
                        .size(26.0, 26.0)
                        .center()
                        .radius(8.0)
                        .continuous_corners()
                        .child(icon(&SEARCH, 15.0).color(theme.color("#777777"))),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .key(scroll_watch.key())
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .pr(12.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                        .on_wheel(|state: &mut State, event, tx| {
                            state.sidenav_scrolls.automations.wheel(event, tx)
                        })
                        .child(list),
                )
                .child(scroll_bar.bar(theme)),
        )
}

fn empty_section(label: &str, theme: ThemeStyle<'_>) -> El {
    row()
        .key(format!("automations-{label}-empty"))
        .inert()
        .w_full()
        .h(crate::design::SIDENAV_ROW_HEIGHT)
        .px(4.0)
        .center_y()
        .gap(10.0)
        .child(el().size(15.0, 15.0))
        .child(
            text(format!("No {label} Runs"))
                .key(format!("automations-{label}-empty-label"))
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#777777")),
        )
}

fn repeat_label(preset: &str) -> &'static str {
    match preset {
        "minute" => "Every minute",
        "hour" => "Every hour",
        "day" => "Every day",
        "week" => "Every week",
        "month" => "Every month",
        _ => "Unknown",
    }
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let mut body = col().w_full().gap(crate::design::PAGE_GAP);
    if let Some(job) = selected_job(state) {
        let workspace = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == job.workspace_id)
            .map_or("Workspace unavailable", |workspace| workspace.name.as_str());
        let schedule_label = if job.kind == "event" {
            "Web event listener".to_owned()
        } else if !job.repeat_preset.is_empty() {
            repeat_label(&job.repeat_preset).to_owned()
        } else if let Some(at) = job.schedule.strip_prefix("at:") {
            format!("One time · {at}")
        } else {
            format!("{} UTC", job.schedule)
        };
        let schedule = if job.canceled {
            schedule_label
        } else {
            format!(
                "{} · {}: {}",
                schedule_label,
                if job.kind == "event" {
                    "Next check"
                } else {
                    "Next occurrence"
                },
                format_time(job.next_run_at_ms)
            )
        };
        let mut card = col()
            .w_full()
            .max_w(760.0)
            .padding(24.0)
            .radius(crate::design::CARD_RADIUS)
            .fill(theme.color("#191919"))
            .border(1.0, theme.color("#2a2a2a"))
            .gap(16.0)
            .child(
                text(job.title.clone())
                    .key("automations-job-title")
                    .font(ui_font(20.0, 550.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text(schedule)
                    .font(ui_font(14.0, 400.0))
                    .color(theme.color("#b8b8b8")),
            )
            .child(
                text(format!("Workspace: {workspace}"))
                    .font(ui_font(14.0, 400.0))
                    .color(theme.color("#b8b8b8")),
            );
        if !job.last_error.is_empty() {
            card = card.child(
                text(job.last_error.clone())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#e07676")),
            );
        }
        if !job.listener_rule.is_empty() {
            card = card.child(
                text(job.listener_rule.clone())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#969696"))
                    .wrap(),
            );
        }
        body = body.child(card);
        if job.canceled {
            body = body.child(
                text(if job.kind == "event" {
                    "This listener has been stopped."
                } else {
                    "This job has been canceled."
                })
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
            );
        } else if job.kind == "event" || job.schedule.starts_with("at:") {
            body = body.child(
                form_button(
                    if job.kind == "event" {
                        "Stop Listener"
                    } else {
                        "Cancel Job"
                    },
                    theme,
                )
                .key("automations-cancel-series")
                .on_press(|s: &mut State| s.automations.confirm_series = Some(true)),
            );
        } else {
            body = body.child(
                row()
                    .gap(10.0)
                    .child(
                        form_button("Cancel Occurrence", theme)
                            .key("automations-cancel-occurrence")
                            .on_press(|s: &mut State| s.automations.confirm_series = Some(false)),
                    )
                    .child(
                        form_button("Cancel Series", theme)
                            .key("automations-cancel-series")
                            .on_press(|s: &mut State| s.automations.confirm_series = Some(true)),
                    ),
            );
        }
    } else if let Some(run) = selected_run(state) {
        body = body.child(
            text(run.title.clone())
                .font(ui_font(20.0, 550.0))
                .color(theme.color("#eeeeee")),
        );
        let message = match AutomationRunStatus::try_from(run.status) {
            Ok(AutomationRunStatus::Active) => {
                "This job is running. Its session will open after the first turn is saved."
            }
            Ok(AutomationRunStatus::Failed | AutomationRunStatus::Interrupted) => {
                run.error.as_str()
            }
            _ => "This job has completed.",
        };
        body = body.child(
            text(message.to_owned())
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#b8b8b8")),
        );
    } else if state.automations.loading {
        body = body.child(
            text("Loading jobs…")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    } else if !matches!(state.connection, ConnectionStatus::Connected { .. }) {
        body = body.child(
            text("Connect the app-server to load jobs.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#dca15f")),
        );
    } else if state.automations.jobs.is_empty() {
        body = body.child(
            crate::design::empty_state(&AUTOMATIONS, "Keep research moving", "Schedule a recurring research session. Upcoming runs and completed work stay organized here.", theme),
        );
    } else {
        body = body.child(
            text("Select a future job to view its schedule.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    if !state.automations.error.is_empty() {
        body = body.child(
            text(state.automations.error.clone())
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    vec![body]
}

fn format_time(ms: u64) -> String {
    let now = now_ms();
    if ms <= now {
        return "pending".to_owned();
    }
    let minutes = (ms - now).div_ceil(60_000);
    if minutes < 60 {
        format!("in {minutes}m")
    } else if minutes < 1_440 {
        format!("in {}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("in {}d {}h", minutes / 1_440, (minutes / 60) % 24)
    }
}

pub(crate) fn confirmation(state: &State, theme: ThemeStyle<'_>) -> Option<[El; 2]> {
    let series = state.automations.confirm_series?;
    let job = selected_job(state)?;
    let one_time = job.schedule.starts_with("at:");
    let title = if job.kind == "event" {
        "Stop Listener?"
    } else if one_time {
        "Cancel Job?"
    } else if series {
        "Cancel Series?"
    } else {
        "Cancel Occurrence?"
    };
    let body = text(if job.kind == "event" {
        "The listener will stop checking for events."
    } else if one_time {
        "The scheduled run will be canceled."
    } else if series {
        "Future occurrences in this series will be canceled."
    } else {
        "The next occurrence will be skipped."
    })
    .font(ui_font(14.0, 400.0))
    .color(theme.color("#b8b8b8"));
    let mut confirm = crate::modal_dialog::footer_button(
        if state.automations.busy {
            "Canceling…"
        } else {
            "Confirm Cancel"
        },
        theme,
    )
    .key("automations-cancel-confirm");
    if series {
        confirm = confirm
            .fill(theme.color("#e07676").alpha(0.14))
            .hover(theme.color("#e07676").alpha(0.22));
    }
    if !state.automations.busy {
        confirm = confirm.on_press(start_cancel);
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            crate::modal_dialog::footer_button("Keep Job", theme)
                .on_press(|s: &mut State| s.automations.confirm_series = None),
        )
        .child(confirm);
    Some(crate::modal_dialog::render(
        crate::modal_dialog::DialogSpec {
            key: "automations-cancel-dialog",
            title,
            width: 450.0,
            focus_return: if series {
                "automations-cancel-series"
            } else {
                "automations-cancel-occurrence"
            },
        },
        body,
        actions,
        theme,
        |s: &mut State| s.automations.confirm_series = None,
    ))
}

pub(crate) fn setup_workspace_menu(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if state.automations.setup.is_none() || !state.automations.setup_workspace_open {
        return None;
    }
    let mut items = col().w_full().gap(2.0);
    if state.workspaces.is_empty() {
        items = items.child(
            row().h(34.0).px(10.0).center_y().child(
                text("No workspaces")
                    .font(ui_font(13.5, 400.0))
                    .color(theme.color("#969696")),
            ),
        );
    }
    for workspace in &state.workspaces {
        let id = workspace.id.clone();
        let selected = state.automations.setup_workspace_id.as_deref() == Some(id.as_str());
        items = items.child(
            row()
                .key(format!("automations-setup-workspace-option-{id}"))
                .role("menuitemradio")
                .checked(selected)
                .label(workspace.name.clone())
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .radius(7.0)
                .hover(theme.color("#424242"))
                .on_press(move |s: &mut State| {
                    s.automations.setup_workspace_id = Some(id.clone());
                    s.automations.setup_workspace_open = false;
                })
                .child(
                    text(workspace.name.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .font(ui_font(13.5, if selected { 550.0 } else { 400.0 }))
                        .color(theme.color("#eeeeee")),
                )
                .child(if selected {
                    icon(&CHECK, 14.0).color(theme.color("#c8c8c8"))
                } else {
                    el().size(14.0, 14.0)
                }),
        );
    }
    let height = (state.workspaces.len().max(1) as f32 * 36.0 + 12.0).min(288.0);
    Some(
        in_place_menu::popup_surface(
            col()
                .key("automations-setup-workspace-menu")
                .role("menu")
                .label("Workspaces")
                .w(240.0)
                .h(height)
                .min_h(0.0)
                .padding(6.0)
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(items),
                ),
            theme.color("#242424"),
        )
        .anchored_fit(
            "automations-setup-workspace",
            Side::Bottom,
            Align::Start,
            6.0,
        )
        .modal(true, |s: &mut State| {
            s.automations.setup_workspace_open = false
        }),
    )
}

pub(crate) fn setup_model_menu(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if state.automations.setup.is_none() || !state.automations.setup_model_open {
        return None;
    }
    let groups = crate::new_research::model_groups(state);
    let active_index = state
        .automations
        .setup_model_provider
        .as_ref()
        .and_then(|provider| {
            groups.iter().position(|group| {
                crate::new_research::same_model_provider(&group.provider, provider)
            })
        })
        .unwrap_or(0);
    let mut providers = col().w_full().gap(2.0);
    for (index, group) in groups.iter().enumerate() {
        let provider = group.provider.clone();
        providers = providers.child(
            row()
                .key(format!("automations-setup-provider-{index}"))
                .role("menuitem")
                .label(group.label.clone())
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .gap(6.0)
                .radius(7.0)
                .fill(if index == active_index {
                    theme.color("#383838")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#424242"))
                .on_hover({
                    let provider = provider.clone();
                    move |s: &mut State| s.automations.setup_model_provider = Some(provider.clone())
                })
                .on_press(move |s: &mut State| {
                    s.automations.setup_model_provider = Some(provider.clone())
                })
                .child(
                    text(group.label.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .font(ui_font(
                            13.5,
                            if index == active_index { 550.0 } else { 400.0 },
                        ))
                        .color(theme.color("#eeeeee")),
                )
                .child(icon(&CHEVRON_RIGHT, 13.0).color(theme.color("#969696"))),
        );
    }
    let mut models = col().w_full().gap(2.0);
    if let Some(group) = groups.get(active_index) {
        for (index, (selection, name)) in group.models.iter().enumerate() {
            let selection = selection.clone();
            let selected = state.automations.setup_model.as_ref() == Some(&selection);
            models = models.child(
                row()
                    .key(format!("automations-setup-model-option-{index}"))
                    .role("menuitemradio")
                    .checked(selected)
                    .label(name.clone())
                    .w_full()
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .gap(6.0)
                    .radius(7.0)
                    .hover(theme.color("#424242"))
                    .on_press(move |s: &mut State| {
                        s.automations.setup_model = Some(selection.clone());
                        s.automations.setup_model_provider = Some(selection.clone());
                        s.automations.setup_model_open = false;
                    })
                    .child(
                        text(name.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .fade_truncate()
                            .font(ui_font(13.5, if selected { 550.0 } else { 400.0 }))
                            .color(theme.color("#eeeeee")),
                    )
                    .child(if selected {
                        icon(&CHECK, 14.0).color(theme.color("#c8c8c8"))
                    } else {
                        el().size(14.0, 14.0)
                    }),
            );
        }
    } else {
        models = models.child(
            row().h(34.0).px(10.0).center_y().child(
                text("No models available")
                    .font(ui_font(13.5, 400.0))
                    .color(theme.color("#969696")),
            ),
        );
    }
    let provider_height = (groups.len().max(1) as f32 * 36.0 + 12.0).min(300.0);
    let model_height = (groups
        .get(active_index)
        .map_or(1, |group| group.models.len()) as f32
        * 36.0
        + 12.0)
        .min(300.0);
    let providers = in_place_menu::popup_surface(
        col()
            .key("automations-setup-model-providers")
            .role("menu")
            .label("Model providers")
            .w(180.0)
            .h(provider_height)
            .min_h(0.0)
            .padding(6.0)
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(providers),
            ),
        theme.color("#242424"),
    );
    let models = in_place_menu::popup_surface(
        col()
            .key("automations-setup-model-options")
            .role("menu")
            .label("Models")
            .w(250.0)
            .h(model_height)
            .min_h(0.0)
            .padding(6.0)
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(models),
            ),
        theme.color("#242424"),
    );
    Some(
        row()
            .key("automations-setup-model-menu")
            .role("menu")
            .label("Choose a model")
            .w(436.0)
            .h(provider_height.max(model_height))
            .min_h(0.0)
            .gap(6.0)
            .anchored_fit("automations-setup-model", Side::Bottom, Align::Start, 6.0)
            .modal(true, |s: &mut State| s.automations.setup_model_open = false)
            .child(providers.self_start())
            .child(models.self_start()),
    )
}

pub(crate) fn setup_dialog(state: &State, theme: ThemeStyle<'_>) -> Option<[El; 2]> {
    let kind = state.automations.setup?;
    let color = |value| theme.color(value);
    let workspace_name = state
        .automations
        .setup_workspace_id
        .as_deref()
        .and_then(|id| state.workspaces.iter().find(|workspace| workspace.id == id))
        .map_or("Choose a workspace", |workspace| workspace.name.as_str());
    let models = crate::new_research::available_models(state);
    let model_name = state
        .automations
        .setup_model
        .as_ref()
        .and_then(|selected| models.iter().find(|(model, _)| model == selected))
        .map_or("Choose a model", |(_, name)| name.as_str());
    let workspace = selection_button(
        workspace_name,
        state.automations.setup_workspace_open,
        |s: &mut State| {
            s.automations.setup_workspace_open = !s.automations.setup_workspace_open;
            s.automations.setup_model_open = false;
        },
        theme,
    )
    .key("automations-setup-workspace")
    .w(220.0);
    let model = selection_button(
        model_name,
        state.automations.setup_model_open,
        |s: &mut State| {
            s.automations.setup_model_open = !s.automations.setup_model_open;
            s.automations.setup_workspace_open = false;
            s.automations.setup_model_provider = s.automations.setup_model.clone().or_else(|| {
                crate::new_research::model_groups(s)
                    .first()
                    .map(|group| group.provider.clone())
            });
        },
        theme,
    )
    .key("automations-setup-model")
    .w(220.0);
    let prompt = col()
        .w_full()
        .py(14.0)
        .gap(8.0)
        .child(
            text("Prompt")
                .font(form_label_font())
                .color(color("#e2e2e2")),
        )
        .child(
            text(if kind == SetupKind::Schedule {
                "Instructions for each scheduled run."
            } else {
                "Describe the web or API event and the work to start when it occurs."
            })
            .font(ui_font(14.0, 400.0))
            .color(color("#969696"))
            .wrap(),
        )
        .child(
            auto_grow(
                text_input(&state.automations.setup_prompt, ui_font(14.0, 400.0))
                    .key("automations-setup-prompt")
                    .label("Instructions")
                    .w_full()
                    .color(color("#e2e2e2"))
                    .placeholder(
                        if kind == SetupKind::Schedule {
                            "What should the agent do?"
                        } else {
                            "What web event should trigger the agent? Include the exact URL."
                        },
                        color("#888888"),
                    )
                    .on_edit(|s: &mut State| &mut s.automations.setup_prompt)
                    .on_submit(|s: &mut State, _| s.automations.setup_prompt.insert("\n")),
                3,
                7,
            )
            .min_h(104.0)
            .padding(10.0)
            .radius(8.0)
            .continuous_corners()
            .fill(color("#282828")),
        );
    let mut rows = vec![
        row_with_control(
            "Workspace",
            "The workspace this automation can access.",
            workspace,
            theme,
        ),
        prompt,
        row_with_control(
            "Model",
            "The agent model used for this automation.",
            model,
            theme,
        ),
    ];
    if kind == SetupKind::Schedule {
        rows.push(row_with_control(
            "Schedule",
            "UTC cron: 0 9 * * 1-5. One time: at:2035-01-02T09:00:00-05:00.",
            field(
                &state.automations.setup_schedule,
                "automations-setup-schedule",
                "Schedule",
                "0 9 * * *",
                theme,
                |s| &mut s.automations.setup_schedule,
            )
            .w(260.0),
            theme,
        ));
        rows.push(row_with_control(
            "Time limit",
            "Maximum runtime in minutes. Leave empty for no limit.",
            field(
                &state.automations.setup_time_limit,
                "automations-setup-time-limit",
                "Time limit",
                "No limit",
                theme,
                |s| &mut s.automations.setup_time_limit,
            )
            .w(150.0),
            theme,
        ));
    }
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(settings_form_card(rows, theme));
    if kind == SetupKind::Listener {
        body = body.child(
            text("The first test records a baseline. Later matching values start a session.")
                .font(ui_font(12.0, 400.0))
                .color(color("#969696"))
                .wrap(),
        );
    }
    if !state.automations.setup_error.is_empty() {
        body = body.child(
            text(state.automations.setup_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(color("#e07676"))
                .wrap(),
        );
    }
    let action_label = match (kind, state.automations.busy) {
        (SetupKind::Schedule, true) => "Scheduling…",
        (SetupKind::Schedule, false) => "Schedule Job",
        (SetupKind::Listener, true) => "Building & Testing…",
        (SetupKind::Listener, false) => "Build & Test Listener",
    };
    let mut action =
        crate::modal_dialog::footer_button(action_label, theme).key("automations-setup-submit");
    if !state.automations.busy {
        action = action.on_press(start_setup);
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(crate::modal_dialog::footer_button("Cancel", theme).on_press(close_setup))
        .child(action);
    Some(crate::modal_dialog::render(
        crate::modal_dialog::DialogSpec {
            key: "automations-setup-dialog",
            title: if kind == SetupKind::Schedule {
                "Schedule a Job"
            } else {
                "Listen for Event"
            },
            width: 600.0,
            focus_return: if kind == SetupKind::Schedule {
                "automations-schedule-job"
            } else {
                "automations-listen-event"
            },
        },
        body,
        actions,
        theme,
        close_setup,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn click(runtime: &mut Runtime<State>, key: &str) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.2);
    }

    #[test]
    fn setup_forms_use_tiered_model_and_workspace_menus() {
        for (variant, kind) in [
            ("automations-schedule", SetupKind::Schedule),
            ("automations-listener", SetupKind::Listener),
        ] {
            let mut state = crate::visual_preview::fixture(variant);
            state.auth_status[crate::Provider::Anthropic.index()].api_key = true;
            state.model_catalogs
                [crate::catalog_index(crate::Provider::Anthropic, crate::AuthMethod::ApiKey)] =
                Some(crate::ModelCatalog {
                    models: vec![crate::provider_models::ModelEntry {
                        id: "example-alternate".into(),
                        name: "Example Alternate Model".into(),
                    }],
                    lead: "example-alternate".into(),
                    small: "example-alternate".into(),
                });
            let mut runtime =
                Runtime::new(state, crate::view, (1280.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert_eq!(runtime.state.automations.setup, Some(kind));
            assert!(runtime.find("automations-setup-prompt").is_some());
            assert!(runtime.find("automations-setup-model").is_some());
            assert_eq!(
                runtime.find("automations-setup-schedule").is_some(),
                kind == SetupKind::Schedule
            );

            click(&mut runtime, "automations-setup-model");
            assert!(runtime.find("automations-setup-model-providers").is_some());
            assert!(runtime.find("automations-setup-model-options").is_some());
            let (x, y) = runtime.find("automations-setup-provider-1").unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.2);
            assert_eq!(
                runtime
                    .state
                    .automations
                    .setup_model_provider
                    .as_ref()
                    .map(|model| model.provider),
                Some(crate::Provider::Anthropic)
            );
            click(&mut runtime, "automations-setup-model-option-0");
            assert_eq!(
                runtime
                    .state
                    .automations
                    .setup_model
                    .as_ref()
                    .map(|model| model.id.as_str()),
                Some("example-alternate")
            );
            click(&mut runtime, "automations-setup-model");
            let (x, y) = runtime.find("automations-setup-provider-0").unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(0.2);
            click(&mut runtime, "automations-setup-model-option-1");
            assert_eq!(
                runtime
                    .state
                    .automations
                    .setup_model
                    .as_ref()
                    .map(|model| model.id.as_str()),
                Some("example-small")
            );
            assert!(!runtime.state.automations.setup_model_open);

            click(&mut runtime, "automations-setup-workspace");
            assert!(runtime.find("automations-setup-workspace-menu").is_some());
            let workspace_id = runtime.state.workspaces[1].id.clone();
            click(
                &mut runtime,
                &format!("automations-setup-workspace-option-{workspace_id}"),
            );
            assert_eq!(
                runtime.state.automations.setup_workspace_id.as_deref(),
                Some(workspace_id.as_str())
            );
            assert!(!runtime.state.automations.setup_workspace_open);
        }
    }
}
