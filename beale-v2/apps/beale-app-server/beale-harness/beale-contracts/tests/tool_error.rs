use beale_contracts::tool_error::*;
use serde_json::json;

#[test]
fn typed_tool_rejections_round_trip_with_bounded_matching_feedback() {
    ToolError::invalid("é".repeat(MAX_TOOL_ERROR_BYTES / 2))
        .validate()
        .unwrap();
    assert!(
        ToolError::invalid("é".repeat(MAX_TOOL_ERROR_BYTES / 2 + 1))
            .validate()
            .is_err()
    );
    assert!(ToolError::invalid("").validate().is_err());
    assert!(
        serde_json::from_value::<ToolError>(json!({"code":"database_failure","message":"example"}))
            .is_err()
    );
    assert_eq!(
        arguments::<u32>(json!(-1)).unwrap_err().code,
        ToolErrorCode::InvalidArguments
    );
}
