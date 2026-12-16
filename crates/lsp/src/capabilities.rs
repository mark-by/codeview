use std::collections::HashSet;

use lsp_types::{
    CallHierarchyServerCapability, ClientCapabilities, DynamicRegistrationClientCapabilities,
    GeneralClientCapabilities, GotoCapability, ImplementationProviderCapability, InitializeResult,
    OneOf, PositionEncodingKind, ServerCapabilities, StaleRequestSupportClientCapabilities,
    TextDocumentClientCapabilities, TextDocumentSyncCapability, TextDocumentSyncClientCapabilities,
    TextDocumentSyncKind, TypeDefinitionProviderCapability, TypeHierarchyOptions,
    WorkspaceClientCapabilities,
};
use serde_json::Value;

use crate::{Capability, LspError, NegotiatedCapabilities, PositionEncoding, TextSync};

pub(super) fn negotiated(value: Value) -> Result<NegotiatedCapabilities, LspError> {
    let type_hierarchy = value
        .get("capabilities")
        .and_then(|capabilities| capabilities.get("typeHierarchyProvider"))
        .cloned();
    let result: InitializeResult = serde_json::from_value(value)?;
    let capabilities = result.capabilities;
    let encoding = position_encoding(capabilities.position_encoding.clone())?;
    let sync = text_sync(capabilities.text_document_sync.as_ref())?;
    let supported = supported(&capabilities, type_hierarchy_enabled(type_hierarchy)?);
    Ok(NegotiatedCapabilities {
        encoding,
        sync,
        supported,
    })
}

fn position_encoding(encoding: Option<PositionEncodingKind>) -> Result<PositionEncoding, LspError> {
    match encoding.unwrap_or(PositionEncodingKind::UTF16).as_str() {
        "utf-8" => Ok(PositionEncoding::Utf8),
        "utf-16" => Ok(PositionEncoding::Utf16),
        "utf-32" => Ok(PositionEncoding::Utf32),
        other => Err(LspError::UnsupportedPositionEncoding(other.to_owned())),
    }
}

fn type_hierarchy_enabled(value: Option<Value>) -> Result<bool, LspError> {
    value.map_or(Ok(false), |value| {
        serde_json::from_value::<OneOf<bool, TypeHierarchyOptions>>(value)
            .map(|provider| one_of_enabled(&provider))
            .map_err(LspError::from)
    })
}

fn supported(capabilities: &ServerCapabilities, type_hierarchy: bool) -> HashSet<Capability> {
    [
        (
            Capability::Definition,
            capabilities
                .definition_provider
                .as_ref()
                .is_some_and(one_of_enabled),
        ),
        (
            Capability::References,
            capabilities
                .references_provider
                .as_ref()
                .is_some_and(one_of_enabled),
        ),
        (
            Capability::Implementation,
            capabilities
                .implementation_provider
                .as_ref()
                .is_some_and(|provider| match provider {
                    ImplementationProviderCapability::Simple(enabled) => *enabled,
                    ImplementationProviderCapability::Options(_) => true,
                }),
        ),
        (
            Capability::TypeDefinition,
            capabilities
                .type_definition_provider
                .as_ref()
                .is_some_and(|provider| match provider {
                    TypeDefinitionProviderCapability::Simple(enabled) => *enabled,
                    TypeDefinitionProviderCapability::Options(_) => true,
                }),
        ),
        (
            Capability::CallHierarchy,
            capabilities
                .call_hierarchy_provider
                .as_ref()
                .is_some_and(|provider| match provider {
                    CallHierarchyServerCapability::Simple(enabled) => *enabled,
                    CallHierarchyServerCapability::Options(_) => true,
                }),
        ),
        (Capability::TypeHierarchy, type_hierarchy),
    ]
    .into_iter()
    .filter_map(|(capability, enabled)| enabled.then_some(capability))
    .collect()
}

pub(super) fn client_capabilities() -> ClientCapabilities {
    let dynamic = DynamicRegistrationClientCapabilities {
        dynamic_registration: Some(false),
    };
    let goto = GotoCapability {
        dynamic_registration: Some(false),
        link_support: Some(true),
    };
    ClientCapabilities {
        workspace: Some(WorkspaceClientCapabilities {
            workspace_folders: Some(true),
            ..WorkspaceClientCapabilities::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                dynamic_registration: Some(false),
                ..TextDocumentSyncClientCapabilities::default()
            }),
            definition: Some(goto),
            type_definition: Some(goto),
            implementation: Some(goto),
            references: Some(dynamic),
            call_hierarchy: Some(dynamic),
            type_hierarchy: Some(dynamic),
            ..TextDocumentClientCapabilities::default()
        }),
        general: Some(GeneralClientCapabilities {
            stale_request_support: Some(StaleRequestSupportClientCapabilities {
                cancel: true,
                retry_on_content_modified: Vec::new(),
            }),
            position_encodings: Some(vec![
                PositionEncodingKind::UTF8,
                PositionEncodingKind::UTF16,
                PositionEncodingKind::UTF32,
            ]),
            ..GeneralClientCapabilities::default()
        }),
        ..ClientCapabilities::default()
    }
}

const fn one_of_enabled<T>(value: &OneOf<bool, T>) -> bool {
    match value {
        OneOf::Left(enabled) => *enabled,
        OneOf::Right(_) => true,
    }
}

fn text_sync(capability: Option<&TextDocumentSyncCapability>) -> Result<TextSync, LspError> {
    let kind = match capability {
        Some(TextDocumentSyncCapability::Kind(kind)) => *kind,
        Some(TextDocumentSyncCapability::Options(options)) if options.open_close == Some(true) => {
            options.change.ok_or(LspError::DocumentSyncUnsupported)?
        }
        Some(TextDocumentSyncCapability::Options(_)) | None => {
            return Err(LspError::DocumentSyncUnsupported);
        }
    };
    if kind == TextDocumentSyncKind::FULL {
        Ok(TextSync::Full)
    } else if kind == TextDocumentSyncKind::INCREMENTAL {
        Ok(TextSync::Incremental)
    } else {
        Err(LspError::DocumentSyncUnsupported)
    }
}

#[cfg(test)]
mod tests;
