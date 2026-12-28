//! Trusted session dispatch for model tool review, execution, and redaction.
//!
//! Review policy, availability, execution, and output redaction live here so a
//! check added for one agent kind applies to all of them. Loop-local
//! orchestration tools (currently goal status) stay in their loops but pass through the same review gate first.

use std::{collections::HashSet, path::Path};

use beale_contracts::{v1::SessionStreamEvent, workspace_mode::WorkspaceMode};
use beale_providers::{AuthMode, Provider};
use beale_safety::{ReviewDecision, ReviewRequest};
use beale_storage::ToolCallRow;
use beale_tools::{PluginCallArgs, Redactor, execute};
use serde_json::Value;
use tokio::sync::{Mutex, mpsc, watch};

use super::{SessionState, review_failed, until_stopped};

/// Unix milliseconds for a tool call record.
pub(crate) fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(i64::MAX as u128) as i64
        })
}

/// Whether a tool call needs Auto-Review before it runs, including plugin calls.
pub(crate) fn requires_call_review(name: &str) -> bool {
    matches!(name, "read" | "write" | "edit" | "plugin_call")
        || beale_tools::is_command_tool(name)
        || super::features::reviews(name)
}

async fn await_tool_review<F: std::future::Future>(
    future: F,
    stop: &mut Option<watch::Receiver<bool>>,
) -> anyhow::Result<F::Output> {
    anyhow::ensure!(!super::stop_requested(stop), "Tool stopped by user.");
    until_stopped(future, stop)
        .await
        .ok_or_else(|| anyhow::anyhow!("Tool stopped by user."))
}

/// Whether concurrent agents sharing a workspace must serialize this call.
fn takes_mutation_lock(name: &str) -> bool {
    if matches!(
        name,
        beale_contracts::swarm::sleep::TOOL | beale_contracts::swarm::tool_receipts::TOOL
    ) {
        return false;
    }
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
    !matches!(name, "read" | beale_contracts::questions::TOOL)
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
    state.workspaces.cached_scope_context(workspace, |details| {
        let mut context = super::review_workspace_context(
            &details.guidance,
            &details.rules,
            &details.surfaces,
            true,
        );
        context.push_str(&super::system_prompt::workspace_mode(&details)?);
        Ok(context)
    })
}

pub(crate) fn operator_review_context(
    state: &SessionState,
    workspace: &str,
    session_id: &str,
    current_user_prompt: Option<&str>,
) -> anyhow::Result<String> {
    let mut context = live_review_context(state, workspace)?;
    append_operator_prompts(state, session_id, current_user_prompt, &mut context)?;
    if state.db.session_compute(session_id)?.is_oai948() {
        context.push_str("\nHost-enforced session phase: ");
        context.push_str(crate::coverage::GUIDANCE);
    }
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

fn scope_unavailable() -> ToolResult {
    ToolResult::review_unavailable(
        "Review unavailable: workspace scope changed or could not be loaded. Retry with current scope.".into(),
    )
}

const SCOPE_CHANGED_REASON: &str =
    "Workspace scope changed during review. Retry this tool with the current scope.";

fn scope_changed() -> ReviewDecision {
    ReviewDecision {
        failure: None,
        user_question: None,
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
) -> Result<ReviewDecision, ToolResult>
where
    F: FnMut(WorkspaceMode, String) -> Future,
    Future: std::future::Future<Output = ReviewDecision>,
{
    let research_mode = state
        .db
        .registered_workspace_mode(workspace)
        .map_err(|_| scope_unavailable())?;
    let load_context = || {
        operator_review_context(state, workspace, session_id, current_user_prompt)
            .map_err(|_| scope_unavailable())
    };
    for _ in 0..3 {
        let context = load_context()?;
        let decision = review(research_mode, context.clone()).await;
        let current_context = load_context()?;
        if decision.failure == Some(beale_safety::ReviewFailure::ProviderSafeguard) {
            return Err(ToolResult::review_unavailable(decision.reason));
        }
        if current_context != context {
            // Rejected prompts are not retried under a new scope or new job.
            if decision.failure.is_some() {
                return Ok(scope_changed());
            }
            continue;
        }
        if decision.failure == Some(beale_safety::ReviewFailure::PromptRejected) {
            return Err(ToolResult::error(format!(
                "{} The proposed action remains blocked and was not run. Do not retry it, rephrase its review, switch models/providers, or delegate it to work around the rejection. Report the blocker to your coordinator/operator; only independent work that receives normal approval may continue.",
                decision.reason
            )));
        }
        if !review_failed(&decision) {
            return Ok(decision);
        }
        // The loop treats review_unavailable as a request to end the turn.
        // With stable scope, Ciphers can continue past the blocked call.
        return Err(if research_mode == WorkspaceMode::Ciphers {
            ToolResult::error(format!(
                "{} Continue independent work within scope. Avoid repeating the same request. If no work can proceed, report the blocker.",
                decision.reason
            ))
        } else {
            ToolResult::review_unavailable(decision.reason)
        });
    }
    Ok(scope_changed())
}

/// The outcome of the review gate for one call.
pub(crate) enum Gate {
    Run(Approval),
    Denied(String),
    Blocked(ToolResult),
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
            Gate::Blocked(result) => Some(result),
            Gate::Stopped => Some(ToolResult::error("Stopped by user".to_owned())),
        }
    }
}

#[derive(Debug)]
pub(crate) struct ToolResult {
    pub output: String,
    pub is_error: bool,
    pub review_unavailable: bool,
}

impl ToolResult {
    fn review_unavailable(output: String) -> Self {
        Self {
            review_unavailable: true,
            ..Self::error(output)
        }
    }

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
    pub question_assignment: Option<&'a beale_contracts::runner::Assignment>,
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
    /// Completed calls from the current turn, before the proposed call.
    pub review_history: &'a [ToolCallRow],
    /// Tool definitions offered to this agent; anything else is unavailable.
    pub definitions: &'a [Value],
    pub callable_plugins: &'a HashSet<String>,
    pub redactor: &'a Redactor,
    /// Serializes mutating calls among concurrent subagents.
    pub mutation_lock: Option<&'a Mutex<()>>,
    pub progress: Option<&'a mpsc::Sender<SessionStreamEvent>>,
}

impl ToolRuntime<'_> {
    #[cfg(feature = "swarm")]
    pub(crate) async fn sleep_command(
        &self,
        call_id: &str,
        command: &beale_contracts::swarm::sleep::Command,
        timeout_seconds: u64,
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> Result<beale_tools::CommandOutput, ToolResult> {
        if let Some(assignment) = self.question_assignment {
            self.state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm unavailable.".into()))?
                .validate_sleep_commands(assignment)
                .map_err(|error| ToolResult::error(error.to_string()))?;
        }
        let remote = self
            .question_assignment
            .is_some_and(|assignment| assignment.runner_id != crate::runner::HOST_RUNNER);
        let default_shell = if remote || command.machine.is_some() {
            beale_tools::COMMAND_TOOL_NAME
        } else {
            self.definitions
                .iter()
                .filter_map(|definition| definition["name"].as_str())
                .find(|name| matches!(*name, "powershell" | "bash" | "sh" | "zsh"))
                .unwrap_or(beale_tools::COMMAND_TOOL_NAME)
        };
        let name = if command.shell.is_some() {
            beale_tools::SHELL_TOOL_NAME
        } else {
            default_shell
        };
        if self
            .question_assignment
            .is_none_or(|assignment| assignment.runner_id == crate::runner::HOST_RUNNER)
            && !self.available(name)
        {
            return Err(ToolResult::error(
                "Sleep command tool is unavailable to this agent.".into(),
            ));
        }
        let mut arguments =
            serde_json::json!({"command":command.command,"timeout_seconds":timeout_seconds});
        if let Some(shell) = &command.shell {
            arguments["shell"] = serde_json::json!(shell);
        }
        if let Some(machine) = &command.machine {
            arguments["machine"] = serde_json::json!(machine);
        }
        if let Some(assignment) = self.question_assignment
            && let Some(service) = self.state.swarm.get()
        {
            service
                .check_hold_action(assignment, name, &arguments)
                .map_err(|e| ToolResult::error(e.to_string()))?;
        }
        let context =
            live_review_context(self.state, self.workspace_id).map_err(|_| scope_unavailable())?;
        // Earlier commands in the same sleep may already have effects. Do not
        // mark the parent operation replayable while reviewing a later command.
        let decision = await_tool_review(
            self.review_call_with_owner(call_id, name, &arguments, None),
            stop,
        )
        .await
        .map_err(|_| ToolResult::error("Sleep stopped by user.".into()))??;
        if !decision.approved {
            return Err(ToolResult::error(decision.reason));
        }
        let approval = Approval {
            reviewed: decision.reviewed,
            context: Some(context),
        };
        if self.mutation_lock.is_some() {
            self.observe_timing(call_id, beale_contracts::timing::Phase::WorkspaceQueue);
        }
        let _guard = match self.mutation_lock {
            Some(lock) => match until_stopped(lock.lock(), stop).await {
                Some(guard) => Some(guard),
                None => return Err(ToolResult::error("Sleep stopped by user.".into())),
            },
            None => None,
        };
        self.observe_timing(call_id, beale_contracts::timing::Phase::ToolExecution);
        if super::stop_requested(stop) {
            return Err(ToolResult::error("Sleep stopped by user.".into()));
        }
        if let Some(assignment) = self.question_assignment {
            self.state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm is unavailable.".into()))?
                .validate_sleep(assignment)
                .map_err(|error| ToolResult::error(error.to_string()))?;
        }
        self.observe_timing(call_id, beale_contracts::timing::Phase::ToolExecution);
        if let Some(context) = approval.context {
            match live_review_context(self.state, self.workspace_id) {
                Ok(current) if current == context => {}
                Ok(_) => return Err(ToolResult::error(SCOPE_CHANGED_REASON.into())),
                Err(_) => return Err(scope_unavailable()),
            }
        }
        if let Some(assignment) = self.question_assignment
            && let Some(service) = self.state.swarm.get()
        {
            service
                .check_hold_action(assignment, name, &arguments)
                .map_err(|e| ToolResult::error(e.to_string()))?;
        }
        let run = async {
            if let Some(machine) = &command.machine {
                beale_fleet::run_machine_command(
                    &self.state.db,
                    self.workspace_id,
                    machine,
                    &command.command,
                    self.workspace,
                    timeout_seconds,
                )
                .await
            } else {
                let shell = command.shell.as_deref().unwrap_or(default_shell);
                beale_tools::run_shell_command(
                    shell,
                    &command.command,
                    self.workspace,
                    timeout_seconds,
                )
                .await
            }
        };
        match until_stopped(run, stop).await {
            Some(Ok(output)) => Ok(output),
            Some(Err(error)) => Err(ToolResult::error(format!("Sleep command failed: {error}"))),
            None => Err(ToolResult::error("Sleep stopped by user.".into())),
        }
    }

    fn observe_timing(&self, call_id: &str, phase: beale_contracts::timing::Phase) {
        if let Some(assignment) = self.question_assignment
            && let Err(error) = crate::runner::Journal::timing_phase(
                &self.state.db,
                assignment,
                call_id,
                Some(phase),
            )
        {
            beale_host_log::error!("could not record execution phase timing: {error:#}");
        }
    }
    pub(crate) fn available(&self, name: &str) -> bool {
        self.definitions.iter().any(|tool| tool["name"] == name)
    }

    pub(crate) async fn review_call(
        &self,
        call_id: &str,
        name: &str,
        arguments: &Value,
    ) -> Result<ReviewDecision, ToolResult> {
        self.review_call_with_owner(call_id, name, arguments, self.question_assignment)
            .await
    }

    async fn review_call_with_owner(
        &self,
        call_id: &str,
        name: &str,
        arguments: &Value,
        question_assignment: Option<&beale_contracts::runner::Assignment>,
    ) -> Result<ReviewDecision, ToolResult> {
        let recent = recent_review_calls(self.review_history, self.agent_role, self.redactor);
        let inspector = crate::review_inspection::WorkspaceInspection {
            workspace: self.workspace,
            private: self.state.workspaces.root(),
            redactor: self.redactor,
        };
        let machine = arguments.get("machine").and_then(Value::as_str);
        let machine_inspector = crate::review_inspection::MachineInspection {
            db: &self.state.db,
            workspace_id: self.workspace_id,
            workspace: self.workspace,
            machine: machine.unwrap_or_default(),
            redactor: self.redactor,
        };
        let inspector: &dyn beale_safety::ReviewInspector = if machine.is_some() {
            &machine_inspector
        } else {
            &inspector
        };
        review_current_scope(
            self.state,
            self.workspace_id,
            self.session_id,
            self.current_user_prompt,
            |research_mode, context| {
                let recent = &recent;
                async move {
                    crate::questions::review(
                        self.state,
                        &crate::questions::Owner {
                            workspace: self.workspace_id,
                            session: self.session_id,
                            agent: self.agent_id,
                            role: self.agent_role,
                            operation: call_id,
                            assignment: question_assignment,
                        },
                        ReviewRequest {
                            agent: None,
                            provider: self.review.provider,
                            mode: self.review.mode,
                            model: self.review.model,
                            research_mode,
                            name,
                            arguments,
                            workspace_context: &context,
                            recent_tool_calls: recent,
                            inspector: Some(inspector),
                        },
                    )
                    .await
                }
            },
        )
        .await
    }

    /// Reviews a call when its tool requires it. Calls with invalid arguments or
    /// unavailable tools are not reviewed; execution reports them instead.
    pub(crate) async fn gate(
        &self,
        call_id: &str,
        name: &str,
        arguments: Option<&Value>,
        stop: &mut Option<watch::Receiver<bool>>,
    ) -> Gate {
        let Some(arguments) = arguments else {
            return Gate::Blocked(ToolResult::error("Invalid JSON tool arguments. Supply a complete call matching the advertised schema; no review or execution occurred.".into()));
        };
        if let Some(definition) = self
            .definitions
            .iter()
            .find(|definition| definition["name"] == name)
            && let Err(error) = beale_contracts::tool_arguments::validate(definition, arguments)
        {
            return Gate::Blocked(ToolResult::error(error));
        }
        #[cfg(feature = "swarm")]
        if let Some(assignment) = self.question_assignment
            && let Some(service) = self.state.swarm.get()
            && let Err(error) = service.check_hold_action(assignment, name, arguments)
        {
            return Gate::Blocked(ToolResult::error(error.to_string()));
        }
        if !self.available(name) || !requires_call_review(name) {
            return Gate::Run(Approval::default());
        }
        let Ok(context) = live_review_context(self.state, self.workspace_id) else {
            return Gate::Blocked(scope_unavailable());
        };
        match await_tool_review(self.review_call(call_id, name, arguments), stop).await {
            Err(_) => Gate::Stopped,
            Ok(Err(result)) => Gate::Blocked(result),
            Ok(Ok(decision)) if decision.approved => Gate::Run(Approval {
                reviewed: decision.reviewed,
                context: Some(context),
            }),
            Ok(Ok(decision)) => Gate::Denied(decision.reason),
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
        let gate = self
            .gate(call_id, name, arguments.as_ref().ok(), stop)
            .await;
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
        if self.mutation_lock.is_some() {
            self.observe_timing(call_id, beale_contracts::timing::Phase::WorkspaceQueue);
        }
        let _guard = match self.mutation_lock {
            Some(lock) if takes_mutation_lock(name) => match until_stopped(lock.lock(), stop).await
            {
                Some(guard) => Some(guard),
                None => return ToolResult::error("Tool stopped by user.".into()),
            },
            _ => None,
        };
        self.observe_timing(call_id, beale_contracts::timing::Phase::ToolExecution);
        if let Some(context) = approval.context {
            match live_review_context(self.state, self.workspace_id) {
                Ok(current) if current == context => {}
                Ok(_) => return ToolResult::error(SCOPE_CHANGED_REASON.into()),
                Err(_) => return scope_unavailable(),
            }
        }
        #[cfg(feature = "swarm")]
        if let Some(assignment) = self.question_assignment
            && let Some(service) = self.state.swarm.get()
            && let Err(error) = service.check_hold_action(assignment, name, &arguments)
        {
            return ToolResult::error(error.to_string());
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

        #[cfg(feature = "swarm")]
        if name == beale_contracts::swarm::sleep::TOOL {
            return crate::swarm_sleep::execute(self, call_id, arguments, stop).await;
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
            return self.run_plugin(arguments, stop).await;
        }

        #[cfg(feature = "findings")]
        if beale_findings::is_tool(name) {
            return self
                .run_findings(call_id, name, arguments, pending, stop)
                .await;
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
            let mut surface_arguments = arguments.clone();
            if matches!(
                name,
                beale_surfaces::ADD
                    | beale_surfaces::EDIT
                    | "research_map_add"
                    | "research_map_edit"
            ) && (name.ends_with("add") || arguments.get("expected_surface_revision").is_some())
            {
                let identity = format!("{}:{}:{call_id}", self.session_id, self.agent_id);
                surface_arguments["operation_id"] = serde_json::json!(format!(
                    "{:x}",
                    <sha2::Sha256 as sha2::Digest>::digest(identity.as_bytes())
                ));
            }
            let result = async {
                self.state
                    .research_mcp
                    .client(self.workspace_id)?
                    .call_tool(name, surface_arguments, reviewed)
                    .await
            }
            .await;
            return match result {
                Ok(value) => {
                    if !value.is_error
                        && let Some(surface) = beale_surfaces::touched_surface(name, &value.text)
                    {
                        self.state.surface_activity.touch(
                            self.workspace_id,
                            self.session_id,
                            self.agent_id,
                            self.surface_assignment,
                            &surface,
                        );
                    }
                    ToolResult::new(value.text, value.is_error)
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
    ) -> ToolResult {
        let result = async {
            let parsed: PluginCallArgs = serde_json::from_value(arguments)?;
            anyhow::ensure!(parsed.arguments.is_object(), "arguments must be an object");
            anyhow::ensure!(
                self.callable_plugins.contains(&parsed.plugin),
                "plugin tools are unavailable in this workspace"
            );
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
        match until_stopped(result, stop).await {
            Some(Ok((output, is_error))) => ToolResult::new(output, is_error),
            Some(Err(error)) => ToolResult::error(format!("Plugin tool error: {error}")),
            None => ToolResult::error("Plugin tool stopped by user.".to_owned()),
        }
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
        let call = beale_research_mcp::FindingsCall {
            session_id: self.session_id.into(),
            agent_role: self.agent_role.into(),
            tool_call_id: call_id.into(),
            evidence_role: None,
            pending: pending
                .iter()
                .map(|row| beale_research_mcp::PendingEvidence {
                    id: row.id.clone(),
                    name: row.name.clone(),
                    output: row.output.clone(),
                    is_error: row.is_error,
                    agent_role: row.agent_role.clone(),
                    created_at_ms: row.created_at_ms,
                })
                .collect(),
            stop: stop.clone(),
            redactor: self.redactor.clone(),
            verification_target: beale_research_mcp::VerificationTarget::Host,
        };
        let result = async {
            self.state
                .research_mcp
                .client(self.workspace_id)?
                .call_findings(name, arguments, call)
                .await
        }
        .await;
        match result {
            Ok(output) => ToolResult::new(output.text, output.is_error),
            Err(error) => ToolResult::error(format!("Findings tool error: {error}")),
        }
    }
}

fn recent_review_calls(
    history: &[ToolCallRow],
    agent_role: &str,
    redactor: &Redactor,
) -> Vec<ToolCallRow> {
    let mut recent = history
        .iter()
        .rev()
        .filter(|row| !row.is_error && row.agent_role == agent_role)
        .take(4)
        .cloned()
        .collect::<Vec<_>>();
    recent.reverse();
    for row in &mut recent {
        row.arguments = redactor.redact(&row.arguments).into_owned();
    }
    recent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "swarm")]
    #[tokio::test]
    async fn sleep_commands_cannot_execute_when_command_review_is_unavailable() {
        let (root, state, recovery) =
            crate::recovery::registered_fixture_for_mode(WorkspaceMode::Security).await;
        let workspace_id = recovery.current().unwrap().0.workspace_id;
        let workspace = state.workspaces.directory(&workspace_id).unwrap();
        let definitions = beale_tools::definitions();
        let plugins = HashSet::new();
        let redactor = host_redactor(&state);
        let runtime = ToolRuntime {
            state: &state,
            question_assignment: None,
            #[cfg(feature = "surfaces")]
            surface_assignment: None,
            workspace_id: &workspace_id,
            session_id: "session-example",
            agent_id: "agent-example",
            agent_role: "main",
            current_user_prompt: Some("Inspect only synthetic example files."),
            workspace: &workspace,
            review: ReviewTarget {
                provider: Provider::Custom,
                mode: AuthMode::ApiKey,
                model: "example-unavailable-model",
            },
            review_history: &[],
            definitions: &definitions,
            callable_plugins: &plugins,
            redactor: &redactor,
            mutation_lock: None,
            progress: None,
        };
        let command:beale_contracts::swarm::sleep::Command=serde_json::from_value(serde_json::json!({"command":if cfg!(windows){"Set-Content -LiteralPath example-marker.txt -Value example"}else{"printf example > example-marker.txt"}})).unwrap();
        let blocked = runtime
            .sleep_command("sleep-example", &command, 1, &mut None)
            .await
            .err()
            .unwrap();
        assert!(blocked.is_error && blocked.review_unavailable);
        assert!(!workspace.join("example-marker.txt").exists());
        drop(recovery);
        drop(state);
        assert!(
            root.canonicalize()
                .unwrap()
                .starts_with(std::env::temp_dir().canonicalize().unwrap())
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "findings")]
    #[tokio::test]
    async fn findings_mcp_dispatch_preserves_session_pending_evidence_and_disable_checks() {
        let (root, state, recovery) =
            crate::recovery::registered_fixture_for_mode(WorkspaceMode::History).await;
        let workspace_id = recovery.current().unwrap().0.workspace_id;
        let workspace = state.workspaces.directory(&workspace_id).unwrap();
        let definitions = state
            .research_mcp
            .client(&workspace_id)
            .unwrap()
            .definitions_for(beale_findings::FEATURE_ID)
            .await
            .unwrap();
        let callable_plugins = HashSet::new();
        let redactor = host_redactor(&state);
        let runtime = ToolRuntime {
            state: &state,
            question_assignment: None,
            #[cfg(feature = "surfaces")]
            surface_assignment: None,
            workspace_id: &workspace_id,
            session_id: "session-example",
            agent_id: "agent-example",
            agent_role: "researcher",
            current_user_prompt: None,
            workspace: &workspace,
            review: ReviewTarget {
                provider: Provider::OpenAi,
                mode: AuthMode::ApiKey,
                model: "example-model",
            },
            review_history: &[],
            definitions: &definitions,
            callable_plugins: &callable_plugins,
            redactor: &redactor,
            mutation_lock: None,
            progress: None,
        };
        let mut stop = None;
        let created = runtime.execute("call-create-example","research_findings_create",Ok(serde_json::json!({"title":"Example source claim","summary":"Synthetic observation","question":"Do the example accounts agree?"})),Approval::default(),&[],&mut stop).await;
        assert!(!created.is_error, "{}", created.output);
        let id = serde_json::from_str::<Value>(&created.output).unwrap()["record"]["id"].clone();
        let pending = ToolCallRow {
            id: "evidence-example".into(),
            turn_number: 1,
            ordinal: 0,
            name: "read".into(),
            summary: "Read a synthetic passage".into(),
            arguments: "{}".into(),
            output: "Synthetic source passage".into(),
            is_error: false,
            agent_role: "researcher".into(),
            created_at_ms: unix_ms(),
        };
        let assessed = runtime.execute("call-assess-example","research_findings_assess",Ok(serde_json::json!({"id":id,"expected_revision":1,"outcome":"inconclusive","rationale":"Synthetic passage leaves the question open","evidence_refs":[{"kind":"tool_call","reference":"evidence-example"}],"limitations":[]})),Approval::default(),&[pending],&mut stop).await;
        assert!(!assessed.is_error, "{}", assessed.output);
        let record: Value = serde_json::from_str(&assessed.output).unwrap();
        assert_eq!(
            record["record"]["assessment"]["evidence_digests"][0]["sha256"],
            beale_storage::tool_evidence::digest("Synthetic source passage")
        );
        let history = state
            .research_mcp
            .client(&workspace_id)
            .unwrap()
            .call_tool(
                "research_findings_history",
                serde_json::json!({"id":id,"offset":0}),
                false,
            )
            .await
            .unwrap();
        assert!(!history.is_error);
        assert!(history.text.contains("session-example"));
        state
            .db
            .set_feature_enabled(beale_findings::FEATURE_ID, false)
            .unwrap();
        let denied = runtime
            .execute(
                "call-stale-example",
                "research_findings_read",
                Ok(serde_json::json!({"id":id})),
                Approval::default(),
                &[],
                &mut stop,
            )
            .await;
        assert!(denied.is_error);
        drop(recovery);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "surfaces")]
    #[tokio::test]
    async fn research_map_dispatch_uses_mcp_and_rechecks_server_feature_state() {
        let (root, state, recovery) =
            crate::recovery::registered_fixture_for_mode(WorkspaceMode::Security).await;
        let workspace_id = recovery.current().unwrap().0.workspace_id;
        let workspace = state.workspaces.directory(&workspace_id).unwrap();
        let definitions = state
            .research_mcp
            .client(&workspace_id)
            .unwrap()
            .definitions()
            .await
            .unwrap();
        let callable_plugins = HashSet::new();
        let redactor = host_redactor(&state);
        let runtime = ToolRuntime {
            state: &state,
            question_assignment: None,
            surface_assignment: None,
            workspace_id: &workspace_id,
            session_id: "session-example",
            agent_id: "agent-example",
            agent_role: "main",
            current_user_prompt: None,
            workspace: &workspace,
            review: ReviewTarget {
                provider: Provider::OpenAi,
                mode: AuthMode::ApiKey,
                model: "example-model",
            },
            review_history: &[],
            definitions: &definitions,
            callable_plugins: &callable_plugins,
            redactor: &redactor,
            mutation_lock: None,
            progress: None,
        };
        let create = serde_json::json!({"definition":{"type_id":"repository","locator":{"kind":"git_url","value":"https://github.com/example-org/example-repository"},"scope":"in_scope"}});
        let mut stop = None;
        let created = runtime
            .execute(
                "call-example-create",
                "surface_add",
                Ok(create),
                Approval {
                    reviewed: true,
                    context: None,
                },
                &[],
                &mut stop,
            )
            .await;
        assert!(!created.is_error, "{}", created.output);
        // The external MCP route sees the same accepted durable record.
        let read = state
            .research_mcp
            .client(&workspace_id)
            .unwrap()
            .call_tool("surface_get", serde_json::json!({"id":"S1"}), false)
            .await
            .unwrap();
        assert!(!read.is_error);
        assert!(
            serde_json::from_str::<Value>(&read.text).unwrap()["surface"]["definition"]
                .get("scope_state")
                .is_none()
        );
        state.db.set_feature_enabled("surfaces", false).unwrap();
        let denied = runtime
            .execute(
                "call-example-stale",
                "surface_query",
                Ok(serde_json::json!({})),
                Approval::default(),
                &[],
                &mut stop,
            )
            .await;
        assert!(denied.is_error);
        assert!(denied.output.contains("unavailable"));
        drop(recovery);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recent_review_calls_use_only_successful_same_agent_receipts() {
        let row = |ordinal: i64, role: &str, is_error: bool| ToolCallRow {
            id: format!("call-example-{ordinal}"),
            turn_number: 1,
            ordinal,
            name: "plugin_call".into(),
            summary: "Synthetic page read".into(),
            arguments: r#"{"input":"secret-example"}"#.into(),
            output: "Synthetic page content".into(),
            is_error,
            agent_role: role.into(),
            created_at_ms: ordinal,
        };
        let history = vec![
            row(0, "main", false),
            row(1, "other", false),
            row(2, "main", true),
            row(3, "main", false),
            row(4, "main", false),
            row(5, "main", false),
            row(6, "main", false),
        ];
        let redactor = Redactor::new(vec!["secret-example".into()]);
        let recent = recent_review_calls(&history, "main", &redactor);
        assert_eq!(
            recent.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
            [3, 4, 5, 6]
        );
        assert!(
            recent
                .iter()
                .all(|row| !row.arguments.contains("secret-example"))
        );
    }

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
        assert!(requires_call_review("plugin_call"));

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
                    failure: None,
                    user_question: None,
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
