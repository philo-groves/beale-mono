//! Retain uncertain cancellation requests independently of detail navigation.
use super::*;
#[derive(Default)]
pub(super) struct CancelState {
    pending: Option<client::cancel::Request>,
    busy: bool,
    error: String,
}
pub(super) fn pending(state: &State, id: &str) -> bool {
    state
        .tasks
        .cancellations
        .get(id)
        .is_some_and(|c| c.pending.is_some())
}
fn submit(state: &mut State, task: Task) {
    if requeue::pending(state, &task.id)
        || state
            .tasks
            .compute_edits
            .get(&task.id)
            .is_some_and(|e| e.pending.is_some())
    {
        return;
    }
    let cancel = state
        .tasks
        .cancellations
        .entry(task.id.clone())
        .or_default();
    if cancel.busy {
        return;
    }
    let request = cancel
        .pending
        .clone()
        .unwrap_or_else(|| client::cancel::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            expected_revision: task.revision,
        });
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        cancel.error = "App server connection unavailable.".into();
        return;
    };
    cancel.pending = Some(request.clone());
    cancel.busy = true;
    cancel.error.clear();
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
            .and_then(|rt| rt.block_on(crate::task_client::cancel(&request)));
        handle.update(move |state, _| {
            let Some(cancel) = state.tasks.cancellations.get_mut(&request.task_id) else {
                return;
            };
            if cancel.pending.as_ref() != Some(&request) {
                return;
            }
            cancel.busy = false;
            match result {
                Ok(receipt) => {
                    cancel.pending = None;
                    cancel.error.clear();
                    state.tasks.compute_edits.remove(&request.task_id);
                    if let Some(TaskObservation::Detail { task, .. }) =
                        &mut state.tasks.detail.value
                        && task.id == request.task_id
                        && task.workspace_id == request.workspace_id
                    {
                        task.status = TaskStatus::Cancelled;
                        task.revision = receipt.revision;
                        task.status_reason = Some("Cancelled before execution started.".into());
                        state.tasks.detail.can_cancel = false;
                        if let Some(compute) = &mut state.tasks.detail.compute {
                            compute.editable = false;
                        }
                    }
                }
                Err(error) => {
                    cancel.error = error.message;
                    if error.uncommitted {
                        cancel.pending = None;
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
    state
        .tasks
        .cancellations
        .get(&task.id)
        .is_some_and(|c| c.pending.is_some() || !c.error.is_empty())
        || (!requeue::pending(state, &task.id)
            && state.tasks.detail.can_cancel
            && matches!(task.status, TaskStatus::Queued | TaskStatus::Blocked)
            && !state
                .tasks
                .compute_edits
                .get(&task.id)
                .is_some_and(|e| e.pending.is_some()))
}
pub(super) fn control(state: &State, task: &Task, theme: ThemeStyle<'_>) -> El {
    let mut result = col().gap(6.0);
    let cancel = state.tasks.cancellations.get(&task.id);
    if let Some(cancel) = cancel
        && !cancel.error.is_empty()
    {
        result = result.child(copy(&cancel.error, theme));
    }
    if let Some(cancel) = cancel
        && cancel.pending.is_some()
    {
        return result.child(if cancel.busy {
            copy("Cancelling task…", theme)
        } else {
            let task = task.clone();
            form_button("Retry cancellation", theme)
                .key("task-cancel-retry")
                .on_press(move |s| submit(s, task.clone()))
        });
    }
    if !requeue::pending(state, &task.id)
        && state.tasks.detail.can_cancel
        && matches!(task.status, TaskStatus::Queued | TaskStatus::Blocked)
        && !state
            .tasks
            .compute_edits
            .get(&task.id)
            .is_some_and(|e| e.pending.is_some())
    {
        let task = task.clone();
        result = result.child(
            form_button("Cancel Task", theme)
                .key("task-cancel")
                .on_press(move |s| submit(s, task.clone())),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_cancel_action_retains_retry_and_fences_other_controls() {
        let mut state = State::default();
        super::super::preview_compute(&mut state);
        state.tasks.compute_edits.clear();
        let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_ref() else {
            panic!("detail")
        };
        let task = (**task).clone();
        fn view(state: &State, _: &mut rune::Cx<State>) -> El {
            let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_ref()
            else {
                panic!("detail")
            };
            col()
                .child(control(state, task, state.appearance.style()))
                .child(compute_control(state, task, state.appearance.style()))
        }
        let mut rt = rune::Runtime::new(state, view, (800.0, 600.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("task-cancel").is_some());
        assert!(rt.find("task-compute-edit").is_some());
        let request = client::cancel::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: "cancel-example".into(),
            expected_revision: task.revision,
        };
        rt.update(|state, _| {
            state.tasks.cancellations.insert(
                task.id.clone(),
                CancelState {
                    pending: Some(request.clone()),
                    busy: true,
                    error: String::new(),
                },
            );
        });
        rt.frame(1.0);
        assert!(rt.find("task-cancel").is_none());
        assert!(rt.find("task-compute-edit").is_none());
        assert!(rt.find("task-cancel-retry").is_none());
        rt.update(|state, _| {
            state.tasks.cancellations.get_mut(&task.id).unwrap().busy = false;
            let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_mut()
            else {
                panic!("detail")
            };
            task.status = TaskStatus::Running;
            task.revision += 2;
            state.tasks.detail.can_cancel = false;
            state.tasks.detail.compute.as_mut().unwrap().editable = false;
        });
        rt.frame(2.0);
        assert!(rt.find("task-cancel-retry").is_some());
        assert_eq!(
            rt.state.tasks.cancellations[&task.id].pending.as_ref(),
            Some(&request)
        );
        rt.update(|state, _| state.tasks.cancellations.clear());
        rt.frame(3.0);
        assert!(rt.find("task-cancel").is_none());
        assert!(rt.find("task-cancel-retry").is_none());
        rt.update(|state, _| {
            let Some(TaskObservation::Detail { task, .. }) = state.tasks.detail.value.as_mut()
            else {
                panic!("detail")
            };
            task.status = TaskStatus::Cancelled;
        });
        rt.frame(4.0);
        assert!(rt.find("task-cancel").is_none());
    }
}
