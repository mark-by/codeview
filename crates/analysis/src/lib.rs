#![forbid(unsafe_code)]
//! Локальный Tree-sitter анализ исходников и разрешение зависимостей проекта.

mod error;
mod input;
mod language;

#[path = "."]
mod pipeline {
    mod analyzer;
    mod extract;
    mod jsonc;
    mod languages;
    mod markdown;
    mod output;
    mod resolver;
    mod syntax;

    use super::{AnalysisError, AnalysisInput, ExtractionError, Language};
    pub use analyzer::{Analyzer, AnalyzerRegistry};
    pub use jsonc::is_ecma_config_name;
    pub use output::{AnalysisDelta, SymbolBlock, SymbolKind, SymbolOutline, UnresolvedReference};
    pub use resolver::{
        ProjectIndex, ProjectUpdate, Resolution, ResolutionChanges, ResolutionInputs,
    };
}

pub use error::{AnalysisError, ExtractionError};
pub use input::{AnalysisInput, ProjectConfigInput, ProjectConfigKind};
pub use language::Language;
pub use pipeline::{
    AnalysisDelta, Analyzer, AnalyzerRegistry, ProjectIndex, ProjectUpdate, Resolution,
    ResolutionChanges, ResolutionInputs, SymbolBlock, SymbolKind, SymbolOutline,
    UnresolvedReference, is_ecma_config_name,
};
