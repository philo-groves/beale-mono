//! Bounded canonical commands. Expensive host work stays off transport workers.
use super::*;
use anyhow::{Context, Result, ensure};
use beale_contracts::{surfaces as wire, tool_error::ToolError};
use beale_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use prost::Message;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use surface_db::{failure, meta, read_one, sql, unsigned};

fn invalid(e: WorkspaceError) -> anyhow::Error {
    e.tool_boundary()
}
fn record(surface: StoredSurface, retired: bool) -> Result<wire::Record> {
    let revision = surface.revision;
    Ok(wire::Record {
        surface: Some(surface_dto(surface).map_err(invalid)?),
        revision,
        retired,
    })
}
fn counts(db: &Connection, workspace: &str) -> Result<(u64, u64)> {
    let total = db.query_row(
        "SELECT active_count FROM surface_workspaces WHERE workspace_id=?1",
        [workspace],
        |r| unsigned(r, 0),
    )?;
    let cursor = db.query_row(
        "SELECT coalesce(max(sequence),0) FROM surface_changes WHERE workspace_id=?1",
        [workspace],
        |r| unsigned(r, 0),
    )?;
    Ok((total, cursor))
}
fn limit(value: u32) -> Result<usize> {
    let n = if value == 0 { 50 } else { value as usize };
    ensure!(
        n <= wire::MAX_PAGE,
        ToolError::invalid("page limit exceeds bound")
    );
    Ok(n)
}
fn search(text: &str) -> String {
    text.split_whitespace()
        .take(16)
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

impl WorkspaceStore {
    pub fn query_surfaces(&self, workspace: &str, request: wire::Query) -> Result<wire::Page> {
        let entry = self.entry(workspace).map_err(invalid)?;
        self.ensure_surfaces(&entry).map_err(invalid)?;
        let cap = limit(request.limit)?;
        ensure!(
            request.text.len() <= 1024
                && request.type_id.len() <= 64
                && request.parent_id.len() <= 128,
            ToolError::invalid("surface query exceeds bound")
        );
        ensure!(
            ["", "in_scope", "out_of_scope"].contains(&request.scope.as_str())
                && ["", "candidate", "approved", "unknown"].contains(&request.scope_state.as_str()),
            ToolError::invalid("invalid surface filter")
        );
        let after = if request.after_id.is_empty() {
            0
        } else {
            surface_number(&request.after_id)
                .context(ToolError::invalid("invalid surface cursor"))?
        };
        self.db.with_connection(|db|{
            let tx=db.transaction()?;let revision=meta(&tx,workspace)?.0;
            ensure!(request.map_revision==0||request.map_revision==revision,ToolError::conflict("surface query snapshot changed; restart pagination"));
            ensure!(after==0||request.map_revision!=0,ToolError::invalid("continuation requires map_revision"));
            let text=search(&request.text);let text=if text.is_empty(){text}else{format!("workspace_id:\"{workspace}\" AND content:({text})")};
            let after_row=if after==0{0}else{tx.query_row("SELECT rowid FROM surface_records WHERE workspace_id=?1 AND id=?2",params![workspace,request.after_id],|r|r.get::<_,i64>(0)).optional()?.context(ToolError::invalid("unknown surface cursor"))?};
            let from=if text.is_empty(){"surface_records r"}else{"surface_search CROSS JOIN surface_records r ON r.rowid=surface_search.rowid"};
            let text_filter=if text.is_empty(){""}else{" AND surface_search MATCH ?8"};
            let order=if text.is_empty(){"r.rowid"}else{"surface_search.rowid"};
            let statement=format!("SELECT r.id FROM {from} WHERE r.workspace_id=?1 AND r.retired=0 AND r.rowid>?2
                AND (?3='' OR r.type_id=?3) AND (?4='' OR r.scope=?4) AND (?5='' OR r.scope_state=?5)
                AND (?6='' OR r.id IN (SELECT target FROM surface_relationships WHERE workspace_id=?1 AND source=?6 AND type_id='contains'))
                AND (?7=0 OR NOT EXISTS(SELECT 1 FROM surface_relationships e JOIN surface_records p ON p.workspace_id=e.workspace_id AND p.id=e.source WHERE e.workspace_id=?1 AND e.target=r.id AND e.type_id='contains' AND p.retired=0))
                AND (?8='' OR ?8<>'') {text_filter}
                ORDER BY {order} LIMIT ?9");
            let ids={let mut q=tx.prepare(&statement)?;
                q.query_map(params![workspace,after_row,request.type_id,request.scope,request.scope_state,request.parent_id,request.roots_only,text,i64::try_from(cap+1)?],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?};
            let mut records=Vec::new();let mut bytes=0;let mut more=ids.len()>cap;
            for id in ids.into_iter().take(cap){let (mut s,retired)=read_one(&tx,workspace,&id,false)?.context("surface query record missing")?;if !request.include_relationships{s.relationships.clear();}
                let r=record(s,retired)?;let size=r.encoded_len();if bytes+size>wire::MAX_PAGE_BYTES&&!records.is_empty(){more=true;break}ensure!(size<=wire::MAX_PAGE_BYTES,ToolError::rejected("surface record exceeds page bound"));bytes+=size;records.push(r);}
            let next_after_id=if more{records.last().and_then(|r|r.surface.as_ref()).map(|s|s.id.clone()).unwrap_or_default()}else{String::new()};
            let (total_active,change_cursor)=counts(&tx,workspace)?;tx.commit()?;Ok(wire::Page{records,next_after_id,map_revision:revision,total_active,change_cursor})
        })
    }
    pub fn get_surfaces(&self, workspace: &str, ids: &[String]) -> Result<wire::Page> {
        ensure!(
            !ids.is_empty() && ids.len() <= wire::MAX_PAGE,
            ToolError::invalid("invalid surface read batch")
        );
        let entry = self.entry(workspace).map_err(invalid)?;
        self.ensure_surfaces(&entry).map_err(invalid)?;
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let mut records = Vec::new();
            let mut bytes = 0;
            for id in ids {
                let (s, d) = read_one(&tx, workspace, id, false)?
                    .context(ToolError::missing("surface not found"))?;
                let r = record(s, d)?;
                bytes += r.encoded_len();
                ensure!(
                    bytes <= wire::MAX_PAGE_BYTES,
                    ToolError::rejected("surface batch exceeds byte bound; use fewer IDs")
                );
                records.push(r);
            }
            let revision = meta(&tx, workspace)?.0;
            let (total_active, change_cursor) = counts(&tx, workspace)?;
            tx.commit()?;
            Ok(wire::Page {
                records,
                map_revision: revision,
                total_active,
                change_cursor,
                ..Default::default()
            })
        })
    }
    pub fn surface_history(
        &self,
        workspace: &str,
        request: wire::HistoryQuery,
    ) -> Result<wire::HistoryPage> {
        let cap = limit(request.limit)?;
        let entry = self.entry(workspace).map_err(invalid)?;
        self.ensure_surfaces(&entry).map_err(invalid)?;
        self.db.with_connection(|db|{let mut q=db.prepare("SELECT document FROM surface_revisions WHERE workspace_id=?1 AND surface_id=?2 AND number>?3 ORDER BY number LIMIT ?4")?;
            let rows=q.query_map(params![workspace,request.id,sql(request.after_revision)?,i64::try_from(cap+1)?],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
            let mut more=rows.len()>cap;let mut revisions=Vec::new();let mut bytes=0;
            for row in rows.into_iter().take(cap){let revision:StoredRevision=serde_json::from_str(&row)?;let size=row.len();if bytes+size>wire::MAX_PAGE_BYTES&&!revisions.is_empty(){more=true;break}ensure!(size<=wire::MAX_PAGE_BYTES,ToolError::rejected("revision exceeds page bound; use export"));bytes+=size;
                revisions.push(beale_contracts::v1::SurfaceRevision{number:revision.number,at_ms:revision.at_ms,actor:revision.actor,action:revision.action,changes:revision.changes.into_iter().map(|c|beale_contracts::v1::SurfaceChange{field:c.field,before_json:c.before_json,after_json:c.after_json}).collect()});}
            Ok(wire::HistoryPage{next_after_revision:if more{revisions.last().map_or(0,|r|r.number)}else{0},revisions})})
    }
    pub fn surface_changes(
        &self,
        workspace: &str,
        request: wire::ChangesQuery,
    ) -> Result<wire::Changes> {
        let cap = limit(request.limit)?;
        let entry = self.entry(workspace).map_err(invalid)?;
        self.ensure_surfaces(&entry).map_err(invalid)?;
        self.db.with_connection(|db|{let tx=db.transaction()?;ensure!(request.after_sequence<=counts(&tx,workspace)?.1,ToolError::conflict("surface change cursor is unavailable; resynchronize"));let events={let mut q=tx.prepare("SELECT sequence,surface_id FROM surface_changes WHERE workspace_id=?1 AND sequence>?2 ORDER BY sequence LIMIT ?3")?;q.query_map(params![workspace,sql(request.after_sequence)?,i64::try_from(cap+1)?],|r|Ok((unsigned(r,0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?};
            let mut more=events.len()>cap;let mut records=Vec::new();let mut next_sequence=request.after_sequence;let mut bytes=0;
            for(sequence,id)in events.into_iter().take(cap){let(s,d)=read_one(&tx,workspace,&id,false)?.context("changed surface missing")?;let r=record(s,d)?;if bytes+r.encoded_len()>wire::MAX_PAGE_BYTES&&!records.is_empty(){more=true;break}ensure!(r.encoded_len()<=wire::MAX_PAGE_BYTES,ToolError::rejected("surface exceeds change-page bound"));bytes+=r.encoded_len();records.push(r);next_sequence=sequence;}
            let map_revision=meta(&tx,workspace)?.0;tx.commit()?;Ok(wire::Changes{records,next_sequence,more,map_revision})})
    }
    pub fn replay_surface_tool(
        &self,
        workspace: &str,
        operation: &str,
        fingerprint: &str,
    ) -> Result<Option<wire::Page>> {
        self.entry(workspace).map_err(invalid)?;
        self.db.with_connection(|db|{
            let row=db.query_row("SELECT request_hash,result FROM surface_operation_receipts WHERE workspace_id=?1 AND target='tool' AND operation=?2",params![workspace,operation],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
            row.map(|(hash,result)|{ensure!(hash==fingerprint,ToolError::conflict("tool operation reused with changed arguments"));let bytes:Vec<u8>=serde_json::from_str(&result)?;Ok(wire::Page::decode(bytes.as_slice())?)}).transpose()
        })
    }
    pub fn mutate_surfaces(
        &self,
        workspace: &str,
        request: wire::Mutate,
        actor: &str,
    ) -> Result<wire::Page> {
        self.mutate_surface_command(workspace, request, actor, None)
    }
    /// Trusted feature boundary: the fingerprint covers the original model patch before expansion.
    pub fn mutate_surfaces_for_tool(
        &self,
        workspace: &str,
        request: wire::Mutate,
        fingerprint: &str,
    ) -> Result<wire::Page> {
        self.mutate_surface_command(workspace, request, "agent", Some(fingerprint))
    }
    fn mutate_surface_command(
        &self,
        workspace: &str,
        request: wire::Mutate,
        actor: &str,
        fingerprint: Option<&str>,
    ) -> Result<wire::Page> {
        ensure!(
            beale_contracts::valid_id(&request.operation_id),
            ToolError::invalid("invalid operation ID")
        );
        ensure!(
            !request.mutations.is_empty()
                && request.mutations.len() <= wire::MAX_BATCH
                && request.encoded_len() <= wire::MAX_PAGE_BYTES,
            ToolError::invalid("surface mutation batch exceeds bound")
        );
        let entry = self.entry(workspace).map_err(invalid)?;
        self.ensure_surfaces(&entry).map_err(invalid)?;
        let hash = fingerprint
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{:x}", Sha256::digest(request.encode_to_vec())));
        let target = if fingerprint.is_some() {
            "tool"
        } else {
            "batch"
        };
        self.db.with_connection(|db|{
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if let Some((old_hash,result))=tx.query_row("SELECT request_hash,result FROM surface_operation_receipts WHERE workspace_id=?1 AND target=?3 AND operation=?2",params![workspace,request.operation_id,target],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?{
                ensure!(old_hash==hash,ToolError::conflict("operation ID reused with different content"));let bytes:Vec<u8>=serde_json::from_str(&result)?;return Ok(wire::Page::decode(bytes.as_slice())?);
            }
            let(revision,mut next_id,scope_revision)=meta(&tx,workspace)?;let original_count=counts(&tx,workspace)?.0;let next_revision=revision.checked_add(1).context("surface revision overflow")?;
            let mut request=request.clone();let mut remap=HashMap::new();
            for mutation in &mut request.mutations{let input=mutation.surface.as_mut().context(ToolError::invalid("surface input required"))?;if !input.id.is_empty()&&surface_number(&input.id).is_none(){ensure!(beale_contracts::valid_id(&input.id)&&mutation.expected_surface_revision==0,ToolError::invalid("invalid draft ID"));let assigned=format!("S{}",next_id+remap.len() as u64);ensure!(remap.insert(input.id.clone(),assigned).is_none(),ToolError::invalid("duplicate draft ID"));}}
            // Allocate draft records before their referencing parent is validated.
            let draft_count=remap.len() as u64;
            let mut previous=HashMap::new();let mut updates=BTreeMap::new();let mut requested=Vec::new();let mut reparent=Vec::new();let mut scope_changed=false;
            for mutation in &request.mutations {
                let input=mutation.surface.as_ref().context(ToolError::invalid("surface input required"))?;
                let draft=remap.get(&input.id);let create=input.id.is_empty()||draft.is_some();let id=if let Some(id)=draft{id.clone()}else if create{let id=format!("S{}",next_id+draft_count);next_id=next_id.checked_add(1).context("surface ID overflow")?;id}else{input.id.clone()};
                ensure!(!updates.contains_key(&id),ToolError::invalid("duplicate surface in batch"));
                let old=read_one(&tx,workspace,&id,false)?;
                ensure!(create||old.as_ref().is_some_and(|(_,d)|!*d),ToolError::missing("active surface not found"));
                ensure!(mutation.expected_surface_revision==old.as_ref().map_or(0,|(s,_)|s.revision),ToolError::conflict(format!("surface {id} revision conflict")));
                ensure!(!create||!mutation.retire,ToolError::invalid("cannot retire a new surface"));
                let mut surface=old.as_ref().map(|r|r.0.clone()).unwrap_or(serde_json::from_value(serde_json::json!({"id":id}))?);
                if let Some(definition)=&input.definition {surface.definition=Some(validate_definition(definition.clone()).map_err(invalid)?);}
                ensure!(surface.definition.is_some(),ToolError::invalid("surface definition required"));
                surface.relationships=input.relationships.iter().map(|r|Ok(StoredRelationship{target_id:remap.get(&r.target_id).unwrap_or(&r.target_id).clone(),label:r.label.trim().into(),type_id:r.type_id.trim().into(),evidence_refs:validate_evidence_refs(r.evidence_refs.clone()).map_err(invalid)?})).collect::<Result<_>>()?;
                if let Some(definition)=surface.definition.as_mut(){if definition.scope_state=="unknown"&& let Some((old,_))=&old{definition.scope_state.clone_from(&old.scope_state);}
                if definition.scope=="out_of_scope"&&definition.out_of_scope_reason.is_none(){definition.out_of_scope_reason=Some("Set in workspace".into());}}
                surface=surface_db::hydrate(surface);
                validate_map_mode(entry.mode.context("workspace mode missing")?,std::slice::from_ref(&surface)).map_err(invalid)?;
                if let Some((old,_))=&old{previous.insert(id.clone(),old.clone());}
                scope_changed|=old.as_ref().is_none_or(|(old,_)|old.definition.as_ref().map(scope_key)!=surface.definition.as_ref().map(scope_key))||mutation.retire;
                if let Some(parent)=&mutation.parent_id{reparent.push((id.clone(),remap.get(parent).unwrap_or(parent).clone()));}
                requested.push(id.clone());updates.insert(id,(surface,mutation.retire));
            }
            next_id=next_id.checked_add(draft_count).context("surface ID overflow")?;
            // Apply containment deltas against current parent records in the same transaction.
            for(id,parent)in reparent{
                ensure!(parent!=id,ToolError::invalid("a surface cannot parent itself"));
                let old_parents={let mut q=tx.prepare("SELECT source FROM surface_relationships WHERE workspace_id=?1 AND target=?2 AND type_id='contains'")?;q.query_map(params![workspace,id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?};
                for parent_id in old_parents.into_iter().chain((!parent.is_empty()).then_some(parent.clone())){
                    if !updates.contains_key(&parent_id){let(s,d)=read_one(&tx,workspace,&parent_id,false)?.context(ToolError::missing("parent surface not found"))?;ensure!(!d,ToolError::missing("parent surface retired"));previous.insert(parent_id.clone(),s.clone());updates.insert(parent_id.clone(),(s,false));}
                    let(s,retired)=updates.get_mut(&parent_id).context("parent missing")?;ensure!(!*retired,ToolError::invalid("parent is being retired"));s.relationships.retain(|e|e.type_id!="contains"||e.target_id!=id);
                    if parent_id==parent{s.relationships.push(StoredRelationship{target_id:id.clone(),label:"contains".into(),type_id:"contains".into(),evidence_refs:Vec::new()});}
                }
            }
            for (id,(surface,retired)) in &mut updates{
                let old=previous.get(id);
                if *retired{*surface=retire_surface(old.context("retirement missing prior record")?,actor).map_err(invalid)?;}else{stamp_lineage(std::slice::from_mut(surface),&old.into_iter().cloned().collect::<Vec<_>>(),actor).map_err(invalid)?;}
                if old.is_none(){surface.created_by=if actor=="agent"||surface.scope_state=="candidate"{"agent"}else{"user"}.into();}
                let ordinal=tx.query_row("SELECT ordinal FROM surface_records WHERE workspace_id=?1 AND id=?2",params![workspace,id],|r|unsigned(r,0)).optional()?.unwrap_or(surface_number(id).context(ToolError::invalid("invalid surface ID"))?);
                surface_db::put(&tx,workspace,surface,usize::try_from(ordinal)?,*retired,next_revision)?;
            }
            for (surface,retired) in updates.values(){if !retired{validate_record_graph(&tx,workspace,surface)?;}}
            // Moving a subtree changes the identity scope of every descendant.
            let hierarchy_changed=updates.iter().any(|(id,(s,_))| previous.get(id).is_some_and(|old| old.relationships.iter().filter(|e|e.type_id=="contains").map(|e|&e.target_id).collect::<Vec<_>>() != s.relationships.iter().filter(|e|e.type_id=="contains").map(|e|&e.target_id).collect::<Vec<_>>()));
            if hierarchy_changed {for id in updates.keys(){let descendants={let mut q=tx.prepare("WITH RECURSIVE children(id) AS (SELECT ?2 UNION SELECT e.target FROM surface_relationships e JOIN children c ON e.source=c.id WHERE e.workspace_id=?1 AND e.type_id='contains') SELECT r.id FROM children c JOIN surface_records r ON r.id=c.id AND r.workspace_id=?1 WHERE r.retired=0")?;q.query_map(params![workspace,id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?};for child in descendants{if let Some((s,false))=read_one(&tx,workspace,&child,false)?{validate_record_graph(&tx,workspace,&s)?;}}}}
            // Retirement cannot leave live incoming edges dangling.
            for(id,(_,retired))in &updates{if *retired{let linked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM surface_relationships e JOIN surface_records r ON r.workspace_id=e.workspace_id AND r.id=e.source WHERE e.workspace_id=?1 AND e.target=?2 AND r.retired=0)",params![workspace,id],|r|r.get(0))?;ensure!(!linked,ToolError::invalid("remove incoming relationships before retiring a surface"));}}
            let(total_active,change_cursor)=counts(&tx,workspace)?;ensure!(total_active<=beale_contracts::MAX_WORKSPACE_SURFACES as u64||total_active<=original_count,ToolError::rejected("surface limit reached"));
            let has_scope:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM surface_records WHERE workspace_id=?1 AND retired=0 AND scope='in_scope')",[workspace],|r|r.get(0))?;
            if !has_scope{ensure!(!Self::read_manifest(Path::new(&entry.directory)).map_err(invalid)?.rules.is_empty(),ToolError::rejected("workspace requires in-scope surfaces or authorization rules"));}
            tx.execute("UPDATE surface_workspaces SET revision=?2,next_id=?3,scope_revision=?4 WHERE workspace_id=?1",params![workspace,sql(next_revision)?,sql(next_id)?,sql(scope_revision.checked_add(u64::from(scope_changed)).context("scope revision overflow")?)?])?;
            let records=requested.into_iter().map(|id|{let(s,d)=read_one(&tx,workspace,&id,false)?.context("committed surface missing")?;record(s,d)}).collect::<Result<Vec<_>>>()?;
            let page=wire::Page{records,map_revision:next_revision,total_active,change_cursor,..Default::default()};ensure!(page.encoded_len()<=wire::MAX_PAGE_BYTES,ToolError::rejected("mutation response exceeds byte bound; use a smaller batch"));
            tx.execute("INSERT INTO surface_operation_receipts VALUES(?1,?5,?2,?3,?4)",params![workspace,request.operation_id,hash,serde_json::to_string(&page.encode_to_vec())?,target])?;
            tx.commit()?;Ok(page)
        })
    }
}
pub(super) fn scope_key(d: &StoredDefinition) -> (&str, &str, &str, &str, &str) {
    (
        &d.type_id,
        &d.locator.kind,
        &d.locator.value,
        &d.scope,
        &d.scope_state,
    )
}
fn root(db: &Connection, workspace: &str, id: &str) -> Result<String> {
    let mut current = id.to_owned();
    let mut seen = HashSet::new();
    loop {
        ensure!(
            seen.insert(current.clone()),
            ToolError::invalid("containment cycle")
        );
        let parents = {
            let mut q=db.prepare("SELECT e.source FROM surface_relationships e JOIN surface_records r ON r.workspace_id=e.workspace_id AND r.id=e.source WHERE e.workspace_id=?1 AND e.target=?2 AND e.type_id='contains' AND r.retired=0")?;
            q.query_map(params![workspace, current], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        ensure!(
            parents.len() <= 1,
            ToolError::invalid("surface has multiple parents")
        );
        match parents.into_iter().next() {
            Some(parent) => current = parent,
            None => {
                return Ok(if current == id {
                    String::new()
                } else {
                    current
                });
            }
        }
    }
}
pub(super) fn validate_record_graph(
    db: &Connection,
    workspace: &str,
    surface: &StoredSurface,
) -> Result<()> {
    ensure!(
        surface.relationships.len() <= 64,
        ToolError::invalid("too many relationships")
    );
    let mut edges = HashSet::new();
    for edge in &surface.relationships {
        ensure!(
            edge.target_id != surface.id
                && edges.insert((&edge.target_id, &edge.type_id))
                && valid_text(&edge.label, 80, false)
                && valid_optional_text(&edge.type_id, 64, false)
                && edge
                    .type_id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._".contains(&c)),
            ToolError::invalid("invalid relationship")
        );
        let active:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM surface_records WHERE workspace_id=?1 AND id=?2 AND retired=0)",params![workspace,edge.target_id],|r|r.get(0))?;
        ensure!(active, ToolError::missing("relationship target not found"));
        if edge.type_id == "contains" {
            root(db, workspace, &edge.target_id)?;
        }
    }
    let definition = surface.definition.as_ref().context("definition missing")?;
    let candidates = {
        let mut q=db.prepare("SELECT id FROM surface_records INDEXED BY surface_identity WHERE workspace_id=?1 AND retired=0 AND type_id=?2 AND locator_identity=?3 AND id<>?4")?;
        q.query_map(
            params![
                workspace,
                definition.type_id,
                locator_identity(definition),
                surface.id
            ],
            |r| r.get::<_, String>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?
    };
    let code_path = matches!(
        definition.type_id.as_str(),
        "code.module" | "code.package" | "code.file"
    ) && definition.locator.kind == "repository_path";
    for other in candidates {
        ensure!(
            code_path && root(db, workspace, &other)? != root(db, workspace, &surface.id)?,
            ToolError::invalid("surface type and locator already exist in this scope")
        );
    }
    Ok(())
}

pub(super) fn routes() -> Router<WorkspaceState> {
    use axum::routing::post;
    Router::new()
        .route(wire::QUERY_PATH, post(query))
        .route(wire::GET_PATH, post(get_records))
        .route(wire::HISTORY_PATH, post(history))
        .route(wire::MUTATE_PATH, post(mutate))
        .route(wire::CHANGES_PATH, post(changes))
}
macro_rules! endpoint {
    ($name:ident,$request:ty,$call:expr) => {
        async fn $name(
            State(state): State<WorkspaceState>,
            RoutePath(id): RoutePath<String>,
            headers: HeaderMap,
            body: Bytes,
        ) -> Result<impl axum::response::IntoResponse, StatusCode> {
            if !authorized(&headers, &state.token) {
                return Err(StatusCode::UNAUTHORIZED);
            }
            if body.len() > wire::MAX_PAGE_BYTES {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            let request: $request = checked_body(&headers, &body)?;
            let result = tokio::task::spawn_blocking(move || ($call)(&state.store, &id, request))
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .map_err(|error| failure(error).status())?;
            Ok(response(result))
        }
    };
}
endpoint!(query, wire::Query, |s: &WorkspaceStore, id: &str, r| s
    .query_surfaces(id, r));
endpoint!(
    get_records,
    wire::Get,
    |s: &WorkspaceStore, id: &str, r: wire::Get| s.get_surfaces(id, &r.ids)
);
endpoint!(
    history,
    wire::HistoryQuery,
    |s: &WorkspaceStore, id: &str, r| s.surface_history(id, r)
);
endpoint!(mutate, wire::Mutate, |s: &WorkspaceStore, id: &str, r| s
    .mutate_surfaces(id, r, "operator"));
endpoint!(
    changes,
    wire::ChangesQuery,
    |s: &WorkspaceStore, id: &str, r| s.surface_changes(id, r)
);
