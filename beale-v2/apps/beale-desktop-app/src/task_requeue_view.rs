//! Retain uncertain requeue requests independently of detail navigation.
use super::*;
#[derive(Default)]
pub(super) struct RequeueState {
    pending: Option<client::requeue::Request>,
    busy: bool,
    error: String,
}
pub(super) fn pending(state: &State, id: &str) -> bool {
    state
        .tasks
        .requeues
        .get(id)
        .is_some_and(|c| c.pending.is_some())
}
fn submit(state: &mut State, task: Task) {
    if cancellation::pending(state, &task.id)
        || state
            .tasks
            .compute_edits
            .get(&task.id)
            .is_some_and(|e| e.pending.is_some())
    {
        return;
    }
    let requeue = state.tasks.requeues.entry(task.id.clone()).or_default();
    if requeue.busy {
        return;
    }
    let request = requeue
        .pending
        .clone()
        .unwrap_or_else(|| client::requeue::Request {
            version: client::VERSION,
            workspace_id: task.workspace_id.clone(),
            task_id: task.id.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            expected_revision: task.revision,
        });
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        requeue.error = "App server connection unavailable.".into();
        return;
    };
    requeue.pending = Some(request.clone());
    requeue.busy = true;
    requeue.error.clear();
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
            .and_then(|rt| rt.block_on(crate::task_client::requeue(&request)));
        handle.update(move |state, _| {
            let Some(requeue) = state.tasks.requeues.get_mut(&request.task_id) else {
                return;
            };
            if requeue.pending.as_ref() != Some(&request) {
                return;
            }
            requeue.busy = false;
            match result {
                Ok(receipt) => {
                    requeue.pending = None;
                    requeue.error.clear();
                    state.tasks.compute_edits.remove(&request.task_id);
                    state.tasks.cancellations.remove(&request.task_id);
                    if let Some(TaskObservation::Detail { task, .. }) =
                        &mut state.tasks.detail.value
                        && task.id == request.task_id
                        && task.workspace_id == request.workspace_id
                    {
                        task.status = TaskStatus::Queued;
                        task.revision = receipt.revision;
                        task.status_reason = Some("Waiting for harness allocation.".into());
                        state.tasks.detail.can_requeue = false;
                        state.tasks.detail.can_cancel = false;
                        if let Some(compute) = &mut state.tasks.detail.compute {
                            compute.editable = false;
                        }
                    }
                }
                Err(error) => {
                    requeue.error = error.message;
                    if error.uncommitted {
                        requeue.pending = None;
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
        .requeues
        .get(&task.id)
        .is_some_and(|c| c.pending.is_some() || !c.error.is_empty())
        || (!cancellation::pending(state, &task.id)
            && state.tasks.detail.can_requeue
            && matches!(task.status, TaskStatus::Cancelled | TaskStatus::Failed)
            && !state
                .tasks
                .compute_edits
                .get(&task.id)
                .is_some_and(|e| e.pending.is_some()))
}
pub(super) fn control(state: &State, task: &Task, theme: ThemeStyle<'_>) -> El {
    let mut result = col().gap(6.0);
    let requeue = state.tasks.requeues.get(&task.id);
    if let Some(requeue) = requeue
        && !requeue.error.is_empty()
    {
        result = result.child(copy(&requeue.error, theme));
    }
    if let Some(requeue) = requeue
        && requeue.pending.is_some()
    {
        return result.child(if requeue.busy {
            copy("Requeueing task…", theme)
        } else {
            let task = task.clone();
            form_button("Retry requeue", theme)
                .key("task-requeue-retry")
                .on_press(move |s| submit(s, task.clone()))
        });
    }
    if !cancellation::pending(state, &task.id)
        && state.tasks.detail.can_requeue
        && matches!(task.status, TaskStatus::Cancelled | TaskStatus::Failed)
        && !state
            .tasks
            .compute_edits
            .get(&task.id)
            .is_some_and(|e| e.pending.is_some())
    {
        let task = task.clone();
        result = result.child(
            form_button("Requeue Task", theme)
                .key("task-requeue")
                .on_press(move |s| submit(s, task.clone())),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task(state: &State) -> &Task {
        let Some(TaskObservation::Detail { task, .. }) = &state.tasks.detail.value else {
            panic!("detail")
        };
        task
    }
    fn status(state: &mut State, status: TaskStatus) {
        let Some(TaskObservation::Detail { task, .. }) = &mut state.tasks.detail.value else {
            panic!("detail")
        };
        task.status = status;
    }
    fn view(state: &State, _: &mut rune::Cx<State>) -> El {
        col()
            .child(control(state, task(state), state.appearance.style()))
            .child(cancellation::control(
                state,
                task(state),
                state.appearance.style(),
            ))
            .child(compute_control(
                state,
                task(state),
                state.appearance.style(),
            ))
    }
    #[test]
    fn requeue_action_requires_terminal_eligibility_and_retains_uncertain_retry() {
        let mut state = State::default();
        super::super::preview_requeue(&mut state);
        let original = task(&state).clone();
        let mut rt = rune::Runtime::new(state, view, (800.0, 600.0), rune::Env::new(true, 1.0));
        for status_value in [TaskStatus::Failed, TaskStatus::Cancelled] {
            rt.update(|s, _| status(s, status_value));
            rt.frame(0.0);
            assert!(rt.find("task-requeue").is_some());
        }
        for status_value in [
            TaskStatus::Planned,
            TaskStatus::Queued,
            TaskStatus::Running,
            TaskStatus::Blocked,
            TaskStatus::Completed,
            TaskStatus::Invalidated,
        ] {
            rt.update(|s, _| status(s, status_value));
            rt.frame(1.0);
            assert!(rt.find("task-requeue").is_none());
        }
        rt.update(|s, _| {
            status(s, TaskStatus::Failed);
            s.tasks.detail.can_requeue = false;
        });
        rt.frame(2.0);
        assert!(rt.find("task-requeue").is_none());
        let request = client::requeue::Request {
            version: client::VERSION,
            workspace_id: original.workspace_id.clone(),
            task_id: original.id.clone(),
            operation_id: "requeue-example".into(),
            expected_revision: original.revision,
        };
        rt.update(|s, _| {
            s.tasks.requeues.insert(
                original.id.clone(),
                RequeueState {
                    pending: Some(request.clone()),
                    busy: true,
                    error: String::new(),
                },
            );
        });
        rt.frame(3.0);
        assert!(rt.find("task-requeue-retry").is_none());
        for status_value in [TaskStatus::Queued, TaskStatus::Running] {
            rt.update(|s, _| {
                status(s, status_value);
                s.tasks.detail.can_cancel = true;
                s.tasks.detail.compute.as_mut().unwrap().editable = true;
                s.tasks.requeues.get_mut(&original.id).unwrap().busy = false;
            });
            rt.frame(4.0);
            assert!(visible(&rt.state, task(&rt.state)));
            assert!(rt.find("task-requeue-retry").is_some());
            assert!(rt.find("task-cancel").is_none());
            assert!(rt.find("task-compute-edit").is_none());
            assert_eq!(
                rt.state.tasks.requeues[&original.id].pending.as_ref(),
                Some(&request)
            );
        }
        rt.update(|s, _| s.tasks.requeues.clear());
        rt.frame(5.0);
        assert!(rt.find("task-requeue-retry").is_none());
    }
    #[test]
    fn compute_request_blocks_new_requeue() {
        let mut state = State::default();
        super::super::preview_requeue(&mut state);
        let original = task(&state).clone();
        state
            .tasks
            .compute_edits
            .entry(original.id.clone())
            .or_default()
            .pending = Some(client::compute::Change {
            version: client::VERSION,
            workspace_id: original.workspace_id.clone(),
            task_id: original.id.clone(),
            operation_id: "edit-example".into(),
            expected_revision: original.revision,
            cluster_id: None,
        });
        assert!(!visible(&state, &original));
        submit(&mut state, original.clone());
        assert!(!pending(&state, &original.id));
        let mut rt = rune::Runtime::new(state, view, (800.0, 600.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("task-requeue").is_none());
    }
}
