use super::*;
pub const DETAILS: &str = "findings_update_details";
pub const CANDIDATE: &str = "findings_update_candidate";
pub const VALIDATION: &str = "findings_update_validation";
pub const SCREENING: &str = "findings_update_screening";
pub const REPORT: &str = "findings_update_report";
pub const HISTORY: &str = "findings_history";
const PATCHES: &[(&str, &str, &str, &[&str])] = &[
    (
        DETAILS,
        "finding",
        "Revise finding metadata, root cause, attack path or remediation.",
        &[
            "title",
            "summary",
            "surface_ids",
            "target_snapshots",
            "related_objects",
            "root_cause",
            "attack_path",
            "remediation",
        ],
    ),
    (
        CANDIDATE,
        "candidate",
        "Revise the candidate hypothesis, provisional impact/reachability scores, and supporting references.",
        &[
            "hypothesis",
            "impact_score",
            "reachability_score",
            "evidence_refs",
        ],
    ),
    (
        VALIDATION,
        "validated",
        "Record validation observations, methods, limitations and evidence. This drafts validation; it does not complete it.",
        &[
            "attacker_control",
            "violated_invariant",
            "observed_behavior",
            "impact",
            "validation_method",
            "validation_description",
            "validation_result",
            "validation_limitations",
            "counter_evidence",
            "evidence_refs",
        ],
    ),
    (
        SCREENING,
        "screened",
        "Record validation, known-issue and scope reviews plus impact/reachability scores. Requires completed validation; use findings_complete_state after drafting.",
        &[
            "validation_review",
            "known_issue_review",
            "scope_review",
            "impact_score",
            "reachability_score",
            "evidence_refs",
        ],
    ),
    (
        REPORT,
        "reported",
        "Record a triage-facing PoC and report reference after completed screening. Use findings_complete_state to complete reporting.",
        &[
            "poc_steps",
            "poc_result",
            "poc_portability_notes",
            "poc_artifact_refs",
            "report_reference",
            "evidence_refs",
        ],
    ),
];
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    id: String,
    expected_revision: u64,
    patch: serde_json::Map<String, Value>,
    reason: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    id: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    id: String,
    offset: u32,
}

pub(super) fn definitions(base: Vec<Value>) -> Vec<Value> {
    let mut output = vec![];
    for mut tool in base {
        if tool["name"] == UPDATE {
            for (name, _, description, fields) in PATCHES {
                let mut patch = tool["parameters"]["properties"]["patch"].clone();
                patch.as_object_mut().unwrap().remove("description");
                patch["minProperties"] = json!(1);
                patch["properties"]
                    .as_object_mut()
                    .unwrap()
                    .retain(|key, _| fields.contains(&key.as_str()));
                output.push(json!({"type":"function","name":name,"description":format!("{description} Supply the current finding revision and a reason; omitted fields remain unchanged."),"parameters":{"type":"object","properties":{"id":{"type":"string"},"expected_revision":{"type":"integer","minimum":1},"patch":patch,"reason":{"type":"string"}},"required":["id","expected_revision","patch","reason"],"additionalProperties":false}}));
            }
        } else {
            if tool["name"] == READ {
                tool["description"] = json!(
                    "Read the current finding, state and revision. Use findings_history for previous revisions."
                );
                tool["parameters"]["properties"]
                    .as_object_mut()
                    .unwrap()
                    .remove("history_offset");
                output.push(json!({"type":"function","name":HISTORY,"description":"Read one newest-first finding revision. Start with offset 0 and advance using the returned history pagination.","parameters":{"type":"object","properties":{"id":{"type":"string"},"offset":{"type":"integer","minimum":0}},"required":["id","offset"],"additionalProperties":false}}));
            }
            output.push(tool);
        }
    }
    output
}
pub(super) fn execute(
    db: &impl FindingStore,
    context: &ToolContext<'_>,
    name: &str,
    args: &Value,
) -> Result<String> {
    ensure!(is_tool(name), ToolError::invalid("unknown findings tool"));
    if name == REOPEN {
        let request: findings::ReopenCommand = input(args.clone())?;
        ensure!(
            beale_contracts::evidence::numbered_id(&request.id, 'F')
                && request.expected_revision > 0
                && !request.reason.trim().is_empty()
                && request.reason.len() <= 1000,
            ToolError::invalid("invalid reopening request")
        );
        return execute_impl(db, context, name, &serde_json::to_value(request)?);
    }
    if let Some((_, state, _, fields)) = PATCHES.iter().find(|(tool, _, _, _)| *tool == name) {
        let request: Update = input(args.clone())?;
        ensure!(
            !request.patch.is_empty()
                && request
                    .patch
                    .keys()
                    .all(|key| fields.contains(&key.as_str())),
            ToolError::invalid("patch contains fields for another finding state")
        );
        return execute_impl(
            db,
            context,
            UPDATE,
            &json!({"id":request.id,"expected_revision":request.expected_revision,"state":state,"patch":request.patch,"reason":request.reason}),
        );
    }
    if name == READ {
        let request: Read = input(args.clone())?;
        return execute_impl(db, context, READ, &json!({"id":request.id}));
    }
    if name == HISTORY {
        let request: History = input(args.clone())?;
        return execute_impl(
            db,
            context,
            READ,
            &json!({"id":request.id,"history_offset":request.offset}),
        );
    }
    execute_impl(db, context, name, args)
}
