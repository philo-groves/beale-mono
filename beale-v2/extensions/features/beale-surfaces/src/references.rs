use super::*;
use beale_contracts::evidence::{EvidenceKind, ObjectRef, ReferenceBinding, Resolution};
use beale_feature_api::ReferenceResolver;

fn collect(value: &Value, output: &mut Vec<ObjectRef>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect(item, output)),
        Value::Object(fields) => {
            if let (Some(kind), Some(reference)) = (
                fields.get("kind"),
                fields.get("reference").and_then(Value::as_str),
            ) && let Ok(kind) = serde_json::from_value::<EvidenceKind>(kind.clone())
                && matches!(
                    kind,
                    EvidenceKind::Artifact
                        | EvidenceKind::Surface
                        | EvidenceKind::Finding
                        | EvidenceKind::ThreatScenario
                        | EvidenceKind::Document
                )
            {
                output.push(ObjectRef {
                    kind,
                    reference: reference.into(),
                    revision: None,
                });
            }
            if let Some(Value::Array(ids)) = fields.get("related_finding_ids") {
                output.extend(ids.iter().filter_map(Value::as_str).map(|id| ObjectRef {
                    kind: EvidenceKind::Finding,
                    reference: id.into(),
                    revision: None,
                }));
            }
            for (key, value) in fields {
                if key != "lineage" {
                    collect(value, output);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn check(
    resolver: &dyn ReferenceResolver,
    workspace: &str,
    value: &Value,
    writing: bool,
) -> Result<Vec<ReferenceBinding>> {
    let mut objects = Vec::new();
    collect(value, &mut objects);
    ensure!(
        objects.len() <= 4096,
        ToolError::invalid("too many object references")
    );
    objects.sort_by_key(|o| (o.kind as u8, o.reference.clone()));
    objects.dedup();
    objects
        .into_iter()
        .map(|object| {
            if !writing && !object.valid() {
                return Ok(ReferenceBinding {
                    object,
                    resolution: Resolution::Missing,
                });
            }
            ensure!(
                object.valid(),
                ToolError::invalid("invalid object reference")
            );
            let resolution = resolver
                .resolve(workspace, &object)
                .map_err(|_| ToolError::rejected("reference owner unavailable"))?;
            ensure!(
                !writing || !matches!(resolution, Resolution::Missing | Resolution::Retired),
                ToolError::invalid("referenced object is missing or retired in this workspace")
            );
            Ok(ReferenceBinding { object, resolution })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Owner(Resolution);
    impl ReferenceResolver for Owner {
        fn resolve(
            &self,
            workspace: &str,
            object: &ObjectRef,
        ) -> std::result::Result<Resolution, String> {
            assert_eq!(workspace, "workspace-example");
            assert_eq!(object.reference, "F1");
            Ok(self.0.clone())
        }
    }
    #[test]
    fn finding_links_work_without_a_findings_dependency_and_distinguish_missing_from_disabled() {
        let value = json!({"scenario":{"related_finding_ids":["F1"],"related_claim_ids":["C1"]}});
        let available = check(
            &Owner(Resolution::Available {
                revision: 1,
                sha256: "a".repeat(64),
            }),
            "workspace-example",
            &value,
            true,
        )
        .unwrap();
        assert_eq!(available.len(), 1);
        assert_eq!(available[0].object.kind, EvidenceKind::Finding);
        assert!(
            check(
                &Owner(Resolution::Missing),
                "workspace-example",
                &value,
                true
            )
            .is_err()
        );
        assert!(
            check(
                &Owner(Resolution::Unavailable),
                "workspace-example",
                &value,
                true
            )
            .is_ok()
        );
        assert!(
            check(
                &Owner(Resolution::Missing),
                "workspace-example",
                &value,
                false
            )
            .is_ok()
        );
    }
}
