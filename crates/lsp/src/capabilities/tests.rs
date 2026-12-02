use lsp_types::TextDocumentSyncOptions;
use serde_json::json;

use super::*;

#[test]
fn position_encoding_defaults_and_supports_all_advertised_encodings() -> Result<(), LspError> {
    assert_eq!(position_encoding(None)?, PositionEncoding::Utf16);
    for (raw, expected) in [
        (PositionEncodingKind::UTF8, PositionEncoding::Utf8),
        (PositionEncodingKind::UTF16, PositionEncoding::Utf16),
        (PositionEncodingKind::UTF32, PositionEncoding::Utf32),
    ] {
        assert_eq!(position_encoding(Some(raw))?, expected);
    }
    Ok(())
}

#[test]
fn unknown_position_encoding_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let encoding: PositionEncodingKind = serde_json::from_value(json!("utf-7"))?;

    assert!(matches!(
        position_encoding(Some(encoding)),
        Err(LspError::UnsupportedPositionEncoding(value)) if value == "utf-7"
    ));
    Ok(())
}

#[test]
fn type_hierarchy_accepts_boolean_and_options_providers() -> Result<(), LspError> {
    assert!(!type_hierarchy_enabled(None)?);
    assert!(!type_hierarchy_enabled(Some(json!(false)))?);
    assert!(type_hierarchy_enabled(Some(json!(true)))?);
    assert!(type_hierarchy_enabled(Some(json!({})))?);
    assert!(type_hierarchy_enabled(Some(json!("invalid"))).is_err());
    Ok(())
}

#[test]
fn document_sync_requires_open_close_and_supported_change_kind() -> Result<(), LspError> {
    assert!(matches!(
        text_sync(None),
        Err(LspError::DocumentSyncUnsupported)
    ));
    assert_eq!(
        text_sync(Some(&TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::FULL
        )))?,
        TextSync::Full
    );
    assert_eq!(
        text_sync(Some(&TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::INCREMENTAL
        )))?,
        TextSync::Incremental
    );
    assert!(matches!(
        text_sync(Some(&TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::NONE
        ))),
        Err(LspError::DocumentSyncUnsupported)
    ));
    Ok(())
}

#[test]
fn document_sync_rejects_incomplete_options() {
    let missing_open = TextDocumentSyncOptions {
        change: Some(TextDocumentSyncKind::FULL),
        ..TextDocumentSyncOptions::default()
    };
    let missing_change = TextDocumentSyncOptions {
        open_close: Some(true),
        ..TextDocumentSyncOptions::default()
    };

    for options in [missing_open, missing_change] {
        assert!(matches!(
            text_sync(Some(&TextDocumentSyncCapability::Options(options))),
            Err(LspError::DocumentSyncUnsupported)
        ));
    }
}

#[test]
fn provider_options_enable_implementation_type_and_call_queries() -> Result<(), LspError> {
    let capabilities = negotiated(json!({
        "capabilities": {
            "textDocumentSync": 1,
            "implementationProvider": {},
            "typeDefinitionProvider": {},
            "callHierarchyProvider": {}
        }
    }))?;

    for capability in [
        Capability::Implementation,
        Capability::TypeDefinition,
        Capability::CallHierarchy,
    ] {
        assert!(capabilities.supports(capability));
    }
    assert!(!capabilities.supports(Capability::Definition));
    assert!(!capabilities.supports(Capability::References));
    assert!(!capabilities.supports(Capability::TypeHierarchy));
    Ok(())
}
