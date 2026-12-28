use super::*;
use beale_contracts::{
    evidence::{ObjectRef, Resolution},
    tool_error::ToolError,
    workspace_mode::WorkspaceMode,
};
use beale_findings::{PendingSource, ToolContext};

/// A current-turn observation supplied by the trusted harness, never MCP JSON.
#[derive(Clone)]
pub struct PendingEvidence {
    pub id: String,
    pub name: String,
    pub output: String,
    pub is_error: bool,
    pub agent_role: String,
    pub created_at_ms: i64,
}

/// Host-only attribution and cancellation for one Findings call. The endpoint
/// still supplies the workspace; wire arguments cannot select these fields.
#[derive(Clone)]
pub struct FindingsCall {
    pub session_id: String,
    pub agent_role: String,
    pub tool_call_id: String,
    pub evidence_role: Option<String>,
    pub pending: Vec<PendingEvidence>,
    pub stop: Option<tokio::sync::watch::Receiver<bool>>,
    pub redactor: Redactor,
    pub verification_target: VerificationTarget,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VerificationTarget {
    Host,
    Guest,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVerification {
    pub command: String,
    pub timeout_seconds: u64,
}

struct SnapshotReferences(Vec<(ObjectRef, Resolution)>);
impl ReferenceResolver for SnapshotReferences {
    fn resolve(&self, _: &str, object: &ObjectRef) -> Result<Resolution, String> {
        self.0
            .iter()
            .find(|(key, _)| key == object)
            .map(|(_, value)| value.clone())
            .ok_or_else(|| "reference changed during verification".into())
    }
}

impl Server {
    fn findings_enabled(&self, workspace: &str) -> Result<bool> {
        Ok(self.inner.db.feature_enabled(beale_findings::FEATURE_ID)?
            && self.inner.db.extension_applies_to(
                "feature",
                beale_findings::FEATURE_ID,
                workspace,
            )?)
    }

    pub(super) fn finding_tools(&self, workspace: &str) -> Result<Vec<Value>> {
        if !self.findings_enabled(workspace)? {
            return Ok(Vec::new());
        }
        let mode = self.inner.db.registered_workspace_mode(workspace)?;
        Ok(beale_findings::research::profile(mode).definitions.into_iter().map(|tool| {
            let read_only = matches!(tool["name"].as_str(), Some("findings_query" | "findings_read" | "findings_history" | "research_findings_query" | "research_findings_read" | "research_findings_history"));
            json!({"name":tool["name"],"description":tool["description"],"inputSchema":tool["parameters"],"_meta":{"beale/module":beale_findings::FEATURE_ID},"annotations":{"readOnlyHint":read_only,"openWorldHint":tool["name"] == beale_findings::VERIFY}})
        }).collect())
    }

    pub(super) fn finding_guidance(&self, workspace: &str) -> Result<String> {
        ensure!(self.findings_enabled(workspace)?, "Findings is unavailable");
        Ok(
            beale_findings::research::profile(self.inner.db.registered_workspace_mode(workspace)?)
                .guidance
                .into(),
        )
    }

    pub(super) fn read_finding_resource(&self, workspace: &str, uri: &str) -> Result<String> {
        let id = uri
            .strip_prefix("beale://research/findings/")
            .ok_or_else(|| ToolError::invalid("unknown finding resource"))?;
        let mode = self.inner.db.registered_workspace_mode(workspace)?;
        let name = if mode == WorkspaceMode::Security {
            "findings_read"
        } else {
            "research_findings_read"
        };
        self.require_tool(workspace, name)?;
        let context = ToolContext {
            references: Some(self.inner.references.as_ref()),
            workspace_id: workspace,
            session_id: "mcp-external",
            evidence_role: None,
            pending: &[],
        };
        beale_findings::execute(&self.inner.db, &context, name, &json!({"id":id}))
    }

    pub(super) async fn execute_finding(
        &self,
        workspace: &str,
        name: &str,
        arguments: &Value,
        call: Option<FindingsCall>,
    ) -> Result<ToolOutput> {
        let external = call.is_none();
        let call = call.unwrap_or_else(|| FindingsCall {
            session_id: "mcp-external".into(),
            agent_role: "mcp".into(),
            tool_call_id: format!("mcp-{}", uuid::Uuid::new_v4()),
            evidence_role: None,
            pending: Vec::new(),
            stop: None,
            redactor: self.inner.redactor.clone(),
            verification_target: VerificationTarget::Host,
        });
        check_stop(&call)?;
        let pending = call
            .pending
            .iter()
            .map(|row| PendingSource {
                id: &row.id,
                name: &row.name,
                output: &row.output,
                is_error: row.is_error,
                agent_role: &row.agent_role,
                created_at_ms: row.created_at_ms,
            })
            .collect::<Vec<_>>();
        let context = ToolContext {
            references: Some(self.inner.references.as_ref()),
            workspace_id: workspace,
            session_id: &call.session_id,
            evidence_role: call.evidence_role.as_deref(),
            pending: &pending,
        };
        if name != beale_findings::VERIFY {
            return beale_findings::execute(&self.inner.db, &context, name, arguments).map(
                |text| ToolOutput {
                    text,
                    is_error: false,
                },
            );
        }
        let request = beale_findings::VerifyRequest::parse(arguments)?;
        beale_findings::check_verifiable(&self.inner.db, &context, &request)?;
        if call.verification_target == VerificationTarget::Guest {
            // Only the trusted runner requests preparation. Guest execution
            // and atomic receipt settlement remain owned by its journal.
            return Ok(ToolOutput {
                text: json!({"command":request.command,"timeout_seconds":request.timeout_seconds})
                    .to_string(),
                is_error: false,
            });
        }
        let directory = self
            .inner
            .workspaces
            .directory(workspace)
            .map_err(|_| ToolError::rejected("workspace unavailable"))?;
        let started_at_ms = i64::try_from(beale_findings::now_ms()?)?;
        let mut runs = Vec::with_capacity(beale_findings::VERIFY_RUNS);
        for _ in 0..beale_findings::VERIFY_RUNS {
            check_stop(&call)?;
            let started = std::time::Instant::now();
            let process =
                beale_tools::run_command(&request.command, &directory, request.timeout_seconds);
            tokio::pin!(process);
            let output = if let Some(stop) = call.stop.clone() {
                tokio::select! {
                    output = &mut process => output,
                    _ = wait_for_stop(stop) => return Err(ToolError::rejected("Verification stopped by user.").into()),
                }
            } else {
                process.await
            };
            let elapsed = started.elapsed().as_millis().min(i64::MAX as u128) as i64;
            runs.push(match output {
                Ok(output) => beale_findings::VerifyRun::observe(
                    &request.oracle,
                    output.exit_code,
                    &call.redactor.redact(&output.stdout),
                    &call.redactor.redact(&output.stderr),
                    elapsed,
                ),
                Err(error) => beale_findings::VerifyRun::failed(
                    &call.redactor.redact(&format!("{error:#}")),
                    elapsed,
                ),
            });
        }
        check_stop(&call)?;
        self.require_tool(workspace, name)?;
        let (text, verified) = if external {
            // Snapshot reference owners before taking the database transaction,
            // matching the guest settlement boundary and avoiding nested locks.
            let objects = beale_findings::verification_objects(&self.inner.db, &context, &request)?;
            let references = SnapshotReferences(
                objects
                    .into_iter()
                    .map(|object| {
                        let resolution = self
                            .inner
                            .references
                            .resolve(workspace, &object)
                            .map_err(anyhow::Error::msg)?;
                        Ok((object, resolution))
                    })
                    .collect::<Result<Vec<_>>>()?,
            );
            let context = ToolContext {
                references: Some(&references),
                ..context
            };
            self.inner.db.with_connection(|db| {
                let tx = db.transaction()?;
                let (text, verified) = beale_findings::record_verification(
                    &beale_findings::transaction_store(&tx),
                    &context,
                    &request,
                    &call.tool_call_id,
                    &call.agent_role,
                    runs,
                )?;
                let mut output: Value = serde_json::from_str(&text)?;
                output["evidence_ref"] = json!({"kind":"tool_call","reference":call.tool_call_id});
                let text = self.redact_text(&output.to_string());
                if verified {
                    beale_storage::tool_evidence::record(
                        &tx,
                        &beale_storage::tool_evidence::Source {
                            id: call.tool_call_id.clone(),
                            workspace_id: workspace.into(),
                            session_id: call.session_id.clone(),
                            assignment_id: "mcp-external".into(),
                            name: beale_findings::VERIFY.into(),
                            output_sha256: beale_storage::tool_evidence::digest(&text),
                            agent_role: call.agent_role.clone(),
                            started_at_ms,
                        },
                    )?;
                }
                tx.commit()?;
                Ok((text, verified))
            })?
        } else {
            beale_findings::record_verification(
                &self.inner.db,
                &context,
                &request,
                &call.tool_call_id,
                &call.agent_role,
                runs,
            )?
        };
        Ok(ToolOutput {
            text,
            is_error: !verified,
        })
    }
}

fn check_stop(call: &FindingsCall) -> Result<()> {
    ensure!(
        !call.stop.as_ref().is_some_and(|stop| *stop.borrow()),
        ToolError::rejected("Verification stopped by user.")
    );
    Ok(())
}

async fn wait_for_stop(mut stop: tokio::sync::watch::Receiver<bool>) {
    while stop.changed().await.is_ok() {
        if *stop.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}
