//! Operator settlement of a stuck execution. The request keeps its identity
//! for Retry until the host confirms or definitively rejects it.
use super::*;
#[derive(Default)]
pub(super) struct AbandonState {
    pending: Option<client::abandon::Request>,
    busy: bool,
    error: String,
}
fn submit(state: &mut State, task: Task) {
    let abandon = state.tasks.abandons.entry(task.id.clone()).or_default();
    if abandon.busy {
        return;
    }
    let request = abandon
        .pending
        .clone()
        .unwrap_or_else(|| client::abandon::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            expected_revision: task.revision,
        });
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        abandon.error = "App server connection unavailable.".into();
        return;
    };
    abandon.pending = Some(request.clone());
    abandon.busy = true;
    abandon.error.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                crate::task_client::SubmitError::from(
                    "Could not initialize task connection.".to_owned(),
                )
            })
            .and_then(|rt| rt.block_on(crate::task_client::abandon(&request)));
        handle.update(move |state, _| {
            let Some(abandon) = state.tasks.abandons.get_mut(&request.task_id) else {
                return;
            };
            if abandon.pending.as_ref() != Some(&request) {
                return;
            }
            abandon.busy = false;
            match result {
                Ok(_) => {
                    abandon.pending = None;
                    abandon.error.clear();
                    if state.tasks.selected.as_deref() == Some(&request.task_id) {
                        state.tasks.detail.can_abandon = false;
                    }
                }
                Err(error) => {
                    abandon.error = error.message;
                    if error.uncommitted {
                        abandon.pending = None;
                    }
                }
            }
            if state.tasks.selected.as_deref() == Some(&request.task_id) {
                state.tasks.detail.generation = state.tasks.detail.generation.wrapping_add(1);
                state.tasks.detail.loading = false;
                load_detail(state);
            }
            state.tasks.sidebar.generation = state.tasks.sidebar.generation.wrapping_add(1);
            state.tasks.sidebar.loading = false;
            load_sidebar(state);
        });
    });
}
pub(super) fn visible(state: &State, task: &Task) -> bool {
    state.tasks.detail.can_abandon
        || state
            .tasks
            .abandons
            .get(&task.id)
            .is_some_and(|a| a.pending.is_some() || !a.error.is_empty())
}
pub(super) fn control(state: &State, task: &Task, theme: ThemeStyle<'_>) -> El {
    let mut result = col().gap(6.0);
    let abandon = state.tasks.abandons.get(&task.id);
    if let Some(abandon) = abandon
        && !abandon.error.is_empty()
    {
        result = result.child(copy(&abandon.error, theme));
    }
    if let Some(abandon) = abandon
        && abandon.pending.is_some()
    {
        return result.child(if abandon.busy {
            copy("Abandoning execution…", theme)
        } else {
            let task = task.clone();
            form_button("Retry abandon", theme)
                .key("task-abandon-retry")
                .on_press(move |s| submit(s, task.clone()))
        });
    }
    if state.tasks.detail.can_abandon {
        let task = task.clone();
        result = result
            .child(copy(
                "This execution is unresolved: its lease expired, an operation outcome is unknown, or a stop was not acknowledged. Abandoning records it as interrupted so the task can be requeued. It does not stop a guest process that is still running.",
                theme,
            ))
            .child(
                form_button("Abandon Execution", theme)
                    .key("task-abandon")
                    .on_press(move |s| submit(s, task.clone())),
            );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abandon_action_appears_only_when_eligible_and_retains_retry() {
        let mut state = State::default();
        super::super::preview_compute(&mut state);
        let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_ref() else {
            panic!("detail")
        };
        let task = (**task).clone();
        fn view(state: &State, _: &mut rune::Cx<State>) -> El {
            let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_ref()
            else {
                panic!("detail")
            };
            let mut result = col();
            if visible(state, task) {
                result = result.child(control(state, task, state.appearance.style()));
            }
            result
        }
        let mut rt = rune::Runtime::new(state, view, (800.0, 600.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("task-abandon").is_none());
        rt.update(|state, _| state.tasks.detail.can_abandon = true);
        rt.frame(1.0);
        assert!(rt.find("task-abandon").is_some());
        let request = client::abandon::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "abandon-example".into(),
            expected_revision: task.revision,
        };
        rt.update(|state, _| {
            state.tasks.detail.can_abandon = false;
            state.tasks.abandons.insert(
                task.id.clone(),
                AbandonState {
                    pending: Some(request.clone()),
                    busy: false,
                    error: String::new(),
                },
            );
        });
        rt.frame(2.0);
        assert!(rt.find("task-abandon").is_none());
        assert!(rt.find("task-abandon-retry").is_some());
        assert_eq!(
            rt.state.tasks.abandons[&task.id].pending.as_ref(),
            Some(&request)
        );
    }
}
