use crate::{now, transport::LiveState};
use anyhow::{Context, Result, ensure};
use beale_contracts::runner::*;
use serde_json::Value;
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, sync::watch};

pub async fn execute(
    task: &GuestTask,
    workspace: &Path,
    private: &Path,
    assignment: &Assignment,
    state: watch::Receiver<LiveState>,
) -> ExecutionOutcome {
    if !state.borrow().leased(assignment, now())
        || state.borrow().control(assignment) != Control::Continue
    {
        return ExecutionOutcome::Interrupted {
            output: "Execution was not dispatched: connection, lease or control changed.".into(),
        };
    }
    if let GuestTask::VerificationBatch {
        command: script,
        timeout_seconds,
    } = task
    {
        let mut runs = Vec::with_capacity(usize::from(beale_contracts::findings::VERIFY_RUNS));
        for _ in 0..beale_contracts::findings::VERIFY_RUNS {
            let args = serde_json::json!({"command":script,"timeout_seconds":timeout_seconds});
            let shell = if cfg!(windows) {
                "powershell"
            } else {
                beale_tools::preferred_unix_shell().unwrap_or("sh")
            };
            match command(shell, &args, workspace, assignment, state.clone()).await {
                Ok(ExecutionOutcome::Process { result }) => runs.push(result),
                Ok(other) => return other,
                Err(error) => {
                    return ExecutionOutcome::Completed {
                        output: format!("Guest verification failed: {error}"),
                        is_error: true,
                        exit_code: None,
                    };
                }
            }
        }
        return ExecutionOutcome::VerificationBatch { runs };
    }
    if let GuestTask::RunbookDocument { document } = task {
        return runbook(document, workspace, assignment, state).await;
    }
    let GuestTask::Tool { call } = task else {
        return ExecutionOutcome::Completed {
            output: "Guest task capability is unavailable.".into(),
            is_error: true,
            exit_code: None,
        };
    };
    let result = async {
        let args: Value = serde_json::from_str(&call.arguments)?;
        ensure!(args.is_object(), "invalid base tool arguments");
        if matches!(
            call.name.as_str(),
            "bash" | "sh" | "zsh" | "powershell" | "shell"
        ) {
            ensure!(
                args.get("machine").is_none(),
                "guest-local execution cannot route to another machine"
            );
            let shell = if call.name == "shell" {
                args.get("shell")
                    .and_then(Value::as_str)
                    .context("shell is required")?
            } else {
                call.name.as_str()
            };
            if call.name == "shell" {
                let offered = assignment
                    .tools
                    .iter()
                    .find(|tool| tool.name == "shell")
                    .and_then(|tool| {
                        tool.definition["parameters"]["properties"]["shell"]["enum"].as_array()
                    })
                    .is_some_and(|names| names.iter().any(|name| name.as_str() == Some(shell)));
                ensure!(offered, "shell is unavailable in this guest");
            }
            return command(shell, &args, workspace, assignment, state).await;
        }
        ensure!(
            matches!(call.name.as_str(), "read" | "write" | "edit"),
            "unsupported guest base tool"
        );
        // File effects are awaited even after disconnect; cancelling a Tokio
        // filesystem future would not cancel its blocking OS write.
        let result = beale_tools::execute(&call.name, &args, workspace, private).await?;
        Ok(ExecutionOutcome::Completed {
            output: result.output,
            is_error: result.is_error,
            exit_code: None,
        })
    }
    .await;
    result.unwrap_or_else(|error: anyhow::Error| ExecutionOutcome::Completed {
        output: format!("Guest tool failed: {error}"),
        is_error: true,
        exit_code: None,
    })
}

async fn runbook(
    document: &beale_contracts::runbooks::Document,
    workspace: &Path,
    assignment: &Assignment,
    state: watch::Receiver<LiveState>,
) -> ExecutionOutcome {
    let run = async {
        let mut cells = Vec::new();
        let mut output = String::new();
        for (index, cell) in document.cells.iter().enumerate() {
            if !matches!(cell, beale_contracts::runbooks::Cell::Code { .. }) {
                continue;
            }
            let value =
                match beale_runbook_execution::run_selected_cell(document, cell.id(), workspace)
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        let message = format!("Runbook execution error: {error}");
                        cells.push(RunbookCellOutcome {
                            cell_id: cell.id().to_owned(),
                            cell_number: u32::try_from(index + 1).unwrap_or(0),
                            success: false,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: message.chars().take(512).collect(),
                        });
                        if output.len().saturating_add(message.len()) <= 64_000 {
                            output.push_str(&message);
                        } else {
                            output = "Runbook execution error: output limit".into();
                        }
                        return ExecutionOutcome::RunbookDocument {
                            cells,
                            output,
                            success: false,
                        };
                    }
                };
            let success = value.success;
            let mut stdout = value.stdout;
            let mut stderr = value.stderr;
            truncate(&mut stdout, 20_000);
            truncate(&mut stderr, 20_000 - stdout.len());
            cells.push(RunbookCellOutcome {
                cell_id: cell.id().to_owned(),
                cell_number: u32::try_from(index + 1).unwrap_or(0),
                success,
                exit_code: value.exit_code,
                stdout,
                stderr,
            });
            if output.len().saturating_add(value.output.len()) > 64_000 {
                return ExecutionOutcome::RunbookDocument {
                    cells,
                    output: "Runbook output is too large".into(),
                    success: false,
                };
            }
            output.push_str(&value.output);
            if !success {
                return ExecutionOutcome::RunbookDocument {
                    cells,
                    output,
                    success: false,
                };
            }
        }
        if cells.is_empty() {
            output = "No executable code cells.".into();
        }
        ExecutionOutcome::RunbookDocument {
            cells,
            output,
            success: true,
        }
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(300), run) =>
            result.unwrap_or_else(|_| ExecutionOutcome::Interrupted {output:"Runbook timed out.".into()}),
        _ = cancelled(state, assignment) =>
            ExecutionOutcome::Interrupted {output:"Runbook stopped before completion.".into()},
    }
}

async fn cancelled(mut state: watch::Receiver<LiveState>, assignment: &Assignment) {
    loop {
        if !state.borrow().leased(assignment, now())
            || state.borrow().control(assignment) != Control::Continue
        {
            return;
        }
        tokio::select! {
            changed=state.changed()=> {if changed.is_err(){return;}},
            _=tokio::time::sleep(Duration::from_millis(100))=>{},
        }
    }
}

async fn command(
    shell: &str,
    args: &Value,
    workspace: &Path,
    assignment: &Assignment,
    state: watch::Receiver<LiveState>,
) -> Result<ExecutionOutcome> {
    let script = args["command"].as_str().context("command is required")?;
    ensure!(
        !script.trim().is_empty() && script.len() <= beale_tools::MAX_COMMAND_BYTES,
        "invalid command"
    );
    let seconds = args
        .get("timeout_seconds")
        .map_or(Ok(beale_tools::DEFAULT_COMMAND_TIMEOUT_SECONDS), |v| {
            v.as_u64().context("invalid timeout_seconds")
        })?;
    ensure!(
        (1..=beale_tools::MAX_COMMAND_TIMEOUT_SECONDS).contains(&seconds),
        "invalid timeout_seconds"
    );
    let mut process = beale_tools::shell_process(shell, script)?;
    process
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    beale_tools::process::add_workspace_tool_path(&mut process, workspace)?;
    let started = Instant::now();
    let (mut child, tree) = match beale_tools::process::ProcessTree::spawn_guest(process) {
        Ok(value) => value,
        Err(_) => {
            return Ok(ExecutionOutcome::Process {
                result: ProcessResult {
                    stdout: String::new(),
                    stderr: "Guest process could not be started.".into(),
                    exit_code: None,
                    duration_ms: 0,
                    termination: Termination::FailedToStart,
                },
            });
        }
    };
    // Once spawned, an I/O or wait failure cannot establish the command's
    // outcome. Keep it unresolved even though dropping the guards cancels it.
    let outcome: Result<ExecutionOutcome> = async {
    let mut stdout = child.stdout.take().context("stdout unavailable")?;
    let mut stderr = child.stderr.take().context("stderr unavailable")?;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut out_done = false;
    let mut err_done = false;
    let mut out_buffer = [0u8; 8192];
    let mut err_buffer = [0u8; 8192];
    let deadline = tokio::time::sleep(Duration::from_secs(seconds));
    tokio::pin!(deadline);
    let cancel = cancelled(state, assignment);
    tokio::pin!(cancel);
    let mut exit = None;
    let mut termination = loop {
        tokio::select! {
            biased;
            _=&mut cancel=>break Termination::Cancelled,
            _=&mut deadline=>break Termination::TimedOut,
            status=child.wait(), if exit.is_none()=>{
                exit=Some(status?);
                // Descendants may keep inherited pipes open; kill the tree
                // immediately when the command's root exits, then drain pipes.
                break if exit.as_ref().is_some_and(|status|status.code().is_some()){Termination::Exited}else{Termination::Signaled};
            },
            count=stdout.read(&mut out_buffer),if !out_done=>{let count=count?;out_done=count==0;out.extend_from_slice(&out_buffer[..count]);},
            count=stderr.read(&mut err_buffer),if !err_done=>{let count=count?;err_done=count==0;err.extend_from_slice(&err_buffer[..count]);},
        }
        if out.len() + err.len() > beale_tools::MAX_RESULT_BYTES {
            break Termination::OutputLimit;
        }
    };
    drop(tree);
    if exit.is_none() {
        let _ = child.start_kill();
        exit = tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .ok()
            .transpose()?;
    }
    if exit.is_none() {
        return Ok(ExecutionOutcome::Indeterminate);
    }
    // Drain already-produced output after tree termination, with hard bounds.
    let remaining = beale_tools::MAX_RESULT_BYTES.saturating_sub(out.len() + err.len());
    let drain = async {
        let mut tail = Vec::new();
        stdout
            .take(remaining as u64 + 1)
            .read_to_end(&mut tail)
            .await?;
        out.extend(tail);
        let remaining = beale_tools::MAX_RESULT_BYTES.saturating_sub(out.len() + err.len());
        let mut tail = Vec::new();
        stderr
            .take(remaining as u64 + 1)
            .read_to_end(&mut tail)
            .await?;
        err.extend(tail);
        Ok::<_, std::io::Error>(())
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), drain).await;
    let clipped = out.len() + err.len() > beale_tools::MAX_RESULT_BYTES;
    out.truncate(beale_tools::MAX_RESULT_BYTES);
    err.truncate(beale_tools::MAX_RESULT_BYTES.saturating_sub(out.len()));
    // UTF-8 replacement can expand invalid bytes; bound the encoded result too.
    let mut stdout = String::from_utf8_lossy(&out).into_owned();
    let mut stderr = String::from_utf8_lossy(&err).into_owned();
    if (clipped || stdout.len() + stderr.len() > beale_tools::MAX_RESULT_BYTES)
        && matches!(termination, Termination::Exited | Termination::Signaled)
    {
        termination = Termination::OutputLimit;
    }
    truncate(&mut stdout, beale_tools::MAX_RESULT_BYTES);
    truncate(
        &mut stderr,
        beale_tools::MAX_RESULT_BYTES.saturating_sub(stdout.len()),
    );
    Ok(ExecutionOutcome::Process {
        result: ProcessResult {
            stdout,
            stderr,
            exit_code: exit.and_then(|s| s.code()),
            duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            termination,
        },
    })
    }.await;
    Ok(outcome.unwrap_or(ExecutionOutcome::Indeterminate))
}
fn truncate(value: &mut String, limit: usize) {
    if value.len() > limit {
        let mut end = limit;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        value.truncate(end);
    }
}
