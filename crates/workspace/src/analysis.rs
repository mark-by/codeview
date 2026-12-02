use codeview_analysis::{AnalysisDelta, AnalysisInput, AnalyzerRegistry, Language};
use codeview_model::FileId;
use codeview_source::SourceFile;

use crate::{WorkspaceFailure, WorkspaceFailureKind};

const LANGUAGES: &[(&str, Language)] = &[
    ("cs", Language::CSharp),
    ("rs", Language::Rust),
    ("go", Language::Go),
    ("py", Language::Python),
    ("ts", Language::TypeScript),
    ("js", Language::JavaScript),
    ("mjs", Language::JavaScript),
    ("cjs", Language::JavaScript),
];

pub(crate) fn language(path: &str) -> Option<Language> {
    let extension = path.rsplit('.').next()?;
    LANGUAGES
        .iter()
        .find_map(|(candidate, language)| (*candidate == extension).then_some(*language))
}

pub(crate) fn analyze(
    registry: &mut AnalyzerRegistry,
    source: &SourceFile,
) -> Result<AnalysisDelta, WorkspaceFailure> {
    let id = source.metadata().id();
    let input = input(source)?;
    registry
        .analyze(&input)
        .map_err(|error| failure(id, error.to_string()))
}

fn input(source: &SourceFile) -> Result<AnalysisInput, WorkspaceFailure> {
    let id = source.metadata().id();
    let path = id.path().as_str();
    let language =
        language(path).ok_or_else(|| failure(id, "unsupported source language".to_owned()))?;
    let content = std::str::from_utf8(source.content())
        .map_err(|error| failure(id, format!("source is not UTF-8: {error}")))?;
    Ok(AnalysisInput::new(id.clone(), language, content.to_owned()))
}

pub(crate) fn extraction_failures(delta: &AnalysisDelta) -> Vec<WorkspaceFailure> {
    delta
        .errors()
        .iter()
        .map(|error| failure(delta.file(), error.to_string()))
        .collect()
}

fn failure(id: &FileId, message: String) -> WorkspaceFailure {
    WorkspaceFailure::new(Some(id.clone()), WorkspaceFailureKind::Analysis, message)
}
