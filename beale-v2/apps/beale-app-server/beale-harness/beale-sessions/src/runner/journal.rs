use super::*;
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

const MIGRATION: &str = "
CREATE TABLE runner_hosts(id TEXT PRIMARY KEY, resource_id TEXT NOT NULL, generation INTEGER NOT NULL DEFAULT 0, hello TEXT);
CREATE TABLE runner_tokens(digest TEXT PRIMARY KEY, runner_id TEXT NOT NULL, enrollment INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE runner_assignments(id TEXT PRIMARY KEY, runner_id TEXT NOT NULL, document TEXT NOT NULL, profile TEXT NOT NULL, completed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE runner_operations(assignment_id TEXT NOT NULL, id TEXT NOT NULL, attempt INTEGER NOT NULL,
 kind TEXT NOT NULL, fingerprint TEXT NOT NULL, state TEXT NOT NULL, response TEXT, request TEXT NOT NULL,
 PRIMARY KEY(assignment_id,id,attempt));
CREATE TABLE runner_executions(id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL, operation_id TEXT NOT NULL,
 attempt INTEGER NOT NULL, task TEXT NOT NULL, outcome TEXT);
CREATE TABLE runner_progress(assignment_id TEXT NOT NULL, operation_id TEXT NOT NULL, document TEXT NOT NULL,
 PRIMARY KEY(assignment_id,operation_id));
";

const RECOVERY_MIGRATION: &str = "
ALTER TABLE runner_hosts ADD COLUMN expected_instance TEXT;
ALTER TABLE runner_progress ADD COLUMN sequence INTEGER NOT NULL DEFAULT 0;
UPDATE runner_progress SET sequence=(SELECT count(*) FROM runner_progress p WHERE p.assignment_id=runner_progress.assignment_id AND p.rowid<=runner_progress.rowid);
CREATE UNIQUE INDEX runner_progress_sequence ON runner_progress(assignment_id,sequence);
";

// Host-owned control state survives socket and app-server restarts.
const CONTROL_MIGRATION: &str = "CREATE TABLE runner_controls(assignment_id TEXT PRIMARY KEY, epoch INTEGER NOT NULL, command TEXT NOT NULL);";
const DISPATCH_MIGRATION: &str =
    "CREATE TABLE runner_dispatch_receipts(id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL);";

/// Fresh host observation; socket absence alone does not imply process restart.
pub struct AssignmentObservation {
    pub assignment: Assignment,
    pub completed: bool,
    pub uncertain: bool,
}

/// Host-verified process replacement; resource identity must remain unchanged.
pub struct ProcessReplacement<'a> {
    pub runner_id: &'a str,
    pub resource_id: &'a str,
    pub previous_instance: &'a str,
    pub replacement_instance: &'a str,
    pub endpoint: &'a str,
}
#[derive(Clone)]
pub struct Journal {
    pub(super) db: HostDatabase,
}
pub(super) enum Begin {
    New(Box<Assignment>, Profile),
    Replay(Response),
}
#[derive(Clone)]
pub(super) struct Principal {
    pub runner_id: String,
    pub generation: i64,
    pub expires: u64,
    pub credential: String,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Called only after lease validation, inside the receipt transaction. Timestamps
/// come from host admission, not guest clocks or later evidence citation time.
fn record_evidence(
    db: &Connection,
    context: &OperationContext,
    attempt: u32,
    response: &mut Response,
) -> anyhow::Result<()> {
    let Response::ToolResult(result) = response else {
        return Ok(());
    };
    if result.is_error || result.review_unavailable || result.model_output.is_empty() {
        return Ok(());
    }
    let (request, started): (String, i64) = db.query_row(
        "SELECT request,started_at_ms FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=?3",
        params![context.lease.assignment_id,context.operation_id,attempt], |r| Ok((r.get(0)?,r.get(1)?)))?;
    let Request::CallTool(call) = serde_json::from_str(&request)? else {
        return Ok(());
    };
    if started == 0
        || ![
            "read",
            "bash",
            "sh",
            "zsh",
            "powershell",
            "shell",
            "web_fetch",
            "findings_verify",
        ]
        .contains(&call.payload.call.name.as_str())
    {
        return Ok(());
    }
    let (assignment, _, _) = saved_assignment(db, &context.lease.assignment_id)?;
    let source = beale_storage::tool_evidence::Source {
        id: call.payload.publish_id,
        workspace_id: assignment.workspace_id,
        session_id: assignment.session_id,
        assignment_id: context.lease.assignment_id.clone(),
        name: call.payload.call.name,
        output_sha256: beale_storage::tool_evidence::digest(&result.model_output),
        agent_role: assignment.role,
        started_at_ms: started,
    };
    beale_storage::tool_evidence::record(db, &source)?;
    result.model_output = format!(
        "Finding evidence reference: {}\n{}",
        serde_json::json!({"kind":"tool_call","reference":source.id}),
        result.model_output
    );
    Ok(())
}
fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn replayable_intent(request: &Request) -> bool {
    if matches!(request, Request::CallTool(op) if op.payload.call.name == beale_contracts::questions::TOOL)
    {
        return true;
    }
    if matches!(
        request,
        Request::Checkpoint(_) | Request::Progress(_) | Request::Complete(_)
    ) {
        return true;
    }
    #[cfg(feature = "swarm")]
    if let Request::CallTool(operation) = request {
        // Swarm mutations have their own atomic receipts/state transitions.
        // Recovery can finish the outer proxy receipt after a host crash.
        return operation.payload.call.name != beale_contracts::swarm::sleep::TOOL
            && beale_swarm::FEATURE.owns_tool(&operation.payload.call.name);
    }
    false
}
fn encode<T: serde::Serialize>(value: &T) -> anyhow::Result<String> {
    Ok(serde_json::to_string(value)?)
}
pub(super) fn saved_assignment(
    db: &Connection,
    id: &str,
) -> anyhow::Result<(Assignment, Profile, bool)> {
    let row: Option<(String, String, bool)> = db
        .query_row(
            "SELECT document,profile,completed FROM runner_assignments WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (assignment, profile, completed) = row.ok_or_else(|| fault(ErrorCode::StaleLease))?;
    Ok((
        serde_json::from_str(&assignment)?,
        serde_json::from_str(&profile)?,
        completed,
    ))
}
pub(super) fn check_assignment(
    db: &Connection,
    runner: &str,
    context: &OperationContext,
    now: u64,
) -> anyhow::Result<(Assignment, Profile)> {
    let (assignment, profile, completed) = saved_assignment(db, &context.lease.assignment_id)?;
    ensure_code(
        assignment.runner_id == runner
            && assignment.lease == context.lease
            && assignment.lease_expires_at_ms > now,
        ErrorCode::StaleLease,
    )?;
    ensure_code(
        assignment.config_revision == context.config_revision,
        ErrorCode::ConfigChanged,
    )?;
    ensure_code(!completed, ErrorCode::RevisionConflict)?;
    Ok((assignment, profile))
}
fn operation_row(
    db: &Connection,
    context: &OperationContext,
    attempt: u32,
) -> anyhow::Result<Option<(String, String, Option<String>)>> {
    Ok(db.query_row("SELECT fingerprint,state,response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=?3",
        params![context.lease.assignment_id, context.operation_id, attempt], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?)
}
pub(super) fn put_response(
    db: &Connection,
    context: &OperationContext,
    attempt: u32,
    response: &Response,
    state: &str,
    recorded_at: u64,
) -> anyhow::Result<()> {
    let count = db.execute("UPDATE runner_operations SET state=?4,response=?5,updated_at_ms=?6,finished_at_ms=CASE WHEN ?4='committed' THEN ?6 ELSE 0 END,review_stage=NULL WHERE assignment_id=?1 AND id=?2 AND attempt=?3",
        params![context.lease.assignment_id,context.operation_id,attempt,state,encode(response)?,i64::try_from(recorded_at)?])?;
    ensure_code(count == 1, ErrorCode::OperationConflict)?;
    let timed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operation_timings WHERE assignment_id=?1 AND operation_id=?2)",params![context.lease.assignment_id,context.operation_id],|r|r.get(0))?;
    if timed && state != "executing" {
        super::timings::transition(
            db,
            &context.lease.assignment_id,
            &context.operation_id,
            context.lease.epoch,
            None,
            recorded_at,
        )?;
    }
    Ok(())
}

fn check_checkpoint_receipts(
    db: &Connection,
    assignment: &Assignment,
    save: &SaveCheckpoint,
) -> anyhow::Result<()> {
    use beale_contracts::agent_state::{Ending, Phase};
    let old = &assignment.checkpoint.state;
    let next = &save.checkpoint.state;
    ensure_code(
        next.format == old.format
            && next.safeguard_recoveries >= old.safeguard_recoveries
            && next.safeguard_recoveries <= 1
            && next.executed_calls >= old.executed_calls
            && next.replayed_calls >= old.replayed_calls
            && old
                .completed
                .iter()
                .all(|(id, call)| next.completed.get(id) == Some(call)),
        ErrorCode::OperationConflict,
    )?;
    // Only incorporated receipts can justify a transition. Inference requests
    // are never read: they repeat the conversation and may have been dropped.
    let mut statement = db.prepare("SELECT id,CASE WHEN kind='call_tool' THEN request END,response FROM runner_operations WHERE assignment_id=?1 AND state='committed' AND kind IN ('infer','call_tool')")?;
    let rows = statement
        .query_map([&assignment.lease.assignment_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let receipts = rows
        .into_iter()
        .filter(|(id, _, _)| save.incorporated_operations.contains(id))
        .map(|(id, request, response)| {
            Ok((
                id,
                request
                    .map(|request| serde_json::from_str::<Request>(&request))
                    .transpose()?,
                serde_json::from_str::<Response>(&response)?,
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    if next.safeguard_recoveries > old.safeguard_recoveries {
        ensure_code(
            receipts.iter().any(|(id, _, response)| {
                matches!(response, Response::Inference(InferenceResult::Safeguard))
                    && save.incorporated_operations.contains(id)
            }),
            ErrorCode::OperationConflict,
        )?;
    }
    if next.context_compactions > old.context_compactions {
        ensure_code(
            next.context_compactions == old.context_compactions + 1
                && next.context_usage.is_none()
                && receipts.iter().any(|(_, _, response)| {
                    matches!(response, Response::Inference(InferenceResult::Compacted { input, .. })
                        if input == &next.input)
                }),
            ErrorCode::OperationConflict,
        )?;
    }
    for (id, completed) in &next.completed {
        if old.completed.contains_key(id) {
            continue;
        }
        ensure_code(receipts.iter().any(|(operation, request, response)| {
            matches!((request,response),(Some(Request::CallTool(op)),Response::ToolResult(result))
                if op.payload.call.id == *id && op.payload.call.name == completed.name
                    && beale_agent_loop::canonical_arguments(&op.payload.call.arguments).1 == completed.arguments
                    && (result.model_output == completed.output
                        || beale_tools::is_model_preview(&result.model_output, &completed.output))
                    && save.incorporated_operations.contains(operation))
        }), ErrorCode::OperationConflict)?;
    }
    if let Phase::Tools { calls, .. } = &next.phase {
        for pending in calls {
            let already_pending =
                matches!(&old.phase,Phase::Tools { calls,.. } if calls.contains(pending));
            ensure_code(
                already_pending
                    || receipts.iter().any(|(id, _, response)| {
                        matches!(response,Response::Inference(InferenceResult::Completed {calls,..})
                    if calls.contains(&pending.call) && save.incorporated_operations.contains(id))
                    }),
                ErrorCode::OperationConflict,
            )?;
        }
    }
    if let Phase::Done {
        answer,
        ending: Ending::Answer,
        ..
    } = &next.phase
    {
        let already_done = matches!(&old.phase,Phase::Done { answer: prior,ending: Ending::Answer,.. } if prior == answer);
        ensure_code(
            already_done || receipts.iter().any(|(id, _, response)| {
                matches!(response,Response::Inference(InferenceResult::Completed {text,calls,continue_after_answer:None,..})
                if text == answer && calls.is_empty() && save.incorporated_operations.contains(id))
            }),
            ErrorCode::OperationConflict,
        )?;
    }
    Ok(())
}

/// A failed or empty inference may be repeated as the next attempt.
fn retryable(response: &Response) -> bool {
    matches!(
        response,
        Response::Inference(InferenceResult::Failed {
            retryable: true,
            ..
        })
    ) || matches!(response, Response::Inference(InferenceResult::Completed {text,calls,..}) if text.trim().is_empty() && calls.is_empty())
}

/// Drops the stored bodies of requests a committed checkpoint has superseded.
/// Each inference request repeats the whole conversation and each checkpoint
/// request repeats the whole state, so retaining them grows quadratically. The
/// fingerprint still detects a conflicting replay, and the response is kept.
/// The latest attempt of a retryable inference keeps its body, because the
/// next attempt is compared with it.
fn drop_superseded_requests(
    db: &Connection,
    assignment: &str,
    incorporated: &[String],
) -> anyhow::Result<()> {
    for id in incorporated {
        let latest: Option<(u32, Option<String>)> = db
            .query_row(
                "SELECT attempt,response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND kind='infer' ORDER BY attempt DESC LIMIT 1",
                params![assignment, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((attempt, response)) = latest else {
            continue;
        };
        let keep = match response {
            Some(response) => retryable(&serde_json::from_str(&response)?),
            None => true,
        };
        db.execute(
            "UPDATE runner_operations SET request='' WHERE assignment_id=?1 AND id=?2 AND kind='infer' AND state='committed' AND attempt<?3",
            params![assignment, id, if keep { attempt } else { attempt.saturating_add(1) }],
        )?;
    }
    db.execute(
        "UPDATE runner_operations SET request='' WHERE assignment_id=?1 AND kind='checkpoint' AND state='committed'",
        [assignment],
    )?;
    Ok(())
}

impl Journal {
    /// An assigned/offline runner has not necessarily started its agent loop.
    /// Memory accounting waits for canonical loop activity before settling it.
    pub fn has_activity(&self, assignment: &str) -> anyhow::Result<bool> {
        self.db.with_connection(|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND kind IN ('infer','call_tool','checkpoint'))",[assignment],|r|r.get(0))?))
    }
    pub fn descriptor(&self, runner: &str) -> anyhow::Result<Option<Hello>> {
        self.db.with_connection(|db| {
            let value: Option<String> = db.query_row(
                "SELECT hello FROM runner_hosts WHERE id=?1",
                [runner],
                |r| r.get(0),
            )?;
            Ok(value.map(|s| serde_json::from_str(&s)).transpose()?)
        })
    }
    pub fn pending_instance(&self, runner: &str) -> anyhow::Result<Option<String>> {
        self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT CASE WHEN hello IS NULL THEN expected_instance END FROM runner_hosts WHERE id=?1",
                [runner],
                |row| row.get(0),
            )?)
        })
    }
    /// Registered process identity, not socket liveness. A disconnected runner
    /// retains assignments and capacity; this never authorizes a replacement.
    pub fn ready(&self, runner: &str) -> anyhow::Result<bool> {
        self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT hello IS NOT NULL FROM runner_hosts WHERE id=?1",
                [runner],
                |r| r.get(0),
            )?)
        })
    }
    /// The launcher confirms it has not attempted startup before renewing a
    /// first-use enrollment. This cannot renew a known or replaced process.
    pub fn renew_initial_enrollment(
        &self,
        runner: &str,
        resource: &str,
        endpoint: &str,
        now: u64,
    ) -> anyhow::Result<Bootstrap> {
        ensure_code(
            endpoint.starts_with("ws://") || endpoint.starts_with("wss://"),
            ErrorCode::Invalid,
        )?;
        let token = secret();
        let expires = now
            .checked_add(60_000)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let unstarted:bool=tx.query_row("SELECT resource_id=?2 AND hello IS NULL AND expected_instance IS NULL FROM runner_hosts WHERE id=?1",params![runner,resource],|r|r.get(0))?;
            ensure_code(unstarted,ErrorCode::StaleLease)?;
            tx.execute("DELETE FROM runner_tokens WHERE runner_id=?1",[runner])?;
            tx.execute("UPDATE runner_hosts SET generation=generation+1 WHERE id=?1",[runner])?;
            tx.execute("INSERT INTO runner_tokens VALUES(?1,?2,1,?3)",params![digest(token.as_bytes()),runner,i64::try_from(expires)?])?;
            tx.commit()?;Ok(())
        })?;
        Ok(Bootstrap {
            endpoint: endpoint.into(),
            enrollment_token: token,
            expires_at_ms: expires,
            replacement_instance: None,
        })
    }
    /// Swarm-facing control hook; does not choose or launch infrastructure.
    pub fn control(&self, lease: &Lease, command: Control) -> anyhow::Result<()> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (assignment, _, completed) = saved_assignment(&tx, &lease.assignment_id)?;
            ensure_code(assignment.lease == *lease && !completed, ErrorCode::StaleLease)?;
            tx.execute("INSERT INTO runner_controls VALUES(?1,?2,?3) ON CONFLICT(assignment_id) DO UPDATE SET epoch=excluded.epoch,command=excluded.command",
                params![lease.assignment_id,i64::try_from(lease.epoch)?,encode(&command)?])?;
            tx.commit()?; Ok(())
        })
    }

    pub(crate) fn controls(&self, runner: &str) -> anyhow::Result<Vec<(Lease, Control)>> {
        self.db.with_connection(|db| {
            let mut query = db.prepare("SELECT c.assignment_id,c.epoch,c.command,a.document FROM runner_controls c JOIN runner_assignments a ON a.id=c.assignment_id WHERE a.runner_id=?1 AND a.completed=0")?;
            let rows = query.query_map([runner], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?.collect::<Result<Vec<_>,_>>()?;
            let mut controls=Vec::new();
            for (id,epoch,command,document) in rows {
                let assignment: Assignment=serde_json::from_str(&document)?;
                let lease=Lease {assignment_id:id,epoch:u64::try_from(epoch)?};
                if assignment.lease==lease { controls.push((lease,serde_json::from_str(&command)?)); }
            }
            Ok(controls)
        })
    }

    pub fn open(db: HostDatabase) -> anyhow::Result<Self> {
        db.migrate_schema(
            "guest-runner",
            &[
                MIGRATION,
                RECOVERY_MIGRATION,
                CONTROL_MIGRATION,
                DISPATCH_MIGRATION,
                "ALTER TABLE runner_operations ADD COLUMN started_at_ms INTEGER NOT NULL DEFAULT 0;",
                "ALTER TABLE runner_executions ADD COLUMN approved_scope TEXT;",
                // Request bodies that no later operation can read.
                "UPDATE runner_operations SET request='' WHERE state='committed' AND (kind='checkpoint' OR (kind='infer' AND assignment_id IN (SELECT id FROM runner_assignments WHERE completed=1)));",
                "ALTER TABLE runner_operations ADD COLUMN updated_at_ms INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE runner_operations ADD COLUMN finished_at_ms INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE runner_operations ADD COLUMN epoch INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE runner_operations ADD COLUMN review_stage TEXT;
                 ALTER TABLE runner_progress ADD COLUMN recorded_at_ms INTEGER NOT NULL DEFAULT 0;
                 CREATE INDEX runner_operations_activity ON runner_operations(assignment_id,kind,started_at_ms);",
            ],
        )?;
        super::resources::migrate(&db)?;
        super::timings::migrate(&db)?;
        // Called once by SessionRuntime, never on WebSocket reconnect.
        db.with_connection(|db| {
            // Inference cannot execute tools. A host restart can safely ask
            // the shared loop for a fresh provider attempt; tool intents stay
            // indeterminate until their durable outcome is reconciled.
            super::timings::interrupt_on(db,None)?;
            let interrupted = Response::Inference(InferenceResult::Failed {
                retryable: true, message: "App server restarted during inference; retrying from the saved conversation.".into(),
            });
            db.execute("UPDATE runner_operations SET state='committed',response=?1 WHERE kind='infer' AND state IN ('running','indeterminate')", [encode(&interrupted)?])?;
            db.execute("UPDATE runner_operations SET state='indeterminate' WHERE state IN ('running','executing')", [])?;
            // Neither wait can dispatch an effect. Re-enter the original call
            // with its fingerprint intact and require a fresh review.
            db.execute("UPDATE runner_operations SET state='user_retry' WHERE state IN ('waiting_user','reviewing')", [])?;
            let mut query = db.prepare("SELECT assignment_id,id,request FROM runner_operations WHERE state='indeterminate' AND kind='call_tool'")?;
            let records = query.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<Result<Vec<_>,_>>()?;
            for (assignment, id, request) in records {
                if matches!(serde_json::from_str::<Request>(&request), Ok(Request::CallTool(op)) if op.payload.call.name == beale_contracts::questions::TOOL) {
                    db.execute("UPDATE runner_operations SET state='user_retry' WHERE assignment_id=?1 AND id=?2 AND state='indeterminate'", params![assignment,id])?;
                }
            }
            Ok(())
        })?;
        Ok(Self { db })
    }

    pub fn enroll(
        &self,
        resource: &str,
        endpoint: &str,
        now: u64,
    ) -> anyhow::Result<(String, Bootstrap)> {
        ensure_code(
            valid_id(resource) && (endpoint.starts_with("wss://") || endpoint.starts_with("ws://")),
            ErrorCode::Invalid,
        )?;
        let runner_id = Uuid::new_v4().to_string();
        let token = secret();
        let expires = now
            .checked_add(60_000)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "INSERT INTO runner_hosts(id,resource_id) VALUES(?1,?2)",
                params![runner_id, resource],
            )?;
            tx.execute(
                "INSERT INTO runner_tokens VALUES(?1,?2,1,?3)",
                params![digest(token.as_bytes()), runner_id, i64::try_from(expires)?],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        Ok((
            runner_id,
            Bootstrap {
                endpoint: endpoint.to_owned(),
                enrollment_token: token,
                expires_at_ms: expires,
                replacement_instance: None,
            },
        ))
    }

    /// Re-enroll a replacement process on the same resource. Old credentials and
    /// epochs are revoked atomically; no unfinished operation is replayed.
    pub fn replace_process(
        &self,
        replacement: ProcessReplacement<'_>,
        now: u64,
    ) -> anyhow::Result<Bootstrap> {
        let ProcessReplacement {
            runner_id: runner,
            resource_id: resource,
            previous_instance,
            replacement_instance,
            endpoint,
        } = replacement;
        ensure_code(
            valid_id(replacement_instance)
                && previous_instance != replacement_instance
                && (endpoint.starts_with("ws://") || endpoint.starts_with("wss://")),
            ErrorCode::Invalid,
        )?;
        let token = secret();
        let expires = now
            .checked_add(60_000)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (saved_resource,hello,expected):(String,Option<String>,Option<String>)=tx.query_row("SELECT resource_id,hello,expected_instance FROM runner_hosts WHERE id=?1",[runner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            ensure_code(saved_resource==resource,ErrorCode::StaleLease)?;
            let previous=if let Some(hello)=hello {serde_json::from_str::<Hello>(&hello)?.instance_id}else{expected.ok_or_else(||fault(ErrorCode::StaleLease))?};
            ensure_code(previous==previous_instance,ErrorCode::StaleLease)?;
            tx.execute("DELETE FROM runner_tokens WHERE runner_id=?1",[runner])?;
            tx.execute("UPDATE runner_hosts SET generation=generation+1,hello=NULL,expected_instance=?2 WHERE id=?1",params![runner,replacement_instance])?;
            tx.execute("INSERT INTO runner_tokens VALUES(?1,?2,1,?3)",params![digest(token.as_bytes()),runner,i64::try_from(expires)?])?;
            let mut query=tx.prepare("SELECT document FROM runner_assignments WHERE runner_id=?1 AND completed=0")?;
            let documents=query.query_map([runner],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            drop(query);
            for document in documents {
                let mut assignment:Assignment=serde_json::from_str(&document)?;
                let control: Option<String> = tx.query_row(
                    "SELECT command FROM runner_controls WHERE assignment_id=?1 AND epoch=?2",
                    params![assignment.lease.assignment_id, i64::try_from(assignment.lease.epoch)?],
                    |row| row.get(0),
                ).optional()?;
                if control.as_deref().map(serde_json::from_str::<Control>).transpose()? == Some(Control::Stop) {
                    // The old process is gone. A replacement must not restart stopped work.
                    Self::abandon_on(&tx, &assignment.lease.assignment_id, now,
                        "A stopped guest runner was replaced before cancellation was confirmed.")?;
                    continue;
                }
                assignment.lease.epoch=assignment.lease.epoch.checked_add(1).ok_or_else(||fault(ErrorCode::Invalid))?;
                assignment.lease_expires_at_ms=now.checked_add(LEASE_MS).ok_or_else(||fault(ErrorCode::Invalid))?;
                tx.execute("UPDATE runner_assignments SET document=?2 WHERE id=?1",params![assignment.lease.assignment_id,encode(&assignment)?])?;
                tx.execute("UPDATE runner_operations SET state=CASE WHEN state='reviewing' THEN 'user_retry' ELSE 'indeterminate' END WHERE assignment_id=?1 AND state IN ('running','executing','reviewing')",[&assignment.lease.assignment_id])?;
            }
            tx.commit()?;Ok(())
        })?;
        Ok(Bootstrap {
            endpoint: endpoint.into(),
            enrollment_token: token,
            expires_at_ms: expires,
            replacement_instance: Some(replacement_instance.into()),
        })
    }

    /// Retry an interrupted replacement bootstrap without changing its fenced
    /// assignment history. Only the host can reissue this process-bound token.
    pub fn renew_enrollment(
        &self,
        runner: &str,
        resource: &str,
        instance: &str,
        endpoint: &str,
        now: u64,
    ) -> anyhow::Result<Bootstrap> {
        ensure_code(
            endpoint.starts_with("ws://") || endpoint.starts_with("wss://"),
            ErrorCode::Invalid,
        )?;
        let token = secret();
        let expires = now
            .checked_add(60_000)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (owner, expected, hello): (String, Option<String>, Option<String>) = tx.query_row(
                "SELECT resource_id,expected_instance,hello FROM runner_hosts WHERE id=?1",
                [runner],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            ensure_code(
                owner == resource && expected.as_deref() == Some(instance) && hello.is_none(),
                ErrorCode::StaleLease,
            )?;
            tx.execute("DELETE FROM runner_tokens WHERE runner_id=?1", [runner])?;
            tx.execute(
                "UPDATE runner_hosts SET generation=generation+1 WHERE id=?1",
                [runner],
            )?;
            tx.execute(
                "INSERT INTO runner_tokens VALUES(?1,?2,1,?3)",
                params![digest(token.as_bytes()), runner, i64::try_from(expires)?],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        Ok(Bootstrap {
            endpoint: endpoint.into(),
            enrollment_token: token,
            expires_at_ms: expires,
            replacement_instance: Some(instance.into()),
        })
    }

    pub(super) fn reconcile(
        &self,
        runner: &str,
        context: &OperationContext,
        query: &ExecutionQuery,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            check_assignment(db,runner,context,now)?;
            let mut records=Vec::new();
            for id in &query.execution_ids {
                let row:Option<(String,String,Option<String>,String)>=db.query_row("SELECT e.operation_id,e.task,e.outcome,o.state FROM runner_executions e JOIN runner_operations o ON o.assignment_id=e.assignment_id AND o.id=e.operation_id AND o.attempt=e.attempt WHERE e.id=?1 AND e.assignment_id=?2",params![id,context.lease.assignment_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
                let (operation_id,task,outcome,state)=row.ok_or_else(||fault(ErrorCode::OperationConflict))?;
                records.push(ExecutionRecord {execution_id:id.clone(),operation_id,task:serde_json::from_str(&task)?,outcome:outcome.map(|v|serde_json::from_str(&v)).transpose()?,status:match state.as_str(){"committed"=>OperationStatus::Committed,"executing"=>OperationStatus::Running,_=>OperationStatus::Indeterminate}});
            }
            Ok(Response::Executions {records})
        })
    }

    pub(super) fn connect(&self, token: &str, now: u64) -> anyhow::Result<(Principal, String)> {
        ensure_code(token.len() == 64, ErrorCode::Unavailable)?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let hashed = digest(token.as_bytes());
            let row: Option<(String, bool, i64)> = tx
                .query_row(
                    "SELECT runner_id,enrollment,expires FROM runner_tokens WHERE digest=?1",
                    [&hashed],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let (runner_id, enrollment, expires) =
                row.ok_or_else(|| fault(ErrorCode::Unavailable))?;
            let mut expires = u64::try_from(expires)?;
            ensure_code(expires > now, ErrorCode::Unavailable)?;
            let reconnect = if enrollment {
                let reconnect = secret();
                expires = now + 24 * 60 * 60 * 1000;
                tx.execute("DELETE FROM runner_tokens WHERE digest=?1", [&hashed])?;
                tx.execute(
                    "INSERT INTO runner_tokens VALUES(?1,?2,0,?3)",
                    params![
                        digest(reconnect.as_bytes()),
                        runner_id,
                        i64::try_from(expires)?
                    ],
                )?;
                reconnect
            } else {
                // Renewal stays in the authenticated upgrade. Keeping the token
                // allows retry when an upgrade response is lost.
                expires = now + 24 * 60 * 60 * 1000;
                tx.execute(
                    "UPDATE runner_tokens SET expires=?2 WHERE digest=?1",
                    params![hashed, i64::try_from(expires)?],
                )?;
                token.to_owned()
            };
            tx.execute(
                "UPDATE runner_hosts SET generation=generation+1 WHERE id=?1",
                [&runner_id],
            )?;
            let generation = tx.query_row(
                "SELECT generation FROM runner_hosts WHERE id=?1",
                [&runner_id],
                |r| r.get(0),
            )?;
            tx.commit()?;
            Ok((
                Principal {
                    runner_id,
                    generation,
                    expires,
                    credential: reconnect.clone(),
                },
                reconnect,
            ))
        })
    }

    pub(super) fn principal(&self, principal: &Principal, now: u64) -> anyhow::Result<()> {
        self.db.with_connection(|db| {
            let generation: i64 = db.query_row(
                "SELECT generation FROM runner_hosts WHERE id=?1",
                [&principal.runner_id],
                |r| r.get(0),
            )?;
            ensure_code(
                generation == principal.generation && principal.expires > now,
                ErrorCode::StaleLease,
            )
        })
    }

    pub(super) fn hello(&self, principal: &Principal, hello: &Hello) -> anyhow::Result<()> {
        Request::Hello(hello.clone())
            .validate()
            .map_err(|_| fault(ErrorCode::Invalid))?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let db = &tx;
            let (generation, expected): (i64, Option<String>) = db.query_row(
                "SELECT generation,expected_instance FROM runner_hosts WHERE id=?1",
                [&principal.runner_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            ensure_code(
                generation == principal.generation && principal.expires > super::now(),
                ErrorCode::StaleLease,
            )?;
            ensure_code(
                expected.as_ref().is_none_or(|id| id == &hello.instance_id),
                ErrorCode::StaleLease,
            )?;
            let previous: Option<String> = db.query_row(
                "SELECT hello FROM runner_hosts WHERE id=?1",
                [&principal.runner_id],
                |r| r.get(0),
            )?;
            if let Some(previous) = previous {
                ensure_code(
                    serde_json::from_str::<Hello>(&previous)? == *hello,
                    ErrorCode::StaleLease,
                )?;
            }
            db.execute(
                "UPDATE runner_hosts SET hello=?2 WHERE id=?1",
                params![principal.runner_id, encode(hello)?],
            )?;
            let mut query = db.prepare(
                "SELECT document FROM runner_assignments WHERE runner_id=?1 AND completed=0",
            )?;
            let documents = query
                .query_map([&principal.runner_id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(query);
            for document in documents {
                serde_json::from_str::<Assignment>(&document)?
                    .validate(hello)
                    .map_err(|_| fault(ErrorCode::UnsupportedCapability))?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Host-only assignment API; guests cannot choose a profile or workspace.
    pub fn assign(&self, assignment: &Assignment, profile: &Profile) -> anyhow::Result<()> {
        self.assign_inner(assignment, profile, false)
    }

    /// Swarm dispatch intents may be replayed after host restart or a lost
    /// acknowledgement, including after the assignment checkpoint advanced.
    pub fn assign_once(&self, assignment: &Assignment, profile: &Profile) -> anyhow::Result<()> {
        self.assign_inner(assignment, profile, true)
    }
    fn assign_inner(
        &self,
        assignment: &Assignment,
        profile: &Profile,
        idempotent: bool,
    ) -> anyhow::Result<()> {
        let mut intent = assignment.clone();
        intent.lease_expires_at_ms = 0;
        let fingerprint = digest(&serde_json::to_vec(&(intent, profile))?);
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if idempotent {
                let prior: Option<String> = tx
                    .query_row(
                        "SELECT fingerprint FROM runner_dispatch_receipts WHERE id=?1",
                        [&assignment.lease.assignment_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(prior) = prior {
                    ensure_code(prior == fingerprint, ErrorCode::OperationConflict)?;
                    return Ok(());
                }
            }
            if assignment.runner_id == HOST_RUNNER {
                ensure_code(
                    assignment
                        .tools
                        .iter()
                        .all(|tool| tool.location != ToolLocation::Guest),
                    ErrorCode::UnsupportedCapability,
                )?;
                assignment
                    .validate_executor(
                        if cfg!(windows) {
                            GuestOs::Windows
                        } else if cfg!(target_os = "macos") {
                            GuestOs::Macos
                        } else {
                            GuestOs::Linux
                        },
                        &assignment.required_capabilities,
                    )
                    .map_err(|_| fault(ErrorCode::UnsupportedCapability))?;
                tx.execute(
                    "INSERT OR IGNORE INTO runner_hosts(id,resource_id) VALUES(?1,?1)",
                    [HOST_RUNNER],
                )?;
            } else {
                let hello: Option<String> = tx.query_row(
                    "SELECT hello FROM runner_hosts WHERE id=?1",
                    [&assignment.runner_id],
                    |r| r.get(0),
                )?;
                assignment
                    .validate(&serde_json::from_str(
                        &hello.ok_or_else(|| fault(ErrorCode::Unavailable))?,
                    )?)
                    .map_err(|reason| {
                        beale_host_log::error!("guest assignment rejected: {reason}");
                        fault(ErrorCode::UnsupportedCapability)
                    })?;
            }
            ensure_code(
                profile.id == assignment.inference_profile_id,
                ErrorCode::ConfigChanged,
            )?;
            super::resources::check_snapshot(&tx, assignment)?;
            tx.execute(
                "INSERT INTO runner_assignments(id,runner_id,document,profile) VALUES(?1,?2,?3,?4)",
                params![
                    assignment.lease.assignment_id,
                    assignment.runner_id,
                    encode(assignment)?,
                    encode(profile)?
                ],
            )?;
            if idempotent {
                tx.execute(
                    "INSERT INTO runner_dispatch_receipts VALUES(?1,?2)",
                    params![assignment.lease.assignment_id, fingerprint],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Activity is visible only for a current, running, unblocked worker lease.
    #[cfg(feature = "surfaces")]
    pub(crate) fn surface_actor_active(
        &self,
        lease: &Lease,
        workspace: &str,
        time: u64,
    ) -> anyhow::Result<bool> {
        self.db.with_connection(|db| {
            let row: Option<(String, bool)> = db.query_row("SELECT document,completed FROM runner_assignments WHERE id=?1", [&lease.assignment_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((document, completed)) = row else { return Ok(false); };
            let assignment: Assignment = serde_json::from_str(&document)?;
            if completed || assignment.workspace_id != workspace || assignment.lease != *lease || assignment.lease_expires_at_ms <= time || matches!(assignment.checkpoint.state.phase, beale_contracts::agent_state::Phase::Done { .. }) { return Ok(false); }
            let blocked: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM runner_controls WHERE assignment_id=?1 AND epoch=?2 AND command<>?3) OR EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state='indeterminate')", params![lease.assignment_id, i64::try_from(lease.epoch)?, encode(&Control::Continue)?], |r| r.get(0))?;
            Ok(!blocked)
        })
    }

    pub fn observation(
        &self,
        id: &str,
        time: u64,
    ) -> anyhow::Result<Option<AssignmentObservation>> {
        self.db.with_connection(|db| {
            let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1)",[id],|r|r.get(0))?;
            if !exists {return Ok(None);}
            let (assignment,_,completed)=saved_assignment(db,id)?;
            let unresolved:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state='indeterminate')",[id],|r|r.get(0))?;
            let uncertain=!completed && (unresolved || assignment.lease_expires_at_ms<=time);
            Ok(Some(AssignmentObservation {assignment,completed,uncertain}))
        })
    }

    /// Recover an inference receipt after its host worker has exited. Model
    /// inference has no tool effect; the saved loop can make a fresh attempt.
    #[cfg(any(feature = "swarm", test))]
    pub(crate) fn recover_host_inference(&self, id: &str, now: u64) -> anyhow::Result<u64> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (assignment, _, completed) = saved_assignment(&tx, id)?;
            if completed || assignment.runner_id != HOST_RUNNER || assignment.lease_expires_at_ms > now {
                return Ok(0);
            }
            let interrupted = Response::Inference(InferenceResult::Failed {
                retryable: true,
                message: "Host worker stopped during inference; retrying from the saved conversation.".into(),
            });
            let changed = tx.execute(
                "UPDATE runner_operations SET state='committed',response=?2 WHERE assignment_id=?1 AND kind='infer' AND state IN ('running','indeterminate')",
                params![id, encode(&interrupted)?],
            )?;
            tx.commit()?;
            Ok(changed as u64)
        })
    }

    #[cfg(any(feature = "swarm", test))]
    pub(crate) fn uncertain_operation_counts(&self, id: &str) -> anyhow::Result<(u64, u64)> {
        self.db.with_connection(|db| {
            let (inference, effects): (i64, i64) = db.query_row(
                "SELECT count(*) FILTER (WHERE kind='infer'),count(*) FILTER (WHERE kind!='infer') FROM runner_operations WHERE assignment_id=?1 AND state IN ('running','indeterminate','executing')",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok((u64::try_from(inference)?, u64::try_from(effects)?))
        })
    }

    pub(super) fn assignments(&self, runner: &str, now: u64) -> anyhow::Result<Vec<Assignment>> {
        self.db.with_connection(|db| {
            let mut statement = db.prepare("SELECT document FROM runner_assignments WHERE runner_id=?1 AND completed=0 ORDER BY id")?;
            let documents = statement.query_map([runner], |r| r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            let assignments = documents.into_iter().map(|s| serde_json::from_str::<Assignment>(&s)).collect::<Result<Vec<_>,_>>()?;
            Ok(assignments.into_iter().filter(|a| a.lease_expires_at_ms > now).collect())
        })
    }

    pub(super) fn begin(
        &self,
        principal: &Principal,
        context: &OperationContext,
        request: &Request,
        now: u64,
    ) -> anyhow::Result<Begin> {
        let mut payload = serde_json::to_value(request)?;
        // Epoch fences commits, but does not make the same effect a new operation.
        payload["payload"]["context"]["lease"]["epoch"] = serde_json::json!(0);
        let fingerprint = digest(&serde_json::to_vec(&payload)?);
        let kind = payload["kind"]
            .as_str()
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        let attempt = attempt(request);
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let generation: i64 = tx.query_row("SELECT generation FROM runner_hosts WHERE id=?1", [&principal.runner_id], |r| r.get(0))?;
            ensure_code(generation == principal.generation && principal.expires > now, ErrorCode::StaleLease)?;
            let (assignment,profile,completed) = saved_assignment(&tx,&context.lease.assignment_id)?;
            ensure_code(assignment.runner_id == principal.runner_id && assignment.lease == context.lease && assignment.lease_expires_at_ms > now, ErrorCode::StaleLease)?;
            ensure_code(assignment.config_revision == context.config_revision, ErrorCode::ConfigChanged)?;
            if let Some((old,state,response)) = operation_row(&tx,context,attempt)? {
                ensure_code(old == fingerprint, ErrorCode::OperationConflict)?;
                if state == "user_retry" || (state == "indeterminate" && replayable_intent(request)) {
                    ensure_code(!completed, ErrorCode::RevisionConflict)?;
                    tx.execute("UPDATE runner_operations SET state='running',review_stage=NULL,updated_at_ms=?4,epoch=?5 WHERE assignment_id=?1 AND id=?2 AND attempt=?3", params![context.lease.assignment_id,context.operation_id,attempt,i64::try_from(now)?,i64::try_from(context.lease.epoch)?])?;
                    if kind=="infer" || kind=="call_tool" {
                        super::timings::transition(&tx,&context.lease.assignment_id,&context.operation_id,context.lease.epoch,Some(if kind=="infer" {beale_contracts::timing::Phase::ProviderInference} else {beale_contracts::timing::Phase::ToolExecution}),now)?;
                    }
                    tx.commit()?;
                    return Ok(Begin::New(Box::new(assignment),profile));
                }
                return Ok(Begin::Replay(if state == "committed" || state == "executing" {
                    serde_json::from_str(&response.ok_or_else(|| fault(ErrorCode::Unavailable))?)?
                } else { error_response(ErrorCode::Indeterminate) }));
            }
            ensure_code(!completed, ErrorCode::RevisionConflict)?;
            let previous: Option<(u32,String,Option<String>,String)> = tx.query_row(
                "SELECT attempt,kind,response,request FROM runner_operations WHERE assignment_id=?1 AND id=?2 ORDER BY attempt DESC LIMIT 1",
                params![context.lease.assignment_id,context.operation_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            if let Some((prior,old_kind,response,old_request)) = previous {
                let response: Response = serde_json::from_str(&response.ok_or_else(|| fault(ErrorCode::Indeterminate))?)?;
                ensure_code(kind == "infer" && old_kind == kind && prior.checked_add(1) == Some(attempt) && retryable(&response) && !old_request.is_empty(), ErrorCode::OperationConflict)?;
                let mut old: serde_json::Value = serde_json::from_str(&old_request)?;
                old["payload"]["context"]["lease"]["epoch"] = serde_json::json!(0);
                old["payload"]["payload"]["attempt"] = serde_json::json!(attempt);
                ensure_code(old == payload, ErrorCode::OperationConflict)?;
            } else { ensure_code(attempt == 0, ErrorCode::OperationConflict)?; }
            tx.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request,started_at_ms,updated_at_ms,epoch) VALUES(?1,?2,?3,?4,?5,'running',NULL,?6,?7,?7,?8)",
                params![context.lease.assignment_id,context.operation_id,attempt,kind,fingerprint,encode(request)?,i64::try_from(now)?,i64::try_from(context.lease.epoch)?])?;
            if kind=="infer" || kind=="call_tool" {
                super::timings::close_on(&tx,&context.lease.assignment_id,Some(beale_contracts::timing::Phase::ProviderBackoff),now)?;
                super::timings::transition(&tx,&context.lease.assignment_id,&context.operation_id,context.lease.epoch,Some(if kind=="infer" {beale_contracts::timing::Phase::ProviderInference} else {beale_contracts::timing::Phase::ToolExecution}),now)?;
            }
            tx.commit()?; Ok(Begin::New(Box::new(assignment),profile))
        })
    }

    /// Only the current owner can move a pending review back to execution.
    pub(super) fn inspection_context(
        &self,
        runner: &str,
        context: &OperationContext,
        time: u64,
    ) -> anyhow::Result<()> {
        self.db.with_connection(|db| {
            let (assignment, _) = check_assignment(db, runner, context, time)?;
            let stopped: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM runner_controls WHERE assignment_id=?1 AND epoch=?2 AND command<>?3)", params![assignment.lease.assignment_id, i64::try_from(assignment.lease.epoch)?, encode(&Control::Continue)?], |row| row.get(0))?;
            ensure_code(!stopped, ErrorCode::RevisionConflict)?;
            let allowed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=0 AND kind='call_tool' AND state IN ('running','reviewing'))", params![context.lease.assignment_id, context.operation_id], |row| row.get(0))?;
            ensure_code(allowed, ErrorCode::OperationConflict)
        })
    }

    /// Only the current owner can move a pending review back to execution.
    /// A restart in the wait is replayable. Once this returns to running,
    /// interruption must be treated as an unknown effect.
    pub(crate) fn set_reviewing(
        db: &HostDatabase,
        assignment: &Assignment,
        operation: &str,
        reviewing: bool,
    ) -> anyhow::Result<()> {
        let context = OperationContext {
            lease: assignment.lease.clone(),
            config_revision: assignment.config_revision,
            operation_id: operation.into(),
        };
        db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            check_assignment(&tx, &assignment.runner_id, &context, now())?;
            let (from, to) = if reviewing { ("running", "reviewing") } else { ("reviewing", "running") };
            let changed = tx.execute(
                "UPDATE runner_operations SET state=?4,review_stage=NULL,updated_at_ms=?5 WHERE assignment_id=?1 AND id=?2 AND attempt=0 AND kind='call_tool' AND state=?3",
                params![assignment.lease.assignment_id, operation, from, to, i64::try_from(now())?],
            )?;
            ensure_code(changed == 1, ErrorCode::OperationConflict)?;
            super::timings::transition(&tx,&assignment.lease.assignment_id,operation,assignment.lease.epoch,Some(if reviewing {beale_contracts::timing::Phase::ReviewQueue} else {beale_contracts::timing::Phase::ToolExecution}),now())?;
            tx.commit()?;
            Ok(())
        })
    }

    pub(super) fn commit(
        &self,
        runner: &str,
        context: &OperationContext,
        attempt: u32,
        response: &Response,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            check_assignment(&tx, runner, context, now)?;
            let (_, state, _) = operation_row(&tx, context, attempt)?
                .ok_or_else(|| fault(ErrorCode::OperationConflict))?;
            // Stop can cancel a review future before it returns to running.
            let cancelled_review = state == "reviewing"
                && matches!(response, Response::ToolResult(result) if result.is_error);
            ensure_code(
                state == "running" || cancelled_review,
                ErrorCode::OperationConflict,
            )?;
            let mut response = response.clone();
            record_evidence(&tx, context, attempt, &mut response)?;
            put_response(&tx, context, attempt, &response, "committed", now)?;
            tx.commit()?;
            Ok(response)
        })
    }

    pub(super) fn uncertain(&self, context: &OperationContext, attempt: u32) {
        let _ = self.db.with_connection(|db| {
            // An old waiter can be dropped after its replacement has already
            // claimed the same operation. Only retire the original epoch.
            let changed=db.execute(
                "UPDATE runner_operations SET state=CASE WHEN state='running' THEN 'indeterminate' ELSE 'user_retry' END
                 WHERE assignment_id=?1 AND id=?2 AND attempt=?3 AND state IN ('waiting_user','reviewing','running')
                 AND EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1 AND json_extract(document,'$.lease.epoch')=?4)",
                params![context.lease.assignment_id,context.operation_id,attempt,i64::try_from(context.lease.epoch)?],
            )?;
            if changed>0 {
                super::timings::close_on(db,&context.lease.assignment_id,None,now())?;
                db.execute("UPDATE runner_operation_timings SET document=json_set(document,'$.interrupted',json('true')) WHERE assignment_id=?1 AND operation_id=?2",params![context.lease.assignment_id,context.operation_id])?;
            }
            Ok(())
        });
    }

    pub(super) fn execution_authorization(
        &self,
        runner: &str,
        context: &OperationContext,
        execution: &str,
        time: u64,
    ) -> anyhow::Result<(Assignment, String)> {
        self.db.with_connection(|db| {
            check_assignment(db, runner, context, time)?;
            let (assignment, _, completed) = saved_assignment(db, &context.lease.assignment_id)?;
            ensure_code(!completed, ErrorCode::RevisionConflict)?;
            let row: Option<(Option<String>, String)> = db.query_row(
                "SELECT e.approved_scope,o.state FROM runner_executions e JOIN runner_operations o ON o.assignment_id=e.assignment_id AND o.id=e.operation_id AND o.attempt=e.attempt WHERE e.id=?1 AND e.assignment_id=?2 AND e.operation_id=?3 AND e.outcome IS NULL",
                params![execution,context.lease.assignment_id,context.operation_id],
                |r| Ok((r.get(0)?,r.get(1)?)),
            ).optional()?;
            let (scope, state) = row.ok_or_else(|| fault(ErrorCode::OperationConflict))?;
            ensure_code(state == "executing", ErrorCode::Indeterminate)?;
            Ok((assignment, scope.ok_or_else(|| fault(ErrorCode::ConfigChanged))?))
        })
    }

    pub(super) fn execute(
        &self,
        runner: &str,
        context: &OperationContext,
        task: GuestTask,
        approved_scope: &str,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            check_assignment(&tx, runner, context, now)?;
            task.validate().map_err(|_| fault(ErrorCode::Invalid))?;
            let execution = Execute {
                execution_id: Uuid::new_v4().to_string(),
                task,
            };
            tx.execute(
                "INSERT INTO runner_executions(id,assignment_id,operation_id,attempt,task,outcome,approved_scope) VALUES(?1,?2,?3,0,?4,NULL,?5)",
                params![
                    execution.execution_id,
                    context.lease.assignment_id,
                    context.operation_id,
                    encode(&execution.task)?,
                    approved_scope
                ],
            )?;
            let response = Response::Execute(Operation {
                context: context.clone(),
                payload: execution,
            });
            put_response(&tx, context, 0, &response, "executing", now)?;
            tx.commit()?;
            Ok(response)
        })
    }

    pub(super) fn report(
        &self,
        principal: &Principal,
        context: &OperationContext,
        report: &ExecutionReport,
        backend: &dyn Backend,
        now: u64,
    ) -> anyhow::Result<Response> {
        let (assignment, task, call, prior_outcome) = self.db.with_connection(|db| {
            check_assignment(db, &principal.runner_id, context, now)?;
            let (task, parent, prior): (String, String, Option<String>) = db.query_row(
                "SELECT task,operation_id,outcome FROM runner_executions WHERE id=?1 AND assignment_id=?2",
                params![report.execution_id, context.lease.assignment_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let request: String = db.query_row(
                "SELECT request FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=0",
                params![context.lease.assignment_id, parent], |r| r.get(0),
            )?;
            let Request::CallTool(call) = serde_json::from_str(&request)? else {
                return Err(fault(ErrorCode::OperationConflict));
            };
            let (assignment, _, _) = saved_assignment(db, &context.lease.assignment_id)?;
            Ok((assignment, serde_json::from_str::<GuestTask>(&task)?, call.payload, prior))
        })?;
        let mut prepared = if prior_outcome.as_deref().is_some_and(|prior| {
            serde_json::from_str::<ExecutionOutcome>(prior)
                .is_ok_and(|outcome| !matches!(outcome, ExecutionOutcome::Indeterminate))
        }) {
            ReportPreparation::default()
        } else {
            backend.prepare_report(&assignment, &task, &call, report)?
        };
        prepared.runner_credential = principal.credential.clone();
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (current_assignment, _) =
                check_assignment(&tx, &principal.runner_id, context, now)?;
            let row: Option<(String, String, Option<String>)> = tx
                .query_row(
                    "SELECT assignment_id,operation_id,outcome FROM runner_executions WHERE id=?1",
                    [&report.execution_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let (assignment_id, parent, prior) =
                row.ok_or_else(|| fault(ErrorCode::OperationConflict))?;
            ensure_code(
                assignment_id == context.lease.assignment_id && parent != context.operation_id,
                ErrorCode::OperationConflict,
            )?;
            let outcome = encode(&report.outcome)?;
            let parent_context = OperationContext {
                operation_id: parent,
                ..context.clone()
            };
            if let Some(prior) = prior {
                let old: ExecutionOutcome = serde_json::from_str(&prior)?;
                ensure_code(
                    prior == outcome || matches!(old, ExecutionOutcome::Indeterminate),
                    ErrorCode::OperationConflict,
                )?;
                if !matches!(old, ExecutionOutcome::Indeterminate) {
                    let (_, _, cached) = operation_row(&tx, &parent_context, 0)?
                        .ok_or_else(|| fault(ErrorCode::OperationConflict))?;
                    let response: Response = serde_json::from_str(
                        &cached.ok_or_else(|| fault(ErrorCode::Unavailable))?,
                    )?;
                    put_response(&tx, context, 0, &response, "committed", now)?;
                    tx.commit()?;
                    return Ok(response);
                }
            }
            let mut response = if matches!(report.outcome, ExecutionOutcome::Indeterminate) {
                error_response(ErrorCode::Indeterminate)
            } else {
                backend.settle(&current_assignment, &task, &call, report, &tx, &prepared)?
            };
            redact_runner_credential(&mut response, principal);
            if let Response::ToolResult(result) = &mut response {
                result.committed_operations = vec![parent_context.operation_id.clone()];
            }
            record_evidence(&tx, &parent_context, 0, &mut response)?;
            put_response(
                &tx,
                &parent_context,
                0,
                &response,
                if matches!(report.outcome, ExecutionOutcome::Indeterminate) {
                    "indeterminate"
                } else {
                    "committed"
                },
                now,
            )?;
            tx.execute(
                "UPDATE runner_executions SET outcome=?2 WHERE id=?1",
                params![report.execution_id, outcome],
            )?;
            put_response(&tx, context, 0, &response, "committed", now)?;
            tx.commit()?;
            Ok(response)
        })
    }

    pub(super) fn resume(
        &self,
        runner: &str,
        context: &OperationContext,
        resume: &Resume,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let (assignment,_,completed)=saved_assignment(db,&context.lease.assignment_id)?;
            ensure_code(assignment.runner_id==runner && assignment.lease==context.lease && (completed || assignment.lease_expires_at_ms>now),ErrorCode::StaleLease)?;
            ensure_code(assignment.config_revision==context.config_revision,ErrorCode::ConfigChanged)?;
            let sequence:i64=db.query_row("SELECT coalesce(max(sequence),0) FROM runner_progress WHERE assignment_id=?1",[&context.lease.assignment_id],|r|r.get(0))?;
            let completion=if completed {CompletionStatus::RunnerCompleted {checkpoint_revision:assignment.checkpoint.revision}} else {CompletionStatus::Active};
            ensure_code(resume.checkpoint_revision <= assignment.checkpoint.revision, ErrorCode::RevisionConflict)?;
            let mut operations = Vec::new();
            for id in &resume.outstanding_operations {
                let state: Option<String> = db.query_row("SELECT state FROM runner_operations WHERE assignment_id=?1 AND id=?2 ORDER BY attempt DESC LIMIT 1", params![context.lease.assignment_id,id], |r| r.get(0)).optional()?;
                let status = match state.as_deref() { None | Some("user_retry") => OperationStatus::NotStarted, Some("committed") => OperationStatus::Committed,
                    Some("running" | "executing" | "reviewing" | "waiting_user") => OperationStatus::Running, _ => OperationStatus::Indeterminate };
                operations.push(OperationResolution { operation_id:id.clone(), status });
            }
            Ok(Response::Resumed { checkpoint:assignment.checkpoint, operations, completion, progress_sequence:u64::try_from(sequence)? })
        })
    }

    pub(super) fn checkpoint(
        &self,
        runner: &str,
        context: &OperationContext,
        save: &SaveCheckpoint,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (mut assignment,_) = check_assignment(&tx,runner,context,now)?;
            ensure_code(assignment.checkpoint.revision == save.expected_revision, ErrorCode::RevisionConflict)?;
            let unresolved: i64 = tx.query_row("SELECT count(*) FROM runner_operations WHERE assignment_id=?1 AND id!=?2 AND state!='committed'",
                params![context.lease.assignment_id,context.operation_id], |r| r.get(0))?;
            ensure_code(unresolved == 0, ErrorCode::Indeterminate)?;
            for id in &save.incorporated_operations {
                let state: Option<String> = tx.query_row("SELECT state FROM runner_operations WHERE assignment_id=?1 AND id=?2 ORDER BY attempt DESC LIMIT 1", params![context.lease.assignment_id,id], |r| r.get(0)).optional()?;
                ensure_code(state.as_deref() == Some("committed"), ErrorCode::OperationConflict)?;
            }
            check_checkpoint_receipts(&tx, &assignment, save)?;
            if save.checkpoint.state.provider_failures > assignment.checkpoint.state.provider_failures
                && let beale_contracts::agent_state::Phase::Infer { operation_id } = &save.checkpoint.state.phase {
                super::timings::transition(&tx,&context.lease.assignment_id,operation_id,context.lease.epoch,Some(beale_contracts::timing::Phase::ProviderBackoff),now)?;
            }
            if matches!(save.checkpoint.state.phase,beale_contracts::agent_state::Phase::Done {..}) {
                super::timings::close_on(&tx,&context.lease.assignment_id,None,now)?;
            }
            assignment.checkpoint = save.checkpoint.clone();
            tx.execute("UPDATE runner_assignments SET document=?2 WHERE id=?1", params![context.lease.assignment_id,encode(&assignment)?])?;
            let response = Response::CheckpointCommitted { revision: assignment.checkpoint.revision };
            put_response(&tx,context,0,&response,"committed",now)?;
            drop_superseded_requests(&tx,&context.lease.assignment_id,&save.incorporated_operations)?;
            tx.commit()?; Ok(response)
        })
    }

    /// Commit a host checkpoint whose receipt was interrupted by a restart.
    /// The checkpoint and its receipt share a transaction, so an indeterminate
    /// receipt cannot have partially changed the saved checkpoint.
    #[cfg(any(feature = "swarm", test))]
    pub(crate) fn reconcile_host_checkpoint(&self, id: &str, now: u64) -> anyhow::Result<bool> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (mut assignment, _, completed) = saved_assignment(&tx, id)?;
            if completed || assignment.runner_id != HOST_RUNNER || assignment.lease_expires_at_ms > now {
                return Ok(false);
            }
            let pending = tx.query_row(
                "SELECT id,attempt,fingerprint,request FROM runner_operations WHERE assignment_id=?1 AND kind='checkpoint' AND state='indeterminate'",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?)),
            ).optional()?;
            let Some((operation_id, 0, fingerprint, request)) = pending else {
                return Ok(false);
            };
            let Request::Checkpoint(operation) = serde_json::from_str::<Request>(&request)? else {
                return Ok(false);
            };
            let mut payload = serde_json::to_value(Request::Checkpoint(operation.clone()))?;
            payload["payload"]["context"]["lease"]["epoch"] = serde_json::json!(0);
            if fingerprint != digest(&serde_json::to_vec(&payload)?) {
                return Ok(false);
            }
            let context = &operation.context;
            let save = &operation.payload;
            let other: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND (id!=?2 OR attempt!=0) AND state!='committed')",
                params![id, operation_id],
                |row| row.get(0),
            )?;
            if other || context.operation_id != operation_id || context.lease != assignment.lease
                || context.config_revision != assignment.config_revision
                || save.expected_revision != assignment.checkpoint.revision
                || save.checkpoint.revision != save.expected_revision.checked_add(1).ok_or_else(|| fault(ErrorCode::Invalid))?
            {
                return Ok(false);
            }
            for incorporated in &save.incorporated_operations {
                let committed: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND state='committed')",
                    params![id, incorporated],
                    |row| row.get(0),
                )?;
                if !committed {
                    return Ok(false);
                }
            }
            check_checkpoint_receipts(&tx, &assignment, save)?;
            assignment.checkpoint = save.checkpoint.clone();
            tx.execute("UPDATE runner_assignments SET document=?2 WHERE id=?1", params![id, encode(&assignment)?])?;
            put_response(&tx, context, 0, &Response::CheckpointCommitted { revision: assignment.checkpoint.revision }, "committed", now)?;
            drop_superseded_requests(&tx, id, &save.incorporated_operations)?;
            tx.commit()?;
            Ok(true)
        })
    }

    pub(super) fn heartbeat(
        &self,
        runner: &str,
        context: &OperationContext,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (mut assignment, _) = check_assignment(&tx, runner, context, now)?;
            let control: Option<String> = tx
                .query_row(
                    "SELECT command FROM runner_controls WHERE assignment_id=?1 AND epoch=?2",
                    params![
                        context.lease.assignment_id,
                        i64::try_from(context.lease.epoch)?
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            // Heartbeats run independently of the guest's agent task. A stuck task
            // must not keep a stopped assignment alive indefinitely.
            if control
                .as_deref()
                .map(serde_json::from_str::<Control>)
                .transpose()?
                != Some(Control::Stop)
            {
                assignment.lease_expires_at_ms = now + LEASE_MS;
            }
            tx.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![context.lease.assignment_id, encode(&assignment)?],
            )?;
            tx.execute("UPDATE runner_operation_timings SET document=json_set(document,'$.observed_through_ms',max(coalesce(json_extract(document,'$.observed_through_ms'),0),?3)) WHERE assignment_id=?1 AND epoch=?2 AND json_extract(document,'$.current_phase') IS NOT NULL",params![context.lease.assignment_id,i64::try_from(context.lease.epoch)?,i64::try_from(now)?])?;
            tx.commit()?;
            Ok(Response::LeaseRenewed {
                lease: assignment.lease,
                expires_at_ms: assignment.lease_expires_at_ms,
            })
        })
    }

    /// Whether an assignment is dispatched and unfinished, and if so whether
    /// its outcome is uncertain. `None` when it was never dispatched or is
    /// already complete.
    #[cfg(any(feature = "swarm", test))]
    pub(crate) fn unfinished_on(
        db: &Connection,
        id: &str,
        now: u64,
    ) -> anyhow::Result<Option<bool>> {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runner_assignments WHERE id=?1)",
            [id],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok(None);
        }
        let (assignment, _, completed) = saved_assignment(db, id)?;
        if completed {
            return Ok(None);
        }
        let unresolved: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state='indeterminate')",
            [id],
            |r| r.get(0),
        )?;
        Ok(Some(unresolved || assignment.lease_expires_at_ms <= now))
    }

    /// Host-only settlement of an execution that can no longer finish. The
    /// lease is fenced so its runner can commit nothing further, unfinished
    /// operations stay recorded as indeterminate, and the assignment completes
    /// as interrupted. This does not assert that the old process has stopped.
    pub(crate) fn abandon_on(
        db: &Connection,
        id: &str,
        now: u64,
        detail: &str,
    ) -> anyhow::Result<()> {
        let (mut assignment, _, completed) = saved_assignment(db, id)?;
        ensure_code(!completed, ErrorCode::StaleLease)?;
        assignment.lease.epoch = assignment
            .lease
            .epoch
            .checked_add(1)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        assignment.lease_expires_at_ms = now;
        super::timings::interrupt_on(db, Some(id))?;
        assignment.checkpoint.revision = assignment
            .checkpoint
            .revision
            .checked_add(1)
            .ok_or_else(|| fault(ErrorCode::Invalid))?;
        assignment.checkpoint.state.finish(
            beale_contracts::agent_state::Ending::Interrupted,
            beale_agent_loop::answers::interrupted(detail),
        );
        db.execute(
            "UPDATE runner_operations SET state='indeterminate' WHERE assignment_id=?1 AND state IN ('running','executing')",
            [id],
        )?;
        db.execute(
            "UPDATE runner_assignments SET document=?2,completed=1 WHERE id=?1",
            params![id, encode(&assignment)?],
        )?;
        Ok(())
    }

    /// Fence an expired guest assignment after its owner requested cancellation.
    /// The caller decides whether that cancellation may be settled automatically.
    #[cfg(any(feature = "swarm", test))]
    pub(crate) fn abandon_expired_guest(
        &self,
        lease: &Lease,
        now: u64,
        detail: &str,
    ) -> anyhow::Result<bool> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (assignment, _, completed) = saved_assignment(&tx, &lease.assignment_id)?;
            if completed
                || assignment.runner_id == HOST_RUNNER
                || assignment.lease != *lease
                || assignment.lease_expires_at_ms > now
            {
                return Ok(false);
            }
            Self::abandon_on(&tx, &lease.assignment_id, now, detail)?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Host-only recovery fence. Retains operation identities and receipts; this
    /// does not assert that a process belonging to the old epoch has stopped.
    pub fn fence(&self, lease: &Lease, now: u64) -> anyhow::Result<Assignment> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (mut assignment, _, completed) = saved_assignment(&tx, &lease.assignment_id)?;
            ensure_code(!completed && assignment.lease == *lease, ErrorCode::StaleLease)?;
            super::timings::interrupt_on(&tx, Some(&lease.assignment_id))?;
            assignment.lease.epoch = lease.epoch.checked_add(1).ok_or_else(|| fault(ErrorCode::Invalid))?;
            assignment.lease_expires_at_ms = now.checked_add(LEASE_MS).ok_or_else(|| fault(ErrorCode::Invalid))?;
            tx.execute("UPDATE runner_assignments SET document=?2 WHERE id=?1", params![lease.assignment_id,encode(&assignment)?])?;
            tx.execute("UPDATE runner_operations SET state=CASE WHEN state='reviewing' THEN 'user_retry' ELSE 'indeterminate' END WHERE assignment_id=?1 AND state IN ('running','executing','reviewing')", [&lease.assignment_id])?;
            tx.commit()?;
            Ok(assignment)
        })
    }

    pub(super) fn progress(
        &self,
        runner: &str,
        context: &OperationContext,
        progress: &ProgressUpdate,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            check_assignment(&tx, runner, context, now)?;
            let previous:i64=tx.query_row("SELECT coalesce(max(sequence),0) FROM runner_progress WHERE assignment_id=?1",[&context.lease.assignment_id],|r|r.get(0))?;
            ensure_code(u64::try_from(previous)?.checked_add(1)==Some(progress.sequence),ErrorCode::OperationConflict)?;
            if let Progress::ExecutionOutput { execution_id, .. } = &progress.event {
                let owned: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM runner_executions WHERE id=?1 AND assignment_id=?2)", params![execution_id,context.lease.assignment_id], |r| r.get(0))?;
                ensure_code(owned, ErrorCode::OperationConflict)?;
            }
            tx.execute("INSERT INTO runner_progress(assignment_id,operation_id,document,sequence,recorded_at_ms) VALUES(?1,?2,?3,?4,?5)", params![context.lease.assignment_id,context.operation_id,encode(progress)?,i64::try_from(progress.sequence)?,i64::try_from(now)?])?;
            put_response(&tx,context,0,&Response::Accepted,"committed",now)?;
            tx.commit()?;
            Ok(Response::Accepted)
        })
    }

    pub(super) fn complete(
        &self,
        runner: &str,
        context: &OperationContext,
        revision: u64,
        now: u64,
    ) -> anyhow::Result<Response> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (assignment, _) = check_assignment(&tx, runner, context, now)?;
            ensure_code(
                assignment.checkpoint.revision == revision
                    && matches!(
                        assignment.checkpoint.state.phase,
                        beale_contracts::agent_state::Phase::Done { .. }
                    ),
                ErrorCode::RevisionConflict,
            )?;
            put_response(&tx, context, 0, &Response::Accepted, "committed", now)?;
            tx.execute(
                "UPDATE runner_assignments SET completed=1 WHERE id=?1",
                [&context.lease.assignment_id],
            )?;
            // Nothing can be retried once the assignment is complete.
            tx.execute(
                "UPDATE runner_operations SET request='' WHERE assignment_id=?1 AND kind IN ('infer','checkpoint') AND state='committed'",
                [&context.lease.assignment_id],
            )?;
            tx.commit()?;
            Ok(Response::Accepted)
        })
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;
    #[test]
    fn upgrades_existing_progress_without_losing_acknowledged_history() {
        let root =
            std::env::temp_dir().join(format!("beale-runner-migration-example-{}", Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema("guest-runner", &[MIGRATION]).unwrap();
        db.with_connection(|db| {
            db.execute("INSERT INTO runner_operations VALUES('assignment-example','tool-example',0,'call_tool','example-fingerprint','committed','{}','{}')",[])?;
            db.execute(
                "INSERT INTO runner_progress VALUES('assignment-example','progress-first','{}')",
                [],
            )?;
            db.execute(
                "INSERT INTO runner_progress VALUES('assignment-example','progress-second','{}')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let journal = Journal::open(db.clone()).unwrap();
        assert_eq!(db.schema_version("guest-runner").unwrap(), 8);
        db.with_connection(|db| {
            let started: i64 = db.query_row(
                "SELECT started_at_ms FROM runner_operations WHERE id='tool-example'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(started, 0);
            assert!(
                beale_storage::tool_evidence::lookup(db, "workspace-example", "tool-example")?
                    .is_none()
            );
            Ok(())
        })
        .unwrap();
        let sequences: Vec<(String, i64)> = db
            .with_connection(|db| {
                Ok(db
                    .prepare("SELECT operation_id,sequence FROM runner_progress ORDER BY sequence")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?)
            })
            .unwrap();
        assert_eq!(
            sequences,
            vec![("progress-first".into(), 1), ("progress-second".into(), 2)]
        );
        drop(journal);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
