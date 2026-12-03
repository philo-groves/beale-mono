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
    ListResearchKitsResponse, ResearchKitSummary, SetResearchKitEnabledRequest, SurfaceDefinition,
    SurfaceLocator, SurfaceScope, SurfaceScopeState, WorkspaceImportResult, WorkspaceSurfaceInput,
};
use beale_contracts::workspace_logo::SIDE;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::io::Cursor;
use std::{collections::HashMap, future::Future, time::Duration};

pub(super) const HACKERONE_ID: &str = "hackerone";
pub(super) const BUGCROWD_ID: &str = "bugcrowd";
const DESCRIPTION: &str =
    "Import a public HackerOne program's policy and complete structured scope for review.";
pub(super) const CONFLICTING_SCOPE_REASON: &str = "HackerOne has conflicting scope records for this asset. Verify current authorization before testing.";
pub(super) fn is_conflict_reason(value: &str) -> bool {
    value == CONFLICTING_SCOPE_REASON || value == super::bugcrowd::CONFLICT_REASON
}
const SCOPE_QUERY: &str = r#"query BealeScope($handle: String!, $after: String) {
  team(handle: $handle) {
    handle name policy submission_state profile_picture(size: large)
    structured_scopes(first: 100, after: $after) {
      total_count
      pageInfo { endCursor hasNextPage }
      nodes {
        asset_type asset_identifier instruction eligible_for_bounty
        eligible_for_submission max_severity url
      }
    }
  }
}"#;

pub(super) fn valid_id(id: &str) -> bool {
    matches!(id, HACKERONE_ID | BUGCROWD_ID)
}

pub(super) fn valid_identifier(id: &str, value: &str) -> bool {
    match id {
        HACKERONE_ID => normalize_identifier(value).is_ok(),
        BUGCROWD_ID => super::bugcrowd::normalize_identifier(value).is_ok(),
        _ => false,
    }
}

pub(super) fn canonical_identifier(id: &str, value: &str) -> Option<String> {
    match id {
        HACKERONE_ID => normalize_identifier(value).ok(),
        BUGCROWD_ID => super::bugcrowd::normalize_identifier(value).ok(),
        _ => None,
    }
}

pub(super) fn enabled(state: &WorkspaceState, id: &str) -> Result<bool, StatusCode> {
    state
        .store
        .db
        .research_kit_enabled(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn summary(id: &str, enabled: bool) -> ResearchKitSummary {
    ResearchKitSummary {
        id: id.to_owned(),
        name: if id == HACKERONE_ID {
            "HackerOne"
        } else {
            "Bugcrowd"
        }
        .to_owned(),
        description: if id == HACKERONE_ID {
            DESCRIPTION
        } else {
            "Import a public Bugcrowd engagement's published brief and grouped scope for review."
        }
        .to_owned(),
        enabled,
    }
}

pub(super) async fn list(
    State(state): State<WorkspaceState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(response(ListResearchKitsResponse {
        kits: [HACKERONE_ID, BUGCROWD_ID]
            .into_iter()
            .map(|id| Ok(summary(id, enabled(&state, id)?)))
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
    if !valid_id(&request.id) {
        return Err(StatusCode::NOT_FOUND);
    }
    state
        .store
        .db
        .set_research_kit_enabled(&request.id, request.enabled)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(response(summary(&request.id, request.enabled)))
}

pub(super) fn normalize_identifier(value: &str) -> Result<String, String> {
    let value = value.trim();
    let value = value
        .strip_prefix("https://hackerone.com/")
        .or_else(|| value.strip_prefix("https://www.hackerone.com/"))
        .unwrap_or(value)
        .trim_start_matches('@');
    let handle = value.split(['/', '?', '#']).next().unwrap_or("");
    if handle.is_empty()
        || handle.len() > 100
        || !handle
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("Enter a valid HackerOne program identifier.".to_owned());
    }
    Ok(handle.to_owned())
}

pub(super) struct ResearchKitImport {
    pub(super) result: WorkspaceImportResult,
    pub(super) facts: Value,
    pub(super) scope_count: usize,
    pub(super) logo_url: String,
}

pub(super) fn bounded_text(value: &str, max_bytes: usize) -> String {
    let end = value
        .char_indices()
        .map(|(index, character)| index + character.len_utf8())
        .take_while(|end| *end <= max_bytes)
        .last()
        .unwrap_or(0);
    value[..end].to_owned()
}

pub(super) fn clean_public_text(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) async fn fetch(identifier: &str) -> Result<ResearchKitImport, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize HackerOne lookup.".to_owned())?;
    let client_for_logo = client.clone();
    let mut imported = fetch_with(identifier, move |handle, after| {
        let client = client.clone();
        async move {
            let body =
                json!({"query": SCOPE_QUERY, "variables": {"handle": handle, "after": after}});
            let reply = client
                .post("https://hackerone.com/graphql")
                .header("accept", "application/json")
                .header("user-agent", "Beale research kit")
                .json(&body)
                .send()
                .await
                .map_err(|_| "Could not reach HackerOne's public program page.".to_owned())?;
            if !reply.status().is_success() {
                return Err(format!(
                    "HackerOne lookup failed with HTTP {}.",
                    reply.status().as_u16()
                ));
            }
            let bytes = reply
                .bytes()
                .await
                .map_err(|_| "Could not read HackerOne scope.".to_owned())?;
            if bytes.len() > 2_000_000 {
                return Err("HackerOne scope response is too large.".to_owned());
            }
            serde_json::from_slice(&bytes)
                .map_err(|_| "HackerOne returned an invalid scope response.".to_owned())
        }
    })
    .await?;
    if let Some(url) = allowed_logo_url(&imported.logo_url) {
        imported.result.logo_rgba = download_logo(&client_for_logo, url)
            .await
            .unwrap_or_default();
    }
    Ok(imported)
}

fn allowed_logo_url(value: &str) -> Option<reqwest::Url> {
    let url = if value.starts_with('/') && !value.starts_with("//") {
        reqwest::Url::parse("https://hackerone.com")
            .ok()?
            .join(value)
            .ok()?
    } else {
        reqwest::Url::parse(value).ok()?
    };
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("hackerone.com" | "profile-photos.hackerone-user-content.com")
        ))
    .then_some(url)
}

pub(super) async fn download_logo(
    client: &reqwest::Client,
    url: reqwest::Url,
) -> Result<Vec<u8>, ()> {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    let reply = client.get(url).send().await.map_err(|_| ())?;
    if !reply.status().is_success()
        || reply
            .content_length()
            .is_some_and(|len| len > MAX_BYTES as u64)
    {
        return Err(());
    }
    let mut bytes = Vec::new();
    let mut stream = reply.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ())?;
        if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
            return Err(());
        }
        bytes.extend_from_slice(&chunk);
    }
    decode_logo(&bytes)
}

fn decode_logo(bytes: &[u8]) -> Result<Vec<u8>, ()> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ())?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return Err(());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| ())?;
    let thumbnail = image.thumbnail(SIDE, SIDE).to_rgba8();
    let mut square = image::RgbaImage::new(SIDE, SIDE);
    image::imageops::overlay(
        &mut square,
        &thumbnail,
        i64::from((SIDE - thumbnail.width()) / 2),
        i64::from((SIDE - thumbnail.height()) / 2),
    );
    Ok(square.into_raw())
}

async fn fetch_with<F, Fut>(identifier: &str, mut page: F) -> Result<ResearchKitImport, String>
where
    F: FnMut(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    let handle = normalize_identifier(identifier)?;
    let mut after: Option<String> = None;
    let mut nodes = Vec::<Value>::new();
    let mut name = String::new();
    let mut policy = String::new();
    let mut submission_state = String::new();
    let mut logo_url = String::new();
    let mut expected = None;
    for _ in 0..16 {
        let data = page(handle.clone(), after.clone()).await?;
        if data
            .get("errors")
            .and_then(Value::as_array)
            .is_some_and(|errors| !errors.is_empty())
        {
            return Err("HackerOne could not return this public program scope.".to_owned());
        }
        let team = data
            .pointer("/data/team")
            .filter(|team| team.is_object())
            .ok_or_else(|| "HackerOne program was not found or is not public.".to_owned())?;
        if team.get("handle").and_then(Value::as_str) != Some(handle.as_str()) {
            return Err("HackerOne returned a different program.".to_owned());
        }
        let page_name = team.get("name").and_then(Value::as_str).unwrap_or("");
        if page_name.trim().is_empty()
            || page_name.len() > 200
            || page_name.chars().any(char::is_control)
        {
            return Err("HackerOne returned an invalid program name.".to_owned());
        }
        if name.is_empty() {
            name = page_name.to_owned();
        } else if name != page_name {
            return Err("HackerOne program changed during import. Retry.".to_owned());
        }
        let page_policy =
            clean_public_text(team.get("policy").and_then(Value::as_str).unwrap_or(""));
        if page_policy.len() > 256_000 {
            return Err(
                "HackerOne policy exceeds the import snapshot limit; no draft was imported."
                    .to_owned(),
            );
        }
        let page_submission_state = clean_public_text(
            team.get("submission_state")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let page_logo_url = team
            .get("profile_picture")
            .and_then(Value::as_str)
            .unwrap_or("");
        if page_submission_state.len() > 100 {
            return Err("HackerOne returned an invalid submission state.".to_owned());
        }
        if expected.is_some()
            && (policy != page_policy || submission_state != page_submission_state)
        {
            return Err("HackerOne program policy changed during import. Retry.".to_owned());
        }
        policy = page_policy;
        submission_state = page_submission_state;
        if expected.is_none()
            && page_logo_url.len() <= 2_000
            && !page_logo_url.chars().any(char::is_control)
        {
            logo_url = page_logo_url.to_owned();
        }
        let scopes = team
            .get("structured_scopes")
            .ok_or_else(|| "HackerOne returned no structured scope.".to_owned())?;
        let count = usize::try_from(
            scopes
                .get("total_count")
                .and_then(Value::as_u64)
                .ok_or_else(|| "HackerOne did not provide a scope count.".to_owned())?,
        )
        .map_err(|_| "HackerOne scope count is too large.".to_owned())?;
        if count > 256 {
            return Err(
                "This program has more than 256 scope entries; import it manually to avoid loss."
                    .to_owned(),
            );
        }
        if expected.is_some_and(|previous| previous != count) {
            return Err("HackerOne scope changed during import. Retry.".to_owned());
        }
        expected = Some(count);
        let page = scopes
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| "HackerOne returned an incomplete scope page.".to_owned())?;
        nodes.extend(page.iter().cloned());
        let page_info = scopes
            .get("pageInfo")
            .ok_or_else(|| "HackerOne omitted scope pagination.".to_owned())?;
        if page_info.get("hasNextPage").and_then(Value::as_bool) != Some(true) {
            break;
        }
        let cursor = page_info
            .get("endCursor")
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(|| "HackerOne omitted the next scope page.".to_owned())?;
        if after.as_deref() == Some(cursor) {
            return Err("HackerOne repeated a scope page.".to_owned());
        }
        after = Some(cursor.to_owned());
    }
    if nodes.len() != expected.unwrap_or_default() {
        return Err("HackerOne scope was incomplete; no draft was imported.".to_owned());
    }
    let source = format!("https://hackerone.com/{handle}");
    let mut seen = HashMap::new();
    let mut surfaces = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let identifier = node
            .get("asset_identifier")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let asset_type = node
            .get("asset_type")
            .and_then(Value::as_str)
            .unwrap_or("OTHER");
        if identifier.is_empty()
            || identifier.len() > 2_000
            || identifier.chars().any(char::is_control)
        {
            return Err(
                "HackerOne scope contained an empty or invalid asset identifier; no draft was imported."
                    .to_owned(),
            );
        }
        let eligible = node.get("eligible_for_submission").and_then(Value::as_bool) != Some(false);
        let type_id = if asset_type.contains("SOURCE") {
            "repository"
        } else if asset_type.contains("BINARY") || asset_type.contains("EXECUTABLE") {
            "binary"
        } else if asset_type.contains("DOMAIN")
            || asset_type.contains("URL")
            || identifier.contains('*')
        {
            "domain"
        } else {
            "other"
        };
        let description = clean_public_text(
            node.get("instruction")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        if description.len() > 10_000 {
            return Err(
                "HackerOne scope instruction exceeds the workspace limit; no draft was imported."
                    .to_owned(),
            );
        }
        let key = (type_id.to_owned(), identifier.to_lowercase());
        if let Some(&(first, surface_index)) = seen.get(&key) {
            if !same_scope_asset(&nodes[first], node, &handle) {
                reconcile_conflicting_scope(
                    &mut surfaces[surface_index],
                    &nodes[first],
                    node,
                    &handle,
                    &description,
                )?;
            }
            continue;
        }
        seen.insert(key, (index, surfaces.len()));
        surfaces.push(WorkspaceSurfaceInput {
            id: String::new(),
            definition: Some(SurfaceDefinition {
                target_snapshots: vec![],
                research_question: None,
                type_id: type_id.to_owned(),
                name: bounded_text(identifier, 200),
                locator: Some(SurfaceLocator {
                    kind: "freeform".to_owned(),
                    value: identifier.to_owned(),
                }),
                scope: if eligible {
                    SurfaceScope::InScope
                } else {
                    SurfaceScope::OutOfScope
                } as i32,
                scope_state: SurfaceScopeState::Candidate as i32,
                description,
                out_of_scope_reason: if eligible {
                    String::new()
                } else {
                    "Listed as ineligible for submission by HackerOne.".to_owned()
                },
                evidence_refs: vec![beale_contracts::v1::SurfaceEvidence {
                    kind: "url".to_owned(),
                    reference: source.clone(),
                    note: "Public HackerOne program scope".to_owned(),
                }],
            }),
            relationships: Vec::new(),
        });
    }
    let rules = vec![
        format!("Verify the current scope and policy at {source} before testing."),
        "Test only assets explicitly authorized by the current program scope.".to_owned(),
        "Follow the program's reporting and disclosure requirements.".to_owned(),
    ];
    let guidance = format!(
        "# HackerOne program: {name}\n\nSource: {source}\nSubmission state: {submission_state}\n\nReview the full imported policy snapshot at references/hackerone-policy.md and verify current terms on HackerOne before testing."
    );
    let scope_count = nodes.len();
    let facts = json!({"handle":handle,"name":name,"source_url":source,"policy":policy,
        "submission_state":submission_state,"scope_count":nodes.len(),"structured_scopes":nodes});
    validate_surface_update_with_counter(surfaces.clone(), &[], 1).map_err(|_| {
        "HackerOne scope contained invalid or conflicting assets; no draft was imported.".to_owned()
    })?;
    Ok(ResearchKitImport {
        scope_count,
        result: WorkspaceImportResult {
            name,
            guidance,
            surfaces,
            rules,
            research_kit_id: HACKERONE_ID.to_owned(),
            source_identifier: handle,
            source_policy: policy,
            logo_rgba: Vec::new(),
        },
        facts,
        logo_url,
    })
}

fn same_scope_asset(first: &Value, second: &Value, handle: &str) -> bool {
    let same_fields = [
        "asset_type",
        "asset_identifier",
        "instruction",
        "eligible_for_bounty",
        "eligible_for_submission",
        "max_severity",
    ]
    .into_iter()
    .all(|field| first.get(field) == second.get(field));
    let first_url = first.get("url").and_then(Value::as_str);
    let second_url = second.get("url").and_then(Value::as_str);
    same_fields
        && (first_url == second_url
            || first_url.is_some_and(|url| scope_record_url(url, handle))
                && second_url.is_some_and(|url| scope_record_url(url, handle)))
}

fn reconcile_conflicting_scope(
    surface: &mut WorkspaceSurfaceInput,
    first: &Value,
    second: &Value,
    handle: &str,
    description: &str,
) -> Result<(), String> {
    let conflict = || {
        "HackerOne scope contained conflicting entries for one asset; no draft was imported."
            .to_owned()
    };
    let first_url = first
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(conflict)?;
    let second_url = second
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(conflict)?;
    if first_url == second_url
        || !scope_record_url(first_url, handle)
        || !scope_record_url(second_url, handle)
        || first_url.len() > 2_048
        || second_url.len() > 2_048
    {
        return Err(conflict());
    }
    let definition = surface.definition.as_mut().ok_or_else(conflict)?;
    definition.scope = SurfaceScope::OutOfScope as i32;
    definition.out_of_scope_reason = CONFLICTING_SCOPE_REASON.to_owned();
    for url in [first_url, second_url] {
        if !definition
            .evidence_refs
            .iter()
            .any(|evidence| evidence.reference == url)
        {
            if definition.evidence_refs.len() == 16 {
                return Err(
                    "HackerOne has too many conflicting records for one asset; import it manually."
                        .to_owned(),
                );
            }
            definition
                .evidence_refs
                .push(beale_contracts::v1::SurfaceEvidence {
                    kind: "url".to_owned(),
                    reference: url.to_owned(),
                    note: "Conflicting public HackerOne scope record".to_owned(),
                });
        }
    }
    if !description.is_empty() && description != definition.description {
        let addition = format!(
            "\n\nAdditional HackerOne scope instruction (verify against the linked record):\n{description}"
        );
        if definition.description.len() + addition.len() <= 10_000 {
            definition.description.push_str(&addition);
        }
    }
    Ok(())
}

fn scope_record_url(value: &str, handle: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    let Some(segments) = url.path_segments() else {
        return false;
    };
    let segments = segments.collect::<Vec<_>>();
    url.scheme() == "https"
        && url.host_str() == Some("hackerone.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(segments.as_slice(), [program, "scopes", id, "edit"]
            if *program == handle && id.parse::<u64>().is_ok())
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
    fn program_logo_url_is_limited_to_hackerone_hosts() {
        assert_eq!(
            allowed_logo_url("/assets/example-logo.png")
                .unwrap()
                .as_str(),
            "https://hackerone.com/assets/example-logo.png"
        );
        assert!(
            allowed_logo_url("https://profile-photos.hackerone-user-content.com/variants/example")
                .is_some()
        );
        assert!(allowed_logo_url("https://example.test/logo.png").is_none());
        assert!(allowed_logo_url("http://hackerone.com/logo.png").is_none());
        assert!(allowed_logo_url("//example.test/logo.png").is_none());
        assert!(allowed_logo_url("https://hackerone.com.evil.example.test/logo.png").is_none());
    }

    #[test]
    fn program_logo_is_normalized_to_workspace_thumbnail() {
        let source = image::RgbaImage::from_pixel(128, 64, image::Rgba([20, 100, 200, 255]));
        let mut encoded = Cursor::new(Vec::new());
        source
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let logo = decode_logo(encoded.get_ref()).unwrap();
        assert_eq!(logo.len(), beale_contracts::workspace_logo::BYTE_LEN);
        assert_eq!(&logo[..4], &[0, 0, 0, 0]);
        assert_eq!(&logo[32 * 64 * 4..32 * 64 * 4 + 4], &[20, 100, 200, 255]);
        assert!(decode_logo(b"not an image").is_err());
    }
    #[test]
    fn identifier_accepts_only_a_program_handle_or_hackerone_url() {
        assert_eq!(
            normalize_identifier("example-program").unwrap(),
            "example-program"
        );
        assert_eq!(
            normalize_identifier("https://hackerone.com/example-program/").unwrap(),
            "example-program"
        );
        assert!(normalize_identifier("https://other.example.test/example").is_err());
        assert!(normalize_identifier("../example").is_err());
    }

    #[tokio::test]
    async fn fetches_every_scope_page_and_keeps_exclusions() {
        let result = fetch_with("example", |_handle, after| async move {
            let nodes: Vec<Value> = if after.is_some() {
                vec![json!({"asset_type":"DOMAIN","asset_identifier":"excluded.example.test",
                    "instruction":"Excluded test host.","eligible_for_submission":false})]
            } else {
                (0..100).map(|index| json!({"asset_type":"DOMAIN",
                    "asset_identifier":format!("asset-{index:03}.example.test"),
                    "eligible_for_submission":true})).collect()
            };
            Ok(json!({"data":{"team":{"handle":"example","name":"Example Program",
                "profile_picture":"https://profile-photos.hackerone-user-content.com/variants/example",
                "policy":"Stay in scope.","submission_state":"open",
                "structured_scopes":{"total_count":101,"nodes":nodes,
                    "pageInfo":{"hasNextPage":after.is_none(),"endCursor":if after.is_none() { "next" } else { "" }}}}}}))
        }).await.unwrap();
        assert_eq!(result.scope_count, 101);
        assert_eq!(result.result.surfaces.len(), 101);
        assert_eq!(
            result.result.surfaces[100]
                .definition
                .as_ref()
                .unwrap()
                .scope,
            SurfaceScope::OutOfScope as i32
        );
        assert_eq!(result.facts["scope_count"], 101);
        assert_eq!(
            result.logo_url,
            "https://profile-photos.hackerone-user-content.com/variants/example"
        );
    }

    #[tokio::test]
    async fn repeated_scope_rows_with_distinct_record_urls_share_one_asset() {
        let result = fetch_with("example", |_handle, _after| async {
            let mut nodes = (0..50)
                .map(|index| {
                    json!({"asset_type":"DOMAIN","asset_identifier":"example.test",
                        "instruction":"Synthetic scope.","eligible_for_bounty":true,
                        "eligible_for_submission":true,"max_severity":"critical",
                        "url":format!("https://hackerone.com/example/scopes/{index}/edit")})
                })
                .collect::<Vec<_>>();
            nodes.push(
                json!({"asset_type":"DOMAIN","asset_identifier":"excluded.example.test",
                "instruction":"Excluded synthetic host.","eligible_for_submission":false,
                "url":"https://hackerone.com/example/scopes/99/edit"}),
            );
            Ok(
                json!({"data":{"team":{"handle":"example","name":"Example Program",
                "policy":"Synthetic policy.","submission_state":"open",
                "structured_scopes":{"total_count":nodes.len(),"nodes":nodes,
                    "pageInfo":{"hasNextPage":false,"endCursor":""}}}}}),
            )
        })
        .await
        .unwrap();
        assert_eq!(result.scope_count, 51);
        assert_eq!(result.result.surfaces.len(), 2);
        assert_eq!(result.facts["scope_count"], 51);
        assert_eq!(
            result.facts["structured_scopes"].as_array().unwrap().len(),
            51
        );
        assert_eq!(
            result.result.surfaces[1].definition.as_ref().unwrap().scope,
            SurfaceScope::OutOfScope as i32
        );
    }

    #[tokio::test]
    async fn conflicting_scope_records_remain_one_out_of_scope_candidate() {
        let result = fetch_with("example", |_handle, _after| async {
            Ok(json!({"data":{"team":{"handle":"example","name":"Example Program",
                "policy":"Synthetic policy.","submission_state":"open",
                "structured_scopes":{"total_count":2,"nodes":[
                    {"asset_type":"DOMAIN","asset_identifier":"example.test",
                        "instruction":"Eligible record instruction.","eligible_for_submission":true,
                        "url":"https://hackerone.com/example/scopes/1/edit"},
                    {"asset_type":"DOMAIN","asset_identifier":"example.test",
                        "instruction":"Ineligible record instruction.","eligible_for_submission":false,
                        "url":"https://hackerone.com/example/scopes/2/edit"}],
                    "pageInfo":{"hasNextPage":false,"endCursor":""}}}}}))
        })
        .await
        .unwrap();
        assert_eq!(result.scope_count, 2);
        assert_eq!(result.result.surfaces.len(), 1);
        let definition = result.result.surfaces[0].definition.as_ref().unwrap();
        assert_eq!(definition.scope, SurfaceScope::OutOfScope as i32);
        assert_eq!(definition.out_of_scope_reason, CONFLICTING_SCOPE_REASON);
        assert!(
            definition
                .description
                .contains("Eligible record instruction.")
        );
        assert!(
            definition
                .description
                .contains("Ineligible record instruction.")
        );
        assert_eq!(definition.evidence_refs.len(), 3);
        assert!(
            definition
                .evidence_refs
                .iter()
                .any(|item| item.reference.ends_with("/scopes/1/edit"))
        );
        assert!(
            definition
                .evidence_refs
                .iter()
                .any(|item| item.reference.ends_with("/scopes/2/edit"))
        );
    }

    #[test]
    fn conflicting_rows_require_distinct_hackerone_scope_records() {
        let first = json!({"asset_type":"URL","asset_identifier":"example.test",
            "instruction":"First instruction.","eligible_for_submission":true,
            "url":"https://hackerone.com/example/scopes/1/edit"});
        let mut surface = WorkspaceSurfaceInput {
            definition: Some(SurfaceDefinition {
                target_snapshots: vec![],
                research_question: None,
                description: "First instruction.".to_owned(),
                evidence_refs: vec![],
                ..Default::default()
            }),
            ..Default::default()
        };
        let same_record = json!({"asset_type":"URL","asset_identifier":"example.test",
            "instruction":"Changed instruction.","eligible_for_submission":false,
            "url":"https://hackerone.com/example/scopes/1/edit"});
        assert!(
            reconcile_conflicting_scope(
                &mut surface,
                &first,
                &same_record,
                "example",
                "Changed instruction."
            )
            .is_err()
        );
        let external = json!({"asset_type":"URL","asset_identifier":"example.test",
            "instruction":"Changed instruction.","eligible_for_submission":false,
            "url":"https://other.example.test/scope"});
        assert!(
            reconcile_conflicting_scope(
                &mut surface,
                &first,
                &external,
                "example",
                "Changed instruction."
            )
            .is_err()
        );
    }

    #[test]
    fn different_asset_urls_are_not_treated_as_scope_record_duplicates() {
        let first = json!({"asset_type":"URL","asset_identifier":"example.test",
            "eligible_for_submission":true,"url":"https://one.example.test/"});
        let second = json!({"asset_type":"URL","asset_identifier":"example.test",
            "eligible_for_submission":true,"url":"https://two.example.test/"});
        assert!(!same_scope_asset(&first, &second, "example"));
    }

    #[tokio::test]
    async fn large_policy_is_preserved_without_overfilling_guidance() {
        let result = fetch_with("example", |_handle, _after| async {
            Ok(
                json!({"data":{"team":{"handle":"example","name":"Example Program",
                "policy":"x".repeat(60_000),"submission_state":"open",
                "structured_scopes":{"total_count":0,"nodes":[],
                    "pageInfo":{"hasNextPage":false,"endCursor":""}}}}}),
            )
        })
        .await;
        let result = result.unwrap();
        assert_eq!(result.result.source_policy.len(), 60_000);
        assert!(result.result.guidance.len() < 20_000);
        let decoded =
            WorkspaceImportResult::decode(result.result.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.source_policy.len(), 60_000);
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
