#![forbid(unsafe_code)]
//! Инкрементальный поиск файлов, папок и литералов по снимкам исходников `CodeView`.

mod change;
mod code;
mod error;
mod index;
mod path;
mod result;

pub use code::{CodeMatch, LineNumber};
pub use error::SearchError;
pub use index::SearchIndex;
pub use path::{FolderId, PathId};
pub use result::SearchOutcome;

#[cfg(test)]
mod tests;
