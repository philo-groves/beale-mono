//! Durable bounded bulk edits and frozen coverage sets. Clients explicitly advance jobs.
use super::*;
use anyhow::{Context, Result, ensure};
use beale_contracts::{surfaces as wire, tool_error::ToolError};
use beale_storage::rusqlite::{OptionalExtension, TransactionBehavior, params};
use prost::Message;
use sha2::{Digest, Sha256};
use surface_db::{sql, unsigned};
const SCHEMA:&str="
CREATE TABLE surface_jobs(workspace_id TEXT NOT NULL,id TEXT NOT NULL,request BLOB NOT NULL,digest TEXT NOT NULL,status TEXT NOT NULL,completed INTEGER NOT NULL,error TEXT NOT NULL,PRIMARY KEY(workspace_id,id));
CREATE TABLE surface_worksets(workspace_id TEXT NOT NULL,id TEXT NOT NULL,map_revision INTEGER NOT NULL,PRIMARY KEY(workspace_id,id));
CREATE TABLE surface_workset_items(workspace_id TEXT NOT NULL,workset_id TEXT NOT NULL,surface_id TEXT NOT NULL,number INTEGER NOT NULL,revision INTEGER NOT NULL,completed INTEGER NOT NULL,PRIMARY KEY(workspace_id,workset_id,surface_id));
CREATE INDEX surface_workset_page ON surface_workset_items(workspace_id,workset_id,number);
";
pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("surface-jobs", &[SCHEMA])
}
impl WorkspaceStore {
    pub fn surface_job(&self, workspace: &str, command: wire::JobCommand) -> Result<wire::Job> {
        if command.action == "latest" {
            self.entry(workspace)
                .map_err(WorkspaceError::tool_boundary)?;
            ensure!(
                command.job_id.is_empty() && command.mutations.is_empty(),
                ToolError::invalid("latest job takes no payload")
            );
            let id=self.db.with_connection(|db|Ok(db.query_row("SELECT id FROM surface_jobs WHERE workspace_id=?1 AND status='ready' ORDER BY rowid DESC LIMIT 1",[workspace],|r|r.get::<_,String>(0)).optional()?))?;
            return id.map_or_else(
                || Ok(wire::Job::default()),
                |job_id| {
                    self.surface_job(
                        workspace,
                        wire::JobCommand {
                            job_id,
                            action: "status".into(),
                            ..Default::default()
                        },
                    )
                },
            );
        }
        ensure!(
            beale_contracts::valid_id(&command.job_id),
            ToolError::invalid("invalid surface job ID")
        );
        ensure!(
            ["create", "advance", "status", "cancel"].contains(&command.action.as_str()),
            ToolError::invalid("invalid job action")
        );
        ensure!(
            command.action == "create" || command.mutations.is_empty(),
            ToolError::invalid("only create accepts mutations")
        );
        let entry = self
            .entry(workspace)
            .map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        if command.action == "create" {
            ensure!(
                !command.mutations.is_empty()
                    && command.mutations.len() <= 10_000
                    && command.encoded_len() <= 8_000_000,
                ToolError::invalid("job exceeds bound")
            );
            let mut ids = HashSet::new();
            for mutation in &command.mutations {
                let input = mutation
                    .surface
                    .as_ref()
                    .context(ToolError::invalid("surface required"))?;
                ensure!(
                    surface_number(&input.id).is_some()
                        && mutation.expected_surface_revision > 0
                        && ids.insert(&input.id),
                    ToolError::invalid("bulk jobs require distinct existing records")
                );
            }
            for batch in command.mutations.chunks(wire::MAX_BATCH) {
                ensure!(
                    batch.iter().map(Message::encoded_len).sum::<usize>()
                        < wire::MAX_PAGE_BYTES - 1024,
                    ToolError::invalid("job batch exceeds byte bound")
                );
            }
            let bytes = command.encode_to_vec();
            let digest = format!("{:x}", Sha256::digest(&bytes));
            self.db.with_connection(|db| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let old: Option<String> = tx
                    .query_row(
                        "SELECT digest FROM surface_jobs WHERE workspace_id=?1 AND id=?2",
                        params![workspace, command.job_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(old) = old {
                    ensure!(
                        old == digest,
                        ToolError::conflict("job ID reused with changed content")
                    );
                } else {
                    tx.execute(
                        "INSERT INTO surface_jobs VALUES(?1,?2,?3,?4,'ready',0,'')",
                        params![workspace, command.job_id, bytes, digest],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })?;
        }
        let (request,status,completed,error)=self.db.with_connection(|db|{db.query_row("SELECT request,status,completed,error FROM surface_jobs WHERE workspace_id=?1 AND id=?2",params![workspace,command.job_id],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,String>(1)?,unsigned(r,2)?,r.get::<_,String>(3)?))).optional()?.context(ToolError::missing("surface job not found"))})?;
        let request = wire::JobCommand::decode(request.as_slice())?;
        let mut job = wire::Job {
            job_id: command.job_id,
            status,
            completed,
            total: request.mutations.len() as u64,
            error,
        };
        if command.action == "cancel" && job.status == "ready" {
            job.status = "cancelled".into();
        }
        if command.action == "advance" && job.status == "ready" {
            let batch = request
                .mutations
                .into_iter()
                .skip(usize::try_from(completed)?)
                .take(wire::MAX_BATCH)
                .collect::<Vec<_>>();
            let count = batch.len() as u64;
            let operation = format!(
                "{:x}",
                Sha256::digest(format!("bulk:{}:{completed}", job.job_id))
            );
            match self.mutate_surfaces(
                workspace,
                wire::Mutate {
                    operation_id: operation,
                    mutations: batch,
                },
                "operator",
            ) {
                Ok(_) => {
                    job.completed += count;
                    if job.completed == job.total {
                        job.status = "completed".into();
                    }
                }
                Err(error) => {
                    beale_host_log::error!("surface bulk batch failed: {error:#}");
                    job.status = "failed".into();
                    job.error="Batch failed; earlier batches remain committed. Refresh affected records and submit a new job.".into();
                }
            }
        }
        if matches!(command.action.as_str(), "advance" | "cancel") {
            self.db.with_connection(|db|{db.execute("UPDATE surface_jobs SET completed=max(completed,?3),status=CASE WHEN status='cancelled' THEN status ELSE ?4 END,error=?5 WHERE workspace_id=?1 AND id=?2",params![workspace,job.job_id,sql(job.completed)?,job.status,job.error])?;Ok(())})?;
        }
        Ok(job)
    }
    pub fn surface_workset(
        &self,
        workspace: &str,
        request: wire::WorksetCommand,
    ) -> Result<wire::WorksetPage> {
        ensure!(
            beale_contracts::valid_id(&request.workset_id)
                && ["create", "page", "mark"].contains(&request.action.as_str()),
            ToolError::invalid("invalid work set request")
        );
        ensure!(
            request.limit <= 100 && request.completed_ids.len() <= 100,
            ToolError::invalid("work set batch exceeds bound")
        );
        ensure!(
            request.action == "mark" || request.completed_ids.is_empty(),
            ToolError::invalid("only mark accepts completed IDs")
        );
        let entry = self
            .entry(workspace)
            .map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        self.db.with_connection(|db|{let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if request.action=="create"{let inserted=tx.execute("INSERT OR IGNORE INTO surface_worksets VALUES(?1,?2,?3)",params![workspace,request.workset_id,sql(surface_db::meta(&tx,workspace)?.0)?])?;if inserted>0{tx.execute("INSERT INTO surface_workset_items SELECT workspace_id,?2,id,number,revision,0 FROM surface_records WHERE workspace_id=?1 AND retired=0",params![workspace,request.workset_id])?;}}
            let revision=tx.query_row("SELECT map_revision FROM surface_worksets WHERE workspace_id=?1 AND id=?2",params![workspace,request.workset_id],|r|unsigned(r,0)).optional()?.context(ToolError::missing("work set not found"))?;
            if request.action=="mark"{for id in &request.completed_ids{ensure!(tx.execute("UPDATE surface_workset_items SET completed=1 WHERE workspace_id=?1 AND workset_id=?2 AND surface_id=?3",params![workspace,request.workset_id,id])?==1,ToolError::missing("surface is not a member of this work set"));}}
            let limit=if request.limit==0{50}else{request.limit} as usize;
            let mut items={let mut q=tx.prepare("SELECT surface_id,revision,completed FROM surface_workset_items WHERE workspace_id=?1 AND workset_id=?2 AND number>?3 ORDER BY number LIMIT ?4")?;q.query_map(params![workspace,request.workset_id,sql(request.after_number)?,i64::try_from(limit+1)?],|r|Ok(wire::WorksetItem{surface_id:r.get(0)?,observed_revision:unsigned(r,1)?,completed:r.get(2)?}))?.collect::<Result<Vec<_>,_>>()?};
            let more=items.len()>limit;items.truncate(limit);let next_after_number=if more{items.last().and_then(|i|surface_number(&i.surface_id)).unwrap_or(0)}else{0};
            let (total,completed)=tx.query_row("SELECT count(*),coalesce(sum(completed),0) FROM surface_workset_items WHERE workspace_id=?1 AND workset_id=?2",params![workspace,request.workset_id],|r|Ok((unsigned(r,0)?,unsigned(r,1)?)))?;
            tx.commit()?;Ok(wire::WorksetPage{workset_id:request.workset_id,map_revision:revision,items,next_after_number,total,completed})})
    }
}
pub(super) fn routes() -> Router<WorkspaceState> {
    Router::new()
        .route(
            wire::JOBS_PATH,
            axum::routing::post(job).layer(DefaultBodyLimit::max(8_000_000)),
        )
        .route(wire::WORKSETS_PATH, axum::routing::post(workset))
}
async fn job(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let command: wire::JobCommand = checked_body(&headers, &body)?;
    let job = tokio::task::spawn_blocking(move || state.store.surface_job(&id, command))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|e| surface_db::failure(e).status())?;
    Ok(response(job))
}
async fn workset(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let command: wire::WorksetCommand = checked_body(&headers, &body)?;
    let page = tokio::task::spawn_blocking(move || state.store.surface_workset(&id, command))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|e| surface_db::failure(e).status())?;
    Ok(response(page))
}
