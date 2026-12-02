use super::*;
use beale_contracts::swarm::artifacts::client as wire;
use std::path::PathBuf;

pub(super) fn example(task: &Task, attempt: &Attempt) -> wire::Item {
    use beale_contracts::swarm::artifacts::{Artifact, Provenance, Source};
    wire::Item {
        directory: true,
        file_name: "example-output".into(),
        agent_label: "worker".into(),
        artifact: Artifact {
            id: "artifact-example".into(),
            evidence_ref: "artifact:artifact-example".into(),
            name: "Example inspection output".into(),
            description: "Synthetic report and supporting files.".into(),
            source: Source::Artifact,
            source_path: "output/example-output".into(),
            entries: 3,
            bytes: 4096,
            created_at_ms: task.updated_at_ms,
            provenance: Provenance {
                workspace_id: task.workspace_id.clone(),
                task_id: Some(task.id.clone()),
                attempt_id: Some(attempt.id.clone()),
                run_id: attempt.run_id.clone(),
                agent_id: attempt.agent_id.clone(),
                assignment_id: attempt.assignment_id.clone(),
                operation_id: "publish-example".into(),
            },
        },
    }
}

#[derive(Default)]
pub(super) struct Artifacts {
    pub items: Vec<wire::Item>,
    pub after: String,
    next: Option<String>,
    back: Vec<String>,
    error: String,
}
impl Artifacts {
    pub fn accept(&mut self, result: Result<wire::Listed, String>) {
        match result {
            Ok(page) => {
                self.items = page.items;
                self.next = page.next;
                self.error.clear();
            }
            Err(error) => self.error = error,
        }
    }
}
#[derive(Default)]
pub(super) struct Download {
    record: Option<crate::task_download_journal::Record>,
    spool: PathBuf,
    restored: bool,
    busy: bool,
    received: u64,
    complete: bool,
    error: String,
}
pub(super) fn restore(
    state: &mut State,
    recovered: Result<Vec<crate::task_download_journal::Recovered>, String>,
) {
    match recovered {
        Ok(records) => {
            for recovered in records {
                let record = recovered.record;
                state
                    .tasks
                    .downloads
                    .entry(record.item.artifact.id.clone())
                    .or_insert_with(|| Download {
                        spool: record.spool(),
                        record: Some(record),
                        received: recovered.received,
                        restored: true,
                        error: "Interrupted download is ready to resume.".into(),
                        ..Default::default()
                    });
            }
        }
        Err(error) => state.tasks.detail.artifacts.error = error,
    }
}
fn start(state: &mut State, item: wire::Item) {
    if !available(state, &item.artifact.provenance.workspace_id) {
        return;
    }
    let Some(download) = state.tasks.downloads.get_mut(&item.artifact.id) else {
        return;
    };
    if download.busy || download.complete {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        download.error = "App server connection unavailable.".into();
        return;
    };
    download.busy = true;
    download.error.clear();
    let Some(record) = download.record.clone() else {
        download.busy = false;
        return;
    };
    let spool = download.spool.clone();
    std::thread::spawn(move || {
        let progress_handle = handle.clone();
        let progress_id = item.artifact.id.clone();
        let progress_spool = spool.clone();
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize download.".to_owned())
            .and_then(|rt| {
                rt.block_on(crate::task_artifact_client::download(
                    &record,
                    move |received| {
                        let id = progress_id.clone();
                        let spool = progress_spool.clone();
                        progress_handle.update(move |state, _| {
                            if let Some(d) = state.tasks.downloads.get_mut(&id)
                                && d.spool == spool
                            {
                                d.received = received;
                            }
                        });
                    },
                ))
            });
        handle.update(move |state, _| {
            if let Some(d) = state.tasks.downloads.get_mut(&item.artifact.id)
                && d.spool == spool
            {
                d.busy = false;
                match result {
                    Ok(()) => d.complete = true,
                    Err(error) => d.error = error,
                }
            }
        });
    });
}
fn choose(state: &mut State, tx: &mut rune::Tx, item: wire::Item) {
    if state
        .tasks
        .downloads
        .get(&item.artifact.id)
        .is_some_and(|d| d.busy)
    {
        return;
    }
    let options = rune::FileDialogOptions {
        title: if item.directory {
            "Download Directory"
        } else {
            "Download File"
        }
        .into(),
        file_name: Some(item.file_name.clone()),
        ..Default::default()
    };
    let directory = item.directory;
    let callback = move |state: &mut State,
                         result: Result<Option<PathBuf>, rune::FileDialogError>,
                         _: &mut rune::Tx| {
        if state.tasks.workspace.as_ref() != Some(&item.artifact.provenance.workspace_id)
            || state.tasks.selected.as_ref() != item.artifact.provenance.task_id.as_ref()
            || !available(state, &item.artifact.provenance.workspace_id)
        {
            return;
        }
        match result {
            Ok(Some(path)) => {
                let destination = if directory {
                    path.join(&item.file_name)
                } else {
                    path
                };
                let record =
                    crate::task_download_journal::Record::new(item.clone(), destination.clone());
                let spool = record.spool();
                if destination.exists() {
                    state.tasks.detail.artifacts.error =
                        "Choose a new destination; an item with that name already exists.".into();
                    return;
                }
                state.tasks.downloads.insert(
                    item.artifact.id.clone(),
                    Download {
                        record: Some(record),
                        spool,
                        ..Default::default()
                    },
                );
                start(state, item.clone());
            }
            Ok(None) => {}
            Err(_) => {
                state.tasks.detail.artifacts.error = "Could not open the download picker.".into()
            }
        }
    };
    if directory {
        tx.open_folder(options, callback);
    } else {
        tx.save_file(options, callback);
    }
}
pub(super) fn view(state: &State, theme: ThemeStyle<'_>) -> El {
    let artifacts = &state.tasks.detail.artifacts;
    let mut view = col()
        .w_full()
        .gap(12.0)
        .child(heading("Published artifacts", theme));
    if !artifacts.error.is_empty() {
        view = view.child(copy(&artifacts.error, theme));
    }
    if artifacts.items.is_empty() {
        view = view.child(copy(
            if state.tasks.detail.loading {
                "Loading artifacts…"
            } else {
                "No published artifacts."
            },
            theme,
        ));
    }
    for item in &artifacts.items {
        let a = &item.artifact;
        let p = &a.provenance;
        let mut entry = card()
            .key(format!("task-artifact-{}", a.id))
            .border(1.0, theme.color("#343434"))
            .child(heading(&a.name, theme))
            .child(copy(&a.description, theme))
            .child(field(
                "Content",
                format!(
                    "{} · {} bytes",
                    if item.directory { "Directory" } else { "File" },
                    a.bytes
                ),
                theme,
            ))
            .child(field(
                "Produced by",
                format!("{} · {}", item.agent_label, p.agent_id),
                theme,
            ))
            .child(field(
                "Attempt",
                p.attempt_id.as_deref().unwrap_or("Unknown"),
                theme,
            ))
            .child(field("Run", &p.run_id, theme));
        let download = state.tasks.downloads.get(&a.id);
        if let Some(d) = download {
            if let Some(record) = &d.record {
                entry = entry.child(field(
                    "Save to",
                    record.destination.to_string_lossy(),
                    theme,
                ));
            }
            if d.busy {
                entry = entry.child(copy(
                    format!("Downloading: {} / {} bytes", d.received, a.bytes),
                    theme,
                ));
            }
            if d.complete {
                entry = entry.child(copy("Download complete.", theme));
            }
            if d.restored && !d.busy && !d.complete {
                entry = entry.child(copy(
                    format!("Saved progress: {} / {} bytes", d.received, a.bytes),
                    theme,
                ));
            }
            if !d.error.is_empty() {
                entry = entry.child(copy(&d.error, theme));
                let item = item.clone();
                entry = entry.child(
                    form_button(
                        if d.restored {
                            "Resume download"
                        } else {
                            "Retry download"
                        },
                        theme,
                    )
                    .key(format!("resume-artifact-{}", item.artifact.id))
                    .on_press(move |state: &mut State| start(state, item.clone())),
                );
            }
        }
        if download.is_none_or(|d| !d.busy && (d.complete || d.error.is_empty())) {
            let item = item.clone();
            entry = entry.child(
                form_button("Download", theme)
                    .key(format!("download-artifact-{}", item.artifact.id))
                    .on_press_tx(move |state: &mut State, tx| choose(state, tx, item.clone())),
            );
        }
        view = view.child(entry);
    }
    let mut pager = row().gap(8.0);
    if !state.tasks.detail.loading {
        if !artifacts.back.is_empty() {
            pager = pager.child(form_button("Previous artifacts", theme).on_press(
                |state: &mut State| {
                    if let Some(cursor) = state.tasks.detail.artifacts.back.pop() {
                        state.tasks.detail.artifacts.after = cursor;
                        load_detail(state);
                    }
                },
            ));
        }
        if let Some(next) = &artifacts.next {
            let next = next.clone();
            pager = pager.child(form_button("More artifacts", theme).on_press(
                move |state: &mut State| {
                    let a = &mut state.tasks.detail.artifacts;
                    a.back.push(a.after.clone());
                    a.after = next.clone();
                    load_detail(state);
                },
            ));
        }
    }
    view.child(pager)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_download_shows_resume_and_refresh_does_not_replace_active_progress() {
        let mut state = State::default();
        super::super::preview(&mut state, false);
        let item = state.tasks.detail.artifacts.items[0].clone();
        let record = crate::task_download_journal::Record::new(
            item,
            std::env::temp_dir().join("example-output"),
        );
        restore(
            &mut state,
            Ok(vec![crate::task_download_journal::Recovered {
                record: record.clone(),
                received: 123,
            }]),
        );
        let view =
            |state: &State, _: &mut rune::Cx<State>| super::view(state, state.appearance.style());
        let mut rt = rune::Runtime::new(state, view, (900.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("resume-artifact-artifact-example").is_some());
        assert!(rt.find("download-artifact-artifact-example").is_none());
        let d = rt
            .state
            .tasks
            .downloads
            .get_mut("artifact-example")
            .unwrap();
        assert!(!d.busy);
        assert_eq!(d.received, 123);
        d.busy = true;
        d.received = 456;
        restore(
            &mut rt.state,
            Ok(vec![crate::task_download_journal::Recovered {
                record,
                received: 123,
            }]),
        );
        let d = &rt.state.tasks.downloads["artifact-example"];
        assert!(d.busy);
        assert_eq!(d.received, 456);
    }
    #[test]
    fn download_picker_preserves_destination_and_ignores_stale_selection() {
        let mut state = State::default();
        super::super::preview(&mut state, false);
        let view =
            |state: &State, _: &mut rune::Cx<State>| super::view(state, state.appearance.style());
        let mut rt = rune::Runtime::new(state, view, (900.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("download-artifact-artifact-example").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0);
        assert!(rt.file_dialog().is_some());
        rt.state.tasks.detail.reset();
        rt.state.tasks.selected = Some("other-task-example".into());
        rt.resolve_file_dialog(Some(std::env::temp_dir())).unwrap();
        rt.frame(1.0);
        assert!(rt.state.tasks.downloads.is_empty());
    }
    #[test]
    fn failed_refresh_retains_artifacts_and_navigation_clears_the_page_only() {
        let mut state = State::default();
        super::super::preview(&mut state, false);
        let original = state.tasks.detail.artifacts.items.clone();
        state
            .tasks
            .detail
            .artifacts
            .accept(Err("Temporary interruption".into()));
        assert_eq!(state.tasks.detail.artifacts.items, original);
        state
            .tasks
            .downloads
            .insert("artifact-example".into(), Download::default());
        state.tasks.detail.reset();
        assert!(state.tasks.detail.artifacts.items.is_empty());
        assert_eq!(state.tasks.downloads.len(), 1);
    }
}
