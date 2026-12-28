use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path as RoutePath, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use beale_contracts::workspace_mode::WorkspaceMode;
use beale_contracts::{
    WORKSPACE_CAMPAIGN_PATH, WORKSPACE_DETAILS_PATH, WORKSPACE_FOUNDATION_PATH,
    WORKSPACE_RULES_PATH, WORKSPACE_SURFACE_THREAT_MODEL_PATH, WORKSPACE_SURFACES_PATH,
    WORKSPACES_PATH,
    v1::{
        CreateWorkspaceRequest, ListWorkspacesResponse, RegisterWorkspaceRequest,
        RemoveWorkspaceRequest, SurfaceChange, SurfaceDefinition, SurfaceEvidence, SurfaceLocator,
        SurfaceRelationship, SurfaceRevision, SurfaceScope, SurfaceScopeState,
        UpdateWorkspaceFoundationRequest, UpdateWorkspaceRulesRequest,
        UpdateWorkspaceSurfaceThreatModelRequest, UpdateWorkspaceSurfacesRequest,
        WorkspaceCampaign, WorkspaceDetails, WorkspaceFoundation, WorkspaceRules, WorkspaceSummary,
        WorkspaceSurface, WorkspaceSurfaceInput, WorkspaceSurfaceThreatModel, WorkspaceSurfaces,
    },
};
use beale_storage::{HostDatabase, WorkspaceRow};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;
use uuid::Uuid;

mod http;
mod import;
mod mode;
mod research_kits;
mod surface_api;
mod surface_db;
#[cfg(test)]
mod surface_db_tests;
mod surface_jobs;
mod surface_operations;
mod surface_projection;
mod surface_transfer;
mod threat_model;
use http::{authorized, checked_body, response};
pub use mode::mode_guidance;
pub use surface_operations::{SurfaceTarget, SurfaceWriter};

const DIRECTORIES: [&str; 8] = [
    "investigations",
    "reports",
    "evidence",
    "references",
    "claims",
    "traces",
    "scratch",
    "cache",
];
const DEFAULT_GUIDANCE: &str = "# Beale research workspace\n\nRead RULES.md before research. Follow the workspace research boundaries, operating constraints, and the host-supplied guidance for the selected mode.\n";
const MAX_MANIFEST_BYTES: usize = beale_contracts::MAX_WORKSPACE_DOCUMENT_BYTES;

#[derive(Clone)]
pub struct WorkspaceStore {
    root: PathBuf,
    db: HostDatabase,
    write_lock: Arc<std::sync::Mutex<()>>,
    surface_stage: Option<Arc<surface_operations::SurfaceStage>>,
    surface_ready: Arc<std::sync::Mutex<HashSet<String>>>,
    surface_migration_lock: Arc<std::sync::Mutex<()>>,
    scope_cache: Arc<std::sync::Mutex<surface_projection::ScopeCache>>,
}

struct Registry {
    workspaces: Vec<RegistryEntry>,
}

#[derive(Clone)]
struct RegistryEntry {
    mode: Option<WorkspaceMode>,
    id: String,
    name: String,
    directory: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceManifest {
    schema_version: u32,
    mode: WorkspaceMode,
    workspace_id: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    research_kit_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    research_kit_source_identifier: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    logo_rgba: Vec<u8>,
    directories: &'static [&'static str],
    surfaces: Vec<StoredSurface>,
    retired_surfaces: Vec<StoredSurface>,
    next_surface_number: u64,
    rules: Vec<String>,
    foundation_revision: u64,
    surfaces_revision: u64,
    rules_revision: u64,
}

fn initial_revision() -> u64 {
    1
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredManifest {
    schema_version: u32,
    #[serde(default)]
    mode: Option<WorkspaceMode>,
    workspace_id: String,
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    research_kit_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    research_kit_source_identifier: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    logo_rgba: Vec<u8>,
    directories: Vec<String>,
    surfaces: Vec<StoredSurface>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired_surfaces: Vec<StoredSurface>,
    #[serde(default = "initial_revision")]
    next_surface_number: u64,
    rules: Vec<String>,
    #[serde(default = "initial_revision")]
    foundation_revision: u64,
    #[serde(default = "initial_revision")]
    surfaces_revision: u64,
    #[serde(default = "initial_revision")]
    rules_revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    surface_receipts: Vec<surface_operations::SurfaceReceipt>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSurface {
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing)]
    kind: String,
    #[serde(default, skip_serializing)]
    scope: String,
    #[serde(default = "unknown_scope_state", skip_serializing)]
    scope_state: String,
    #[serde(default, skip_serializing)]
    value: String,
    #[serde(default, skip_serializing)]
    created_by: String,
    #[serde(default, skip_serializing)]
    out_of_scope_reason: Option<String>,
    #[serde(default)]
    relationships: Vec<StoredRelationship>,
    #[serde(default)]
    definition: Option<StoredDefinition>,
    #[serde(default, skip_serializing)]
    legacy_ids: Vec<String>,
    #[serde(default, skip_serializing)]
    created_at_ms: u64,
    #[serde(default, skip_serializing)]
    updated_at_ms: u64,
    #[serde(default, skip_serializing)]
    revision: u64,
    #[serde(default)]
    lineage: Vec<StoredRevision>,
}

fn unknown_scope_state() -> String {
    "unknown".to_owned()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRevision {
    number: u64,
    at_ms: u64,
    actor: String,
    action: String,
    changes: Vec<StoredChange>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredChange {
    field: String,
    before_json: String,
    after_json: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRelationship {
    target_id: String,
    label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    type_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence_refs: Vec<StoredEvidence>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredEvidence {
    kind: String,
    reference: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredDefinition {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    target_snapshots: Vec<beale_contracts::evidence::TargetSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    research_question: Option<beale_contracts::v1::ResearchQuestion>,
    type_id: String,
    name: String,
    locator: StoredLocator,
    #[serde(default)]
    description: String,
    #[serde(default)]
    scope: String,
    #[serde(default = "unknown_scope_state")]
    scope_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    out_of_scope_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence_refs: Vec<StoredEvidence>,
    #[serde(default, skip_serializing)]
    parent_id: String,
    #[serde(default, skip_serializing)]
    summary: String,
    #[serde(default, skip_serializing)]
    context: String,
    #[serde(default, skip_serializing)]
    scope_basis: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredLocator {
    kind: String,
    value: String,
}

struct ValidatedWorkspace {
    mode: WorkspaceMode,
    name: String,
    directory: PathBuf,
    guidance: String,
    research_kit_id: String,
    research_kit_source_identifier: String,
    source_policy: String,
    logo_rgba: Vec<u8>,
    surfaces: Vec<StoredSurface>,
    next_surface_number: u64,
    rules: Vec<String>,
}

#[derive(Debug)]
enum WorkspaceError {
    Invalid,
    Conflict,
    NotFound,
    Tool(beale_contracts::tool_error::ToolError),
    Internal(&'static str),
}

impl WorkspaceError {
    fn status(&self) -> StatusCode {
        match self {
            Self::Invalid => StatusCode::BAD_REQUEST,
            Self::Conflict => StatusCode::CONFLICT,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Tool(error) => match error.code {
                beale_contracts::tool_error::ToolErrorCode::InvalidArguments => {
                    StatusCode::BAD_REQUEST
                }
                beale_contracts::tool_error::ToolErrorCode::NotFound => StatusCode::NOT_FOUND,
                beale_contracts::tool_error::ToolErrorCode::Conflict => StatusCode::CONFLICT,
                beale_contracts::tool_error::ToolErrorCode::Rejected => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
            },
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn report(&self) {
        if let Self::Internal(stage) = self {
            beale_host_log::error!("workspace operation failed: {stage}");
        }
    }

    // Apply only to a caller-input validator, never filesystem or stored-data reads.
    fn input(self, message: &'static str) -> Self {
        match self {
            Self::Invalid => Self::Tool(beale_contracts::tool_error::ToolError::invalid(message)),
            other => other,
        }
    }

    fn tool_boundary(self) -> anyhow::Error {
        match self {
            Self::Tool(error) => error.into(),
            other => anyhow::anyhow!("workspace operation unavailable: {}", other.status()),
        }
    }
}

impl WorkspaceStore {
    pub fn new() -> anyhow::Result<Self> {
        let root = if let Some(path) = std::env::var_os("BEALE_V2_HOME") {
            PathBuf::from(path)
        } else {
            let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .ok_or_else(|| anyhow::anyhow!("home directory is unavailable"))?;
            PathBuf::from(home).join(".beale").join("v2")
        };
        let root = if root.is_absolute() {
            root
        } else {
            std::env::current_dir()?.join(root)
        };
        Self::at(root)
    }

    pub fn at(root: PathBuf) -> anyhow::Result<Self> {
        let db = HostDatabase::open(&root)?;
        surface_db::migrate(&db)?;
        surface_jobs::migrate(&db)?;
        Ok(Self {
            root,
            db,
            write_lock: Arc::new(std::sync::Mutex::new(())),
            surface_stage: None,
            surface_ready: Default::default(),
            surface_migration_lock: Default::default(),
            scope_cache: Default::default(),
        })
    }

    fn list(&self) -> Result<Vec<WorkspaceSummary>, WorkspaceError> {
        Ok(self
            .read_registry()?
            .workspaces
            .into_iter()
            .map(|entry| {
                let logo = Self::descriptor(&entry)
                    .map_or_else(|_| Vec::new(), |manifest| manifest.logo_rgba);
                summary(&entry, logo)
            })
            .collect())
    }

    /// Host projection; model-facing adapters must omit local directories.
    pub fn list_for_host(&self) -> Result<Vec<WorkspaceSummary>, StatusCode> {
        self.list().map_err(|error| error.status())
    }

    pub fn mode_for_host(&self, id: &str) -> Result<WorkspaceMode, StatusCode> {
        let entry = self.entry(id).map_err(|e| e.status())?;
        Self::descriptor(&entry)
            .map_err(|e| e.status())?
            .mode
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    pub fn contains(&self, id: &str) -> Result<bool, StatusCode> {
        Ok(self
            .read_registry()
            .map_err(|error| error.status())?
            .workspaces
            .iter()
            .any(|workspace| workspace.id == id))
    }

    pub fn details_for_host(&self, id: &str) -> Result<WorkspaceDetails, StatusCode> {
        self.details(id).map_err(|error| {
            error.report();
            error.status()
        })
    }

    pub fn foundation_for_host(&self, id: &str) -> Result<WorkspaceFoundation, StatusCode> {
        self.foundation(id).map_err(|error| error.status())
    }

    pub fn rules_for_host(&self, id: &str) -> Result<WorkspaceRules, StatusCode> {
        self.rules(id).map_err(|error| error.status())
    }

    pub fn update_foundation_for_host(
        &self,
        id: &str,
        request: UpdateWorkspaceFoundationRequest,
    ) -> Result<WorkspaceFoundation, StatusCode> {
        self.update_foundation(id, request)
            .map_err(|error| error.status())
    }

    pub fn update_rules_for_host(
        &self,
        id: &str,
        request: UpdateWorkspaceRulesRequest,
    ) -> Result<WorkspaceRules, StatusCode> {
        self.update_rules(id, request)
            .map_err(|error| error.status())
    }

    pub fn remove_for_host(&self, id: &str, name: &str) -> Result<(), StatusCode> {
        self.remove(id, name).map_err(|error| error.status())
    }

    pub fn surfaces_for_host(&self, id: &str) -> Result<WorkspaceSurfaces, StatusCode> {
        self.surfaces(id).map_err(|error| error.status())
    }

    /// Presentation-only names from one manifest read, including retired records.
    /// This snapshot carries no scope or authorization information.
    pub fn surface_names_for_host(
        &self,
        id: &str,
    ) -> Result<std::collections::HashMap<String, String>, StatusCode> {
        self.surface_names(id).map_err(|error| error.status())
    }

    pub fn threat_model_for_host(
        &self,
        id: &str,
        surface_id: &str,
    ) -> Result<WorkspaceSurfaceThreatModel, StatusCode> {
        self.threat_model(id, surface_id)
            .map_err(|error| error.status())
    }

    pub fn update_threat_model_for_agent(
        &self,
        id: &str,
        surface_id: &str,
        request: UpdateWorkspaceSurfaceThreatModelRequest,
    ) -> anyhow::Result<WorkspaceSurfaceThreatModel> {
        self.update_threat_model(id, surface_id, request)
            .map_err(WorkspaceError::tool_boundary)
    }

    pub fn threat_model_for_agent(
        &self,
        id: &str,
        surface_id: &str,
    ) -> anyhow::Result<WorkspaceSurfaceThreatModel> {
        self.threat_model(id, surface_id)
            .map_err(WorkspaceError::tool_boundary)
    }

    pub fn surface_for_host(
        &self,
        id: &str,
        surface_id: &str,
    ) -> Result<Option<(WorkspaceSurface, bool)>, StatusCode> {
        self.surface_with_revision_for_host(id, surface_id)
            .map(|saved| saved.map(|(surface, deleted, _)| (surface, deleted)))
    }

    /// Record and edit revision come from a single immutable manifest read.
    pub fn surface_with_revision_for_host(
        &self,
        id: &str,
        surface_id: &str,
    ) -> Result<Option<(WorkspaceSurface, bool, u64)>, StatusCode> {
        self.stored_surface(id, surface_id, true)
            .and_then(|row| {
                row.map(|(surface, deleted, revision)| {
                    surface_dto(surface).map(|s| (s, deleted, revision))
                })
                .transpose()
            })
            .map_err(|error| error.status())
    }

    pub fn update_surfaces_for_agent(
        &self,
        id: &str,
        expected_revision: u64,
        surfaces: Vec<WorkspaceSurfaceInput>,
    ) -> anyhow::Result<WorkspaceSurfaces> {
        self.update_surfaces_with_actor(
            id,
            UpdateWorkspaceSurfacesRequest {
                expected_revision,
                surfaces,
            },
            "agent",
        )
        .map_err(WorkspaceError::tool_boundary)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn directory(&self, id: &str) -> Result<PathBuf, StatusCode> {
        let entry = self
            .read_registry()
            .map_err(|error| error.status())?
            .workspaces
            .into_iter()
            .find(|item| item.id == id)
            .ok_or(StatusCode::NOT_FOUND)?;
        Ok(PathBuf::from(entry.directory))
    }

    fn details(&self, id: &str) -> Result<WorkspaceDetails, WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        Uuid::parse_str(id).map_err(|_| WorkspaceError::Invalid)?;
        let entry = self
            .read_registry()?
            .workspaces
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or(WorkspaceError::NotFound)?;
        let directory = Path::new(&entry.directory);
        let manifest = self.manifest(&entry)?;
        let guidance = Self::guidance(&entry)?;
        sync_rules_file(directory, &manifest.rules)?;
        let surfaces = manifest
            .surfaces
            .into_iter()
            .map(surface_dto)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(WorkspaceDetails {
            summary: Some(summary(&entry, manifest.logo_rgba)),
            guidance,
            surfaces,
            rules: manifest.rules,
        })
    }

    fn entry(&self, id: &str) -> Result<RegistryEntry, WorkspaceError> {
        if let Some(stage) = &self.surface_stage {
            return if stage.entry.id == id {
                Ok(stage.entry.clone())
            } else {
                Err(WorkspaceError::NotFound)
            };
        }
        Uuid::parse_str(id).map_err(|_| WorkspaceError::Invalid)?;
        self.read_registry()?
            .workspaces
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or(WorkspaceError::NotFound)
    }

    fn descriptor(entry: &RegistryEntry) -> Result<StoredManifest, WorkspaceError> {
        let manifest = Self::read_manifest(Path::new(&entry.directory))?;
        if manifest.workspace_id != entry.id
            || manifest.name != entry.name
            || manifest.mode != entry.mode
        {
            return Err(WorkspaceError::Internal("workspace identity mismatch"));
        }
        Ok(manifest)
    }
    fn manifest(&self, entry: &RegistryEntry) -> Result<StoredManifest, WorkspaceError> {
        self.surface_manifest(entry, Self::descriptor(entry)?)
    }

    fn read_manifest(directory: &Path) -> Result<StoredManifest, WorkspaceError> {
        let mut bytes = Vec::new();
        fs::File::open(directory.join("workspace.json"))
            .and_then(|file| {
                file.take(MAX_MANIFEST_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| WorkspaceError::Internal("read workspace manifest"))?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(WorkspaceError::Internal(
                "workspace manifest exceeds size limit",
            ));
        }
        let manifest: StoredManifest = serde_json::from_slice(&bytes)
            .map_err(|_| WorkspaceError::Internal("decode workspace manifest"))?;
        let manifest = normalize_manifest(manifest)?;
        if !matches!(manifest.schema_version, 10 | 11)
            || Uuid::parse_str(&manifest.workspace_id).is_err()
            || !valid_text(&manifest.name, 200, false)
            || !beale_contracts::workspace_logo::valid(&manifest.logo_rgba)
            || manifest.surfaces.len() > beale_contracts::MAX_WORKSPACE_SURFACES
            || manifest.rules.len() > 128
            || manifest.foundation_revision == 0
            || manifest.surfaces_revision == 0
            || manifest.rules_revision == 0
            || manifest.next_surface_number == 0
        {
            return Err(WorkspaceError::Internal("invalid workspace manifest"));
        }
        validate_map_mode(
            manifest.mode.ok_or(WorkspaceError::Invalid)?,
            &manifest.surfaces,
        )?;
        for surface in manifest.surfaces.iter().chain(&manifest.retired_surfaces) {
            surface_dto(surface.clone())?;
        }
        Ok(manifest)
    }

    fn guidance(entry: &RegistryEntry) -> Result<String, WorkspaceError> {
        let bytes = match fs::read(Path::new(&entry.directory).join("AGENTS.md")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(_) => return Err(WorkspaceError::Internal("read workspace guidance")),
        };
        if bytes.len() > 20_001 {
            return Err(WorkspaceError::Internal(
                "workspace guidance exceeds size limit",
            ));
        }
        String::from_utf8(bytes).map_err(|_| WorkspaceError::Internal("decode workspace guidance"))
    }

    fn foundation(&self, id: &str) -> Result<WorkspaceFoundation, WorkspaceError> {
        let entry = self.entry(id)?;
        let manifest = Self::descriptor(&entry)?;
        let guidance = Self::guidance(&entry)?;
        Ok(WorkspaceFoundation {
            summary: Some(summary(&entry, manifest.logo_rgba)),
            guidance,
            revision: manifest.foundation_revision,
        })
    }

    fn surfaces(&self, id: &str) -> Result<WorkspaceSurfaces, WorkspaceError> {
        let entry = self.entry(id)?;
        self.ensure_surfaces(&entry)?;
        self.db
            .with_connection(|db| {
                let tx = db.transaction()?;
                let revision = surface_db::meta(&tx, id)?.0;
                let surfaces = surface_db::read_all(&tx, id, false, true)?
                    .into_iter()
                    .map(surface_dto)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(WorkspaceError::tool_boundary)?;
                tx.commit()?;
                Ok(WorkspaceSurfaces { surfaces, revision })
            })
            .map_err(surface_db::failure)
    }

    fn threat_model(
        &self,
        id: &str,
        surface_id: &str,
    ) -> Result<WorkspaceSurfaceThreatModel, WorkspaceError> {
        let entry = self.entry(id)?;
        if entry.mode != Some(WorkspaceMode::Security) {
            return Err(WorkspaceError::Invalid);
        }
        if self.stored_surface(id, surface_id, false)?.is_none() {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::missing("surface not found"),
            ));
        }
        Ok(self.stored_threat(id, surface_id)?.as_ref().map_or_else(
            || WorkspaceSurfaceThreatModel {
                surface_id: surface_id.to_owned(),
                revision: 1,
                next_scenario_number: 1,
                ..Default::default()
            },
            threat_model::dto,
        ))
    }

    fn update_threat_model(
        &self,
        id: &str,
        surface_id: &str,
        request: UpdateWorkspaceSurfaceThreatModelRequest,
    ) -> Result<WorkspaceSurfaceThreatModel, WorkspaceError> {
        let _guard = if self.surface_stage.is_none() {
            Some(
                self.write_lock
                    .lock()
                    .map_err(|_| WorkspaceError::Internal("workspace write lock"))?,
            )
        } else {
            None
        };
        let entry = self.entry(id)?;
        if entry.mode != Some(WorkspaceMode::Security) {
            return Err(WorkspaceError::Invalid);
        }
        if !self
            .stored_surface(id, surface_id, false)?
            .is_some_and(|(_, retired, _)| !retired)
        {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::missing("surface not found"),
            ));
        }
        let previous = self.stored_threat(id, surface_id)?;
        let revision = previous.as_ref().map_or(1, |item| item.revision);
        if request.expected_revision != revision {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::conflict("threat model revision conflict"),
            ));
        }
        let next_revision = revision
            .checked_add(1)
            .ok_or(WorkspaceError::Internal("threat model revision overflow"))?;
        let model = threat_model::validate(surface_id, next_revision, request, previous.as_ref())
            .map_err(|error| error.input("invalid threat model update"))?;
        if let Some(stage) = &self.surface_stage {
            stage.save(surface_operations::PendingSurface::Threat(model.clone()))?;
        } else {
            self.save_threat(id, &model, revision)?;
        }
        Ok(threat_model::dto(&model))
    }

    fn rules(&self, id: &str) -> Result<WorkspaceRules, WorkspaceError> {
        let entry = self.entry(id)?;
        let manifest = Self::descriptor(&entry)?;
        Ok(WorkspaceRules {
            rules: manifest.rules,
            revision: manifest.rules_revision,
        })
    }

    fn update_foundation(
        &self,
        id: &str,
        request: UpdateWorkspaceFoundationRequest,
    ) -> Result<WorkspaceFoundation, WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        if request
            .logo_rgba
            .as_ref()
            .is_some_and(|logo| !beale_contracts::workspace_logo::valid(logo))
        {
            return Err(WorkspaceError::Invalid);
        }
        let name = request.name.trim();
        let guidance = request.guidance.replace("\r\n", "\n").replace('\r', "\n");
        if !valid_text(name, 200, false)
            || guidance.len() > 20_000
            || guidance
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        {
            return Err(WorkspaceError::Invalid);
        }
        let mut registry = self.read_registry()?;
        Uuid::parse_str(id).map_err(|_| WorkspaceError::Invalid)?;
        let entry = registry
            .workspaces
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(WorkspaceError::NotFound)?;
        let mut manifest = Self::descriptor(entry)?;
        if request.expected_revision != manifest.foundation_revision {
            return Err(WorkspaceError::Conflict);
        }
        let previous_manifest = manifest.clone();
        let previous_guidance = Self::guidance(entry)?;
        let guidance = if guidance.trim().is_empty() {
            DEFAULT_GUIDANCE.to_owned()
        } else {
            format!("{}\n", guidance.trim())
        };
        manifest.name = name.to_owned();
        if let Some(logo) = request.logo_rgba {
            manifest.logo_rgba = logo;
        }
        manifest.foundation_revision = manifest
            .foundation_revision
            .checked_add(1)
            .ok_or(WorkspaceError::Invalid)?;
        let directory = PathBuf::from(&entry.directory);
        write_replace(&directory.join("AGENTS.md"), guidance.as_bytes())?;
        if let Err(error) = write_manifest(&directory, &manifest) {
            let _ = write_replace(&directory.join("AGENTS.md"), previous_guidance.as_bytes());
            return Err(error);
        }
        entry.name = name.to_owned();
        let saved_summary = summary(entry, manifest.logo_rgba.clone());
        if let Err(error) = self.write_registry(&registry) {
            let _ = write_manifest(&directory, &previous_manifest);
            let _ = write_replace(&directory.join("AGENTS.md"), previous_guidance.as_bytes());
            return Err(error);
        }
        Ok(WorkspaceFoundation {
            summary: Some(saved_summary),
            guidance,
            revision: manifest.foundation_revision,
        })
    }

    fn update_surfaces(
        &self,
        id: &str,
        request: UpdateWorkspaceSurfacesRequest,
    ) -> Result<WorkspaceSurfaces, WorkspaceError> {
        self.update_surfaces_with_actor(id, request, "operator")
    }

    fn update_surfaces_with_actor(
        &self,
        id: &str,
        request: UpdateWorkspaceSurfacesRequest,
        actor: &str,
    ) -> Result<WorkspaceSurfaces, WorkspaceError> {
        let _guard = if self.surface_stage.is_none() {
            Some(
                self.write_lock
                    .lock()
                    .map_err(|_| WorkspaceError::Internal("workspace write lock"))?,
            )
        } else {
            None
        };
        let entry = self.entry(id)?;
        let mut manifest = self.manifest(&entry)?;
        if request.expected_revision != manifest.surfaces_revision {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::conflict("surface revision conflict"),
            ));
        }
        let (mut surfaces, next_surface_number) = validate_surface_update_with_counter(
            request.surfaces,
            &manifest.surfaces,
            manifest.next_surface_number,
        )
        .map_err(|error| error.input("invalid surface definition or relationships"))?;
        if manifest.rules.is_empty() && !surfaces.iter().any(|surface| surface.scope == "in_scope")
        {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::rejected(
                    "workspace requires an in-scope surface or authorization rules",
                ),
            ));
        }
        validate_map_mode(manifest.mode.ok_or(WorkspaceError::Invalid)?, &surfaces)?;
        stamp_lineage(&mut surfaces, &manifest.surfaces, actor)?;
        let active_ids = surfaces
            .iter()
            .map(|s| s.id.as_str())
            .collect::<HashSet<_>>();
        for old in &manifest.surfaces {
            if !active_ids.contains(old.id.as_str()) {
                manifest.retired_surfaces.push(retire_surface(old, actor)?);
            }
        }
        manifest.surfaces = surfaces;
        manifest.next_surface_number = next_surface_number;
        manifest.surfaces_revision = manifest
            .surfaces_revision
            .checked_add(1)
            .ok_or(WorkspaceError::Internal("surface revision overflow"))?;
        if let Some(stage) = &self.surface_stage {
            stage.save(surface_operations::PendingSurface::Manifest(
                manifest.clone(),
            ))?;
        } else {
            self.save_surface_manifest(&entry, &manifest, request.expected_revision)?;
        }
        if self.surface_stage.is_none() {
            return self.surfaces(id);
        }
        Ok(WorkspaceSurfaces {
            surfaces: manifest
                .surfaces
                .into_iter()
                .map(surface_dto)
                .collect::<Result<Vec<_>, _>>()?,
            revision: manifest.surfaces_revision,
        })
    }

    fn update_rules(
        &self,
        id: &str,
        request: UpdateWorkspaceRulesRequest,
    ) -> Result<WorkspaceRules, WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        let entry = self.entry(id)?;
        let mut manifest = self.manifest(&entry)?;
        if request.expected_revision != manifest.rules_revision {
            return Err(WorkspaceError::Conflict);
        }
        manifest.rules = validate_rules(request.rules)?;
        if manifest.rules.is_empty()
            && !manifest
                .surfaces
                .iter()
                .any(|surface| surface.scope == "in_scope")
        {
            return Err(WorkspaceError::Invalid);
        }
        manifest.rules_revision = manifest
            .rules_revision
            .checked_add(1)
            .ok_or(WorkspaceError::Invalid)?;
        write_manifest(Path::new(&entry.directory), &manifest)?;
        Ok(WorkspaceRules {
            rules: manifest.rules,
            revision: manifest.rules_revision,
        })
    }

    fn create(&self, request: CreateWorkspaceRequest) -> Result<WorkspaceSummary, WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        let input = validate(request)?;
        let host_root = normalize_directory(&self.root.to_string_lossy())
            .map_err(|_| WorkspaceError::Internal("resolve host data directory"))?;
        if input.directory.starts_with(&host_root) || host_root.starts_with(&input.directory) {
            return Err(WorkspaceError::Invalid);
        }
        let mut registry = self.read_registry()?;
        let directory = input.directory.to_string_lossy().into_owned();
        if registry
            .workspaces
            .iter()
            .any(|entry| entry.directory == directory)
        {
            return Err(WorkspaceError::Conflict);
        }
        match fs::symlink_metadata(&input.directory) {
            Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
                return Err(WorkspaceError::Conflict);
            }
            Ok(_) => {
                if fs::read_dir(&input.directory)
                    .map_err(|_| WorkspaceError::Internal("inspect workspace directory"))?
                    .next()
                    .is_some()
                {
                    return Err(WorkspaceError::Conflict);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&input.directory)
                    .map_err(|_| WorkspaceError::Internal("create workspace directory"))?;
            }
            Err(_) => return Err(WorkspaceError::Internal("inspect workspace directory")),
        }
        let id = Uuid::new_v4().to_string();
        let manifest = WorkspaceManifest {
            schema_version: 10,
            mode: input.mode,
            workspace_id: id.clone(),
            name: input.name.clone(),
            research_kit_id: input.research_kit_id,
            research_kit_source_identifier: input.research_kit_source_identifier.clone(),
            logo_rgba: input.logo_rgba.clone(),
            directories: &DIRECTORIES,
            surfaces: input.surfaces,
            retired_surfaces: Vec::new(),
            next_surface_number: input.next_surface_number,
            rules: input.rules,
            foundation_revision: 1,
            surfaces_revision: 1,
            rules_revision: 1,
        };
        for directory_name in DIRECTORIES {
            fs::create_dir(input.directory.join(directory_name))
                .map_err(|_| WorkspaceError::Internal("create research directory"))?;
        }
        fs::create_dir(input.directory.join(".beale"))
            .map_err(|_| WorkspaceError::Internal("create workspace metadata directory"))?;
        if let Some(kit) = research_kits::definition(&manifest.research_kit_id) {
            let name = kit.name;
            let source = format!(
                "{}{}",
                kit.source_base_url, manifest.research_kit_source_identifier
            );
            let filename = kit.policy_filename;
            let snapshot = format!(
                "# {name} program policy snapshot\n\nSource: {source}\n\n{}\n",
                input.source_policy
            );
            write_new(
                &input.directory.join("references").join(filename),
                snapshot.as_bytes(),
            )?;
        }
        let guidance = if input.guidance.is_empty() {
            DEFAULT_GUIDANCE.to_owned()
        } else {
            format!("{}\n", input.guidance)
        };
        write_new(&input.directory.join("AGENTS.md"), guidance.as_bytes())?;
        write_new(
            &input.directory.join("RULES.md"),
            rules_document(&manifest.rules).as_bytes(),
        )?;
        let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|_| WorkspaceError::Internal("encode workspace manifest"))?;
        manifest_bytes.push(b'\n');
        write_new(&input.directory.join("workspace.json"), &manifest_bytes)?;
        let summary = WorkspaceSummary {
            mode: input.mode as i32,
            logo_rgba: input.logo_rgba,
            id: id.clone(),
            name: input.name.clone(),
            directory: directory.clone(),
        };
        registry.workspaces.push(RegistryEntry {
            mode: Some(input.mode),
            id,
            name: input.name,
            directory,
        });
        self.write_registry(&registry)?;
        Ok(summary)
    }

    fn remove(&self, id: &str, name: &str) -> Result<(), WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        Uuid::parse_str(id).map_err(|_| WorkspaceError::Invalid)?;
        let mut registry = self.read_registry()?;
        let entry = registry
            .workspaces
            .iter()
            .find(|entry| entry.id == id)
            .ok_or(WorkspaceError::NotFound)?;
        if name != entry.name {
            return Err(WorkspaceError::Conflict);
        }
        registry.workspaces.retain(|entry| entry.id != id);
        self.write_registry(&registry)
    }

    fn register(&self, directory: &str) -> Result<WorkspaceSummary, WorkspaceError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| WorkspaceError::Internal("workspace write lock"))?;
        let directory = normalize_directory(directory)?;
        let host_root = normalize_directory(&self.root.to_string_lossy())
            .map_err(|_| WorkspaceError::Internal("resolve host data directory"))?;
        if directory.starts_with(&host_root) || host_root.starts_with(&directory) {
            return Err(WorkspaceError::Invalid);
        }
        // Read and validate existing metadata without rewriting any workspace files.
        let manifest = Self::read_manifest(&directory).map_err(|_| WorkspaceError::Invalid)?;
        let entry = RegistryEntry {
            mode: manifest.mode,
            id: manifest.workspace_id,
            name: manifest.name,
            directory: directory.to_string_lossy().into_owned(),
        };
        let mut registry = self.read_registry()?;
        if registry
            .workspaces
            .iter()
            .any(|saved| saved.id == entry.id || saved.directory == entry.directory)
        {
            return Err(WorkspaceError::Conflict);
        }
        let result = summary(&entry, manifest.logo_rgba);
        registry.workspaces.push(entry);
        self.write_registry(&registry)?;
        Ok(result)
    }

    fn read_registry(&self) -> Result<Registry, WorkspaceError> {
        let mut rows = self
            .db
            .workspaces()
            .map_err(|_| WorkspaceError::Internal("read workspace registry"))?;
        let mut refreshed = Vec::new();
        for row in &mut rows {
            // Resolve only old registrations. Preserve missing cache entries until
            // their files return, and never overwrite an established mode.
            if row.mode.is_none()
                && let Ok(manifest) = Self::read_manifest(Path::new(&row.directory))
                && manifest.workspace_id == row.id
                && manifest.name == row.name
            {
                row.mode = manifest.mode;
                refreshed.push(row.clone());
            }
        }
        if !refreshed.is_empty() {
            self.db
                .refresh_workspace_modes(&refreshed)
                .map_err(|_| WorkspaceError::Internal("refresh workspace registry modes"))?;
        }
        Ok(Registry {
            workspaces: rows
                .into_iter()
                .map(|row| RegistryEntry {
                    mode: row.mode,
                    id: row.id,
                    name: row.name,
                    directory: row.directory,
                })
                .collect(),
        })
    }

    fn write_registry(&self, registry: &Registry) -> Result<(), WorkspaceError> {
        let rows: Vec<_> = registry
            .workspaces
            .iter()
            .map(|entry| WorkspaceRow {
                mode: entry.mode,
                id: entry.id.clone(),
                name: entry.name.clone(),
                directory: entry.directory.clone(),
            })
            .collect();
        self.db
            .replace_workspaces(&rows)
            .map_err(|_| WorkspaceError::Internal("write workspace registry"))
    }
}

fn summary(entry: &RegistryEntry, logo_rgba: Vec<u8>) -> WorkspaceSummary {
    WorkspaceSummary {
        mode: entry.mode.unwrap_or_default() as i32,
        logo_rgba,
        id: entry.id.clone(),
        name: entry.name.clone(),
        directory: entry.directory.clone(),
    }
}

fn surface_dto(surface: StoredSurface) -> Result<WorkspaceSurface, WorkspaceError> {
    let definition = surface
        .definition
        .ok_or(WorkspaceError::Internal("missing surface definition"))?;
    Ok(WorkspaceSurface {
        id: surface.id,
        definition: Some(definition_dto(definition)?),
        relationships: surface
            .relationships
            .into_iter()
            .map(|relationship| SurfaceRelationship {
                target_id: relationship.target_id,
                label: relationship.label,
                type_id: relationship.type_id,
                evidence_refs: relationship
                    .evidence_refs
                    .into_iter()
                    .map(evidence_dto)
                    .collect(),
            })
            .collect(),
        lineage: surface
            .lineage
            .into_iter()
            .map(|event| SurfaceRevision {
                number: event.number,
                at_ms: event.at_ms,
                actor: event.actor,
                action: event.action,
                changes: event
                    .changes
                    .into_iter()
                    .map(|change| SurfaceChange {
                        field: change.field,
                        before_json: change.before_json,
                        after_json: change.after_json,
                    })
                    .collect(),
            })
            .collect(),
    })
}

fn surface_snapshot(
    surface: &StoredSurface,
) -> Result<serde_json::Map<String, serde_json::Value>, WorkspaceError> {
    let serde_json::Value::Object(mut fields) = serde_json::to_value(surface)
        .map_err(|_| WorkspaceError::Internal("encode surface lineage"))?
    else {
        return Err(WorkspaceError::Internal("invalid surface lineage"));
    };
    for key in [
        "createdAtMs",
        "updatedAtMs",
        "revision",
        "lineage",
        "legacyIds",
        "threatModelingProgress",
        "analysisProgress",
    ] {
        fields.remove(key);
    }
    Ok(fields)
}

fn stamp_lineage(
    surfaces: &mut [StoredSurface],
    previous: &[StoredSurface],
    actor: &str,
) -> Result<(), WorkspaceError> {
    let at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| WorkspaceError::Internal("clock unavailable"))?
        .as_millis()
        .min(u64::MAX as u128) as u64;
    let prior_by_id = previous
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect::<std::collections::HashMap<_, _>>();
    for surface in surfaces {
        let prior = prior_by_id.get(surface.id.as_str()).copied();
        let current = surface_snapshot(surface)?;
        let changes = if let Some(prior) = prior {
            let before = surface_snapshot(prior)?;
            current
                .iter()
                .filter_map(|(field, after)| {
                    let old = before.get(field).unwrap_or(&serde_json::Value::Null);
                    (old != after).then(|| StoredChange {
                        field: field.clone(),
                        before_json: old.to_string(),
                        after_json: after.to_string(),
                    })
                })
                .collect::<Vec<_>>()
        } else {
            vec![StoredChange {
                field: "surface".to_owned(),
                before_json: "null".to_owned(),
                after_json: serde_json::Value::Object(current).to_string(),
            }]
        };
        if let Some(prior) = prior {
            surface.created_at_ms = prior.created_at_ms;
            surface.updated_at_ms = prior.updated_at_ms;
            surface.revision = prior.revision;
            surface.lineage = prior.lineage.clone();
        }
        if !changes.is_empty() {
            surface.revision = surface
                .revision
                .checked_add(1)
                .ok_or(WorkspaceError::Invalid)?;
            surface.updated_at_ms = at_ms.max(surface.updated_at_ms.saturating_add(1));
            if prior.is_none() {
                surface.created_at_ms = surface.updated_at_ms;
            }
            surface.lineage.push(StoredRevision {
                number: surface.revision,
                at_ms: surface.updated_at_ms,
                actor: if prior.is_none()
                    && surface.scope_state == "candidate"
                    && actor == "operator"
                {
                    "ai_import"
                } else {
                    actor
                }
                .to_owned(),
                action: if prior.is_none() {
                    "created"
                } else {
                    "updated"
                }
                .to_owned(),
                changes,
            });
        }
    }
    Ok(())
}

fn retire_surface(surface: &StoredSurface, actor: &str) -> Result<StoredSurface, WorkspaceError> {
    let mut retired = surface.clone();
    let before = serde_json::Value::Object(surface_snapshot(surface)?).to_string();
    retired.revision = retired
        .revision
        .checked_add(1)
        .ok_or(WorkspaceError::Invalid)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| WorkspaceError::Internal("clock unavailable"))?
        .as_millis()
        .min(u64::MAX as u128) as u64;
    retired.updated_at_ms = now.max(retired.updated_at_ms.saturating_add(1));
    if retired.created_at_ms == 0 {
        retired.created_at_ms = retired.updated_at_ms;
    }
    retired.lineage.push(StoredRevision {
        number: retired.revision,
        at_ms: retired.updated_at_ms,
        actor: actor.to_owned(),
        action: "deleted".to_owned(),
        changes: vec![StoredChange {
            field: "surface".to_owned(),
            before_json: before,
            after_json: "null".to_owned(),
        }],
    });
    Ok(retired)
}

fn legacy_definition(kind: &str, value: &str) -> StoredDefinition {
    StoredDefinition {
        target_snapshots: vec![],
        research_question: None,
        type_id: kind.to_owned(),
        name: default_surface_name(value),
        locator: StoredLocator {
            kind: "freeform".to_owned(),
            value: value.to_owned(),
        },
        description: String::new(),
        scope: String::new(),
        scope_state: unknown_scope_state(),
        out_of_scope_reason: None,
        evidence_refs: Vec::new(),
        parent_id: String::new(),
        summary: String::new(),
        context: String::new(),
        scope_basis: String::new(),
    }
}

fn default_surface_name(value: &str) -> String {
    let mut name = String::new();
    for character in value.chars() {
        if name.len() + character.len_utf8() > 200 {
            break;
        }
        name.push(character);
    }
    name
}

fn definition_dto(definition: StoredDefinition) -> Result<SurfaceDefinition, WorkspaceError> {
    let scope = match definition.scope.as_str() {
        "in_scope" => SurfaceScope::InScope,
        "out_of_scope" => SurfaceScope::OutOfScope,
        _ => return Err(WorkspaceError::Internal("invalid workspace surface scope")),
    };
    let scope_state = match definition.scope_state.as_str() {
        "unknown" => SurfaceScopeState::Unknown,
        "candidate" => SurfaceScopeState::Candidate,
        "approved" => SurfaceScopeState::Approved,
        _ => {
            return Err(WorkspaceError::Internal(
                "invalid workspace surface scope state",
            ));
        }
    };
    Ok(SurfaceDefinition {
        target_snapshots: definition.target_snapshots,
        research_question: definition.research_question,
        type_id: definition.type_id,
        name: definition.name,
        locator: Some(SurfaceLocator {
            kind: definition.locator.kind,
            value: definition.locator.value,
        }),
        scope: scope as i32,
        scope_state: scope_state as i32,
        description: definition.description,
        out_of_scope_reason: definition.out_of_scope_reason.unwrap_or_default(),
        evidence_refs: definition
            .evidence_refs
            .into_iter()
            .map(evidence_dto)
            .collect(),
    })
}

fn evidence_dto(evidence: StoredEvidence) -> SurfaceEvidence {
    SurfaceEvidence {
        kind: evidence.kind,
        reference: evidence.reference,
        note: evidence.note,
    }
}

fn valid_optional_text(value: &str, max: usize, multiline: bool) -> bool {
    value.is_empty() || valid_text(value, max, multiline)
}

fn valid_repository_path(value: &str) -> bool {
    let normalized = value.replace('\\', "/");
    !normalized.starts_with('/')
        && !normalized.contains(':')
        && normalized
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
}

fn validate_evidence_refs(
    input: Vec<SurfaceEvidence>,
) -> Result<Vec<StoredEvidence>, WorkspaceError> {
    if input.len() > 16 {
        return Err(WorkspaceError::Invalid);
    }
    input
        .into_iter()
        .map(|item| {
            if !beale_contracts::evidence::EvidenceRef::from(&item).valid()
                || item.kind.is_empty()
                || item.kind.len() > 64
                || !item.kind.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'_' | b'-')
                })
                || !valid_text(&item.reference, 2_048, false)
                || !valid_optional_text(&item.note, 500, true)
            {
                return Err(WorkspaceError::Invalid);
            }
            Ok(StoredEvidence {
                kind: item.kind,
                reference: item.reference.trim().to_owned(),
                note: item.note.trim().to_owned(),
            })
        })
        .collect()
}

/// A model-facing hint for the type and locator constraints enforced by workspace storage.
pub fn surface_definition_hint(input: &SurfaceDefinition) -> Option<&'static str> {
    let type_id = input.type_id.as_str();
    let known = matches!(
        type_id,
        "repository"
            | "code.module"
            | "code.package"
            | "code.file"
            | "documentation"
            | "binary"
            | "service"
            | "api.endpoint"
            | "domain"
            | "host"
            | "container"
            | "configuration"
            | "other"
    );
    let known = known
        || WorkspaceMode::ALL
            .iter()
            .any(|mode| mode.map_types().contains(&type_id));
    let extension = (type_id.starts_with("kit.") || type_id.starts_with("custom."))
        && type_id.split('.').all(|part| !part.is_empty());
    if type_id.len() > 64
        || !(known || extension)
        || !type_id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'_'
        })
    {
        return Some(
            "invalid surface type_id; use repository, code.module, code.package, code.file, documentation, binary, service, api.endpoint, domain, host, container, configuration, other, or a kit./custom. extension type",
        );
    }
    let locator = input.locator.as_ref()?;
    let locator_allowed = match type_id {
        "repository" => matches!(locator.kind.as_str(), "freeform" | "git_url" | "url"),
        "code.module" | "code.package" | "code.file" => {
            matches!(locator.kind.as_str(), "freeform" | "repository_path")
        }
        "domain" => matches!(locator.kind.as_str(), "freeform" | "domain"),
        "service" | "api.endpoint" => {
            matches!(locator.kind.as_str(), "freeform" | "url" | "domain")
        }
        "documentation" => matches!(
            locator.kind.as_str(),
            "freeform" | "url" | "repository_path"
        ),
        "binary" | "configuration" => matches!(
            locator.kind.as_str(),
            "freeform" | "artifact" | "repository_path"
        ),
        _ => matches!(
            locator.kind.as_str(),
            "freeform" | "git_url" | "repository_path" | "url" | "domain" | "artifact"
        ),
    };
    if !locator_allowed {
        return Some(
            "locator kind is incompatible with surface type_id; code.module, code.package, and code.file require freeform or repository_path, while a repository can use freeform, git_url, or url",
        );
    }
    None
}

fn validate_definition(input: SurfaceDefinition) -> Result<StoredDefinition, WorkspaceError> {
    if input.target_snapshots.len() > 16 || input.target_snapshots.iter().any(|s| !s.valid()) {
        return Err(WorkspaceError::Invalid);
    }
    if let Some(q) = &input.research_question
        && (!valid_text(&q.question, 4000, true)
            || !valid_text(&q.validation_plan, 4000, true)
            || q.assumptions.len() > 32
            || q.alternatives.len() > 32
            || q.assumptions
                .iter()
                .chain(&q.alternatives)
                .any(|v| !valid_text(v, 2000, true)))
    {
        return Err(WorkspaceError::Invalid);
    }
    if surface_definition_hint(&input).is_some() {
        return Err(WorkspaceError::Invalid);
    }
    let type_id = input.type_id.as_str();
    let locator = input.locator.ok_or(WorkspaceError::Invalid)?;
    let value = locator.value.trim();
    let name = if input.name.trim().is_empty() {
        default_surface_name(value)
    } else {
        input.name.trim().to_owned()
    };
    if !valid_text(&name, 200, false)
        || !matches!(
            locator.kind.as_str(),
            "freeform" | "git_url" | "repository_path" | "url" | "domain" | "artifact"
        )
        || !valid_text(&locator.value, 2_048, false)
        || (locator.kind == "repository_path" && !valid_repository_path(&locator.value))
        || !valid_optional_text(&input.description, 10_000, true)
        || !valid_optional_text(&input.out_of_scope_reason, 2_000, true)
    {
        return Err(WorkspaceError::Invalid);
    }
    let scope = match SurfaceScope::try_from(input.scope) {
        Ok(SurfaceScope::InScope) => "in_scope",
        Ok(SurfaceScope::OutOfScope) => "out_of_scope",
        _ => return Err(WorkspaceError::Invalid),
    };
    let scope_state = match SurfaceScopeState::try_from(input.scope_state) {
        Ok(SurfaceScopeState::Unknown) => "unknown",
        Ok(SurfaceScopeState::Candidate) => "candidate",
        Ok(SurfaceScopeState::Approved) => "approved",
        Err(_) => return Err(WorkspaceError::Invalid),
    };
    if scope == "in_scope" && !input.out_of_scope_reason.is_empty() {
        return Err(WorkspaceError::Invalid);
    }
    Ok(StoredDefinition {
        target_snapshots: input.target_snapshots,
        research_question: input.research_question,
        type_id: type_id.to_owned(),
        name,
        locator: StoredLocator {
            kind: locator.kind,
            value: locator.value.trim().to_owned(),
        },
        description: input.description.trim().to_owned(),
        scope: scope.to_owned(),
        scope_state: scope_state.to_owned(),
        out_of_scope_reason: (!input.out_of_scope_reason.trim().is_empty())
            .then(|| input.out_of_scope_reason.trim().to_owned()),
        evidence_refs: validate_evidence_refs(input.evidence_refs)?,
        parent_id: String::new(),
        summary: String::new(),
        context: String::new(),
        scope_basis: String::new(),
    })
}

fn legacy_surface_id(kind: &str, value: &str) -> String {
    format!("legacy:{kind}:{}", value.to_lowercase())
}

fn surface_number(id: &str) -> Option<u64> {
    id.strip_prefix('S').and_then(|number| {
        if number.starts_with('0')
            || number.is_empty()
            || !number.bytes().all(|byte| byte.is_ascii_digit())
        {
            None
        } else {
            number.parse::<u64>().ok().filter(|value| *value > 0)
        }
    })
}

fn normalize_manifest(mut manifest: StoredManifest) -> Result<StoredManifest, WorkspaceError> {
    // Only pre-mode manifests may omit mode. An incomplete modern identity is invalid.
    if manifest.mode.is_none() {
        if manifest.schema_version >= 8 {
            return Err(WorkspaceError::Internal("missing workspace mode"));
        }
        manifest.mode = Some(WorkspaceMode::Security);
    }
    if manifest.schema_version == 3 {
        let mut renamed = std::collections::HashMap::new();
        for (index, surface) in manifest.surfaces.iter_mut().enumerate() {
            let old = if surface.id.is_empty() {
                legacy_surface_id(&surface.kind, &surface.value)
            } else {
                surface.id.clone()
            };
            let short = format!("S{}", index + 1);
            if renamed.insert(old.clone(), short.clone()).is_some() {
                return Err(WorkspaceError::Internal("duplicate legacy surface id"));
            }
            surface.legacy_ids.push(old);
            surface.id = short;
        }
        for surface in &mut manifest.surfaces {
            if let Some(definition) = &mut surface.definition
                && let Some(parent) = renamed.get(&definition.parent_id)
            {
                definition.parent_id = parent.clone();
            }
            for relationship in &mut surface.relationships {
                if let Some(target) = renamed.get(&relationship.target_id) {
                    relationship.target_id = target.clone();
                }
            }
        }
        manifest.next_surface_number = manifest.surfaces.len() as u64 + 1;
        manifest.schema_version = 4;
    }
    if manifest.schema_version == 4 {
        manifest.schema_version = 5;
    }
    if manifest.schema_version == 5 {
        let mut parent_links = Vec::new();
        let active_ids: HashSet<_> = manifest
            .surfaces
            .iter()
            .map(|surface| surface.id.clone())
            .collect();
        for surface in manifest
            .surfaces
            .iter_mut()
            .chain(manifest.retired_surfaces.iter_mut())
        {
            let definition = surface
                .definition
                .get_or_insert_with(|| legacy_definition(&surface.kind, &surface.value));
            if definition.scope.is_empty() {
                definition.scope = surface.scope.clone();
            }
            definition.scope_state.clone_from(&surface.scope_state);
            if definition.out_of_scope_reason.is_none() {
                definition
                    .out_of_scope_reason
                    .clone_from(&surface.out_of_scope_reason);
            }
            if definition.description.is_empty() {
                let mut parts = Vec::new();
                if !definition.summary.is_empty() {
                    parts.push(definition.summary.clone());
                }
                if !definition.context.is_empty() {
                    parts.push(definition.context.clone());
                }
                if !definition.scope_basis.is_empty() {
                    parts.push(format!("Authorization basis: {}", definition.scope_basis));
                }
                definition.description = parts.join("\n\n");
            }
            if !definition.parent_id.is_empty() && active_ids.contains(&surface.id) {
                parent_links.push((definition.parent_id.clone(), surface.id.clone()));
            }
        }
        for (parent, child) in parent_links {
            let surface = manifest
                .surfaces
                .iter_mut()
                .find(|item| item.id == parent)
                .ok_or(WorkspaceError::Internal("missing surface parent"))?;
            if parent == child {
                return Err(WorkspaceError::Internal("surface parent cycle"));
            }
            if !surface
                .relationships
                .iter()
                .any(|item| item.target_id == child)
            {
                surface.relationships.push(StoredRelationship {
                    target_id: child,
                    label: "contains".to_owned(),
                    type_id: "contains".to_owned(),
                    evidence_refs: Vec::new(),
                });
            }
        }
        manifest.schema_version = 6;
    }
    if manifest.schema_version == 6 {
        manifest.schema_version = 7;
    }
    if manifest.schema_version == 7 {
        manifest.schema_version = 8;
    }
    if manifest.schema_version == 8 {
        manifest.schema_version = 9;
    }
    if manifest.schema_version == 9 {
        manifest.schema_version = 10;
    }
    if !beale_contracts::workspace_logo::valid(&manifest.logo_rgba) {
        return Err(WorkspaceError::Internal("invalid workspace logo"));
    }
    if !matches!(manifest.schema_version, 10 | 11) {
        return Err(WorkspaceError::Internal(
            "invalid workspace manifest version",
        ));
    }
    if manifest.mode != Some(WorkspaceMode::Security) && !manifest.research_kit_id.is_empty() {
        return Err(WorkspaceError::Internal(
            "research kit requires security mode",
        ));
    }
    surface_operations::validate_receipts(&manifest.surface_receipts)?;
    let mut ids = HashSet::new();
    for surface in manifest
        .surfaces
        .iter_mut()
        .chain(manifest.retired_surfaces.iter_mut())
    {
        let definition = surface
            .definition
            .as_ref()
            .ok_or(WorkspaceError::Internal("missing surface definition"))?;
        let validated = validate_definition(definition_dto(definition.clone())?)
            .map_err(|_| WorkspaceError::Internal("invalid surface definition"))?;
        surface.kind = match validated.type_id.as_str() {
            "repository" | "code.module" | "code.package" | "code.file" => "repository",
            "documentation" => "documentation",
            "binary" | "configuration" => "binary",
            "service" | "api.endpoint" => "service",
            "domain" | "host" => "domain",
            _ => "other",
        }
        .to_owned();
        surface.scope.clone_from(&validated.scope);
        surface.scope_state.clone_from(&validated.scope_state);
        surface.value.clone_from(&validated.locator.value);
        surface
            .out_of_scope_reason
            .clone_from(&validated.out_of_scope_reason);
        surface.created_by = surface
            .lineage
            .first()
            .map_or("user", |event| {
                if matches!(event.actor.as_str(), "agent" | "ai_import") {
                    "agent"
                } else {
                    "user"
                }
            })
            .to_owned();
        surface.revision = surface.lineage.last().map_or(0, |event| event.number);
        surface.created_at_ms = surface.lineage.first().map_or(0, |event| event.at_ms);
        surface.updated_at_ms = surface.lineage.last().map_or(0, |event| event.at_ms);
        if surface_number(&surface.id).is_none() || !ids.insert(surface.id.clone()) {
            return Err(WorkspaceError::Internal("invalid surface id"));
        }
        if surface
            .lineage
            .iter()
            .enumerate()
            .any(|(index, event)| event.number != index as u64 + 1 || event.at_ms == 0)
        {
            return Err(WorkspaceError::Internal("invalid surface lineage"));
        }
    }
    let active_ids: HashSet<_> = manifest
        .surfaces
        .iter()
        .map(|surface| surface.id.as_str())
        .collect();
    if manifest.surfaces.iter().any(|surface| {
        surface_number(&surface.id).is_some_and(|number| number >= manifest.next_surface_number)
    }) {
        return Err(WorkspaceError::Internal("invalid surface counter"));
    }
    for surface in &manifest.surfaces {
        let mut targets = HashSet::new();
        if surface.relationships.iter().any(|relationship| {
            relationship.target_id == surface.id
                || !active_ids.contains(relationship.target_id.as_str())
                || !targets.insert((
                    relationship.target_id.as_str(),
                    relationship.type_id.as_str(),
                ))
                || !valid_text(&relationship.label, 80, false)
                || !valid_optional_text(&relationship.type_id, 64, false)
                || !relationship.type_id.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'_')
                })
                || validate_evidence_refs(
                    relationship
                        .evidence_refs
                        .clone()
                        .into_iter()
                        .map(evidence_dto)
                        .collect(),
                )
                .is_err()
        }) {
            return Err(WorkspaceError::Internal("invalid surface relationship"));
        }
    }
    if !valid_surface_hierarchy(&manifest.surfaces) {
        return Err(WorkspaceError::Internal("invalid surface hierarchy"));
    }
    for surface in &manifest.retired_surfaces {
        if surface
            .lineage
            .last()
            .is_none_or(|event| event.action != "deleted")
        {
            return Err(WorkspaceError::Internal("invalid retired surface lineage"));
        }
    }
    Ok(manifest)
}

fn locator_identity(definition: &StoredDefinition) -> String {
    if definition.type_id == "domain" || definition.locator.kind == "domain" {
        definition.locator.value.to_lowercase()
    } else {
        definition.locator.value.clone()
    }
}
fn validate_map_mode(
    mode: WorkspaceMode,
    surfaces: &[StoredSurface],
) -> Result<(), WorkspaceError> {
    for surface in surfaces {
        if let Some(d) = &surface.definition
            && (!mode.accepts_map_type(&d.type_id)
                || (mode == WorkspaceMode::Security && d.research_question.is_some()))
        {
            return Err(WorkspaceError::Invalid);
        }
    }
    Ok(())
}

fn validate_surface_update_with_counter(
    inputs: Vec<WorkspaceSurfaceInput>,
    existing: &[StoredSurface],
    mut next_surface_number: u64,
) -> Result<(Vec<StoredSurface>, u64), WorkspaceError> {
    if inputs.len() > beale_contracts::MAX_WORKSPACE_SURFACES {
        return Err(WorkspaceError::Invalid);
    }
    let mut ids = HashSet::new();
    let mut remap = std::collections::HashMap::new();
    let mut result = Vec::with_capacity(inputs.len());
    for input in inputs {
        let mut definition = validate_definition(input.definition.ok_or(WorkspaceError::Invalid)?)?;
        let kind = match definition.type_id.as_str() {
            "repository" | "code.module" | "code.package" | "code.file" => "repository",
            "documentation" => "documentation",
            "binary" | "configuration" => "binary",
            "service" | "api.endpoint" => "service",
            "domain" | "host" => "domain",
            _ => "other",
        };
        let value = definition.locator.value.clone();
        let previous = existing
            .iter()
            .find(|item| item.id == input.id || item.legacy_ids.contains(&input.id));
        if previous.is_none()
            && !input.id.is_empty()
            && (surface_number(&input.id).is_some()
                || input.id.len() > 128
                || input.id.chars().any(char::is_control))
        {
            return Err(WorkspaceError::Invalid);
        }
        let id = if let Some(prior) = previous {
            prior.id.clone()
        } else {
            let id = format!("S{next_surface_number}");
            next_surface_number = next_surface_number
                .checked_add(1)
                .ok_or(WorkspaceError::Internal("surface ID overflow"))?;
            id
        };
        if !input.id.is_empty() && remap.insert(input.id, id.clone()).is_some() {
            return Err(WorkspaceError::Invalid);
        }
        if !ids.insert(id.clone()) || input.relationships.len() > 64 {
            return Err(WorkspaceError::Invalid);
        }
        if definition.scope_state == "unknown"
            && let Some(prior) = previous
        {
            definition.scope_state.clone_from(&prior.scope_state);
        }
        if definition.scope == "out_of_scope" && definition.out_of_scope_reason.is_none() {
            definition.out_of_scope_reason = Some("Set in workspace".to_owned());
        }
        let unchanged = previous.is_some_and(|prior| {
            prior.kind == kind
                && prior.scope == definition.scope
                && prior
                    .definition
                    .as_ref()
                    .is_some_and(|old| locator_identity(old) == locator_identity(&definition))
        });
        let created_by = if unchanged {
            previous.map_or("user", |prior| prior.created_by.as_str())
        } else if definition.scope_state == "candidate" {
            "agent"
        } else {
            "user"
        };
        let relationships = input
            .relationships
            .into_iter()
            .map(|relationship| {
                Ok(StoredRelationship {
                    target_id: relationship.target_id,
                    label: relationship.label.trim().to_owned(),
                    type_id: relationship.type_id.trim().to_owned(),
                    evidence_refs: validate_evidence_refs(relationship.evidence_refs)?,
                })
            })
            .collect::<Result<Vec<_>, WorkspaceError>>()?;
        result.push(StoredSurface {
            id,
            kind: kind.to_owned(),
            scope: definition.scope.clone(),
            scope_state: definition.scope_state.clone(),
            value,
            created_by: created_by.to_owned(),
            out_of_scope_reason: definition.out_of_scope_reason.clone(),
            relationships,
            definition: Some(definition),
            legacy_ids: previous.map_or_else(Vec::new, |prior| prior.legacy_ids.clone()),
            created_at_ms: 0,
            updated_at_ms: 0,
            revision: 0,
            lineage: Vec::new(),
        });
    }
    for surface in &mut result {
        for relationship in &mut surface.relationships {
            if let Some(target) = remap.get(&relationship.target_id) {
                relationship.target_id = target.clone();
            }
        }
        let mut targets = HashSet::new();
        for relationship in &surface.relationships {
            if relationship.target_id == surface.id
                || !ids.contains(&relationship.target_id)
                || !targets.insert((&relationship.target_id, &relationship.type_id))
                || !valid_text(&relationship.label, 80, false)
                || !valid_optional_text(&relationship.type_id, 64, false)
                || !relationship.type_id.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'_')
                })
            {
                return Err(WorkspaceError::Invalid);
            }
        }
    }
    if !valid_surface_hierarchy(&result) {
        return Err(WorkspaceError::Invalid);
    }
    let parents = result
        .iter()
        .flat_map(|surface| {
            surface
                .relationships
                .iter()
                .filter(|link| link.type_id == "contains")
                .map(|link| (link.target_id.as_str(), surface.id.as_str()))
        })
        .collect::<std::collections::HashMap<_, _>>();
    let mut seen = HashSet::new();
    for surface in &result {
        let definition = surface.definition.as_ref().ok_or(WorkspaceError::Invalid)?;
        let code_path = matches!(
            definition.type_id.as_str(),
            "code.module" | "code.package" | "code.file"
        ) && definition.locator.kind == "repository_path";
        let mut root = surface.id.as_str();
        let mut has_parent = false;
        if code_path {
            while let Some(parent) = parents.get(root) {
                root = parent;
                has_parent = true;
            }
        }
        let scope = if code_path && has_parent { root } else { "" };
        if !seen.insert((
            definition.type_id.clone(),
            locator_identity(definition),
            scope,
        )) {
            return Err(WorkspaceError::Tool(
                beale_contracts::tool_error::ToolError::invalid(if code_path {
                    "a code surface with this repository path already exists under the same top-level surface"
                } else {
                    "a surface with this type and locator already exists"
                }),
            ));
        }
    }
    Ok((result, next_surface_number))
}

fn valid_surface_hierarchy(surfaces: &[StoredSurface]) -> bool {
    let mut parents = std::collections::HashMap::new();
    for surface in surfaces {
        for link in &surface.relationships {
            if link.type_id == "contains"
                && parents
                    .insert(link.target_id.as_str(), surface.id.as_str())
                    .is_some()
            {
                return false;
            }
        }
    }
    surfaces.iter().all(|surface| {
        let mut seen = HashSet::new();
        let mut current = surface.id.as_str();
        while let Some(&parent) = parents.get(current) {
            if !seen.insert(current) {
                return false;
            }
            current = parent;
        }
        true
    })
}

#[cfg(test)]
fn validate_surface_update(
    inputs: Vec<beale_contracts::v1::WorkspaceSurfaceInput>,
    existing: &[StoredSurface],
) -> Result<Vec<StoredSurface>, WorkspaceError> {
    let next = existing
        .iter()
        .filter_map(|surface| surface_number(&surface.id))
        .max()
        .unwrap_or(0)
        + 1;
    validate_surface_update_with_counter(inputs, existing, next).map(|(surfaces, _)| surfaces)
}

fn validate_rules(inputs: Vec<String>) -> Result<Vec<String>, WorkspaceError> {
    if inputs.len() > 128 {
        return Err(WorkspaceError::Invalid);
    }
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(inputs.len());
    for input in inputs {
        let rule = input.trim();
        if !valid_text(rule, 2_000, true) || !seen.insert(rule.to_owned()) {
            return Err(WorkspaceError::Invalid);
        }
        result.push(rule.to_owned());
    }
    Ok(result)
}

fn rules_document(rules: &[String]) -> String {
    let mut content = String::from(
        "# Workspace rules\n\nMaintained by Beale from workspace.json. Change these rules in the workspace Rules view.\n",
    );
    if rules.is_empty() {
        content.push_str("\nNo workspace rules are recorded. Use the enabled Surfaces tools to inspect recorded scope; absence of rules does not grant authorization.\n");
    } else {
        for (index, rule) in rules.iter().enumerate() {
            content.push_str(&format!("\n## Rule {}\n\n{}\n", index + 1, rule));
        }
    }
    content
}

fn sync_rules_file(directory: &Path, rules: &[String]) -> Result<(), WorkspaceError> {
    let content = rules_document(rules);
    let path = directory.join("RULES.md");
    if fs::read(&path).ok().as_deref() != Some(content.as_bytes()) {
        write_replace(&path, content.as_bytes())?;
    }
    Ok(())
}

fn manifest_bytes(manifest: &StoredManifest, max_bytes: usize) -> Result<Vec<u8>, WorkspaceError> {
    let mut bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|_| WorkspaceError::Internal("encode workspace manifest"))?;
    // Formatting must not consume the remaining budget for canonical history.
    // Retain every field and receipt; the same document limit still applies.
    if bytes.len() >= max_bytes {
        bytes = serde_json::to_vec(manifest)
            .map_err(|_| WorkspaceError::Internal("encode workspace manifest"))?;
    }
    bytes.push(b'\n');
    if bytes.len() > max_bytes {
        return Err(WorkspaceError::Invalid);
    }
    Ok(bytes)
}

fn write_manifest(directory: &Path, manifest: &StoredManifest) -> Result<(), WorkspaceError> {
    let mut descriptor;
    let manifest = if manifest.schema_version == 11 {
        descriptor = manifest.clone();
        descriptor.surfaces.clear();
        descriptor.retired_surfaces.clear();
        descriptor.surface_receipts.clear();
        &descriptor
    } else {
        manifest
    };

    let bytes = manifest_bytes(manifest, MAX_MANIFEST_BYTES)?;
    let path = directory.join("workspace.json");
    let previous =
        fs::read(&path).map_err(|_| WorkspaceError::Internal("read workspace manifest"))?;
    write_replace(&path, &bytes)?;
    if let Err(error) = sync_rules_file(directory, &manifest.rules) {
        write_replace(&path, &previous)?;
        return Err(error);
    }
    Ok(())
}

fn write_replace(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    let parent = path.parent().ok_or(WorkspaceError::Invalid)?;
    let temp = parent
        .join(".beale")
        .join(format!("update-{}.tmp", Uuid::new_v4()));
    if let Err(error) = write_new(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(WorkspaceError::Internal("replace workspace file"));
    }
    sync_directory(parent)
}

fn sync_directory(directory: &Path) -> Result<(), WorkspaceError> {
    #[cfg(unix)]
    fs::File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(|_| WorkspaceError::Internal("sync workspace directory"))?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| WorkspaceError::Internal("create workspace file"))?;
    file.write_all(bytes)
        .map_err(|_| WorkspaceError::Internal("write workspace file"))?;
    file.sync_all()
        .map_err(|_| WorkspaceError::Internal("sync workspace file"))
}

fn valid_text(value: &str, max: usize, multiline: bool) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value.chars().any(|character| {
            character.is_control() && !(multiline && matches!(character, '\n' | '\t'))
        })
}

fn validate(request: CreateWorkspaceRequest) -> Result<ValidatedWorkspace, WorkspaceError> {
    let mode = WorkspaceMode::try_from(request.mode).map_err(|_| WorkspaceError::Invalid)?;
    if mode != WorkspaceMode::Security && !request.research_kit_id.is_empty() {
        return Err(WorkspaceError::Invalid);
    }
    let name = request.name.trim();
    let guidance = request.guidance.replace("\r\n", "\n").replace('\r', "\n");
    if !valid_text(name, 200, false)
        || guidance.len() > 20_000
        || guidance
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        || request.surfaces.len() > beale_contracts::MAX_WORKSPACE_SURFACES
        || request.rules.len() > 128
        || !beale_contracts::workspace_logo::valid(&request.logo_rgba)
    {
        return Err(WorkspaceError::Invalid);
    }
    if request.research_kit_id.is_empty() {
        if !request.source_identifier.is_empty() || !request.source_policy.is_empty() {
            return Err(WorkspaceError::Invalid);
        }
    } else if !research_kits::valid_id(&request.research_kit_id)
        || research_kits::canonical_identifier(&request.research_kit_id, &request.source_identifier)
            .as_deref()
            != Some(request.source_identifier.as_str())
        || request.source_policy.len() > 256_000
        || request
            .source_policy
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
    {
        return Err(WorkspaceError::Invalid);
    }
    let directory = normalize_directory(&request.directory)?;
    let (mut surfaces, next_surface_number) =
        validate_surface_update_with_counter(request.surfaces, &[], 1)?;
    for surface in &mut surfaces {
        if surface.scope == "out_of_scope"
            && let Some(definition) = &mut surface.definition
            && definition.out_of_scope_reason.is_none()
        {
            definition.out_of_scope_reason = Some("Set at workspace creation".to_owned());
            surface
                .out_of_scope_reason
                .clone_from(&definition.out_of_scope_reason);
        }
    }
    validate_map_mode(mode, &surfaces)?;
    stamp_lineage(&mut surfaces, &[], "operator")?;
    let mut rules = Vec::with_capacity(request.rules.len());
    let mut seen_rules = HashSet::new();
    for rule in request.rules {
        let rule = rule.trim();
        if !valid_text(rule, 2_000, true) || !seen_rules.insert(rule.to_owned()) {
            return Err(WorkspaceError::Invalid);
        }
        rules.push(rule.to_owned());
    }
    if rules.is_empty() && !surfaces.iter().any(|surface| surface.scope == "in_scope") {
        return Err(WorkspaceError::Invalid);
    }
    Ok(ValidatedWorkspace {
        mode,
        name: name.to_owned(),
        directory,
        guidance: guidance.trim().to_owned(),
        research_kit_id: request.research_kit_id,
        research_kit_source_identifier: request.source_identifier,
        source_policy: request.source_policy,
        logo_rgba: request.logo_rgba,
        surfaces,
        next_surface_number,
        rules,
    })
}

fn normalize_directory(value: &str) -> Result<PathBuf, WorkspaceError> {
    if !valid_text(value, 4_096, false) {
        return Err(WorkspaceError::Invalid);
    }
    let path = Path::new(value.trim());
    if !path.is_absolute() {
        return Err(WorkspaceError::Invalid);
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            Err(WorkspaceError::Conflict)
        }
        Ok(_) => fs::canonicalize(path)
            .map_err(|_| WorkspaceError::Internal("canonicalize workspace directory")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or(WorkspaceError::Invalid)?;
            let name = path.file_name().ok_or(WorkspaceError::Invalid)?;
            let parent = fs::canonicalize(parent).map_err(|_| WorkspaceError::Invalid)?;
            Ok(parent.join(name))
        }
        Err(_) => Err(WorkspaceError::Internal("inspect workspace directory")),
    }
}

#[derive(Clone)]
struct WorkspaceState {
    token: String,
    store: WorkspaceStore,
    write_lock: Arc<Mutex<()>>,
}

pub fn router(token: String, store: WorkspaceStore) -> Router {
    Router::new()
        .merge(surface_api::routes())
        .merge(surface_transfer::routes())
        .merge(surface_jobs::routes())
        .route(WORKSPACES_PATH, get(list).post(create))
        .route(
            beale_contracts::WORKSPACE_REGISTER_PATH,
            axum::routing::post(register),
        )
        .route(
            beale_contracts::WORKSPACE_IMPORT_STREAM_PATH,
            axum::routing::post(import::stream),
        )
        .route(
            beale_contracts::RESEARCH_KITS_PATH,
            get(research_kits::list),
        )
        .route(
            beale_contracts::RESEARCH_KIT_SET_ENABLED_PATH,
            axum::routing::post(research_kits::set_enabled),
        )
        .route(WORKSPACE_DETAILS_PATH, get(details).delete(remove))
        .route(WORKSPACE_CAMPAIGN_PATH, get(campaign))
        .route(
            WORKSPACE_FOUNDATION_PATH,
            get(foundation).put(update_foundation),
        )
        .route(WORKSPACE_SURFACES_PATH, get(surfaces).put(update_surfaces))
        .route(
            WORKSPACE_SURFACE_THREAT_MODEL_PATH,
            get(surface_threat_model).put(update_surface_threat_model),
        )
        .route(WORKSPACE_RULES_PATH, get(rules).put(update_rules))
        .layer(DefaultBodyLimit::max(
            beale_contracts::MAX_WORKSPACE_REQUEST_BYTES,
        ))
        .with_state(WorkspaceState {
            token,
            store,
            write_lock: Arc::new(Mutex::new(())),
        })
}

async fn list(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let workspaces = state.store.list().map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(ListWorkspacesResponse { workspaces }))
}

async fn create(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: CreateWorkspaceRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let created = state.store.create(request).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok((StatusCode::CREATED, response(created)))
}

async fn register(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: RegisterWorkspaceRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let summary = state.store.register(&request.directory).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok((StatusCode::CREATED, response(summary)))
}

async fn remove(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: RemoveWorkspaceRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    state.store.remove(&id, &request.name).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn details(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let details = state.store.details(&id).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(details))
}

async fn campaign(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    state.store.entry(&id).map_err(|error| error.status())?;
    Ok(response(WorkspaceCampaign {
        enabled_feature_ids: Vec::new(),
    }))
}

async fn foundation(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = state.store.foundation(&id).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(result))
}

async fn update_foundation(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: UpdateWorkspaceFoundationRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let result = state
        .store
        .update_foundation(&id, request)
        .map_err(|error| {
            error.report();
            error.status()
        })?;
    Ok(response(result))
}

async fn surfaces(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = state.store.surfaces(&id).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(result))
}

async fn update_surfaces(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: UpdateWorkspaceSurfacesRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let result = state.store.update_surfaces(&id, request).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(result))
}

async fn surface_threat_model(
    State(state): State<WorkspaceState>,
    RoutePath((id, surface_id)): RoutePath<(String, String)>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = state
        .store
        .threat_model(&id, &surface_id)
        .map_err(|error| {
            error.report();
            error.status()
        })?;
    Ok(response(result))
}

async fn update_surface_threat_model(
    State(state): State<WorkspaceState>,
    RoutePath((id, surface_id)): RoutePath<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: UpdateWorkspaceSurfaceThreatModelRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let result = state
        .store
        .update_threat_model(&id, &surface_id, request)
        .map_err(|error| {
            error.report();
            error.status()
        })?;
    Ok(response(result))
}

async fn rules(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = state.store.rules(&id).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(result))
}

async fn update_rules(
    State(state): State<WorkspaceState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: UpdateWorkspaceRulesRequest = checked_body(&headers, &body)?;
    let _guard = state.write_lock.lock().await;
    let result = state.store.update_rules(&id, request).map_err(|error| {
        error.report();
        error.status()
    })?;
    Ok(response(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use beale_contracts::{PROTOBUF_CONTENT_TYPE, WORKSPACES_PATH};
    use prost::Message;
    use tower::ServiceExt;

    fn example_input(value: &str, scope: SurfaceScope) -> WorkspaceSurfaceInput {
        WorkspaceSurfaceInput {
            id: String::new(),
            definition: Some(SurfaceDefinition {
                research_question: None,
                type_id: "domain".to_owned(),
                name: value.to_owned(),
                locator: Some(SurfaceLocator {
                    kind: "domain".to_owned(),
                    value: value.to_owned(),
                }),
                scope: scope as i32,
                scope_state: SurfaceScopeState::Approved as i32,
                out_of_scope_reason: if scope == SurfaceScope::OutOfScope {
                    "Excluded by operator.".to_owned()
                } else {
                    String::new()
                },
                ..Default::default()
            }),
            relationships: Vec::new(),
        }
    }

    #[test]
    fn compact_manifest_fallback_preserves_history_and_document_bound() {
        let base = std::env::temp_dir().join(format!("beale-format-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let _summary = store
            .create(example_request(&base.join("workspace")))
            .unwrap();
        let manifest = WorkspaceStore::read_manifest(&base.join("workspace")).unwrap();
        assert!(!manifest.surfaces[0].lineage.is_empty());
        let compact_len = serde_json::to_vec(&manifest).unwrap().len() + 1;
        let pretty = manifest_bytes(&manifest, MAX_MANIFEST_BYTES).unwrap();
        let compact = manifest_bytes(&manifest, compact_len).unwrap();
        assert!(pretty.len() > compact.len());
        assert_eq!(compact.len(), compact_len);
        assert!(manifest_bytes(&manifest, compact_len - 1).is_err());
        let restored: StoredManifest = serde_json::from_slice(&compact).unwrap();
        assert_eq!(
            serde_json::to_value(&restored).unwrap(),
            serde_json::to_value(&manifest).unwrap()
        );
        assert_eq!(
            manifest_bytes(&restored, MAX_MANIFEST_BYTES).unwrap(),
            pretty
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn large_surface_maps_round_trip_and_enforce_shared_bound() {
        let base = std::env::temp_dir().join(format!("beale-large-map-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let directory = base.join("workspace");
        let summary = store.create(example_request(&directory)).unwrap();
        let inputs: Vec<_> = (0..beale_contracts::MAX_WORKSPACE_SURFACES)
            .map(|index| {
                let mut input = example_input(
                    &format!("asset-{index}.example.test"),
                    SurfaceScope::InScope,
                );
                input.definition.as_mut().unwrap().description =
                    "Synthetic inventory description. ".repeat(8);
                input
            })
            .collect();
        let revision = store.surfaces(&summary.id).unwrap().revision;
        let payload = UpdateWorkspaceSurfacesRequest {
            expected_revision: revision,
            surfaces: inputs.clone(),
        }
        .encode_to_vec();
        assert!(payload.len() > 1_048_576);
        let token = "ab".repeat(32);
        let app = router(token.clone(), store.clone());
        let request = |body| {
            Request::builder()
                .method("PUT")
                .uri(format!("{WORKSPACES_PATH}/{}/surfaces", summary.id))
                .header(axum::http::header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
                .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(body))
                .unwrap()
        };
        let response = app.clone().oneshot(request(payload)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut saved = WorkspaceSurfaces::decode(
            to_bytes(
                response.into_body(),
                beale_contracts::MAX_WORKSPACE_DOCUMENT_BYTES,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(
            fs::metadata(directory.join("workspace.json"))
                .unwrap()
                .len()
                < 100_000
        );
        let oversized = vec![0; beale_contracts::MAX_WORKSPACE_REQUEST_BYTES + 1];
        assert_eq!(
            app.oneshot(request(oversized)).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            saved.surfaces.len(),
            beale_contracts::MAX_WORKSPACE_SURFACES
        );
        let mut excess = inputs;
        excess.push(example_input(
            "overflow.example.test",
            SurfaceScope::InScope,
        ));
        assert!(
            store
                .update_surfaces(
                    &summary.id,
                    UpdateWorkspaceSurfacesRequest {
                        expected_revision: saved.revision,
                        surfaces: excess,
                    }
                )
                .is_err()
        );
        // Repeated metadata enrichment retains full definition history.
        // Keep each request within its independent byte bound while the durable
        // history grows independently of the small workspace descriptor.
        for repetitions in [16, 24] {
            let updates = saved
                .surfaces
                .iter()
                .map(|surface| {
                    let mut definition = surface.definition.clone().unwrap();
                    definition.description =
                        "Synthetic inventory description. ".repeat(repetitions);
                    WorkspaceSurfaceInput {
                        id: surface.id.clone(),
                        definition: Some(definition),
                        relationships: surface.relationships.clone(),
                    }
                })
                .collect();
            let request = UpdateWorkspaceSurfacesRequest {
                expected_revision: saved.revision,
                surfaces: updates,
            };
            assert!(request.encoded_len() <= beale_contracts::MAX_WORKSPACE_REQUEST_BYTES);
            saved = store.update_surfaces(&summary.id, request).unwrap();
        }
        assert!(
            fs::metadata(directory.join("workspace.json"))
                .unwrap()
                .len()
                < 100_000
        );
        drop(store);
        let reopened = WorkspaceStore::at(base.join("host")).unwrap();
        assert_eq!(reopened.surfaces(&summary.id).unwrap(), saved);
        assert_eq!(
            reopened.details(&summary.id).unwrap().surfaces.len(),
            beale_contracts::MAX_WORKSPACE_SURFACES
        );
        drop(reopened);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn repository_paths_are_unique_within_a_top_level_surface() {
        fn input(
            id: &str,
            type_id: &str,
            locator: &str,
            children: &[&str],
        ) -> WorkspaceSurfaceInput {
            WorkspaceSurfaceInput {
                id: id.to_owned(),
                definition: Some(SurfaceDefinition {
                    type_id: type_id.to_owned(),
                    name: id.to_owned(),
                    locator: Some(SurfaceLocator {
                        kind: if type_id == "repository" {
                            "freeform"
                        } else {
                            "repository_path"
                        }
                        .to_owned(),
                        value: locator.to_owned(),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    scope_state: SurfaceScopeState::Candidate as i32,
                    ..Default::default()
                }),
                relationships: children
                    .iter()
                    .map(|child| SurfaceRelationship {
                        target_id: (*child).to_owned(),
                        label: "contains".to_owned(),
                        type_id: "contains".to_owned(),
                        ..Default::default()
                    })
                    .collect(),
            }
        }
        let inputs = vec![
            input("repo-a", "repository", "example-repository-a", &["file-a"]),
            input("repo-b", "repository", "example-repository-b", &["file-b"]),
            input("file-a", "code.file", "src/index.ts", &[]),
            input("file-b", "code.file", "src/index.ts", &[]),
        ];
        assert!(validate_surface_update_with_counter(inputs.clone(), &[], 1).is_ok());
        let mut duplicate = inputs;
        duplicate[0].relationships.push(SurfaceRelationship {
            target_id: "file-c".to_owned(),
            label: "contains".to_owned(),
            type_id: "contains".to_owned(),
            ..Default::default()
        });
        duplicate.push(input("file-c", "code.file", "src/index.ts", &[]));
        let error = match validate_surface_update_with_counter(duplicate, &[], 1) {
            Ok(_) => panic!("duplicate repository path should be rejected"),
            Err(error) => error,
        };
        assert!(
            matches!(error, WorkspaceError::Tool(error) if error.message.contains("same top-level surface"))
        );
    }

    fn example_request(directory: &Path) -> CreateWorkspaceRequest {
        CreateWorkspaceRequest {
            mode: WorkspaceMode::Security as i32,
            name: "Example Workspace".to_owned(),
            directory: directory.to_string_lossy().into_owned(),
            guidance: "Stay within recorded scope.".to_owned(),
            surfaces: vec![
                example_input("example.test", SurfaceScope::InScope),
                example_input("excluded.example.test", SurfaceScope::OutOfScope),
            ],
            rules: vec!["Do not contact excluded third parties.".to_owned()],
            research_kit_id: String::new(),
            source_identifier: String::new(),
            source_policy: String::new(),
            logo_rgba: Vec::new(),
        }
    }

    #[test]
    fn multiple_relationship_types_and_snapshot_lineage_are_preserved() {
        let mut first = example_input("example.test", SurfaceScope::InScope);
        first.id = "first".into();
        let mut second = example_input("other.example.test", SurfaceScope::InScope);
        second.id = "second".into();
        for kind in ["contains", "calls"] {
            first.relationships.push(SurfaceRelationship {
                target_id: "second".into(),
                type_id: kind.into(),
                label: kind.into(),
                evidence_refs: vec![],
            });
        }
        let snapshot = beale_contracts::evidence::TargetSnapshot {
            kind: "deployment".into(),
            locator: "https://example.test".into(),
            version: "build-example-001".into(),
            environment: "Synthetic deployment".into(),
            observed_at_ms: 1,
        };
        first
            .definition
            .as_mut()
            .unwrap()
            .target_snapshots
            .push(snapshot.clone());
        let mut saved = validate_surface_update(vec![first.clone(), second.clone()], &[]).unwrap();
        stamp_lineage(&mut saved, &[], "operator").unwrap();
        assert_eq!(saved[0].relationships.len(), 2);
        assert_eq!(
            surface_dto(saved[0].clone())
                .unwrap()
                .definition
                .unwrap()
                .target_snapshots,
            vec![snapshot]
        );
        first.relationships.push(first.relationships[1].clone());
        assert!(validate_surface_update(vec![first, second], &[]).is_err());
        assert!(
            saved[0].lineage[0]
                .changes
                .iter()
                .any(|c| c.after_json.contains("build-example-001"))
        );
    }

    #[test]
    fn hackerone_workspace_saves_full_policy_outside_guidance() {
        let base =
            std::env::temp_dir().join(format!("beale-kit-policy-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let mut request = example_request(&directory);
        let mut invalid_logo = example_request(&directory);
        invalid_logo.logo_rgba = vec![1];
        assert!(matches!(
            store.create(invalid_logo),
            Err(WorkspaceError::Invalid)
        ));
        request.research_kit_id = "hackerone".to_owned();
        request.source_identifier = "example-program".to_owned();
        request.source_policy = "Synthetic program policy.\n".repeat(3_000);
        request.logo_rgba = vec![42; beale_contracts::workspace_logo::BYTE_LEN];
        let original_policy = request.source_policy.clone();
        let summary = store.create(request).unwrap();
        assert_eq!(
            summary.logo_rgba,
            vec![42; beale_contracts::workspace_logo::BYTE_LEN]
        );
        assert_eq!(store.list().unwrap()[0].logo_rgba, summary.logo_rgba);
        let snapshot =
            fs::read_to_string(directory.join("references/hackerone-policy.md")).unwrap();
        assert!(snapshot.contains("https://hackerone.com/example-program"));
        assert!(snapshot.ends_with(&format!("{original_policy}\n")));
        assert!(store.details_for_host(&summary.id).unwrap().guidance.len() < 20_000);
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(manifest["researchKitId"], "hackerone");
        assert_eq!(manifest["researchKitSourceIdentifier"], "example-program");
        assert_eq!(
            manifest["logoRgba"].as_array().unwrap().len(),
            beale_contracts::workspace_logo::BYTE_LEN
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn research_maps_preserve_symbols_and_questions_and_reject_wrong_mode_types() {
        let base =
            std::env::temp_dir().join(format!("beale-domain-map-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        for mode in WorkspaceMode::ALL
            .into_iter()
            .filter(|m| *m != WorkspaceMode::Security)
        {
            let mut request = example_request(&base.join(format!("study-{}", mode as i32)));
            request.mode = mode as i32;
            let mut first = request.surfaces[0].clone();
            let d = first.definition.as_mut().unwrap();
            d.type_id = mode.map_types()[0].into();
            d.locator = Some(beale_contracts::v1::SurfaceLocator {
                kind: "freeform".into(),
                value: "ExampleSymbol".into(),
            });
            d.research_question = Some(beale_contracts::v1::ResearchQuestion {
                question: "Which example interpretation is supported?".into(),
                assumptions: vec!["Synthetic corpus".into()],
                alternatives: vec!["Example alternative".into()],
                validation_plan: "Compare the supplied examples.".into(),
            });
            let mut second = first.clone();
            second.id = String::new();
            second
                .definition
                .as_mut()
                .unwrap()
                .locator
                .as_mut()
                .unwrap()
                .value = "examplesymbol".into();
            request.surfaces = vec![first, second];
            let summary = store.create(request).unwrap();
            let details = store.details(&summary.id).unwrap();
            assert_eq!(details.surfaces.len(), 2);
            assert!(
                details.surfaces[0]
                    .definition
                    .as_ref()
                    .unwrap()
                    .research_question
                    .is_some()
            );
            assert!(store.threat_model(&summary.id, "S1").is_err());
            let mut wrong = details
                .surfaces
                .into_iter()
                .map(|s| WorkspaceSurfaceInput {
                    id: s.id,
                    definition: s.definition,
                    relationships: s.relationships,
                })
                .collect::<Vec<_>>();
            wrong[0].definition.as_mut().unwrap().type_id = if mode == WorkspaceMode::Mathematics {
                "cipher.ciphertext"
            } else {
                "math.object"
            }
            .into();
            assert!(
                store
                    .update_surfaces(
                        &summary.id,
                        UpdateWorkspaceSurfacesRequest {
                            expected_revision: 1,
                            surfaces: wrong
                        }
                    )
                    .is_err()
            );
        }
        drop(store);
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        assert_eq!(store.list().unwrap().len(), 5);
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn modes_survive_creation_reload_identity_edits_and_registration() {
        let base = std::env::temp_dir().join(format!("beale-modes-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        for mode in WorkspaceMode::ALL {
            let directory = base.join(format!("workspace-{}", mode as i32));
            let mut request = example_request(&directory);
            request.mode = mode as i32;
            request.guidance.clear();
            let created = store.create(request).unwrap();
            assert_eq!(created.mode, mode as i32);
            assert_eq!(
                store.details(&created.id).unwrap().guidance,
                DEFAULT_GUIDANCE
            );
            assert!(!DEFAULT_GUIDANCE.contains("target operations"));
            let path = directory.join("workspace.json");
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(manifest["schemaVersion"], 11);
            assert_eq!(manifest["mode"], serde_json::to_value(mode).unwrap());
            assert_eq!(
                store.details(&created.id).unwrap().summary.unwrap().mode,
                mode as i32
            );
            assert_eq!(
                store
                    .list()
                    .unwrap()
                    .iter()
                    .find(|s| s.id == created.id)
                    .unwrap()
                    .mode,
                mode as i32
            );
            let saved = store
                .update_foundation(
                    &created.id,
                    UpdateWorkspaceFoundationRequest {
                        expected_revision: 1,
                        name: created.name.clone(),
                        guidance: "Updated example guidance.".into(),
                        logo_rgba: None,
                    },
                )
                .unwrap();
            assert_eq!(saved.summary.unwrap().mode, mode as i32);
            store.remove(&created.id, &created.name).unwrap();
            let before = fs::read(&path).unwrap();
            let registered = store.register(&directory.to_string_lossy()).unwrap();
            assert_eq!(registered.mode, mode as i32);
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        drop(store);
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        assert_eq!(store.list().unwrap().len(), WorkspaceMode::ALL.len());
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn missing_legacy_mode_defaults_to_security_but_unknown_modes_are_rejected() {
        let base =
            std::env::temp_dir().join(format!("beale-mode-compat-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let directory = base.join("workspace");
        let mut invalid = example_request(&directory);
        invalid.mode = 999;
        assert!(matches!(
            store.create(invalid),
            Err(WorkspaceError::Invalid)
        ));
        assert!(!directory.exists());
        let mut kit = example_request(&directory);
        kit.mode = WorkspaceMode::History as i32;
        kit.research_kit_id = "hackerone".into();
        assert!(matches!(store.create(kit), Err(WorkspaceError::Invalid)));
        let created = store.create(example_request(&directory)).unwrap();
        let path = directory.join("workspace.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["schemaVersion"] = 7.into();
        manifest.as_object_mut().unwrap().remove("mode");
        let legacy = serde_json::to_vec(&manifest).unwrap();
        fs::write(&path, &legacy).unwrap();
        assert_eq!(
            store.details(&created.id).unwrap().summary.unwrap().mode,
            WorkspaceMode::Security as i32
        );
        assert_eq!(
            store.foundation(&created.id).unwrap().summary.unwrap().mode,
            0
        );
        assert_eq!(store.list().unwrap()[0].mode, 0);
        store.remove(&created.id, &created.name).unwrap();
        assert_eq!(
            store.register(&directory.to_string_lossy()).unwrap().mode,
            0
        );
        let migrated: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(migrated["schemaVersion"], 11);
        assert_eq!(store.surfaces(&created.id).unwrap().surfaces.len(), 2);
        manifest["mode"] = "unknown".into();
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert!(store.details(&created.id).is_err());
        assert_eq!(
            store.list().unwrap()[0].mode,
            WorkspaceMode::Security as i32
        );
        store.remove(&created.id, &created.name).unwrap();
        assert!(matches!(
            store.register(&directory.to_string_lossy()),
            Err(WorkspaceError::Invalid)
        ));
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn registry_preserves_mode_when_manifest_is_unavailable_or_corrupt() {
        let base =
            std::env::temp_dir().join(format!("beale-mode-registry-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let mut request = example_request(&base.join("study"));
        request.mode = WorkspaceMode::Mathematics as i32;
        let study = store.create(request).unwrap();
        let other = store.create(example_request(&base.join("other"))).unwrap();
        let path = base.join("study/workspace.json");
        let valid = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        drop(store);
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(
            listed
                .iter()
                .find(|entry| entry.id == study.id)
                .unwrap()
                .mode,
            study.mode
        );
        assert!(store.details(&study.id).is_err());
        assert!(store.details(&other.id).is_ok());
        fs::write(&path, b"invalid").unwrap();
        assert_eq!(store.list().unwrap().len(), 2);
        assert!(store.details(&study.id).is_err());
        // Modern missing mode and identity changes must fail on every manifest reader.
        let original: serde_json::Value = serde_json::from_slice(&valid).unwrap();
        for (key, value) in [
            ("mode", serde_json::Value::Null),
            ("mode", "history".into()),
            ("foundationRevision", 0.into()),
        ] {
            let mut manifest = original.clone();
            if value.is_null() {
                manifest.as_object_mut().unwrap().remove(key);
            } else {
                manifest[key] = value;
            }
            fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            assert!(store.details(&study.id).is_err());
            assert!(store.foundation(&study.id).is_err());
            assert!(store.surfaces(&study.id).is_err());
            assert_eq!(
                store
                    .list()
                    .unwrap()
                    .iter()
                    .find(|entry| entry.id == study.id)
                    .unwrap()
                    .mode,
                study.mode
            );
        }
        fs::write(&path, &valid).unwrap();
        assert_eq!(
            store.details(&study.id).unwrap().summary.unwrap().mode,
            study.mode
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn old_registry_recovers_modes_from_valid_manifests_without_rewriting_files() {
        let base =
            std::env::temp_dir().join(format!("beale-mode-upgrade-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let mut request = example_request(&base.join("study"));
        request.mode = WorkspaceMode::History as i32;
        let created = store.create(request).unwrap();
        let path = base.join("study/workspace.json");
        let before = fs::read(&path).unwrap();
        // Simulate an older registration awaiting mode resolution after host schema 5.
        store
            .db
            .with_connection(|db| Ok(db.execute("UPDATE workspaces SET mode=NULL", [])?))
            .unwrap();
        drop(store);
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(
            store.list().unwrap()[0].mode,
            WorkspaceMode::Security as i32
        );
        // An unrelated registry write must preserve the unresolved mode so it can
        // be recovered when the original workspace becomes available again.
        let other = store.create(example_request(&base.join("other"))).unwrap();
        assert_eq!(store.db.workspaces().unwrap()[0].mode, None);
        fs::write(&path, &before).unwrap();
        assert_eq!(store.list().unwrap()[0].mode, created.mode);
        assert_eq!(
            store.db.workspaces().unwrap()[0].mode,
            Some(WorkspaceMode::History)
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        // A stale refresh must not restore removed rows or overwrite a new registration.
        let mut old = store.db.workspaces().unwrap();
        old[0].mode = Some(WorkspaceMode::Ciphers);
        store.db.refresh_workspace_modes(&old).unwrap();
        assert_eq!(
            store.db.workspaces().unwrap()[0].mode,
            Some(WorkspaceMode::History)
        );
        store.remove(&created.id, &created.name).unwrap();
        store.db.refresh_workspace_modes(&old).unwrap();
        assert_eq!(
            store
                .list()
                .unwrap()
                .iter()
                .map(|s| &s.id)
                .collect::<Vec<_>>(),
            vec![&other.id]
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn bugcrowd_workspace_saves_published_brief_snapshot() {
        let base = std::env::temp_dir().join(format!("beale-bugcrowd-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let mut request = example_request(&directory);
        request.research_kit_id = "bugcrowd".to_owned();
        request.source_identifier = "example-program".to_owned();
        request.source_policy = "## Description\n\nSynthetic policy.\n".to_owned();
        let created = store.create(request).unwrap();
        let snapshot = fs::read_to_string(directory.join("references/bugcrowd-policy.md")).unwrap();
        assert!(snapshot.contains("https://bugcrowd.com/engagements/example-program"));
        assert!(snapshot.contains("Synthetic policy."));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(manifest["researchKitId"], "bugcrowd");
        assert_eq!(
            store.details_for_host(&created.id).unwrap().guidance,
            "Stay within recorded scope.\n"
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn workspace_logo_persists_replaces_and_removes_with_foundation_revisions() {
        let base = std::env::temp_dir().join(format!("beale-logo-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let created = store
            .create(example_request(&base.join("workspace")))
            .unwrap();
        assert!(created.logo_rgba.is_empty());
        let request = |revision, logo_rgba| UpdateWorkspaceFoundationRequest {
            expected_revision: revision,
            name: created.name.clone(),
            guidance: "Use only example.test.".to_owned(),
            logo_rgba,
        };
        let logo = vec![100; beale_contracts::workspace_logo::BYTE_LEN];
        assert!(matches!(
            store.update_foundation(&created.id, request(1, Some(vec![1]))),
            Err(WorkspaceError::Invalid)
        ));
        assert_eq!(store.foundation(&created.id).unwrap().revision, 1);
        let saved = store
            .update_foundation(&created.id, request(1, Some(logo.clone())))
            .unwrap();
        assert_eq!(saved.summary.unwrap().logo_rgba, logo);
        assert!(matches!(
            store.update_foundation(&created.id, request(1, Some(Vec::new()))),
            Err(WorkspaceError::Conflict)
        ));
        let reopened = WorkspaceStore::at(base.join("host")).unwrap();
        assert_eq!(reopened.list().unwrap()[0].logo_rgba, logo);
        assert_eq!(
            reopened
                .details(&created.id)
                .unwrap()
                .summary
                .unwrap()
                .logo_rgba,
            logo
        );
        assert_eq!(
            store
                .update_foundation(&created.id, request(2, None))
                .unwrap()
                .summary
                .unwrap()
                .logo_rgba,
            logo
        );
        let replacement = vec![200; beale_contracts::workspace_logo::BYTE_LEN];
        assert_eq!(
            store
                .update_foundation(&created.id, request(3, Some(replacement.clone())))
                .unwrap()
                .summary
                .unwrap()
                .logo_rgba,
            replacement
        );
        store
            .update_foundation(&created.id, request(4, Some(Vec::new())))
            .unwrap();
        assert!(reopened.list().unwrap()[0].logo_rgba.is_empty());
        assert!(
            !fs::read_to_string(base.join("workspace/workspace.json"))
                .unwrap()
                .contains("logoRgba")
        );
        drop(reopened);
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn rules_file_tracks_creation_updates_and_legacy_backfill_with_optional_guidance() {
        let base = std::env::temp_dir().join(format!("beale-rules-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let summary = store.create(example_request(&directory)).unwrap();
        let original = fs::read_to_string(directory.join("RULES.md")).unwrap();
        assert!(original.contains("Do not contact excluded third parties."));
        fs::remove_file(directory.join("RULES.md")).unwrap();
        fs::remove_file(directory.join("AGENTS.md")).unwrap();
        assert!(
            store
                .details_for_host(&summary.id)
                .unwrap()
                .guidance
                .is_empty()
        );
        assert!(store.foundation(&summary.id).unwrap().guidance.is_empty());
        assert_eq!(
            fs::read_to_string(directory.join("RULES.md")).unwrap(),
            original
        );
        let rules = vec!["Only example.test is authorized.\nKeep verification evidence.".into()];
        let updated = store
            .update_rules(
                &summary.id,
                UpdateWorkspaceRulesRequest {
                    expected_revision: 1,
                    rules: rules.clone(),
                },
            )
            .unwrap();
        assert_eq!(updated.revision, 2);
        assert_eq!(
            fs::read_to_string(directory.join("RULES.md")).unwrap(),
            rules_document(&rules)
        );
        assert!(matches!(
            store.update_rules(
                &summary.id,
                UpdateWorkspaceRulesRequest {
                    expected_revision: 1,
                    rules: vec!["Stale example rule".into()]
                }
            ),
            Err(WorkspaceError::Conflict)
        ));
        assert_eq!(
            fs::read_to_string(directory.join("RULES.md")).unwrap(),
            rules_document(&rules)
        );
        fs::write(directory.join("RULES.md"), "Stale projection").unwrap();
        store.details_for_host(&summary.id).unwrap();
        assert_eq!(
            fs::read_to_string(directory.join("RULES.md")).unwrap(),
            rules_document(&rules)
        );
        fs::remove_file(directory.join("RULES.md")).unwrap();
        fs::create_dir(directory.join("RULES.md")).unwrap();
        assert!(
            store
                .update_rules(
                    &summary.id,
                    UpdateWorkspaceRulesRequest {
                        expected_revision: 2,
                        rules: vec!["New example rule".into()]
                    }
                )
                .is_err()
        );
        assert_eq!(store.rules(&summary.id).unwrap().revision, 2);
        assert_eq!(store.rules(&summary.id).unwrap().rules, rules);
        fs::remove_dir(directory.join("RULES.md")).unwrap();
        store
            .update_rules(
                &summary.id,
                UpdateWorkspaceRulesRequest {
                    expected_revision: 2,
                    rules: vec![],
                },
            )
            .unwrap();
        assert!(
            fs::read_to_string(directory.join("RULES.md"))
                .unwrap()
                .contains("No workspace rules are recorded")
        );
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn required_definition_and_evidence_refs_are_validated() {
        let mut input = example_input("example.test", SurfaceScope::InScope);
        assert!(validate_surface_update(vec![WorkspaceSurfaceInput::default()], &[]).is_err());
        input
            .definition
            .as_mut()
            .unwrap()
            .evidence_refs
            .push(SurfaceEvidence {
                kind: "tool_result".to_owned(),
                reference: "result-example-001".to_owned(),
                note: "Observed host response".to_owned(),
            });
        let saved = validate_surface_update(vec![input.clone()], &[]).unwrap();
        assert_eq!(
            saved[0].definition.as_ref().unwrap().evidence_refs[0].reference,
            "result-example-001"
        );
        input.definition.as_mut().unwrap().evidence_refs[0].kind = "Invalid Kind".to_owned();
        assert!(validate_surface_update(vec![input], &[]).is_err());
    }

    #[test]
    fn containment_has_one_parent_and_no_cycles() {
        let mut root = example_input("root.example.test", SurfaceScope::InScope);
        root.id = "draft-root".to_owned();
        let mut child = example_input("child.example.test", SurfaceScope::InScope);
        child.id = "draft-child".to_owned();
        let mut another = example_input("another.example.test", SurfaceScope::InScope);
        another.id = "draft-another".to_owned();
        let contains = |target: &str| SurfaceRelationship {
            target_id: target.to_owned(),
            label: "contains".to_owned(),
            type_id: "contains".to_owned(),
            ..Default::default()
        };
        root.relationships.push(contains("draft-child"));
        assert!(
            validate_surface_update(vec![root.clone(), child.clone(), another.clone()], &[])
                .is_ok()
        );
        another.relationships.push(contains("draft-child"));
        assert!(validate_surface_update(vec![root.clone(), child.clone(), another], &[]).is_err());
        child.relationships.push(contains("draft-root"));
        assert!(validate_surface_update(vec![root, child], &[]).is_err());
    }

    #[test]
    fn relationships_remap_draft_ids_and_preserve_evidence() {
        let mut source = example_input("example.test", SurfaceScope::InScope);
        source.id = "draft-source".to_owned();
        source.relationships.push(SurfaceRelationship {
            target_id: "draft-target".to_owned(),
            label: "calls".to_owned(),
            type_id: "calls".to_owned(),
            evidence_refs: vec![SurfaceEvidence {
                kind: "artifact".to_owned(),
                reference: "artifact-example-001".to_owned(),
                note: String::new(),
            }],
        });
        let mut target = example_input("api.example.test", SurfaceScope::InScope);
        target.id = "draft-target".to_owned();
        let saved = validate_surface_update(vec![source.clone(), target], &[]).unwrap();
        assert_eq!(saved[0].relationships[0].target_id, "S2");
        assert_eq!(
            saved[0].relationships[0].evidence_refs[0].reference,
            "artifact-example-001"
        );
        assert!(validate_surface_update(vec![source], &[]).is_err());
    }

    #[test]
    fn v5_manifest_migrates_parent_and_description_without_progress_fields() {
        let value = serde_json::json!({
            "schemaVersion":5,"workspaceId":"workspace-example","name":"Example Workspace","directories":[],"nextSurfaceNumber":3,"rules":[],
            "surfaces":[
                {"id":"S1","kind":"repository","scope":"in_scope","scopeState":"approved","value":"example repository","createdBy":"user","relationships":[],"definition":{"typeId":"repository","name":"Example repository","locator":{"kind":"freeform","value":"example repository"},"summary":"Research code","source":"operator"}},
                {"id":"S2","kind":"other","scope":"in_scope","value":"src/parser","createdBy":"user","relationships":[],"definition":{"typeId":"code.module","name":"Parser","locator":{"kind":"repository_path","value":"src/parser"},"parentId":"S1","context":"Parses inputs","source":"operator"}}
            ]
        });
        let manifest: StoredManifest = serde_json::from_value(value).unwrap();
        let migrated = normalize_manifest(manifest).unwrap();
        assert_eq!(migrated.schema_version, 10);
        assert_eq!(migrated.surfaces[0].relationships[0].target_id, "S2");
        assert_eq!(
            migrated.surfaces[1]
                .definition
                .as_ref()
                .unwrap()
                .description,
            "Parses inputs"
        );
        let serialized = serde_json::to_value(&migrated).unwrap();
        let surface = serialized["surfaces"][0].as_object().unwrap();
        assert_eq!(surface.len(), 4);
        for key in ["id", "definition", "relationships", "lineage"] {
            assert!(surface.contains_key(key));
        }
        assert!(
            serialized["surfaces"][1]["definition"]
                .get("parentId")
                .is_none()
        );
    }

    #[test]
    fn v3_manifest_rewrites_legacy_parent_ids_as_relationships() {
        let value = serde_json::json!({
            "schemaVersion":3,"workspaceId":"workspace-example","name":"Example Workspace","directories":[],"rules":[],
            "surfaces":[
                {"id":"legacy-repo","kind":"repository","scope":"in_scope","value":"example repository","createdBy":"user","definition":{"typeId":"repository","name":"Example repository","locator":{"kind":"freeform","value":"example repository"}}},
                {"id":"legacy-module","kind":"other","scope":"in_scope","value":"src/parser","createdBy":"user","definition":{"typeId":"code.module","name":"Parser","locator":{"kind":"repository_path","value":"src/parser"},"parentId":"legacy-repo"}}
            ]
        });
        let manifest: StoredManifest = serde_json::from_value(value).unwrap();
        let migrated = normalize_manifest(manifest).unwrap();
        assert_eq!(migrated.schema_version, 10);
        assert_eq!(migrated.surfaces[0].id, "S1");
        assert_eq!(migrated.surfaces[0].relationships[0].target_id, "S2");
        assert_eq!(
            migrated.surfaces[1].definition.as_ref().unwrap().scope,
            "in_scope"
        );
    }

    #[test]
    fn lineage_and_manifest_survive_edits_and_retirement() {
        let base = std::env::temp_dir().join(format!("beale-surface-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let summary = store.create(example_request(&directory)).unwrap();
        let original = store.surfaces(&summary.id).unwrap();
        assert_eq!(original.surfaces[0].lineage[0].action, "created");
        let mut inputs = original
            .surfaces
            .into_iter()
            .map(|surface| WorkspaceSurfaceInput {
                id: surface.id,
                definition: surface.definition,
                relationships: surface.relationships,
            })
            .collect::<Vec<_>>();
        inputs[0].definition.as_mut().unwrap().description =
            "Updated example description".to_owned();
        let updated = store
            .update_surfaces(
                &summary.id,
                UpdateWorkspaceSurfacesRequest {
                    expected_revision: original.revision,
                    surfaces: inputs,
                },
            )
            .unwrap();
        assert_eq!(updated.surfaces[0].lineage.len(), 2);
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(manifest["schemaVersion"], 11);
        assert!(manifest["surfaces"].as_array().unwrap().is_empty());
        assert_eq!(
            updated.surfaces[0].definition.as_ref().unwrap().description,
            "Updated example description"
        );
        drop(store);
        let reopened = WorkspaceStore::at(base.join("host")).unwrap();
        assert_eq!(
            reopened.surfaces(&summary.id).unwrap().surfaces[0]
                .lineage
                .len(),
            2
        );
        reopened
            .update_surfaces(
                &summary.id,
                UpdateWorkspaceSurfacesRequest {
                    expected_revision: updated.revision,
                    surfaces: Vec::new(),
                },
            )
            .unwrap();
        let (retired, deleted) = reopened
            .surface_for_host(&summary.id, "S1")
            .unwrap()
            .unwrap();
        assert!(deleted);
        assert_eq!(retired.lineage.last().unwrap().action, "deleted");
        drop(reopened);
        fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn removal_and_local_registration_preserve_files_history_and_settings() {
        let base = std::env::temp_dir().join(format!("beale-register-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        let created = store.create(example_request(&directory)).unwrap();
        fs::write(directory.join("evidence/example.bin"), [0, 1, 2, 255]).unwrap();
        let files = [
            "workspace.json",
            "AGENTS.md",
            "RULES.md",
            "evidence/example.bin",
        ];
        let before: Vec<_> = files
            .iter()
            .map(|name| fs::read(directory.join(name)).unwrap())
            .collect();
        let session = beale_storage::SessionRow {
            id: "session-example".into(),
            workspace_id: created.id.clone(),
            title: "Example research".into(),
            created_at_ms: 1,
            last_message_at_ms: 1,
            agent_name: String::new(),
        };
        store.db.create_session(&session, None, |_| Ok(())).unwrap();
        store
            .db
            .set_extension_scope(
                "feature",
                "example-feature",
                false,
                std::slice::from_ref(&created.id),
            )
            .unwrap();
        let saved_session = store.db.sessions().unwrap();
        let token = "ab".repeat(32);
        let app = router(token.clone(), store.clone());
        let request = |method: &str, path: &str, payload: Vec<u8>, auth: bool| {
            let mut builder = Request::builder()
                .method(method)
                .uri(path)
                .header(axum::http::header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE);
            if auth {
                builder =
                    builder.header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"));
            }
            builder.body(Body::from(payload)).unwrap()
        };
        let path = format!("{WORKSPACES_PATH}/{}", created.id);
        let remove = RemoveWorkspaceRequest {
            name: created.name.clone(),
        }
        .encode_to_vec();
        assert_eq!(
            app.clone()
                .oneshot(request("DELETE", &path, remove.clone(), false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "DELETE",
                    &path,
                    RemoveWorkspaceRequest {
                        name: "wrong name".into()
                    }
                    .encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::CONFLICT
        );
        assert!(store.contains(&created.id).unwrap());
        assert_eq!(
            app.clone()
                .oneshot(request("DELETE", &path, remove, true))
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );
        assert!(!store.contains(&created.id).unwrap());
        assert!(
            store
                .db
                .listed_sessions("internal:quick-chats", 100)
                .unwrap()
                .is_empty()
        );
        assert_eq!(store.db.sessions().unwrap(), saved_session);
        assert_eq!(
            store
                .db
                .extension_scope("feature", "example-feature")
                .unwrap()
                .workspace_ids,
            std::slice::from_ref(&created.id)
        );
        // Other registry edits and reopening the store cannot discard retained data.
        store
            .create(example_request(&base.join("another-workspace")))
            .unwrap();
        let reopened = WorkspaceStore::at(base.join("host")).unwrap();
        assert!(!reopened.contains(&created.id).unwrap());
        let payload = RegisterWorkspaceRequest {
            directory: directory.to_string_lossy().into_owned(),
        }
        .encode_to_vec();
        let register_path = beale_contracts::WORKSPACE_REGISTER_PATH;
        assert_eq!(
            app.clone()
                .oneshot(request("POST", register_path, payload.clone(), false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let result = app
            .clone()
            .oneshot(request("POST", register_path, payload.clone(), true))
            .await
            .unwrap();
        assert_eq!(result.status(), StatusCode::CREATED);
        let imported =
            WorkspaceSummary::decode(to_bytes(result.into_body(), 65536).await.unwrap()).unwrap();
        assert_eq!(imported, created);
        assert_eq!(
            app.oneshot(request("POST", register_path, payload, true))
                .await
                .unwrap()
                .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            reopened
                .db
                .listed_sessions("internal:quick-chats", 100)
                .unwrap(),
            saved_session
        );
        assert_eq!(
            reopened
                .db
                .extension_scope("feature", "example-feature")
                .unwrap()
                .workspace_ids,
            [created.id]
        );
        for (name, bytes) in files.iter().zip(before) {
            assert_eq!(fs::read(directory.join(name)).unwrap(), bytes);
        }
        drop(reopened);
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn local_registration_rejects_invalid_directories_and_duplicate_identity_without_writes() {
        let base =
            std::env::temp_dir().join(format!("beale-import-invalid-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let store = WorkspaceStore::at(base.join("host")).unwrap();
        assert!(matches!(
            store.register("relative-directory"),
            Err(WorkspaceError::Invalid)
        ));
        assert!(
            store
                .register(&base.join("missing").to_string_lossy())
                .is_err()
        );
        assert!(!base.join("missing").exists());
        let invalid = base.join("invalid");
        fs::create_dir(&invalid).unwrap();
        fs::write(invalid.join("workspace.json"), b"invalid").unwrap();
        assert!(matches!(
            store.register(&invalid.to_string_lossy()),
            Err(WorkspaceError::Invalid)
        ));
        assert_eq!(
            fs::read(invalid.join("workspace.json")).unwrap(),
            b"invalid"
        );
        let directory = base.join("workspace");
        let created = store.create(example_request(&directory)).unwrap();
        fs::copy(
            directory.join("workspace.json"),
            invalid.join("workspace.json"),
        )
        .unwrap();
        assert!(matches!(
            store.register(&invalid.to_string_lossy()),
            Err(WorkspaceError::Conflict)
        ));
        assert_eq!(store.list().unwrap(), [created]);
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn create_route_requires_authentication_and_returns_new_contract() {
        let base = std::env::temp_dir().join(format!("beale-route-example-{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let directory = base.join("workspace");
        let token = "ab".repeat(32);
        let app = router(
            token.clone(),
            WorkspaceStore::at(base.join("host")).unwrap(),
        );
        let payload = example_request(&directory).encode_to_vec();
        let request = |authorized: bool| {
            let mut builder = Request::builder()
                .method("POST")
                .uri(WORKSPACES_PATH)
                .header(axum::http::header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE);
            if authorized {
                builder =
                    builder.header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"));
            }
            builder.body(Body::from(payload.clone())).unwrap()
        };
        assert_eq!(
            app.clone().oneshot(request(false)).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let result = app.oneshot(request(true)).await.unwrap();
        assert_eq!(result.status(), StatusCode::CREATED);
        let summary =
            WorkspaceSummary::decode(to_bytes(result.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(summary.name, "Example Workspace");
        fs::remove_dir_all(base).unwrap();
    }
}
