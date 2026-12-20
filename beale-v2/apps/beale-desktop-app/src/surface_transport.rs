//! Bounded surface transport. Local drafts are compared with their original record revisions.
use beale_contracts::{
    surfaces as wire,
    v1::{WorkspaceSurface, WorkspaceSurfaceInput},
};
use prost::Message;
use reqwest::Client;
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
};
use uuid::Uuid;
#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub surfaces: Vec<WorkspaceSurface>,
    pub revisions: HashMap<String, u64>,
    pub revision: u64,
    pub cursor: u64,
    pub total: u64,
}
pub(crate) async fn post<Q: Message, R: Message + Default>(
    client: &Client,
    addr: SocketAddr,
    id: Uuid,
    path: &str,
    request: Q,
) -> Result<R, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let mut response = client
        .post(format!(
            "http://{addr}{}",
            path.replace("{id}", &id.to_string())
        ))
        .bearer_auth(token)
        .header(
            reqwest::header::CONTENT_TYPE,
            beale_contracts::PROTOBUF_CONTENT_TYPE,
        )
        .body(request.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Surface connection failed".to_owned())?;
    if !response.status().is_success() {
        return Err(if response.status() == reqwest::StatusCode::CONFLICT {
            "A surface changed elsewhere. Your draft is retained; reload to resolve the conflict."
                .into()
        } else {
            format!("Surface operation failed ({})", response.status())
        });
    }
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some(beale_contracts::PROTOBUF_CONTENT_TYPE)
    {
        return Err("Invalid surface response type".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Surface response interrupted".to_owned())?
    {
        if bytes.len() + chunk.len() > wire::MAX_PAGE_BYTES + 1024 {
            return Err("Surface response exceeds bound".into());
        }
        bytes.extend(chunk);
    }
    R::decode(bytes.as_slice()).map_err(|_| "Invalid surface response".into())
}
pub(crate) async fn load(client: &Client, addr: SocketAddr, id: Uuid) -> Result<Snapshot, String> {
    let mut snapshot = Snapshot::default();
    let mut after = String::new();
    loop {
        let page: wire::Page = post(
            client,
            addr,
            id,
            wire::QUERY_PATH,
            wire::Query {
                limit: 100,
                after_id: after,
                map_revision: snapshot.revision,
                include_relationships: true,
                ..Default::default()
            },
        )
        .await?;
        if page.map_revision == 0 {
            return Err("Invalid surface revision".into());
        }
        snapshot.revision = page.map_revision;
        snapshot.cursor = page.change_cursor;
        snapshot.total = page.total_active;
        for record in page.records {
            let surface = record.surface.ok_or("Missing surface")?;
            if record.revision == 0
                || record.retired
                || snapshot
                    .revisions
                    .insert(surface.id.clone(), record.revision)
                    .is_some()
            {
                return Err("Invalid surface page".into());
            }
            snapshot.surfaces.push(surface);
        }
        if snapshot.surfaces.len() > beale_contracts::MAX_WORKSPACE_SURFACES {
            return Err("Surface count exceeds bound".into());
        }
        after = page.next_after_id;
        if after.is_empty() {
            return Ok(snapshot);
        }
    }
}
pub(crate) fn changes(
    before: &[WorkspaceSurface],
    after: &[WorkspaceSurface],
    revisions: &HashMap<String, u64>,
) -> Result<Vec<wire::Mutation>, String> {
    let prior = before
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect::<HashMap<_, _>>();
    let retained = after.iter().map(|s| s.id.as_str()).collect::<HashSet<_>>();
    let mut commands = Vec::new();
    for surface in after {
        if prior.get(surface.id.as_str()).is_some_and(|old| {
            old.definition == surface.definition && old.relationships == surface.relationships
        }) {
            continue;
        }
        let expected = if prior.contains_key(surface.id.as_str()) {
            *revisions
                .get(&surface.id)
                .ok_or("Missing record revision; reload before saving")?
        } else {
            0
        };
        commands.push(wire::Mutation {
            surface: Some(WorkspaceSurfaceInput {
                id: surface.id.clone(),
                definition: surface.definition.clone(),
                relationships: surface.relationships.clone(),
            }),
            expected_surface_revision: expected,
            ..Default::default()
        });
    }
    for surface in before.iter().filter(|s| !retained.contains(s.id.as_str())) {
        commands.push(wire::Mutation {
            surface: Some(WorkspaceSurfaceInput {
                id: surface.id.clone(),
                ..Default::default()
            }),
            expected_surface_revision: *revisions
                .get(&surface.id)
                .ok_or("Missing record revision")?,
            retire: true,
            ..Default::default()
        });
    }
    Ok(commands)
}
pub(crate) async fn save(
    client: &Client,
    addr: SocketAddr,
    id: Uuid,
    mutations: Vec<wire::Mutation>,
) -> Result<Snapshot, String> {
    if mutations.len() > wire::MAX_BATCH {
        let job_id = Uuid::new_v4().to_string();
        let mut job: wire::Job = post(
            client,
            addr,
            id,
            wire::JOBS_PATH,
            wire::JobCommand {
                job_id: job_id.clone(),
                action: "create".into(),
                mutations,
            },
        )
        .await?;
        while job.status == "ready" {
            let message = format!(
                "Saving surfaces: {} / {} committed",
                job.completed, job.total
            );
            let progress = job.clone();
            if let Some(handle) = crate::AUTH_HANDLE.get() {
                handle.update(move |state, _| {
                    if state.workspace_id == Some(id) {
                        state.workspace_save_message = message;
                        state.workspace_surface_job = Some(progress);
                    }
                });
            }
            job = post(
                client,
                addr,
                id,
                wire::JOBS_PATH,
                wire::JobCommand {
                    job_id: job_id.clone(),
                    action: "advance".into(),
                    ..Default::default()
                },
            )
            .await
            .map_err(|error| {
                format!("{error} Bulk job {job_id} remains saved on the app-server.")
            })?;
        }
        if job.status != "completed" {
            return Err(format!(
                "{} of {} records committed. {} Job {}",
                job.completed, job.total, job.error, job.job_id
            ));
        }
    } else if !mutations.is_empty() {
        let _: wire::Page = post(
            client,
            addr,
            id,
            wire::MUTATE_PATH,
            wire::Mutate {
                operation_id: Uuid::new_v4().to_string(),
                mutations,
            },
        )
        .await?;
    }
    load(client, addr, id).await
}

pub(crate) async fn updates(
    client: &Client,
    addr: SocketAddr,
    id: Uuid,
    cursor: u64,
) -> Result<wire::Changes, String> {
    let mut accumulated = wire::Changes {
        next_sequence: cursor,
        ..Default::default()
    };
    for _ in 0..100 {
        let page: wire::Changes = post(
            client,
            addr,
            id,
            wire::CHANGES_PATH,
            wire::ChangesQuery {
                after_sequence: accumulated.next_sequence,
                limit: 100,
            },
        )
        .await?;
        accumulated.records.extend(page.records);
        accumulated.next_sequence = page.next_sequence;
        accumulated.map_revision = page.map_revision;
        accumulated.more = page.more;
        if !page.more {
            break;
        }
    }
    Ok(accumulated)
}
pub(crate) fn apply_updates(state: &mut crate::State, page: wire::Changes) {
    if state.workspace_surface_loading
        || state.workspace_save_busy.is_some()
        || state.workspace_details_loading
        || state.workspace_surface_dialog_scope.is_some()
    {
        return;
    }
    let Some(details) = state.workspace_details.as_mut() else {
        return;
    };
    if state.workspace_surface_edits != details.surfaces {
        return;
    }
    let mut indices = details
        .surfaces
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect::<HashMap<_, _>>();
    let mut retired = HashSet::new();
    for record in page.records {
        let Some(surface) = record.surface else {
            continue;
        };
        if record.retired {
            retired.insert(surface.id.clone());
            state.workspace_surface_revisions.remove(&surface.id);
        } else {
            state
                .workspace_surface_revisions
                .insert(surface.id.clone(), record.revision);
            if let Some(i) = indices.get(&surface.id) {
                details.surfaces[*i] = surface;
            } else {
                indices.insert(surface.id.clone(), details.surfaces.len());
                details.surfaces.push(surface);
            }
        }
    }
    details.surfaces.retain(|s| !retired.contains(&s.id));
    state.workspace_surface_edits = details.surfaces.clone();
    state.workspace_surface_cursor = page.next_sequence;
    if !page.more {
        state.workspace_surfaces_revision = page.map_revision;
    }
    crate::surface_canvas::sync(state);
}

pub(crate) fn load_history(state: &mut crate::State, surface_id: String) {
    let Some(id) = state.workspace_id else { return };
    let Some(revision) = state.workspace_surface_revisions.get(&surface_id).copied() else {
        return;
    };
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    if state
        .workspace_surface_edits
        .iter()
        .find(|s| s.id == surface_id)
        .is_some_and(|s| s.lineage.last().is_some_and(|r| r.number == revision))
    {
        return;
    }
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = crate::workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "History runtime unavailable".to_owned())?;
            runtime.block_on(post::<_, wire::HistoryPage>(
                &client,
                addr,
                id,
                wire::HISTORY_PATH,
                wire::HistoryQuery {
                    id: surface_id.clone(),
                    after_revision: revision.saturating_sub(5),
                    limit: 5,
                },
            ))
        })();
        handle.update(move |state, _| {
            if state.workspace_id != Some(id)
                || state.workspace_surface_revisions.get(&surface_id) != Some(&revision)
            {
                return;
            }
            match result {
                Ok(page) => {
                    if let Some(s) = state
                        .workspace_details
                        .as_mut()
                        .and_then(|d| d.surfaces.iter_mut().find(|s| s.id == surface_id))
                    {
                        s.lineage = page.revisions.clone();
                    }
                    if let Some(s) = state
                        .workspace_surface_edits
                        .iter_mut()
                        .find(|s| s.id == surface_id)
                    {
                        s.lineage = page.revisions;
                    }
                }
                Err(error) => state.workspace_save_error = error,
            }
        });
    });
}

pub(crate) async fn initial(
    client: &Client,
    addr: SocketAddr,
    id: Uuid,
) -> Result<Snapshot, String> {
    let page: wire::Page = post(
        client,
        addr,
        id,
        wire::QUERY_PATH,
        wire::Query {
            limit: 100,
            roots_only: true,
            include_relationships: true,
            ..Default::default()
        },
    )
    .await?;
    let mut result = Snapshot {
        revision: page.map_revision,
        cursor: page.change_cursor,
        total: page.total_active,
        ..Default::default()
    };
    for record in page.records {
        let surface = record.surface.ok_or("Missing surface")?;
        result.revisions.insert(surface.id.clone(), record.revision);
        result.surfaces.push(surface);
    }
    Ok(result)
}
pub(crate) fn start_background_load(state: &mut crate::State, id: Uuid, generation: u64) {
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.workspace_surface_loading = true;
    state.workspace_save_message = "Loading remaining map records…".into();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = crate::workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Map runtime unavailable".to_owned())?;
            runtime.block_on(load(&client, addr, id))
        })();
        handle.update(move |state, _| {
            if state.workspace_id != Some(id) || state.workspace_details_generation != generation {
                return;
            }
            match result {
                Ok(snapshot) => {
                    let Some(details) = state.workspace_details.as_mut() else {
                        return;
                    };
                    let original = details
                        .surfaces
                        .iter()
                        .map(|s| (s.id.as_str(), s))
                        .collect::<HashMap<_, _>>();
                    let retained = state
                        .workspace_surface_edits
                        .iter()
                        .map(|s| s.id.as_str())
                        .collect::<HashSet<_>>();
                    let removed = original
                        .keys()
                        .filter(|id| !retained.contains(**id))
                        .map(|id| (*id).to_owned())
                        .collect::<HashSet<_>>();
                    let drafts = state
                        .workspace_surface_edits
                        .iter()
                        .filter(|s| original.get(s.id.as_str()).is_none_or(|old| **old != **s))
                        .cloned()
                        .collect::<Vec<_>>();
                    let old_revisions = state.workspace_surface_revisions.clone();
                    state.workspace_surface_revisions = snapshot.revisions;
                    state.workspace_surface_cursor = snapshot.cursor;
                    state.workspace_surfaces_revision = snapshot.revision;
                    details.surfaces = snapshot.surfaces;
                    state.workspace_surface_edits = details.surfaces.clone();
                    state
                        .workspace_surface_edits
                        .retain(|s| !removed.contains(&s.id));
                    for draft in drafts {
                        if let Some(revision) = old_revisions.get(&draft.id) {
                            state
                                .workspace_surface_revisions
                                .insert(draft.id.clone(), *revision);
                        }
                        if let Some(record) = state
                            .workspace_surface_edits
                            .iter_mut()
                            .find(|s| s.id == draft.id)
                        {
                            *record = draft;
                        } else {
                            state.workspace_surface_edits.push(draft);
                        }
                    }
                    state.workspace_surface_loading = false;
                    state.workspace_save_message.clear();
                    crate::surface_canvas::sync(state);
                }
                Err(error) => {
                    state.workspace_save_error =
                        format!("Map loading failed: {error} Reload the workspace to retry.");
                    state.workspace_save_message.clear();
                }
            }
        });
    });
}

pub(crate) fn cancel_job(state: &mut crate::State) {
    control_job(state, false)
}
pub(crate) fn resume_job(state: &mut crate::State) {
    control_job(state, true)
}
fn control_job(state: &mut crate::State, resume: bool) {
    let (Some(id), Some(job), Some(handle)) = (
        state.workspace_id,
        state.workspace_surface_job.clone(),
        crate::AUTH_HANDLE.get().cloned(),
    ) else {
        return;
    };
    if resume && state.workspace_save_busy.is_some() {
        return;
    }
    if resume {
        state.workspace_save_busy = Some(crate::workspace_view::WorkspaceTab::Surfaces);
    }
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = crate::workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Bulk runtime unavailable".to_owned())?;
            runtime.block_on(async {
                let mut job: wire::Job = post(
                    &client,
                    addr,
                    id,
                    wire::JOBS_PATH,
                    wire::JobCommand {
                        job_id: job.job_id,
                        action: if resume { "status" } else { "cancel" }.into(),
                        ..Default::default()
                    },
                )
                .await?;
                while resume && job.status == "ready" {
                    job = post(
                        &client,
                        addr,
                        id,
                        wire::JOBS_PATH,
                        wire::JobCommand {
                            job_id: job.job_id,
                            action: "advance".into(),
                            ..Default::default()
                        },
                    )
                    .await?;
                }
                if resume && job.status != "completed" {
                    return Err(format!(
                        "Bulk edit {}: {} / {} committed. {}",
                        job.status, job.completed, job.total, job.error
                    ));
                }
                let snapshot = if resume {
                    Some(load(&client, addr, id).await?)
                } else {
                    None
                };
                Ok::<_, String>((job, snapshot))
            })
        })();
        handle.update(move |state, _| {
            if state.workspace_id != Some(id) {
                return;
            }
            match result {
                Ok((job, snapshot)) => {
                    state.workspace_surface_job = Some(job);
                    if let Some(snapshot) = snapshot {
                        state.finish_workspace_save(
                            id,
                            crate::workspace_view::WorkspaceTab::Surfaces,
                            Ok(crate::WorkspaceSaveResult::Surfaces(snapshot)),
                        );
                    } else {
                        state.workspace_save_message =
                            "Bulk edit cancelled; committed batches are retained.".into();
                    }
                }
                Err(error) => {
                    if resume {
                        state.workspace_save_busy = None;
                    }
                    state.workspace_save_error = error;
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drafts_use_individual_revisions_and_never_rewrite_untouched_surfaces() {
        let a = WorkspaceSurface {
            id: "S1".into(),
            definition: Some(beale_contracts::v1::SurfaceDefinition {
                name: "Example A".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let b = WorkspaceSurface {
            id: "S2".into(),
            ..a.clone()
        };
        let mut edited = a.clone();
        edited.definition.as_mut().unwrap().description = "Example edit".into();
        let delta = changes(
            &[a.clone(), b.clone()],
            &[edited, b],
            &HashMap::from([("S1".into(), 7), ("S2".into(), 4)]),
        )
        .unwrap();
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0].expected_surface_revision, 7);
        assert_eq!(delta[0].surface.as_ref().unwrap().id, "S1");
        assert!(changes(&[a], &[], &HashMap::new()).is_err());
    }
}
