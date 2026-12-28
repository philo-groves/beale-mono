//! Client-neutral discovery and explicit workspace routing for global clients.
use super::*;
use beale_contracts::{tool_error::ToolError, workspace_mode::WorkspaceMode};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceArgs {
    workspace_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallArgs {
    workspace_id: String,
    tool: String,
    arguments: Value,
}

pub(super) fn definitions() -> Vec<Value> {
    let workspace = json!({"type":"object","properties":{"workspace_id":{"type":"string","description":"Registered Beale workspace ID. Never infer this from a global UI selection or client working directory."}},"required":["workspace_id"],"additionalProperties":false});
    let call = json!({"type":"object","properties":{"workspace_id":{"type":"string"},"tool":{"type":"string","description":"Exact tool name returned by beale_tools for this workspace."},"arguments":{"type":"object","description":"Arguments matching that tool's advertised schema."}},"required":["workspace_id","tool","arguments"],"additionalProperties":false});
    let mut definitions = vec![
        json!({"name":"beale_workspaces","description":"List registered workspace IDs, names, and research modes. Select one explicitly before using its records. Does not search across workspaces or return host paths.","inputSchema":{"type":"object","properties":{},"additionalProperties":false},"annotations":{"readOnlyHint":true,"openWorldHint":false},"_meta":{"ui":{"visibility":["model","app"]}}}),
        json!({"name":"beale_tools","description":"Read the enabled tool schemas and guidance for one registered workspace. Discovery does not select a shared current workspace.","inputSchema":workspace,"annotations":{"readOnlyHint":true,"openWorldHint":false},"_meta":{"ui":{"visibility":["model","app"]}}}),
        json!({"name":"beale_read","description":"Read or query research records in an explicit workspace using an advertised read-only tool. Cannot mutate records, run verification, or execute commands.","inputSchema":call,"annotations":{"readOnlyHint":true,"openWorldHint":false},"_meta":{"ui":{"visibility":["model","app"]}}}),
        json!({"name":"beale_call","description":"Invoke an enabled research tool in an explicit workspace after reading beale_tools. Writes retain revision and evidence checks. findings_verify executes on the Beale app-server host with its user privileges.","inputSchema":call,"annotations":{"readOnlyHint":false,"openWorldHint":true},"_meta":{"ui":{"visibility":["model"]}}}),
    ];
    definitions.extend(crate::workspace_app::definitions());
    definitions
}

impl Server {
    pub(super) async fn global_call(&self, name: &str, arguments: Value) -> Result<ToolOutput> {
        if crate::workspace_app::owns(name) {
            return self.workspace_app_call(name, arguments);
        }
        let value = match name {
            "beale_workspaces" => {
                ensure!(
                    arguments.as_object().is_some_and(|args| args.is_empty()),
                    ToolError::invalid("workspace listing accepts no arguments")
                );
                let workspaces = self
                    .inner
                    .workspaces
                    .list_for_host()
                    .map_err(|_| ToolError::rejected("workspace catalog unavailable"))?;
                let workspaces: Vec<_> = workspaces.iter().map(|workspace| {
                    let mode = WorkspaceMode::try_from(workspace.mode).unwrap_or_default();
                    json!({"id":workspace.id,"name":workspace.name,"mode":mode,"map_label":mode.map_label()})
                }).collect();
                json!({"workspaces":workspaces})
            }
            "beale_tools" => {
                let args: WorkspaceArgs = beale_contracts::tool_error::arguments(arguments)?;
                ensure!(
                    self.workspace_exists(&args.workspace_id),
                    ToolError::missing("workspace is not registered")
                );
                let modules: Vec<_> = self.modules(&args.workspace_id)?.iter().map(|module| json!({"id":module.id,"name":module.name,"guidance":module.guidance})).collect();
                json!({"workspace_id":args.workspace_id,"modules":modules,"tools":self.tools(&args.workspace_id)?})
            }
            "beale_read" | "beale_call" => {
                let args: CallArgs = beale_contracts::tool_error::arguments(arguments)?;
                ensure!(
                    args.arguments.is_object(),
                    ToolError::invalid("tool arguments must be an object")
                );
                ensure!(
                    self.workspace_exists(&args.workspace_id),
                    ToolError::missing("workspace is not registered")
                );
                ensure!(
                    name != "beale_read" || read_only(&args.tool),
                    ToolError::rejected("tool is not a research read operation")
                );
                return self
                    .execute(
                        &args.workspace_id,
                        &args.tool,
                        &args.arguments,
                        HostCall::default(),
                    )
                    .await;
            }
            _ => return Err(ToolError::invalid("unknown global research tool").into()),
        };
        Ok(ToolOutput {
            text: value.to_string(),
            is_error: false,
        })
    }
}

fn read_only(name: &str) -> bool {
    matches!(
        name,
        "surface_query"
            | "surface_get"
            | "surface_history"
            | "surface_threat_model_get"
            | "research_map_query"
            | "research_map_get"
            | "research_map_history"
            | "findings_query"
            | "findings_read"
            | "findings_history"
            | "research_findings_query"
            | "research_findings_read"
            | "research_findings_history"
            | GUIDANCE_TOOL
    )
}
