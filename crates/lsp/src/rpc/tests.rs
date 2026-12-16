use serde_json::json;

use super::*;

const METHOD: &str = "textDocument/definition";

#[test]
fn decodes_typed_result() -> Result<(), RequestError> {
    let value = json!({"jsonrpc": "2.0", "id": 1, "result": {"answer": 42}});

    let result: Value = decode_response(METHOD, &value)?;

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
        decode_response::<Value>(METHOD, &value),
        Err(RequestError::Remote { code: -32800, message }) if message == "cancelled"
    ));
}

#[test]
fn internal_error_includes_reason_without_the_stack_trace() {
    let response = json!({
        "id": 8,
        "error": {
            "code": -32603,
            "message": "Internal error: InvalidOperationException",
            "data": {"message": "Cannot load project\n   at System.Linq.Enumerable.Single()"}
        }
    });

    let error = decode_response::<Value>(METHOD, &response).expect_err("ошибка сервера");
    let text = error.to_string();
    assert!(text.contains(METHOD), "{text}");
    assert!(text.contains("InvalidOperationException"), "{text}");
    assert!(text.contains("Cannot load project"), "{text}");
    assert!(!text.contains("System.Linq"), "{text}");
}

#[test]
fn internal_error_without_distinct_detail_identifies_the_request_once() {
    let message = "Internal error: InvalidOperationException";
    for data in [Value::Null, json!("   "), json!(message)] {
        let response = json!({"error": {"code": -32603, "message": message, "data": data}});
        let error = decode_response::<Value>(METHOD, &response).expect_err("ошибка сервера");
        assert!(matches!(
            error,
            RequestError::Remote { code: -32603, message: text }
                if text == format!("{METHOD}: {message}")
        ));
    }
}

#[test]
fn rejects_incomplete_error_objects() {
    for value in [
        json!({"error": {"message": "missing code"}}),
        json!({"error": {"code": -1}}),
    ] {
        assert!(matches!(
            decode_response::<Value>(METHOD, &value),
            Err(RequestError::InvalidResponse(_))
        ));
    }
}

#[test]
fn rejects_missing_or_mistyped_result() {
    assert!(matches!(
        decode_response::<Value>(METHOD, &json!({"jsonrpc": "2.0", "id": 1})),
        Err(RequestError::InvalidResponse("result"))
    ));
    assert!(matches!(
        decode_response::<u64>(METHOD, &json!({"result": "not a number"})),
        Err(RequestError::Json(_))
    ));
}
