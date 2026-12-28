use super::*;
use anyhow::Context;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

#[derive(Clone)]
pub struct Client {
    pub(super) server: Server,
    pub(super) workspace: String,
    pub(super) initialized: Arc<tokio::sync::OnceCell<()>>,
    pub(super) next_request_id: Arc<std::sync::atomic::AtomicU64>,
    #[cfg(feature = "findings")]
    pub(super) findings: Option<FindingsCall>,
}

pub struct ToolOutput {
    pub text: String,
    pub is_error: bool,
}

impl Client {
    /// An in-process HTTP transport. It serializes MCP messages and invokes the
    /// exact router served externally, avoiding a second listener or a native
    /// feature dispatch shortcut. No live catalog is cached.
    async fn request(&self, method: &str, params: Value, reviewed: bool) -> Result<Value> {
        self.initialized.get_or_try_init(|| async {
            let response = self.exchange(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":"beale","version":"2"}}}), false).await?
                .context("Research MCP initialization missing")?;
            ensure!(response["result"]["protocolVersion"] == PROTOCOL_VERSION, "Research MCP version mismatch");
            self.exchange(json!({"jsonrpc":"2.0","method":"notifications/initialized"}), false).await?;
            Ok::<(), anyhow::Error>(())
        }).await?;
        let id = self
            .next_request_id
            .try_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |id| id.checked_add(1),
            )
            .map_err(|_| anyhow::anyhow!("Research MCP request identity exhausted"))?;
        let response = self
            .exchange(
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
                reviewed,
            )
            .await?
            .context("Research MCP response missing")?;
        response
            .get("result")
            .cloned()
            .context("Research MCP result missing")
    }

    async fn exchange(&self, message: Value, reviewed: bool) -> Result<Option<Value>> {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("/mcp/{}", self.workspace))
            .header(
                "authorization",
                format!("Bearer {}", self.server.inner.token),
            )
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL_VERSION)
            .body(Body::from(serde_json::to_vec(&message)?))?;
        request.extensions_mut().insert(HostCall {
            reviewed,
            #[cfg(feature = "findings")]
            findings: self.findings.clone(),
        });
        let response = self.server.router().oneshot(request).await?;
        ensure!(
            response.status().is_success(),
            "Research MCP request failed"
        );
        if message.get("id").is_none() {
            ensure!(
                response.status() == axum::http::StatusCode::ACCEPTED,
                "Research MCP notification rejected"
            );
            return Ok(None);
        }
        let bytes = to_bytes(response.into_body(), MAX_RESPONSE_BYTES).await?;
        let response: Value = serde_json::from_slice(&bytes)?;
        ensure!(
            response["jsonrpc"] == "2.0" && response["id"] == message["id"],
            "Invalid Research MCP response"
        );
        ensure!(
            response.get("error").is_none(),
            "Research MCP request rejected"
        );
        Ok(Some(response))
    }

    pub async fn definitions(&self) -> Result<Vec<Value>> {
        self.module_definitions(None).await
    }

    pub async fn definitions_for(&self, module: &str) -> Result<Vec<Value>> {
        self.module_definitions(Some(module)).await
    }

    async fn module_definitions(&self, module: Option<&str>) -> Result<Vec<Value>> {
        let result = self.request("tools/list", json!({}), false).await?;
        Ok(result["tools"].as_array().context("Invalid Research MCP catalog")?.iter()
            .filter(|tool| tool["name"] != GUIDANCE_TOOL)
            .filter(|tool| module.is_none_or(|id| tool["_meta"]["beale/module"] == id))
            .map(|tool| json!({"type":"function","name":tool["name"],"description":tool["description"],"parameters":tool["inputSchema"]})).collect())
    }

    pub async fn guidance(&self) -> Result<String> {
        self.guidance_for("surfaces").await
    }

    pub async fn guidance_for(&self, module: &str) -> Result<String> {
        let uri = match module {
            "surfaces" => GUIDANCE_URI,
            "beale-findings" => FINDINGS_GUIDANCE_URI,
            _ => anyhow::bail!("Unknown research module"),
        };
        let result = self
            .request("resources/read", json!({"uri":uri}), false)
            .await?;
        result["contents"][0]["text"]
            .as_str()
            .map(str::to_owned)
            .context("Research MCP guidance missing")
    }

    /// `reviewed` is host-only review metadata, never an MCP tool argument.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
        reviewed: bool,
    ) -> Result<ToolOutput> {
        let result = self
            .request(
                "tools/call",
                json!({"name":name,"arguments":arguments}),
                reviewed,
            )
            .await?;
        Ok(ToolOutput {
            text: result["content"][0]["text"]
                .as_str()
                .context("Research MCP tool output missing")?
                .into(),
            is_error: result["isError"]
                .as_bool()
                .context("Research MCP tool status missing")?,
        })
    }

    /// Trusted session/evidence context travels as a private request extension.
    #[cfg(feature = "findings")]
    pub async fn call_findings(
        &self,
        name: &str,
        arguments: Value,
        context: FindingsCall,
    ) -> Result<ToolOutput> {
        let mut client = self.clone();
        client.findings = Some(context);
        client.call_tool(name, arguments, false).await
    }

    /// Preflight the same verifier tool for execution on an assigned guest.
    #[cfg(feature = "findings")]
    pub async fn prepare_verification(
        &self,
        arguments: Value,
        mut context: FindingsCall,
    ) -> Result<PreparedVerification> {
        context.verification_target = VerificationTarget::Guest;
        let output = self
            .call_findings(beale_findings::VERIFY, arguments, context)
            .await?;
        ensure!(!output.is_error, "{}", output.text);
        Ok(serde_json::from_str(&output.text)?)
    }
}
