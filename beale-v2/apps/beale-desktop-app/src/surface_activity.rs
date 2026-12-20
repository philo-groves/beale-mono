//! Client projection of harness activity, independently refreshed from editable state.
use crate::State;
use beale_contracts::v1::{SurfaceActivity, WorkspaceSurfaceActivity};
use prost::Message;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Cache {
    workspace: Option<Uuid>,
    request: Option<(Uuid, Uuid)>,
    updated: Option<Instant>,
    counts: HashMap<String, SurfaceActivity>,
}
impl Cache {
    pub fn has_active_subagents(&self, workspace: Option<Uuid>) -> bool {
        self.workspace == workspace
            && self
                .updated
                .is_some_and(|at| at.elapsed() <= Duration::from_secs(10))
            && self.counts.values().any(|item| item.active_subagents > 0)
    }

    pub fn count(&self, workspace: Option<Uuid>, surface: &str) -> (u32, u32) {
        if self.workspace != workspace
            || self
                .updated
                .is_none_or(|t| t.elapsed() > Duration::from_secs(10))
        {
            return (0, 0);
        }
        self.counts
            .get(surface)
            .map_or((0, 0), |v| (v.active_agents, v.active_subagents))
    }
}
pub(super) fn apply(
    state: &mut State,
    id: Uuid,
    snapshot: WorkspaceSurfaceActivity,
) -> Result<(), String> {
    if snapshot.workspace_id != id.to_string() {
        return Err("Activity workspace mismatch".into());
    }
    if snapshot.surfaces.is_none() {
        let ids = state
            .workspace_details
            .as_ref()
            .map(|d| {
                d.surfaces
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<std::collections::HashSet<_>>()
            })
            .unwrap_or_default();
        let mut counts = HashMap::new();
        for item in snapshot.activity {
            if item.active_subagents > item.active_agents || item.active_agents == 0 {
                return Err("Invalid activity counts".into());
            }
            if ids.contains(item.surface_id.as_str()) {
                counts.insert(item.surface_id.clone(), item);
            }
        }
        state.surface_activity.workspace = Some(id);
        state.surface_activity.updated = Some(Instant::now());
        state.surface_activity.counts = counts;
        return Ok(());
    }
    let surfaces = match snapshot.surfaces {
        Some(surfaces) if surfaces.revision == snapshot.revision => surfaces,
        None if snapshot.revision == state.workspace_surfaces_revision => {
            beale_contracts::v1::WorkspaceSurfaces {
                surfaces: state
                    .workspace_details
                    .as_ref()
                    .ok_or("Missing activity surfaces")?
                    .surfaces
                    .clone(),
                revision: snapshot.revision,
            }
        }
        _ => return Err("Activity revision mismatch".into()),
    };
    if surfaces.revision == 0
        || surfaces.surfaces.len() > beale_contracts::MAX_WORKSPACE_SURFACES
        || snapshot.activity.len() > beale_contracts::MAX_WORKSPACE_SURFACES
    {
        return Err("Invalid activity snapshot".into());
    }
    let mut counts = HashMap::new();
    for item in snapshot.activity {
        if item.active_subagents > item.active_agents
            || item.active_agents == 0
            || !surfaces.surfaces.iter().any(|s| s.id == item.surface_id)
            || counts.insert(item.surface_id.clone(), item).is_some()
        {
            return Err("Invalid surface activity".into());
        }
    }
    // Adopt agent-created/edited nodes only when there is no operator draft.
    if state.workspace_save_busy.is_none()
        && !state.workspace_details_loading
        && state.workspace_surface_dialog_scope.is_none()
        && state.workspace_surface_connecting.is_none()
        && state.workspace_surface_relationship_target.is_none()
        && state.workspace_surface_delete_index.is_none()
        && let Some(details) = state.workspace_details.as_mut()
        && state.workspace_surface_edits == details.surfaces
        && surfaces.revision > state.workspace_surfaces_revision
    {
        state.workspace_surface_edits = surfaces.surfaces.clone();
        details.surfaces = surfaces.surfaces;
        state.workspace_surfaces_revision = surfaces.revision;
        crate::surface_canvas::sync(state);
    }
    state.surface_activity.workspace = Some(id);
    state.surface_activity.updated = Some(Instant::now());
    state.surface_activity.counts = counts;
    Ok(())
}
pub(crate) fn start_load(state: &mut State, id: Uuid) {
    if state.surface_activity.request.is_some() {
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let request_id = Uuid::new_v4();
    let revision = state.workspace_surfaces_revision;
    let cursor = state.workspace_surface_cursor;
    state.surface_activity.request = Some((id, request_id));
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = crate::workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Activity runtime unavailable".to_owned())?;
            runtime.block_on(async {
                let token = crate::provider_auth::authenticated_token(&client, addr).await?;
                let path = beale_contracts::WORKSPACE_SURFACE_ACTIVITY_PATH
                    .replace("{id}", &id.to_string());
                let mut response = client
                    .get(format!("http://{addr}{path}"))
                    .query(&[
                        ("revision", revision.to_string()),
                        ("counts_only", "true".into()),
                    ])
                    .bearer_auth(token)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                    .map_err(|_| "Activity unavailable".to_owned())?;
                if !response.status().is_success()
                    || response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        != Some(beale_contracts::PROTOBUF_CONTENT_TYPE)
                {
                    return Err("Activity unavailable".to_owned());
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| "Activity read failed".to_owned())?
                {
                    if bytes.len() + chunk.len() > beale_contracts::MAX_WORKSPACE_DOCUMENT_BYTES {
                        return Err("Activity snapshot too large".to_owned());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let snapshot = WorkspaceSurfaceActivity::decode(bytes.as_slice())
                    .map_err(|_| "Invalid activity response".to_owned())?;
                let changes = if snapshot.revision != revision {
                    Some(crate::surface_transport::updates(&client, addr, id, cursor).await?)
                } else {
                    None
                };
                Ok((snapshot, changes))
            })
        })();
        handle.update(move |state, _| {
            if state.workspace_id != Some(id)
                || state.surface_activity.request != Some((id, request_id))
            {
                return;
            }
            state.surface_activity.request = None;
            if result
                .and_then(|(snapshot, changes)| {
                    if let Some(changes) = changes {
                        crate::surface_transport::apply_updates(state, changes);
                    }
                    apply(state, id, snapshot)
                })
                .is_err()
            {
                state.surface_activity.counts.clear();
                state.surface_activity.updated = None;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::{WorkspaceDetails, WorkspaceSurface, WorkspaceSurfaces};
    fn snapshot(id: Uuid) -> WorkspaceSurfaceActivity {
        WorkspaceSurfaceActivity {
            revision: 2,
            workspace_id: id.to_string(),
            surfaces: Some(WorkspaceSurfaces {
                surfaces: vec![WorkspaceSurface {
                    id: "S1".into(),
                    ..Default::default()
                }],
                revision: 2,
            }),
            activity: vec![SurfaceActivity {
                surface_id: "S1".into(),
                active_agents: 3,
                active_subagents: 2,
            }],
        }
    }
    #[test]
    fn activity_updates_clean_graphs_without_overwriting_drafts_and_expires() {
        let id = Uuid::new_v4();
        let mut state = State {
            workspace_id: Some(id),
            workspace_details: Some(WorkspaceDetails::default()),
            ..State::default()
        };
        apply(&mut state, id, snapshot(id)).unwrap();
        assert_eq!(state.workspace_surface_edits.len(), 1);
        assert_eq!(state.workspace_surfaces_revision, 2);
        assert_eq!(state.surface_activity.count(Some(id), "S1"), (3, 2));
        assert!(state.surface_activity.has_active_subagents(Some(id)));
        assert!(
            !state
                .surface_activity
                .has_active_subagents(Some(Uuid::new_v4()))
        );
        assert_eq!(
            state.surface_activity.count(Some(Uuid::new_v4()), "S1"),
            (0, 0)
        );
        let mut unchanged = snapshot(id);
        unchanged.surfaces = None;
        apply(&mut state, id, unchanged).unwrap();
        assert_eq!(state.surface_activity.count(Some(id), "S1"), (3, 2));
        state.workspace_surface_edits.clear();
        apply(&mut state, id, snapshot(id)).unwrap();
        assert!(state.workspace_surface_edits.is_empty());
        state.surface_activity.updated = Some(Instant::now() - Duration::from_secs(11));
        assert_eq!(state.surface_activity.count(Some(id), "S1"), (0, 0));
        assert!(!state.surface_activity.has_active_subagents(Some(id)));
        let mut bad = snapshot(id);
        bad.activity[0].active_subagents = 4;
        assert!(apply(&mut state, id, bad).is_err());
        assert!(apply(&mut state, id, snapshot(Uuid::new_v4())).is_err());
    }
}
