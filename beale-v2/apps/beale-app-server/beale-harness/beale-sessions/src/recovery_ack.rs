//! Operator acknowledgement closes an interrupted turn without retrying effects.
use super::*;
use beale_contracts::v1::{AcknowledgeSessionRecoveryRequest, SessionRecovery};

const UNKNOWN: &str = "Outcome unknown: the host was interrupted before recording this tool's result. The operator acknowledged checking its effects. This is not evidence of success or failure. Do not repeat the operation without inspecting its effects.";

pub(crate) fn view(
    state: &SessionState,
    id: &str,
) -> std::result::Result<SessionRecovery, StatusCode> {
    let saved = state
        .db
        .with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT request,done,error_status,stopped FROM session_recovery WHERE id=?1",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, Vec<u8>>(0)?,
                            r.get::<_, bool>(1)?,
                            r.get::<_, u16>(2)?,
                            r.get::<_, bool>(3)?,
                        ))
                    },
                )
                .optional()?)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let redactor = tool_runtime::host_redactor(state);
    let (unresolved_tools, after_event) = state.db.with_connection(|db| {
        let after: Option<i64> = db.query_row("SELECT after_event FROM session_recovery_acknowledgements WHERE job=?1", [id], |r| r.get(0)).optional()?;
        let mut tools = Vec::new();
        if saved.1 && saved.2 == 412 && after.is_none() {
            let mut query = db.prepare("SELECT request FROM session_recovery_tools WHERE job=?1 AND result IS NULL ORDER BY operation")?;
            for row in query.query_map([id], |r| r.get::<_,String>(0))? {
                let pending: beale_agent_loop::PendingCall = serde_json::from_str(&row?)?;
                tools.push(SessionToolDetailPage {
                    id: pending.publish_id,
                    name: pending.call.name,
                    arguments: redactor.redact(&pending.call.arguments).into_owned(),
                    output: "Tool outcome unknown; inspect its effects before acknowledging.".into(),
                    is_error: true,
                    ..Default::default()
                });
            }
        }
        Ok((tools, u64::try_from(after.unwrap_or(0))?))
    }).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (work_turn_number, work_elapsed_ms) = Recovery {
        db: state.db.clone(),
        id: id.into(),
    }
    .work_time()
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(SessionRecovery {
        work_turn_number,
        work_elapsed_ms,
        turn_id: id.into(),
        request: Some(
            SubmitSessionTurnRequest::decode(saved.0.as_slice())
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        unresolved_tools,
        after_event,
        stop_requested: saved.3 && !saved.1,
    })
}

pub(crate) async fn lookup_turn(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> std::result::Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    parse_id(&id)?;
    Ok(response(view(&state, &id)?))
}

impl Recovery {
    pub(super) fn acknowledge_tools(&self, tool_ids: &[String]) -> Result<()> {
        ensure!(
            !tool_ids.is_empty() && tool_ids.len() <= 32,
            "invalid tool acknowledgement"
        );
        let mut ids = tool_ids.to_vec();
        ids.sort();
        ensure!(
            ids.iter().all(|id| !id.is_empty() && id.len() <= 128)
                && ids.windows(2).all(|pair| pair[0] != pair[1]),
            "invalid tool acknowledgement"
        );
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let prior: Option<String> = tx.query_row("SELECT tool_ids FROM session_recovery_acknowledgements WHERE job=?1", [&self.id], |r| r.get(0)).optional()?;
            if let Some(prior) = prior {
                ensure!(serde_json::from_str::<Vec<String>>(&prior)? == ids, "acknowledgement conflict");
                return Ok(());
            }
            let (done,status,checkpoint,session): (bool,u16,String,String) = tx.query_row("SELECT done,error_status,checkpoint,session_key FROM session_recovery WHERE id=?1", [&self.id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            ensure!(done && status == 412, "turn is not awaiting reconciliation");
            let snapshot: Snapshot = serde_json::from_str(&checkpoint)?;
            let beale_agent_loop::Phase::Tools { calls, .. } = &snapshot.state.phase else { anyhow::bail!("no interrupted tool phase"); };
            let pending = {
                let mut q = tx.prepare("SELECT request FROM session_recovery_tools WHERE job=?1 AND result IS NULL ORDER BY operation")?;
                q.query_map([&self.id], |r| r.get::<_,String>(0))?.map(|r| Ok(serde_json::from_str::<beale_agent_loop::PendingCall>(&r?)?)).collect::<Result<Vec<_>>>()?
            };
            ensure!(pending.iter().map(|p| p.publish_id.clone()).collect::<Vec<_>>() == ids && pending.iter().all(|p| calls.contains(p)), "interrupted tools changed");
            let number: i64 = tx.query_row("SELECT coalesce(max(number),0)+1 FROM session_turns WHERE session_id=?1", [&session], |r| r.get(0))?;
            let at = tool_runtime::unix_ms();
            for (index, pending) in pending.iter().enumerate() {
                let receipt = ToolReceipt {
                    row: ToolCallRow { id: pending.publish_id.clone(), turn_number: number, ordinal: (snapshot.tools.len()+index) as i64, name: pending.call.name.clone(), summary: "Interrupted tool: outcome acknowledged as unknown".into(), arguments: pending.call.arguments.clone(), output: UNKNOWN.into(), is_error: true, agent_role: "main".into(), created_at_ms: at },
                    elapsed_ms: snapshot.elapsed_ms, goal: snapshot.goal.clone(), output: UNKNOWN.into(), review_unavailable: false,
                };
                tx.execute("UPDATE session_recovery_tools SET result=?3 WHERE job=?1 AND operation=?2 AND result IS NULL", params![self.id,pending.publish_id,serde_json::to_string(&receipt)?])?;
            }
            let cursor: i64 = tx.query_row("SELECT coalesce(max(sequence),0) FROM session_recovery_events WHERE job=?1", [&self.id], |r| r.get(0))?;
            tx.execute("INSERT INTO session_recovery_acknowledgements VALUES(?1,?2,?3,?4)", params![self.id,at,serde_json::to_string(&ids)?,cursor])?;
            tx.execute("UPDATE session_recovery SET done=0,stopped=1,error_status=0 WHERE id=?1", [&self.id])?;
            tx.commit()?;
            Ok(())
        })
    }
}

pub(crate) async fn acknowledge(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> std::result::Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let uuid = parse_id(&id)?;
    if body.len() > 8192 {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let request: AcknowledgeSessionRecoveryRequest = checked_body(&headers, &body)?;
    let saved = view(&state, &id)?;
    let recovery = Recovery {
        db: state.db.clone(),
        id,
    };
    // Fence the acknowledgement against a running/restarting engine. Idempotent
    // retries remain valid while the acknowledged turn is being finalized.
    let stops = state.turn_stops.lock().await;
    if stops.contains_key(&uuid) && saved.after_event == 0 {
        return Err(StatusCode::CONFLICT);
    }
    recovery
        .acknowledge_tools(&request.tool_ids)
        .map_err(|_| StatusCode::CONFLICT)?;
    drop(stops);
    let result = view(&state, &recovery.id)?;
    start(&state, recovery)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(response(result))
}
