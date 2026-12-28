//! Durable human questions. Waiting holds no workspace lock or reviewer queue.
use crate::{SessionState, http};
use anyhow::{Result, ensure};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use beale_contracts::questions::{
    self as contract, Answer, AnswerRequest, Draft, Kind, ListRequest, ListResponse, Question,
};
use beale_contracts::runner::{Assignment, Control};
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("session-questions", &["CREATE TABLE session_questions (
        id TEXT PRIMARY KEY, session_id TEXT NOT NULL, workspace_id TEXT NOT NULL,
        operation_id TEXT NOT NULL, assignment_id TEXT, turn_id TEXT,
        document TEXT NOT NULL, answer TEXT, cancelled INTEGER NOT NULL DEFAULT 0,
        created_ms INTEGER NOT NULL);
        CREATE INDEX session_questions_pending ON session_questions(session_id,cancelled,created_ms);", "ALTER TABLE session_questions ADD COLUMN delegated_at_ms INTEGER;"])
}

pub(crate) struct Owner<'a> {
    pub workspace: &'a str,
    pub session: &'a str,
    pub agent: &'a str,
    pub role: &'a str,
    pub operation: &'a str,
    pub assignment: Option<&'a Assignment>,
}

pub(crate) struct Request {
    pub draft: Draft,
    pub kind: Kind,
    pub action: String,
    pub fingerprint: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    question: Question,
    assignment_id: Option<String>,
    turn_id: Option<String>,
}

fn key(owner: &Owner<'_>, request: &Request) -> String {
    format!(
        "{:x}",
        Sha256::digest(
            serde_json::json!([
                owner.session,
                owner.agent,
                owner.operation,
                request.kind,
                request.fingerprint
            ])
            .to_string()
        )
    )
}

fn create(state: &SessionState, owner: &Owner<'_>, mut request: Request) -> Result<Stored> {
    let redactor = crate::tool_runtime::host_redactor(state);
    request.draft.question = redactor.redact(&request.draft.question).into_owned();
    for option in &mut request.draft.options {
        *option = redactor.redact(option).into_owned();
    }
    request.action = redactor.redact(&request.action).into_owned();
    ensure!(
        request.draft.valid() && request.action.len() <= 16_384,
        "Question or action is invalid or too large; split the request."
    );
    let id = key(owner, &request);
    let timing_saved = if owner.assignment.is_none() {
        crate::runner::Journal::timing_owner(
            &state.db,
            owner.workspace,
            owner.session,
            owner.agent,
            owner.operation,
        )?
    } else {
        None
    };
    let timing_assignment = owner.assignment.or(timing_saved.as_ref());
    state.db.with_connection(|db| {
        let tx = db.transaction()?;
        let previous: Option<String> = tx.query_row("SELECT document FROM session_questions WHERE id=?1 AND workspace_id=?2 AND session_id=?3", params![id,owner.workspace,owner.session], |r| r.get(0)).optional()?;
        let stored = if let Some(previous) = previous {
            serde_json::from_str(&previous)?
        } else {
            let count: i64 = tx.query_row("SELECT count(*) FROM session_questions WHERE session_id=?1 AND answer IS NULL AND cancelled=0", [owner.session], |r| r.get(0))?;
            ensure!(count < contract::MAX_PENDING as i64, "Session question queue is full.");
            let turn_id: Option<String> = tx.query_row("SELECT id FROM session_recovery WHERE session_key=?1 AND done=0", [owner.session], |r| r.get(0)).optional()?;
            let stored = Stored {
                question: Question { id: id.clone(), session_id: owner.session.into(), agent_role: owner.role.into(), kind: request.kind, draft: request.draft, action: request.action },
                assignment_id: owner.assignment.map(|a| a.lease.assignment_id.clone()),
                turn_id,
            };
            ensure!(stored.question.valid(), "Invalid question identity.");
            tx.execute("INSERT INTO session_questions(id,session_id,workspace_id,operation_id,assignment_id,turn_id,document,created_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![id, owner.session, owner.workspace, owner.operation, stored.assignment_id, stored.turn_id, serde_json::to_string(&stored)?, crate::time_limit::now_ms()])?;
            stored
        };
        if let Some(assignment) = owner.assignment {
            tx.execute("UPDATE runner_operations SET state='waiting_user',updated_at_ms=?3 WHERE assignment_id=?1 AND id=?2 AND state='running'", params![assignment.lease.assignment_id,owner.operation,crate::time_limit::now_ms()])?;
        }
        if let Some(assignment)=timing_assignment {
            crate::runner::timings::transition(&tx,&assignment.lease.assignment_id,owner.operation,assignment.lease.epoch,Some(beale_contracts::timing::Phase::OperatorWait),crate::runner::now())?;
        }
        tx.commit()?;
        Ok(stored)
    })
}

fn active(db: &beale_storage::rusqlite::Connection, stored: &Stored) -> Result<bool> {
    if let Some(turn) = &stored.turn_id {
        let open: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_recovery WHERE id=?1 AND stopped=0 AND done=0)",
            [turn],
            |r| r.get(0),
        )?;
        if !open {
            return Ok(false);
        }
    }
    if let Some(id) = &stored.assignment_id {
        let saved: Option<(String, bool)> = db
            .query_row(
                "SELECT document,completed FROM runner_assignments WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((document, false)) = saved else {
            return Ok(false);
        };
        let assignment: Assignment = serde_json::from_str(&document)?;
        let command: Option<String> = db
            .query_row(
                "SELECT command FROM runner_controls WHERE assignment_id=?1 AND epoch=?2",
                params![id, i64::try_from(assignment.lease.epoch)?],
                |r| r.get(0),
            )
            .optional()?;
        if command
            .as_deref()
            .map(serde_json::from_str::<Control>)
            .transpose()?
            == Some(Control::Stop)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn cancel(db: &HostDatabase, id: &str) -> Result<()> {
    db.with_connection(|db| {
        db.execute(
            "UPDATE session_questions SET cancelled=1 WHERE id=?1 AND answer IS NULL",
            [id],
        )?;
        Ok(())
    })
}

#[cfg(feature = "swarm")]
pub(crate) fn cancel_sleep_reviews(db: &HostDatabase, owner: &Owner<'_>) -> Result<()> {
    db.with_connection(|db| {
        db.execute("UPDATE session_questions SET cancelled=1 WHERE workspace_id=?1 AND session_id=?2 AND operation_id=?3 AND answer IS NULL AND assignment_id IS NULL AND json_extract(document,'$.question.agent_role')=?4",params![owner.workspace,owner.session,owner.operation,owner.role])?;
        Ok(())
    })
}

fn resume_operation(state: &SessionState, owner: &Owner<'_>) -> Result<()> {
    if let Some(assignment) = owner.assignment {
        state.db.with_connection(|db| {
            let tx = db.transaction()?;
            let document: String = tx.query_row("SELECT document FROM runner_assignments WHERE id=?1 AND completed=0", [&assignment.lease.assignment_id], |r| r.get(0))?;
            let current: Assignment = serde_json::from_str(&document)?;
            ensure!(current.lease == assignment.lease, "Question assignment lease changed.");
            tx.execute("UPDATE runner_operations SET state='running',updated_at_ms=?3 WHERE assignment_id=?1 AND id=?2 AND state='waiting_user'", params![assignment.lease.assignment_id,owner.operation,crate::time_limit::now_ms()])?;
            crate::runner::timings::transition(&tx,&assignment.lease.assignment_id,owner.operation,assignment.lease.epoch,Some(beale_contracts::timing::Phase::ToolExecution),crate::runner::now())?;
            tx.commit()?;
            Ok(())
        })?;
    }
    Ok(())
}

pub(crate) async fn wait(
    state: &SessionState,
    owner: &Owner<'_>,
    request: Request,
) -> Result<String> {
    let (question, answer) = wait_answer(state, owner, request).await?;
    Ok(serde_json::json!({"question_id":question.id,"question":question.draft.question,"source":if matches!(answer,Answer::Delegated{..}) {"guardian"} else {"operator"},"answer":answer.text(&question.draft)}).to_string())
}

pub(crate) async fn wait_answer(
    state: &SessionState,
    owner: &Owner<'_>,
    request: Request,
) -> Result<(Question, Answer)> {
    wait_answer_with_advice(
        state,
        owner,
        request,
        |state, stored| async move { delegate_question(&state, &stored).await },
        std::time::Duration::from_secs(90),
    )
    .await
}

async fn wait_answer_with_advice<F, Fut>(
    state: &SessionState,
    owner: &Owner<'_>,
    request: Request,
    advise: F,
    advice_timeout: std::time::Duration,
) -> Result<(Question, Answer)>
where
    F: Fn(SessionState, Stored) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = Result<String>> + Send + 'static,
{
    let stored = create(state, owner, request)?;
    // Task questions must not park ordinary research indefinitely. Explicit
    // review questions retain their operator-answer requirement; the scoped
    // discovery profile keeps its existing advisory re-review path.
    // A concrete action on Kind::Question is an interrupted-effect acknowledgement.
    let delegate = match stored.question.kind {
        Kind::Question => stored.question.action.is_empty(),
        Kind::Review => state.db.session_compute(owner.session)?.is_oai948(),
    };
    // Dropping an interrupted wait cancels its inference; the durable lease rearms on recovery.
    let mut delegation: Option<DelegationTask> = None;
    loop {
        let stopped = state.db.session_archived(owner.session)?
            || crate::time_limit::get(&state.db, owner.session)?
                .is_some_and(|limit| limit.soft(crate::time_limit::now_ms()));
        let (answer, cancelled, alive): (Option<String>, bool, bool) =
            state.db.with_connection(|db| {
                let (answer, cancelled) = db.query_row(
                    "SELECT answer,cancelled FROM session_questions WHERE id=?1",
                    [&stored.question.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                Ok((answer, cancelled, active(db, &stored)?))
            })?;
        if stopped || cancelled || !alive {
            cancel(&state.db, &stored.question.id)?;
            resume_operation(state, owner)?;
            anyhow::bail!(
                "Question cancelled because the requesting work stopped or reached its time limit."
            );
        }
        if let Some(answer) = answer {
            let answer: Answer = serde_json::from_str(&answer)?;
            if stored.question.kind == Kind::Question {
                resume_operation(state, owner)?;
            }
            return Ok((stored.question, answer));
        }
        if delegate
            && delegation.is_none()
            && claim_delegation(&state.db, &stored.question.id, crate::time_limit::now_ms())?
        {
            let state = state.clone();
            let stored = stored.clone();
            let advise = advise.clone();
            delegation = Some(DelegationTask(tokio::spawn(async move {
                let resolution =
                    tokio::time::timeout(advice_timeout, advise(state.clone(), stored.clone()))
                        .await;
                let text = match resolution {
                    Ok(Ok(text)) => text,
                    _ => "Guardian could not resolve this question within its bounded attempt. No operator answer, fact or consent was obtained. Leave the question-dependent action unresolved, record the affected branch's limitation, and continue independent authorized work. Do not repeat the question or bypass a held or denied action.".into(),
                };
                finish_delegation(&state, &stored, &text)
            })));
        }
        if delegation.as_ref().is_some_and(|task| task.0.is_finished()) {
            let Some(task) = delegation.take() else {
                continue;
            };
            // Await through a mutable handle so the cancellation guard still owns it.
            let mut task = task;
            (&mut task.0).await??;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

pub(crate) async fn ask(
    state: &SessionState,
    owner: &Owner<'_>,
    arguments: serde_json::Value,
) -> Result<String> {
    let draft: Draft = serde_json::from_value(arguments.clone())?;
    wait(
        state,
        owner,
        Request {
            draft,
            kind: Kind::Question,
            action: String::new(),
            fingerprint: arguments.to_string(),
        },
    )
    .await
}

pub(crate) async fn review(
    state: &SessionState,
    owner: &Owner<'_>,
    request: beale_safety::ReviewRequest<'_>,
) -> beale_safety::ReviewDecision {
    let set_reviewing = |reviewing| {
        if let Some(assignment) = owner.assignment {
            crate::runner::Journal::set_reviewing(
                &state.db,
                assignment,
                owner.operation,
                reviewing,
            )?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let lost_ownership = |error: anyhow::Error| {
        beale_host_log::error!("could not record pending tool review: {error:#}");
        beale_safety::ReviewDecision {
            failure: None,
            approved: false,
            reviewed: false,
            reason: "Review unavailable: the pending operation could not be verified. The tool was not run.".into(),
            user_question: None,
        }
    };
    if let Err(error) = set_reviewing(true) {
        return lost_ownership(error);
    }
    let timing_saved = if owner.assignment.is_none() {
        crate::runner::Journal::timing_owner(
            &state.db,
            owner.workspace,
            owner.session,
            owner.agent,
            owner.operation,
        )
        .ok()
        .flatten()
    } else {
        None
    };
    let timing_assignment = owner.assignment.or(timing_saved.as_ref());
    let request = beale_safety::ReviewRequest {
        agent: Some(beale_safety::ReviewAgent {
            id: owner.agent,
            role: owner.role,
            parent_agent_id: owner
                .assignment
                .and_then(|assignment| assignment.parent_agent_id.as_deref()),
        }),
        ..request
    };
    let decision = review_using(state, owner, &request, |context| async move {
        beale_safety::review_with_timing(
            &state.db,
            &state.provider,
            &state.credentials,
            beale_safety::ReviewRequest {
                workspace_context: &context,
                ..request
            },
            || {
                if let Err(error) =
                    crate::recovery::Recovery::review_notice(&state.db, owner.session)
                {
                    beale_host_log::error!(
                        "could not publish tool review recovery notice: {error:#}"
                    );
                }
            },
            |stage| {
                #[cfg(feature = "swarm")]
                if let Some(assignment) = owner.assignment
                    && let Err(error) = crate::runner::Journal::review_stage(
                        &state.db,
                        assignment,
                        owner.operation,
                        stage,
                    )
                {
                    beale_host_log::error!("could not record reviewer stage: {error:#}");
                }
                #[cfg(not(feature = "swarm"))]
                let _ = stage;
            },
            |phase| {
                if let Some(assignment) = timing_assignment
                    && let Err(error) = crate::runner::Journal::timing_phase(
                        &state.db,
                        assignment,
                        owner.operation,
                        phase,
                    )
                {
                    beale_host_log::error!("could not record review phase timing: {error:#}");
                }
            },
        )
        .await
    })
    .await;
    if let Err(error) = set_reviewing(false) {
        return lost_ownership(error);
    }
    decision
}

pub(crate) async fn review_using<F, Future>(
    state: &SessionState,
    owner: &Owner<'_>,
    request: &beale_safety::ReviewRequest<'_>,
    mut review: F,
) -> beale_safety::ReviewDecision
where
    F: FnMut(String) -> Future,
    Future: std::future::Future<Output = beale_safety::ReviewDecision>,
{
    let fingerprint = serde_json::json!({"tool":request.name,"arguments":request.arguments,"scope":request.workspace_context}).to_string();
    let mut pending = Request {
        draft: Draft {
            question: String::new(),
            options: vec![],
        },
        kind: Kind::Review,
        action: String::new(),
        fingerprint,
    };
    // A replay must honor the existing question and its answer even if a fresh
    // initial review would now produce a different decision.
    let previous = state.db.with_connection(|db| {
        let document: Option<String> = db.query_row("SELECT document FROM session_questions WHERE id=?1 AND workspace_id=?2 AND session_id=?3", params![key(owner, &pending),owner.workspace,owner.session],|r|r.get(0)).optional()?;
        document.map(|document| serde_json::from_str::<Stored>(&document)).transpose().map_err(Into::into)
    });
    match previous {
        Ok(Some(stored)) => {
            pending.draft = stored.question.draft;
            pending.action = stored.question.action;
        }
        Ok(None) => {
            let mut decision = review(request.workspace_context.to_owned()).await;
            let Some(draft) = decision.user_question.take() else {
                return decision;
            };
            pending.draft = draft;
            pending.action = format!(
                "Tool: {}\nArguments: {}\nGuardian: {}",
                request.name, request.arguments, decision.reason
            );
        }
        Err(error) => {
            return beale_safety::ReviewDecision {
                failure: None,
                approved: false,
                reviewed: true,
                reason: error.to_string(),
                user_question: None,
            };
        }
    }
    match wait(state, owner, pending).await {
        Ok(answer) => {
            let context = format!(
                "{}\nQuestion resolution for this exact tool request. The source field identifies operator versus Guardian. Guardian advice is NOT user consent, cannot supply missing facts, change scope, or waive rules. If explicit consent is still necessary, deny this operation and continue independent work:\n{}",
                request.workspace_context, answer
            );
            let mut decision = review(context).await;
            if decision.user_question.take().is_some() {
                decision.approved = false;
                decision.reason = "Guardian still cannot approve after the question resolution. Revise the operation or resolve the remaining constraint.".into();
            }
            if let Err(error) = resume_operation(state, owner) {
                return beale_safety::ReviewDecision {
                    failure: None,
                    approved: false,
                    reviewed: true,
                    reason: error.to_string(),
                    user_question: None,
                };
            }
            decision
        }
        Err(error) => beale_safety::ReviewDecision {
            failure: None,
            approved: false,
            reviewed: true,
            reason: error.to_string(),
            user_question: None,
        },
    }
}

fn authorized_session(
    state: &SessionState,
    headers: &HeaderMap,
    session: &str,
) -> Result<(), StatusCode> {
    if !http::authorized(headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let workspace = state
        .db
        .session(session)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map(|saved| saved.session.workspace_id);
    // A first turn has a durable seed before it has a committed session row.
    let workspace = match workspace {
        Some(workspace) => workspace,
        None => state.db.with_connection(|db| {
            let seed: Option<String> = db.query_row(
                "SELECT seed FROM session_recovery WHERE session_key=?1 AND seed IS NOT NULL AND committed IS NULL ORDER BY rowid DESC LIMIT 1",
                [session], |r| r.get(0)).optional()?;
            seed.map(|seed| serde_json::from_str::<crate::StoredSession>(&seed).map(|s| s.workspace_id)).transpose().map_err(Into::into)
        }).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?,
    };
    if state
        .db
        .session_archived(session)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::CONFLICT);
    }
    state
        .workspaces
        .directory(&workspace)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(())
}

fn pending(state: &SessionState, session: &str) -> Result<ListResponse> {
    state.db.with_connection(|db| {
        let mut statement = db.prepare("SELECT document FROM session_questions WHERE session_id=?1 AND answer IS NULL AND cancelled=0 ORDER BY created_ms,id LIMIT 64")?;
        let documents = statement.query_map([session], |r| r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
        let mut questions = Vec::new();
        for document in documents {
            let stored: Stored = serde_json::from_str(&document)?;
            if active(db,&stored)? { questions.push(stored.question); }
            else { db.execute("UPDATE session_questions SET cancelled=1 WHERE id=?1",[stored.question.id])?; }
        }
        Ok(ListResponse { version:contract::VERSION,session_id:session.into(),questions })
    })
}

pub(crate) async fn list(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<ListRequest>,
) -> Result<Json<ListResponse>, StatusCode> {
    authorized_session(&state, &headers, &request.session_id)?;
    pending(&state, &request.session_id)
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn save_answer(state: &SessionState, request: &AnswerRequest) -> Result<(), StatusCode> {
    state.db.with_connection(|db| {
        let tx = db.transaction()?;
        let row: Option<(String,Option<String>,bool)> = tx.query_row("SELECT document,answer,cancelled FROM session_questions WHERE id=?1 AND session_id=?2",params![request.question_id,request.session_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let Some((document, previous, cancelled)) = row else { return Ok(Err(StatusCode::NOT_FOUND)) };
        let stored: Stored = serde_json::from_str(&document)?;
        if !request.answer.valid(&stored.question.draft) { return Ok(Err(StatusCode::BAD_REQUEST)); }
        let answer = serde_json::to_string(&request.answer)?;
        if let Some(previous) = previous { return Ok(if previous == answer { Ok(()) } else { Err(StatusCode::CONFLICT) }); }
        if cancelled || !active(&tx,&stored)? { return Ok(Err(StatusCode::CONFLICT)); }
        tx.execute("UPDATE session_questions SET answer=?2 WHERE id=?1",params![request.question_id,answer])?;
        tx.commit()?;
        Ok(Ok(()))
    }).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

pub(crate) async fn answer(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<AnswerRequest>,
) -> Result<Json<ListResponse>, StatusCode> {
    authorized_session(&state, &headers, &request.session_id)?;
    if crate::time_limit::get(&state.db, &request.session_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .is_some_and(|limit| limit.soft(crate::time_limit::now_ms()))
    {
        return Err(StatusCode::CONFLICT);
    }
    save_answer(&state, &request)?;
    pending(&state, &request.session_id)
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

const DELEGATE_AFTER_MS: i64 = 300_000;
struct DelegationTask(tokio::task::JoinHandle<Result<()>>);
impl Drop for DelegationTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}
fn claim_delegation(db: &HostDatabase, id: &str, now: i64) -> Result<bool> {
    db.with_connection(|db|Ok(db.execute("UPDATE session_questions SET delegated_at_ms=?2 WHERE id=?1 AND answer IS NULL AND cancelled=0 AND created_ms<=?3 AND (delegated_at_ms IS NULL OR delegated_at_ms<=?4)",params![id,now,now.saturating_sub(DELEGATE_AFTER_MS),now.saturating_sub(120_000)])?==1))
}
fn finish_delegation(state: &SessionState, stored: &Stored, text: &str) -> Result<()> {
    if state.db.session_archived(&stored.question.session_id)?
        || crate::time_limit::get(&state.db, &stored.question.session_id)?
            .is_some_and(|limit| limit.soft(crate::time_limit::now_ms()))
    {
        return Ok(());
    }
    let text = crate::tool_runtime::host_redactor(state)
        .redact(text)
        .chars()
        .take(4000)
        .collect::<String>();
    state.db.with_connection(|db| {
        let tx=db.transaction()?;
        if active(&tx,stored)? {
            tx.execute("UPDATE session_questions SET answer=?2 WHERE id=?1 AND answer IS NULL AND cancelled=0",params![stored.question.id,serde_json::to_string(&Answer::Delegated{text})?])?;
        }
        tx.commit()?;Ok(())
    })
}
async fn delegate_question(state: &SessionState, stored: &Stored) -> Result<String> {
    let (profile, workspace, assignment) = delegation_profile(state, stored)?;
    let (provider, mode) = crate::runner::profile_route(&profile)?;
    let model = crate::runner::profile_model(&profile, provider)?;
    let current_prompt = crate::runner::current_session_prompt(state, &stored.question.session_id)?;
    let context = crate::tool_runtime::operator_review_context(
        state,
        &workspace,
        &stored.question.session_id,
        current_prompt.as_deref(),
    )?;
    let arguments = serde_json::to_value(&stored.question)?;
    beale_safety::resolve_unanswered_question(
        &state.provider,
        &state.credentials,
        beale_safety::ReviewRequest {
            agent: assignment
                .as_ref()
                .map(|assignment| beale_safety::ReviewAgent {
                    id: &assignment.agent_id,
                    role: &assignment.role,
                    parent_agent_id: assignment.parent_agent_id.as_deref(),
                }),
            provider,
            mode,
            model: &model,
            research_mode: state.db.registered_workspace_mode(&workspace)?,
            name: "unanswered_question",
            arguments: &arguments,
            workspace_context: &context,
            recent_tool_calls: &[],
            inspector: None,
        },
    )
    .await
}

fn delegation_profile(
    state: &SessionState,
    stored: &Stored,
) -> Result<(crate::runner::Profile, String, Option<Assignment>)> {
    state.db.with_connection(|db| {
        let workspace: String = db.query_row(
            "SELECT workspace_id FROM session_questions WHERE id=?1 AND session_id=?2",
            params![stored.question.id, stored.question.session_id], |row| row.get(0),
        )?;
        if let Some(id) = &stored.assignment_id {
            let (profile, document): (String, String) = db.query_row(
                "SELECT profile,document FROM runner_assignments WHERE id=?1 AND completed=0",
                [id], |row| Ok((row.get(0)?,row.get(1)?)),
            )?;
            let assignment: Assignment = serde_json::from_str(&document)?;
            ensure!(assignment.workspace_id == workspace && assignment.session_id == stored.question.session_id, "Question assignment ownership changed");
            return Ok((serde_json::from_str(&profile)?, workspace, Some(assignment)));
        }
        // Native main agents have an active turn, not a guest assignment. This
        // also works before the first session turn has been committed.
        let turn = stored.turn_id.as_deref().ok_or_else(|| anyhow::anyhow!("Question has no active turn"))?;
        let current: Vec<u8> = db.query_row(
            "SELECT current FROM session_recovery WHERE id=?1 AND session_key=?2 AND done=0 AND stopped=0",
            params![turn, stored.question.session_id], |row| row.get(0),
        )?;
        let request: beale_contracts::v1::SubmitSessionTurnRequest = prost::Message::decode(current.as_slice())?;
        ensure!(request.workspace_id == workspace, "Question turn workspace changed");
        Ok((crate::runner::Profile {
            id:"question-advice".into(), provider:request.provider, method:request.method,
            model:request.model, reasoning_effort:request.reasoning_effort,
            // Native custom model names already contain their provider qualifier.
            custom_provider_id:String::new(),
        }, workspace, None))
    })
}

#[cfg(test)]
mod timeout_tests {
    use super::*;
    fn fixture() -> (std::path::PathBuf, SessionState) {
        let root =
            std::env::temp_dir().join(format!("beale-question-example-{}", uuid::Uuid::new_v4()));
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        (root, state)
    }
    fn question(state: &SessionState) -> Stored {
        create(
            state,
            &Owner {
                workspace: "workspace-example",
                session: "session-example",
                agent: "scout-example",
                role: "scout",
                operation: "question-example",
                assignment: None,
            },
            Request {
                draft: Draft {
                    question: "Choose a synthetic report format".into(),
                    options: vec!["Text".into(), "Table".into()],
                },
                kind: Kind::Question,
                action: String::new(),
                fingerprint: "example-fingerprint".into(),
            },
        )
        .unwrap()
    }

    fn replay(stored: &Stored) -> Request {
        Request {
            draft: stored.question.draft.clone(),
            kind: stored.question.kind,
            action: stored.question.action.clone(),
            fingerprint: "example-fingerprint".into(),
        }
    }
    fn owner() -> Owner<'static> {
        Owner {
            workspace: "workspace-example",
            session: "session-example",
            agent: "scout-example",
            role: "scout",
            operation: "question-example",
            assignment: None,
        }
    }
    fn age_question(state: &SessionState) {
        state
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE session_questions SET created_ms=?1",
                    [crate::time_limit::now_ms() - DELEGATE_AFTER_MS - 1],
                )?;
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn classic_task_question_resumes_with_advice_without_inventing_an_operator_answer() {
        let (root, state) = fixture();
        let stored = question(&state);
        age_question(&state);
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let copy = calls.clone();
        let result = wait_answer_with_advice(&state, &owner(), replay(&stored), move |_, _| {
            copy.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
            std::future::ready(Ok("Inspect permitted compute and prepare the example artifact. No operator facts or consent were obtained.".into()))
        }, std::time::Duration::from_secs(1)).await.unwrap();
        assert_eq!(result.0.id, stored.question.id);
        assert!(matches!(result.1, Answer::Delegated { .. }));
        assert!(!result.1.valid(&result.0.draft));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            pending(&state, "session-example")
                .unwrap()
                .questions
                .is_empty()
        );
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn advice_timeout_returns_no_consent_and_does_not_park_the_agent() {
        let (root, state) = fixture();
        let stored = question(&state);
        age_question(&state);
        let (_, answer) = wait_answer_with_advice(
            &state,
            &owner(),
            replay(&stored),
            |_, _| std::future::pending::<Result<String>>(),
            std::time::Duration::from_millis(10),
        )
        .await
        .unwrap();
        let Answer::Delegated { text } = answer else {
            panic!("Advice was not distinguished from an operator answer")
        };
        assert!(text.contains("No operator answer, fact or consent was obtained"));
        assert!(text.contains("question-dependent action unresolved"));
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn review_and_interrupted_effect_questions_still_require_operator_input() {
        for kind in [Kind::Review, Kind::Question] {
            let (root, state) = fixture();
            let seed = question(&state);
            let mut request = replay(&seed);
            request.kind = kind;
            request.action = "Inspect the interrupted synthetic operation before acknowledging its unknown outcome.".into();
            request.fingerprint = format!("operator-required-{kind:?}");
            let stored = create(&state, &owner(), replay_review(&request)).unwrap();
            age_question(&state);
            let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let copy = calls.clone();
            let asking = owner();
            let wait = wait_answer_with_advice(
                &state,
                &asking,
                request,
                move |_, _| {
                    copy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    std::future::ready(Ok("Not an operator answer".into()))
                },
                std::time::Duration::from_millis(10),
            );
            let reply = async {
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
                save_answer(
                    &state,
                    &AnswerRequest {
                        session_id: stored.question.session_id.clone(),
                        question_id: stored.question.id.clone(),
                        answer: Answer::Option { index: 1 },
                    },
                )
                .unwrap();
            };
            let (result, ()) = tokio::join!(wait, reply);
            assert_eq!(result.unwrap().1, Answer::Option { index: 1 });
            assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
            drop(state);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    fn replay_review(request: &Request) -> Request {
        Request {
            draft: request.draft.clone(),
            kind: request.kind,
            action: request.action.clone(),
            fingerprint: request.fingerprint.clone(),
        }
    }

    #[test]
    fn native_main_question_uses_its_active_turn_before_any_session_commit() {
        use beale_contracts::v1::{AuthMethod, ProviderId, SubmitSessionTurnRequest};
        let (root, state) = fixture();
        let request = SubmitSessionTurnRequest {
            session_id: "session-example".into(),
            workspace_id: "workspace-example".into(),
            provider: ProviderId::Openai as i32,
            method: AuthMethod::ApiKey as i32,
            model: "example-model".into(),
            prompt: "Operator permits preparing synthetic artifacts on the selected compute."
                .into(),
            ..Default::default()
        };
        crate::recovery::Recovery::admit(&state.db, "turn-example", &request).unwrap();
        let stored = question(&state);
        assert!(state.db.session("session-example").unwrap().is_none());
        let (profile, workspace, assignment) = delegation_profile(&state, &stored).unwrap();
        assert_eq!(workspace, "workspace-example");
        assert!(assignment.is_none());
        assert_eq!(
            crate::runner::profile_route(&profile).unwrap(),
            (
                beale_providers::Provider::OpenAi,
                beale_providers::AuthMode::ApiKey
            )
        );
        assert_eq!(profile.model, "example-model");
        assert_eq!(
            crate::runner::current_session_prompt(&state, "session-example").unwrap(),
            Some(request.prompt)
        );
        state
            .db
            .with_connection(|db| {
                db.execute(
                    "UPDATE session_questions SET workspace_id='workspace-other-example'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(delegation_profile(&state, &stored).is_err());
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[cfg(feature = "swarm")]
    #[test]
    fn interrupted_sleep_review_cleanup_is_scoped_to_its_operation() {
        let (root, state) = fixture();
        let stored = question(&state);
        let mut owner = Owner {
            workspace: "workspace-other-example",
            session: "session-example",
            agent: "scout-example",
            role: "scout",
            operation: "question-example",
            assignment: None,
        };
        let cancelled = || {
            state
                .db
                .with_connection(|db| {
                    Ok(db.query_row(
                        "SELECT cancelled FROM session_questions WHERE id=?1",
                        [&stored.question.id],
                        |row| row.get::<_, bool>(0),
                    )?)
                })
                .unwrap()
        };
        cancel_sleep_reviews(&state.db, &owner).unwrap();
        assert!(!cancelled());
        owner.workspace = "workspace-example";
        owner.operation = "other-operation-example";
        cancel_sleep_reviews(&state.db, &owner).unwrap();
        assert!(!cancelled());
        owner.operation = "question-example";
        cancel_sleep_reviews(&state.db, &owner).unwrap();
        assert!(cancelled());
        drop(state);
        assert!(
            root.canonicalize()
                .unwrap()
                .starts_with(std::env::temp_dir().canonicalize().unwrap())
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn timeout_is_five_minutes_exclusive_and_rearms_after_crash() {
        let (root, state) = fixture();
        let stored = question(&state);
        state
            .db
            .with_connection(|db| {
                db.execute("UPDATE session_questions SET created_ms=1000000", [])?;
                Ok(())
            })
            .unwrap();
        assert!(!claim_delegation(&state.db, &stored.question.id, 1_299_999).unwrap());
        assert!(claim_delegation(&state.db, &stored.question.id, 1_300_000).unwrap());
        assert!(!claim_delegation(&state.db, &stored.question.id, 1_300_001).unwrap());
        assert!(!claim_delegation(&state.db, &stored.question.id, 1_419_999).unwrap());
        assert!(claim_delegation(&state.db, &stored.question.id, 1_420_000).unwrap());
        finish_delegation(
            &state,
            &stored,
            "Use the synthetic text format. This is advice, not consent.",
        )
        .unwrap();
        let answer: Answer = state
            .db
            .with_connection(|db| {
                let saved: String =
                    db.query_row("SELECT answer FROM session_questions", [], |r| r.get(0))?;
                Ok(serde_json::from_str(&saved)?)
            })
            .unwrap();
        assert!(matches!(answer, Answer::Delegated { .. }));
        assert!(!claim_delegation(&state.db, &stored.question.id, 2_000_000).unwrap());
        assert_eq!(
            save_answer(
                &state,
                &AnswerRequest {
                    session_id: "session-example".into(),
                    question_id: stored.question.id,
                    answer: Answer::Option { index: 0 }
                }
            ),
            Err(StatusCode::CONFLICT)
        );
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn operator_reply_and_cancellation_win_over_late_guardian_results() {
        for cancelled in [false, true] {
            let (root, state) = fixture();
            let stored = question(&state);
            if cancelled {
                cancel(&state.db, &stored.question.id).unwrap();
            } else {
                save_answer(
                    &state,
                    &AnswerRequest {
                        session_id: "session-example".into(),
                        question_id: stored.question.id.clone(),
                        answer: Answer::Option { index: 1 },
                    },
                )
                .unwrap();
            }
            finish_delegation(&state, &stored, "Late synthetic advice").unwrap();
            let saved: Option<String> = state
                .db
                .with_connection(|db| {
                    Ok(db.query_row("SELECT answer FROM session_questions", [], |r| r.get(0))?)
                })
                .unwrap();
            if cancelled {
                assert!(saved.is_none());
            } else {
                assert_eq!(
                    serde_json::from_str::<Answer>(&saved.unwrap()).unwrap(),
                    Answer::Option { index: 1 }
                );
            }
            assert_eq!(
                save_answer(
                    &state,
                    &AnswerRequest {
                        session_id: "session-example".into(),
                        question_id: stored.question.id,
                        answer: Answer::Delegated {
                            text: "Spoofed advice".into()
                        }
                    }
                ),
                Err(StatusCode::BAD_REQUEST)
            );
            drop(state);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
