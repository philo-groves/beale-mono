//! Cancelable coordinator waits; each shell effect uses the normal command review.
use crate::{
    tool_runtime::{ToolResult, ToolRuntime, unix_ms},
    until_stopped,
};
use beale_contracts::{
    swarm::sleep::{Command, Request},
    v1::{SessionSleepState, SessionStreamEvent, SessionStreamKind},
};
use beale_storage::rusqlite::OptionalExtension;
use beale_tools::CommandOutput;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{sync::watch, time::Instant};

trait Ports: Sync {
    fn coordination_event(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
        Box::pin(async { Ok(None) })
    }
    fn urgent(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
        Box::pin(async { Ok(None) })
    }
    fn peer_urgent(&self) -> BoxFuture<'_, Result<Value, ToolResult>> {
        Box::pin(std::future::pending())
    }
    fn phase<'a>(
        &'a self,
        deadline_ms: u64,
        phase: &'a str,
    ) -> BoxFuture<'a, Result<(), ToolResult>>;
    fn command<'a>(
        &'a self,
        command: &'a Command,
        timeout_seconds: u64,
        stop: &'a mut Option<watch::Receiver<bool>>,
    ) -> BoxFuture<'a, Result<CommandOutput, ToolResult>>;
}

struct RuntimePorts<'a, 'b> {
    runtime: &'a ToolRuntime<'b>,
    call_id: &'a str,
    local_cursor: u64,
    hold_cursor: crate::swarm::HoldCursor,
    shout_cursor: Option<u64>,
}
impl RuntimePorts<'_, '_> {
    fn observation_error(&self, phase: &str, error: anyhow::Error) -> ToolResult {
        beale_host_log::error!(
            "Swarm sleep observation failed phase={phase} call_id={} error={error:#}",
            self.call_id
        );
        let reason = error
            .downcast_ref::<crate::swarm::SleepStateError>()
            .map_or_else(
                || "See app-server diagnostics for the observation failure.".to_owned(),
                ToString::to_string,
            );
        ToolResult::error(format!("Swarm sleep {phase} unavailable: {reason}"))
    }
    fn validate(&self) -> Result<(), ToolResult> {
        let assignment = self.runtime.question_assignment.ok_or_else(|| {
            ToolResult::error("Sleep requires an active Swarm assignment.".into())
        })?;
        self.runtime
            .state
            .swarm
            .get()
            .ok_or_else(|| ToolResult::error("Swarm is unavailable.".into()))?
            .validate_sleep(assignment)
            .map_err(|error| self.observation_error("assignment validation", error))
    }
}
impl Ports for RuntimePorts<'_, '_> {
    fn coordination_event(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
        Box::pin(async move {
            let assignment = self
                .runtime
                .question_assignment
                .ok_or_else(|| ToolResult::error("Swarm assignment unavailable.".into()))?;
            let service = self
                .runtime
                .state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm unavailable.".into()))?;
            if let Some(event) = service
                .coordination_event(assignment)
                .map_err(|error| self.observation_error("coordinator health", error))?
            {
                return Ok(Some(event));
            }
            service
                .hold_wake(assignment, &self.hold_cursor)
                .map_err(|error| self.observation_error("hold ownership", error))
        })
    }
    fn urgent(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
        Box::pin(async move {
            self.validate()?;
            let assignment = self
                .runtime
                .question_assignment
                .ok_or_else(|| ToolResult::error("Swarm assignment unavailable.".into()))?;
            let service = self
                .runtime
                .state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm unavailable.".into()))?;
            let messages = service
                .urgent_sleep_messages(assignment, self.local_cursor)
                .map_err(|_| ToolResult::error("Urgent message delivery is unavailable.".into()))?;
            Ok((!messages.is_empty()).then(|| json!(messages)))
        })
    }
    fn peer_urgent(&self) -> BoxFuture<'_, Result<Value, ToolResult>> {
        Box::pin(async move {
            let Some(after) = self.shout_cursor else {
                return std::future::pending().await;
            };
            let assignment = self
                .runtime
                .question_assignment
                .ok_or_else(|| ToolResult::error("Swarm assignment unavailable.".into()))?;
            let service = self
                .runtime
                .state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm unavailable.".into()))?;
            loop {
                let messages = service
                    .urgent_sleep_shouts(assignment, after)
                    .await
                    .map_err(|_| {
                        ToolResult::error("Urgent Shout delivery is unavailable.".into())
                    })?;
                if !messages.is_empty() {
                    return Ok(json!(messages));
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
    }
    fn phase<'a>(
        &'a self,
        deadline_ms: u64,
        phase: &'a str,
    ) -> BoxFuture<'a, Result<(), ToolResult>> {
        Box::pin(async move {
            if phase != "finished" {
                self.validate()?;
            }
            let assignment = self.runtime.question_assignment;
            if let Some(assignment) = assignment {
                let timing = match phase {
                    "waiting" => Some(beale_contracts::timing::Phase::CoordinationWait),
                    "polling" | "pending" => Some(beale_contracts::timing::Phase::ToolExecution),
                    _ => None,
                };
                if let Err(error) = crate::runner::Journal::timing_phase(
                    &self.runtime.state.db,
                    assignment,
                    self.call_id,
                    timing,
                ) {
                    beale_host_log::error!("could not record coordination timing: {error:#}");
                }
            }
            let event = SessionStreamEvent {
                kind: SessionStreamKind::SleepUpdated as i32,
                turn_number: assignment.map_or(0, |a| a.turn_number),
                agent_role: self.runtime.agent_role.into(),
                subagent_id: assignment
                    .filter(|a| a.parent_agent_id.is_some())
                    .map_or_else(String::new, |a| a.agent_id.clone()),
                sleep: Some(SessionSleepState {
                    tool_id: self.call_id.into(),
                    deadline_ms,
                    phase: phase.into(),
                }),
                ..Default::default()
            };
            if let Some(sender) = self.runtime.progress {
                sender.send(event).await.map_err(|_| {
                    ToolResult::error("Sleep progress stream is unavailable.".into())
                })?;
            } else {
                let job: Option<String> = self
                    .runtime
                    .state
                    .db
                    .with_connection(|db| {
                        Ok(db
                            .query_row(
                                "SELECT id FROM session_recovery WHERE session_key=?1 AND done=0",
                                [self.runtime.session_id],
                                |row| row.get(0),
                            )
                            .optional()?)
                    })
                    .map_err(|_| {
                        ToolResult::error("Sleep progress storage is unavailable.".into())
                    })?;
                let job = job.ok_or_else(|| {
                    ToolResult::error("Sleep session is no longer active.".into())
                })?;
                crate::recovery::Recovery {
                    db: self.runtime.state.db.clone(),
                    id: job,
                }
                .append(&event, false)
                .map_err(|_| ToolResult::error("Sleep progress could not be saved.".into()))?;
            }
            Ok(())
        })
    }
    fn command<'a>(
        &'a self,
        command: &'a Command,
        timeout_seconds: u64,
        stop: &'a mut Option<watch::Receiver<bool>>,
    ) -> BoxFuture<'a, Result<CommandOutput, ToolResult>> {
        Box::pin(async move {
            self.validate()?;
            let assignment = self
                .runtime
                .question_assignment
                .ok_or_else(|| ToolResult::error("Swarm assignment unavailable.".into()))?;
            self.runtime
                .state
                .swarm
                .get()
                .ok_or_else(|| ToolResult::error("Swarm unavailable.".into()))?
                .validate_sleep_commands(assignment)
                .map_err(|error| self.observation_error("command authorization", error))?;
            self.runtime
                .sleep_command(self.call_id, command, timeout_seconds, stop)
                .await
        })
    }
}

pub(crate) async fn execute(
    runtime: &ToolRuntime<'_>,
    call_id: &str,
    arguments: Value,
    stop: &mut Option<watch::Receiver<bool>>,
) -> ToolResult {
    let request = match serde_json::from_value::<Request>(arguments) {
        Ok(request) if request.valid() => request,
        _ => return ToolResult::error("Invalid sleep request. Use a reason, duration_seconds (1–3600), optional polling, and up to four pending_commands.".into()),
    };
    let assignment = match runtime.question_assignment {
        Some(assignment) => assignment,
        None => return ToolResult::error("Sleep requires an active Swarm assignment.".into()),
    };
    let Some(service) = runtime.state.swarm.get() else {
        return ToolResult::error("Swarm unavailable.".into());
    };
    if !request.is_plain()
        && let Err(error) = service.validate_sleep_commands(assignment)
    {
        return ToolResult::error(error.to_string());
    }
    let cursors = match until_stopped(service.sleep_message_cursors(assignment), stop).await {
        Some(Ok(cursors)) => cursors,
        Some(Err(_)) => {
            return ToolResult::error(
                "Sleep message routing is unavailable for this assignment.".into(),
            );
        }
        None => return ToolResult::error("Sleep stopped by user.".into()),
    };
    let hold_cursor = match service.hold_cursor(assignment) {
        Ok(cursor) => cursor,
        Err(_) => return ToolResult::error("Hold ownership observation unavailable.".into()),
    };
    let ports = RuntimePorts {
        runtime,
        call_id,
        local_cursor: cursors.0,
        hold_cursor,
        shout_cursor: cursors.1,
    };
    if let Err(error) = ports.validate() {
        return error;
    }
    let deadline_ms = (unix_ms().max(0) as u64).saturating_add(request.duration_seconds * 1000);
    let result = schedule(&request, &ports, deadline_ms, stop).await;
    if let Err(error) = crate::questions::cancel_sleep_reviews(
        &runtime.state.db,
        &crate::questions::Owner {
            workspace: runtime.workspace_id,
            session: runtime.session_id,
            agent: runtime.agent_id,
            role: runtime.agent_role,
            operation: call_id,
            assignment: None,
        },
    ) {
        beale_host_log::error!("could not close an interrupted sleep review: {error:#}");
    }
    // An end event prevents a stale countdown if execution stops before its receipt.
    let end_phase = if result
        .as_ref()
        .is_ok_and(|report| report["end_reason"] == "urgent_message")
    {
        "urgent"
    } else {
        "finished"
    };
    let _ = ports.phase(deadline_ms, end_phase).await;
    match result {
        Ok(report) => ToolResult::new(report.to_string(), false),
        Err(error) => error,
    }
}

async fn schedule(
    request: &Request,
    ports: &impl Ports,
    deadline_ms: u64,
    stop: &mut Option<watch::Receiver<bool>>,
) -> Result<Value, ToolResult> {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(request.duration_seconds);
    let mut polls = 0u32;
    let mut last_poll = None;
    let mut end_reason = "duration_elapsed";
    ports.phase(deadline_ms, "waiting").await?;
    let local_urgent = async {
        loop {
            if let Some(messages) = ports.urgent().await? {
                return Ok::<_, ToolResult>(messages);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    // A slow peer must not delay a directed Session or Workspace urgent message.
    let urgent = async {
        tokio::select! {
            biased;
            messages=local_urgent=>messages,
            messages=ports.peer_urgent()=>messages,
        }
    };
    tokio::pin!(urgent);
    let coordinator = async {
        loop {
            if let Some(event) = ports.coordination_event().await? {
                return Ok::<_, ToolResult>(event);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::pin!(coordinator);
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let next = request.polling.as_ref().map_or(deadline, |poll| {
            (now + Duration::from_secs(poll.interval_seconds)).min(deadline)
        });
        let elapsed = tokio::select! {
            biased;
            elapsed=until_stopped(tokio::time::sleep_until(next),stop)=>elapsed,
            event=&mut coordinator=>return coordination_report(event,started,polls,false,stop,&[],&last_poll),
            messages=&mut urgent=>return urgent_report(messages,started,polls,false,stop),
        };
        if elapsed.is_none() {
            return Err(ToolResult::error(
                "Sleep stopped by user; remaining commands were skipped.".into(),
            ));
        }
        if Instant::now() >= deadline {
            break;
        }
        if let Some(poll) = &request.polling {
            ports.phase(deadline_ms, "polling").await?;
            polls += 1;
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs()
                .max(1);
            let output = tokio::select! {
                biased;
                event=&mut coordinator=>return coordination_report(event,started,polls,true,stop,&[],&last_poll),
                messages=&mut urgent=>return urgent_report(messages,started,polls,true,stop),
                output=ports.command(
                    &poll.command,
                    poll.command.timeout_seconds.min(remaining),
                    stop,
                )=>output?,
            };
            let success = output.success;
            // Only a normal nonzero exit means "not ready". Timeouts and process failures stop the plan.
            let exited = output.exit_code.is_some();
            last_poll = Some(command_record(&output));
            if success {
                end_reason = "poll_succeeded";
                break;
            }
            if !exited {
                return Err(ToolResult::error(json!({"error":"Polling command did not exit normally; pending commands were skipped.","last_poll":last_poll}).to_string()));
            }
            ports.phase(deadline_ms, "waiting").await?;
        }
    }
    let mut pending_results = Vec::new();
    if let Some(event) = ports.coordination_event().await? {
        return coordination_report(
            Ok(event),
            started,
            polls,
            false,
            stop,
            &pending_results,
            &last_poll,
        );
    }
    // Close the deadline/poll-success race before beginning any follow-up effect.
    if let Some(messages) = ports.urgent().await? {
        return urgent_report(Ok(messages), started, polls, false, stop);
    }
    if !request.pending_commands.is_empty() {
        ports.phase(deadline_ms, "pending").await?;
    }
    for command in &request.pending_commands {
        if crate::stop_requested(stop) {
            return Err(ToolResult::error(
                "Sleep stopped by user; remaining commands were skipped.".into(),
            ));
        }
        let output = match tokio::select! {
            event=&mut coordinator=>return coordination_report(event,started,polls,true,stop,&pending_results,&last_poll),
            output=ports.command(command,command.timeout_seconds,stop)=>output,
        } {
            Ok(output) => output,
            Err(mut error) => {
                error.output = json!({"error":error.output,"end_reason":end_reason,"poll_count":polls,"last_poll":last_poll,"pending_results":pending_results}).to_string();
                return Err(error);
            }
        };
        let success = output.success;
        pending_results.push(command_record(&output));
        if !success {
            return Err(ToolResult::error(json!({"error":"Pending command failed; remaining commands were skipped.","end_reason":end_reason,"poll_count":polls,"last_poll":last_poll,"pending_results":pending_results}).to_string()));
        }
    }
    Ok(
        json!({"end_reason":end_reason,"requested_seconds":request.duration_seconds,"elapsed_ms":started.elapsed().as_millis() as u64,"poll_count":polls,"last_poll":last_poll,"pending_results":pending_results}),
    )
}

fn urgent_report(
    messages: Result<Value, ToolResult>,
    started: Instant,
    polls: u32,
    poll_interrupted: bool,
    stop: &Option<watch::Receiver<bool>>,
) -> Result<Value, ToolResult> {
    if crate::stop_requested(stop) {
        return Err(ToolResult::error("Sleep stopped by user.".into()));
    }
    let messages = match messages {
        Ok(messages) => messages,
        Err(mut error) => {
            if poll_interrupted {
                error.output=json!({"error":error.output,"poll_interrupted":true,"pending_commands_skipped":true,"guidance":"Polling was interrupted while urgent delivery was checked. A command may have started; inspect its effects before repeating it."}).to_string();
            }
            return Err(error);
        }
    };
    Ok(
        json!({"end_reason":"urgent_message","messages":messages,"elapsed_ms":started.elapsed().as_millis() as u64,"poll_count":polls,"poll_interrupted":poll_interrupted,"pending_commands_skipped":true,"pending_results":[],"guidance":if poll_interrupted {"Urgent delivery interrupted polling. A command may have started; inspect its effects before repeating it. Respond to the urgent message before further work."} else {"Respond to the urgent message before further work."}}),
    )
}

fn coordination_report(
    event: Result<Value, ToolResult>,
    started: Instant,
    polls: u32,
    command_interrupted: bool,
    stop: &Option<watch::Receiver<bool>>,
    pending_results: &[Value],
    last_poll: &Option<Value>,
) -> Result<Value, ToolResult> {
    if crate::stop_requested(stop) {
        return Err(ToolResult::error("Sleep stopped by user.".into()));
    }
    let event = event?;
    let reason = if event["event"] == "hold_changed" {
        "hold_changed"
    } else {
        "coordinator_event"
    };
    Ok(
        json!({"end_reason":reason,"coordination_event":event,"elapsed_ms":started.elapsed().as_millis() as u64,
        "pending_results":pending_results,"last_poll":last_poll,"pending_commands_skipped":true,"command_interrupted":command_interrupted,"poll_count":polls,
        "guidance":"Inspect the changed hold ownership or coordinator status and saved work before continuing. A hold change is not itself clearance; read the current hold record. If a command was interrupted, inspect its effects before repeating it. Review holds and cancelled branches remain in force."}),
    )
}

fn command_record(output: &CommandOutput) -> Value {
    let text = output.transcript();
    let mut end = text.len().min(65_536);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    json!({"success":output.success,"exit_code":output.exit_code,"output":&text[..end],"truncated":end < text.len()})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex};
    struct Fake {
        replies: Mutex<VecDeque<Result<bool, &'static str>>>,
        commands: Mutex<Vec<String>>,
        phases: Mutex<Vec<String>>,
        created: Instant,
        urgent_after: Option<Duration>,
        coordinator_after: Option<Duration>,
        coordinator_after_commands: Option<usize>,
        command_delay: Duration,
    }
    impl Fake {
        fn new(replies: &[Result<bool, &'static str>]) -> Self {
            Self {
                replies: Mutex::new(replies.iter().copied().collect()),
                commands: Mutex::new(Vec::new()),
                phases: Mutex::new(Vec::new()),
                created: Instant::now(),
                urgent_after: None,
                coordinator_after: None,
                coordinator_after_commands: None,
                command_delay: Duration::ZERO,
            }
        }
    }
    impl Ports for Fake {
        fn coordination_event(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
            Box::pin(async move {
                Ok(self
                    .coordinator_after
                    .filter(|delay| self.created.elapsed() >= *delay)
                    .filter(|_| {
                        self.coordinator_after_commands
                            .is_none_or(|count| self.commands.lock().unwrap().len() >= count)
                    })
                    .map(|_| json!({"event":"coordinator_failed"})))
            })
        }
        fn urgent(&self) -> BoxFuture<'_, Result<Option<Value>, ToolResult>> {
            Box::pin(async move {
                Ok(self.urgent_after.filter(|delay|self.created.elapsed()>=*delay).map(|_|json!([{"channel":"session","note":{"priority":"urgent","message":"Synthetic urgent notice"}}])))
            })
        }
        fn phase<'a>(&'a self, _: u64, phase: &'a str) -> BoxFuture<'a, Result<(), ToolResult>> {
            Box::pin(async move {
                self.phases.lock().unwrap().push(phase.into());
                Ok(())
            })
        }
        fn command<'a>(
            &'a self,
            command: &'a Command,
            _: u64,
            _: &'a mut Option<watch::Receiver<bool>>,
        ) -> BoxFuture<'a, Result<CommandOutput, ToolResult>> {
            Box::pin(async move {
                self.commands.lock().unwrap().push(command.command.clone());
                tokio::time::sleep(self.command_delay).await;
                match self
                    .replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected command")
                {
                    Ok(success) => Ok(CommandOutput {
                        success,
                        exit_code: Some(if success { 0 } else { 1 }),
                        status: "example exit".into(),
                        stdout: "example output".into(),
                        stderr: String::new(),
                    }),
                    Err(reason) => Err(ToolResult::error(reason.into())),
                }
            })
        }
    }
    #[tokio::test]
    async fn urgent_message_wakes_sleep_and_skips_pending_commands() {
        let mut fake = Fake::new(&[]);
        fake.urgent_after = Some(Duration::from_millis(30));
        let report = tokio::time::timeout(
            Duration::from_secs(2),
            schedule(&request(true), &fake, 60_000, &mut None),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(report["end_reason"], "urgent_message");
        assert_eq!(report["messages"][0]["note"]["priority"], "urgent");
        assert_eq!(report["pending_commands_skipped"], true);
        assert!(fake.commands.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn coordinator_failure_wakes_a_plain_sleep_and_skips_follow_up_effects() {
        let mut fake = Fake::new(&[]);
        fake.coordinator_after = Some(Duration::from_millis(20));
        let mut request = request(false);
        request.duration_seconds = 1200;
        let report = tokio::time::timeout(
            Duration::from_secs(2),
            schedule(&request, &fake, 60_000, &mut None),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(report["end_reason"], "coordinator_event");
        assert_eq!(report["coordination_event"]["event"], "coordinator_failed");
        assert_eq!(report["pending_commands_skipped"], true);
        assert!(fake.commands.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn coordinator_event_interrupts_an_in_flight_follow_up_without_replaying_it() {
        let mut fake = Fake::new(&[Ok(true)]);
        fake.coordinator_after = Some(Duration::from_millis(1200));
        fake.command_delay = Duration::from_secs(30);
        let report = tokio::time::timeout(
            Duration::from_secs(4),
            schedule(&request(false), &fake, 60_000, &mut None),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(report["end_reason"], "coordinator_event");
        assert_eq!(report["command_interrupted"], true);
        assert_eq!(*fake.commands.lock().unwrap(), ["example-follow-up"]);
    }
    #[tokio::test]
    async fn coordinator_event_preserves_already_completed_follow_up_results() {
        let mut fake = Fake::new(&[Ok(true), Ok(true)]);
        fake.coordinator_after = Some(Duration::ZERO);
        fake.coordinator_after_commands = Some(2);
        fake.command_delay = Duration::from_millis(300);
        let mut plan = request(false);
        plan.pending_commands.push(plan.pending_commands[0].clone());
        let report = schedule(&plan, &fake, 60_000, &mut None).await.unwrap();
        assert_eq!(report["end_reason"], "coordinator_event");
        assert_eq!(report["pending_results"].as_array().unwrap().len(), 1);
        assert_eq!(report["pending_results"][0]["success"], true);
        assert_eq!(report["command_interrupted"], true);
    }
    #[tokio::test]
    async fn urgent_message_interrupts_polling_instead_of_waiting_for_its_command() {
        let mut fake = Fake::new(&[Ok(true)]);
        fake.urgent_after = Some(Duration::from_millis(1200));
        fake.command_delay = Duration::from_secs(30);
        let report = tokio::time::timeout(
            Duration::from_secs(4),
            schedule(&request(true), &fake, 60_000, &mut None),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(report["end_reason"], "urgent_message");
        assert_eq!(report["poll_interrupted"], true);
        assert_eq!(*fake.commands.lock().unwrap(), ["example-poll"]);
    }
    fn request(polling: bool) -> Request {
        serde_json::from_value(json!({"reason":"Waiting for example results","duration_seconds":if polling {60} else {1},"polling":if polling {json!({"command":{"command":"example-poll"},"interval_seconds":1})}else{Value::Null},"pending_commands":[{"command":"example-follow-up"},{"command":"example-final"}]})).unwrap()
    }
    #[tokio::test]
    async fn polling_continues_on_nonzero_then_wakes_early_and_runs_pending_in_order() {
        let fake = Fake::new(&[Ok(false), Ok(true), Ok(true), Ok(true)]);
        let report = schedule(&request(true), &fake, 123_000, &mut None)
            .await
            .unwrap();
        assert_eq!(report["end_reason"], "poll_succeeded");
        assert_eq!(report["poll_count"], 2);
        assert!(report["elapsed_ms"].as_u64().unwrap() < 10_000);
        assert_eq!(
            *fake.commands.lock().unwrap(),
            [
                "example-poll",
                "example-poll",
                "example-follow-up",
                "example-final"
            ]
        );
        assert_eq!(
            *fake.phases.lock().unwrap(),
            ["waiting", "polling", "waiting", "polling", "pending"]
        );
    }
    #[tokio::test]
    async fn deadline_runs_pending_without_polling_at_or_after_the_deadline() {
        let fake = Fake::new(&[Ok(true), Ok(true)]);
        let mut plan = request(true);
        plan.duration_seconds = 1;
        let report = schedule(&plan, &fake, 1000, &mut None).await.unwrap();
        assert_eq!(report["end_reason"], "duration_elapsed");
        assert_eq!(report["poll_count"], 0);
        assert_eq!(
            *fake.commands.lock().unwrap(),
            ["example-follow-up", "example-final"]
        );
    }
    #[tokio::test]
    async fn stop_skips_all_commands_and_returns_promptly() {
        let fake = Fake::new(&[]);
        let (sender, receiver) = watch::channel(false);
        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            sender.send_replace(true);
        });
        let result = schedule(&request(true), &fake, 123_000, &mut Some(receiver))
            .await
            .unwrap_err();
        task.await.unwrap();
        assert!(result.is_error);
        assert!(fake.commands.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn review_denial_and_process_failure_skip_pending_commands() {
        for reply in [
            Err("Review denied this synthetic command"),
            Err("Synthetic process timed out"),
        ] {
            let fake = Fake::new(&[reply]);
            let result = schedule(&request(true), &fake, 123_000, &mut None)
                .await
                .unwrap_err();
            assert!(result.is_error);
            assert_eq!(*fake.commands.lock().unwrap(), ["example-poll"]);
        }
    }
    #[tokio::test]
    async fn pending_failure_skips_later_commands() {
        let fake = Fake::new(&[Ok(false)]);
        assert!(
            schedule(&request(false), &fake, 1000, &mut None)
                .await
                .unwrap_err()
                .is_error
        );
        assert_eq!(*fake.commands.lock().unwrap(), ["example-follow-up"]);
    }
    #[tokio::test]
    async fn a_later_review_failure_retains_completed_command_results() {
        let fake = Fake::new(&[Ok(true), Err("Synthetic later review denial")]);
        let result = schedule(&request(false), &fake, 1000, &mut None)
            .await
            .unwrap_err();
        let report: Value = serde_json::from_str(&result.output).unwrap();
        assert_eq!(report["pending_results"].as_array().unwrap().len(), 1);
        assert_eq!(report["pending_results"][0]["success"], true);
        assert_eq!(report["error"], "Synthetic later review denial");
    }
    #[test]
    fn command_results_are_bounded_without_splitting_utf8() {
        let output = CommandOutput {
            success: true,
            exit_code: Some(0),
            status: "example exit".into(),
            stdout: "é".repeat(70_000),
            stderr: String::new(),
        };
        let record = command_record(&output);
        assert!(record["output"].as_str().unwrap().len() <= 65_536);
        assert_eq!(record["truncated"], true);
    }
}
