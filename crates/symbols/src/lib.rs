#![forbid(unsafe_code)]
//! Выбор символов и независимый от исходного графа overlay LSP-ответов.

mod answer;
mod overlay;
mod selection;
mod state;

pub use answer::{
    AnswerLocation, AnswerRequest, AnswerState, LocationCategory, QueryRevisions, SymbolAnswer,
};
pub use overlay::{AnswerOverlay, AnswerReceipt, NavigationTarget, RejectReason};
pub use selection::{SelectedSymbol, SelectionChange, SelectionMode, SymbolSelection};
pub use state::SymbolsState;

#[derive(Debug, Clone, Copy)]
pub(crate) struct OutcomeContext {
    pub(crate) query_id: codeview_model::QueryId,
    pub(crate) root_revision: codeview_model::RootRevision,
    pub(crate) document_revision: Option<codeview_model::DocumentRevision>,
}

impl OutcomeContext {
    pub(crate) const fn new(
        query_id: codeview_model::QueryId,
        root_revision: codeview_model::RootRevision,
        document_revision: Option<codeview_model::DocumentRevision>,
    ) -> Self {
        Self {
            query_id,
            root_revision,
            document_revision,
        }
    }
}

impl From<codeview_lsp::QueryContext> for OutcomeContext {
    fn from(context: codeview_lsp::QueryContext) -> Self {
        Self::new(
            context.query_id(),
            context.root_revision(),
            context.document_revision(),
        )
    }
}

#[cfg(test)]
mod tests;
