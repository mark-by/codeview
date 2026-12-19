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
    ("tsx", Language::Tsx),
    ("js", Language::JavaScript),
    ("mjs", Language::JavaScript),
    ("cjs", Language::JavaScript),
    ("md", Language::Markdown),
    ("sh", Language::Shell),
    ("bash", Language::Shell),
    ("html", Language::Html),
];

/// Определяет язык статического анализа по относительному пути файла.
pub fn language(path: &str) -> Option<Language> {
    let name = path.rsplit('/').next()?;
    if codeview_analysis::is_ecma_config_name(name) {
        return Some(Language::EcmaConfig);
    }
    let (_, extension) = name.rsplit_once('.')?;
    LANGUAGES
        .iter()
        .find_map(|(candidate, language)| (*candidate == extension).then_some(*language))
}

pub(super) fn analyze_supported(
    registry: &mut AnalyzerRegistry,
    source: &SourceFile,
    failures: &mut Vec<WorkspaceFailure>,
) -> Option<AnalysisDelta> {
    language(source.metadata().id().path().as_str())?;
    match analyze(registry, source) {
        Ok(delta) => {
            failures.extend(extraction_failures(&delta));
            Some(delta)
        }
        Err(error) => {
            failures.push(error);
            None
        }
    }
}

pub(super) fn analyze(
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
    let content = source
        .text()
        .map_err(|error| failure(id, format!("source is not UTF-8: {error}")))?;
    Ok(AnalysisInput::new(
        id.clone(),
        language,
        content.to_string(),
    ))
}

fn extraction_failures(delta: &AnalysisDelta) -> Vec<WorkspaceFailure> {
    delta
        .errors()
        .iter()
        .map(|error| failure(delta.file(), error.to_string()))
        .collect()
}

fn failure(id: &FileId, message: String) -> WorkspaceFailure {
    WorkspaceFailure::new(Some(id.clone()), WorkspaceFailureKind::Analysis, message)
}
