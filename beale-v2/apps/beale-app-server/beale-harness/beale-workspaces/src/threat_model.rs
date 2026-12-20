#[cfg(test)]
use super::write_new;
use super::{StoredEvidence, WorkspaceError, evidence_dto, valid_text, validate_evidence_refs};
use beale_contracts::v1::{
    SurfaceThreatDisposition, SurfaceThreatScenario, UpdateWorkspaceSurfaceThreatModelRequest,
    WorkspaceSurfaceThreatModel,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path};
#[cfg(test)]
use uuid::Uuid;

const MAX_BYTES: usize = 4_000_000;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredThreatModel {
    schema_version: u32,
    pub surface_id: String,
    pub revision: u64,
    scenarios: Vec<StoredScenario>,
    pub next_scenario_number: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surface_receipts: Vec<super::surface_operations::SurfaceReceipt>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredScenario {
    id: String,
    title: String,
    attacker_position: String,
    preconditions: Vec<String>,
    suspected_failure: String,
    invariant_at_risk: String,
    potential_impact: String,
    validation_question: String,
    evidence_refs: Vec<StoredEvidence>,
    disposition: i32,
    disposition_reason: String,
    related_claim_ids: Vec<String>,
    #[serde(default)]
    related_finding_ids: Vec<String>,
}

pub(super) fn empty(surface_id: &str) -> StoredThreatModel {
    StoredThreatModel {
        schema_version: 2,
        surface_id: surface_id.into(),
        revision: 1,
        scenarios: Vec::new(),
        next_scenario_number: 1,
        surface_receipts: Vec::new(),
    }
}

pub(super) fn dto(model: &StoredThreatModel) -> WorkspaceSurfaceThreatModel {
    WorkspaceSurfaceThreatModel {
        surface_id: model.surface_id.clone(),
        revision: model.revision,
        scenarios: model
            .scenarios
            .iter()
            .map(|item| SurfaceThreatScenario {
                id: item.id.clone(),
                title: item.title.clone(),
                attacker_position: item.attacker_position.clone(),
                preconditions: item.preconditions.clone(),
                suspected_failure: item.suspected_failure.clone(),
                invariant_at_risk: item.invariant_at_risk.clone(),
                potential_impact: item.potential_impact.clone(),
                validation_question: item.validation_question.clone(),
                evidence_refs: item
                    .evidence_refs
                    .iter()
                    .cloned()
                    .map(evidence_dto)
                    .collect(),
                disposition: item.disposition,
                disposition_reason: item.disposition_reason.clone(),
                related_claim_ids: item.related_claim_ids.clone(),
                related_finding_ids: item.related_finding_ids.clone(),
            })
            .collect(),
        next_scenario_number: model.next_scenario_number,
    }
}

pub(super) fn valid_id(id: &str, prefix: char) -> bool {
    id.strip_prefix(prefix).is_some_and(|suffix| {
        !suffix.starts_with('0')
            && !suffix.is_empty()
            && suffix.bytes().all(|byte| byte.is_ascii_digit())
            && suffix.parse::<u64>().is_ok_and(|number| number > 0)
    })
}

pub(super) fn validate(
    surface_id: &str,
    revision: u64,
    request: UpdateWorkspaceSurfaceThreatModelRequest,
    previous: Option<&StoredThreatModel>,
) -> Result<StoredThreatModel, WorkspaceError> {
    if revision < 2 || request.scenarios.len() > 256 {
        return Err(WorkspaceError::Invalid);
    }
    let mut ids = HashSet::new();
    let scenarios = request
        .scenarios
        .into_iter()
        .map(|item| {
            if !valid_id(&item.id, 'T')
                || !ids.insert(item.id.clone())
                || !valid_text(&item.title, 200, false)
                || !valid_text(&item.attacker_position, 1_000, true)
                || item.preconditions.len() > 16
                || item
                    .preconditions
                    .iter()
                    .any(|value| !valid_text(value, 1_000, true))
                || !valid_text(&item.suspected_failure, 2_000, true)
                || !valid_text(&item.invariant_at_risk, 2_000, true)
                || !valid_text(&item.potential_impact, 2_000, true)
                || !valid_text(&item.validation_question, 2_000, true)
                || item.related_finding_ids.len() > 32
                || item.related_finding_ids.iter().any(|id| !valid_id(id, 'F'))
                || item
                    .related_finding_ids
                    .iter()
                    .collect::<HashSet<_>>()
                    .len()
                    != item.related_finding_ids.len()
                || item.related_claim_ids.len() > 32
                || item.related_claim_ids.iter().any(|id| !valid_id(id, 'C'))
                || item.related_claim_ids.iter().collect::<HashSet<_>>().len()
                    != item.related_claim_ids.len()
            {
                return Err(WorkspaceError::Invalid);
            }
            let dismissed = match SurfaceThreatDisposition::try_from(item.disposition) {
                Ok(SurfaceThreatDisposition::Open) => false,
                Ok(SurfaceThreatDisposition::Dismissed) => true,
                _ => return Err(WorkspaceError::Invalid),
            };
            if (dismissed && !valid_text(&item.disposition_reason, 2_000, true))
                || (!dismissed && !item.disposition_reason.is_empty())
            {
                return Err(WorkspaceError::Invalid);
            }
            Ok(StoredScenario {
                id: item.id,
                title: item.title.trim().to_owned(),
                attacker_position: item.attacker_position.trim().to_owned(),
                preconditions: item
                    .preconditions
                    .into_iter()
                    .map(|value| value.trim().to_owned())
                    .collect(),
                suspected_failure: item.suspected_failure.trim().to_owned(),
                invariant_at_risk: item.invariant_at_risk.trim().to_owned(),
                potential_impact: item.potential_impact.trim().to_owned(),
                validation_question: item.validation_question.trim().to_owned(),
                evidence_refs: validate_evidence_refs(item.evidence_refs)?,
                disposition: item.disposition,
                disposition_reason: item.disposition_reason.trim().to_owned(),
                related_claim_ids: item.related_claim_ids,
                related_finding_ids: item.related_finding_ids,
            })
        })
        .collect::<Result<Vec<_>, WorkspaceError>>()?;
    let maximum = ids
        .iter()
        .filter_map(|id| id[1..].parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let next_scenario_number = previous.map_or(1, |item| item.next_scenario_number).max(
        maximum
            .checked_add(1)
            .ok_or(WorkspaceError::Internal("scenario ID overflow"))?,
    );
    Ok(StoredThreatModel {
        schema_version: 2,
        surface_id: surface_id.to_owned(),
        revision,
        scenarios,
        next_scenario_number,
        surface_receipts: previous.map_or_else(Vec::new, |old| old.surface_receipts.clone()),
    })
}

pub(super) fn from_export(
    model: WorkspaceSurfaceThreatModel,
) -> Result<StoredThreatModel, WorkspaceError> {
    if !valid_id(&model.surface_id, 'S') || model.revision < 2 || model.next_scenario_number == 0 {
        return Err(WorkspaceError::Invalid);
    }
    let mut seed = empty(&model.surface_id);
    seed.next_scenario_number = model.next_scenario_number;
    let validated = validate(
        &model.surface_id,
        model.revision,
        UpdateWorkspaceSurfaceThreatModelRequest {
            expected_revision: model.revision - 1,
            scenarios: model.scenarios,
        },
        Some(&seed),
    )?;
    if validated.next_scenario_number != model.next_scenario_number {
        return Err(WorkspaceError::Invalid);
    }
    Ok(validated)
}

pub(super) fn model_path(
    directory: &Path,
    surface_id: &str,
) -> Result<std::path::PathBuf, WorkspaceError> {
    if super::surface_number(surface_id).is_none() {
        return Err(WorkspaceError::Invalid);
    }
    Ok(directory
        .join(".beale")
        .join("surface-threat-models")
        .join(format!("{surface_id}.json")))
}

pub(super) fn read(
    directory: &Path,
    surface_id: &str,
) -> Result<Option<StoredThreatModel>, WorkspaceError> {
    let path = model_path(directory, surface_id)?;
    let metadata = fs::symlink_metadata(directory.join(".beale"))
        .map_err(|_| WorkspaceError::Internal("inspect workspace metadata directory"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(WorkspaceError::Invalid);
    }
    let parent = path.parent().ok_or(WorkspaceError::Invalid)?;
    match fs::symlink_metadata(parent) {
        Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
            return Err(WorkspaceError::Invalid);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(WorkspaceError::Internal("inspect threat model directory")),
    }
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            return Err(WorkspaceError::Invalid);
        }
        Ok(metadata) if metadata.len() > MAX_BYTES as u64 => {
            return Err(WorkspaceError::Internal("threat model exceeds size limit"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(WorkspaceError::Internal("inspect threat model file")),
    }
    let bytes = fs::read(path).map_err(|_| WorkspaceError::Internal("read threat model"))?;
    if bytes.len() > MAX_BYTES {
        return Err(WorkspaceError::Internal("threat model exceeds size limit"));
    }
    let model: StoredThreatModel = serde_json::from_slice(&bytes)
        .map_err(|_| WorkspaceError::Internal("decode threat model"))?;
    if !matches!(model.schema_version, 1 | 2)
        || model.surface_id != surface_id
        || model.revision < 2
        || model.next_scenario_number == 0
    {
        return Err(WorkspaceError::Internal("invalid threat model header"));
    }
    super::surface_operations::validate_receipts(&model.surface_receipts)?;
    let loaded = dto(&model);
    let validated = validate(
        surface_id,
        model.revision,
        UpdateWorkspaceSurfaceThreatModelRequest {
            expected_revision: model.revision - 1,
            scenarios: loaded.scenarios,
        },
        Some(&model),
    )
    .map_err(|_| WorkspaceError::Internal("invalid threat model"))?;
    if model.next_scenario_number != validated.next_scenario_number {
        return Err(WorkspaceError::Internal("invalid threat model counter"));
    }
    Ok(Some(model))
}

#[cfg(test)]
pub(super) fn write(directory: &Path, model: &StoredThreatModel) -> Result<(), WorkspaceError> {
    let path = model_path(directory, &model.surface_id)?;
    let metadata_dir = directory.join(".beale");
    let metadata = fs::symlink_metadata(&metadata_dir)
        .map_err(|_| WorkspaceError::Internal("inspect workspace metadata directory"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(WorkspaceError::Invalid);
    }
    let parent = path.parent().ok_or(WorkspaceError::Invalid)?;
    match fs::symlink_metadata(parent) {
        Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
            return Err(WorkspaceError::Invalid);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::create_dir(parent)
            .map_err(|_| WorkspaceError::Internal("create threat model directory"))?,
        Err(_) => return Err(WorkspaceError::Internal("inspect threat model directory")),
    }
    let mut bytes = serde_json::to_vec_pretty(model)
        .map_err(|_| WorkspaceError::Internal("encode threat model"))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        return Err(WorkspaceError::Invalid);
    }
    let temp = parent.join(format!("update-{}.tmp", Uuid::new_v4()));
    if let Err(error) = write_new(&temp, &bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if fs::rename(&temp, &path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(WorkspaceError::Internal("replace threat model"));
    }
    super::sync_directory(parent)
}

#[cfg(test)]
mod schema_tests {
    use super::*;

    #[test]
    fn finding_links_roundtrip_while_legacy_claims_keep_their_identity() {
        let scenario = SurfaceThreatScenario {
            id: "T1".into(),
            title: "Synthetic scenario".into(),
            attacker_position: "Example caller".into(),
            suspected_failure: "Synthetic failure".into(),
            invariant_at_risk: "Example invariant".into(),
            potential_impact: "Example impact".into(),
            validation_question: "Does the synthetic case hold?".into(),
            disposition: SurfaceThreatDisposition::Open as i32,
            related_claim_ids: vec!["C1".into()],
            related_finding_ids: vec!["F1".into()],
            ..Default::default()
        };
        let model = validate(
            "S1",
            2,
            UpdateWorkspaceSurfaceThreatModelRequest {
                expected_revision: 1,
                scenarios: vec![scenario.clone()],
            },
            None,
        )
        .unwrap();
        let encoded = serde_json::to_value(&model).unwrap();
        let decoded: StoredThreatModel = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(dto(&decoded).scenarios[0], scenario);
        let mut legacy = encoded;
        legacy["schemaVersion"] = serde_json::json!(1);
        legacy["scenarios"][0]
            .as_object_mut()
            .unwrap()
            .remove("relatedFindingIds");
        let legacy: StoredThreatModel = serde_json::from_value(legacy).unwrap();
        assert_eq!(dto(&legacy).scenarios[0].related_claim_ids, vec!["C1"]);
        assert!(dto(&legacy).scenarios[0].related_finding_ids.is_empty());
        let mut invalid = scenario;
        invalid.related_finding_ids = vec!["C1".into()];
        assert!(
            validate(
                "S1",
                2,
                UpdateWorkspaceSurfaceThreatModelRequest {
                    expected_revision: 1,
                    scenarios: vec![invalid]
                },
                None
            )
            .is_err()
        );
    }
}
