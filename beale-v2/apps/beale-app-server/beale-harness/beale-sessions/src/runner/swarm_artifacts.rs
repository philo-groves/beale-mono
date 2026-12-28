//! Authenticated host adapter. Artifact policy/catalog live in the Swarm feature.
use super::*;
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm::artifacts as wire;
use beale_storage::rusqlite::params;

fn allowed(journal: &Journal, assignment: &Assignment) -> Result<()> {
    let current = journal
        .observation(&assignment.lease.assignment_id, now())?
        .context("artifact assignment missing")?;
    ensure!(
        !current.completed
            && current.assignment.lease == assignment.lease
            && current.assignment.config_revision == assignment.config_revision
            && current.assignment.lease_expires_at_ms > now(),
        "artifact lease stale"
    );
    ensure!(
        crate::features::applies(
            &journal.db,
            beale_swarm::FEATURE_ID,
            &assignment.workspace_id
        )? && !journal.db.session_archived(&assignment.session_id)?,
        "Swarm unavailable"
    );
    ensure!(
        assignment
            .required_capabilities
            .iter()
            .any(|c| c == wire::CAPABILITY),
        "artifact capability missing"
    );
    Ok(())
}
fn result(value: serde_json::Value, operation: &str) -> Result<Response> {
    Ok(Response::ToolResult(ToolResult {
        model_output: serde_json::to_string(&value)?,
        is_error: value
            .get("cancelled")
            .or_else(|| value.get("failed"))
            .and_then(|v| v.as_bool())
            == Some(true),
        review_unavailable: false,
        committed_operations: vec![operation.into()],
    }))
}
pub(super) fn tool(
    state: &crate::SessionState,
    assignment: &Assignment,
    operation: &str,
    name: &str,
    args: serde_json::Value,
) -> Result<Response> {
    let journal = Journal {
        db: state.db.clone(),
    };
    allowed(&journal, assignment)?;
    let store = beale_swarm::artifacts::Store::open(state.db.clone())?;
    let actor = store.provenance(assignment, operation)?;
    let workspace = state
        .workspaces
        .directory(&assignment.workspace_id)
        .map_err(|_| anyhow::anyhow!("artifact workspace unavailable"))?;
    let mut response = match name {
        wire::LIST => result(
            store.list(&assignment.workspace_id, serde_json::from_value(args)?)?,
            operation,
        )?,
        wire::BROWSE => result(
            beale_swarm::artifacts::Store::browse(&workspace, serde_json::from_value(args)?)?,
            operation,
        )?,
        _ => match store.start(actor, name, args, &workspace, now())? {
            beale_swarm::artifacts::Started::Transfer(transfer) => {
                Response::ArtifactTransfer(transfer)
            }
            beale_swarm::artifacts::Started::Result(value) => result(value, operation)?,
        },
    };
    allowed(&journal, assignment)?;
    if let Response::ToolResult(result) = &mut response {
        result.model_output = crate::tool_runtime::host_redactor(state)
            .redact(&result.model_output)
            .into_owned();
    }
    Ok(response)
}
impl Journal {
    pub(super) fn swarm_artifact(
        &self,
        principal: &Principal,
        op: &Operation<wire::Rpc>,
        backend: &dyn Backend,
    ) -> Result<Response> {
        self.principal(principal, now())?;
        let assignment = self.db.with_connection(|db| {
            let (assignment, _, _) =
                journal::saved_assignment(db, &op.context.lease.assignment_id)?;
            ensure_code(
                assignment.runner_id == principal.runner_id && op.context.matches(&assignment),
                ErrorCode::StaleLease,
            )?;
            Ok(assignment)
        })?;
        allowed(self, &assignment)?;
        let paused = self
            .controls(&assignment.runner_id)?
            .iter()
            .any(|(lease, control)| lease == &assignment.lease && *control != Control::Continue);
        ensure!(
            !paused
                || matches!(
                    op.payload.command,
                    wire::Command::Cancel | wire::Command::Probe
                ),
            "artifact transfer paused"
        );
        let store = beale_swarm::artifacts::Store::open(self.db.clone())?;
        store.provenance(&assignment, &op.context.operation_id)?;
        let response = match store.rpc_checked(
            &assignment.workspace_id,
            &assignment.lease.assignment_id,
            op.payload.clone(),
            &|| {
                self.principal(principal, now())?;
                allowed(self, &assignment)?;
                let paused =
                    self.controls(&assignment.runner_id)?
                        .iter()
                        .any(|(lease, control)| {
                            lease == &assignment.lease && *control != Control::Continue
                        });
                ensure!(
                    !paused
                        || matches!(
                            op.payload.command,
                            wire::Command::Cancel | wire::Command::Probe
                        ),
                    "artifact transfer paused"
                );
                Ok(())
            },
        )? {
            beale_swarm::artifacts::Outcome::Reply(reply) => Response::ArtifactTransferReply(reply),
            beale_swarm::artifacts::Outcome::Committed {
                operation_id,
                value,
            } => {
                let mut response = result(value, &operation_id)?;
                if let Response::ToolResult(result) = &mut response {
                    result.model_output = backend.redact(&result.model_output);
                }
                redact_runner_credential(&mut response, principal);
                // The feature receipt commits first. Repeating Commit can finish
                // this outer receipt after a crash or a lost acknowledgement.
                allowed(self, &assignment)?;
                self.principal(principal, now())?;
                self.db.with_connection(|db| {
                    let old:String=db.query_row("SELECT response FROM runner_operations WHERE assignment_id=?1 AND id=?2 AND attempt=0",params![assignment.lease.assignment_id,operation_id],|r|r.get(0))?;
                    let old:Response=serde_json::from_str(&old)?;
                    ensure!(matches!(&old,Response::ArtifactTransfer(t) if t.id==op.payload.transfer_id && t.operation_id==operation_id) || old==response,"artifact receipt conflict");
                    let mut context=op.context.clone();context.operation_id=operation_id;
                    journal::put_response(db,&context,0,&response,"committed",now())
                })?;
                response
            }
        };
        Ok(response)
    }
}
