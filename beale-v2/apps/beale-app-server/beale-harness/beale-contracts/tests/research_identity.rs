use beale_contracts::{evidence::*, v1::*};
use prost::Message;
use serde_json::json;

#[test]
fn snapshots_and_finding_links_roundtrip_without_reinterpreting_legacy_claims() {
    let snapshot = TargetSnapshot {
        kind: "repository_commit".into(),
        locator: "https://example.test/repo".into(),
        version: "a".repeat(40),
        environment: "Synthetic configuration".into(),
        observed_at_ms: 1,
    };
    assert!(snapshot.valid());
    let definition = SurfaceDefinition {
        target_snapshots: vec![snapshot.clone()],
        ..Default::default()
    };
    let decoded = SurfaceDefinition::decode(definition.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.target_snapshots, vec![snapshot.clone()]);
    let mut invalid = snapshot;
    invalid.version = "main".into();
    assert!(!invalid.valid());
    let scenario = SurfaceThreatScenario {
        related_claim_ids: vec!["C1".into()],
        related_finding_ids: vec!["F1".into()],
        ..Default::default()
    };
    let decoded = SurfaceThreatScenario::decode(scenario.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.related_claim_ids, vec!["C1"]);
    assert_eq!(decoded.related_finding_ids, vec!["F1"]);
    let reference: EvidenceRef =
        serde_json::from_value(json!({"kind":"tool_call","ref":"tool-example"})).unwrap();
    assert_eq!(
        serde_json::to_value(reference).unwrap()["reference"],
        "tool-example"
    );
}
