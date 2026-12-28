//! Host-owned turn receipts, loop checkpoints, and replayable client streams.
//! A lost client never owns cancellation. Tool intents are recorded before
//! execution and are never re-executed when their outcome is unknown.
use super::*;
use anyhow::{Result, ensure};
use beale_storage::rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

#[path = "recovery_ack.rs"]
mod acknowledgement;
#[path = "recovery_clock.rs"]
mod clock;
#[cfg(test)]
pub(super) use acknowledgement::view;
pub(super) use acknowledgement::{acknowledge, lookup_turn};
#[cfg(feature = "swarm")]
pub(crate) use clock::WorkClock;

const SCHEMA: &str = "
CREATE TABLE session_recovery(id TEXT PRIMARY KEY, request BLOB NOT NULL, current BLOB NOT NULL,
 automatic INTEGER NOT NULL DEFAULT 0, seed TEXT, session_key TEXT, checkpoint TEXT, committed TEXT,
 stopped INTEGER NOT NULL DEFAULT 0, done INTEGER NOT NULL DEFAULT 0, error_status INTEGER NOT NULL DEFAULT 0, error_reason TEXT);
CREATE UNIQUE INDEX session_recovery_owner ON session_recovery(session_key) WHERE done=0 AND session_key IS NOT NULL;
CREATE TABLE session_recovery_events(job TEXT NOT NULL REFERENCES session_recovery(id),
 sequence INTEGER NOT NULL, event BLOB NOT NULL, PRIMARY KEY(job,sequence));
CREATE TABLE session_recovery_inferences(job TEXT NOT NULL REFERENCES session_recovery(id), operation TEXT NOT NULL, result TEXT NOT NULL, PRIMARY KEY(job,operation));
CREATE TABLE session_recovery_tools(job TEXT NOT NULL REFERENCES session_recovery(id),
 operation TEXT NOT NULL, request TEXT NOT NULL, result TEXT, PRIMARY KEY(job,operation));
";

pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("session-recovery", &[SCHEMA, "CREATE TABLE session_recovery_acknowledgements(job TEXT PRIMARY KEY REFERENCES session_recovery(id), at_ms INTEGER NOT NULL, tool_ids TEXT NOT NULL, after_event INTEGER NOT NULL);", "CREATE TABLE session_recovery_guest_progress(job TEXT NOT NULL REFERENCES session_recovery(id), assignment_id TEXT NOT NULL, last_sequence INTEGER NOT NULL, PRIMARY KEY(job,assignment_id));", "CREATE TABLE session_recovery_guest_events(job TEXT NOT NULL REFERENCES session_recovery(id), event_key TEXT NOT NULL, PRIMARY KEY(job,event_key));"])?;
    clock::migrate(db)
}

#[derive(Debug)]
struct AdmissionConflict;
impl std::fmt::Display for AdmissionConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("turn identity or session ownership conflict")
    }
}
impl std::error::Error for AdmissionConflict {}
pub(super) fn admission_status(error: anyhow::Error) -> StatusCode {
    if error.downcast_ref::<AdmissionConflict>().is_some() {
        StatusCode::CONFLICT
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

#[derive(Debug)]
pub(super) struct Uncertain;
impl std::fmt::Display for Uncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tool outcome is uncertain after interruption; reconcile it before continuing.")
    }
}
impl std::error::Error for Uncertain {}

#[derive(Clone)]
pub(super) struct Recovery {
    pub db: HostDatabase,
    pub id: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub state: beale_agent_loop::LoopState,
    pub tools: Vec<ToolCallRow>,
    pub reasoning: Vec<ReasoningSummaryRow>,
    pub commentary: Vec<CommentaryRow>,
    pub usage: Vec<ModelUsageRow>,
    pub segment: u32,
    pub elapsed_ms: u64,
    /// Goal signal encoded without introducing a dependency into shared DTOs.
    pub goal: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct ToolReceipt {
    pub row: ToolCallRow,
    pub elapsed_ms: u64,
    pub goal: Option<String>,
    pub output: String,
    pub review_unavailable: bool,
}

impl Recovery {
    pub fn admit(db: &HostDatabase, id: &str, request: &SubmitSessionTurnRequest) -> Result<Self> {
        let encoded = request.encode_to_vec();
        db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let existing: Option<Vec<u8>> = tx.query_row("SELECT request FROM session_recovery WHERE id=?1", [id], |r| r.get(0)).optional()?;
            if let Some(saved) = existing {
                if saved != encoded { return Err(AdmissionConflict.into()); }
                tx.commit()?;
                return Ok(());
            }
            if !request.session_id.is_empty() {
                let occupied: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM session_recovery r WHERE r.session_key=?1 AND r.id<>?2 AND (r.done=0 OR EXISTS(SELECT 1 FROM session_recovery_tools t WHERE t.job=r.id AND t.result IS NULL)))", params![request.session_id,id], |r| r.get(0))?;
                if occupied { return Err(AdmissionConflict.into()); }
            }
            tx.execute("INSERT INTO session_recovery(id,request,current,session_key) VALUES(?1,?2,?2,?3) ON CONFLICT(id) DO NOTHING", params![id, encoded,(!request.session_id.is_empty()).then_some(&request.session_id)])?;
            let saved: Vec<u8> = tx.query_row(
                "SELECT request FROM session_recovery WHERE id=?1",
                [id],
                |r| r.get(0),
            )?;
            if saved != encoded { return Err(AdmissionConflict.into()); }
            tx.commit()?;
            Ok(())
        })?;
        Ok(Self {
            db: db.clone(),
            id: id.into(),
        })
    }

    pub fn current(&self) -> Result<(SubmitSessionTurnRequest, bool)> {
        self.db.with_connection(|db| {
            let (bytes, automatic): (Vec<u8>, bool) = db.query_row(
                "SELECT current,automatic FROM session_recovery WHERE id=?1",
                [&self.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok((
                SubmitSessionTurnRequest::decode(bytes.as_slice())?,
                automatic,
            ))
        })
    }

    pub fn next(&self, request: &SubmitSessionTurnRequest) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute("UPDATE session_recovery SET current=?2,automatic=1,seed=NULL,checkpoint=NULL,committed=NULL WHERE id=?1", params![self.id,request.encode_to_vec()])?;
            Ok(())
        })
    }

    pub fn seed(&self, session: &StoredSession) -> Result<StoredSession> {
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET seed=COALESCE(seed,?2),session_key=COALESCE(session_key,?3) WHERE id=?1",
                params![self.id, serde_json::to_string(session)?,session.id],
            )?;
            let encoded: String = db.query_row(
                "SELECT seed FROM session_recovery WHERE id=?1",
                [&self.id],
                |r| r.get(0),
            )?;
            Ok(serde_json::from_str(&encoded)?)
        })
    }

    pub fn update_seed_title(&self, session_id: &str, title: &str) -> Result<()> {
        self.db.with_connection(|db| {
            let encoded: Option<String> = db
                .query_row(
                    "SELECT seed FROM session_recovery WHERE id=?1 AND committed IS NULL",
                    [&self.id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if let Some(encoded) = encoded {
                let mut seed: StoredSession = serde_json::from_str(&encoded)?;
                ensure!(seed.id == session_id, "session title seed mismatch");
                seed.title = title.to_owned();
                db.execute(
                    "UPDATE session_recovery SET seed=?2 WHERE id=?1 AND committed IS NULL",
                    params![self.id, serde_json::to_string(&seed)?],
                )?;
            }
            Ok(())
        })
    }

    pub fn failure_message(&self, message: &str) -> Result<()> {
        let message: String = message.chars().take(128).collect();
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET error_reason=?2 WHERE id=?1",
                params![self.id, message],
            )?;
            Ok(())
        })
    }
    fn error_message(&self, error: TurnError) -> String {
        if error == TurnError::Provider
            && let Ok(Some(message)) = self.db.with_connection(|db| {
                Ok(db.query_row(
                    "SELECT error_reason FROM session_recovery WHERE id=?1",
                    [&self.id],
                    |r| r.get::<_, Option<String>>(0),
                )?)
            })
        {
            return message;
        }
        error.message().into()
    }

    pub fn committed(&self) -> Result<Option<String>> {
        self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT committed FROM session_recovery WHERE id=?1",
                [&self.id],
                |r| r.get(0),
            )?)
        })
    }

    pub fn load(&self) -> Result<Option<Snapshot>> {
        self.db.with_connection(|db| {
            let value: Option<String> = db.query_row(
                "SELECT checkpoint FROM session_recovery WHERE id=?1",
                [&self.id],
                |r| r.get(0),
            )?;
            value
                .map(|s| serde_json::from_str(&s).map_err(Into::into))
                .transpose()
        })
    }

    pub fn save(&self, snapshot: &Snapshot) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE session_recovery SET checkpoint=?2 WHERE id=?1",
                params![self.id, serde_json::to_string(snapshot)?],
            )?;
            Ok(())
        })
    }

    pub fn inference(&self, operation: &str) -> Result<Option<beale_agent_loop::InferOutcome>> {
        self.db.with_connection(|db| {
            let value: Option<String> = db
                .query_row(
                    "SELECT result FROM session_recovery_inferences WHERE job=?1 AND operation=?2",
                    params![self.id, operation],
                    |r| r.get(0),
                )
                .optional()?;
            value
                .map(|s| serde_json::from_str(&s).map_err(Into::into))
                .transpose()
        })
    }
    pub fn save_inference(
        &self,
        operation: &str,
        result: &beale_agent_loop::InferOutcome,
    ) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "INSERT INTO session_recovery_inferences(job,operation,result) VALUES(?1,?2,?3)",
                params![self.id, operation, serde_json::to_string(result)?],
            )?;
            Ok(())
        })
    }

    pub fn tool_receipt(
        &self,
        pending: &beale_agent_loop::PendingCall,
    ) -> Result<Option<ToolReceipt>> {
        self.db.with_connection(|db| {
            let saved: Option<(String,Option<String>)> = db.query_row("SELECT request,result FROM session_recovery_tools WHERE job=?1 AND operation=?2", params![self.id,pending.publish_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            match saved {
                None => Ok(None),
                Some((request,result)) => {
                    ensure!(request == serde_json::to_string(pending)?, "tool identity conflict");
                    if result.is_none() && pending.call.name == beale_contracts::questions::TOOL { return Ok(None); }
                    Ok(Some(serde_json::from_str(&result.ok_or_else(|| anyhow::Error::new(Uncertain))?)?))
                }
            }
        })
    }

    pub fn begin_tool(
        &self,
        pending: &beale_agent_loop::PendingCall,
    ) -> Result<Option<ToolReceipt>> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let request = serde_json::to_string(pending)?;
            let saved: Option<(String,Option<String>)> = tx.query_row("SELECT request,result FROM session_recovery_tools WHERE job=?1 AND operation=?2", params![self.id,pending.publish_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((old,result)) = saved {
                ensure!(old == request, "tool identity conflict");
                if result.is_none() && pending.call.name == beale_contracts::questions::TOOL { return Ok(None); }
                let result = result.ok_or_else(|| anyhow::Error::new(Uncertain))?;
                return Ok(Some(serde_json::from_str(&result)?));
            }
            tx.execute("INSERT INTO session_recovery_tools(job,operation,request) VALUES(?1,?2,?3)", params![self.id,pending.publish_id,request])?;
            tx.commit()?;
            Ok(None)
        })
    }

    pub fn finish_tool(
        &self,
        pending: &beale_agent_loop::PendingCall,
        receipt: &ToolReceipt,
    ) -> Result<()> {
        self.db.with_connection(|db| {
            ensure!(db.execute("UPDATE session_recovery_tools SET result=?3 WHERE job=?1 AND operation=?2 AND result IS NULL", params![self.id,pending.publish_id,serde_json::to_string(receipt)?])? == 1, "tool receipt conflict");
            Ok(())
        })
    }

    pub fn append(&self, event: &SessionStreamEvent, terminal: bool) -> Result<()> {
        self.append_status(event, terminal, 0)
    }

    #[cfg(feature = "swarm")]
    pub fn guest_progress_cursor(&self, assignment_id: &str) -> Result<i64> {
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT last_sequence FROM session_recovery_guest_progress WHERE job=?1 AND assignment_id=?2",
                    [&self.id, assignment_id],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0))
        })
    }

    /// Commit the runner cursor and client event together for exact restart replay.
    #[cfg(feature = "swarm")]
    pub fn append_guest_progress(
        &self,
        assignment_id: &str,
        sequence: i64,
        event: Option<&SessionStreamEvent>,
    ) -> Result<()> {
        if let Some(event) = event {
            ensure!(
                session_stream_frame(event).is_some(),
                "session event too large"
            );
        }
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let old: i64 = tx.query_row(
                "SELECT last_sequence FROM session_recovery_guest_progress WHERE job=?1 AND assignment_id=?2",
                [&self.id, assignment_id],
                |row| row.get(0),
            ).optional()?.unwrap_or(0);
            if sequence > old {
                ensure!(sequence == old + 1, "guest progress sequence gap");
                if let Some(event) = event {
                    tx.execute("INSERT INTO session_recovery_events(job,sequence,event) SELECT ?1,COALESCE(MAX(sequence),0)+1,?2 FROM session_recovery_events WHERE job=?1", params![self.id,event.encode_to_vec()])?;
                }
                tx.execute("INSERT INTO session_recovery_guest_progress(job,assignment_id,last_sequence) VALUES(?1,?2,?3) ON CONFLICT(job,assignment_id) DO UPDATE SET last_sequence=excluded.last_sequence", params![self.id,assignment_id,sequence])?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Replay a live assigned-turn event at most once across host restarts.
    #[cfg(feature = "swarm")]
    pub fn append_guest_event_once(&self, key: &str, event: &SessionStreamEvent) -> Result<()> {
        ensure!(
            session_stream_frame(event).is_some(),
            "session event too large"
        );
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO session_recovery_guest_events(job,event_key) VALUES(?1,?2)",
                params![self.id, key],
            )?;
            if inserted != 0 {
                tx.execute(
                    "INSERT INTO session_recovery_events(job,sequence,event) SELECT ?1,COALESCE(MAX(sequence),0)+1,?2 FROM session_recovery_events WHERE job=?1",
                    params![self.id, event.encode_to_vec()],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    #[cfg(feature = "swarm")]
    pub fn mark_guest_event_seen(&self, key: &str) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "INSERT OR IGNORE INTO session_recovery_guest_events(job,event_key) VALUES(?1,?2)",
                params![self.id, key],
            )?;
            Ok(())
        })
    }

    pub fn append_status(
        &self,
        event: &SessionStreamEvent,
        terminal: bool,
        status: u16,
    ) -> Result<()> {
        ensure!(
            session_stream_frame(event).is_some(),
            "session event too large"
        );
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute("INSERT INTO session_recovery_events(job,sequence,event) SELECT ?1,COALESCE(MAX(sequence),0)+1,?2 FROM session_recovery_events WHERE job=?1", params![self.id,event.encode_to_vec()])?;
            if terminal { tx.execute("UPDATE session_recovery SET done=1,error_status=?2 WHERE id=?1", params![self.id,status])?; }
            tx.commit()?;
            Ok(())
        })
    }

    fn recovering_notice(&self) -> Result<()> {
        self.recovery_notice("Recovery: a host operation failed. Saved work is retained; retrying automatically. If this persists, check the app-server diagnostics.")
    }

    pub(crate) fn review_notice(db: &HostDatabase, session: &str) -> Result<()> {
        let id: Option<String> =
            db.with_connection(|db| {
                Ok(db.query_row(
                "SELECT id FROM session_recovery WHERE session_key=?1 AND done=0 AND stopped=0",
                [session], |row| row.get(0),
            ).optional()?)
            })?;
        if let Some(id) = id {
            Self { db: db.clone(), id }.recovery_notice(
                "Recovery: Auto-Review is temporarily unavailable. Retrying the review automatically. The tool has not run and saved work is retained.",
            )?;
        }
        Ok(())
    }

    fn recovery_notice(&self, text: &str) -> Result<()> {
        let event = SessionStreamEvent {
            kind: SessionStreamKind::Recovering as i32,
            text: text.into(),
            ..Default::default()
        };
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM session_recovery WHERE id=?1 AND done=0 AND stopped=0)",
                [&self.id], |row| row.get::<_, bool>(0),
            )? {
                return Ok(());
            }
            let previous: Option<Vec<u8>> = tx.query_row(
                "SELECT event FROM session_recovery_events WHERE job=?1 ORDER BY sequence DESC LIMIT 1",
                [&self.id], |row| row.get(0),
            ).optional()?;
            let encoded = event.encode_to_vec();
            // Report a failure streak once, including on reconnect. A new
            // streak after intervening progress receives its own notice.
            if previous.as_ref() != Some(&encoded) {
                tx.execute(
                    "INSERT INTO session_recovery_events(job,sequence,event) SELECT ?1,COALESCE(MAX(sequence),0)+1,?2 FROM session_recovery_events WHERE job=?1",
                    params![self.id, encoded],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    pub fn events(&self, after: u64) -> Result<(Vec<SessionStreamEvent>, bool)> {
        self.db.with_connection(|db| {
            let mut stmt = db.prepare("SELECT event FROM session_recovery_events WHERE job=?1 AND sequence>?2 ORDER BY sequence LIMIT 64")?;
            let bytes = stmt.query_map(params![self.id,i64::try_from(after)?], |r| r.get::<_,Vec<u8>>(0))?.collect::<std::result::Result<Vec<_>,_>>()?;
            let events = bytes.into_iter().map(|b| SessionStreamEvent::decode(b.as_slice()).map_err(Into::into)).collect::<Result<Vec<_>>>()?;
            let done = db.query_row("SELECT done FROM session_recovery WHERE id=?1", [&self.id], |r| r.get(0))?;
            Ok((events,done))
        })
    }
}

impl beale_storage::TurnExtension for Recovery {
    fn commit(
        &self,
        tx: &beale_storage::rusqlite::Transaction<'_>,
        turn: &beale_storage::CommittedTurn<'_>,
    ) -> Result<()> {
        tx.execute(
            "UPDATE session_recovery SET committed=?2 WHERE id=?1",
            params![self.id, turn.session.id],
        )?;
        Ok(())
    }
}

pub(super) async fn start(state: &SessionState, recovery: Recovery) -> Result<()> {
    let id = Uuid::parse_str(&recovery.id)?;
    let mut stops = state.turn_stops.lock().await;
    if stops.contains_key(&id) {
        return Ok(());
    }
    let (stopped, done): (bool, bool) = state.db.with_connection(|db| {
        Ok(db.query_row(
            "SELECT stopped,done FROM session_recovery WHERE id=?1",
            [&recovery.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })?;
    if done {
        return Ok(());
    }
    let (sender, receiver) = watch::channel(stopped);
    stops.insert(id, sender.clone());
    let state = state.clone();
    tokio::spawn(async move {
        let deadline_db = state.db.clone();
        let deadline_recovery = recovery.clone();
        let deadline_sender = sender.clone();
        let deadline_monitor = tokio::spawn(async move {
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                timer.tick().await;
                let session_id = deadline_db.with_connection(|db| {
                    Ok(db.query_row(
                        "SELECT session_key FROM session_recovery WHERE id=?1",
                        [&deadline_recovery.id],
                        |row| row.get::<_, Option<String>>(0),
                    )?)
                });
                if let Ok(Some(session_id)) = session_id
                    && let Ok(Some(limit)) = crate::time_limit::get(&deadline_db, &session_id)
                    && limit.hard(crate::time_limit::now_ms())
                {
                    let _ = deadline_db.with_connection(|db| {
                        db.execute(
                            "UPDATE session_recovery SET stopped=1 WHERE id=?1",
                            [&deadline_recovery.id],
                        )?;
                        Ok(())
                    });
                    deadline_sender.send_replace(true);
                    break;
                }
            }
        });
        // Drain into durable storage independently of every client connection.
        let (tx, mut rx) = mpsc::channel(32);
        let journal = recovery.clone();
        let writer = tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                journal.append(&event, false)?;
            }
            Ok::<_, anyhow::Error>(())
        });
        let outcome =
            engine::run_recoverable(state.clone(), Some(tx), Some(receiver), &recovery).await;
        deadline_monitor.abort();
        let written = writer.await;
        let status = outcome
            .as_ref()
            .err()
            .map_or(0, |error| error.status().as_u16());
        let retry = matches!(outcome, Err(TurnError::Internal));
        let event = match outcome {
            Ok(detail) => SessionStreamEvent {
                kind: SessionStreamKind::Completed as i32,
                detail: Some(detail),
                ..Default::default()
            },
            Err(error) => SessionStreamEvent {
                kind: SessionStreamKind::Failed as i32,
                text: recovery.error_message(error),
                ..Default::default()
            },
        };
        if retry {
            // Keep the receipt pending: a transient storage/host failure must
            // not turn a recoverable checkpoint into a terminal session error.
            if let Err(error) = recovery.recovering_notice() {
                beale_host_log::error!("session recovery notice could not be persisted: {error:#}");
            }
        } else if matches!(written, Ok(Ok(()))) {
            if let Err(error) = recovery.append_status(&event, true, status) {
                beale_host_log::error!("session recovery finalization failed: {error:#}");
            }
        } else {
            beale_host_log::error!("session recovery stream could not be persisted");
        }
        state.turn_stops.lock().await.remove(&id);
    });
    Ok(())
}

pub(super) async fn maintain(state: SessionState) {
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        timer.tick().await;
        if let Err(error) = sync_automations(&state).await {
            beale_host_log::error!("automation recovery failed: {error:#}");
        }
        let ids = state.db.with_connection(|db| {
            let mut stmt = db.prepare("SELECT id FROM session_recovery WHERE done=0")?;
            Ok(stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?)
        });
        if let Ok(ids) = ids {
            for id in ids {
                if let Err(error) = start(
                    &state,
                    Recovery {
                        db: state.db.clone(),
                        id,
                    },
                )
                .await
                {
                    beale_host_log::error!("session recovery could not start: {error:#}");
                }
            }
        }
    }
}

/// Reattach after a Desktop restart, including a first turn that has not yet
/// committed a session row. The original request must be replayed unchanged.
pub(super) async fn lookup(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> std::result::Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    parse_id(&id)?;
    // A completed newer turn supersedes an old startup failure. Still expose
    // unfinished work and unresolved effects regardless of receipt ordering.
    let saved = state.db.with_connection(|db| {
        Ok(db.query_row(
            "SELECT r.id FROM session_recovery r WHERE r.session_key=?1 AND (
                r.done=0
                OR EXISTS(SELECT 1 FROM session_recovery_tools t WHERE t.job=r.id AND t.result IS NULL)
                OR (r.committed IS NULL AND r.rowid=(SELECT max(rowid) FROM session_recovery WHERE session_key=?1))
            ) ORDER BY r.rowid DESC LIMIT 1",
            [&id], |r| r.get::<_,String>(0),
        ).optional()?)
    }).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result = if let Some(id) = saved {
        acknowledgement::view(&state, &id)?
    } else {
        beale_contracts::v1::SessionRecovery::default()
    };
    Ok(response(result))
}

pub(super) fn pending_summaries(
    state: &SessionState,
    sessions: &mut Vec<SessionSummary>,
) -> Result<()> {
    let seeds = state.db.with_connection(|db| {
        let mut stmt = db.prepare("SELECT seed FROM session_recovery WHERE seed IS NOT NULL AND committed IS NULL ORDER BY rowid DESC LIMIT 1024")?;
        Ok(stmt.query_map([], |r| r.get::<_,String>(0))?.collect::<std::result::Result<Vec<_>,_>>()?)
    })?;
    for seed in seeds {
        let seed: StoredSession = serde_json::from_str(&seed)?;
        if sessions.iter().any(|s| s.id == seed.id)
            || !state
                .workspaces
                .contains(&seed.workspace_id)
                .map_err(|_| anyhow::anyhow!("workspace unavailable"))?
        {
            continue;
        }
        // Existing archived sessions must not be reintroduced into the sidebar.
        if state.db.session(&seed.id)?.is_some() {
            continue;
        }
        sessions.push(SessionSummary {
            id: seed.id,
            workspace_id: seed.workspace_id,
            title: seed.title,
            agent_name: seed.agent_name,
            last_message_at_ms: seed.last_message_at_ms,
            finding_creations: 0,
            surface_creations: 0,
        });
    }
    Ok(())
}

/// Recover automation ownership before the legacy expired-claim sweep. The
/// durable turn uses the occurrence ID, so a restart cannot create a duplicate.
pub(super) async fn sync_automations(state: &SessionState) -> Result<()> {
    let rows = state.db.with_connection(|db| {
        let mut stmt = db.prepare("SELECT r.id,r.done,a.job_id,j.canceled,0 FROM session_recovery r JOIN automation_runs a ON a.id=r.id JOIN automation_jobs j ON j.id=a.job_id WHERE a.status=1
            UNION ALL SELECT r.id,r.done,a.job_id,j.canceled,1 FROM session_recovery r JOIN automation_definition_runs a ON a.id=r.id JOIN automation_definitions j ON j.id=a.job_id WHERE a.status=1")?;
        Ok(stmt.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,bool>(4)?)))?.collect::<std::result::Result<Vec<_>,_>>()?)
    })?;
    let now = tool_runtime::unix_ms();
    for (id, done, _job, canceled, independent) in rows {
        if done {
            let event = state.db.with_connection(|db| {
                let bytes: Vec<u8> = db.query_row("SELECT event FROM session_recovery_events WHERE job=?1 ORDER BY sequence DESC LIMIT 1", [&id], |r| r.get(0))?;
                Ok(SessionStreamEvent::decode(bytes.as_slice())?)
            })?;
            let session = event
                .detail
                .as_ref()
                .and_then(|d| d.summary.as_ref())
                .map(|s| s.id.as_str());
            let status = if canceled {
                4
            } else if event.kind == SessionStreamKind::Completed as i32 {
                2
            } else {
                3
            };
            let error = if status == 3 {
                "Session recovery requires attention."
            } else {
                ""
            };
            if independent {
                state
                    .db
                    .finish_definition_run(&id, session, status, error, now)?;
            } else {
                state
                    .db
                    .finish_automation_run(&id, session, status, error, now)?;
            }
        } else {
            if independent {
                state.db.renew_definition_lease(&id, now)?;
            } else {
                state.db.renew_automation_lease(&id, now)?;
            }
            if canceled {
                state.db.with_connection(|db| {
                    db.execute("UPDATE session_recovery SET stopped=1 WHERE id=?1", [&id])?;
                    Ok(())
                })?;
                if let Ok(id) = Uuid::parse_str(&id)
                    && let Some(stop) = state.turn_stops.lock().await.get(&id)
                {
                    stop.send_replace(true);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::registered_fixture_for_mode;
