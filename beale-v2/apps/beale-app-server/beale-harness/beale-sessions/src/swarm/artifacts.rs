//! Host lifecycle evidence for feature-owned artifact reclamation.
use super::*;
use beale_storage::rusqlite::{Connection, OptionalExtension, params};

fn abandoned(db: &Connection, assignment: &str, operation: &str) -> Result<bool> {
    let receipt:Option<(String,Option<String>)>=db.query_row(
        "SELECT state,response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=0 AND kind='call_tool'",
        params![assignment,operation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((state, Some(response))) = receipt
        && state == "committed"
        && matches!(serde_json::from_str::<Response>(&response)?,Response::ToolResult(result) if result.is_error)
    {
        return Ok(true);
    }
    let row: Option<(bool, String)> = db
        .query_row(
            "SELECT completed,document FROM runner_assignments WHERE id=?1",
            [assignment],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((true, document)) = row else {
        return Ok(false);
    };
    let assigned: Assignment = serde_json::from_str(&document)?;
    if !matches!(assigned.checkpoint.state.phase, Phase::Done { .. }) {
        return Ok(false);
    }
    // A requested stop, feature disable, removed workspace, expired lease or
    // missing runner is not a terminal observation. Unknown executions stay owned.
    let unresolved:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state!='committed')",[assignment],|r|r.get(0))?;
    if unresolved {
        return Ok(false);
    }
    let member:Option<(String,String)>=db.query_row("SELECT r.document,m.agent_id FROM swarm_members m JOIN swarm_runs r ON r.id=m.run_id WHERE m.assignment_id=?1",[assignment],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let Some((document, agent)) = member else {
        return Ok(false);
    };
    let run: Run = serde_json::from_str(&document)?;
    Ok(run.workspace_id == assigned.workspace_id
        && run.session_id == assigned.session_id
        && run
            .agent(&agent)
            .is_some_and(|agent| agent.assignment_id == assignment && agent.status.terminal()))
}

impl Service {
    pub(crate) async fn cleanup_artifacts(
        &self,
        after: Option<String>,
    ) -> Result<beale_swarm::artifacts::cleanup::CleanupBatch> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            beale_swarm::artifacts::Store::open(db)?.cleanup(after.as_deref(), abandoned)
        })
        .await?
    }
}
