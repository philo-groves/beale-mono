//! Anonymous, read-only policy and structured-scope retrieval for public program pages.

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Url, header};
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::{MAX_RESPONSE_BYTES, MAX_TEXT_BYTES, attribute, tag_end};

const GRAPHQL_URL: &str = "https://hackerone.com/graphql";
const MAX_PAGES: usize = 10;
const QUERY: &str = "query($handle: String!, $after: String) { team(handle: $handle) { name policy_setting { policy } structured_scopes(first: 100, after: $after, archived: false) { pageInfo { endCursor hasNextPage } nodes { asset_identifier asset_type eligible_for_submission eligible_for_bounty instruction } } } }";

pub(super) fn program_handle(url: &Url) -> Option<String> {
    if url.scheme() != "https" || url.host_str() != Some("hackerone.com") {
        return None;
    }
    let segments = url.path_segments()?.collect::<Vec<_>>();
    let ([handle] | [handle, ""] | [handle, "policy_scopes"]) = segments.as_slice() else {
        return None;
    };
    if handle.is_empty()
        || handle.len() > 80
        || !handle
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        || matches!(
            *handle,
            "graphql" | "directory" | "reports" | "settings" | "users"
        )
    {
        return None;
    }
    Some((*handle).to_owned())
}

fn csrf_token(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(relative) = lower[at..].find("<meta") {
        let start = at + relative;
        let end = tag_end(html, start + 1)?;
        let tag = &html[start + 1..end];
        if attribute(tag, "name").as_deref() == Some("csrf-token") {
            return attribute(tag, "content");
        }
        at = end + 1;
    }
    None
}

fn anonymous_cookies(headers: &header::HeaderMap) -> String {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

struct Page {
    name: String,
    policy: String,
    assets: Vec<Value>,
    next: Option<String>,
}

fn parse_page(value: &Value) -> Result<Page> {
    ensure!(value.get("errors").is_none(), "public program query failed");
    let team = value
        .pointer("/data/team")
        .context("public program data unavailable")?;
    ensure!(!team.is_null(), "public program data unavailable");
    let name = team
        .get("name")
        .and_then(Value::as_str)
        .context("public program name unavailable")?;
    let policy = team
        .pointer("/policy_setting/policy")
        .and_then(Value::as_str)
        .context("public program policy unavailable")?;
    let scopes = team
        .get("structured_scopes")
        .context("public structured scope unavailable")?;
    let assets = scopes
        .get("nodes")
        .and_then(Value::as_array)
        .context("public structured scope unavailable")?;
    ensure!(assets.len() <= 100, "public scope page exceeds limit");
    let info = scopes
        .get("pageInfo")
        .context("public scope pagination unavailable")?;
    let more = info
        .get("hasNextPage")
        .and_then(Value::as_bool)
        .context("public scope pagination unavailable")?;
    let next = if more {
        Some(
            info.get("endCursor")
                .and_then(Value::as_str)
                .filter(|cursor| !cursor.is_empty())
                .context("public scope cursor unavailable")?
                .to_owned(),
        )
    } else {
        None
    };
    Ok(Page {
        name: name.to_owned(),
        policy: policy.to_owned(),
        assets: assets.clone(),
        next,
    })
}

fn format_program(name: &str, policy: &str, assets: &[Value]) -> Result<String> {
    let mut output = format!(
        "HackerOne public program: {name}\nSource: {GRAPHQL_URL}\n\nPolicy:\n{policy}\n\nStructured scope ({} assets, all pages retrieved):\n",
        assets.len()
    );
    for asset in assets {
        let kind = asset
            .get("asset_type")
            .and_then(Value::as_str)
            .context("scope asset type unavailable")?;
        let identifier = asset
            .get("asset_identifier")
            .and_then(Value::as_str)
            .context("scope asset identifier unavailable")?;
        let submission = asset
            .get("eligible_for_submission")
            .and_then(Value::as_bool)
            .context("scope submission eligibility unavailable")?;
        let bounty = asset
            .get("eligible_for_bounty")
            .and_then(Value::as_bool)
            .context("scope bounty eligibility unavailable")?;
        output.push_str(&format!(
            "- {kind}: {identifier} | submission eligible: {submission} | bounty eligible: {bounty}\n"
        ));
        if let Some(instruction) = asset.get("instruction").and_then(Value::as_str)
            && !instruction.trim().is_empty()
        {
            output.push_str(&format!("  Instruction: {instruction}\n"));
        }
        ensure!(
            output.len() <= MAX_TEXT_BYTES,
            "public policy and scope exceed output limit"
        );
    }
    output.push_str("\nCheck the current program page for separate exclusions and recent changes before testing.");
    ensure!(
        output.len() <= MAX_TEXT_BYTES,
        "public policy and scope exceed output limit"
    );
    Ok(output)
}

pub(super) async fn fetch(
    client: &Client,
    url: &Url,
    html: &str,
    headers: &header::HeaderMap,
    handle: &str,
) -> Result<String> {
    let csrf = csrf_token(html).context("HackerOne CSRF token unavailable")?;
    let cookies = anonymous_cookies(headers);
    ensure!(
        !cookies.is_empty(),
        "HackerOne anonymous session unavailable"
    );
    let mut cursor: Option<String> = None;
    let mut seen = HashSet::new();
    let mut name = String::new();
    let mut policy = String::new();
    let mut assets = Vec::new();
    for _ in 0..MAX_PAGES {
        let mut response = client
            .post(GRAPHQL_URL)
            .header(header::COOKIE, &cookies)
            .header("X-Csrf-Token", &csrf)
            .header(header::REFERER, url.as_str())
            .json(&json!({"query": QUERY, "variables": {"handle": handle, "after": cursor}}))
            .send()
            .await
            .context("query public program data")?;
        ensure!(
            response.status().is_success()
                && response.url().scheme() == "https"
                && response.url().host_str() == Some("hackerone.com"),
            "public program data request failed"
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.context("read public program data")? {
            ensure!(
                bytes.len().saturating_add(chunk.len()) <= MAX_RESPONSE_BYTES,
                "public program response exceeds limit"
            );
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).context("decode public program data")?;
        let page = parse_page(&value)?;
        if name.is_empty() {
            name = page.name;
            policy = page.policy;
        } else {
            ensure!(
                name == page.name && policy == page.policy,
                "public program changed during retrieval"
            );
        }
        assets.extend(page.assets);
        if let Some(next) = page.next {
            ensure!(
                seen.insert(next.clone()),
                "public scope pagination repeated"
            );
            cursor = Some(next);
        } else {
            return format_program(&name, &policy, &assets);
        }
    }
    bail!("public scope has more pages than Webfetch can retrieve")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_public_program_page_shapes() {
        assert_eq!(
            program_handle(&Url::parse("https://hackerone.com/example-program?type=team").unwrap()),
            Some("example-program".to_owned())
        );
        for url in [
            "http://hackerone.com/example-program",
            "https://example.test/example-program",
            "https://hackerone.com/graphql",
            "https://hackerone.com/example-program/reports",
        ] {
            assert!(program_handle(&Url::parse(url).unwrap()).is_none());
        }
    }

    #[test]
    fn parses_public_policy_and_scope_without_truncation() {
        let html = "<meta name='csrf-token' content='example-token'>";
        assert_eq!(csrf_token(html).as_deref(), Some("example-token"));
        let page = parse_page(&json!({"data":{"team":{
            "name":"Example Program",
            "policy_setting":{"policy":"Test only listed assets."},
            "structured_scopes":{"pageInfo":{"endCursor":null,"hasNextPage":false},"nodes":[{
                "asset_identifier":"example.test","asset_type":"DOMAIN",
                "eligible_for_submission":true,"eligible_for_bounty":false,
                "instruction":"Use synthetic accounts."
            }]}
        }}}))
        .unwrap();
        assert!(page.next.is_none());
        let output = format_program(&page.name, &page.policy, &page.assets).unwrap();
        assert!(output.contains("Test only listed assets."));
        assert!(output.contains("DOMAIN: example.test | submission eligible: true"));
        assert!(output.contains("Use synthetic accounts."));
    }

    #[tokio::test]
    #[ignore = "requires public HackerOne availability"]
    async fn retrieves_hackerone_public_program_without_javascript() {
        let output = crate::execute(&json!({"url":"https://hackerone.com/security?type=team"}))
            .await
            .unwrap();
        assert!(output.contains("Policy:"));
        assert!(output.contains("Structured scope ("));
        assert!(!output.contains("JavaScript is disabled"));
    }
}
