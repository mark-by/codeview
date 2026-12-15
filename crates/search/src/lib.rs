#![forbid(unsafe_code)]
//! Инкрементальный поиск файлов, папок и текста по снимкам исходников `CodeView`.

mod change;
mod code;
mod error;
mod index;
mod path;
mod query;
mod result;

pub use code::{CodeMatch, LineNumber};
pub use error::SearchError;
pub use index::{CodeGroup, CodeResults, SearchIndex, SearchProgress};
pub use path::{FolderId, PathId};
pub use query::{CodeQuery, QueryError};
pub use result::SearchOutcome;

#[cfg(test)]
mod tests;
