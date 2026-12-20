//! Host-owned phase membership, claims and evidence. Session prompts cannot declare coverage.
use crate::SessionState;
use anyhow::{Result, ensure};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
#[cfg(any(feature = "swarm", test))]
use beale_contracts::coverage::Command;
use beale_contracts::coverage::{self as wire, Item, Page, Phase};
#[cfg(any(feature = "swarm", test))]
use beale_storage::rusqlite::OptionalExtension;
use beale_storage::{
    HostDatabase,
    rusqlite::{Connection, params},
};
#[cfg(any(feature = "swarm", test))]
use beale_workspaces::WorkspaceStore;

pub(crate) const GUIDANCE: &str = "OAI 948 / Find Audit Targets. This session has exactly one phase: initial surface exploration to select audit targets. Inspect reachability from unprivileged processes, privilege and trust boundaries, relevant precedent, and concrete weakness indicators. Do not perform deep vulnerability analysis, exploitation, dynamic validation or patching in this phase. Use swarm_coverage claim and report; free-form summaries do not complete coverage. Read current surfaces using surface_get; report the inspected surface_revision, rationale, evidence references, reachability, and limitations. Audit target classification is a research assessment and never approves a surface or changes recorded scope. Do not edit descriptions to mark coverage. Report limited when scope or access prevents exploration, and not_selected only with supporting observations. The host schedules workers and owns retries. Do not delegate extra workers. Finish every claimed item; then claim another batch until none remain. Questions unanswered for five minutes are delegated to Guardian; its response is not operator consent.";

pub(crate) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("session-coverage", &["CREATE TABLE session_coverage (
      session_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, phase TEXT NOT NULL, workset_id TEXT NOT NULL);
      CREATE TABLE session_coverage_items (
      session_id TEXT NOT NULL, number INTEGER NOT NULL, surface_id TEXT NOT NULL,
      observed_revision INTEGER NOT NULL, state TEXT NOT NULL DEFAULT 'pending',
      attempts INTEGER NOT NULL DEFAULT 0, failures INTEGER NOT NULL DEFAULT 0, assignment_id TEXT NOT NULL DEFAULT '',
      agent_id TEXT NOT NULL DEFAULT '', report TEXT,
      PRIMARY KEY(session_id,surface_id));
      CREATE INDEX coverage_queue ON session_coverage_items(session_id,state,number);
      CREATE INDEX coverage_owner ON session_coverage_items(session_id,assignment_id,state);
      CREATE TABLE session_coverage_receipts(session_id TEXT NOT NULL, assignment_id TEXT NOT NULL,
        operation_id TEXT NOT NULL, request TEXT NOT NULL, response TEXT NOT NULL,
        PRIMARY KEY(session_id,assignment_id,operation_id));
      CREATE TABLE session_coverage_events(sequence INTEGER PRIMARY KEY,session_id TEXT NOT NULL,surface_id TEXT NOT NULL,assignment_id TEXT NOT NULL,event TEXT NOT NULL,created_ms INTEGER NOT NULL);
      CREATE INDEX coverage_events_session ON session_coverage_events(session_id,surface_id,sequence);"])
}
#[cfg(any(feature = "swarm", test))]
pub(crate) fn initialize(
    db: &HostDatabase,
    store: &WorkspaceStore,
    workspace: &str,
    session: &str,
) -> Result<()> {
    let workset = format!("oai948-{session}");
    store.surface_workset(
        workspace,
        beale_contracts::surfaces::WorksetCommand {
            workset_id: workset.clone(),
            action: "create".into(),
            limit: 1,
            ..Default::default()
        },
    )?;
    db.with_connection(|db| {
        let tx=db.transaction()?;
        let inserted=tx.execute("INSERT OR IGNORE INTO session_coverage VALUES(?1,?2,'find_audit_targets',?3)",params![session,workspace,workset])?;
        if inserted>0 {
            tx.execute("INSERT INTO session_coverage_items(session_id,number,surface_id,observed_revision) SELECT ?1,number,surface_id,revision FROM surface_workset_items WHERE workspace_id=?2 AND workset_id=?3",params![session,workspace,workset])?;
        }
        let owner:String=tx.query_row("SELECT workspace_id FROM session_coverage WHERE session_id=?1",[session],|r|r.get(0))?;
        ensure!(owner==workspace,"Coverage workspace mismatch");
        tx.commit()?; Ok(())
    })
}
fn item(row: &beale_storage::rusqlite::Row<'_>) -> beale_storage::rusqlite::Result<Item> {
    let report: Option<String> = row.get(7)?;
    Ok(Item {
        number: unsigned(row, 0)?,
        surface_id: row.get(1)?,
        observed_revision: unsigned(row, 2)?,
        state: row.get(3)?,
        attempts: row.get(4)?,
        agent_id: row.get(5)?,
        report: report
            .map(|r| serde_json::from_str(&r))
            .transpose()
            .map_err(|e| {
                beale_storage::rusqlite::Error::FromSqlConversionFailure(
                    7,
                    beale_storage::rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?,
    })
}
fn page_on(db: &Connection, session: &str, after: u64) -> Result<Page> {
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_coverage WHERE session_id=?1)",
            [session],
            |r| r.get::<_, bool>(0)
        )?,
        "Session has no OAI 948 coverage"
    );
    let mut page = Page {
        version: wire::VERSION,
        phase: Phase::FindAuditTargets,
        total: 0,
        pending: 0,
        assigned: 0,
        audit_targets: 0,
        not_selected: 0,
        limited: 0,
        failed: 0,
        items: vec![],
        next_after: 0,
    };
    let mut q = db.prepare(
        "SELECT state,count(*) FROM session_coverage_items WHERE session_id=?1 GROUP BY state",
    )?;
    for r in q.query_map([session], |r| Ok((r.get::<_, String>(0)?, unsigned(r, 1)?)))? {
        let (state, count) = r?;
        page.total += count;
        match state.as_str() {
            "pending" => page.pending = count,
            "assigned" => page.assigned = count,
            "audit_target" => page.audit_targets = count,
            "not_selected" => page.not_selected = count,
            "limited" => page.limited = count,
            "failed" => page.failed = count,
            _ => anyhow::bail!("Invalid coverage state"),
        }
    }
    let mut q=db.prepare("SELECT number,surface_id,observed_revision,state,attempts,agent_id,assignment_id,report FROM session_coverage_items WHERE session_id=?1 AND number>?2 ORDER BY number LIMIT 51")?;
    page.items = q
        .query_map(params![session, i64::try_from(after)?], item)?
        .collect::<Result<Vec<_>, _>>()?;
    if page.items.len() > 50 {
        page.items.truncate(50);
        page.next_after = page.items.last().map_or(0, |i| i.number);
    }
    Ok(page)
}
pub(crate) fn page(db: &HostDatabase, session: &str, after: u64) -> Result<Page> {
    db.with_connection(|db| page_on(db, session, after))
}

#[cfg(any(feature = "swarm", test))]
pub(crate) fn command(
    db: &HostDatabase,
    assignment: &beale_contracts::runner::Assignment,
    operation: &str,
    command: Command,
) -> Result<serde_json::Value> {
    let session = &assignment.session_id;
    let owner = &assignment.lease.assignment_id;
    db.with_connection(|db|{
        let tx=db.transaction()?;
        let workspace:String=tx.query_row("SELECT workspace_id FROM session_coverage WHERE session_id=?1",[session],|r|r.get(0))?;
        ensure!(workspace==assignment.workspace_id,"Coverage owner mismatch");
        let request=serde_json::to_string(&command)?;
        if !matches!(command,Command::Status{..}) {
            let previous:Option<(String,String)>=tx.query_row("SELECT request,response FROM session_coverage_receipts WHERE session_id=?1 AND assignment_id=?2 AND operation_id=?3",params![session,owner,operation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((old,result))=previous {ensure!(old==request,"Coverage operation identity conflict");return Ok(serde_json::from_str(&result)?);}
        }
        let result=match &command {
            Command::Status{after}=>serde_json::to_value(page_on(&tx,session,*after)?)?,
            Command::Claim {}=>{
                ensure!(assignment.role!="main","The main agent monitors coverage; scouts and the orchestrator claim work");
                let count:u32=tx.query_row("SELECT count(*) FROM session_coverage_items WHERE session_id=?1 AND assignment_id=?2 AND state='assigned'",params![session,owner],|r|r.get(0))?;
                if count==0 {
                    tx.execute("UPDATE session_coverage_items SET state='assigned',attempts=attempts+1,assignment_id=?2,agent_id=?3 WHERE session_id=?1 AND surface_id IN (SELECT surface_id FROM session_coverage_items WHERE session_id=?1 AND state='pending' ORDER BY number LIMIT 8)",params![session,owner,assignment.agent_id])?;
                }
                let mut q=tx.prepare("SELECT number,surface_id,observed_revision,state,attempts,agent_id,assignment_id,report FROM session_coverage_items WHERE session_id=?1 AND assignment_id=?2 AND state='assigned' ORDER BY number")?;
                let items=q.query_map(params![session,owner],item)?.collect::<Result<Vec<_>,_>>()?;
                serde_json::json!({"items":items,"phase":"find_audit_targets"})
            },
            Command::Report{report}=>{
                ensure!(report.valid(),"Coverage report requires bounded rationale, reachability and evidence or a concrete limitation");
                let (revision,retired):(u64,bool)=tx.query_row("SELECT revision,retired FROM surface_records WHERE workspace_id=?1 AND id=?2",params![workspace,report.surface_id],|r|Ok((unsigned(r,0)?,r.get(1)?)))?;
                ensure!(report.reviewed_revision==revision,"Surface changed; re-read it and report the revision actually reviewed");
                ensure!(!retired || report.outcome==wire::Outcome::Limited,"Retired surfaces must be recorded as limited");
                let state=match report.outcome {wire::Outcome::AuditTarget=>"audit_target",wire::Outcome::NotSelected=>"not_selected",wire::Outcome::Limited=>"limited"};
                ensure!(tx.execute("UPDATE session_coverage_items SET state=?4,report=?5 WHERE session_id=?1 AND surface_id=?2 AND assignment_id=?3 AND state='assigned'",params![session,report.surface_id,owner,state,serde_json::to_string(report)?])?==1,"Surface is not assigned to this agent or already reported");
                tx.execute("INSERT INTO session_coverage_events(session_id,surface_id,assignment_id,event,created_ms) VALUES(?1,?2,?3,?4,?5)",params![session,report.surface_id,owner,serde_json::to_string(report)?,crate::time_limit::now_ms()])?;
                serde_json::json!({"recorded":true,"surface_id":report.surface_id,"outcome":report.outcome,"approval_changed":false})
            }
        };
        if !matches!(command,Command::Status{..}) {tx.execute("INSERT INTO session_coverage_receipts VALUES(?1,?2,?3,?4,?5)",params![session,owner,operation,request,serde_json::to_string(&result)?])?;}
        tx.commit()?;Ok(result)
    })
}
/// Only settled assignments may relinquish ownership. An uncertain live runner keeps its claims.
#[cfg(any(feature = "swarm", test))]
pub(crate) fn release(
    db: &HostDatabase,
    session: &str,
    assignment: &str,
    failed: bool,
) -> Result<()> {
    db.with_connection(|db| {
        let tx=db.transaction()?;
        tx.execute("INSERT INTO session_coverage_events(session_id,surface_id,assignment_id,event,created_ms) SELECT session_id,surface_id,assignment_id,?3,?4 FROM session_coverage_items WHERE session_id=?1 AND assignment_id=?2 AND state='assigned'",params![session,assignment,if failed {"Worker ended without a complete report; retry budget applied"} else {"Interrupted work returned to the pending queue"},crate::time_limit::now_ms()])?;
        tx.execute("UPDATE session_coverage_items SET state=CASE WHEN failures>=2 AND ?3 THEN 'failed' ELSE 'pending' END,failures=failures+?3,assignment_id='',agent_id='' WHERE session_id=?1 AND assignment_id=?2 AND state='assigned'",params![session,assignment,failed])?;
        tx.commit()?;Ok(())
    })
}
pub(crate) async fn inspect(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(query): Json<wire::Query>,
) -> Result<Json<Page>, StatusCode> {
    if !crate::http::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let saved = state
        .db
        .session(&query.session_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    state
        .workspaces
        .directory(&saved.session.workspace_id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if query.retry_failed {
        retry_failed(&state.db, &query.session_id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    page(&state.db, &query.session_id, query.after)
        .map(Json)
        .map_err(|_| StatusCode::NOT_FOUND)
}

fn unsigned(
    row: &beale_storage::rusqlite::Row<'_>,
    index: usize,
) -> beale_storage::rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    u64::try_from(value).map_err(|e| {
        beale_storage::rusqlite::Error::FromSqlConversionFailure(
            index,
            beale_storage::rusqlite::types::Type::Integer,
            Box::new(e),
        )
    })
}

fn retry_failed(db: &HostDatabase, session: &str) -> Result<()> {
    db.with_connection(|db| {
        let tx=db.transaction()?;
        tx.execute("INSERT INTO session_coverage_events(session_id,surface_id,assignment_id,event,created_ms) SELECT session_id,surface_id,'operator','Operator reset failed-item retry budget',?2 FROM session_coverage_items WHERE session_id=?1 AND state='failed'",params![session,crate::time_limit::now_ms()])?;
        tx.execute("UPDATE session_coverage_items SET state='pending',failures=0 WHERE session_id=?1 AND state='failed'",[session])?;
        tx.commit()?;Ok(())
    })
}
