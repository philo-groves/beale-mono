use super::*;

/// Guidance advertised by MCP and the Beale feature settings for this module.
pub fn guidance_for_mode(mode: beale_contracts::workspace_mode::WorkspaceMode) -> String {
    format!(
        "Research context is confined to this endpoint's registered workspace. Query summaries, then read exact records before edits. Preserve cited evidence and distinguish questions and hypotheses from verified observations. Use observed surface revisions for edits, follow pagination cursors, and reuse operation_id only for an identical write retry. Coverage worksets preserve membership across concurrent edits. Surface scope is recorded directly as in_scope or out_of_scope without a separate approval step. Workspace rules and explicit exclusions still apply. These tools do not execute target code or provide OS isolation.\n\n{}",
        beale_surfaces::for_mode(mode).guidance
    )
}

impl Server {
    fn surfaces_enabled(&self, workspace: &str) -> Result<bool> {
        Ok(self.inner.db.feature_enabled(beale_surfaces::FEATURE_ID)?
            && self.inner.db.extension_applies_to(
                "feature",
                beale_surfaces::FEATURE_ID,
                workspace,
            )?)
    }

    pub(super) fn surface_tools(&self, workspace: &str) -> Result<Vec<Value>> {
        if !self.surfaces_enabled(workspace)? {
            return Ok(Vec::new());
        }
        let mode = self.inner.db.registered_workspace_mode(workspace)?;
        let mut tools: Vec<_> = beale_surfaces::for_mode(mode).definitions.into_iter().map(|tool| {
            json!({"name":tool["name"],"description":tool["description"],"inputSchema":tool["parameters"],"_meta":{"beale/module":"surfaces"}})
        }).collect();
        for tool in &mut tools {
            let read_only = matches!(
                tool["name"].as_str(),
                Some(
                    GUIDANCE_TOOL
                        | "surface_query"
                        | "surface_get"
                        | "surface_history"
                        | "surface_threat_model_get"
                        | "research_map_query"
                        | "research_map_get"
                        | "research_map_history"
                )
            );
            tool["annotations"] = json!({"readOnlyHint":read_only,"openWorldHint":false});
        }
        tools.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(tools)
    }

    pub(super) fn surface_guidance(&self, workspace: &str) -> Result<String> {
        ensure!(
            self.surfaces_enabled(workspace)?,
            "research map is unavailable"
        );
        let mode = self.inner.db.registered_workspace_mode(workspace)?;
        Ok(guidance_for_mode(mode))
    }

    pub(super) fn execute_surface(
        &self,
        workspace: &str,
        name: &str,
        arguments: &Value,
        reviewed: bool,
    ) -> Result<String> {
        beale_surfaces::execute_with_references(
            &self.inner.workspaces,
            workspace,
            name,
            arguments,
            reviewed,
            self.inner.references.as_ref(),
        )
    }

    pub(super) fn read_surface_resource(&self, workspace: &str, uri: &str) -> Result<String> {
        let id = uri
            .strip_prefix("beale://research/surfaces/")
            .ok_or_else(|| anyhow::anyhow!("unknown research resource"))?;
        ensure!(
            id.strip_prefix('S')
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())),
            "invalid surface identity"
        );
        let mode = self.inner.db.registered_workspace_mode(workspace)?;
        let name = if mode == beale_contracts::workspace_mode::WorkspaceMode::Security {
            "surface_get"
        } else {
            "research_map_get"
        };
        self.require_tool(workspace, name)?;
        self.execute_surface(workspace, name, &json!({"id":id}), false)
    }
}
