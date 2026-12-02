#![forbid(unsafe_code)]
//! Локальный Tree-sitter анализ исходников и разрешение зависимостей проекта.

mod analyzer;
mod error;
pub(crate) mod extract;
mod input;
mod language;
pub(crate) mod languages;
pub(crate) mod output;
mod resolver;
pub(crate) mod syntax;

pub use analyzer::{Analyzer, AnalyzerRegistry};
pub use error::{AnalysisError, ExtractionError};
pub use input::{AnalysisInput, ProjectConfigInput, ProjectConfigKind};
pub use language::Language;
pub use output::{AnalysisDelta, SymbolKind, SymbolOutline, UnresolvedReference};
pub use resolver::{ProjectIndex, ProjectUpdate, Resolution, ResolutionChanges};
