use beale_contracts::v1::{FleetAppServerDescriptor, SubmitSessionTurnRequest};
use prost::Message;

#[test]
fn retired_execution_fields_are_ignored_and_not_emitted() {
    let request = SubmitSessionTurnRequest {
        workspace_id: "workspace-example".into(),
        model: "example-model".into(),
        prompt: "Review the synthetic example.".into(),
        ..Default::default()
    };
    let canonical = request.encode_to_vec();
    let mut older = canonical.clone();
    // Reserved request tags: a former definition ID and concurrency limit.
    older.extend_from_slice(&[0x62, 0x07]);
    older.extend_from_slice(b"example");
    older.extend_from_slice(&[0x88, 0x01, 0x04]);
    let decoded = SubmitSessionTurnRequest::decode(older.as_slice()).unwrap();
    assert_eq!(decoded, request);
    assert_eq!(decoded.encode_to_vec(), canonical);

    // Reserved descriptor tag 10 previously advertised a container backend.
    let descriptor = FleetAppServerDescriptor::decode([0x50, 0x01].as_slice()).unwrap();
    assert!(descriptor.encode_to_vec().is_empty());
}
