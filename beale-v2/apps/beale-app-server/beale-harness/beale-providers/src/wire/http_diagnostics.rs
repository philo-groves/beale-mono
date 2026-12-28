//! Bounded HTTP rejection metadata. Never retain bodies or arbitrary headers.
use super::safe_diagnostic_id;
use std::fmt;
use tokio_tungstenite::tungstenite::http::HeaderMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum HttpPhase {
    #[default]
    Unknown,
    WebSocketUpgrade,
    HttpResponse,
}
impl HttpPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::WebSocketUpgrade => "websocket_upgrade",
            Self::HttpResponse => "http_response",
        }
    }
}

#[derive(Debug)]
pub(super) struct HttpDiagnostics {
    pub phase: HttpPhase,
    pub status: u16,
    body_kind: &'static str,
    inspected_bytes: usize,
    pub truncated: bool,
    declared_bytes: Option<u64>,
    content_type: &'static str,
    pub upstream_request_id: Option<String>,
    edge_request_id: Option<String>,
    pub edge_challenge: bool,
    auth_challenge: bool,
}

impl HttpDiagnostics {
    pub fn new(status: u16, body: &[u8]) -> Self {
        let prefix = &body[..body.len().min(256)];
        let text = String::from_utf8_lossy(prefix)
            .trim_start()
            .to_ascii_lowercase();
        let body_kind = if body.is_empty() {
            "empty_or_unavailable"
        } else if body.len() > 8_192 {
            "oversized"
        } else if serde_json::from_slice::<serde_json::Value>(body).is_ok() {
            "json"
        } else if text.starts_with("<!doctype html") || text.starts_with("<html") {
            "html"
        } else if std::str::from_utf8(body).is_ok() {
            "text"
        } else {
            "binary"
        };
        Self {
            phase: HttpPhase::Unknown,
            status,
            body_kind,
            inspected_bytes: body.len().min(8_193),
            truncated: body.len() > 8_192,
            declared_bytes: None,
            content_type: "unavailable",
            upstream_request_id: None,
            edge_request_id: None,
            edge_challenge: false,
            auth_challenge: false,
        }
    }

    pub fn headers(&mut self, headers: &HeaderMap) {
        let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
        self.declared_bytes = text("content-length").and_then(|s| s.parse().ok());
        self.content_type = match text("content-type")
            .and_then(|s| s.split(';').next())
            .map(str::trim)
        {
            Some("application/json" | "application/problem+json") => "json",
            Some("text/html") => "html",
            Some("text/plain") => "text",
            Some(_) => "other",
            None => "unavailable",
        };
        self.upstream_request_id = safe_diagnostic_id(text("x-request-id")).map(str::to_owned);
        self.edge_request_id = safe_diagnostic_id(text("cf-ray")).map(str::to_owned);
        self.edge_challenge =
            text("cf-mitigated").is_some_and(|v| v.eq_ignore_ascii_case("challenge"));
        self.auth_challenge = headers.contains_key("www-authenticate");
    }

    pub fn copy_context_from(&mut self, source: Self) {
        self.phase = source.phase;
        self.declared_bytes = source.declared_bytes;
        self.content_type = source.content_type;
        self.upstream_request_id = source.upstream_request_id;
        self.edge_request_id = source.edge_request_id;
        self.edge_challenge = source.edge_challenge;
        self.auth_challenge = source.auth_challenge;
    }
}

impl fmt::Display for HttpDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "http_status={} rejection_phase={} inference_payload_sent={} rejection_body={} inspected_body_bytes={} body_truncated={} declared_body_bytes={} response_content_type={} rejection_request_id={} edge_request_id={} edge_challenge={} auth_challenge={}",
            self.status,
            self.phase.label(),
            if self.phase == HttpPhase::WebSocketUpgrade {
                "false"
            } else {
                "unknown"
            },
            self.body_kind,
            self.inspected_bytes,
            self.truncated,
            self.declared_bytes
                .map_or_else(|| "unavailable".into(), |v| v.to_string()),
            self.content_type,
            self.upstream_request_id.as_deref().unwrap_or("unavailable"),
            self.edge_request_id.as_deref().unwrap_or("unavailable"),
            self.edge_challenge,
            self.auth_challenge
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejection_metadata_omits_body_cookies_and_authentication_values() {
        let mut headers = HeaderMap::new();
        headers.insert("content-type", "text/html; charset=utf-8".parse().unwrap());
        headers.insert("x-request-id", "req-example".parse().unwrap());
        headers.insert("cf-ray", "edge-example".parse().unwrap());
        headers.insert("cf-mitigated", "challenge".parse().unwrap());
        headers.insert(
            "www-authenticate",
            "Bearer example-auth-secret".parse().unwrap(),
        );
        headers.insert("set-cookie", "example-cookie-secret".parse().unwrap());
        let mut detail = HttpDiagnostics::new(403, b"<html>example-body-secret</html>");
        detail.headers(&headers);
        let diagnostic = detail.to_string();
        assert!(diagnostic.contains("rejection_body=html"));
        assert!(diagnostic.contains("edge_challenge=true"));
        assert!(diagnostic.contains("req-example"));
        assert!(!diagnostic.contains("secret"));
        assert!(!format!("{detail:?}").contains("secret"));
        headers.insert(
            "x-request-id",
            "example secret with spaces".parse().unwrap(),
        );
        detail.headers(&headers);
        assert!(detail.upstream_request_id.is_none());
        for (body, kind) in [
            (b"".as_slice(), "empty_or_unavailable"),
            (b"{}", "json"),
            (b"example", "text"),
            (&[255u8], "binary"),
        ] {
            assert!(
                HttpDiagnostics::new(403, body)
                    .to_string()
                    .contains(&format!("rejection_body={kind}"))
            );
        }
        let detail = HttpDiagnostics::new(403, &vec![b'x'; 9000]);
        assert!(detail.truncated);
        assert!(detail.to_string().contains("inspected_body_bytes=8193"));
    }
}
