use super::*;
use beale_contracts::{
    swarm::holds::{self, Effective, Event, Hold, Request, Summary},
    tool_error::ToolError,
};
use serde_json::json;
pub(super) fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema("swarm-holds", &["CREATE TABLE swarm_holds(id TEXT PRIMARY KEY,run_id TEXT NOT NULL,document TEXT NOT NULL); CREATE INDEX swarm_holds_run ON swarm_holds(run_id); CREATE TABLE swarm_hold_events(sequence INTEGER PRIMARY KEY AUTOINCREMENT,run_id TEXT NOT NULL,hold_id TEXT NOT NULL,document TEXT NOT NULL); CREATE INDEX swarm_hold_events_run ON swarm_hold_events(run_id,sequence); CREATE TABLE swarm_hold_ack(hold_id TEXT NOT NULL,agent_id TEXT NOT NULL,revision INTEGER NOT NULL,note TEXT NOT NULL,at_ms INTEGER NOT NULL,PRIMARY KEY(hold_id,agent_id,revision)); CREATE TABLE swarm_hold_operations(run_id TEXT NOT NULL,agent_id TEXT NOT NULL,operation_id TEXT NOT NULL,request TEXT NOT NULL,response TEXT NOT NULL,PRIMARY KEY(run_id,agent_id,operation_id));"])?;
    Ok(())
}
fn all(db: &Connection, run: &str) -> Result<Vec<Hold>> {
    let mut q = db.prepare("SELECT document FROM swarm_holds WHERE run_id=?1 ORDER BY rowid")?;
    let rows = q
        .query_map([run], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .iter()
        .map(|s| serde_json::from_str(s))
        .collect::<Result<_, _>>()?)
}
pub(super) fn effective_on(db: &Connection, run: &Run, target: &str) -> Result<Vec<Hold>> {
    Ok(all(db, &run.id)?
        .into_iter()
        .filter(|h| h.active && run.contains_descendant(&h.target_agent_id, target))
        .collect())
}
fn visible(run: &Run, caller: &str, hold: &Hold) -> bool {
    run.contains_descendant(caller, &hold.target_agent_id)
        || run.contains_descendant(&hold.target_agent_id, caller)
}
fn current(db: &Connection, run: &Run, caller: &str, id: &str) -> Result<Hold> {
    ensure!(identifier(id), ToolError::invalid("Invalid hold ID."));
    let saved: Option<String> = db
        .query_row(
            "SELECT document FROM swarm_holds WHERE id=?1 AND run_id=?2",
            params![id, run.id],
            |r| r.get(0),
        )
        .optional()?;
    let hold: Hold = serde_json::from_str(
        &saved.ok_or_else(|| ToolError::missing("Hold is unavailable in this run."))?,
    )?;
    ensure!(
        visible(run, caller, &hold),
        ToolError::rejected("Hold is outside your lineage.")
    );
    Ok(hold)
}
fn event(
    db: &Connection,
    run: &Run,
    hold: &Hold,
    actor: &str,
    kind: &str,
    note: &str,
    time: u64,
) -> Result<()> {
    let mut value = Event {
        sequence: 0,
        hold_id: hold.id.clone(),
        revision: hold.revision,
        actor_agent_id: actor.into(),
        owner_agent_id: hold.owner_agent_id.clone(),
        target_agent_id: hold.target_agent_id.clone(),
        kind: kind.into(),
        note: note.into(),
        at_ms: time,
    };
    db.execute(
        "INSERT INTO swarm_hold_events(run_id,hold_id,document) VALUES(?1,?2,?3)",
        params![run.id, hold.id, serde_json::to_string(&value)?],
    )?;
    value.sequence = u64::try_from(db.last_insert_rowid())?;
    db.execute(
        "UPDATE swarm_hold_events SET document=?2 WHERE sequence=?1",
        params![
            i64::try_from(value.sequence)?,
            serde_json::to_string(&value)?
        ],
    )?;
    Ok(())
}
fn projection(db: &Connection, run: &Run, caller: &str, hold: Hold) -> Result<Value> {
    let acknowledged:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_hold_ack WHERE hold_id=?1 AND agent_id=?2 AND revision=?3)",params![hold.id,caller,i64::try_from(hold.revision)?],|r|r.get(0))?;
    let count: i64 = db.query_row(
        "SELECT count(*) FROM swarm_hold_ack WHERE hold_id=?1 AND revision=?2",
        params![hold.id, i64::try_from(hold.revision)?],
        |r| r.get(0),
    )?;
    Ok(
        json!({"hold":hold,"acknowledged_by_you":acknowledged,"acknowledgement_count":count,"owner_status":run.agent(&hold.owner_agent_id).map(|a|a.status),"guidance":"This is a coordination hold, not an authorization decision. Release does not approve denied actions or reconcile unknown effects. Already-running effects are not undone."}),
    )
}
impl Store {
    pub fn hold_event_cursor(&self, run: &str) -> Result<u64> {
        self.db.with_connection(|db| {
            Ok(u64::try_from(db.query_row(
                "SELECT coalesce(max(sequence),0) FROM swarm_hold_events WHERE run_id=?1",
                [run],
                |r| r.get::<_, i64>(0),
            )?)?)
        })
    }
    pub fn hold_events_after(&self, run: &str, after: u64) -> Result<Vec<Event>> {
        self.db.with_connection(|db| {
            let mut q=db.prepare("SELECT document FROM swarm_hold_events WHERE run_id=?1 AND sequence>?2 ORDER BY sequence LIMIT 32")?;
            let rows=q.query_map(params![run,i64::try_from(after)?],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            Ok(rows.iter().map(|s|serde_json::from_str(s)).collect::<Result<_,_>>()?)
        })
    }

    pub fn effective_holds(&self, run: &Run, target: &str) -> Result<Vec<Hold>> {
        self.db.with_connection(|db| effective_on(db, run, target))
    }
    pub fn hold_summary(&self, run: &Run, target: &str) -> Result<Effective> {
        let active = self.effective_holds(run, target)?;
        Ok(Effective {
            count: active.len(),
            holds: active
                .iter()
                .take(3)
                .map(|h| Summary {
                    id: h.id.clone(),
                    owner_agent_id: h.owner_agent_id.clone(),
                    target_agent_id: h.target_agent_id.clone(),
                    revision: h.revision,
                })
                .collect(),
        })
    }
    pub fn hold_tool(
        &self,
        run_id: &str,
        caller: &str,
        operation: &str,
        request: Request,
        time: u64,
    ) -> Result<Value> {
        ensure!(
            identifier(operation),
            ToolError::invalid("Invalid hold operation identity.")
        );
        let encoded = serde_json::to_string(&request)?;
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;let run=read(&tx,run_id)?;
            let actor=run.agent(caller).ok_or_else(||ToolError::rejected("Hold actor is outside the run."))?;
            ensure!(actor.status==AgentStatus::Running && !actor.cancel_requested && actor.outcome.is_none(),ToolError::rejected("Hold actor is no longer running."));
            let prior:Option<(String,String)>=tx.query_row("SELECT request,response FROM swarm_hold_operations WHERE run_id=?1 AND agent_id=?2 AND operation_id=?3",params![run_id,caller,operation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((old,response))=prior {ensure!(old==encoded,ToolError::conflict("Hold operation identity conflict."));return Ok(serde_json::from_str(&response)?);}
            match &request {
                Request::List {agent_id,after_hold_id,include_released} => {
                    let target=if agent_id.is_empty(){caller}else{agent_id};
                    ensure!(run.agent(target).is_some() && run.contains_descendant(caller,target),ToolError::rejected("Hold list target is outside your lineage."));
                    let rows:Vec<_>=all(&tx,run_id)?.into_iter().filter(|h|visible(&run,target,h) && (*include_released || h.active)).collect();
                    let start=match after_hold_id {Some(id)=>rows.iter().position(|h|&h.id==id).ok_or_else(||ToolError::invalid("Hold cursor is unavailable; restart the list."))?+1,None=>0};
                    let mut items=Vec::new();let mut next=None;
                    for h in rows.iter().skip(start).take(3) {items.push(projection(&tx,&run,caller,h.clone())?);if serde_json::to_vec(&items)?.len()>5_800 {items.pop();break;}next=Some(h.id.clone());}
                    ensure!(start>=rows.len() || !items.is_empty(),"hold page exceeds bound");
                    let more=start+items.len()<rows.len();return Ok(json!({"holds":items,"next_after_hold_id":if more{next}else{None},"has_more":more}));
                }
                Request::Read {hold_id} =>return projection(&tx,&run,caller,current(&tx,&run,caller,hold_id)?),
                Request::History {hold_id,after_sequence} => {
                    current(&tx,&run,caller,hold_id)?;let after=i64::try_from(*after_sequence).map_err(|_|ToolError::invalid("Invalid hold history cursor."))?;
                    let mut q=tx.prepare("SELECT document FROM swarm_hold_events WHERE run_id=?1 AND hold_id=?2 AND sequence>?3 ORDER BY sequence LIMIT 4")?;
                    let events=q.query_map(params![run_id,hold_id,after],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
                    let events=events.iter().map(|s|serde_json::from_str::<Event>(s)).collect::<Result<Vec<_>,_>>()?;let more=events.len()>3;
                    let events:Vec<_>=events.into_iter().take(3).collect();return Ok(json!({"next_after_sequence":events.last().map(|e|e.sequence),"events":events,"has_more":more}));
                }
                _=>{}
            }
            let mut hold=match &request {
                Request::Create {agent_id,reason,source} => {
                    ensure!(holds::note_valid(reason),ToolError::invalid("Hold reason must be a nonempty single line of at most 512 UTF-8 bytes."));
                    ensure!(run.contains_descendant(caller,agent_id) && run.agent(agent_id).is_some_and(|a|!a.status.terminal() && !a.cancel_requested),ToolError::rejected("Hold target must be an active member of your subtree."));
                    let count:i64=tx.query_row("SELECT count(*) FROM swarm_holds WHERE run_id=?1",[run_id],|r|r.get(0))?;ensure!(count<1024,ToolError::rejected("Run hold record limit reached."));
                    if let Some(source)=source {ensure!(identifier(&source.agent_id)&&identifier(&source.operation_id)&&run.contains_descendant(caller,&source.agent_id),ToolError::rejected("Hold source is outside your lineage or has an invalid identity."));}
                    Hold {id:Uuid::new_v4().to_string(),revision:1,target_agent_id:agent_id.clone(),owner_agent_id:caller.into(),created_by_agent_id:caller.into(),reason:reason.clone(),source:source.clone(),active:true,last_change_note:reason.clone(),created_at_ms:time,updated_at_ms:time}
                }
                Request::Acknowledge {hold_id,expected_revision,note}|Request::Release {hold_id,expected_revision,note}|Request::Transfer {hold_id,expected_revision,note,..} => {
                    ensure!(holds::note_valid(note),ToolError::invalid("Hold note must be a nonempty single line of at most 512 UTF-8 bytes."));
                    let h=current(&tx,&run,caller,hold_id)?;ensure!(h.active,ToolError::conflict("Hold is already released."));ensure!(h.revision==*expected_revision,ToolError::conflict("Hold revision changed; read current ownership before acting."));h
                }
                _=>return Err(ToolError::invalid("Expected a hold mutation action.").into()),
            };
            let (kind,note)=match &request {
                Request::Create {reason,..} => ("created",reason.as_str()),
                Request::Acknowledge {note,..} => {
                    ensure!(run.contains_descendant(&hold.target_agent_id,caller)||hold.owner_agent_id==caller,ToolError::rejected("Only an affected agent or the owner may acknowledge this hold."));
                    let existing:Option<String>=tx.query_row("SELECT note FROM swarm_hold_ack WHERE hold_id=?1 AND agent_id=?2 AND revision=?3",params![hold.id,caller,i64::try_from(hold.revision)?],|r|r.get(0)).optional()?;
                    if let Some(old)=existing {ensure!(old==*note,ToolError::conflict("This hold revision was already acknowledged with another note."));}
                    else {tx.execute("INSERT INTO swarm_hold_ack VALUES(?1,?2,?3,?4,?5)",params![hold.id,caller,i64::try_from(hold.revision)?,note,i64::try_from(time)?])?;event(&tx,&run,&hold,caller,"acknowledged",note,time)?;}
                    ("acknowledged",note.as_str())
                }
                Request::Release {note,..} => {
                    ensure!(hold.owner_agent_id==caller,ToolError::rejected("Only the recorded hold owner may release it. Acknowledgement is not clearance."));hold.active=false;("released",note.as_str())
                }
                Request::Transfer {new_owner_agent_id,note,..} => {
                    let orphan=run.agent(&hold.owner_agent_id).is_none_or(|a|a.status.terminal()||a.cancel_requested||a.status==AgentStatus::Uncertain);
                    ensure!(hold.owner_agent_id==caller || (caller==run.root_agent_id && orphan && new_owner_agent_id==caller),ToolError::rejected("Only the owner may transfer; the main agent may explicitly adopt an inactive owner's hold to itself."));
                    ensure!(new_owner_agent_id!=&hold.owner_agent_id && run.contains_descendant(new_owner_agent_id,&hold.target_agent_id) && run.agent(new_owner_agent_id).is_some_and(|a|a.status==AgentStatus::Running && !a.cancel_requested && a.outcome.is_none()),ToolError::rejected("New hold owner must be a different running ancestor of the held branch."));
                    hold.owner_agent_id=new_owner_agent_id.clone();("transferred",note.as_str())
                }
                _=>return Err(ToolError::invalid("Expected a hold mutation action.").into()),
            };
            if kind!="acknowledged" {
                if kind!="created" {hold.revision=hold.revision.checked_add(1).context("hold revision overflow")?;}
                hold.last_change_note=note.into();hold.updated_at_ms=time;
                tx.execute("INSERT INTO swarm_holds VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET document=excluded.document",params![hold.id,run_id,serde_json::to_string(&hold)?])?;
                event(&tx,&run,&hold,caller,kind,note,time)?;
            }
            let response=projection(&tx,&run,caller,hold)?;
            tx.execute("INSERT INTO swarm_hold_operations VALUES(?1,?2,?3,?4,?5)",params![run_id,caller,operation,encoded,serde_json::to_string(&response)?])?;
            tx.commit()?;Ok(response)
        })
    }
}
