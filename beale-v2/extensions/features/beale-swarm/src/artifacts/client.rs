use super::*;
use beale_contracts::swarm::{Run, artifacts::client as wire};
use beale_storage::rusqlite::Connection;

/// A delegated agent belongs to its nearest ancestor's task attempt, unless it
/// has its own queued task. This also resolves publications made before the
/// task relationship was recorded directly in artifact provenance.
pub(super) fn task_owner(
    db: &Connection,
    run_id: &str,
    agent_id: &str,
) -> Result<Option<(String, String)>> {
    let document: String = db.query_row(
        "SELECT document FROM swarm_runs WHERE id=?1",
        [run_id],
        |r| r.get(0),
    )?;
    let run: Run = serde_json::from_str(&document)?;
    let mut cursor = Some(agent_id);
    for _ in 0..run.agents.len() {
        let Some(id) = cursor else {
            return Ok(None);
        };
        let agent = run.agent(id).context("artifact producer missing")?;
        let attempt=db.query_row("SELECT task_id,id FROM swarm_task_attempts WHERE run_id=?1 AND agent_id=?2 AND assignment_id=?3",params![run_id,id,agent.assignment_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
        if attempt.is_some() {
            return Ok(attempt);
        }
        cursor = agent.parent_id.as_deref();
    }
    ensure!(cursor.is_none(), "invalid artifact lineage");
    Ok(None)
}
/// Whether `published` is the agent's current assignment or an earlier work
/// segment of the same agent. A continued worker receives a new assignment,
/// while artifacts keep the assignment that published them.
fn produced_by(
    db: &Connection,
    run_id: &str,
    agent_id: &str,
    current: &str,
    published: &str,
) -> Result<bool> {
    let mut cursor = current.to_owned();
    for _ in 0..beale_contracts::swarm::MAX_AGENTS {
        if cursor == published {
            return Ok(true);
        }
        let previous: Option<String> = db
            .query_row(
                "SELECT source_assignment_id FROM swarm_task_continuations
                 WHERE next_assignment_id=?1 AND run_id=?2 AND agent_id=?3",
                params![cursor, run_id, agent_id],
                |r| r.get(0),
            )
            .optional()?;
        match previous {
            Some(previous) => cursor = previous,
            None => return Ok(false),
        }
    }
    Ok(false)
}
fn item(
    db: &Connection,
    workspace: &str,
    task: &str,
    mut artifact: Artifact,
    transfer: &str,
) -> Result<Option<wire::Item>> {
    let Some((owner, attempt)) = task_owner(
        db,
        &artifact.provenance.run_id,
        &artifact.provenance.agent_id,
    )?
    else {
        return Ok(None);
    };
    if owner != task {
        return Ok(None);
    }
    artifact.provenance.task_id = Some(owner);
    artifact.provenance.attempt_id = Some(attempt);
    let document: String = db.query_row(
        "SELECT document FROM swarm_artifact_entries WHERE transfer_id=?1 AND ordinal=0",
        [transfer],
        |r| r.get(0),
    )?;
    let root: Entry = serde_json::from_str(&document)?;
    let run: String = db.query_row(
        "SELECT document FROM swarm_runs WHERE id=?1",
        [&artifact.provenance.run_id],
        |r| r.get(0),
    )?;
    let run: Run = serde_json::from_str(&run)?;
    let agent = run
        .agent(&artifact.provenance.agent_id)
        .context("artifact producer missing")?;
    ensure!(
        artifact.provenance.workspace_id == workspace
            && run.workspace_id == workspace
            && produced_by(
                db,
                &run.id,
                &agent.id,
                &agent.assignment_id,
                &artifact.provenance.assignment_id
            )?,
        "artifact provenance mismatch"
    );
    let name = artifact
        .source_path
        .rsplit('/')
        .next()
        .filter(|n| beale_contracts::runner::workspace_path(n))
        .unwrap_or("artifact")
        .to_owned();
    let value = wire::Item {
        artifact,
        directory: root.directory,
        file_name: name,
        agent_label: agent.role.clone(),
    };
    value
        .validate(workspace, task)
        .map_err(anyhow::Error::msg)?;
    Ok(Some(value))
}
impl Store {
    pub fn task_artifacts(&self, q: &wire::List) -> Result<wire::Listed> {
        q.validate().map_err(anyhow::Error::msg)?;
        self.db.with_connection(|db| {
            let mut statement=db.prepare("SELECT c.document,c.transfer_id FROM swarm_artifact_catalog c WHERE c.workspace_id=?1 AND c.id>?2 AND json_extract(c.document,'$.provenance.run_id') IN (SELECT run_id FROM swarm_task_attempts WHERE workspace_id=?1 AND task_id=?3) ORDER BY c.id")?;
            let mut rows=statement.query(params![q.workspace_id,q.after,q.task_id])?;let mut items=Vec::new();
            while let Some(row)=rows.next()? {
                let document:String=row.get(0)?;let transfer:String=row.get(1)?;
                if let Some(value)=item(db,&q.workspace_id,&q.task_id,serde_json::from_str(&document)?,&transfer)?{items.push(value);}
                if items.len()>wire::LIMIT{break;}
            }
            let more=items.len()>wire::LIMIT;items.truncate(wire::LIMIT);
            let next=if more{items.last().map(|i|i.artifact.id.clone())}else{None};
            let response=wire::Listed{version:wire::VERSION,workspace_id:q.workspace_id.clone(),task_id:q.task_id.clone(),items,next};response.validate(q).map_err(anyhow::Error::msg)?;Ok(response)
        })
    }
    fn selected(&self, q: &wire::Selection) -> Result<String> {
        q.validate().map_err(anyhow::Error::msg)?;
        self.db.with_connection(|db| {
            let (document,transfer):(String,String)=db.query_row("SELECT document,transfer_id FROM swarm_artifact_catalog WHERE workspace_id=?1 AND id=?2",params![q.workspace_id,q.artifact_id],|r|Ok((r.get(0)?,r.get(1)?)))?;
            ensure!(item(db,&q.workspace_id,&q.task_id,serde_json::from_str(&document)?,&transfer)?.is_some(),"artifact does not belong to task");Ok(transfer)
        })
    }
    pub fn task_manifest(&self, q: &wire::Manifest) -> Result<wire::ManifestPage> {
        q.validate().map_err(anyhow::Error::msg)?;
        let transfer = self.selected(&q.selection)?;
        let entries = self.entries(&transfer)?;
        ensure!(
            valid_manifest(&entries) && (q.offset as usize) < entries.len(),
            "invalid artifact manifest"
        );
        let end = (q.offset as usize + PAGE_SIZE).min(entries.len());
        Ok(wire::ManifestPage {
            selection: q.selection.clone(),
            offset: q.offset,
            entries: entries[q.offset as usize..end].to_vec(),
            next: (end < entries.len()).then_some(end as u32),
        })
    }
    pub fn task_bytes(&self, q: &wire::Read) -> Result<Vec<u8>> {
        q.validate().map_err(anyhow::Error::msg)?;
        let transfer = self.selected(&q.selection)?;
        let entry: Entry = self.db.with_connection(|db| {
            let doc: String = db.query_row(
                "SELECT document FROM swarm_artifact_entries WHERE transfer_id=?1 AND ordinal=?2",
                params![transfer, q.index],
                |r| r.get(0),
            )?;
            Ok(serde_json::from_str(&doc)?)
        })?;
        ensure!(
            !entry.directory
                && q.offset
                    .checked_add(q.length as u64)
                    .is_some_and(|end| end <= entry.size),
            "invalid artifact range"
        );
        io::read(
            &io::data(&self.spool(&transfer)?, q.index as usize),
            q.offset,
            q.length as usize,
        )
    }
}
