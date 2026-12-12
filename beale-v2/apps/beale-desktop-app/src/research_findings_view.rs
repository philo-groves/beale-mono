use super::*;
use beale_contracts::{
    research::{Command, Details, Record, Request, Response},
    workspace_mode::WorkspaceMode,
};
#[derive(Default)]
pub(super) struct Board {
    pub records: Vec<Record>,
    pub selected: Option<Record>,
    pub history: Vec<beale_contracts::findings::Revision>,
    history_offset: Option<u32>,
    history_busy: bool,
    history_error: String,
    history_generation: u64,
}
pub(super) fn mode(state: &State) -> WorkspaceMode {
    state.workspace_mode()
}
async fn request(
    client: &Client,
    addr: SocketAddr,
    workspace: &str,
    command: Command,
) -> Result<Response, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let mut response = client
        .post(format!("http://{addr}{}", beale_contracts::research::PATH))
        .bearer_auth(token)
        .json(&Request {
            workspace_id: workspace.into(),
            command,
        })
        .send()
        .await
        .map_err(|_| "Could not reach Findings.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!("Findings request failed ({}).", response.status()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read Findings.".to_owned())?
    {
        if bytes.len() + chunk.len() > 2_000_000 {
            return Err("Findings response is too large.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid domain Findings response.".into())
}
fn connection() -> Result<(Client, SocketAddr, tokio::runtime::Runtime), String> {
    Ok((
        crate::workspaces::client()?,
        crate::connection::configured_addr()
            .map_err(|_| "Invalid app-server address.".to_owned())?,
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start Findings connection.".to_owned())?,
    ))
}
pub(super) fn load(state: &mut State, id: uuid::Uuid) {
    let mode = mode(state);
    let board = &mut state.workspace_findings;
    board.generation = board.generation.wrapping_add(1);
    let generation = board.generation;
    board.loading = true;
    board.error.clear();
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        board.loading = false;
        board.error = "Desktop connection is not ready.".into();
        return;
    };
    std::thread::spawn(move || {
        let result = (|| {
            let (client, addr, runtime) = connection()?;
            runtime.block_on(async {
                let mut records = vec![];
                let mut offset = 0;
                loop {
                    match request(
                        &client,
                        addr,
                        &id.to_string(),
                        Command::Query {
                            offset,
                            text: String::new(),
                        },
                    )
                    .await?
                    {
                        Response::Page {
                            records: page,
                            next_offset,
                        } => {
                            if page.iter().any(|r| {
                                r.workspace_id != id.to_string() || r.details.mode() != mode
                            }) {
                                return Err(
                                    "Finding identity does not match this workspace.".into()
                                );
                            }
                            records.extend(page);
                            if records.len() > 10000 {
                                return Err("Findings display limit exceeded.".into());
                            }
                            match next_offset {
                                Some(next) if next > offset => offset = next,
                                None => return Ok(records),
                                _ => return Err("Invalid Findings pagination.".into()),
                            }
                        }
                        _ => return Err("Invalid Findings response.".into()),
                    }
                }
            })
        })();
        handle.update(move |state, _| {
            if state.workspace_id == Some(id) && state.workspace_findings.generation == generation {
                let b = &mut state.workspace_findings;
                b.loading = false;
                match result {
                    Ok(records) => {
                        if let Some(selected) = &b.research.selected {
                            b.research.selected =
                                records.iter().find(|r| r.id == selected.id).cloned();
                        }
                        b.research.records = records;
                        b.loaded = true;
                        b.error.clear();
                    }
                    Err(e) => b.error = e,
                }
            }
        });
    });
}
pub(super) fn create(state: &mut State) {
    let Some(id) = state.workspace_id else {
        return;
    };
    let mode = mode(state);
    let b = &mut state.workspace_findings;
    if b.create_busy || !b.create_open {
        return;
    }
    let title = b.create_title.text.trim().to_owned();
    let summary = b.create_summary.text.trim().to_owned();
    let question = b.create_hypothesis.text.trim().to_owned();
    if title.is_empty()
        || title.len() > 200
        || summary.is_empty()
        || summary.len() > 4000
        || question.is_empty()
        || question.len() > 4000
    {
        b.create_error = "Enter a title, summary, and research question.".into();
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        b.create_error = "Desktop connection is not ready.".into();
        return;
    };
    b.create_busy = true;
    b.create_generation = b.create_generation.wrapping_add(1);
    let generation = b.create_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let (client, addr, runtime) = connection()?;
            match runtime.block_on(request(
                &client,
                addr,
                &id.to_string(),
                Command::Create {
                    title,
                    summary,
                    question,
                },
            ))? {
                Response::Record { record }
                    if record.workspace_id == id.to_string() && record.details.mode() == mode =>
                {
                    Ok(())
                }
                _ => Err("Invalid created finding.".to_owned()),
            }
        })();
        handle.update(move |state, _| {
            if state.workspace_id == Some(id)
                && state.workspace_findings.create_generation == generation
            {
                state.workspace_findings.create_busy = false;
                match result {
                    Ok(()) => {
                        state.workspace_findings.create_open = false;
                        load(state, id);
                    }
                    Err(e) => state.workspace_findings.create_error = e,
                }
            }
        });
    });
}
pub(super) fn toggle(state: &State, theme: ThemeStyle<'_>, labeled: bool) -> El {
    let selected = state.workspace_findings.mode;
    let button = |label, glyph, active| {
        if labeled {
            crate::design::segmented_tab(label, Some(glyph), active, true, theme)
        } else {
            crate::design::segmented_icon_tab(label, glyph, active, theme)
        }
    };
    crate::design::segmented_control(theme)
        .key("domain-findings-toggle")
        .child(
            button("Ledger", &SESSION_SIDENAV, selected == FindingsMode::Ledger)
                .on_press(|s: &mut State| s.workspace_findings.mode = FindingsMode::Ledger),
        )
        .child(
            button("Details", &TRACKING, selected == FindingsMode::Plot)
                .on_press(|s: &mut State| s.workspace_findings.mode = FindingsMode::Plot),
        )
}
fn load_history(state: &mut State) {
    let Some(workspace_id) = state.workspace_id else {
        return;
    };
    let board = &mut state.workspace_findings.research;
    let Some(record) = &board.selected else {
        return;
    };
    if board.history_busy {
        return;
    }
    let id = record.id.clone();
    let offset = if board.history.is_empty() {
        0
    } else if let Some(offset) = board.history_offset {
        offset
    } else {
        return;
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        board.history_error = "Desktop connection is not ready.".into();
        return;
    };
    board.history_busy = true;
    board.history_generation = board.history_generation.wrapping_add(1);
    let generation = board.history_generation;
    std::thread::spawn(move || {
        let result = (|| {
            let (client, addr, runtime) = connection()?;
            match runtime.block_on(request(
                &client,
                addr,
                &workspace_id.to_string(),
                Command::History {
                    id: id.clone(),
                    offset,
                },
            ))? {
                Response::History {
                    revisions,
                    next_offset,
                } if next_offset.is_none_or(|next| next > offset) => Ok((revisions, next_offset)),
                _ => Err("Invalid Findings history response.".to_owned()),
            }
        })();
        handle.update(move |state, _| {
            let board = &mut state.workspace_findings.research;
            if state.workspace_id != Some(workspace_id)
                || board.history_generation != generation
                || !board.selected.as_ref().is_some_and(|r| r.id == id)
            {
                return;
            }
            board.history_busy = false;
            match result {
                Ok((revisions, next_offset)) => {
                    board.history.extend(revisions);
                    board.history_offset = next_offset;
                    board.history_error.clear();
                }
                Err(error) => board.history_error = error,
            }
        });
    });
}
fn domain_lines(record: &Record) -> Vec<(&'static str, String)> {
    let mut lines = vec![("Research question", record.question.clone())];
    match &record.details {
        Details::Mathematics {
            statement,
            assumptions,
            proof,
            proof_obligations,
            counterexample,
        } => {
            lines.extend([
                ("Statement", statement.clone()),
                ("Assumptions", assumptions.join("\n")),
                (
                    "Dependencies",
                    record
                        .dependencies
                        .iter()
                        .map(|d| format!("{} · revision {}", d.id, d.revision))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                ("Proof", proof.clone()),
                ("Open proof obligations", proof_obligations.join("\n")),
                ("Counterexample", counterexample.clone()),
            ]);
        }
        Details::History {
            claim,
            period,
            sources,
            interpretation,
            alternatives,
            contradictions,
        } => {
            lines.extend([
                ("Claim", claim.clone()),
                ("Period", period.clone()),
                (
                    "Sources",
                    sources
                        .iter()
                        .map(|s| {
                            format!(
                                "{}\n{}\nProvenance: {} · Source group: {}",
                                s.reference, s.passage, s.provenance, s.independence_group
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                ),
                ("Interpretation", interpretation.clone()),
                ("Alternatives", alternatives.join("\n")),
                ("Contradictions", contradictions.join("\n")),
            ]);
        }
        Details::Puzzles {
            rules,
            solution,
            steps,
            validity,
            uniqueness,
            optimality,
            search_completeness,
        } => {
            lines.extend([
                ("Rules and constraints", rules.join("\n")),
                ("Candidate solution", solution.clone()),
                ("Steps", steps.join("\n")),
                ("Validity", validity.clone()),
                ("Uniqueness", uniqueness.clone()),
                ("Optimality", optimality.clone()),
                ("Search completeness", search_completeness.clone()),
            ]);
        }
        Details::Investigations {
            claim,
            timeline,
            hypotheses,
            corroboration,
            contradictions,
            conclusion,
        } => {
            lines.extend([
                ("Claim", claim.clone()),
                (
                    "Timeline",
                    timeline
                        .iter()
                        .map(|e| format!("{} · {}\nSource: {}", e.when, e.description, e.source))
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                ),
                ("Hypotheses", hypotheses.join("\n")),
                ("Corroboration", corroboration.clone()),
                ("Contradictions", contradictions.join("\n")),
                ("Conclusion", conclusion.clone()),
            ]);
        }
        Details::Ciphers {
            ciphertext,
            transcription,
            plaintext,
            key,
            transformations,
            verification,
            unresolved_symbols,
            alternatives,
        } => {
            lines.extend([
                ("Original ciphertext", ciphertext.clone()),
                ("Transcription assumptions", transcription.clone()),
                ("Candidate plaintext", plaintext.clone()),
                ("Key", key.clone()),
                ("Transformations", transformations.join("\n")),
                ("Verification", verification.clone()),
                ("Unresolved symbols", unresolved_symbols.join("\n")),
                ("Alternatives", alternatives.join("\n")),
            ]);
        }
    }
    lines
}
pub(super) fn render(state: &State, theme: ThemeStyle<'_>, height: f32) -> El {
    let b = &state.workspace_findings;
    let mut list = col()
        .key("domain-findings-view")
        .w_full()
        .gap(16.0)
        .max_h(height.max(100.0))
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if !b.error.is_empty() {
        list = list
            .child(text(b.error.clone()).wrap().color(theme.color("#e07676")))
            .child(form_button("Retry", theme).on_press(|state: &mut State| {
                if let Some(id) = state.workspace_id {
                    load(state, id);
                }
            }));
    }
    if b.loading && !b.loaded {
        list = list.child(text("Loading findings…"));
    } else if b.research.records.is_empty() {
        list = list.child(
            text(
                "No domain findings yet. Add a research question or ask Beale to investigate one.",
            )
            .wrap(),
        );
    }
    for record in &b.research.records {
        let selected = record.clone();
        let mut card = col()
            .key(format!("domain-finding-{}", record.id))
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .child(text(record.title.clone()).font(ui_font(16.0, 550.0)))
            .child(
                text(format!(
                    "{} · revision {}",
                    record.status_label(),
                    record.revision
                ))
                .font(ui_font(12.0, 400.0)),
            )
            .child(text(record.summary.clone()).wrap());
        if b.mode == FindingsMode::Plot {
            for (label, value) in domain_lines(record) {
                if !value.is_empty() {
                    card = card.child(detail_line(label, &value, theme));
                }
            }
        }
        list = list.child(card.on_press(move |s: &mut State| {
            s.workspace_findings.research.selected = Some(selected.clone());
            s.workspace_findings.research.history.clear();
            s.workspace_findings.research.history_offset = None;
            s.workspace_findings.research.history_error.clear();
            s.workspace_findings.research.history_busy = false;
            s.workspace_findings.research.history_generation = s
                .workspace_findings
                .research
                .history_generation
                .wrapping_add(1);
        }));
    }
    list
}
pub(super) fn dialog(state: &State, theme: ThemeStyle<'_>) -> Option<[El; 2]> {
    let record = state.workspace_findings.research.selected.as_ref()?;
    let mut body = col()
        .w_full()
        .max_h(560.0)
        .gap(12.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(detail_line("Status", record.status_label(), theme));
    for (label, value) in domain_lines(record) {
        body = body.child(detail_line(
            label,
            if value.is_empty() {
                "Not recorded"
            } else {
                &value
            },
            theme,
        ));
    }
    if let Some(a) = &record.assessment {
        body = body
            .child(detail_line("Assessment rationale", &a.rationale, theme))
            .child(detail_line("Limitations", &a.limitations.join("\n"), theme))
            .child(detail_line(
                "Evidence",
                &a.evidence_refs
                    .iter()
                    .map(|r| format!("{} {}", r.reference, r.note.as_deref().unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join("\n"),
                theme,
            ));
    }
    let history = &state.workspace_findings.research;
    if !history.history_error.is_empty() {
        body = body.child(text(history.history_error.clone()).wrap());
    }
    for revision in &history.history {
        body = body.child(detail_line(
            "Revision",
            &format!("{}: {}", revision.number, revision.reason),
            theme,
        ));
        if let Ok(prior) = serde_json::from_str::<Record>(&revision.after_json) {
            body = body.child(detail_line("Recorded status", prior.status_label(), theme));
            for (label, value) in domain_lines(&prior) {
                if !value.is_empty() {
                    body = body.child(detail_line(label, &value, theme));
                }
            }
        }
    }
    if history.history.is_empty() || history.history_offset.is_some() {
        body = body.child(
            form_button(
                if history.history_busy {
                    "Loading history…"
                } else {
                    "Load earlier revisions"
                },
                theme,
            )
            .on_press(load_history),
        );
    }
    let actions = row()
        .child(el().grow(1.0))
        .child(crate::modal_dialog::footer_button("Close", theme).on_press(close_record));
    Some(crate::modal_dialog::render(
        crate::modal_dialog::DialogSpec {
            key: "domain-finding-detail",
            title: "Finding details",
            width: 720.0,
            focus_return: "workspace-tab-findings",
        },
        body,
        actions,
        theme,
        close_record,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_research_modes_render_domain_records_without_security_plots() {
        for mode in WorkspaceMode::ALL
            .into_iter()
            .filter(|m| *m != WorkspaceMode::Security)
        {
            let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000073").unwrap();
            let mut state = State {
                primary_view: crate::PrimaryView::Workspace,
                workspace_id: Some(id),
                workspace_tab: crate::workspace_view::WorkspaceTab::Findings,
                workspaces: vec![beale_contracts::v1::WorkspaceSummary {
                    id: id.to_string(),
                    name: "Example study".into(),
                    directory: "example-directory".into(),
                    mode: mode as i32,
                    ..Default::default()
                }],
                features: crate::extensions_view::bundled_features(),
                ..State::default()
            };
            for feature in &mut state.features {
                feature.enabled = true;
            }
            let record = Record {
                id: "Rexample".into(),
                workspace_id: id.to_string(),
                title: "Example question".into(),
                summary: "Synthetic study".into(),
                question: "What does the supplied evidence show?".into(),
                entity_ids: vec![],
                dependencies: vec![],
                details: Details::draft(mode).unwrap(),
                assessment: None,
                revision: 1,
                created_at_ms: 1,
                updated_at_ms: 1,
            };
            state.workspace_findings.loaded = true;
            state.workspace_findings.research.records = vec![record.clone()];
            state.workspace_findings.mode = FindingsMode::Plot;
            let mut runtime = rune::Runtime::new(
                state,
                crate::view,
                (1280.0, 900.0),
                rune::Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            assert!(runtime.find("domain-findings-view").is_some());
            assert!(runtime.find("domain-finding-Rexample").is_some());
            assert!(runtime.find("findings-mode-plot").is_none());
            runtime.state.workspace_findings.research.selected = Some(record);
            runtime.frame(1.0);
            assert!(runtime.find("domain-finding-detail").is_some());
        }
    }
}
