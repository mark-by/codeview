#![forbid(unsafe_code)]
//! Readonly-сканирование и инкрементальное отслеживание файлов `CodeView`.

mod error;
mod file;
mod generation;
mod indexing;
mod tracker;

pub use error::SourceError;
pub use file::{FileMetadata, SourceChange, SourceChangeKind, SourceFile, SourceSnapshot};
pub use generation::ScanGeneration;
pub use indexing::{IndexingRules, validate_exclusion_patterns};
pub use tracker::SourceTracker;

#[cfg(test)]
mod tests;
