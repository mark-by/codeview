use std::sync::Arc;

use codeview_model::{DocumentRevision, FileId, RootRevision};
use lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem, Uri,
    VersionedTextDocumentIdentifier,
};

use super::{Language, LspError, root::RootEntry};

/// Монотонная версия документа в JSON-RPC протоколе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DocumentVersion(i32);

impl DocumentVersion {
    /// Возвращает версию, отправленную language server.
    pub const fn get(self) -> i32 {
        self.0
    }

    const fn initial() -> Self {
        Self(1)
    }

    const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(version) => Some(Self(version)),
            None => None,
        }
    }
}

/// Подтверждённые версия и content hash документа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentSnapshot {
    version: DocumentVersion,
    revision: DocumentRevision,
}

impl DocumentSnapshot {
    /// Возвращает версию LSP.
    pub const fn version(self) -> DocumentVersion {
        self.version
    }

    /// Возвращает ревизию содержимого.
    pub const fn revision(self) -> DocumentRevision {
        self.revision
    }
}

macro_rules! document_input {
    ($name:ident, $summary:literal, $constructor:literal) => {
        #[doc = $summary]
        #[derive(Debug, Clone)]
        pub struct $name {
            pub(crate) file: FileId,
            pub(crate) text: String,
            pub(crate) root_revision: RootRevision,
        }

        impl $name {
            #[doc = $constructor]
            pub const fn new(file: FileId, text: String, root_revision: RootRevision) -> Self {
                Self {
                    file,
                    text,
                    root_revision,
                }
            }
        }
    };
}

document_input!(
    OpenDocument,
    "Полное содержимое открываемого документа и ревизия корня.",
    "Создаёт вход для `textDocument/didOpen`."
);
document_input!(
    ChangeDocument,
    "Полная замена содержимого открытого документа.",
    "Создаёт вход для `textDocument/didChange`."
);

#[derive(Debug)]
pub(super) struct Document {
    pub(crate) uri: Uri,
    pub(crate) text: Arc<str>,
    pub(crate) version: DocumentVersion,
    pub(crate) revision: DocumentRevision,
}

impl Document {
    pub(crate) fn open(
        input: OpenDocument,
        language: Language,
        root: &RootEntry,
    ) -> Result<(Self, DidOpenTextDocumentParams), LspError> {
        let uri = root.file_uri(&input.file)?;
        let revision = DocumentRevision::from_content(input.text.as_bytes());
        let document = Self {
            uri: uri.clone(),
            text: Arc::from(input.text),
            version: DocumentVersion::initial(),
            revision,
        };
        let params = DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri,
                language_id: language.document_id(input.file.path().as_str()).to_owned(),
                version: document.version.get(),
                text: document.text.to_string(),
            },
        };
        Ok((document, params))
    }

    pub(crate) fn change(
        &self,
        input: ChangeDocument,
        root: &RootEntry,
    ) -> Result<(Self, DidChangeTextDocumentParams), LspError> {
        if input.file.root() != root.id() {
            return Err(LspError::WrongRoot(input.file));
        }
        let version = self
            .version
            .next()
            .ok_or_else(|| LspError::VersionExhausted(input.file.clone()))?;
        let text: Arc<str> = Arc::from(input.text);
        let document = Self {
            uri: self.uri.clone(),
            revision: DocumentRevision::from_content(text.as_bytes()),
            text,
            version,
        };
        let params = DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier::new(
                document.uri.clone(),
                document.version.get(),
            ),
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: document.text.to_string(),
            }],
        };
        Ok((document, params))
    }

    pub(crate) fn close(&self) -> DidCloseTextDocumentParams {
        DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier::new(self.uri.clone()),
        }
    }

    pub(crate) const fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            version: self.version,
            revision: self.revision,
        }
    }
}
