//! App-server-owned research capabilities exposed through workspace-scoped MCP.
//! The built-in client uses the same serialized HTTP requests and router as
//! external clients; trusted review, session, evidence, and execution context
//! stays outside the wire.

mod client;
#[cfg(feature = "findings")]
mod findings;
mod global;
mod http;
mod workspace_app;
#[cfg(feature = "findings")]
pub use findings::{FindingsCall, PendingEvidence, PreparedVerification, VerificationTarget};
#[cfg(feature = "surfaces")]
mod surfaces;
#[cfg(test)]
mod tests;

pub use client::{Client, ToolOutput};
use std::sync::Arc;
#[cfg(feature = "surfaces")]
pub use surfaces::guidance_for_mode as surface_guidance_for_mode;

use anyhow::{Result, ensure};
use beale_feature_api::ReferenceResolver;
use beale_storage::HostDatabase;
use beale_tools::Redactor;
use beale_workspaces::WorkspaceStore;
use serde_json::{Value, json};

pub const ENDPOINT: &str = "/mcp/{workspace_id}";
pub const GLOBAL_ENDPOINT: &str = "/mcp";
pub const PROTOCOL_VERSION: &str = "2025-11-25";
pub const MAX_MESSAGE_BYTES: usize = 1_048_576;
pub const MAX_RESPONSE_BYTES: usize = 8_000_000;
pub const GUIDANCE_TOOL: &str = "research_guidance";
pub const GUIDANCE_URI: &str = "beale://research/guidance/surfaces";
pub const FINDINGS_GUIDANCE_URI: &str = "beale://research/guidance/findings";

struct Module {
    id: &'static str,
    name: &'static str,
    uri: &'static str,
    prompt: &'static str,
    template: &'static str,
    guidance: String,
}

#[derive(Clone)]
pub struct Server {
    inner: Arc<Host>,
}

struct Host {
    token: String,
    db: HostDatabase,
    #[cfg_attr(not(any(feature = "surfaces", feature = "findings")), allow(dead_code))]
    workspaces: WorkspaceStore,
    #[cfg_attr(not(any(feature = "surfaces", feature = "findings")), allow(dead_code))]
    references: Arc<dyn ReferenceResolver>,
    redactor: Redactor,
}

// HTTP clients cannot set this extension. The harness sets it only after its
// existing review gate. Never deserialize host context from MCP arguments.
#[derive(Clone, Default)]
struct HostCall {
    reviewed: bool,
    #[cfg(feature = "findings")]
    findings: Option<FindingsCall>,
}

impl Server {
    pub fn new(
        token: String,
        db: HostDatabase,
        workspaces: WorkspaceStore,
        references: Arc<dyn ReferenceResolver>,
        redactor: Redactor,
    ) -> Self {
        Self {
            inner: Arc::new(Host {
                token,
                db,
                workspaces,
                references,
                redactor,
            }),
        }
    }

    pub fn router(&self) -> axum::Router {
        http::router(self.clone())
    }

    pub fn client(&self, workspace: &str) -> Result<Client> {
        ensure!(
            !workspace.is_empty()
                && workspace.len() <= 128
                && workspace
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "invalid MCP workspace identity"
        );
        Ok(Client {
            server: self.clone(),
            workspace: workspace.into(),
            initialized: Arc::new(tokio::sync::OnceCell::new()),
            next_request_id: Arc::new(std::sync::atomic::AtomicU64::new(2)),
            #[cfg(feature = "findings")]
            findings: None,
        })
    }

    fn workspace_exists(&self, workspace: &str) -> bool {
        self.inner.db.registered_workspace_mode(workspace).is_ok()
    }

    fn tools(&self, workspace: &str) -> Result<Vec<Value>> {
        #[allow(unused_mut)]
        let mut tools = Vec::new();
        #[cfg(feature = "surfaces")]
        tools.extend(self.surface_tools(workspace)?);
        #[cfg(feature = "findings")]
        tools.extend(self.finding_tools(workspace)?);
        let modules = self.modules(workspace)?;
        if !modules.is_empty() {
            tools.push(json!({"name":GUIDANCE_TOOL,"description":"Read instructions for the enabled research modules before writes. Omit module to read all available guidance.","inputSchema":{"type":"object","properties":{"module":{"type":"string","enum":modules.iter().map(|module| module.id).collect::<Vec<_>>() }},"additionalProperties":false},"annotations":{"readOnlyHint":true,"openWorldHint":false}}));
        }
        tools.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(tools)
    }

    fn modules(&self, workspace: &str) -> Result<Vec<Module>> {
        let _ = workspace;
        #[allow(unused_mut)]
        let mut modules = Vec::new();
        #[cfg(feature = "surfaces")]
        if let Ok(guidance) = self.surface_guidance(workspace) {
            modules.push(Module {
                id: "surfaces",
                name: "Research map",
                uri: GUIDANCE_URI,
                prompt: "research-map",
                template: "beale://research/surfaces/{id}",
                guidance,
            });
        }
        #[cfg(feature = "findings")]
        if let Ok(guidance) = self.finding_guidance(workspace) {
            modules.push(Module {
                id: beale_findings::FEATURE_ID,
                name: "Findings",
                uri: FINDINGS_GUIDANCE_URI,
                prompt: "findings",
                template: "beale://research/findings/{id}",
                guidance,
            });
        }
        Ok(modules)
    }

    fn require_tool(&self, workspace: &str, name: &str) -> Result<()> {
        ensure!(
            self.tools(workspace)?
                .iter()
                .any(|tool| tool["name"] == name),
            beale_contracts::tool_error::ToolError::rejected(
                "research tool is unavailable; refresh tools/list and check feature settings"
            )
        );
        Ok(())
    }

    async fn execute(
        &self,
        workspace: &str,
        name: &str,
        arguments: &Value,
        host: HostCall,
    ) -> Result<ToolOutput> {
        ensure!(
            arguments.is_object(),
            beale_contracts::tool_error::ToolError::invalid("tool arguments must be an object")
        );
        // Recheck on every call: cached catalogs never authorize execution.
        self.require_tool(workspace, name)?;
        if name == GUIDANCE_TOOL {
            let args = arguments
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("invalid guidance arguments"))?;
            ensure!(
                args.keys().all(|key| key == "module"),
                beale_contracts::tool_error::ToolError::invalid("unknown guidance argument")
            );
            let module = args
                .get("module")
                .map(|value| {
                    value.as_str().ok_or_else(|| {
                        beale_contracts::tool_error::ToolError::invalid("module must be a string")
                    })
                })
                .transpose()?;
            let guidance = self
                .modules(workspace)?
                .into_iter()
                .filter(|entry| module.is_none_or(|id| id == entry.id))
                .map(|entry| entry.guidance)
                .collect::<Vec<_>>();
            ensure!(
                !guidance.is_empty(),
                beale_contracts::tool_error::ToolError::rejected(
                    "research guidance is unavailable"
                )
            );
            return Ok(ToolOutput {
                text: guidance.join("\n\n"),
                is_error: false,
            });
        }
        #[cfg(feature = "findings")]
        if beale_findings::is_tool(name) {
            return self
                .execute_finding(workspace, name, arguments, host.findings)
                .await;
        }
        #[cfg(feature = "surfaces")]
        return self
            .execute_surface(workspace, name, arguments, host.reviewed)
            .map(|text| ToolOutput {
                text,
                is_error: false,
            });
        #[cfg(not(feature = "surfaces"))]
        {
            let _ = host.reviewed;
            anyhow::bail!("research tool is unavailable")
        }
    }

    fn tool_result(&self, result: Result<ToolOutput>) -> Value {
        match result {
            Ok(output) => {
                let text = self.redact_text(&output.text);
                let mut result =
                    json!({"content":[{"type":"text","text":text}],"isError":output.is_error});
                if let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(&text) {
                    result["structuredContent"] = value;
                }
                result
            }
            Err(error) => {
                let text = if let Some(error) =
                    error.downcast_ref::<beale_contracts::tool_error::ToolError>()
                {
                    let mut error = error.clone();
                    error.message = self.inner.redactor.redact(&error.message).into_owned();
                    error.model_text("Research tool")
                } else {
                    beale_host_log::error!("Research MCP operation failed: {error:#}");
                    "Research operation unavailable. Refresh the catalog, check the workspace and feature settings, and reread the record before retrying a write.".into()
                };
                json!({"content":[{"type":"text","text":text}],"isError":true})
            }
        }
    }

    // Decode JSON nested inside MCP text before redacting escaped credentials.
    fn redact_text(&self, text: &str) -> String {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => self.inner.redactor.redact_json(value).to_string(),
            Err(_) => self.inner.redactor.redact(text).into_owned(),
        }
    }
}
