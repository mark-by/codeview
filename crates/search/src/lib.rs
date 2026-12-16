#![forbid(unsafe_code)]
//! Инкрементальный поиск файлов, папок и текста по снимкам исходников `CodeView`.

mod error;
mod index;
mod query;
mod result;

pub use error::SearchError;
pub use index::{
    CodeGroup, CodeMatch, CodeResults, FolderId, LineNumber, PathId, SearchIndex, SearchProgress,
};
pub use query::{CodeQuery, QueryError};
pub use result::SearchOutcome;

#[cfg(test)]
mod tests;
