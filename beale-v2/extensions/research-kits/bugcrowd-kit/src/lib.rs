//! Public Bugcrowd engagement import for Beale Research Kits.
use beale_contracts::v1::{
    SurfaceDefinition, SurfaceEvidence, SurfaceLocator, SurfaceScope, SurfaceScopeState,
    WorkspaceImportResult, WorkspaceSurfaceInput,
};
use beale_research_kit_api::{self as research_kits, ResearchKitDefinition, ResearchKitImport};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};

pub const ID: &str = "bugcrowd";
pub const DEFINITION: ResearchKitDefinition = ResearchKitDefinition {
    id: ID,
    name: "Bugcrowd",
    description: "Import a public Bugcrowd engagement's published brief and grouped scope for review.",
    source_base_url: "https://bugcrowd.com/engagements/",
    policy_filename: "bugcrowd-policy.md",
    conflict_reason: CONFLICT_REASON,
    invalid_scope_message: "Bugcrowd scope contained invalid targets; no draft was imported.",
    normalize_identifier,
};

const ORIGIN: &str = "https://bugcrowd.com";
const MAX_REPLY: usize = 2_000_000;
pub const CONFLICT_REASON: &str = "Bugcrowd lists this target in conflicting scope groups. Verify current authorization before testing.";

pub fn normalize_identifier(value: &str) -> Result<String, String> {
    let value = value.trim();
    let slug = if value.starts_with("https://") {
        let url = reqwest::Url::parse(value)
            .map_err(|_| "Enter a valid Bugcrowd engagement URL or identifier.".to_owned())?;
        if !matches!(url.host_str(), Some("bugcrowd.com" | "www.bugcrowd.com"))
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Enter a valid Bugcrowd engagement URL or identifier.".to_owned());
        }
        let parts = url.path().trim_matches('/').split('/').collect::<Vec<_>>();
        match parts.as_slice() {
            ["engagements", slug] | ["programs", slug] => (*slug).to_owned(),
            _ => return Err("Enter a valid Bugcrowd engagement URL or identifier.".to_owned()),
        }
    } else {
        value.to_owned()
    };
    if slug.is_empty()
        || slug.len() > 100
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("Enter a valid Bugcrowd engagement URL or identifier.".to_owned());
    }
    Ok(slug)
}

fn version_path(html: &str, slug: &str) -> Result<String, String> {
    // The public brief page supplies its own published version endpoint in this bootstrap field.
    let marker = "getBriefVersionDocument&quot;:&quot;";
    let start = html
        .find(marker)
        .ok_or_else(|| "Bugcrowd did not publish a readable brief.".to_owned())?
        + marker.len();
    let end = html[start..]
        .find("&quot;")
        .ok_or_else(|| "Bugcrowd did not publish a readable brief.".to_owned())?
        + start;
    let path = &html[start..end];
    let prefix = format!("/engagements/{slug}/changelog/");
    let id = path
        .strip_prefix(&prefix)
        .ok_or_else(|| "Bugcrowd returned a different engagement.".to_owned())?;
    uuid::Uuid::parse_str(id)
        .map_err(|_| "Bugcrowd returned an invalid brief version.".to_owned())?;
    Ok(format!("{path}.json"))
}

async fn get_bounded(client: &reqwest::Client, url: String) -> Result<Vec<u8>, String> {
    let reply = client
        .get(url)
        .header("accept", "application/json, text/html")
        .header("user-agent", "Beale research kit")
        .send()
        .await
        .map_err(|_| "Could not reach Bugcrowd's public engagement page.".to_owned())?;
    if !reply.status().is_success() {
        return Err(format!(
            "Bugcrowd lookup failed with HTTP {}.",
            reply.status().as_u16()
        ));
    }
    if reply
        .content_length()
        .is_some_and(|len| len > MAX_REPLY as u64)
    {
        return Err("Bugcrowd brief is too large.".to_owned());
    }
    let bytes = reply
        .bytes()
        .await
        .map_err(|_| "Could not read Bugcrowd's public brief.".to_owned())?;
    if bytes.len() > MAX_REPLY {
        return Err("Bugcrowd brief is too large.".to_owned());
    }
    Ok(bytes.to_vec())
}

pub async fn fetch(identifier: &str) -> Result<ResearchKitImport, String> {
    let slug = normalize_identifier(identifier)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize Bugcrowd lookup.".to_owned())?;
    let page = get_bounded(&client, format!("{ORIGIN}/engagements/{slug}")).await?;
    let html = std::str::from_utf8(&page)
        .map_err(|_| "Bugcrowd returned an invalid engagement page.".to_owned())?;
    let path = version_path(html, &slug)?;
    let bytes = get_bounded(&client, format!("{ORIGIN}{path}")).await?;
    let document: Value = serde_json::from_slice(&bytes)
        .map_err(|_| "Bugcrowd returned an invalid published brief.".to_owned())?;
    let mut imported = parse_brief(&slug, &document)?;
    if let Some(url) = allowed_logo_url(&imported.logo_url) {
        imported.result.logo_rgba = research_kits::download_logo(&client, url)
            .await
            .unwrap_or_default();
    }
    Ok(imported)
}

fn allowed_logo_url(value: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(value).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("logos.bugcrowdusercontent.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn public_text(value: &Value, field: &str, limit: usize) -> Result<String, String> {
    let text =
        research_kits::clean_public_text(value.get(field).and_then(Value::as_str).unwrap_or(""));
    if text.len() > limit {
        return Err(format!("Bugcrowd {field} exceeds the import limit."));
    }
    Ok(text)
}

fn parse_brief(slug: &str, document: &Value) -> Result<ResearchKitImport, String> {
    if document
        .pointer("/data/engagement/code")
        .and_then(Value::as_str)
        != Some(slug)
        || document
            .pointer("/data/engagement/state")
            .and_then(Value::as_str)
            != Some("in_progress")
    {
        return Err("Bugcrowd engagement is not public and in progress.".to_owned());
    }
    let brief = document
        .pointer("/data/brief")
        .filter(|value| value.is_object())
        .ok_or_else(|| "Bugcrowd returned no published brief.".to_owned())?;
    let name = public_text(brief, "name", 200)?;
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Bugcrowd returned an invalid engagement name.".to_owned());
    }
    let groups = document
        .pointer("/data/scope")
        .and_then(Value::as_array)
        .ok_or_else(|| "Bugcrowd returned no structured scope.".to_owned())?;
    let source = format!("{ORIGIN}/engagements/{slug}");
    let mut policy = String::new();
    for (heading, field) in [
        ("Description", "description"),
        ("Targets overview", "targetsOverview"),
        ("Additional information", "additionalInformation"),
    ] {
        let value = public_text(brief, field, 100_000)?;
        if !value.is_empty() {
            policy.push_str(&format!("## {heading}\n\n{value}\n\n"));
        }
    }
    if let Some(safe_harbor) = brief
        .get("safeHarborStatus")
        .filter(|value| value.is_object())
    {
        let label = public_text(safe_harbor, "label", 200)?;
        let description = public_text(safe_harbor, "description", 10_000)?;
        if !label.is_empty() || !description.is_empty() {
            policy.push_str(&format!("## Safe harbor\n\n{label}\n\n{description}\n\n"));
        }
    }
    let vrt_rules = document
        .pointer("/data/vrtScopeRules")
        .and_then(Value::as_array);
    if let Some(rules) = vrt_rules.filter(|rules| !rules.is_empty()) {
        let encoded = serde_json::to_string_pretty(rules)
            .map_err(|_| "Could not prepare Bugcrowd VRT scope rules.".to_owned())?;
        policy.push_str(&format!(
            "## VRT scope rules\n\n```json\n{encoded}\n```\n\n"
        ));
    }
    let mut resource_facts = Vec::new();
    if let Some(resources) = document
        .pointer("/data/resources")
        .and_then(Value::as_array)
    {
        if resources.len() > 128 {
            return Err("Bugcrowd has too many attached resources; import it manually.".to_owned());
        }
        for resource in resources {
            let title = public_text(resource, "name", 200)?;
            let description = public_text(resource, "description", 10_000)?;
            if !title.is_empty() {
                policy.push_str(&format!("## Attached resource: {title}\n\n{description}\n\nSee the source engagement page for the attachment.\n\n"));
                resource_facts.push(json!({"name":title,"description":description}));
            }
        }
    }
    let mut surfaces: Vec<WorkspaceSurfaceInput> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut scope_count = 0;
    for group in groups {
        let in_scope = group
            .get("inScope")
            .and_then(Value::as_bool)
            .ok_or_else(|| "Bugcrowd returned a scope group without eligibility.".to_owned())?;
        let title = public_text(group, "name", 200)?;
        let description = public_text(group, "descriptionHtml", 10_000)?;
        policy.push_str(&format!(
            "## {} scope group: {title}\n\n{description}\n\n",
            if in_scope { "In" } else { "Out of" }
        ));
        let targets = group
            .get("targets")
            .and_then(Value::as_array)
            .ok_or_else(|| "Bugcrowd returned an incomplete scope group.".to_owned())?;
        for target in targets {
            scope_count += 1;
            if scope_count > 256 {
                return Err("This engagement has more than 256 scope entries; import it manually to avoid loss.".to_owned());
            }
            let label = public_text(target, "name", 2_000)?;
            let location = public_text(target, "uri", 2_000)?;
            let ip_address = public_text(target, "ipAddress", 2_000)?;
            let value = if !location.is_empty() {
                &location
            } else if !ip_address.is_empty() {
                &ip_address
            } else {
                &label
            };
            if label.is_empty() || value.chars().any(char::is_control) {
                return Err(
                    "Bugcrowd scope contained an invalid target; no draft was imported.".to_owned(),
                );
            }
            let category = target
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("other");
            let type_id = match category {
                "website" => "domain",
                "api" => "service",
                "android" | "ios" | "hardware" | "iot" => "binary",
                _ => "other",
            };
            let target_description = public_text(target, "description", 10_000)?;
            let target_description = if target_description.is_empty() {
                description.clone()
            } else {
                target_description
            };
            policy.push_str(&format!("- {label} ({category}) — {value}\n"));
            if !target_description.is_empty() {
                policy.push_str(&format!("  {target_description}\n"));
            }
            let key = value.to_lowercase();
            if let Some(&index) = seen.get(&key) {
                let existing = surfaces[index]
                    .definition
                    .as_mut()
                    .expect("created definition");
                if existing.scope
                    != if in_scope {
                        SurfaceScope::InScope as i32
                    } else {
                        SurfaceScope::OutOfScope as i32
                    }
                    || existing.type_id != type_id
                {
                    existing.scope = SurfaceScope::OutOfScope as i32;
                    existing.out_of_scope_reason = CONFLICT_REASON.to_owned();
                }
                continue;
            }
            seen.insert(key, surfaces.len());
            surfaces.push(WorkspaceSurfaceInput {
                id: String::new(),
                definition: Some(SurfaceDefinition {
                    target_snapshots: vec![],
                    research_question: None,
                    type_id: type_id.to_owned(),
                    name: research_kits::bounded_text(&label, 200),
                    locator: Some(SurfaceLocator {
                        kind: "freeform".to_owned(),
                        value: value.to_owned(),
                    }),
                    scope: if in_scope {
                        SurfaceScope::InScope
                    } else {
                        SurfaceScope::OutOfScope
                    } as i32,
                    scope_state: SurfaceScopeState::Candidate as i32,
                    description: target_description,
                    out_of_scope_reason: if in_scope {
                        String::new()
                    } else {
                        format!("Listed in Bugcrowd's out-of-scope group: {title}.")
                    },
                    evidence_refs: vec![SurfaceEvidence {
                        kind: "url".to_owned(),
                        reference: source.clone(),
                        note: "Public Bugcrowd engagement scope".to_owned(),
                    }],
                }),
                relationships: Vec::new(),
            });
        }
    }
    if scope_count == 0 {
        return Err("Bugcrowd returned no structured scope.".to_owned());
    }
    if policy.len() > 256_000 {
        return Err(
            "Bugcrowd policy exceeds the import snapshot limit; no draft was imported.".to_owned(),
        );
    }
    let facts = json!({"engagement":slug,"name":name,"source_url":source,"brief":brief,
        "scope":groups,"vrt_scope_rules":vrt_rules,"resources":resource_facts});
    let logo_url = document
        .get("logoUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Ok(ResearchKitImport {
        result: WorkspaceImportResult {
            name: name.clone(),
            guidance: format!(
                "# Bugcrowd engagement: {name}\n\nSource: {source}\n\nReview the full imported brief at references/bugcrowd-policy.md and verify current terms on Bugcrowd before testing."
            ),
            surfaces,
            rules: vec![
                format!("Verify the current scope and brief at {source} before testing."),
                "Test only targets explicitly authorized by the current engagement scope."
                    .to_owned(),
                "Follow the engagement's reporting and disclosure requirements.".to_owned(),
            ],
            research_kit_id: ID.to_owned(),
            source_identifier: slug.to_owned(),
            source_policy: policy,
            logo_rgba: Vec::new(),
        },
        facts,
        scope_count,
        logo_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(groups: Value) -> Value {
        json!({"data":{"engagement":{"code":"example-program","state":"in_progress"},
            "brief":{"name":"ExampleCo","description":"<p>Example policy.</p>",
                "targetsOverview":"<p>Test listed targets only.</p>","additionalInformation":"",
                "safeHarborStatus":{"label":"Safe harbor","description":"Good-faith research is permitted."}},
            "scope":groups,"vrtScopeRules":[{"rule":"example exclusion"}]},
            "logoUrl":"https://logos.bugcrowdusercontent.com/example.png"})
    }

    #[test]
    fn accepts_only_public_engagement_identifiers() {
        assert_eq!(
            normalize_identifier("https://bugcrowd.com/engagements/example-program/").unwrap(),
            "example-program"
        );
        assert_eq!(
            normalize_identifier("https://www.bugcrowd.com/programs/example-program").unwrap(),
            "example-program"
        );
        assert!(
            normalize_identifier("https://bugcrowd.com.evil.example.test/engagements/example")
                .is_err()
        );
        assert!(normalize_identifier("https://bugcrowd.com/engagements/example?next=1").is_err());
        assert_eq!(version_path("getBriefVersionDocument&quot;:&quot;/engagements/example-program/changelog/00000000-0000-4000-8000-000000000001&quot;", "example-program").unwrap(), "/engagements/example-program/changelog/00000000-0000-4000-8000-000000000001.json");
        assert!(
            allowed_logo_url("https://logos.bugcrowdusercontent.com.example.test/logo.png")
                .is_none()
        );
    }

    #[test]
    fn imports_grouped_scope_and_keeps_conflicts_out_of_scope() {
        let groups = json!([
            {"name":"Applications","inScope":true,"descriptionHtml":"<p>Use test accounts.</p>","targets":[
                {"name":"app.example.test","category":"website","description":null},
                {"name":"Example API","uri":"https://api.example.test/v1/","category":"api","description":"API notes"}]},
            {"name":"Excluded","inScope":false,"descriptionHtml":"<p>Do not test.</p>","targets":[
                {"name":"app.example.test","category":"website","description":null},
                {"name":"old.example.test","category":"website","description":null}]}
        ]);
        let imported = parse_brief("example-program", &document(groups)).unwrap();
        assert_eq!(imported.scope_count, 4);
        assert_eq!(imported.result.surfaces.len(), 3);
        let conflict = imported.result.surfaces[0].definition.as_ref().unwrap();
        assert_eq!(conflict.scope, SurfaceScope::OutOfScope as i32);
        assert_eq!(conflict.out_of_scope_reason, CONFLICT_REASON);
        assert_eq!(
            imported.result.surfaces[1]
                .definition
                .as_ref()
                .unwrap()
                .type_id,
            "service"
        );
        assert_eq!(
            imported.result.surfaces[1]
                .definition
                .as_ref()
                .unwrap()
                .locator
                .as_ref()
                .unwrap()
                .value,
            "https://api.example.test/v1/"
        );
        assert!(
            imported
                .result
                .source_policy
                .contains("Test listed targets only")
        );
        assert!(
            imported
                .result
                .source_policy
                .contains("Good-faith research")
        );
        assert!(imported.result.source_policy.contains("example exclusion"));
    }

    #[test]
    fn rejects_incomplete_or_inactive_scope() {
        assert!(parse_brief("example-program", &document(json!([]))).is_err());
        let mut inactive = document(json!([{"name":"Group","inScope":true,"targets":[]} ]));
        inactive["data"]["engagement"]["state"] = json!("paused");
        assert!(parse_brief("example-program", &inactive).is_err());
    }

    #[test]
    fn distinct_locations_with_the_same_label_remain_separate_targets() {
        let groups = json!([{"name":"Paths","inScope":true,"targets":[
            {"name":"Example API","uri":"https://api.example.test/v1/","category":"api"},
            {"name":"Example API","uri":"https://api.example.test/v2/","category":"api"}
        ]}]);
        let imported = parse_brief("example-program", &document(groups)).unwrap();
        assert_eq!(imported.result.surfaces.len(), 2);
        assert_ne!(
            imported.result.surfaces[0]
                .definition
                .as_ref()
                .unwrap()
                .locator,
            imported.result.surfaces[1]
                .definition
                .as_ref()
                .unwrap()
                .locator
        );
    }

    #[test]
    fn ip_address_is_used_when_the_target_has_no_uri() {
        let groups = json!([{"name":"Network","inScope":true,"targets":[
            {"name":"Example host","ipAddress":"192.0.2.10","category":"other"}
        ]}]);
        let imported = parse_brief("example-program", &document(groups)).unwrap();
        assert_eq!(
            imported.result.surfaces[0]
                .definition
                .as_ref()
                .unwrap()
                .locator
                .as_ref()
                .unwrap()
                .value,
            "192.0.2.10"
        );
    }

    #[tokio::test]
    #[ignore = "uses Bugcrowd's live public brief"]
    async fn public_brief_import_acceptance() {
        let imported = fetch("bugcrowd").await.unwrap();
        assert_eq!(imported.result.research_kit_id, ID);
        assert!(!imported.result.surfaces.is_empty());
        assert_eq!(
            imported.result.logo_rgba.len(),
            beale_contracts::workspace_logo::BYTE_LEN
        );
        assert!(
            imported
                .result
                .source_policy
                .contains("## Targets overview")
        );
    }
}
