//! Ephemeral, harness-owned footprints. No model tools or workspace assignments.
use super::{
    SessionState,
    http::{authorized, response},
    runner::Journal,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use beale_contracts::runner::{Assignment, Lease};
use beale_contracts::v1::{SurfaceActivity, WorkspaceSurfaceActivity};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock, Weak},
};

type Identity = (String, String, String);
#[derive(Clone)]
enum Lifetime {
    Session(Weak<()>),
    Worker(Lease),
}
struct Footprint {
    identity: Identity,
    lifetime: Lifetime,
    surfaces: HashSet<String>,
}
#[derive(Default)]
struct Entries {
    sessions: HashMap<(String, String), Weak<()>>,
    actors: HashMap<String, Footprint>,
}
#[derive(Default)]
pub(super) struct Activity {
    journal: OnceLock<Journal>,
    entries: Mutex<Entries>,
}
impl Activity {
    pub fn attach(&self, journal: Journal) -> anyhow::Result<()> {
        self.journal
            .set(journal)
            .map_err(|_| anyhow::anyhow!("surface activity journal already attached"))
    }
    #[cfg(test)]
    pub fn new(journal: Journal) -> Self {
        let activity = Self::default();
        activity.attach(journal).unwrap();
        activity
    }
    pub fn start_session(&self, workspace: &str, session: &str) -> Arc<()> {
        let alive = Arc::new(());
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.sessions.retain(|_, token| token.strong_count() > 0);
        entries.actors.retain(|_, actor| {
            !(matches!(actor.lifetime, Lifetime::Session(_))
                && actor.identity.0 == workspace
                && actor.identity.1 == session)
        });
        entries
            .sessions
            .insert((workspace.into(), session.into()), Arc::downgrade(&alive));
        alive
    }
    fn active(&self, actor: &Footprint, now: u64) -> bool {
        match &actor.lifetime {
            Lifetime::Session(token) => token.strong_count() > 0,
            Lifetime::Worker(lease) => self.journal.get().is_some_and(|journal| {
                journal
                    .surface_actor_active(lease, &actor.identity.0, now)
                    .unwrap_or(false)
            }),
        }
    }
    pub fn touch(
        &self,
        workspace: &str,
        session: &str,
        agent: &str,
        assignment: Option<&Assignment>,
        surface: &str,
    ) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .actors
            .retain(|_, actor| self.active(actor, super::runner::now()));
        let (key, lifetime) = if let Some(assignment) = assignment {
            if assignment.workspace_id != workspace
                || assignment.session_id != session
                || assignment.agent_id != agent
            {
                return;
            }
            (
                format!(
                    "worker:{}:{}",
                    assignment.lease.assignment_id, assignment.lease.epoch
                ),
                Lifetime::Worker(assignment.lease.clone()),
            )
        } else {
            let Some(token) = entries
                .sessions
                .get(&(workspace.into(), session.into()))
                .filter(|t| t.strong_count() > 0)
            else {
                return;
            };
            (
                format!("session:{workspace}:{session}:{agent}"),
                Lifetime::Session(token.clone()),
            )
        };
        let actor = entries.actors.entry(key).or_insert_with(|| Footprint {
            identity: (workspace.into(), session.into(), agent.into()),
            lifetime,
            surfaces: HashSet::new(),
        });
        // Match the canonical workspace surface bound.
        if actor.surfaces.len() < beale_contracts::MAX_WORKSPACE_SURFACES {
            actor.surfaces.insert(surface.into());
        }
    }
    pub(crate) fn counts(
        &self,
        workspace: &str,
        ids: &HashSet<&str>,
        now: u64,
    ) -> Vec<SurfaceActivity> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.actors.retain(|_, actor| self.active(actor, now));
        let mut surfaces: BTreeMap<String, HashMap<&Identity, bool>> = BTreeMap::new();
        for actor in entries
            .actors
            .values()
            .filter(|a| a.identity.0 == workspace)
        {
            for id in actor.surfaces.iter().filter(|id| ids.contains(id.as_str())) {
                let subagent = matches!(actor.lifetime, Lifetime::Worker(_));
                surfaces
                    .entry(id.clone())
                    .or_default()
                    .entry(&actor.identity)
                    .and_modify(|worker| *worker |= subagent)
                    .or_insert(subagent);
            }
        }
        surfaces
            .into_iter()
            .map(|(surface_id, agents)| SurfaceActivity {
                surface_id,
                active_agents: agents.len().min(u32::MAX as usize) as u32,
                active_subagents: agents
                    .values()
                    .filter(|worker| **worker)
                    .count()
                    .min(u32::MAX as usize) as u32,
            })
            .collect()
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cursor {
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    counts_only: bool,
}

pub(super) async fn snapshot(
    State(state): State<SessionState>,
    Path(id): Path<String>,
    Query(cursor): Query<Cursor>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    super::parse_id(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    if !super::features::applies(&state.db, beale_surfaces::FEATURE_ID, &id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if !state.workspaces.contains(&id)? {
        return Err(StatusCode::NOT_FOUND);
    }
    let snapshot = tokio::task::spawn_blocking(move || {
        let (revision, ids, surfaces) = state
            .workspaces
            .surface_activity_projection(
                &id,
                if cursor.counts_only {
                    u64::MAX
                } else {
                    cursor.revision
                },
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let ids = ids.iter().map(String::as_str).collect();
        let activity = state
            .surface_activity
            .counts(&id, &ids, super::runner::now());
        Ok::<_, StatusCode>(WorkspaceSurfaceActivity {
            revision,
            workspace_id: id,
            surfaces,
            activity,
        })
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(response(snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn snapshots_require_auth_scope_and_registered_workspace() {
        use axum::{
            Router,
            body::{Body, to_bytes},
            http::Request,
            routing::get,
        };
        use prost::Message;
        use tower::ServiceExt;
        let root = std::env::temp_dir().join(format!(
            "beale-surface-activity-example-{}",
            uuid::Uuid::new_v4()
        ));
        let store = beale_workspaces::WorkspaceStore::at(root.join("host")).unwrap();
        let create = beale_workspaces::router("example-token".into(), store.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(beale_contracts::WORKSPACES_PATH)
                    .header("authorization", "Bearer example-token")
                    .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                    .body(Body::from(
                        beale_contracts::v1::CreateWorkspaceRequest {
                            name: "Example workspace".into(),
                            directory: root.join("workspace").to_string_lossy().into_owned(),
                            rules: vec!["Use synthetic inputs only.".into()],
                            ..Default::default()
                        }
                        .encode_to_vec(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create.status(), StatusCode::CREATED);
        let workspace = beale_contracts::v1::WorkspaceSummary::decode(
            to_bytes(create.into_body(), 65536).await.unwrap(),
        )
        .unwrap();
        let state = crate::build_state("example-token".into(), store).unwrap();
        let alive = state
            .surface_activity
            .start_session(&workspace.id, "session-example");
        let definitions = beale_surfaces::definitions();
        let plugins = HashSet::new();
        let redactor = beale_tools::Redactor::new(Vec::new());
        let runtime = crate::tool_runtime::ToolRuntime {
            question_assignment: None,
            state: &state,
            surface_assignment: None,
            workspace_id: &workspace.id,
            session_id: "session-example",
            current_user_prompt: None,
            agent_id: "main",
            agent_role: "main",
            workspace: std::path::Path::new(&workspace.directory),
            review: crate::tool_runtime::ReviewTarget {
                provider: beale_providers::Provider::OpenAi,
                mode: beale_providers::AuthMode::ApiKey,
                model: "example-model",
            },
            review_history: &[],
            definitions: &definitions,
            callable_plugins: &plugins,
            redactor: &redactor,
            mutation_lock: None,
            progress: None,
        };
        let created=runtime.execute("call-example",beale_surfaces::ADD,Ok(serde_json::json!({"definition":{"type_id":"other","locator":{"kind":"freeform","value":"Synthetic entity"},"scope":"in_scope"}})),crate::tool_runtime::Approval { reviewed: true, ..Default::default() },&[],&mut None).await;
        assert!(!created.is_error, "{}", created.output);
        let read = runtime
            .execute(
                "read-example",
                beale_surfaces::GET,
                Ok(serde_json::json!({"id":"S1"})),
                crate::tool_runtime::Approval {
                    reviewed: true,
                    ..Default::default()
                },
                &[],
                &mut None,
            )
            .await;
        assert!(!read.is_error);
        let failed = runtime
            .execute(
                "missing-example",
                beale_surfaces::GET,
                Ok(serde_json::json!({"id":"S2"})),
                crate::tool_runtime::Approval {
                    reviewed: true,
                    ..Default::default()
                },
                &[],
                &mut None,
            )
            .await;
        assert!(failed.is_error);
        let app = Router::new()
            .route(
                beale_contracts::WORKSPACE_SURFACE_ACTIVITY_PATH,
                get(snapshot),
            )
            .with_state(state.clone());
        let request = |id: &str, auth: bool| {
            let mut request = Request::builder()
                .uri(beale_contracts::WORKSPACE_SURFACE_ACTIVITY_PATH.replace("{id}", id));
            if auth {
                request = request.header("authorization", "Bearer example-token");
            }
            request.body(Body::empty()).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(&workspace.id, false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(&uuid::Uuid::new_v4().to_string(), true))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        let reply = app
            .clone()
            .oneshot(request(&workspace.id, true))
            .await
            .unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body =
            WorkspaceSurfaceActivity::decode(to_bytes(reply.into_body(), 65536).await.unwrap())
                .unwrap();
        assert_eq!(body.workspace_id, workspace.id);
        assert_eq!(body.activity.len(), 1);
        assert_eq!(body.activity[0].surface_id, "S1");
        assert_eq!(body.activity[0].active_agents, 1);
        assert_eq!(body.activity[0].active_subagents, 0);
        drop(alive);
        assert!(
            state
                .surface_activity
                .counts(
                    &workspace.id,
                    &HashSet::from(["S1"]),
                    super::super::runner::now()
                )
                .is_empty()
        );
        assert!(body.surfaces.is_some());
        let unchanged = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "{}?revision={}",
                        beale_contracts::WORKSPACE_SURFACE_ACTIVITY_PATH
                            .replace("{id}", &workspace.id),
                        body.revision
                    ))
                    .header("authorization", "Bearer example-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let unchanged =
            WorkspaceSurfaceActivity::decode(to_bytes(unchanged.into_body(), 65536).await.unwrap())
                .unwrap();
        assert_eq!(unchanged.revision, body.revision);
        assert!(unchanged.surfaces.is_none());

        state
            .db
            .set_feature_enabled(beale_surfaces::FEATURE_ID, false)
            .unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(&workspace.id, true))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        state
            .db
            .set_feature_enabled(beale_surfaces::FEATURE_ID, true)
            .unwrap();
        state
            .db
            .set_extension_scope("feature", beale_surfaces::FEATURE_ID, false, &[])
            .unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(&workspace.id, true))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        drop((app, state));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn footprints_are_distinct_scoped_and_end_with_the_turn() {
        let root =
            std::env::temp_dir().join(format!("beale-activity-example-{}", uuid::Uuid::new_v4()));
        let db = beale_storage::HostDatabase::open(&root).unwrap();
        let activity = Activity::new(Journal::open(db).unwrap());
        let first = activity.start_session("workspace-example", "session-a");
        let second = activity.start_session("workspace-example", "session-b");
        let other = activity.start_session("workspace-other", "session-a");
        let ids = HashSet::from(["S1", "S2"]);
        for _ in 0..3 {
            activity.touch("workspace-example", "session-a", "main", None, "S1");
        }
        activity.touch("workspace-example", "session-b", "main", None, "S1");
        activity.touch("workspace-example", "session-a", "main", None, "S2");
        activity.touch("workspace-other", "session-a", "main", None, "S1");
        let counts = activity.counts("workspace-example", &ids, 1);
        assert_eq!(counts[0].active_agents, 2);
        assert_eq!(counts[0].active_subagents, 0);
        assert_eq!(counts[1].active_agents, 1);
        drop(first);
        let counts = activity.counts("workspace-example", &ids, 1);
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[0].active_agents, 1);
        assert!(
            activity
                .counts("workspace-example", &HashSet::new(), 1)
                .is_empty()
        );
        drop(second);
        assert!(activity.counts("workspace-example", &ids, 1).is_empty());
        let resumed = activity.start_session("workspace-example", "session-a");
        assert!(activity.counts("workspace-example", &ids, 1).is_empty());
        drop((resumed, other, activity));
        std::fs::remove_dir_all(root).unwrap();
    }
}
