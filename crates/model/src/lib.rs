#![forbid(unsafe_code)]
//! Типизированные идентификаторы, ревизии и записи доменной модели `CodeView`.

mod dependency;
mod id;
mod location;
mod path;
mod revision;

pub use dependency::{DependencyKind, DependencyRecord, DependencyTarget};
pub use id::{EmptySymbolPath, FileId, OperationId, QueryId, RootId, SymbolId, SymbolSide};
pub use location::{
    ByteOffset, ExternalLocation, InvalidTextRange, Location, SourceLocation, TextRange,
};
pub use path::{RelativePath, RelativePathError};
pub use revision::{ContentHash, DocumentRevision, GraphRevision, LayoutRevision, RootRevision};

#[cfg(test)]
mod tests;
