//! Per-agent Tart clones on macOS. Tart Guest Agent executes commands inside clones.

use anyhow::{Context, Result, ensure};
use beale_storage::{HostDatabase, rusqlite::OptionalExtension};
use beale_tools::{CommandOutput, process::contained_command};
use std::{process::Stdio, sync::OnceLock};

static CLONE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_millis()).ok())
        .unwrap_or(0)
}

fn clone_key(source: &str, session: &str, agent: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for part in [source, session, agent] {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    format!("{:x}", digest.finalize())
}

async fn tart(args: &[&str], workspace: &std::path::Path, timeout: u64) -> Result<CommandOutput> {
    let mut command = contained_command("tart");
    command.args(args);
    beale_tools::run_contained_process(command, workspace, timeout)
        .await
        .map_err(|_| anyhow::anyhow!("Tart operation unavailable"))
}

async fn start_clone(name: &str) -> Result<()> {
    let mut start = tokio::process::Command::new("tart");
    start
        .args(["run", name, "--no-graphics", "--no-audio", "--no-clipboard"])
        .env_clear()
        .envs(beale_tools::process::tool_environment())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    start
        .spawn()
        .map_err(|_| anyhow::anyhow!("Tart clone could not start"))?;
    for _ in 0..30 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if crate::virtual_machines::tart_running(name).await {
            return Ok(());
        }
    }
    anyhow::bail!("Tart clone did not start; inspect retained host state")
}

async fn ready_clone(
    db: &HostDatabase,
    source: &str,
    session: &str,
    agent: &str,
    workspace: &std::path::Path,
) -> Result<String> {
    let _guard = CLONE_LOCK.get_or_init(Default::default).lock().await;
    let key = clone_key(source, session, agent);
    let existing: Option<(String, String)> = db.with_connection(|connection| {
        connection
            .query_row(
                "SELECT state, clone_name FROM fleet_vm_clones WHERE clone_key=?1",
                [&key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    })?;
    if let Some((state, name)) = existing {
        ensure!(state == "ready", "Tart clone requires host recovery");
        ensure!(
            crate::virtual_machines::valid_tart_name(&name),
            "invalid managed Tart clone"
        );
        if !crate::virtual_machines::tart_running(&name).await {
            start_clone(&name).await?;
        }
        return Ok(name);
    }
    let name = source
        .strip_prefix("tart:")
        .context("invalid Tart source")?;
    ensure!(
        crate::virtual_machines::valid_tart_name(name),
        "invalid Tart source"
    );
    let clone_name = format!("beale-{}", uuid::Uuid::new_v4());
    db.with_connection(|connection| {
        connection.execute(
            "INSERT INTO fleet_vm_clones(clone_key,source_vm_id,session_id,agent_id,clone_name,clone_vm_id,last_used_ms,state) VALUES(?1,?2,?3,?4,?5,NULL,?6,'preparing')",
            beale_storage::rusqlite::params![key, source, session, agent, clone_name, now_ms()],
        )?;
        Ok(())
    })?;
    let output = tart(&["clone", name, &clone_name], workspace, 600).await?;
    ensure!(
        output.success,
        "Tart clone failed; inspect retained host state"
    );

    start_clone(&clone_name).await?;
    db.with_connection(|connection| {
        connection.execute(
            "UPDATE fleet_vm_clones SET clone_vm_id=?2,state='ready',last_used_ms=?3 WHERE clone_key=?1 AND state='preparing'",
            beale_storage::rusqlite::params![key, clone_name, now_ms()],
        )?;
        Ok(())
    })?;
    Ok(clone_name)
}

pub(crate) async fn run_command(
    db: &HostDatabase,
    source: &str,
    session: &str,
    agent: &str,
    command: &str,
    workspace: &std::path::Path,
    timeout: u64,
    scaled: bool,
) -> Result<CommandOutput> {
    let name = if scaled {
        ready_clone(db, source, session, agent, workspace)
            .await
            .map_err(|_| {
                anyhow::anyhow!("Tart clone unavailable; inspect app-server retained state")
            })?
    } else {
        let name = source
            .strip_prefix("tart:")
            .context("invalid Tart machine")?;
        ensure!(
            crate::virtual_machines::valid_tart_name(name),
            "invalid Tart machine"
        );
        name.to_owned()
    };
    if scaled {
        db.with_connection(|connection| {
            connection.execute(
                "UPDATE fleet_vm_clones SET last_used_ms=?2 WHERE clone_key=?1 AND state='ready'",
                beale_storage::rusqlite::params![clone_key(source, session, agent), now_ms()],
            )?;
            Ok(())
        })
        .map_err(|_| anyhow::anyhow!("Tart clone unavailable"))?;
    }
    let result = tart(
        &["exec", &name, "/bin/bash", "-lc", command],
        workspace,
        timeout,
    )
    .await?;
    // Tart errors can contain machine-local paths and guest connection details.
    if result.exit_code.is_none() {
        anyhow::bail!("Tart guest execution unavailable");
    }
    Ok(result)
}

async fn cleanup_stale(db: &HostDatabase) -> Result<()> {
    let threshold = now_ms().saturating_sub(24 * 60 * 60 * 1000);
    let rows: Vec<(String, String)> = db.with_connection(|connection| {
        let mut query = connection.prepare("SELECT clone_key,clone_name FROM fleet_vm_clones WHERE source_vm_id LIKE 'tart:%' AND (last_used_ms<?1 OR state='cleanup_pending')")?;
        let rows = query.query_map([threshold], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<beale_storage::rusqlite::Result<Vec<_>>>().map_err(Into::into)
    })?;
    for (key, name) in rows {
        if !crate::virtual_machines::managed_tart_clone_name(&name) {
            continue;
        }
        db.with_connection(|connection| {
            connection.execute(
                "UPDATE fleet_vm_clones SET state='cleanup_pending' WHERE clone_key=?1",
                [&key],
            )?;
            Ok(())
        })?;
        let root = beale_providers::CredentialStore::new()?
            .root()
            .to_path_buf();
        let _ = tart(&["stop", &name, "--timeout", "30"], &root, 40).await;
        if !tart(&["delete", &name], &root, 120)
            .await
            .is_ok_and(|result| result.success)
        {
            continue;
        }
        db.with_connection(|connection| {
            connection.execute(
                "DELETE FROM fleet_vm_clones WHERE clone_key=?1 AND state='cleanup_pending'",
                [&key],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

pub fn start_maintenance(db: HostDatabase) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Err(error) = cleanup_stale(&db).await {
                beale_host_log::error!("Tart clone cleanup remains pending: {error:#}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        }
    })
}
