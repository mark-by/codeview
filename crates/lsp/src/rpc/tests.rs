use serde_json::json;

use super::*;

#[test]
fn decodes_typed_result() -> Result<(), RequestError> {
    let value = json!({"jsonrpc": "2.0", "id": 1, "result": {"answer": 42}});

    let result: Value = decode_response(&value)?;

    assert_eq!(result, json!({"answer": 42}));
    Ok(())
}

#[test]
fn decodes_remote_error_with_code_and_message() {
    let value = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "error": {"code": -32800, "message": "cancelled"}
    });

    assert!(matches!(
        decode_response::<Value>(&value),
        Err(RequestError::Remote { code: -32800, message }) if message == "cancelled"
    ));
}

#[test]
fn rejects_incomplete_error_objects() {
    for value in [
        json!({"error": {"message": "missing code"}}),
        json!({"error": {"code": -1}}),
    ] {
        assert!(matches!(
            decode_response::<Value>(&value),
            Err(RequestError::InvalidResponse(_))
        ));
    }
}

#[test]
fn rejects_missing_or_mistyped_result() {
    assert!(matches!(
        decode_response::<Value>(&json!({"jsonrpc": "2.0", "id": 1})),
        Err(RequestError::InvalidResponse("result"))
    ));
    assert!(matches!(
        decode_response::<u64>(&json!({"result": "not a number"})),
        Err(RequestError::Json(_))
    ));
}
