use beale_contracts::runner::*;
#[test]
fn execution_authorization_is_versioned_bounded_and_roundtrips() {
    let mut frame = Frame {
        version: VERSION,
        message_id: "message-example".into(),
        body: Request::AuthorizeExecution(Operation {
            context: OperationContext {
                lease: Lease {
                    assignment_id: "assignment-example".into(),
                    epoch: 1,
                },
                operation_id: "operation-example".into(),
                config_revision: 1,
            },
            payload: ExecutionAuthorization {
                execution_id: "execution-example".into(),
            },
        }),
    };
    assert_eq!(
        decode_request(&serde_json::to_vec(&frame).unwrap()).unwrap(),
        frame
    );
    frame.version.minor -= 1;
    assert!(decode_request(&serde_json::to_vec(&frame).unwrap()).is_err());
    frame.version = VERSION;
    if let Request::AuthorizeExecution(ref mut op) = frame.body {
        op.payload.execution_id = "x".repeat(257);
    }
    assert!(decode_request(&serde_json::to_vec(&frame).unwrap()).is_err());
}
