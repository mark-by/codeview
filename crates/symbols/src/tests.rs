use codeview_lsp::{QueryKind, SymbolQuery};
use codeview_model::{
    ByteOffset, DocumentRevision, FileId, Location, RelativePath, RootId, RootRevision,
    SourceLocation, SymbolId, TextRange,
};

use crate::{AnswerRequest, OutcomeContext, QueryRevisions, SelectedSymbol};

mod filters;
mod overlay;
mod selection;

fn file(root: RootId, path: &str) -> FileId {
    FileId::new(root, RelativePath::new(path).unwrap())
}

fn symbol(root: RootId, path: &str, name: &str) -> SelectedSymbol {
    let file = file(root, path);
    let id = SymbolId::new(file, vec![name.to_owned()]).unwrap();
    SelectedSymbol::new(id, ByteOffset::new(4))
}

fn request(symbol: SelectedSymbol, kind: QueryKind) -> AnswerRequest {
    AnswerRequest::new(
        symbol,
        kind,
        QueryRevisions::new(RootRevision::new(7), current_document()),
    )
}

fn current_document() -> DocumentRevision {
    DocumentRevision::from_content(b"fn selected() {}")
}

fn context(query: &SymbolQuery) -> OutcomeContext {
    OutcomeContext::new(
        query.query_id(),
        RootRevision::new(7),
        Some(current_document()),
    )
}

fn workspace_location(file: FileId) -> SourceLocation {
    let range = TextRange::new(ByteOffset::new(2), ByteOffset::new(8)).unwrap();
    SourceLocation::Workspace(Location::new(file, range))
}
