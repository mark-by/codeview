use lsp_types::error_codes;
use serde_json::Value;

use super::*;
use crate::TransportError;

#[test]
fn local_and_remote_cancellation_map_to_cancelled() {
    assert!(matches!(
        failure_status(Failure::Request(RequestError::Cancelled)),
        QueryStatus::Cancelled
    ));
    assert!(matches!(
        failure_status(Failure::Request(RequestError::Remote {
            code: error_codes::REQUEST_CANCELLED,
            message: "cancelled".into(),
        })),
        QueryStatus::Cancelled
    ));
}

#[test]
fn content_modified_response_maps_to_stale() {
    let status = failure_status(Failure::Request(RequestError::Remote {
        code: error_codes::CONTENT_MODIFIED,
        message: "modified".into(),
    }));

    assert!(matches!(status, QueryStatus::Stale));
}

#[test]
fn remote_error_preserves_code_and_message() {
    let status = failure_status(Failure::Request(RequestError::Remote {
        code: -32603,
        message: "server failed".into(),
    }));

    assert!(matches!(
        status,
        QueryStatus::Failed(LspError::Request(RequestError::Remote { code, message }))
            if code == -32603 && message == "server failed"
    ));
}

#[test]
fn request_transport_and_decoding_errors_map_to_failed() {
    let json = serde_json::from_str::<Value>("{").expect_err("invalid JSON must fail");
    let errors = [
        RequestError::Timeout,
        RequestError::Closed,
        RequestError::InvalidResponse("result"),
        RequestError::Transport(TransportError::MissingContentLength),
        RequestError::Json(json),
    ];

    for error in errors {
        assert!(matches!(
            failure_status(Failure::Request(error)),
            QueryStatus::Failed(_)
        ));
    }
}

#[test]
fn local_mapping_error_maps_to_failed() {
    assert!(matches!(
        failure_status(Failure::Other(LspError::UnknownRoot)),
        QueryStatus::Failed(LspError::UnknownRoot)
    ));
}
