//! Session-scoped, bounded coverage inspector; app-server owns all records.
use crate::{State, ThemeStyle, ui_font};
use beale_contracts::coverage::{self as wire, Page, Query};
use rune::{El, col, row, text};
use std::time::{Duration, Instant};
#[derive(Default)]
pub(crate) struct Viewer {
    session: String,
    page: Option<Page>,
    after: u64,
    history: Vec<u64>,
    open: bool,
    loading: bool,
    requested: Option<Instant>,
    generation: u64,
    error: String,
    retry_failed: bool,
}
fn session(state: &State) -> Option<String> {
    let detail = state.active_session.as_ref()?;
    (detail.compute.as_ref()?.swarm_configuration == "oai_948")
        .then(|| detail.summary.as_ref().map(|s| s.id.clone()))
        .flatten()
}
async fn query(id: &str, after: u64, retry_failed: bool) -> Result<Page, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid app-server address".to_owned())?;
    let client = crate::sessions::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let response = client
        .post(format!("http://{addr}{}", wire::PATH))
        .bearer_auth(token)
        .json(&Query {
            session_id: id.into(),
            after,
            retry_failed,
        })
        .send()
        .await
        .map_err(|_| "Coverage connection failed".to_owned())?;
    if !response.status().is_success() {
        return Err("Coverage unavailable; retrying while keeping the last snapshot.".into());
    }
    let page: Page = response
        .json()
        .await
        .map_err(|_| "Invalid coverage response".to_owned())?;
    if page.version != wire::VERSION || page.items.len() > 50 {
        return Err("Unsupported coverage response".into());
    }
    Ok(page)
}
pub(crate) fn start_load(state: &mut State) {
    let Some(id) = session(state) else {
        return;
    };
    let v = &mut state.session_coverage;
    if v.session != id {
        *v = Viewer {
            session: id.clone(),
            generation: v.generation.wrapping_add(1),
            ..Default::default()
        };
    }
    if v.loading
        || v.requested
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    {
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    v.loading = true;
    v.requested = Some(Instant::now());
    v.generation = v.generation.wrapping_add(1);
    let generation = v.generation;
    let after = v.after;
    let retry_failed = std::mem::take(&mut v.retry_failed);
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Coverage connection unavailable".into())
            .and_then(|rt| rt.block_on(query(&id, after, retry_failed)));
        handle.update_if(move |state, _| {
            if session(state).as_deref() != Some(id.as_str())
                || state.session_coverage.generation != generation
            {
                return false;
            }
            let v = &mut state.session_coverage;
            v.loading = false;
            match result {
                Ok(page) => {
                    v.page = Some(page);
                    v.error.clear();
                }
                Err(error) => v.error = error,
            }
            true
        });
    });
}
pub(crate) fn view(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let id = session(state)?;
    let v = &state.session_coverage;
    let mut content = col().w_full().gap(6.0).px(16.0).py(8.0);
    let label = if v.session == id {
        v.page
            .as_ref()
            .map(|p| {
                format!(
                    "Find Audit Targets · {}/{} recorded · {} targets · {} limited · {} failed",
                    p.total - p.remaining() - p.failed,
                    p.total,
                    p.audit_targets,
                    p.limited,
                    p.failed
                )
            })
            .unwrap_or_else(|| "Find Audit Targets · Loading coverage…".into())
    } else {
        "Find Audit Targets · Loading coverage…".into()
    };
    content = content.child(
        row()
            .w_full()
            .child(
                text(label)
                    .font(ui_font(12.0, 500.0))
                    .color(theme.color("#aaaaaa")),
            )
            .child(crate::selection_button(
                if v.open {
                    "Hide coverage"
                } else {
                    "Inspect coverage"
                },
                false,
                |state| state.session_coverage.open = !state.session_coverage.open,
                theme,
            )),
    );
    if !v.error.is_empty() {
        content = content.child(
            text(v.error.clone())
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#ee9999")),
        );
    }
    if v.open && v.session == id {
        content=content.child(text("Questions delegate to Guardian after 5 minutes. Guardian advice is not user approval.").font(ui_font(12.0,400.0)).color(theme.color("#aaaaaa")));
        if let Some(page) = &v.page {
            if page.failed > 0 {
                content = content.child(
                    crate::selection_button(
                        "Retry failed items",
                        false,
                        |state| {
                            state.session_coverage.retry_failed = true;
                            state.session_coverage.requested = None;
                            start_load(state);
                        },
                        theme,
                    )
                    .disabled(v.loading),
                );
            }
            let mut rows = col().gap(8.0).w_full();
            for item in &page.items {
                let mut line = format!(
                    "{} · {} · attempt {} · revision {}",
                    item.surface_id, item.state, item.attempts, item.observed_revision
                );
                if let Some(report) = &item.report {
                    line.push_str(&format!(
                        "\n{}\nReachability: {}\nEvidence: {}\nLimitations: {}",
                        report.rationale,
                        report.unprivileged_reachability,
                        report.evidence.join("; "),
                        report.limitations
                    ));
                }
                rows = rows.child(
                    text(line)
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#cccccc")),
                );
            }
            content = content.child(rows.h(220.0).scroll(rune::ScrollSpec {
                stick_bottom: false,
            }));
            let previous = crate::selection_button(
                "Previous",
                false,
                |state| {
                    let v = &mut state.session_coverage;
                    if let Some(after) = v.history.pop() {
                        v.after = after;
                        v.requested = None;
                        v.page = None;
                    }
                    start_load(state);
                },
                theme,
            )
            .disabled(v.loading || v.history.is_empty());
            let next_after = page.next_after;
            let next = crate::selection_button(
                "Next",
                false,
                move |state| {
                    let v = &mut state.session_coverage;
                    v.history.push(v.after);
                    v.after = next_after;
                    v.requested = None;
                    v.page = None;
                    start_load(state);
                },
                theme,
            )
            .disabled(v.loading || next_after == 0);
            content = content.child(row().gap(12.0).child(previous).child(next));
        }
    }
    Some(content)
}
