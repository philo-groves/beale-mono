//! Bounded model-facing surface reads and per-record edits.
use super::*;
use beale_contracts::surfaces as wire;
use sha2::{Digest, Sha256};

pub(super) fn query(store: &WorkspaceStore, workspace: &str, args: &Value) -> Result<String> {
    let allowed = [
        "type_id",
        "scope",
        "scope_state",
        "text",
        "limit",
        "after_id",
        "map_revision",
        "parent_id",
        "roots_only",
        "include_relationships",
    ];
    ensure!(
        args.as_object()
            .is_some_and(|a| a.keys().all(|k| allowed.contains(&k.as_str()))),
        ToolError::invalid("unknown query argument")
    );
    let _legacy_scope_state = optional_text(args, "scope_state")?;
    let page = store.query_surfaces(
        workspace,
        wire::Query {
            limit: args
                .get("limit")
                .map(|v| beale_contracts::tool_error::arguments::<u32>(v.clone()))
                .transpose()?
                .unwrap_or(50),
            after_id: optional_text(args, "after_id")?.unwrap_or("").into(),
            map_revision: args
                .get("map_revision")
                .map(|v| beale_contracts::tool_error::arguments::<u64>(v.clone()))
                .transpose()?
                .unwrap_or(0),
            text: optional_text(args, "text")?.unwrap_or("").into(),
            type_id: optional_text(args, "type_id")?.unwrap_or("").into(),
            scope: optional_text(args, "scope")?.unwrap_or("").into(),
            // Accept the retired filter from older clients without filtering the map.
            scope_state: String::new(),
            parent_id: optional_text(args, "parent_id")?.unwrap_or("").into(),
            roots_only: args
                .get("roots_only")
                .map(|v| beale_contracts::tool_error::arguments::<bool>(v.clone()))
                .transpose()?
                .unwrap_or(false),
            include_relationships: args
                .get("include_relationships")
                .map(|v| beale_contracts::tool_error::arguments::<bool>(v.clone()))
                .transpose()?
                .unwrap_or(false),
        },
    )?;
    let surfaces = page
        .records
        .iter()
        .filter_map(|r| {
            r.surface.as_ref().map(|s| {
                let mut v = surface_json(s, false);
                v["surface_revision"] = json!(r.revision);
                v
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"revision":page.map_revision,"map_revision":page.map_revision,"surfaces":surfaces,"next_after_id":page.next_after_id,"total_active":page.total_active}).to_string())
}
pub(super) fn get(store: &WorkspaceStore, workspace: &str, id: &str) -> Result<String> {
    let page = store.get_surfaces(workspace, &[id.into()])?;
    let row = page
        .records
        .first()
        .context(ToolError::missing("surface not found"))?;
    Ok(json!({"surface":surface_json(row.surface.as_ref().context("surface missing")?,false),"deleted":row.retired,"surface_revision":row.revision,"workspace_surfaces_revision":page.map_revision}).to_string())
}
pub(super) fn history(store: &WorkspaceStore, workspace: &str, args: &Value) -> Result<String> {
    ensure!(
        args.as_object().is_some_and(|a| a
            .keys()
            .all(|k| ["id", "after_revision", "limit"].contains(&k.as_str()))),
        ToolError::invalid("unknown history argument")
    );
    let id = required(args, "id")?;
    let page = store.surface_history(
        workspace,
        wire::HistoryQuery {
            id: id.into(),
            after_revision: args
                .get("after_revision")
                .map(|v| beale_contracts::tool_error::arguments::<u64>(v.clone()))
                .transpose()?
                .unwrap_or(0),
            limit: args
                .get("limit")
                .map(|v| beale_contracts::tool_error::arguments::<u32>(v.clone()))
                .transpose()?
                .unwrap_or(50),
        },
    )?;
    let surface = WorkspaceSurface {
        lineage: page.revisions,
        ..Default::default()
    };
    Ok(json!({"surface_id":id,"lineage":surface_json(&surface,true)["lineage"],"next_after_revision":page.next_after_revision}).to_string())
}
pub(super) fn edit(
    store: &WorkspaceStore,
    workspace: &str,
    args: &Value,
    reviewed: bool,
    create: bool,
) -> Result<String> {
    let operation_id = optional_text(args, "operation_id")?
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    // Preserve receipt fingerprints for retries created before review-state retirement.
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(
            &json!({"arguments":args,"reviewed":reviewed})
        )?)
    );
    if let Some(page) = store.replay_surface_tool(workspace, &operation_id, &fingerprint)? {
        return result(page);
    }
    let prior = if create {
        None
    } else {
        Some(store.get_surfaces(workspace, &[required(args, "id")?.into()])?)
    };
    let row = prior.as_ref().and_then(|p| p.records.first());
    ensure!(
        row.is_none_or(|r| !r.retired),
        ToolError::missing("surface retired")
    );
    let old = row.and_then(|r| r.surface.as_ref());
    let previous = old.and_then(|s| s.definition.clone());
    let updated = definition(args.get("definition"), previous)?;
    if let Some(hint) = beale_workspaces::surface_definition_hint(&updated) {
        bail!(ToolError::invalid(hint));
    }
    let expected = if create {
        0
    } else {
        args.get("expected_surface_revision")
            .and_then(Value::as_u64)
            .context(ToolError::invalid("expected_surface_revision is required"))?
    };
    let page = store.mutate_surfaces_for_tool(
        workspace,
        wire::Mutate {
            operation_id,
            mutations: vec![wire::Mutation {
                surface: Some(WorkspaceSurfaceInput {
                    id: old.map(|s| s.id.clone()).unwrap_or_default(),
                    definition: Some(updated),
                    relationships: relationships(
                        args.get("relationships"),
                        old.map(|s| s.relationships.clone()).unwrap_or_default(),
                    )?,
                }),
                expected_surface_revision: expected,
                parent_id: optional_text(args, "parent_id")?.map(str::to_owned),
                retire: false,
            }],
        },
        &fingerprint,
    )?;
    result(page)
}
fn result(page: wire::Page) -> Result<String> {
    let record = page.records.first().context("saved surface missing")?;
    let mut output = surface_json(
        record.surface.as_ref().context("saved surface missing")?,
        false,
    );
    output["surface_revision"] = json!(record.revision);
    output["workspace_surfaces_revision"] = json!(page.map_revision);
    Ok(output.to_string())
}

pub(super) fn workset(store: &WorkspaceStore, workspace: &str, args: &Value) -> Result<String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        workset_id: String,
        action: String,
        #[serde(default)]
        after_number: u64,
        #[serde(default)]
        limit: u32,
        #[serde(default)]
        completed_ids: Vec<String>,
    }
    let args: Args = beale_contracts::tool_error::arguments(args.clone())?;
    let page = store.surface_workset(
        workspace,
        wire::WorksetCommand {
            workset_id: args.workset_id,
            action: args.action,
            after_number: args.after_number,
            limit: args.limit,
            completed_ids: args.completed_ids,
        },
    )?;
    Ok(json!({"workset_id":page.workset_id,"map_revision":page.map_revision,"items":page.items.into_iter().map(|i|json!({"surface_id":i.surface_id,"observed_revision":i.observed_revision,"completed":i.completed})).collect::<Vec<_>>(),"next_after_number":page.next_after_number,"total":page.total,"completed":page.completed}).to_string())
}
