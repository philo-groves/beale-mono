use super::*;
use beale_contracts::swarm::research_progress::ResearchProgress;
#[cfg(feature = "findings")]
use beale_storage::rusqlite::params;

impl Service {
    pub(crate) fn research_progress(&self, run: &Run) -> Result<Option<ResearchProgress>> {
        #[cfg(not(feature = "findings"))]
        {
            let _ = run;
            Ok(None)
        }
        #[cfg(feature = "findings")]
        {
            if !crate::features::applies(&self.db, beale_findings::FEATURE_ID, &run.workspace_id)? {
                return Ok(None);
            }
            self.db.with_connection(|db| {
                let installed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='finding_revisions')", [], |r| r.get(0))?;
                if !installed { return Ok(None); }
                let (created, updated): (i64,i64) = db.query_row(
                    "SELECT count(DISTINCT CASE WHEN number=1 THEN id END),count(DISTINCT CASE WHEN number>1 THEN id END) FROM finding_revisions WHERE workspace_id=?1 AND session_id=?2",
                    params![run.workspace_id,run.session_id], |r| Ok((r.get(0)?,r.get(1)?)))?;
                let completed = run.agents.iter().filter(|agent| agent.parent_id.is_some() && agent.status==AgentStatus::Completed).count() as u64;
                Ok(Some(ResearchProgress { candidates_created:u64::try_from(created)?,findings_updated:u64::try_from(updated)?,completed_assignments:completed,
                    disposition_check_required:completed>=3 && created==0 && updated==0 }))
            })
        }
    }
}
