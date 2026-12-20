//! Small runtime projections; history and display metadata never enter authorization reads.
use super::*;
use anyhow::Result;
use surface_db::meta;

#[derive(Default)]
pub(super) struct ScopeCache(pub std::collections::HashMap<String, (String, String)>);
impl WorkspaceStore {
    pub fn cached_scope_context(
        &self,
        id: &str,
        compile: impl FnOnce(WorkspaceDetails) -> Result<String>,
    ) -> Result<String> {
        let entry = self.entry(id).map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        let descriptor = Self::descriptor(&entry).map_err(WorkspaceError::tool_boundary)?;
        let guidance = Self::guidance(&entry).map_err(WorkspaceError::tool_boundary)?;
        let mut cache = self
            .scope_cache
            .lock()
            .map_err(|_| anyhow::anyhow!("scope cache unavailable"))?;
        self.db.with_connection(|db|{
            let tx=db.transaction()?;
            let key=serde_json::to_string(&(meta(&tx,id)?.2,&guidance,&descriptor.rules,descriptor.foundation_revision))?;
            if let Some((previous,context))=cache.0.get(id).filter(|(previous,_)|previous==&key){let _=previous;return Ok(context.clone());}
            let mut query=tx.prepare("SELECT id,type_id,locator_kind,locator,scope,scope_state FROM surface_records WHERE workspace_id=?1 AND retired=0 ORDER BY number")?;
            let surfaces=query.query_map([id],|r|{let scope:String=r.get(4)?;let state:String=r.get(5)?;Ok(WorkspaceSurface{id:r.get(0)?,definition:Some(SurfaceDefinition{type_id:r.get(1)?,locator:Some(SurfaceLocator{kind:r.get(2)?,value:r.get(3)?}),scope:if scope=="in_scope"{SurfaceScope::InScope}else{SurfaceScope::OutOfScope} as i32,scope_state:match state.as_str(){"approved"=>SurfaceScopeState::Approved,"candidate"=>SurfaceScopeState::Candidate,_=>SurfaceScopeState::Unknown} as i32,..Default::default()}),..Default::default()})})?.collect::<Result<Vec<_>,_>>()?;
            drop(query);tx.commit()?;
            let context=compile(WorkspaceDetails{summary:Some(summary(&entry,Vec::new())),guidance,rules:descriptor.rules,surfaces})?;
            // Bound host cache by workspace count; eviction only causes recompilation.
            if cache.0.len()>=32{cache.0.clear();}cache.0.insert(id.into(),(key,context.clone()));Ok(context)
        })
    }
    pub fn surface_activity_projection(
        &self,
        id: &str,
        revision: u64,
    ) -> Result<(u64, HashSet<String>, Option<WorkspaceSurfaces>)> {
        let entry = self.entry(id).map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let current = meta(&tx, id)?.0;
            let ids = {
                let mut q = tx.prepare(
                    "SELECT id FROM surface_records WHERE workspace_id=?1 AND retired=0",
                )?;
                q.query_map([id], |r| r.get(0))?
                    .collect::<Result<HashSet<String>, _>>()?
            };
            let surfaces = if current != revision && revision != u64::MAX {
                Some(WorkspaceSurfaces {
                    revision: current,
                    surfaces: surface_db::read_all(&tx, id, false, false)?
                        .into_iter()
                        .map(surface_dto)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(WorkspaceError::tool_boundary)?,
                })
            } else {
                None
            };
            tx.commit()?;
            Ok((current, ids, surfaces))
        })
    }
    pub fn surface_revision_for_host(&self, id: &str) -> Result<u64> {
        let entry = self.entry(id).map_err(WorkspaceError::tool_boundary)?;
        self.ensure_surfaces(&entry)
            .map_err(WorkspaceError::tool_boundary)?;
        self.db.with_connection(|db| Ok(meta(db, id)?.0))
    }
}
