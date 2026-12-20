use super::*;
use beale_contracts::workspace_mode::WorkspaceMode;
pub fn for_mode(mode: WorkspaceMode) -> beale_feature_api::FeatureProfile {
    if mode == WorkspaceMode::Security {
        return beale_feature_api::FeatureProfile {
            name: FEATURE_NAME,
            use_case: FEATURE.use_case,
            guidance: PROMPT_EXTENSION,
            definitions: definitions(),
        };
    }
    let mut tools = definitions()
        .into_iter()
        .enumerate()
        .filter_map(|(index, tool)| (!(4..7).contains(&index)).then_some(tool))
        .collect::<Vec<_>>();
    for (tool, name) in tools.iter_mut().zip([
        "research_map_query",
        "research_map_get",
        "research_map_add",
        "research_map_edit",
        "research_map_history",
        "research_map_workset",
    ]) {
        tool["name"] = json!(name);
        tool["description"] = json!(match name {
            "research_map_query" => "Query the research map by type, inclusion scope, or text.",
            "research_map_get" =>
                "Read a research entity, question, relationships and surface_revision for edits.",
            "research_map_add" =>
                "Add a research entity or exploration question with cited relationships. Inclusion in the research map is not evidence of truth or permission to access restricted resources.",
            "research_map_history" => "Read paginated history for a research entity.",
            "research_map_workset" =>
                "Create, page, or mark a stable coverage set of research entities despite concurrent edits.",
            _ =>
                "Edit a research entity or question at the observed surface_revision. Preserve evidence and precise symbols; omitted fields remain unchanged.",
        });
        if let Some(definition) = tool.pointer_mut("/parameters/properties/definition") {
            definition["properties"]["type_id"]["description"] = json!(format!(
                "Types for {}: {}. Also accepts documentation, other and custom.*. Use a question node for {}.",
                mode.label(),
                mode.map_types().join(", "),
                mode.question_label()
            ));
            definition["properties"]["locator"]["properties"]["kind"]["description"] = json!(
                "Use freeform for exact symbols, transcriptions, claims and entity identifiers; url for sources, repository_path for local research inputs."
            );
            definition["properties"]["scope"]["description"] = json!(
                "Research inclusion, independent of source reliability or access authorization."
            );
            definition["properties"]["research_question"] = json!({"anyOf":[{"type":"null"},{"type":"object","properties":{"question":{"type":"string"},"assumptions":{"type":"array","items":{"type":"string"},"maxItems":32},"alternatives":{"type":"array","items":{"type":"string"},"maxItems":32},"validation_plan":{"type":"string"}},"required":["question","assumptions","alternatives","validation_plan"],"additionalProperties":false}]});
        }
        if let Some(relationships) =
            tool.pointer_mut("/parameters/properties/relationships/items/properties/type_id")
        {
            relationships["description"] = json!(format!(
                "Suggested relationships: {}. A relationship records a claim and its provenance, not automatic corroboration or proof.",
                mode.map_relations().join(", ")
            ));
        }
    }
    beale_feature_api::FeatureProfile {
        name: "Research Map",
        use_case: "Map the domain's entities, dependencies, sources and exploration questions.",
        guidance: "## Research Map\n\nUse research_map tools for domain entities and evidence-linked relationships. A research_question records a question, assumptions, alternatives and validation plan; it is not an established conclusion. Keep inclusion scope distinct from evidential support and access authorization. Preserve exact transcriptions and symbols. Use Findings for assessed conclusions; graph links alone do not prove them.",
        definitions: tools,
    }
}
