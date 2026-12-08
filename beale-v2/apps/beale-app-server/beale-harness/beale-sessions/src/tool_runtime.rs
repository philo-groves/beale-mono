//! Trusted session dispatch for model tool review, execution, and redaction.
//!
//! Review policy, availability, execution, and output redaction live here so a
//! check added for one agent kind applies to all of them. Loop-local
//! orchestration tools (currently goal status) stay in their loops but pass through the same review gate first.

use std::{collections::HashSet, path::Path};

use beale_contracts::v1::SessionStreamEvent;
use beale_providers::{AuthMode, Provider};
use beale_safety::{ReviewDecision, ReviewRequest};
use beale_storage::ToolCallRow;
use beale_tools::{PluginCallArgs, Redactor, execute};
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc, watch};

#[cfg(feature = "runbooks")]
use beale_runbooks::RunbookStore;

use super::{SessionState, review_failed, until_stopped};

/// Unix milliseconds for a tool call record.
pub(crate) fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(i64::MAX as u128) as i64
        })
}

/// Whether a tool call needs Auto-Review before it runs. Plugin calls are
/// reviewed per selected server tool inside execution instead.
pub(crate) fn requires_call_review(name: &str) -> bool {
    matches!(name, "read" | "write" | "edit")
        || beale_tools::is_command_tool(name)
        || super::features::reviews(name)
}

/// These tools perform their own reviews before acquiring the workspace lock.
fn defers_mutation_lock(name: &str) -> bool {
    matches!(name, "plugin_call" | "runbook_run")
}
async fn await_tool_review(
    future: impl std::future::Future<Output = ReviewDecision>,
    stop: &mut Option<watch::Receiver<bool>>,
) -> anyhow::Result<ReviewDecision> {
    anyhow::ensure!(!super::stop_requested(stop), "Tool stopped by user.");
    until_stopped(future, stop)
        .await
        .ok_or_else(|| anyhow::anyhow!("Tool stopped by user."))
}

/// Whether concurrent agents sharing a workspace must serialize this call.
fn takes_mutation_lock(name: &str) -> bool {
    #[cfg(feature = "swarm")]
    if matches!(
        name,
        beale_swarm::DELEGATE
            | beale_swarm::STATUS
            | beale_swarm::CANCEL
            | beale_swarm::BOARD_POST
            | beale_swarm::BOARD_READ
    ) {
        return false;
    }
    #[cfg(feature = "webfetch")]
    if beale_webfetch::is_tool(name) {
        return false;
    }
    name != "read"
}

/// The redactor for one turn: host credential values plus credential-named
/// variables in the app-server environment.
pub(crate) fn host_redactor(state: &SessionState) -> Redactor {
    let mut values = state.credentials.host_secret_values();
    values.push(state.token.clone());
    values.extend(
        std::env::vars()
            .filter(|(name, _)| beale_tools::process::credential_env_name(name))
            .map(|(_, value)| value),
    );
    Redactor::new(values)
}

pub(crate) struct ReviewTarget<'a> {
    pub provider: Provider,
    pub mode: AuthMode,
    pub model: &'a str,
}

pub(crate) fn live_review_context(state: &SessionState, workspace: &str) -> anyhow::Result<String> {
    let details = state
        .workspaces
        .details_for_host(workspace)
        .map_err(|_| anyhow::anyhow!("workspace scope unavailable"))?;
    // Recorded authorization remains relevant when the Surfaces feature is off.
    let mut context =
        super::review_workspace_context(&details.guidance, &details.rules, &details.surfaces, true);
    context.push_str(&super::system_prompt::workspace_mode(&details)?);
    Ok(context)
}

pub(crate) fn operator_review_context(
    state: &SessionState,
    workspace: &str,
    session_id: &str,
    current_user_prompt: Option<&str>,
) -> anyhow::Result<String> {
    let mut context = live_review_context(state, workspace)?;
    append_operator_prompts(state, session_id, current_user_prompt, &mut context)?;
    Ok(context)
}

pub(crate) fn append_operator_prompts(
    state: &SessionState,
    session_id: &str,
    current_user_prompt: Option<&str>,
    context: &mut String,
) -> anyhow::Result<()> {
    let mut prompts = state.db.session_user_prompts(session_id)?;
    if let Some(prompt) = current_user_prompt.filter(|prompt| !prompt.trim().is_empty()) {
        prompts.push(prompt.to_owned());
    }
    if !prompts.is_empty() {
        context.push_str(
            "\nOperator session instructions (oldest to newest; automatic continuations omitted):",
        );
        for prompt in prompts {
            context.push_str("\n- ");
            context.push_str(&super::bounded_context(&prompt, 16_384));
        }
    }
    Ok(())
}

fn scope_unavailable() -> ReviewDecision {
    ReviewDecision { approved: false, reviewed: false,
        reason: "Review unavailable: workspace scope changed or could not be loaded. Retry with current scope.".into() }
}

const SCOPE_CHANGED_REASON: &str =
    "Workspace scope changed during review. Retry this tool with the current scope.";

fn scope_changed() -> ReviewDecision {
    ReviewDecision {
        approved: false,
        reviewed: true,
        reason: SCOPE_CHANGED_REASON.into(),
    }
}

pub(crate) async fn review_current_scope<F, Future>(
    state: &SessionState,
    workspace: &str,
    session_id: &str,
    current_user_prompt: Option<&str>,
    mut review: F,
) -> ReviewDecision
where
    F: FnMut(String) -> Future,
    Future: std::future::Future<Output = ReviewDecision>,
{
    for _ in 0..3 {
        let Ok(context) =
            operator_review_context(state, workspace, session_id, current_user_prompt)
        else {
            return scope_unavailable();
        };
        let decision = review(context.clone()).await;
        match operator_review_context(state, workspace, session_id, current_user_prompt) {
            Ok(current) if current == context => return decision,
            Ok(_) => continue,
            Err(_) => return scope_unavailable(),
        }
    }
    scope_changed()
}

/// The outcome of the review gate for one call.
pub(crate) enum Gate {
    Run(Approval),
    Denied(String),
    Unavailable(String),
    Stopped,
}

#[derive(Default)]
pub(crate) struct Approval {
    pub reviewed: bool,
    pub context: Option<String>,
}

impl Gate {
    /// The tool result for a call that will not run.
    pub(crate) fn blocked(self) -> Option<ToolResult> {
        match self {
            Gate::Run(_) => None,
            Gate::Denied(reason) => Some(ToolResult::error(format!(
                "Tool denied by review: {reason}"
            ))),
            Gate::Unavailable(reason) => Some(ToolResult {
                output: reason,
                is_error: true,
                review_unavailable: true,
            }),
            Gate::Stopped => Some(ToolResult::error("Stopped by user".to_owned())),
        }
    }
}

pub(crate) struct ToolResult {
    pub output: String,
    pub is_error: bool,
    pub review_unavailable: bool,
}

impl ToolResult {
    pub(crate) fn new(output: String, is_error: bool) -> Self {
        Self {
            output,
            is_error,
            review_unavailable: false,
        }
    }

    pub(crate) fn error(output: String) -> Self {
        Self::new(output, true)
    }
}

/// Everything one agent needs to review and run its tool calls. Some fields
/// are read only by optional features.
#[allow(dead_code)]
pub(crate) struct ToolRuntime<'a> {
    #[cfg(feature = "surfaces")]
    pub surface_assignment: Option<&'a beale_contracts::runner::Assignment>,
    pub state: &'a SessionState,
    pub workspace_id: &'a str,
    pub session_id: &'a str,
    /// The current operator turn; automatic continuation prompts are excluded.
    pub current_user_prompt: Option<&'a str>,
    /// Main node ID or subagent ID, used where a feature records its author.
    pub agent_id: &'a str,
    /// Stored top-level role of the calling agent.
    pub agent_role: &'a str,
    pub workspace: &'a Path,
    pub review: ReviewTarget<'a>,
    /// Tool definitions offered to this agent; anything else is unavailable.
    pub definitions: &'a [Value],
    pub callable_plugins: &'a HashSet<String>,
    pub redactor: &'a Redactor,
    /// Serializes mutating calls among concurrent subagents.
    pub mutation_lock: Option<&'a Mutex<()>>,
    pub progress: Option<&'a mpsc::Sender<SessionStreamEvent>>,
}

impl ToolRuntime<'_> {
    pub(crate) fn available(&self, name: &str) -> bool {
        self.definitions.iter().any(|tool| tool["name"] == name)
    }

    pub(crate) async fn review_call(&self, name: &str, arguments: &Value) -> ReviewDecision {
        review_current_scope(
            self.state,
            self.workspace_id,
            self.session_id,
            self.current_user_prompt,
            |context| async move {
                beale_safety::review(
                    &self.state.db,
                    &self.state.provider,
                    &self.state.credentials,
                    ReviewRequest {
                        provider: self.review.provider,
                        mode: self.review.mode,
                        model: self.review.model,
                        name,
                        arguments,
                        workspace_context: &context,
                    },
                )
                .await
            },
        )
        .await
    }

    /// Reviews a call when its tool requires it. Calls with invalid arguments or
    /// unavailable tools are not reviewed; execution reports them instead.
    pub(crate) async fn gate(
        &self,
        name: &str,
        arguments: Option<&Value>,
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> Gate {
        let Some(arguments) = arguments else {
            return Gate::Run(Approval::default());
        };
        if !self.available(name) || !requires_call_review(name) {
            return Gate::Run(Approval::default());
        }
        let Ok(context) = live_review_context(self.state, self.workspace_id) else {
            return Gate::Unavailable(scope_unavailable().reason);
        };
        match until_stopped(self.review_call(name, arguments), stop).await {
            None => Gate::Stopped,
            Some(decision) if decision.approved => Gate::Run(Approval {
                reviewed: decision.reviewed,
                context: Some(context),
            }),
            Some(decision) if review_failed(&decision) => Gate::Unavailable(decision.reason),
            Some(decision) => Gate::Denied(decision.reason),
        }
    }

    /// Reviews and runs a host tool call.
    #[allow(dead_code)]
    pub(crate) async fn dispatch(
        &self,
        call_id: &str,
        name: &str,
        arguments: Result<Value, serde_json::Error>,
        pending: &[ToolCallRow],
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        let gate = self.gate(name, arguments.as_ref().ok(), stop).await;
        let approval = match gate {
            Gate::Run(approval) => approval,
            blocked => {
                return blocked
                    .blocked()
                    .unwrap_or_else(|| ToolResult::error(String::new()));
            }
        };
        self.execute(call_id, name, arguments, approval, pending, stop)
            .await
    }

    /// Runs an already gated host tool call and redacts its output.
    pub(crate) async fn execute(
        &self,
        call_id: &str,
        name: &str,
        arguments: Result<Value, serde_json::Error>,
        approval: Approval,
        pending: &[ToolCallRow],
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        let Ok(arguments) = arguments else {
            return ToolResult::error("Tool error: invalid JSON arguments".to_owned());
        };
        if super::stop_requested(stop) {
            return ToolResult::error("Tool stopped by user.".to_owned());
        }
        if !self.available(name) {
            return ToolResult::error("Tool error: unavailable to this agent".to_owned());
        }
        let _guard = match self.mutation_lock {
            Some(lock) if takes_mutation_lock(name) && !defers_mutation_lock(name) => {
                Some(lock.lock().await)
            }
            _ => None,
        };
        if let Some(context) = approval.context {
            match live_review_context(self.state, self.workspace_id) {
                Ok(current) if current == context => {}
                Ok(_) => return ToolResult::error(SCOPE_CHANGED_REASON.into()),
                Err(_) => {
                    return ToolResult {
                        output: scope_unavailable().reason,
                        is_error: true,
                        review_unavailable: true,
                    };
                }
            }
        }
        let mut result = self
            .run(call_id, name, arguments, approval.reviewed, pending, stop)
            .await;
        #[cfg(feature = "findings")]
        if !result.is_error
            && beale_findings::is_tool(name)
            && !matches!(
                name,
                "findings_query"
                    | "findings_read"
                    | "findings_history"
                    | "research_findings_query"
                    | "research_findings_read"
            )
            && let Err(error) =
                super::finding_heat::publish(&self.state.db, self.workspace_id, self.session_id)
        {
            beale_host_log::error!("could not publish finding rating: {error:#}");
        }
        result.output = self.redactor.redact(&result.output).into_owned();
        result
    }

    async fn run(
        &self,
        call_id: &str,
        name: &str,
        arguments: Value,
        reviewed: bool,
        pending: &[ToolCallRow],
        review_stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        // Pending reviews remain cancelable. A local supervisor releases
        // capacity only after an already dispatched managed effect finishes.
        let mut execution_stop = { review_stop.clone() };
        let stop = &mut execution_stop;
        let _ = (call_id, reviewed, pending);

        if name.starts_with("memory_") || name.starts_with("runbook_") {
            return ToolResult::error("This feature has been retired.".into());
        }

        #[cfg(feature = "webfetch")]
        if beale_webfetch::is_tool(name) {
            if let Err(error) = beale_webfetch::validate_tool_arguments(name, &arguments) {
                return ToolResult::error(error.to_string());
            }
            return match until_stopped(
                super::execute_webfetch(&self.state.db, self.workspace_id, &arguments),
                stop,
            )
            .await
            {
                Some(Ok(value)) => ToolResult::new(value.output, value.is_error),
                Some(Err(error)) => ToolResult::error(format!("Webfetch error: {error:#}")),
                None => ToolResult::error("Webfetch stopped by user.".to_owned()),
            };
        }
        if name == "plugin_call" {
            return self.run_plugin(arguments, stop, review_stop).await;
        }
        #[cfg(feature = "runbooks")]
        if name == beale_runbooks::RUN {
            return self.run_runbook(arguments, stop, review_stop).await;
        }
        #[cfg(feature = "runbooks")]
        if beale_runbooks::is_tool(name) {
            return match beale_runbooks::execute(
                &self.state.db,
                self.workspace_id,
                self.session_id,
                name,
                &arguments,
            ) {
                Ok(value) => ToolResult::new(value, false),
                Err(error) => ToolResult::error(format!("Runbook tool error: {error}")),
            };
        }
        #[cfg(feature = "findings")]
        if beale_findings::is_tool(name) {
            return self
                .run_findings(call_id, name, arguments, pending, stop)
                .await;
        }
        #[cfg(feature = "memories")]
        if beale_memories::is_tool(name) {
            return match beale_memories::MemoryStore::open(self.state.workspaces.root()).and_then(
                |store| {
                    beale_memories::execute(
                        &store,
                        &self.state.db,
                        self.workspace_id,
                        self.session_id,
                        name,
                        &arguments,
                    )
                },
            ) {
                Ok(value) => ToolResult::new(value, false),
                Err(error) => ToolResult::error(format!("Memory tool error: {error}")),
            };
        }
        #[cfg(feature = "agent-feedback")]
        if name == beale_agent_feedback::TOOL_NAME {
            return match beale_agent_feedback::execute(
                self.state.workspaces.root(),
                self.workspace_id,
                self.session_id,
                self.agent_id,
                &arguments,
            ) {
                Ok(value) => ToolResult::new(value, false),
                Err(error) => ToolResult::error(format!("Agent feedback error: {error}")),
            };
        }
        #[cfg(feature = "surfaces")]
        if beale_surfaces::is_tool(name) {
            return match beale_surfaces::execute_with_references(
                &self.state.workspaces,
                self.workspace_id,
                name,
                &arguments,
                reviewed,
                &super::references::ResearchReferences {
                    db: self.state.db.clone(),
                    workspaces: self.state.workspaces.clone(),
                },
            ) {
                Ok(value) => {
                    if let Some(surface) = beale_surfaces::touched_surface(name, &value) {
                        self.state.surface_activity.touch(
                            self.workspace_id,
                            self.session_id,
                            self.agent_id,
                            self.surface_assignment,
                            &surface,
                        );
                    }
                    ToolResult::new(value, false)
                }
                Err(error) => ToolResult::error(format!("Surface tool error: {error}")),
            };
        }
        if matches!(name, "read" | "write" | "edit") || beale_tools::is_command_tool(name) {
            if name == beale_tools::COMMAND_TOOL_NAME
                && let Some(machine) = arguments.get("machine")
            {
                let Some(machine) = machine.as_str().filter(|value| !value.is_empty()) else {
                    return ToolResult::error("Tool error: invalid machine ID".to_owned());
                };
                let Some(command) = arguments.get("command").and_then(Value::as_str) else {
                    return ToolResult::error("Tool error: invalid command".to_owned());
                };
                let timeout_seconds = match arguments.get("timeout_seconds") {
                    None => beale_tools::DEFAULT_COMMAND_TIMEOUT_SECONDS,
                    Some(value) => match value.as_u64() {
                        Some(value) => value,
                        None => {
                            return ToolResult::error(
                                "Tool error: invalid command timeout_seconds".to_owned(),
                            );
                        }
                    },
                };
                return match until_stopped(
                    beale_fleet::run_machine_command(
                        &self.state.db,
                        self.workspace_id,
                        machine,
                        command,
                        self.workspace,
                        timeout_seconds,
                    ),
                    stop,
                )
                .await
                {
                    Some(Ok(value)) => ToolResult::new(value.transcript(), !value.success),
                    Some(Err(error)) => ToolResult::error(format!("Hive command error: {error}")),
                    None => ToolResult::error("Hive command stopped by user.".to_owned()),
                };
            }
            return match until_stopped(
                async {
                    {
                        execute(
                            name,
                            &arguments,
                            self.workspace,
                            self.state.workspaces.root(),
                        )
                        .await
                    }
                },
                stop,
            )
            .await
            {
                Some(Ok(value)) => ToolResult::new(value.output, value.is_error),
                Some(Err(error)) => ToolResult::error(format!("Tool error: {error:#}")),
                None => ToolResult::error("Tool stopped by user.".to_owned()),
            };
        }
        ToolResult::error("Tool error: unknown tool".to_owned())
    }

    async fn run_plugin(
        &self,
        arguments: Value,
        stop: &mut Option<watch::Receiver<bool>>,
        review_stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        let mut review_unavailable = false;
        let result = async {
            let scope = live_review_context(self.state, self.workspace_id)?;
            let parsed: PluginCallArgs = serde_json::from_value(arguments)?;
            anyhow::ensure!(parsed.arguments.is_object(), "arguments must be an object");
            anyhow::ensure!(
                self.callable_plugins.contains(&parsed.plugin),
                "plugin tools are unavailable in this workspace"
            );
            let review_args = json!({"plugin":parsed.plugin,"server":parsed.server,
                "tool":parsed.tool,"arguments":parsed.arguments});
            let decision =
                await_tool_review(self.review_call("plugin_call", &review_args), review_stop)
                    .await?;
            if !decision.approved {
                if review_failed(&decision) {
                    review_unavailable = true;
                    anyhow::bail!("{}", decision.reason);
                }
                anyhow::bail!("plugin tool denied by review: {}", decision.reason);
            }
            let _guard = match self.mutation_lock {
                Some(lock) => Some(
                    until_stopped(lock.lock(), review_stop)
                        .await
                        .ok_or_else(|| anyhow::anyhow!("Tool stopped by user."))?,
                ),
                None => None,
            };
            match live_review_context(self.state, self.workspace_id) {
                Ok(current) if current == scope => {}
                Ok(_) => anyhow::bail!(SCOPE_CHANGED_REASON),
                Err(_) => {
                    review_unavailable = true;
                    anyhow::bail!(scope_unavailable().reason);
                }
            }
            let value = self
                .state
                .plugins
                .call_tool(
                    &parsed.plugin,
                    &parsed.server,
                    &parsed.tool,
                    parsed.arguments,
                    self.workspace_id,
                )
                .await?;
            Ok::<_, anyhow::Error>((
                value.to_string(),
                value["isError"].as_bool().unwrap_or(false),
            ))
        };
        let mut result = match until_stopped(result, stop).await {
            Some(Ok((output, is_error))) => ToolResult::new(output, is_error),
            Some(Err(error)) => ToolResult::error(format!("Plugin tool error: {error}")),
            None => ToolResult::error("Plugin tool stopped by user.".to_owned()),
        };
        result.review_unavailable = review_unavailable;
        result
    }

    #[cfg(feature = "runbooks")]
    async fn run_runbook(
        &self,
        arguments: Value,
        stop: &mut Option<watch::Receiver<bool>>,
        review_stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        use beale_contracts::v1::SessionStreamKind;
        let mut review_unavailable = false;
        let result = async {
            let scope = live_review_context(self.state, self.workspace_id)?;
            let runbook_id = arguments
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("id is required"))?;
            let document = self
                .state
                .db
                .runbook_get(self.workspace_id, runbook_id)?
                .ok_or_else(|| anyhow::anyhow!("runbook not found"))?;
            for cell in &document.cells {
                if let beale_contracts::runbooks::Cell::Code {
                    language, source, ..
                } = cell
                {
                    let review_args =
                        json!({"command":format!("# {language} runbook cell\n{source}")});
                    let decision = await_tool_review(
                        self.review_call(beale_tools::COMMAND_TOOL_NAME, &review_args),
                        review_stop,
                    )
                    .await?;
                    if !decision.approved {
                        if review_failed(&decision) {
                            review_unavailable = true;
                            anyhow::bail!("{}", decision.reason);
                        }
                        anyhow::bail!("runbook cell denied by review: {}", decision.reason);
                    }
                }
            }
            let _guard = match self.mutation_lock {
                Some(lock) => Some(
                    until_stopped(lock.lock(), review_stop)
                        .await
                        .ok_or_else(|| anyhow::anyhow!("Tool stopped by user."))?,
                ),
                None => None,
            };
            match live_review_context(self.state, self.workspace_id) {
                Ok(current) if current == scope => {}
                Ok(_) => anyhow::bail!(SCOPE_CHANGED_REASON),
                Err(_) => {
                    review_unavailable = true;
                    anyhow::bail!(scope_unavailable().reason);
                }
            }
            let run = self.state.db.runbook_run_start(
                self.workspace_id,
                self.session_id,
                runbook_id,
                document.revision,
            )?;
            let mut active = super::ActiveRunbookRun {
                db: self.state.db.clone(),
                id: run.id.clone(),
                finished: false,
            };
            let result = beale_runbooks::run_document(
                &document,
                self.workspace,
                |cell_number| {
                    anyhow::ensure!(
                        live_review_context(self.state, self.workspace_id)
                            .is_ok_and(|current| current == scope),
                        "Workspace scope changed; remaining runbook cells were not run."
                    );
                    let cell_name = document.cells[(cell_number - 1) as usize].name();
                    self.state
                        .db
                        .runbook_run_cell(&run.id, cell_number, cell_name)?;
                    if let Some(tx) = self.progress {
                        let _ = tx.try_send(SessionStreamEvent {
                            kind: SessionStreamKind::RunbookProgress as i32,
                            runbook_progress: Some(beale_contracts::v1::RunbookProgress {
                                runbook_id: runbook_id.to_owned(),
                                title: document.title.clone(),
                                cell_number,
                                cell_name: cell_name.to_owned(),
                            }),
                            ..Default::default()
                        });
                    }
                    Ok(())
                },
                |cell_id, success, exit_code, stdout, stderr| {
                    self.state.db.runbook_run_cell_result(
                        &run.id,
                        cell_id,
                        success,
                        exit_code,
                        &self.redactor.redact(stdout),
                        &self.redactor.redact(stderr),
                    )
                },
            )
            .await;
            let (success, output) = match result {
                Ok(result) => (result.success, result.output),
                Err(error) => (false, format!("Runbook execution error: {error}")),
            };
            active.finish(success, &self.redactor.redact(&output))?;
            Ok((
                json!({"run_id":run.id,"runbook_id":runbook_id,
                    "status":if success {"completed"} else {"failed"}})
                .to_string(),
                !success,
            ))
        };
        let mut result = match until_stopped(result, stop).await {
            Some(Ok((output, is_error))) => ToolResult::new(output, is_error),
            Some(Err(error)) => ToolResult::error(format!("Runbook tool error: {error}")),
            None => ToolResult::error("Runbook stopped by user.".to_owned()),
        };
        result.review_unavailable = review_unavailable;
        result
    }

    #[cfg(feature = "findings")]
    async fn run_findings(
        &self,
        call_id: &str,
        name: &str,
        arguments: Value,
        pending: &[ToolCallRow],
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        let _ = stop;

        let evidence_role: Option<&str> = None;
        let pending = pending
            .iter()
            .map(|row| beale_findings::PendingSource {
                id: &row.id,
                name: &row.name,
                output: &row.output,
                is_error: row.is_error,
                agent_role: &row.agent_role,
                created_at_ms: row.created_at_ms,
            })
            .collect::<Vec<_>>();
        let references = super::references::ResearchReferences {
            db: self.state.db.clone(),
            workspaces: self.state.workspaces.clone(),
        };
        let context = beale_findings::ToolContext {
            references: Some(&references),
            workspace_id: self.workspace_id,
            session_id: self.session_id,
            evidence_role,
            pending: &pending,
        };
        if name == beale_findings::VERIFY {
            return self
                .run_verification(call_id, &context, &arguments, stop)
                .await;
        }
        match beale_findings::execute(&self.state.db, &context, name, &arguments) {
            Ok(value) => ToolResult::new(value, false),
            Err(error) => ToolResult::error(format!("Findings tool error: {error}")),
        }
    }

    /// Reruns a declared proof command in fresh processes and records the
    /// host-evaluated oracle outcome on the finding.
    #[cfg(feature = "findings")]
    async fn run_verification(
        &self,
        call_id: &str,
        context: &beale_findings::ToolContext<'_>,
        arguments: &Value,
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> ToolResult {
        let request = match beale_findings::VerifyRequest::parse(arguments) {
            Ok(request) => request,
            Err(error) => return ToolResult::error(format!("Findings tool error: {error}")),
        };
        if let Err(error) = beale_findings::check_verifiable(&self.state.db, context, &request) {
            return ToolResult::error(format!("Findings tool error: {error}"));
        }
        let mut runs = Vec::with_capacity(beale_findings::VERIFY_RUNS);
        for _ in 0..beale_findings::VERIFY_RUNS {
            let started = std::time::Instant::now();
            let output = match until_stopped(
                beale_tools::run_command(&request.command, self.workspace, request.timeout_seconds),
                stop,
            )
            .await
            {
                None => return ToolResult::error("Verification stopped by user.".to_owned()),
                Some(output) => output,
            };
            let elapsed = started.elapsed().as_millis().min(i64::MAX as u128) as i64;
            runs.push(match output {
                Ok(output) => beale_findings::VerifyRun::observe(
                    &request.oracle,
                    output.exit_code,
                    &self.redactor.redact(&output.stdout),
                    &self.redactor.redact(&output.stderr),
                    elapsed,
                ),
                Err(error) => beale_findings::VerifyRun::failed(
                    &self.redactor.redact(&format!("{error:#}")),
                    elapsed,
                ),
            });
        }
        match beale_findings::record_verification(
            &self.state.db,
            context,
            &request,
            call_id,
            self.agent_role,
            runs,
        ) {
            Ok((value, verified)) => ToolResult::new(value, !verified),
            Err(error) => ToolResult::error(format!("Findings tool error: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_policy_covers_base_and_feature_tools_but_not_orchestration() {
        for name in [
            "read",
            "write",
            "edit",
            beale_tools::COMMAND_TOOL_NAME,
            beale_tools::SHELL_TOOL_NAME,
        ] {
            assert!(requires_call_review(name), "{name}");
        }
        assert!(!requires_call_review("plugin_call"));

        #[cfg(feature = "findings")]
        assert!(requires_call_review(beale_findings::VERIFY));
    }

    #[test]
    fn host_control_tools_do_not_wait_for_workspace_mutations() {
        assert!(!takes_mutation_lock("read"));
        for name in [
            "write",
            "edit",
            beale_tools::COMMAND_TOOL_NAME,
            "plugin_call",
        ] {
            assert!(takes_mutation_lock(name), "{name}");
        }
        #[cfg(feature = "webfetch")]
        assert!(!takes_mutation_lock(beale_webfetch::FETCH));
        #[cfg(feature = "swarm")]
        for name in [
            beale_swarm::DELEGATE,
            beale_swarm::STATUS,
            beale_swarm::BOARD_POST,
            beale_swarm::BOARD_READ,
        ] {
            assert!(!takes_mutation_lock(name), "{name}");
        }
        assert!(defers_mutation_lock("plugin_call"));
        assert!(defers_mutation_lock("runbook_run"));
        assert!(!defers_mutation_lock(beale_tools::COMMAND_TOOL_NAME));
    }

    #[tokio::test]
    async fn inner_review_wait_is_cancelable_and_cannot_restart_after_stop() {
        let (sender, receiver) = watch::channel(false);
        let mut stop = Some(receiver);
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let review = async {
            entered.send(()).unwrap();
            std::future::pending::<ReviewDecision>().await
        };
        let cancel = async {
            waiting.await.unwrap();
            sender.send(true).unwrap();
        };
        let (result, ()) = tokio::join!(await_tool_review(review, &mut stop), cancel);
        assert_eq!(result.unwrap_err().to_string(), "Tool stopped by user.");
        // The cancellation has already been observed, so a later review must
        // check the current value instead of waiting for another watch change.
        let result =
            await_tool_review(async { panic!("review dispatched after stop") }, &mut stop).await;
        assert!(result.is_err());
        let decision = await_tool_review(
            async {
                ReviewDecision {
                    approved: true,
                    reviewed: true,
                    reason: "Synthetic approval".into(),
                }
            },
            &mut None,
        )
        .await
        .unwrap();
        assert!(decision.approved && decision.reviewed);
    }
}
