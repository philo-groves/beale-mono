use anyhow::{Context, Result, ensure};
use beale_contracts::runner::*;
use beale_guest_runner::{engine, hello, journal::Journal, probe, transport};
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    bootstrap: Bootstrap,
    environment: Environment,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 3 && args[0] == "--check-image" {
        use beale_contracts::runner_package::{InspectedImage, Package};
        let manifest_path = PathBuf::from(&args[1]);
        let inspection_path = PathBuf::from(&args[2]);
        ensure!(
            std::fs::metadata(&manifest_path)?.len() <= 65_536
                && std::fs::metadata(&inspection_path)?.len() <= 4 * 1024 * 1024,
            "preflight document exceeds limit"
        );
        let package: Package = serde_json::from_slice(&std::fs::read(manifest_path)?)?;
        let image =
            InspectedImage::decode(&std::fs::read(inspection_path)?).map_err(anyhow::Error::msg)?;
        package
            .check_image(&image.platform, &probe())
            .map_err(anyhow::Error::msg)?;
        ensure!(
            package.target == env!("BEALE_GUEST_TARGET"),
            "package target does not match this executable"
        );
        let executable = std::env::current_exe()?;
        ensure!(
            std::fs::metadata(&executable)?.len() == package.size,
            "guest binary size mismatch"
        );
        ensure!(
            beale_guest_runner::journal::hash(&std::fs::read(executable)?) == package.sha256,
            "guest binary digest mismatch"
        );
        println!(
            "{}",
            serde_json::json!({"compatible":true,"image_id":image.image_id,"target":package.target,"protocol":VERSION})
        );
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--probe" {
        println!("{}", serde_json::to_string(&probe())?);
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--build-info" {
        println!(
            "{}",
            serde_json::json!({"runner_version":env!("CARGO_PKG_VERSION"),"protocol":VERSION,"launch_protocol":beale_contracts::runner_package::LAUNCH_PROTOCOL,"target":env!("BEALE_GUEST_TARGET")})
        );
        return Ok(());
    }
    ensure!(
        (args.len() == 2 || (args.len() == 4 && args[2] == "--launch-file"))
            && args[0] == "--state-dir",
        "usage: beale-guest-runner --state-dir <guest-local-directory> [--launch-file <bootstrap-file>] | --probe | --build-info"
    );
    let root = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&root)?;
    beale_guest_runner::files::regular_directory(&root)?;
    let launch_file = if args.len() == 4 {
        let path = PathBuf::from(&args[3]);
        ensure!(
            std::fs::metadata(&path)?.len() <= 65_536,
            "launch configuration exceeds limit"
        );
        let data = std::fs::read_to_string(&path)?;
        std::fs::remove_file(path)?;
        ensure!(
            data.len() <= 65_536 && data.ends_with('\n'),
            "bounded launch configuration line required"
        );
        Some(serde_json::from_str::<Launch>(&data).context("invalid launch configuration")?)
    } else {
        None
    };
    let journal = Journal::open_with_instance(
        &root.join("private"),
        launch_file
            .as_ref()
            .and_then(|launch| launch.bootstrap.replacement_instance.as_deref()),
    )?;
    // The launcher uses this fresh process identity for replace_process before
    // supplying the new bootstrap. Reconnect credentials live only in memory.
    println!(
        "{}",
        serde_json::json!({"kind":"ready","protocol":VERSION,"runner_version":env!("CARGO_PKG_VERSION"),"instance_id":journal.instance(),"previous_instance_id":journal.previous_instance()})
    );
    let launch = if let Some(launch) = launch_file {
        launch
    } else {
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin().take(65_537));
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        ensure!(
            line.len() <= 65_536 && line.ends_with('\n'),
            "bounded launch configuration line required on stdin"
        );
        serde_json::from_str(&line).context("invalid launch configuration")?
    };
    let hello = hello(journal.instance().into(), launch.environment)?;
    let (client, mut assignments, mut connection) =
        transport::start(launch.bootstrap, hello, journal.clone());
    let mut jobs: BTreeMap<String, tokio::task::JoinHandle<Result<()>>> = BTreeMap::new();
    loop {
        tokio::select! {
            result=&mut connection=> {
                // Closing the state channel cancels active process trees. Let
                // executors persist their interrupted results before shutdown.
                for (_,job) in jobs {let _=job.await;}
                return result.context("guest transport task failed")?;
            }
            _=shutdown_signal()=> {
                connection.abort();let _=connection.await;
                for (_,job) in jobs {let _=job.await;}
                return Ok(());
            }
            next=assignments.recv()=> {
                let Some(assignment)=next else {continue;};
                jobs.retain(|_,job|!job.is_finished());
                let id=assignment.lease.assignment_id.clone();
                if let Some(previous)=jobs.remove(&id) {let _=previous.await;}
                let client=client.clone();let journal=journal.clone();
                jobs.insert(id,tokio::spawn(async move {
                    let result=engine::run(client,journal,assignment).await;
                    if result.is_err() {eprintln!("Guest assignment paused or unresolved; host reconciliation may be required.");}
                    result
                }));
            }
        }
    }
}

async fn shutdown_signal() -> Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {_=terminate.recv()=>{},result=tokio::signal::ctrl_c()=>{result?;}}
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    Ok(())
}
