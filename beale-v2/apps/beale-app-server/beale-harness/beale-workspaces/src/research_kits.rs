use super::{
    WorkspaceState,
    http::{authorized, checked_body, response},
    validate_surface_update_with_counter,
};
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use beale_contracts::v1::{
    ListResearchKitsResponse, ResearchKitSummary, SetResearchKitEnabledRequest,
};
pub(super) use beale_research_kit_api::bounded_text;
use beale_research_kit_api::{ResearchKitDefinition, ResearchKitImport};

#[cfg(test)]
const HACKERONE_ID: &str = beale_hackerone_kit::ID;
const KITS: [&ResearchKitDefinition; 2] = [
    &beale_hackerone_kit::DEFINITION,
    &beale_bugcrowd_kit::DEFINITION,
];
#[cfg(test)]
const BUGCROWD_ID: &str = beale_bugcrowd_kit::ID;
#[cfg(test)]
pub(super) const CONFLICTING_SCOPE_REASON: &str = beale_hackerone_kit::CONFLICTING_SCOPE_REASON;

pub(super) fn definition(id: &str) -> Option<&'static ResearchKitDefinition> {
    KITS.into_iter().find(|kit| kit.id == id)
}

pub(super) fn valid_id(id: &str) -> bool {
    definition(id).is_some()
}

pub(super) fn is_conflict_reason(value: &str) -> bool {
    KITS.iter().any(|kit| kit.conflict_reason == value)
}

pub(super) fn valid_identifier(id: &str, value: &str) -> bool {
    canonical_identifier(id, value).is_some()
}

pub(super) fn canonical_identifier(id: &str, value: &str) -> Option<String> {
    (definition(id)?.normalize_identifier)(value).ok()
}

fn summary(kit: &ResearchKitDefinition, enabled: bool) -> ResearchKitSummary {
    ResearchKitSummary {
        id: kit.id.to_owned(),
        name: kit.name.to_owned(),
        description: kit.description.to_owned(),
        enabled,
    }
}

pub(super) async fn fetch(id: &str, identifier: &str) -> Result<ResearchKitImport, String> {
    let kit = definition(id).ok_or_else(|| "Unknown Research Kit.".to_owned())?;
    let imported = match id {
        beale_hackerone_kit::ID => beale_hackerone_kit::fetch(identifier).await?,
        beale_bugcrowd_kit::ID => beale_bugcrowd_kit::fetch(identifier).await?,
        _ => return Err("Unknown Research Kit.".to_owned()),
    };
    validate_import(kit, &imported)?;
    Ok(imported)
}

fn validate_import(
    kit: &ResearchKitDefinition,
    imported: &ResearchKitImport,
) -> Result<(), String> {
    validate_surface_update_with_counter(imported.result.surfaces.clone(), &[], 1)
        .map(|_| ())
        .map_err(|_| kit.invalid_scope_message.to_owned())
}

pub(super) fn enabled(state: &WorkspaceState, id: &str) -> Result<bool, StatusCode> {
    state
        .store
        .db
        .research_kit_enabled(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(super) async fn list(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(response(ListResearchKitsResponse {
        kits: KITS
            .iter()
            .map(|kit| Ok(summary(kit, enabled(&state, kit.id)?)))
            .collect::<Result<Vec<_>, StatusCode>>()?,
    }))
}

pub(super) async fn set_enabled(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let request: SetResearchKitEnabledRequest = checked_body(&headers, &body)?;
    let kit = definition(&request.id).ok_or(StatusCode::NOT_FOUND)?;
    state
        .store
        .db
        .set_research_kit_enabled(&request.id, request.enabled)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(response(summary(kit, request.enabled)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, header},
    };
    use prost::Message;
    use tower::ServiceExt;
    use uuid::Uuid;

    #[test]
    fn kit_registry_preserves_identifiers_and_conflict_guards() {
        for kit in KITS {
            let url = format!("{}example-program", kit.source_base_url);
            assert_eq!(
                canonical_identifier(kit.id, &url).as_deref(),
                Some("example-program")
            );
            assert!(valid_identifier(kit.id, "example-program"));
            assert!(!valid_identifier(
                kit.id,
                "https://other.example.test/program"
            ));
            assert!(is_conflict_reason(kit.conflict_reason));
        }
        assert!(!valid_id("unknown-kit"));
        assert_eq!(canonical_identifier("unknown-kit", "example-program"), None);
        assert!(!is_conflict_reason("An ordinary exclusion."));
    }

    #[test]
    fn host_validates_extension_surfaces_before_model_review() {
        use beale_contracts::v1::{
            SurfaceDefinition, SurfaceLocator, SurfaceScope, SurfaceScopeState,
            WorkspaceImportResult, WorkspaceSurfaceInput,
        };
        for kit in KITS {
            let mut imported = ResearchKitImport {
                result: WorkspaceImportResult {
                    surfaces: vec![WorkspaceSurfaceInput {
                        definition: Some(SurfaceDefinition {
                            type_id: "domain".to_owned(),
                            name: "example.test".to_owned(),
                            locator: Some(SurfaceLocator {
                                kind: "freeform".to_owned(),
                                value: "example.test".to_owned(),
                            }),
                            scope: SurfaceScope::OutOfScope as i32,
                            scope_state: SurfaceScopeState::Candidate as i32,
                            out_of_scope_reason: kit.conflict_reason.to_owned(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                facts: serde_json::Value::Null,
                scope_count: 1,
                logo_url: String::new(),
            };
            assert!(validate_import(kit, &imported).is_ok());
            imported.result.surfaces[0]
                .definition
                .as_mut()
                .unwrap()
                .locator
                .as_mut()
                .unwrap()
                .value = "x".repeat(2_049);
            assert_eq!(
                validate_import(kit, &imported),
                Err(kit.invalid_scope_message.to_owned())
            );
        }
    }
    #[tokio::test]
    async fn kit_is_enabled_by_default_and_toggle_persists() {
        let root = std::env::temp_dir().join(format!("beale-kit-test-{}", Uuid::new_v4()));
        let token = "ab".repeat(32);
        let store = crate::WorkspaceStore::at(root.clone()).unwrap();
        let app = crate::router(token.clone(), store.clone());
        let get = || {
            Request::builder()
                .uri(beale_contracts::RESEARCH_KITS_PATH)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        let reply = app.clone().oneshot(get()).await.unwrap();
        let bytes = axum::body::to_bytes(reply.into_body(), 8_192)
            .await
            .unwrap();
        let kits = ListResearchKitsResponse::decode(bytes).unwrap().kits;
        assert_eq!(kits.len(), 2);
        assert_eq!(kits[0].id, HACKERONE_ID);
        assert_eq!(kits[1].id, BUGCROWD_ID);
        assert!(kits.iter().all(|kit| kit.enabled));
        let request = Request::builder()
            .method("POST")
            .uri(beale_contracts::RESEARCH_KIT_SET_ENABLED_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(
                SetResearchKitEnabledRequest {
                    id: HACKERONE_ID.to_owned(),
                    enabled: false,
                }
                .encode_to_vec(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        assert!(!store.db.research_kit_enabled(HACKERONE_ID).unwrap());
        let reply = app.clone().oneshot(get()).await.unwrap();
        let bytes = axum::body::to_bytes(reply.into_body(), 8_192)
            .await
            .unwrap();
        let kits = ListResearchKitsResponse::decode(bytes).unwrap().kits;
        assert!(!kits[0].enabled);
        assert!(kits[1].enabled);
        let request = Request::builder()
            .method("POST")
            .uri(beale_contracts::RESEARCH_KIT_SET_ENABLED_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, beale_contracts::PROTOBUF_CONTENT_TYPE)
            .body(Body::from(
                SetResearchKitEnabledRequest {
                    id: BUGCROWD_ID.to_owned(),
                    enabled: false,
                }
                .encode_to_vec(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        assert!(!store.db.research_kit_enabled(BUGCROWD_ID).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }
}
