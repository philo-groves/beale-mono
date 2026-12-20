use beale_contracts::{
    PROTOBUF_CONTENT_TYPE, PROTOBUF_STREAM_CONTENT_TYPE, SESSION_STREAM_MAX_FRAME_BYTES,
    WORKSPACE_IMPORT_STREAM_PATH, WORKSPACES_PATH,
    v1::{
        CreateWorkspaceRequest, ListWorkspacesResponse, SurfaceScope, SurfaceScopeState,
        UpdateWorkspaceFoundationRequest, UpdateWorkspaceRulesRequest, WorkspaceCampaign,
        WorkspaceDetails, WorkspaceFoundation, WorkspaceImportEvent, WorkspaceImportEventKind,
        WorkspaceImportRequest, WorkspaceImportResult, WorkspaceRules, WorkspaceSummary,
        WorkspaceSurfaceInput,
    },
};
use prost::Message;
use reqwest::{Client, Response, StatusCode, header::CONTENT_TYPE};
use std::{collections::HashSet, net::SocketAddr, path::Path, time::Duration};

use crate::workspace_creation::WorkspaceDraft;

const MAX_LIST_BYTES: usize = 2_097_152 + 4_096 * beale_contracts::workspace_logo::BYTE_LEN;
// A created summary can contain the full 64 × 64 logo, a 4 KiB directory,
// and a 200-character name (up to 800 UTF-8 bytes).
const MAX_CREATE_BYTES: usize = 8_192 + beale_contracts::workspace_logo::BYTE_LEN;
pub(crate) const WORKSPACE_CONFLICT_MESSAGE: &str =
    "Workspace changed elsewhere. Reload it before saving.";

#[derive(Clone)]
pub(crate) struct WorkspaceSections {
    pub(crate) details: WorkspaceDetails,
    pub(crate) foundation_revision: u64,
    pub(crate) surfaces_revision: u64,
    pub(crate) surface_revisions: std::collections::HashMap<String, u64>,
    pub(crate) surface_cursor: u64,
    pub(crate) surface_total: u64,
    pub(crate) surface_job: Option<beale_contracts::surfaces::Job>,
    pub(crate) rules_revision: u64,
    pub(crate) campaign: WorkspaceCampaign,
}

pub(crate) fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize workspace connection".to_owned())
}

pub(crate) fn import_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize import connection".to_owned())
}

pub(crate) async fn import_stream(
    client: &Client,
    addr: SocketAddr,
    request: WorkspaceImportRequest,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    mut progress: impl FnMut(WorkspaceImportEventKind, String, (u64, u64)),
) -> Result<WorkspaceImportResult, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let mut response = tokio::select! {
        response = client
            .post(format!("http://{addr}{WORKSPACE_IMPORT_STREAM_PATH}"))
            .bearer_auth(token)
            .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
            .body(request.encode_to_vec())
            .send() => response.map_err(|_| "Could not start workspace import".to_owned())?,
        _ = &mut cancel => return Err("Workspace import canceled".to_owned()),
    };
    if response.status() != StatusCode::OK {
        return Err(format!(
            "Workspace import unavailable ({})",
            response.status()
        ));
    }
    if response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_STREAM_CONTENT_TYPE)
    {
        return Err("Invalid workspace import stream".to_owned());
    }
    let mut pending = Vec::new();
    loop {
        let chunk = tokio::select! {
            chunk = response.chunk() => chunk.map_err(|_| "Workspace import was interrupted".to_owned())?,
            _ = &mut cancel => return Err("Workspace import canceled".to_owned()),
        };
        let Some(chunk) = chunk else {
            break;
        };
        pending.extend_from_slice(&chunk);
        loop {
            if pending.len() < 4 {
                break;
            }
            let size = u32::from_be_bytes(
                pending[..4]
                    .try_into()
                    .map_err(|_| "Invalid import frame".to_owned())?,
            ) as usize;
            if size == 0 || size > SESSION_STREAM_MAX_FRAME_BYTES {
                return Err("Invalid import frame size".to_owned());
            }
            if pending.len() < size + 4 {
                break;
            }
            let event = WorkspaceImportEvent::decode(&pending[4..size + 4])
                .map_err(|_| "Invalid import event".to_owned())?;
            pending.drain(..size + 4);
            match WorkspaceImportEventKind::try_from(event.kind) {
                Ok(
                    kind @ (WorkspaceImportEventKind::Progress
                    | WorkspaceImportEventKind::ReasoningDelta
                    | WorkspaceImportEventKind::ReasoningSummary
                    | WorkspaceImportEventKind::Commentary
                    | WorkspaceImportEventKind::ToolCall),
                ) if event.result.is_none()
                    && !event.text.is_empty()
                    && event.text.len() <= 16_384 =>
                {
                    progress(
                        kind,
                        event.text,
                        (event.reasoning_output_index, event.reasoning_summary_index),
                    )
                }
                Ok(WorkspaceImportEventKind::Completed) if event.text.is_empty() => {
                    let result = event.result.ok_or("Missing import draft".to_owned())?;
                    if result.name.trim().is_empty() {
                        return Err("Invalid import draft".to_owned());
                    }
                    return Ok(result);
                }
                Ok(WorkspaceImportEventKind::Failed)
                    if event.result.is_none() && !event.text.is_empty() =>
                {
                    return Err(event.text);
                }
                _ => return Err("Invalid import event".to_owned()),
            }
        }
    }
    Err("Workspace import ended before completion".to_owned())
}

pub(crate) fn request_from_draft(
    draft: &WorkspaceDraft,
) -> Result<CreateWorkspaceRequest, &'static str> {
    if let Some(error) = draft.validate_submission() {
        return Err(error);
    }
    if draft
        .surfaces
        .iter()
        .any(|surface| surface.definition.is_none())
    {
        return Err("Every surface needs a definition.");
    }
    Ok(CreateWorkspaceRequest {
        mode: draft.mode as i32,
        name: draft.name.text.trim().to_owned(),
        directory: draft.directory.text.trim().to_owned(),
        guidance: draft.guidance.text.clone(),
        surfaces: draft
            .surfaces
            .iter()
            .map(|surface| WorkspaceSurfaceInput {
                id: surface.id.clone(),
                definition: surface.definition.clone().map(|mut definition| {
                    definition.scope_state = match surface.created_by {
                        crate::workspace_creation::SurfaceCreator::User => {
                            SurfaceScopeState::Approved
                        }
                        crate::workspace_creation::SurfaceCreator::Agent => {
                            SurfaceScopeState::Candidate
                        }
                    } as i32;
                    definition
                }),
                relationships: surface.relationships.clone(),
            })
            .collect(),
        rules: draft.rules.clone(),
        research_kit_id: if draft.import_source
            == crate::workspace_creation::ImportSource::ResearchKit
        {
            draft.research_kit.id().to_owned()
        } else {
            String::new()
        },
        source_identifier: if draft.import_source
            == crate::workspace_creation::ImportSource::ResearchKit
        {
            draft.import_identifier.text.trim().to_owned()
        } else {
            String::new()
        },
        source_policy: if draft.import_source
            == crate::workspace_creation::ImportSource::ResearchKit
        {
            draft.import_policy.clone()
        } else {
            String::new()
        },
        logo_rgba: draft.logo_rgba.clone(),
    })
}

fn url(addr: SocketAddr) -> String {
    format!("http://{addr}{WORKSPACES_PATH}")
}

fn valid_content_type(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(PROTOBUF_CONTENT_TYPE))
}

async fn bounded_body(mut response: Response, max: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if chunk.len() <= max.saturating_sub(body.len()) => {
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(body),
            Ok(Some(_)) => return Err("Workspace response is too large".to_owned()),
            Err(_) => return Err("Could not read workspace response".to_owned()),
        }
    }
}

fn valid_summary(summary: &WorkspaceSummary) -> bool {
    beale_contracts::workspace_mode::WorkspaceMode::try_from(summary.mode).is_ok()
        && beale_contracts::workspace_logo::valid(&summary.logo_rgba)
        && uuid::Uuid::parse_str(&summary.id).is_ok()
        && !summary.name.trim().is_empty()
        && summary.name.chars().count() <= 200
        && !summary.name.chars().any(char::is_control)
        && summary.directory.len() <= 4_096
        && Path::new(&summary.directory).is_absolute()
}

pub(crate) async fn list(
    client: &Client,
    addr: SocketAddr,
) -> Result<Vec<WorkspaceSummary>, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response = client
        .get(url(addr))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not load workspaces".to_owned())?;
    if response.status() != StatusCode::OK || !valid_content_type(&response) {
        return Err(format!(
            "Workspace list is unavailable ({})",
            response.status()
        ));
    }
    let body = bounded_body(response, MAX_LIST_BYTES).await?;
    decode_list(&body)
}

fn decode_list(body: &[u8]) -> Result<Vec<WorkspaceSummary>, String> {
    let reply =
        ListWorkspacesResponse::decode(body).map_err(|_| "Invalid workspace list".to_owned())?;
    if reply.workspaces.len() > 4_096 {
        return Err("Invalid workspace list".to_owned());
    }
    let mut ids = HashSet::new();
    for workspace in &reply.workspaces {
        if !valid_summary(workspace) || !ids.insert(&workspace.id) {
            return Err("Invalid workspace list".to_owned());
        }
    }
    Ok(reply.workspaces)
}

pub(crate) async fn register(
    client: &Client,
    addr: SocketAddr,
    directory: String,
) -> Result<WorkspaceSummary, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response = client
        .post(format!(
            "http://{addr}{}",
            beale_contracts::WORKSPACE_REGISTER_PATH
        ))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(beale_contracts::v1::RegisterWorkspaceRequest { directory }.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Could not import workspace".to_owned())?;
    match response.status() {
        StatusCode::CREATED if valid_content_type(&response) => {}
        StatusCode::BAD_REQUEST => {
            return Err(
                "Choose an existing Beale workspace directory containing a valid workspace.json."
                    .to_owned(),
            );
        }
        StatusCode::CONFLICT => {
            return Err("This workspace identity or directory is already registered.".to_owned());
        }
        status => return Err(format!("Could not import workspace ({status})")),
    }
    let bytes = bounded_body(response, MAX_CREATE_BYTES).await?;
    let summary = WorkspaceSummary::decode(bytes.as_slice())
        .map_err(|_| "Invalid workspace response".to_owned())?;
    if !valid_summary(&summary) {
        return Err("Invalid workspace response".to_owned());
    }
    Ok(summary)
}

pub(crate) async fn remove(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
    name: String,
) -> Result<(), String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response = client
        .delete(format!("{}/{id}", url(addr)))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(beale_contracts::v1::RemoveWorkspaceRequest { name }.encode_to_vec())
        .send()
        .await
        .map_err(|_| {
            "Could not remove workspace. Retry or refresh the workspace list.".to_owned()
        })?;
    match response.status() {
        StatusCode::NO_CONTENT | StatusCode::NOT_FOUND => Ok(()),
        StatusCode::CONFLICT => {
            Err("The workspace name changed. Reload the workspace before removing it.".to_owned())
        }
        status => Err(format!("Could not remove workspace ({status})")),
    }
}

pub(crate) async fn create(
    client: &Client,
    addr: SocketAddr,
    request: CreateWorkspaceRequest,
) -> Result<WorkspaceSummary, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response = client
        .post(url(addr))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(request.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Could not create workspace".to_owned())?;
    match response.status() {
        StatusCode::CREATED if valid_content_type(&response) => {}
        StatusCode::BAD_REQUEST => {
            return Err("The app-server rejected the workspace details.".to_owned());
        }
        StatusCode::CONFLICT => {
            return Err(
                "The workspace directory is already registered or contains files.".to_owned(),
            );
        }
        StatusCode::UNAUTHORIZED => {
            return Err("The app-server rejected local authentication.".to_owned());
        }
        status => return Err(format!("Could not create workspace ({status})")),
    }
    let body = bounded_body(response, MAX_CREATE_BYTES).await?;
    let summary = WorkspaceSummary::decode(body.as_slice())
        .map_err(|_| "Invalid created workspace response".to_owned())?;
    if !valid_summary(&summary) {
        return Err("Invalid created workspace response".to_owned());
    }
    Ok(summary)
}

async fn get_section<M: Message + Default>(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
    token: &str,
    suffix: &str,
    max: usize,
) -> Result<M, String> {
    let response = client
        .get(format!("{}/{id}/{suffix}", url(addr)))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not load workspace section".to_owned())?;
    if response.status() != StatusCode::OK || !valid_content_type(&response) {
        return Err(format!(
            "Workspace section is unavailable ({})",
            response.status()
        ));
    }
    let body = bounded_body(response, max).await?;
    M::decode(body.as_slice()).map_err(|_| "Invalid workspace section".to_owned())
}

pub(crate) async fn load_sections(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
) -> Result<WorkspaceSections, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let (foundation, surfaces, rules, campaign, job) = tokio::try_join!(
        get_section::<WorkspaceFoundation>(
            client,
            addr,
            id,
            &token,
            "foundation",
            25_000 + beale_contracts::workspace_logo::BYTE_LEN
        ),
        crate::surface_transport::initial(client, addr, id),
        get_section::<WorkspaceRules>(client, addr, id, &token, "rules", 262_144),
        get_section::<WorkspaceCampaign>(client, addr, id, &token, "campaign", 4_096),
        crate::surface_transport::post::<_, beale_contracts::surfaces::Job>(
            client,
            addr,
            id,
            beale_contracts::surfaces::JOBS_PATH,
            beale_contracts::surfaces::JobCommand {
                action: "latest".into(),
                ..Default::default()
            }
        ),
    )?;
    if foundation.revision == 0 || surfaces.revision == 0 || rules.revision == 0 {
        return Err("Invalid workspace section revisions".to_owned());
    }
    let details = WorkspaceDetails {
        summary: foundation.summary,
        guidance: foundation.guidance,
        surfaces: surfaces.surfaces,
        rules: rules.rules,
    };
    let details = decode_details(id, &details.encode_to_vec())?;
    Ok(WorkspaceSections {
        details,
        foundation_revision: foundation.revision,
        surfaces_revision: surfaces.revision,
        surface_revisions: surfaces.revisions,
        surface_cursor: surfaces.cursor,
        surface_total: surfaces.total,
        surface_job: (!job.job_id.is_empty()).then_some(job),
        rules_revision: rules.revision,
        campaign,
    })
}

async fn put_section<Q: Message, R: Message + Default>(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
    suffix: &str,
    request: Q,
    max: usize,
) -> Result<R, String> {
    let token = crate::provider_auth::authenticated_token(client, addr).await?;
    let response = client
        .put(format!("{}/{id}/{suffix}", url(addr)))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(request.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Could not save workspace section".to_owned())?;
    match response.status() {
        StatusCode::OK if valid_content_type(&response) => {}
        StatusCode::CONFLICT => {
            return Err(WORKSPACE_CONFLICT_MESSAGE.to_owned());
        }
        StatusCode::BAD_REQUEST => {
            return Err("The app-server rejected these workspace changes.".to_owned());
        }
        status => return Err(format!("Could not save workspace section ({status})")),
    }
    let body = bounded_body(response, max).await?;
    R::decode(body.as_slice()).map_err(|_| "Invalid saved workspace response".to_owned())
}

pub(crate) async fn save_foundation(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
    request: UpdateWorkspaceFoundationRequest,
) -> Result<WorkspaceFoundation, String> {
    let saved: WorkspaceFoundation = put_section(
        client,
        addr,
        id,
        "foundation",
        request,
        25_000 + beale_contracts::workspace_logo::BYTE_LEN,
    )
    .await?;
    if saved.revision == 0
        || !saved
            .summary
            .as_ref()
            .is_some_and(|summary| valid_summary(summary) && summary.id == id.to_string())
    {
        return Err("Invalid saved workspace response".to_owned());
    }
    Ok(saved)
}

pub(crate) async fn save_rules(
    client: &Client,
    addr: SocketAddr,
    id: uuid::Uuid,
    request: UpdateWorkspaceRulesRequest,
) -> Result<WorkspaceRules, String> {
    let saved: WorkspaceRules = put_section(client, addr, id, "rules", request, 262_144).await?;
    if saved.revision == 0 || saved.rules.len() > 128 {
        return Err("Invalid saved workspace response".to_owned());
    }
    Ok(saved)
}

fn decode_details(id: uuid::Uuid, body: &[u8]) -> Result<WorkspaceDetails, String> {
    let details =
        WorkspaceDetails::decode(body).map_err(|_| "Invalid workspace details".to_owned())?;
    let valid = details
        .summary
        .as_ref()
        .is_some_and(|summary| valid_summary(summary) && summary.id == id.to_string())
        && details.guidance.len() <= 20_001
        && details.surfaces.len() <= beale_contracts::MAX_WORKSPACE_SURFACES
        && details.rules.len() <= 128
        && details.surfaces.iter().all(|surface| {
            surface.definition.as_ref().is_some_and(|definition| {
                matches!(
                    SurfaceScope::try_from(definition.scope),
                    Ok(SurfaceScope::InScope | SurfaceScope::OutOfScope)
                ) && matches!(
                    SurfaceScopeState::try_from(definition.scope_state),
                    Ok(SurfaceScopeState::Unknown
                        | SurfaceScopeState::Candidate
                        | SurfaceScopeState::Approved)
                ) && definition.locator.as_ref().is_some_and(|locator| {
                    !locator.value.trim().is_empty() && locator.value.len() <= 2_048
                }) && definition.out_of_scope_reason.len() <= 2_000
            })
        });
    if !valid {
        return Err("Invalid workspace details".to_owned());
    }
    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_creation::{
        Surface, SurfaceCreator as DraftSurfaceCreator, SurfaceKind as DraftSurfaceKind,
        SurfaceScope as DraftSurfaceScope,
    };
    use rune::TextEdit;

    #[test]
    fn creation_sends_workspace_mode_and_rejects_unknown_summary_modes() {
        use beale_contracts::workspace_mode::WorkspaceMode;
        let mut draft = WorkspaceDraft::default();
        draft.name = TextEdit::new("Example study");
        draft.directory =
            TextEdit::new(std::env::temp_dir().join("example-study").to_string_lossy());
        draft.rules = vec!["Use the supplied example corpus.".into()];
        for mode in WorkspaceMode::ALL {
            draft.mode = mode;
            assert_eq!(request_from_draft(&draft).unwrap().mode, mode as i32);
        }
        let mut summary = WorkspaceSummary {
            id: "00000000-0000-4000-8000-000000000003".into(),
            name: "Example study".into(),
            directory: draft.directory.text.clone(),
            mode: WorkspaceMode::Ciphers as i32,
            ..Default::default()
        };
        assert!(valid_summary(&summary));
        summary.mode = 999;
        assert!(!valid_summary(&summary));
        draft.import_source = crate::workspace_creation::ImportSource::ResearchKit;
        assert!(request_from_draft(&draft).is_err());
    }

    #[test]
    fn creation_response_budget_accepts_a_full_logo_and_maximum_identity_text() {
        let base = std::env::temp_dir().to_string_lossy().into_owned();
        let directory = format!("{}{}", base, "a".repeat(4_096 - base.len()));
        let summary = WorkspaceSummary {
            mode: 0,
            id: "00000000-0000-4000-8000-000000000003".to_owned(),
            name: "\u{10348}".repeat(200),
            directory,
            logo_rgba: vec![100; beale_contracts::workspace_logo::BYTE_LEN],
        };
        assert!(valid_summary(&summary));
        let body = summary.encode_to_vec();
        assert!(body.len() > 4_096);
        assert!(body.len() <= MAX_CREATE_BYTES);
        assert_eq!(WorkspaceSummary::decode(body.as_slice()).unwrap(), summary);
    }

    #[test]
    fn list_accepts_complete_logos_and_rejects_malformed_thumbnails() {
        let mut reply = ListWorkspacesResponse {
            workspaces: vec![WorkspaceSummary {
                mode: 0,
                id: "00000000-0000-4000-8000-000000000003".to_owned(),
                name: "Example Workspace".to_owned(),
                directory: std::env::temp_dir().to_string_lossy().into_owned(),
                logo_rgba: vec![100; beale_contracts::workspace_logo::BYTE_LEN],
            }],
        };
        assert_eq!(
            decode_list(&reply.encode_to_vec()).unwrap(),
            reply.workspaces
        );
        reply.workspaces[0].logo_rgba.pop();
        assert!(decode_list(&reply.encode_to_vec()).is_err());
    }

    #[test]
    fn draft_maps_scope_and_kind_to_contract_without_local_metadata() {
        let mut draft = WorkspaceDraft::default();
        draft.name = TextEdit::new("  Example Workspace  ");
        draft.directory = TextEdit::new(
            std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy(),
        );
        draft.guidance = TextEdit::new("Use only example.test.");
        draft.surfaces = vec![
            Surface {
                kind: DraftSurfaceKind::Domain,
                scope: DraftSurfaceScope::InScope,
                value: "example.test".to_owned(),
                created_by: DraftSurfaceCreator::User,
                out_of_scope_reason: None,
                id: String::new(),
                definition: Some(beale_contracts::v1::SurfaceDefinition {
                    research_question: None,
                    type_id: "domain".to_owned(),
                    locator: Some(beale_contracts::v1::SurfaceLocator {
                        kind: "domain".to_owned(),
                        value: "example.test".to_owned(),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    ..Default::default()
                }),
                relationships: Vec::new(),
            },
            Surface {
                kind: DraftSurfaceKind::Documentation,
                scope: DraftSurfaceScope::OutOfScope,
                value: "excluded.example.test".to_owned(),
                created_by: DraftSurfaceCreator::User,
                out_of_scope_reason: Some("Set at workspace creation".to_owned()),
                id: String::new(),
                definition: Some(beale_contracts::v1::SurfaceDefinition {
                    research_question: None,
                    type_id: "documentation".to_owned(),
                    locator: Some(beale_contracts::v1::SurfaceLocator {
                        kind: "freeform".to_owned(),
                        value: "excluded.example.test".to_owned(),
                    }),
                    scope: SurfaceScope::OutOfScope as i32,
                    out_of_scope_reason: "Set at workspace creation".to_owned(),
                    ..Default::default()
                }),
                relationships: Vec::new(),
            },
        ];
        draft.rules.push("Keep within scope.".to_owned());
        let request = request_from_draft(&draft).unwrap();
        assert_eq!(request.name, "Example Workspace");
        assert_eq!(
            request.surfaces[0].definition.as_ref().unwrap().type_id,
            "domain"
        );
        assert_eq!(
            request.surfaces[0].definition.as_ref().unwrap().scope,
            SurfaceScope::InScope as i32
        );
        assert_eq!(
            request.surfaces[1].definition.as_ref().unwrap().type_id,
            "documentation"
        );
        assert_eq!(
            request.surfaces[1].definition.as_ref().unwrap().scope,
            SurfaceScope::OutOfScope as i32
        );
        assert_eq!(request.rules, ["Keep within scope."]);
        assert_eq!(
            CreateWorkspaceRequest::decode(request.encode_to_vec().as_slice())
                .unwrap()
                .surfaces,
            request.surfaces
        );
    }

    #[test]
    fn hackerone_draft_carries_policy_snapshot_to_creation_request() {
        let mut draft = WorkspaceDraft::default();
        draft.import_source = crate::workspace_creation::ImportSource::ResearchKit;
        let policy = "Synthetic program policy.\n".repeat(3_000);
        draft
            .apply_import(beale_contracts::v1::WorkspaceImportResult {
                name: "Example Program".to_owned(),
                guidance: "Read references/hackerone-policy.md.".to_owned(),
                surfaces: Vec::new(),
                rules: vec!["Stay within authorized scope.".to_owned()],
                research_kit_id: "hackerone".to_owned(),
                source_identifier: "example-program".to_owned(),
                source_policy: policy.clone(),
                logo_rgba: vec![42; beale_contracts::workspace_logo::BYTE_LEN],
            })
            .unwrap();
        draft.directory = TextEdit::new(
            std::env::temp_dir()
                .join("example-kit-workspace")
                .to_string_lossy(),
        );
        let request = request_from_draft(&draft).unwrap();
        assert_eq!(request.research_kit_id, "hackerone");
        assert_eq!(request.source_identifier, "example-program");
        assert_eq!(request.source_policy, policy);
        assert_eq!(
            request.logo_rgba,
            vec![42; beale_contracts::workspace_logo::BYTE_LEN]
        );
        assert!(request.guidance.len() < 20_000);
        let decoded = CreateWorkspaceRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.source_policy, policy);
        assert_eq!(decoded.logo_rgba, request.logo_rgba);
    }

    #[test]
    fn bugcrowd_draft_carries_kit_identity_to_creation_request() {
        let mut draft = WorkspaceDraft::default();
        draft.import_source = crate::workspace_creation::ImportSource::ResearchKit;
        draft.research_kit = crate::workspace_creation::ResearchKit::Bugcrowd;
        draft
            .apply_import(beale_contracts::v1::WorkspaceImportResult {
                name: "Example Program".to_owned(),
                guidance: "Read references/bugcrowd-policy.md.".to_owned(),
                rules: vec!["Stay within authorized scope.".to_owned()],
                research_kit_id: "bugcrowd".to_owned(),
                source_identifier: "example-program".to_owned(),
                source_policy: "Synthetic brief.".to_owned(),
                ..Default::default()
            })
            .unwrap();
        draft.directory = TextEdit::new(
            std::env::temp_dir()
                .join("example-bugcrowd-workspace")
                .to_string_lossy(),
        );
        let request = request_from_draft(&draft).unwrap();
        assert_eq!(request.research_kit_id, "bugcrowd");
        assert_eq!(request.source_identifier, "example-program");
        assert_eq!(request.source_policy, "Synthetic brief.");
    }

    #[test]
    fn accepts_rule_only_workspace_and_rejects_invalid_host_summaries() {
        let mut draft = WorkspaceDraft::default();
        draft.name = TextEdit::new("Example Workspace");
        draft.directory = TextEdit::new(std::env::temp_dir().to_string_lossy());
        assert!(request_from_draft(&draft).is_err());
        draft.rules.push("Use only authorized systems.".to_owned());
        assert!(request_from_draft(&draft).unwrap().surfaces.is_empty());
        let invalid = ListWorkspacesResponse {
            workspaces: vec![WorkspaceSummary {
                mode: 0,
                logo_rgba: Vec::new(),
                id: "not-a-uuid".to_owned(),
                name: "Example Workspace".to_owned(),
                directory: std::env::temp_dir().to_string_lossy().into_owned(),
            }],
        };
        assert!(decode_list(&invalid.encode_to_vec()).is_err());
    }

    #[test]
    fn detail_response_must_match_selected_workspace_and_known_surface_types() {
        let id = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000003").unwrap();
        let mut details = WorkspaceDetails {
            summary: Some(WorkspaceSummary {
                mode: 0,
                logo_rgba: Vec::new(),
                id: id.to_string(),
                name: "Example Workspace".to_owned(),
                directory: std::env::temp_dir().to_string_lossy().into_owned(),
            }),
            guidance: "Use only example.test.\n".to_owned(),
            surfaces: vec![beale_contracts::v1::WorkspaceSurface {
                definition: Some(beale_contracts::v1::SurfaceDefinition {
                    research_question: None,
                    type_id: "domain".to_owned(),
                    locator: Some(beale_contracts::v1::SurfaceLocator {
                        kind: "domain".to_owned(),
                        value: "example.test".to_owned(),
                    }),
                    scope: SurfaceScope::InScope as i32,
                    ..Default::default()
                }),
                ..Default::default()
            }],
            rules: vec!["Stay within scope.".to_owned()],
        };
        assert!(valid_summary(details.summary.as_ref().unwrap()));
        let decoded = decode_details(id, &details.encode_to_vec());
        assert!(decoded.is_ok(), "{decoded:?}");
        let sample = details.surfaces[0].clone();
        details.surfaces = (0..beale_contracts::MAX_WORKSPACE_SURFACES)
            .map(|index| beale_contracts::v1::WorkspaceSurface {
                id: format!("S{}", index + 1),
                ..sample.clone()
            })
            .collect();
        assert!(decode_details(id, &details.encode_to_vec()).is_ok());
        details.surfaces.push(sample.clone());
        assert!(decode_details(id, &details.encode_to_vec()).is_err());
        details.surfaces = vec![sample];
        details.surfaces[0].definition.as_mut().unwrap().scope = SurfaceScope::Unspecified as i32;
        assert!(decode_details(id, &details.encode_to_vec()).is_err());
        details.surfaces[0].definition.as_mut().unwrap().scope = SurfaceScope::InScope as i32;
        details.summary.as_mut().unwrap().id = uuid::Uuid::new_v4().to_string();
        assert!(decode_details(id, &details.encode_to_vec()).is_err());
    }
}
