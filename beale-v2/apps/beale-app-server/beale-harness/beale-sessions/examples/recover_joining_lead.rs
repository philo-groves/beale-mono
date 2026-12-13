//! Narrow maintenance helper for hosts that cannot yet be restarted.
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm::{AgentStatus, Run};
use beale_storage::HostDatabase;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 2 || (args.len() == 3 && args[2] == "--watch"),
        "Usage: recover_joining_lead <host-state-directory> <run-id> [--watch]"
    );
    let root = std::path::Path::new(&args[0]);
    ensure!(
        root.join("state.sqlite").is_file(),
        "existing host database required"
    );
    let db = HostDatabase::open(root)?;
    loop {
        let recovered = beale_sessions::swarm::recover_joining_lead(&db, &args[1])?;
        if recovered {
            println!("Recovered the lead; descendant assignments were preserved.");
        }
        if args.len() == 2 {
            break;
        }
        let (run, stopping) = db.with_connection(|db| {
            let document: String = db.query_row(
                "SELECT document FROM swarm_runs WHERE id=?1",
                [&args[1]],
                |row| row.get(0),
            )?;
            let run: Run = serde_json::from_str(&document)?;
            let stopping: bool = db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM session_recovery
                WHERE session_key=?1 AND stopped=0 AND done=0)",
                [&run.session_id],
                |row| row.get(0),
            )?;
            Ok((run, stopping))
        })?;
        let lead = run.agent(&run.root_agent_id).context("missing lead")?;
        if stopping
            || run.finished()
            || lead.cancel_requested
            || (!recovered && lead.status == AgentStatus::Joining)
        {
            println!("Recovery monitor stopped: the lead is no longer eligible for continuation.");
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Ok(())
}
