use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use beale_contracts::v1::{
    AutomationJob, AutomationRun, CancelAutomationRequest, ListAutomationJobsResponse,
};
use beale_contracts::v1::{SessionDetail, SubmitSessionTurnRequest};
use beale_storage::{AutomationClaim, AutomationJobRow, AutomationRunRow, HostDatabase};

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

use super::{
    SessionState, TurnError,
    http::{authorized, checked_body, response},
    parse_id, run_turn,
};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis().min(i64::MAX as u128) as i64)
}

pub(super) async fn run_worker(state: SessionState) {
    let permits = Arc::new(Semaphore::new(4));
    let mut timer = tokio::time::interval(Duration::from_secs(5));
    #[cfg(feature = "swarms")]
    let mut recovery_cursor = (String::new(), String::new());
    #[cfg(feature = "swarms")]
    let mut retention = tokio::task::JoinSet::new();
    #[cfg(feature = "swarms")]
    let mut peer_recovery = super::distributed::peer_recovery::PeerRecovery::new(
        state.db.clone(),
        state.workspaces.root().to_path_buf(),
    );
    #[cfg(feature = "swarms")]
    let mut resume_cursor = String::new();
    loop {
        timer.tick().await;
        #[cfg(feature = "swarms")]
        {
            while retention.try_join_next().is_some() {}
            if retention.is_empty() {
                let state = state.clone();
                retention.spawn(async move {
                    if let Err(error) =
                        super::distributed::placement::lifecycle_maintenance(&state).await
                    {
                        beale_host_log::error!("Retention maintenance pending: {error:#}");
                    }
                });
            }
        }
        #[cfg(feature = "swarms")]
        if let Err(error) = peer_recovery.tick() {
            beale_host_log::error!("Peer recovery discovery remains pending: {error:#}");
        }
        #[cfg(feature = "swarms")]
        {
            let recovery_state = state.clone();
            let cursor = recovery_cursor.clone();
            match tokio::task::spawn_blocking(move || {
                let leaders =
                    super::distributed::recover_coordinators(&recovery_state, None, &cursor.0)?;
                super::distributed::LocalWorkerHost::recover_retained(&recovery_state, None)?;
                let workers =
                    super::distributed::recover_local_workers(&recovery_state, None, &cursor.1)?;
                super::distributed::local_allocation::reconcile(&recovery_state)?;
                anyhow::Ok((leaders, workers))
            })
            .await
            {
                Ok(Ok(next)) => {
                    recovery_cursor = next;
                    // Recovered executions and released capacity can make
                    // queued agents eligible.
                    super::hierarchy::scheduler::wake_all(&state);
                    super::hierarchy::scheduler::resume_idle(&state, &mut resume_cursor).await;
                }
                _ => {
                    beale_host_log::error!("Saved worker maintenance could not read host storage.")
                }
            }
        }
        let now = now_ms();
        if state.db.interrupt_automation_runs(now).is_err() {
            beale_host_log::error!("Beale automation recovery could not read host storage.");
            continue;
        }
        while let Ok(permit) = permits.clone().try_acquire_owned() {
            match state.db.claim_due_automation(now) {
                Ok(Some(claim)) => {
                    let state = state.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        execute_claim(state, claim).await;
                    });
                }
                Ok(None) => break,
                Err(_) => {
                    beale_host_log::error!("Beale automation scheduler could not claim a due job.");
                    break;
                }
            }
        }
    }
}

async fn execute_claim(state: SessionState, claim: AutomationClaim) {
    if let Err(error) = super::ensure_local_execution(
        &state.db,
        &SubmitSessionTurnRequest {
            session_id: claim.job_id.clone(),
            ..Default::default()
        },
    ) {
        if let Err(save_error) =
            state
                .db
                .finish_automation_run(&claim.run_id, None, 3, error.message(), now_ms())
        {
            beale_host_log::error!("Could not save unsupported automation outcome: {save_error:#}");
        }
        return;
    }
    let request = SubmitSessionTurnRequest {
        swarm_destinations: vec![],
        swarm_retention: None,
        swarm_pacing: Vec::new(),
        workspace_id: claim.workspace_id,
        session_id: String::new(),
        provider: claim.provider,
        method: claim.method,
        model: claim.model,
        prompt: claim.prompt,
        reasoning_effort: claim.options.reasoning_effort,
        goal_mode: claim.options.goal_mode,
        goal_max_turns: claim.options.goal_max_turns,
        goal_max_duration_minutes: claim.options.goal_max_duration_minutes,
        repeat_preset: String::new(),
        swarm_id: String::new(),
        swarm_models: vec![],
        swarm_node_concurrency: vec![],
        agent_role: String::new(),
        max_concurrent_workers: 0,
    };
    let heartbeat_db = state.db.clone();
    let heartbeat_id = claim.run_id.clone();
    let heartbeat_job_id = claim.job_id.clone();
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    // The first reason the heartbeat stopped the turn.
    let stopped = Arc::new(std::sync::OnceLock::new());
    let heartbeat_stopped = stopped.clone();
    let heartbeat = tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(2));
        timer.tick().await;
        loop {
            timer.tick().await;
            let beat = heartbeat(&heartbeat_db, &heartbeat_job_id, &heartbeat_id, now_ms());
            if beat == Heartbeat::Continue {
                continue;
            }
            let _ = heartbeat_stopped.set(beat);
            // A stopped turn still saves its activity, so it is never
            // dropped mid-tool; a canceled run keeps renewing its lease
            // while it saves.
            stop_tx.send_replace(true);
            if beat == Heartbeat::LeaseLost {
                break;
            }
        }
    });
    let outcome = run_turn(state.clone(), request, None, Some(stop_rx)).await;
    heartbeat.abort();
    let _ = heartbeat.await;
    let (session_id, status, error) = run_outcome(outcome, stopped.get().copied());
    match state.db.finish_automation_run(
        &claim.run_id,
        session_id.as_deref(),
        status,
        error,
        now_ms(),
    ) {
        Ok(true) => {}
        // The claim already lapsed and was recorded as interrupted.
        Ok(false) => beale_host_log::error!("Beale automation run lost its claim before saving."),
        Err(_) => beale_host_log::error!("Beale automation outcome could not be saved."),
    }
}

/// What one heartbeat observed about a running automation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heartbeat {
    Continue,
    /// The user canceled the job.
    Canceled,
    /// The lease lapsed and the run was recorded as interrupted.
    LeaseLost,
}

/// Renews the run's lease and checks for cancellation. Storage errors are
/// retried on the next beat: the lease outlasts many beats, and an error is
/// neither a cancellation nor proof that the claim was lost.
fn heartbeat(db: &HostDatabase, job_id: &str, run_id: &str, now: i64) -> Heartbeat {
    match db.renew_automation_lease(run_id, now) {
        Ok(true) => {}
        Ok(false) => return Heartbeat::LeaseLost,
        Err(error) => beale_host_log::error!("Automation lease renewal failed: {error:#}"),
    }
    match db.automation_job_canceled(job_id) {
        Ok(true) => Heartbeat::Canceled,
        Ok(false) => Heartbeat::Continue,
        Err(error) => {
            beale_host_log::error!("Automation cancel check failed: {error:#}");
            Heartbeat::Continue
        }
    }
}

/// The run record for a finished turn: its session, status, and error.
fn run_outcome(
    outcome: Result<SessionDetail, TurnError>,
    stopped: Option<Heartbeat>,
) -> (Option<String>, i32, &'static str) {
    match outcome {
        Ok(detail) => match (detail.summary, stopped) {
            (Some(summary), Some(Heartbeat::Canceled)) => {
                (Some(summary.id), 4, "Canceled by the user.")
            }
            (Some(summary), Some(Heartbeat::LeaseLost)) => (
                Some(summary.id),
                4,
                "The run stopped after its claim lapsed.",
            ),
            (Some(summary), _) => (Some(summary.id), 2, ""),
            (None, _) => (None, 3, "The run completed without a saved session."),
        },
        Err(TurnError::NotFound) => (None, 3, "The workspace is unavailable."),
        Err(TurnError::Conflict) => (None, 3, "The saved model or feature is unavailable."),
        Err(TurnError::Invalid) => (None, 3, "The saved job configuration is invalid."),
        Err(TurnError::Provider) => (None, 3, "The provider could not complete this run."),
        Err(_) => (None, 3, "The run could not complete."),
    }
}

pub(super) async fn list(
    State(state): State<SessionState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let jobs = state
        .db
        .automation_jobs()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let runs = state
        .db
        .automation_runs()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(response(ListAutomationJobsResponse {
        jobs: jobs.into_iter().map(wire_job).collect(),
        runs: runs.into_iter().map(wire_run).collect(),
    }))
}

fn wire_job(job: AutomationJobRow) -> AutomationJob {
    AutomationJob {
        id: job.id,
        session_id: job.session_id,
        workspace_id: job.workspace_id,
        title: job.title,
        repeat_preset: job.repeat_preset,
        next_run_at_ms: job.next_run_at_ms.max(0) as u64,
        last_run_at_ms: job.last_run_at_ms.max(0) as u64,
        canceled: job.canceled,
    }
}

fn wire_run(run: AutomationRunRow) -> AutomationRun {
    AutomationRun {
        id: run.id,
        job_id: run.job_id,
        session_id: run.session_id.unwrap_or_default(),
        title: run.title,
        started_at_ms: run.started_at_ms.max(0) as u64,
        completed_at_ms: run.completed_at_ms.unwrap_or_default().max(0) as u64,
        status: run.status,
        error: run.error,
    }
}

pub(super) async fn cancel(
    State(state): State<SessionState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: CancelAutomationRequest = checked_body(&headers, &body)?;
    parse_id(&request.id)?;
    let changed = state
        .db
        .cancel_automation(&request.id, request.series)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !changed {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(response(ListAutomationJobsResponse {
        jobs: state
            .db
            .automation_jobs()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .into_iter()
            .map(wire_job)
            .collect(),
        runs: state
            .db
            .automation_runs()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .into_iter()
            .map(wire_run)
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use beale_contracts::{AUTOMATIONS_CANCEL_PATH, AUTOMATIONS_PATH};
    use beale_storage::{HostDatabase, SessionRow, TurnRow};
    use prost::Message;

    use tower::ServiceExt;
    use uuid::Uuid;

    #[tokio::test]
    async fn lists_and_cancels_a_saved_series() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example scheduled session".to_owned(),
            created_at_ms: 1_800_000_000_000,
            last_message_at_ms: 1_800_000_000_000,
        };
        db.append_turn(
            &session,
            &TurnRow {
                number: 1,
                provider: 1,
                method: 1,
                model: "model-example".to_owned(),
                prompt: "Example prompt".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        db.add_automation_job(&session, "day").unwrap();
        let app = crate::router(
            "example-token".to_owned(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        let denied = Request::builder()
            .uri(AUTOMATIONS_PATH)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(denied).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let list = Request::builder()
            .uri(AUTOMATIONS_PATH)
            .header("authorization", "Bearer example-token")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(list).await.unwrap();
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        let listing = ListAutomationJobsResponse::decode(body).unwrap();
        assert_eq!(listing.jobs.len(), 1);
        assert_eq!(listing.jobs[0].title, session.title);
        assert_eq!(listing.runs.len(), 1);
        assert_eq!(listing.runs[0].session_id, session.id);
        assert_eq!(listing.runs[0].status, 2);
        let cancel = Request::builder()
            .method("POST")
            .uri(AUTOMATIONS_CANCEL_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(
                CancelAutomationRequest {
                    id: session.id.clone(),
                    series: true,
                }
                .encode_to_vec(),
            ))
            .unwrap();
        let reply = app.oneshot(cancel).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 4096).await.unwrap();
        assert!(ListAutomationJobsResponse::decode(body).unwrap().jobs[0].canceled);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn claimed_run_records_an_unavailable_workspace_failure() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example scheduled session".to_owned(),
            created_at_ms: 1_800_000_000_000,
            last_message_at_ms: 1_800_000_000_000,
        };
        db.append_turn(
            &session,
            &TurnRow {
                number: 1,
                provider: 1,
                method: 1,
                model: "model-example".to_owned(),
                prompt: "Example prompt".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        db.add_automation_job(&session, "minute").unwrap();
        let claim = db.claim_due_automation(1_800_000_060_000).unwrap().unwrap();
        let state = super::super::build_state(
            String::new(),
            beale_workspaces::WorkspaceStore::at(root.clone()).unwrap(),
        )
        .unwrap();
        execute_claim(state, claim).await;
        let run = db.automation_runs().unwrap().remove(0);
        assert_eq!(run.status, 3);
        assert_eq!(run.error, "The workspace is unavailable.");
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn heartbeat_stops_for_cancel_or_lost_claim_but_not_storage_errors() {
        let root =
            std::env::temp_dir().join(format!("beale-automation-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let anchor = 1_800_000_000_000_i64;
        let session = SessionRow {
            agent_name: String::new(),
            id: Uuid::new_v4().to_string(),
            workspace_id: Uuid::new_v4().to_string(),
            title: "Example scheduled session".to_owned(),
            created_at_ms: anchor,
            last_message_at_ms: anchor,
        };
        db.append_turn(
            &session,
            &TurnRow {
                number: 1,
                provider: 1,
                method: 1,
                model: "model-example".to_owned(),
                prompt: "Example prompt".to_owned(),
                answer: "Example answer".to_owned(),
                duration_ms: 1,
                internal_prompt: false,
            },
            true,
        )
        .unwrap();
        db.add_automation_job(&session, "minute").unwrap();
        let claim = db.claim_due_automation(anchor + 60_000).unwrap().unwrap();
        let beat = |now| heartbeat(&db, &claim.job_id, &claim.run_id, now);
        assert_eq!(beat(anchor + 62_000), Heartbeat::Continue);
        db.cancel_automation(&claim.job_id, true).unwrap();
        assert_eq!(beat(anchor + 64_000), Heartbeat::Canceled);
        // A failing cancel check is retried, never read as a cancellation.
        db.with_connection(|connection| {
            connection.execute_batch(
                "CREATE TEMP VIEW automation_jobs AS SELECT 'missing' AS id, 0 AS broken;",
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(beat(anchor + 66_000), Heartbeat::Continue);
        db.with_connection(|connection| {
            connection.execute_batch("DROP VIEW temp.automation_jobs;")?;
            Ok(())
        })
        .unwrap();
        // Once the lease lapses and the run is interrupted, the claim is lost.
        assert_eq!(db.interrupt_automation_runs(anchor + 200_000).unwrap(), 1);
        assert_eq!(beat(anchor + 200_000), Heartbeat::LeaseLost);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stopped_runs_record_their_session_as_interrupted() {
        let detail = || {
            Ok(SessionDetail {
                summary: Some(beale_contracts::v1::SessionSummary {
                    agent_name: String::new(),
                    id: "session-example".into(),
                    ..Default::default()
                }),
                ..Default::default()
            })
        };
        assert_eq!(
            run_outcome(detail(), Some(Heartbeat::Canceled)),
            (Some("session-example".into()), 4, "Canceled by the user.")
        );
        assert_eq!(run_outcome(detail(), Some(Heartbeat::LeaseLost)).1, 4);
        assert_eq!(
            run_outcome(detail(), None),
            (Some("session-example".into()), 2, "")
        );
        assert_eq!(
            run_outcome(Err(TurnError::Provider), Some(Heartbeat::Canceled)),
            (None, 3, "The provider could not complete this run.")
        );
    }
}
