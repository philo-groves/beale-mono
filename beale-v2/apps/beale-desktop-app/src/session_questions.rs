//! Session-scoped human decisions, displayed in place of the composer.
use crate::{State, ThemeStyle, ui_font};
use beale_contracts::questions::{
    self as contract, Answer, AnswerRequest, Kind, ListRequest, ListResponse, Question,
};
use rune::{El, TextEdit, col, el, row, text, text_input};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Questions {
    pub session: Option<String>,
    pub records: Vec<Question>,
    pub current: usize,
    pub selected: Option<usize>,
    pub other: TextEdit,
    loading: bool,
    sending: bool,
    generation: u64,
    requested_at: Option<Instant>,
    error: String,
}

fn session(state: &State) -> Option<&str> {
    state
        .active_session
        .as_ref()?
        .summary
        .as_ref()
        .map(|summary| summary.id.as_str())
}

fn validate(response: &ListResponse, session: &str) -> Result<(), String> {
    if response.version != contract::VERSION
        || response.session_id != session
        || response.questions.len() > contract::MAX_PENDING
        || response.questions.iter().enumerate().any(|(i, q)| {
            !q.valid()
                || q.session_id != session
                || response.questions[..i].iter().any(|old| old.id == q.id)
        })
    {
        return Err("Invalid session questions response.".into());
    }
    Ok(())
}

async fn exchange(session: &str, answer: Option<AnswerRequest>) -> Result<ListResponse, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid app-server address".to_owned())?;
    let client = crate::sessions::client()?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let request = if let Some(answer) = answer {
        client
            .post(format!("http://{addr}{}", contract::ANSWER_PATH))
            .json(&answer)
    } else {
        client
            .post(format!("http://{addr}{}", contract::LIST_PATH))
            .json(&ListRequest {
                session_id: session.into(),
            })
    };
    let response = request
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach session questions.".to_owned())?;
    if !response.status().is_success() {
        return Err(if response.status() == reqwest::StatusCode::CONFLICT {
            "This question was answered elsewhere or is no longer active. Refreshing…".into()
        } else {
            format!(
                "Could not load or answer questions ({}).",
                response.status()
            )
        });
    }
    let bytes = crate::sessions::read_bounded(response, 2_000_000).await?;
    let response: ListResponse = serde_json::from_slice(&bytes)
        .map_err(|_| "Invalid session questions response.".to_owned())?;
    validate(&response, session)?;
    Ok(response)
}

fn apply(viewer: &mut Questions, records: Vec<Question>) {
    let prior = viewer.records.get(viewer.current).map(|q| q.id.as_str());
    let next = prior.and_then(|id| records.iter().position(|q| q.id == id));
    if next.is_none() {
        viewer.selected = None;
        viewer.other = TextEdit::default();
    }
    viewer.current = next.unwrap_or(0);
    viewer.records = records;
}

pub(crate) fn start_load(state: &mut State) {
    let Some(id) = session(state).map(str::to_owned) else {
        return;
    };
    let viewer = &mut state.session_questions;
    if viewer.session.as_deref() != Some(&id) {
        *viewer = Questions {
            session: Some(id.clone()),
            generation: viewer.generation.wrapping_add(1),
            ..Default::default()
        };
    }
    if viewer.loading
        || viewer.sending
        || viewer
            .requested_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
    {
        return;
    }
    request(state, id, None);
}

fn request(state: &mut State, id: String, answer: Option<AnswerRequest>) {
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let viewer = &mut state.session_questions;
    viewer.generation = viewer.generation.wrapping_add(1);
    let generation = viewer.generation;
    let sending = answer.is_some();
    viewer.loading = !sending;
    viewer.sending = sending;
    viewer.requested_at = Some(Instant::now());
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Question connection unavailable.".to_owned())
            .and_then(|runtime| runtime.block_on(exchange(&id, answer)));
        handle.update_if(move |state, _| {
            if state.session_questions.generation != generation {
                return false;
            }
            let current = session(state) == Some(&id);
            let viewer = &mut state.session_questions;
            viewer.loading = false;
            viewer.sending = false;
            if !current {
                viewer.requested_at = None;
                return true;
            }
            match result {
                Ok(response) => {
                    apply(viewer, response.questions);
                    viewer.error.clear();
                }
                Err(error) => {
                    viewer.error = error;
                    viewer.requested_at = None;
                }
            }
            true
        });
    });
}

fn selected_answer(viewer: &Questions) -> Option<Answer> {
    let question = viewer.records.get(viewer.current)?;
    let index = viewer.selected?;
    let answer = if index == question.draft.options.len() {
        Answer::Other {
            text: viewer.other.text.trim().into(),
        }
    } else {
        Answer::Option { index }
    };
    answer.valid(&question.draft).then_some(answer)
}

fn submit(state: &mut State) {
    let viewer = &state.session_questions;
    if viewer.sending {
        return;
    }
    let Some(answer) = selected_answer(viewer) else {
        return;
    };
    let Some(id) = session(state)
        .map(str::to_owned)
        .filter(|id| viewer.session.as_ref() == Some(id))
    else {
        return;
    };
    let request_body = AnswerRequest {
        session_id: id.clone(),
        question_id: viewer.records[viewer.current].id.clone(),
        answer,
    };
    request(state, id, Some(request_body));
}

pub(crate) fn view(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let viewer = &state.session_questions;
    if session(state) != viewer.session.as_deref() {
        return None;
    }
    let question = viewer.records.get(viewer.current)?;
    let mut heading = row().w_full().center_y().gap(10.0).child(
        text(format!(
            "{} · {}",
            if question.kind == Kind::Review {
                "Decision needed"
            } else {
                "Question"
            },
            question.agent_role
        ))
        .font(ui_font(13.0, 600.0))
        .color(theme.color("#eeeeee"))
        .grow(1.0),
    );
    if viewer.records.len() > 1 {
        heading = heading.child(
            crate::design::primary_button(
                &format!("{} of {} · Next", viewer.current + 1, viewer.records.len()),
                theme,
            )
            .key("session-question-next")
            .on_press(|state: &mut State| {
                let viewer = &mut state.session_questions;
                if !viewer.sending && !viewer.records.is_empty() {
                    viewer.current = (viewer.current + 1) % viewer.records.len();
                    viewer.selected = None;
                    viewer.other = TextEdit::default();
                }
            }),
        );
    }
    let mut body = col().w_full().gap(8.0).child(
        text(&question.draft.question)
            .font(ui_font(15.0, 500.0))
            .color(theme.color("#eeeeee"))
            .wrap(),
    );
    if !question.action.is_empty() {
        body = body.child(
            col()
                .w_full()
                .max_h(130.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(&question.action)
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#bdbdbd"))
                        .wrap(),
                ),
        );
    }
    for (index, label) in question
        .draft
        .options
        .iter()
        .map(String::as_str)
        .chain(std::iter::once("Other"))
        .enumerate()
    {
        let id = question.id.clone();
        let chosen = viewer.selected == Some(index);
        let option = el()
            .key(format!("session-question-option-{index}"))
            .role("button")
            .label(label)
            .w_full()
            .px(12.0)
            .py(8.0)
            .radius(8.0)
            .fill(if chosen {
                theme.accent()
            } else {
                theme.form_surface()
            })
            .border(1.0, theme.color("#555555"))
            .child(
                text(format!("{} {label}", if chosen { "●" } else { "○" }))
                    .font(ui_font(13.0, 400.0))
                    .color(if chosen {
                        theme.accent_ink()
                    } else {
                        theme.color("#eeeeee")
                    })
                    .wrap(),
            )
            .on_press(move |state: &mut State| {
                let viewer = &mut state.session_questions;
                if !viewer.sending
                    && viewer
                        .records
                        .get(viewer.current)
                        .is_some_and(|q| q.id == id)
                {
                    viewer.selected = Some(index);
                }
            });
        body = body.child(option);
    }
    if viewer.selected == Some(question.draft.options.len()) {
        body = body.child(
            text_input(&viewer.other, ui_font(14.0, 400.0))
                .key("session-question-other")
                .role("textbox")
                .label("Other answer")
                .w_full()
                .px(10.0)
                .py(8.0)
                .color(theme.color("#eeeeee"))
                .placeholder("Type your answer", theme.color("#888888"))
                .on_edit(|state: &mut State| &mut state.session_questions.other),
        );
    }
    let can_submit = !viewer.sending && selected_answer(viewer).is_some();
    let mut send = crate::design::primary_button(
        if viewer.sending {
            "Sending…"
        } else {
            "Submit answer"
        },
        theme,
    )
    .key("session-question-submit");
    if can_submit {
        send = send.on_press(submit);
    } else {
        send = send.opacity(0.45);
    }
    let mut actions = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            text("Only the requesting agent waits. Other agents continue.")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#aaaaaa"))
                .wrap()
                .grow(1.0),
        )
        .child(send);
    if state.session_busy && state.session_stop_id.is_some() && !state.session_stopping {
        actions = actions.child(
            crate::design::primary_button("Stop session", theme)
                .key("session-question-stop")
                .on_press(crate::stop_session_turn),
        );
    }
    let mut panel = col()
        .key("session-question-panel")
        .w_full()
        .max_h(480.0)
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .radius(20.0)
        .fill(theme.form_surface())
        .border(1.0, theme.color("#555555"))
        .child(heading)
        .child(body.min_h(0.0).scroll(rune::ScrollSpec {
            stick_bottom: false,
        }))
        .child(actions);
    if !viewer.error.is_empty() {
        panel = panel.child(
            text(&viewer.error)
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#dc8b80"))
                .wrap(),
        );
    }
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn question(id: &str) -> Question {
        Question {
            id: id.into(),
            session_id: "session-example".into(),
            agent_role: "reviewer".into(),
            kind: Kind::Question,
            draft: contract::Draft {
                question: "Choose the example output.".into(),
                options: vec!["Table".into(), "Text".into()],
            },
            action: String::new(),
        }
    }
    #[test]
    fn question_replaces_composer_supports_other_and_restores_unsent_draft() {
        use rune::{Env, Runtime};
        let mut state = crate::visual_preview::fixture("session-question");
        state.new_research_prompt = TextEdit::new("Unsent example direction");
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-question-panel").is_some());
        assert!(runtime.find("session-question-stop").is_some());
        assert!(runtime.find("new-research-composer-input").is_none());
        assert!(runtime.state.session_questions.selected.is_none());
        let (x, y) = runtime.find("session-question-option-2").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("session-question-other").is_some());
        assert!(selected_answer(&runtime.state.session_questions).is_none());
        runtime.state.session_questions.other = TextEdit::new("Example diagram");
        assert!(matches!(
            selected_answer(&runtime.state.session_questions),
            Some(Answer::Other { .. })
        ));
        runtime.update(|state, _| state.session_questions.records.clear());
        runtime.frame(2.0);
        assert!(runtime.find("session-question-panel").is_none());
        assert!(runtime.find("new-research-composer-input").is_some());
        assert_eq!(
            runtime.state.new_research_prompt.text,
            "Unsent example direction"
        );
    }

    #[test]
    fn explicit_choice_other_and_queue_refresh_preserve_the_right_draft() {
        let mut viewer = Questions {
            records: vec![question("question-one")],
            ..Default::default()
        };
        assert!(selected_answer(&viewer).is_none());
        viewer.selected = Some(2);
        assert!(selected_answer(&viewer).is_none());
        viewer.other.text = "Example diagram".into();
        assert!(matches!(
            selected_answer(&viewer),
            Some(Answer::Other { .. })
        ));
        apply(
            &mut viewer,
            vec![question("question-one"), question("question-two")],
        );
        assert_eq!(viewer.other.text, "Example diagram");
        apply(&mut viewer, vec![question("question-two")]);
        assert!(viewer.selected.is_none());
        assert!(viewer.other.text.is_empty());
        assert!(
            validate(
                &ListResponse {
                    version: contract::VERSION,
                    session_id: "wrong-session".into(),
                    questions: vec![]
                },
                "session-example"
            )
            .is_err()
        );
    }
}
