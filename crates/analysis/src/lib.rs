#![forbid(unsafe_code)]
//! Локальный Tree-sitter анализ исходников и разрешение зависимостей проекта.

mod analyzer;
mod error;
pub(crate) mod extract;
mod input;
mod jsonc;
mod language;
pub(crate) mod languages;
mod markdown;
pub(crate) mod output;
mod resolver;
pub(crate) mod syntax;

pub use analyzer::{Analyzer, AnalyzerRegistry};
pub use error::{AnalysisError, ExtractionError};
pub use input::{AnalysisInput, ProjectConfigInput, ProjectConfigKind};
pub use jsonc::is_ecma_config_name;
pub use language::Language;
pub use output::{AnalysisDelta, SymbolBlock, SymbolKind, SymbolOutline, UnresolvedReference};
pub use resolver::{ProjectIndex, ProjectUpdate, Resolution, ResolutionChanges};
