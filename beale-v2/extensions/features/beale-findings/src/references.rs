//! Optional object owners are consulted only through the host bridge.
use super::*;
use beale_contracts::evidence::{EvidenceKind, ObjectRef, ReferenceBinding, Resolution};

pub(super) fn resolve(context: &ToolContext<'_>, object: &ObjectRef) -> Result<Resolution> {
    ensure!(
        object.valid(),
        ToolError::invalid("invalid object reference")
    );
    match context.references {
        Some(resolver) => resolver
            .resolve(context.workspace_id, object)
            .map_err(|_| ToolError::rejected("reference owner could not be read").into()),
        None => Ok(Resolution::Unavailable),
    }
}

pub(crate) fn objects(finding: &Finding) -> Vec<ObjectRef> {
    let status = finding.status();
    let mut objects = finding.related_objects.clone();
    objects.extend(finding.surface_ids.iter().map(|id| ObjectRef {
        kind: EvidenceKind::Surface,
        reference: id.clone(),
        revision: None,
    }));
    let evidence = [
        finding
            .state
            .validated
            .as_ref()
            .and_then(|v| v.evidence_refs.as_deref()),
        finding
            .state
            .screened
            .as_ref()
            .filter(|_| matches!(status, Status::Screened | Status::Reported))
            .and_then(|v| v.evidence_refs.as_deref()),
        finding
            .state
            .reported
            .as_ref()
            .filter(|_| status == Status::Reported)
            .and_then(|v| v.evidence_refs.as_deref()),
        finding
            .root_cause
            .as_ref()
            .map(|v| v.evidence_refs.as_slice()),
        finding
            .attack_path
            .as_ref()
            .map(|v| v.evidence_refs.as_slice()),
    ];
    for reference in evidence.into_iter().flatten().flatten() {
        if matches!(
            reference.kind,
            EvidenceKind::Surface
                | EvidenceKind::Artifact
                | EvidenceKind::Finding
                | EvidenceKind::ThreatScenario
                | EvidenceKind::Document
        ) {
            objects.push(ObjectRef {
                kind: reference.kind,
                reference: reference.reference.clone(),
                revision: None,
            });
        }
    }
    objects.sort_by_key(|v| (v.kind as u8, v.reference.clone(), v.revision));
    objects.dedup();
    objects
}

pub(super) fn bind(
    context: &ToolContext<'_>,
    objects: Vec<ObjectRef>,
) -> Result<Vec<ReferenceBinding>> {
    objects
        .into_iter()
        .map(|object| {
            let resolution = resolve(context, &object)?;
            ensure!(
                !matches!(resolution, Resolution::Missing | Resolution::Retired),
                ToolError::invalid("referenced object is missing or retired in this workspace")
            );
            if let Resolution::Available { revision, .. } = &resolution {
                ensure!(
                    object.revision.is_none_or(|expected| expected == *revision),
                    ToolError::conflict("referenced object revision changed")
                );
            }
            Ok(ReferenceBinding { object, resolution })
        })
        .collect()
}

pub(super) fn validate_links(context: &ToolContext<'_>, finding: &Finding) -> Result<()> {
    let references = objects(finding);
    ensure!(
        !references
            .iter()
            .any(|o| o.kind == EvidenceKind::Finding && o.reference == finding.id),
        ToolError::invalid("a finding cannot reference itself")
    );
    bind(context, references).map(|_| ())
}

pub(super) fn validate_evidence_links(
    context: &ToolContext<'_>,
    evidence: &[findings::EvidenceRef],
) -> Result<()> {
    bind(
        context,
        evidence
            .iter()
            .filter(|r| {
                matches!(
                    r.kind,
                    EvidenceKind::Surface
                        | EvidenceKind::Artifact
                        | EvidenceKind::Finding
                        | EvidenceKind::ThreatScenario
                        | EvidenceKind::Document
                )
            })
            .map(|r| ObjectRef {
                kind: r.kind,
                reference: r.reference.clone(),
                revision: None,
            })
            .collect(),
    )
    .map(|_| ())
}

pub(super) fn capture(context: &ToolContext<'_>, finding: &mut Finding) -> Result<()> {
    validate_links(context, finding)?;
    finding.reference_bindings = bind(context, objects(finding))?;
    refresh(context, finding)
}

pub(super) fn refresh(context: &ToolContext<'_>, finding: &mut Finding) -> Result<()> {
    use findings::Applicability;
    let active = objects(finding);
    let mut state = if active.iter().any(|object| {
        !finding
            .reference_bindings
            .iter()
            .any(|b| &b.object == object)
    }) {
        Applicability::Unchecked
    } else {
        Applicability::Current
    };
    for binding in finding
        .reference_bindings
        .iter()
        .filter(|b| active.contains(&b.object))
        .chain(
            finding
                .state
                .reported
                .as_ref()
                .filter(|_| finding.status() == Status::Reported)
                .into_iter()
                .flat_map(|r| &r.artifact_bindings),
        )
    {
        let current = resolve(context, &binding.object)?;
        match current {
            Resolution::Unavailable if state != Applicability::NeedsReview => {
                state = Applicability::Unavailable
            }
            Resolution::Unavailable => {}
            _ if current != binding.resolution => state = Applicability::NeedsReview,
            _ => {}
        }
    }
    finding.applicability = state;
    Ok(())
}
