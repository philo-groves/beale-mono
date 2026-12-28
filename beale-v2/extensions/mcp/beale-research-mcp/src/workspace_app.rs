//! Operator forms for MCP Apps. These are excluded from model tool inventories
//! and the generic research helpers; all persistence uses native workspace operations.
use super::*;
use axum::http::StatusCode;
use beale_contracts::{
    tool_error::ToolError,
    v1::{UpdateWorkspaceFoundationRequest, UpdateWorkspaceRulesRequest},
    workspace_mode::WorkspaceMode,
};
use serde::Deserialize;

pub(super) fn owns(name: &str) -> bool {
    matches!(
        name,
        "beale_workspace_view" | "beale_workspace_edit" | "beale_workspace_remove"
    )
}

pub(super) fn definitions() -> Vec<Value> {
    let workspace = json!({"type":"string"});
    let revision = json!({"type":"integer","minimum":1});
    let object = |properties: Value, required: Value| json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    vec![
        json!({"name":"beale_workspace_view","description":"Read the selected workspace's operator Guidance and Identity forms.","inputSchema":object(json!({"workspace_id":workspace}),json!(["workspace_id"])),"annotations":{"readOnlyHint":true,"openWorldHint":false},"_meta":{"ui":{"visibility":["app"]}}}),
        json!({"name":"beale_workspace_edit","description":"Save an operator-edited workspace form at its observed revision.","inputSchema":{"oneOf":[
            object(json!({"workspace_id":workspace,"section":{"const":"identity"},"expected_revision":revision,"name":{"type":"string"},"logo_rgba":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255},"maxItems":16384}}),json!(["workspace_id","section","expected_revision","name"])),
            object(json!({"workspace_id":workspace,"section":{"const":"guidance"},"expected_revision":revision,"guidance":{"type":"string","maxLength":20000}}),json!(["workspace_id","section","expected_revision","guidance"])),
            object(json!({"workspace_id":workspace,"section":{"const":"rules"},"expected_revision":revision,"rules":{"type":"array","items":{"type":"string","maxLength":2000}}}),json!(["workspace_id","section","expected_revision","rules"]))
        ],"type":"object"},"annotations":{"readOnlyHint":false,"openWorldHint":false},"_meta":{"ui":{"visibility":["app"]}}}),
        json!({"name":"beale_workspace_remove","description":"Unregister a workspace after the operator types its saved name. Preserves its files and research history.","inputSchema":object(json!({"workspace_id":workspace,"name":{"type":"string"}}),json!(["workspace_id","name"])),"annotations":{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false},"_meta":{"ui":{"visibility":["app"]}}}),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    workspace_id: String,
}
#[derive(Deserialize)]
#[serde(tag = "section", rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
    Identity {
        workspace_id: String,
        expected_revision: u64,
        name: String,
        logo_rgba: Option<Vec<u8>>,
    },
    Guidance {
        workspace_id: String,
        expected_revision: u64,
        guidance: String,
    },
    Rules {
        workspace_id: String,
        expected_revision: u64,
        rules: Vec<String>,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    workspace_id: String,
    name: String,
}

fn boundary(status: StatusCode) -> anyhow::Error {
    match status {
        StatusCode::CONFLICT => {
            ToolError::conflict("workspace changed; reload the form before saving")
        }
        StatusCode::NOT_FOUND => ToolError::missing("workspace is not registered"),
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            ToolError::invalid("invalid workspace form")
        }
        _ => ToolError::rejected("workspace form is unavailable"),
    }
    .into()
}

impl Server {
    fn workspace_form(&self, id: &str) -> Result<Value> {
        let foundation = self
            .inner
            .workspaces
            .foundation_for_host(id)
            .map_err(boundary)?;
        let rules = self.inner.workspaces.rules_for_host(id).map_err(boundary)?;
        let summary = foundation
            .summary
            .ok_or_else(|| ToolError::missing("workspace is not registered"))?;
        let mode = WorkspaceMode::try_from(summary.mode).unwrap_or_default();
        // Operator-only projection. Never return database or credential locations.
        Ok(
            json!({"workspace_id":summary.id,"name":summary.name,"mode":mode,"directory":summary.directory,"logo_rgba":summary.logo_rgba,"guidance":foundation.guidance,"foundation_revision":foundation.revision,"rules":rules.rules,"rules_revision":rules.revision}),
        )
    }

    pub(super) fn workspace_app_call(&self, name: &str, arguments: Value) -> Result<ToolOutput> {
        let value = match name {
            "beale_workspace_view" => {
                let args: Read = beale_contracts::tool_error::arguments(arguments)?;
                self.workspace_form(&args.workspace_id)?
            }
            "beale_workspace_edit" => {
                let args: Edit = beale_contracts::tool_error::arguments(arguments)?;
                let id = match args {
                    Edit::Identity {
                        workspace_id,
                        expected_revision,
                        name,
                        logo_rgba,
                    } => {
                        let current = self
                            .inner
                            .workspaces
                            .foundation_for_host(&workspace_id)
                            .map_err(boundary)?;
                        self.inner
                            .workspaces
                            .update_foundation_for_host(
                                &workspace_id,
                                UpdateWorkspaceFoundationRequest {
                                    expected_revision,
                                    name,
                                    logo_rgba,
                                    guidance: current.guidance,
                                },
                            )
                            .map_err(boundary)?;
                        workspace_id
                    }
                    Edit::Guidance {
                        workspace_id,
                        expected_revision,
                        guidance,
                    } => {
                        let current = self
                            .inner
                            .workspaces
                            .foundation_for_host(&workspace_id)
                            .map_err(boundary)?;
                        let summary = current
                            .summary
                            .ok_or_else(|| ToolError::missing("workspace is not registered"))?;
                        self.inner
                            .workspaces
                            .update_foundation_for_host(
                                &workspace_id,
                                UpdateWorkspaceFoundationRequest {
                                    expected_revision,
                                    name: summary.name,
                                    logo_rgba: None,
                                    guidance,
                                },
                            )
                            .map_err(boundary)?;
                        workspace_id
                    }
                    Edit::Rules {
                        workspace_id,
                        expected_revision,
                        rules,
                    } => {
                        self.inner
                            .workspaces
                            .update_rules_for_host(
                                &workspace_id,
                                UpdateWorkspaceRulesRequest {
                                    expected_revision,
                                    rules,
                                },
                            )
                            .map_err(boundary)?;
                        workspace_id
                    }
                };
                self.workspace_form(&id)?
            }
            "beale_workspace_remove" => {
                let args: Remove = beale_contracts::tool_error::arguments(arguments)?;
                self.inner
                    .workspaces
                    .remove_for_host(&args.workspace_id, &args.name)
                    .map_err(boundary)?;
                json!({"removed":true})
            }
            _ => return Err(ToolError::invalid("unknown workspace form").into()),
        };
        Ok(ToolOutput {
            text: value.to_string(),
            is_error: false,
        })
    }
}
