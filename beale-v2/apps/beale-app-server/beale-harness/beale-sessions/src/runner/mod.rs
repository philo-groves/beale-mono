//! App-server guest proxy. Enrollment/assignment APIs are host-only; the socket
//! accepts runner-scoped credentials, never the desktop master token.
use beale_contracts::runner::*;
use beale_storage::HostDatabase;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

mod backend;
pub(crate) use backend::{current_session_prompt, model as profile_model, route as profile_route};
#[cfg(feature = "swarm")]
mod host_recovery;
#[cfg(feature = "swarm")]
pub(crate) mod local;

// This identity has no transport credential and is never enrolled as a guest.
pub(crate) const HOST_RUNNER: &str = "beale-in-process-host";
#[cfg(feature = "swarm")]
mod activity;
mod inspection;
mod journal;
mod review_history;
pub(crate) mod timings;
pub use inspection::InspectionBroker;
mod resources;
#[cfg(feature = "swarm")]
mod swarm_artifacts;
mod transport;
pub(super) use backend::HostBackend;
pub use journal::{AssignmentObservation, Journal, ProcessReplacement};
use journal::{Begin, Principal};
pub use resources::PublishedArtifact;

const LEASE_MS: u64 = 300_000;
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as u64
}

/// Server-private provider configuration. Never serialized into runner frames.
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub provider: i32,
    pub method: i32,
    pub model: String,
    pub reasoning_effort: i32,
    pub custom_provider_id: String,
}

pub enum Action {
    Reply(Response),
    Execute(GuestTask),
}

/// Adapters own provider calls, existing review/feature dispatch and redaction.
/// Returning an error means an effect's outcome is uncertain, not retryable.
pub trait Backend: Send + Sync {
    fn review_inspections(&self) -> Option<Arc<InspectionBroker>> {
        None
    }
    /// Ask about unknown host effects without occupying an execution slot.
    #[cfg(feature = "swarm")]
    fn recover_host<'a>(
        &'a self,
        _assignment: &'a Assignment,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Host-only paths for in-process artifact IO; never serialized to a worker.
    #[cfg(feature = "swarm")]
    fn host_paths(
        &self,
        _assignment: &Assignment,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        anyhow::bail!("host workspace adapter unavailable")
    }

    /// Host-only fingerprint of the current authorization scope and review policy.
    /// Implementations must fail closed if their policy cannot be loaded.
    fn execution_scope(&self, assignment: &Assignment) -> anyhow::Result<String>;

    /// Recheck transient host coordination immediately before a guest starts an
    /// already reviewed effect. This never grants authorization or replays work.
    fn execution_ready(&self, _assignment: &Assignment) -> anyhow::Result<()> {
        Ok(())
    }

    fn redact(&self, output: &str) -> String {
        output.to_owned()
    }
    fn infer<'a>(
        &'a self,
        assignment: &'a Assignment,
        profile: &'a Profile,
        request: &'a Infer,
    ) -> BoxFuture<'a, anyhow::Result<Response>>;
    fn tool<'a>(
        &'a self,
        assignment: &'a Assignment,
        profile: &'a Profile,
        call: &'a beale_contracts::agent_state::PendingCall,
    ) -> BoxFuture<'a, anyhow::Result<Action>>;
    fn output(&self, report: &ExecutionReport) -> Response;
    fn prepare_report(
        &self,
        _assignment: &Assignment,
        _task: &GuestTask,
        _call: &beale_contracts::agent_state::PendingCall,
        _report: &ExecutionReport,
    ) -> anyhow::Result<ReportPreparation> {
        Ok(ReportPreparation::default())
    }
    fn settle(
        &self,
        _assignment: &Assignment,
        _task: &GuestTask,
        _call: &beale_contracts::agent_state::PendingCall,
        report: &ExecutionReport,
        _tx: &beale_storage::rusqlite::Transaction<'_>,
        _prepared: &ReportPreparation,
    ) -> anyhow::Result<Response> {
        Ok(self.output(report))
    }
}

#[derive(Default)]
pub struct ReportPreparation {
    pub(crate) runner_credential: String,
    #[cfg(feature = "findings")]
    pub(crate) references: Vec<(
        beale_contracts::evidence::ObjectRef,
        beale_contracts::evidence::Resolution,
    )>,
    #[cfg(feature = "findings")]
    pub(crate) error: Option<String>,
}

#[derive(Debug)]
struct Fault(ErrorCode);
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "runner operation: {:?}", self.0)
    }
}
impl std::error::Error for Fault {}
fn fault(code: ErrorCode) -> anyhow::Error {
    Fault(code).into()
}
#[cfg(any(feature = "swarm", test))]
pub(crate) fn is_stale_lease(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Fault>(),
        Some(Fault(ErrorCode::StaleLease))
    )
}
fn ensure_code(value: bool, code: ErrorCode) -> anyhow::Result<()> {
    if value { Ok(()) } else { Err(fault(code)) }
}
fn error_response(code: ErrorCode) -> Response {
    let message = match code {
        ErrorCode::Indeterminate => {
            "Operation outcome is not yet known. Reconcile before retrying execution."
        }
        ErrorCode::OperationConflict => {
            "Operation identity was reused with different content or invalid receipts."
        }
        ErrorCode::StaleLease => "Runner connection or assignment lease is no longer current.",
        ErrorCode::RevisionConflict => "Checkpoint revision changed or assignment is complete.",
        ErrorCode::ConfigChanged => "Assignment configuration changed.",
        ErrorCode::UnsupportedCapability => {
            "This operation requires an adapter that is not available."
        }
        _ => "Runner operation is unavailable or invalid.",
    };
    Response::Error {
        code,
        message: message.to_owned(),
    }
}
fn attempt(request: &Request) -> u32 {
    if let Request::Infer(op) = request {
        op.payload.attempt
    } else {
        0
    }
}

fn redact_runner_credential(response: &mut Response, principal: &Principal) {
    if let Response::ToolResult(result) = response
        && !principal.credential.is_empty()
    {
        result.model_output = result
            .model_output
            .replace(&principal.credential, "[REDACTED]");
    }
}
fn context(request: &Request) -> Option<&OperationContext> {
    match request {
        Request::ReviewInspection(op) => Some(&op.context),
        Request::Hello(_) => None,
        Request::SwarmArtifact(op) => Some(&op.context),
        Request::ReconcileExecutions(op) => Some(&op.context),
        Request::Resume(op) => Some(&op.context),
        Request::Infer(op) => Some(&op.context),
        Request::CallTool(op) => Some(&op.context),
        Request::AuthorizeExecution(op) => Some(&op.context),
        Request::ExecutionReport(op) => Some(&op.context),
        Request::Checkpoint(op) => Some(&op.context),
        Request::ReadBlob(op) => Some(&op.context),
        Request::WriteBlob(op) => Some(&op.context),
        Request::DiscardUpload(op) => Some(&op.context),
        Request::PublishArtifact(op) => Some(&op.context),
        Request::Progress(op) => Some(&op.context),
        Request::Heartbeat(op) => Some(&op.context),
        Request::Complete(op) => Some(&op.context),
    }
}

/// Inference and host tool calls in flight across all guest runners.
const HOST_EFFECTS: usize = 64;
/// Inference and host tool calls in flight for one runner connection. The
/// rest of its requests wait in arrival order instead of taking every slot.
const RUNNER_EFFECTS: usize = 16;
/// Requests one connection may have accepted but not yet answered.
const RUNNER_BACKLOG: usize = 256;

#[derive(Clone)]
pub struct Proxy {
    journal: Journal,
    backend: Arc<dyn Backend>,
    slots: Arc<tokio::sync::Semaphore>,
}
struct Pending {
    journal: Journal,
    context: OperationContext,
    attempt: u32,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.journal.uncertain(&self.context, self.attempt);
    }
}

impl Proxy {
    pub fn new(db: HostDatabase, backend: Arc<dyn Backend>) -> anyhow::Result<Self> {
        Ok(Self {
            journal: Journal::open(db)?,
            backend,
            slots: Arc::new(tokio::sync::Semaphore::new(HOST_EFFECTS)),
        })
    }
    pub fn journal(&self) -> &Journal {
        &self.journal
    }
    pub fn router(&self) -> axum::Router {
        transport::router(self.clone())
    }

    async fn handle(&self, principal: &Principal, frame: Frame<Request>) -> Frame<Response> {
        let body = match self.dispatch(principal, &frame.body).await {
            Ok(response) => response,
            Err(error) => error_response(
                error
                    .downcast_ref::<Fault>()
                    .map_or(ErrorCode::Unavailable, |fault| fault.0),
            ),
        };
        Frame {
            version: VERSION,
            message_id: frame.message_id,
            body,
        }
    }

    async fn dispatch(&self, principal: &Principal, request: &Request) -> anyhow::Result<Response> {
        self.journal.principal(principal, now())?;
        self.dispatch_owned(principal, request).await
    }

    async fn dispatch_owned(
        &self,
        principal: &Principal,
        request: &Request,
    ) -> anyhow::Result<Response> {
        request.validate().map_err(|_| fault(ErrorCode::Invalid))?;
        let context = context(request).ok_or_else(|| fault(ErrorCode::Invalid))?;
        if let Request::CallTool(op) = request {
            // Review and question waits must belong to this exact journal row.
            ensure_code(
                op.payload.publish_id == context.operation_id,
                ErrorCode::OperationConflict,
            )?;
        }
        // Authorization, reads and heartbeats are fresh observations, never cached effects.
        match request {
            Request::ReviewInspection(op) => {
                self.journal.principal(principal, now())?;
                self.journal
                    .inspection_context(&principal.runner_id, &op.context, now())?;
                self.backend
                    .review_inspections()
                    .ok_or_else(|| fault(ErrorCode::UnsupportedCapability))?
                    .accept(principal, op)?;
                return Ok(Response::Accepted);
            }
            Request::AuthorizeExecution(op) => {
                let (assignment, approved_scope) = self.journal.execution_authorization(
                    &principal.runner_id,
                    &op.context,
                    &op.payload.execution_id,
                    now(),
                )?;
                let current = self
                    .backend
                    .execution_scope(&assignment)
                    .map_err(|_| fault(ErrorCode::Unavailable))?;
                ensure_code(current == approved_scope, ErrorCode::ConfigChanged)?;
                self.backend
                    .execution_ready(&assignment)
                    .map_err(|_| fault(ErrorCode::Unavailable))?;
                return Ok(Response::Accepted);
            }
            Request::SwarmArtifact(op) => {
                #[cfg(feature = "swarm")]
                {
                    let journal = self.journal.clone();
                    let principal = principal.clone();
                    let op = op.clone();
                    let backend = self.backend.clone();
                    return tokio::task::spawn_blocking(move || {
                        journal.swarm_artifact(&principal, &op, &*backend)
                    })
                    .await?;
                }
                #[cfg(not(feature = "swarm"))]
                {
                    let _ = op;
                    return Ok(error_response(ErrorCode::UnsupportedCapability));
                }
            }
            Request::ReconcileExecutions(op) => {
                return self
                    .journal
                    .reconcile(&principal.runner_id, context, &op.payload, now());
            }
            Request::Resume(op) => {
                return self
                    .journal
                    .resume(&principal.runner_id, context, &op.payload, now());
            }
            Request::Heartbeat(_) => {
                return self.journal.heartbeat(&principal.runner_id, context, now());
            }
            Request::ReadBlob(_)
            | Request::WriteBlob(_)
            | Request::DiscardUpload(_)
            | Request::PublishArtifact(_) => {
                return self.journal.transfer(principal, request, now());
            }
            _ => {}
        }
        let (assignment, profile) = match self.journal.begin(principal, context, request, now())? {
            Begin::Replay(response) => return Ok(response),
            Begin::New(assignment, profile) => (assignment, profile),
        };
        let _pending = Pending {
            journal: self.journal.clone(),
            context: context.clone(),
            attempt: attempt(request),
        };
        let result = async {
            match request {
                Request::Infer(op) => self.backend.infer(&assignment, &profile, &op.payload).await,
                Request::CallTool(op) => {
                    let scope = if assignment.tools.iter().any(|t| {
                        t.name == op.payload.call.name
                            && matches!(
                                t.location,
                                ToolLocation::Guest | ToolLocation::AppServerWithGuestExecution
                            )
                    }) {
                        Some(
                            self.backend
                                .execution_scope(&assignment)
                                .map_err(|_| fault(ErrorCode::Unavailable))?,
                        )
                    } else {
                        None
                    };
                    match self
                        .backend
                        .tool(&assignment, &profile, &op.payload)
                        .await?
                    {
                        Action::Reply(response) => Ok(response),
                        Action::Execute(task) => {
                            let scope =
                                scope.ok_or_else(|| fault(ErrorCode::UnsupportedCapability))?;
                            ensure_code(
                                self.backend
                                    .execution_scope(&assignment)
                                    .map_err(|_| fault(ErrorCode::Unavailable))?
                                    == scope,
                                ErrorCode::ConfigChanged,
                            )?;
                            self.journal
                                .execute(&principal.runner_id, context, task, &scope, now())
                        }
                    }
                }
                Request::ExecutionReport(op) => {
                    self.journal
                        .report(principal, context, &op.payload, &*self.backend, now())
                }
                Request::Checkpoint(op) => {
                    self.journal
                        .checkpoint(&principal.runner_id, context, &op.payload, now())
                }
                Request::Complete(op) => {
                    self.journal
                        .complete(&principal.runner_id, context, op.payload, now())
                }
                Request::Progress(op) => {
                    self.journal
                        .progress(&principal.runner_id, context, &op.payload, now())
                }
                _ => Ok(error_response(ErrorCode::UnsupportedCapability)),
            }
        }
        .await;
        let known_failure = result.is_err();
        let mut response = match result {
            Ok(response) => response,
            Err(error) => {
                if let Some(fault) = error.downcast_ref::<Fault>() {
                    error_response(fault.0)
                } else {
                    self.journal.uncertain(context, attempt(request));
                    return Err(error);
                }
            }
        };
        redact_runner_credential(&mut response, principal);
        if matches!(request, Request::CallTool(_))
            && let Response::ToolResult(result) = &mut response
        {
            result.committed_operations = vec![context.operation_id.clone()];
        }
        if known_failure
            || (!matches!(
                request,
                Request::ExecutionReport(_)
                    | Request::Checkpoint(_)
                    | Request::Complete(_)
                    | Request::Progress(_)
            ) && !matches!(response, Response::Execute(_)))
        {
            response = self.journal.commit(
                &principal.runner_id,
                context,
                attempt(request),
                &response,
                now(),
            )?;
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests;
