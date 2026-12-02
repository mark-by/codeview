//! Контракты lifecycle parser, ошибок extraction и project-config inputs.

use codeview_analysis::{
    AnalysisError, AnalysisInput, Analyzer, AnalyzerRegistry, ExtractionError, Language,
    ProjectConfigInput, ProjectConfigKind,
};
use codeview_model::{
    DependencyRecord, DocumentRevision, FileId, RelativePath, RelativePathError, RootId,
};

fn input(language: Language, path: &str, source: &str) -> Result<AnalysisInput, RelativePathError> {
    let file = FileId::new(RootId::new(), RelativePath::new(path)?);
    Ok(AnalysisInput::new(file, language, source.to_owned()))
}

#[test]
fn analyzer_reuses_parser_without_returning_previous_revision() {
    let mut analyzer = Analyzer::new(Language::Rust).expect("грамматика Rust должна загружаться");
    let first = input(Language::Rust, "src/first.rs", "use crate::first;\n")
        .expect("путь первого входа должен быть валидным");
    let second = input(
        Language::Rust,
        "src/second.rs",
        "use crate::second;\nfn second() {}\n",
    )
    .expect("путь второго входа должен быть валидным");

    analyzer
        .analyze(&first)
        .expect("первый вход должен разбираться");
    let delta = analyzer
        .analyze(&second)
        .expect("второй вход должен разбираться тем же parser");

    assert_eq!(delta.file(), second.file());
    assert_eq!(delta.revision(), second.revision());
    assert_eq!(
        delta
            .dependencies()
            .first()
            .expect("второй вход должен сохранить свою зависимость")
            .specifier(),
        "crate::second"
    );
}

#[test]
fn analyzer_rejects_input_for_another_language() {
    let mut analyzer = Analyzer::new(Language::Rust).expect("грамматика Rust должна загружаться");
    let javascript = input(
        Language::JavaScript,
        "src/main.js",
        "import './store.js';\n",
    )
    .expect("путь JavaScript-входа должен быть валидным");

    let result = analyzer.analyze(&javascript);

    assert!(matches!(
        result,
        Err(AnalysisError::LanguageMismatch {
            expected: Language::Rust,
            actual: Language::JavaScript,
        })
    ));
}

#[test]
fn syntax_error_does_not_discard_valid_dependency() {
    let source = "import './store.js';\nfunction { }\n";
    let input = input(Language::JavaScript, "src/main.js", source)
        .expect("путь JavaScript-входа должен быть валидным");
    let mut registry = AnalyzerRegistry::new().expect("все грамматики должны загружаться");

    let delta = registry
        .analyze(&input)
        .expect("должно быть получено дерево с ошибкой");

    assert_eq!(
        delta
            .dependencies()
            .first()
            .expect("валидный import должен сохраниться")
            .specifier(),
        "./store.js"
    );
    assert!(
        delta
            .errors()
            .iter()
            .any(|error| matches!(error, ExtractionError::Syntax { .. }))
    );
}

#[test]
fn python_import_list_extracts_each_module_and_alias_target() {
    let input = input(
        Language::Python,
        "demo/main.py",
        "import os, json as jsonlib\n",
    )
    .expect("путь Python-входа должен быть валидным");
    let mut registry = AnalyzerRegistry::new().expect("все грамматики должны загружаться");

    let delta = registry
        .analyze(&input)
        .expect("Python import list должен разбираться");

    let specifiers = delta
        .dependencies()
        .iter()
        .map(DependencyRecord::specifier)
        .collect::<Vec<_>>();
    assert_eq!(specifiers, ["os", "json"]);
    assert!(delta.errors().is_empty());
}

#[test]
fn project_config_input_tracks_its_content_revision() {
    let file = FileId::new(
        RootId::new(),
        RelativePath::new("tsconfig.json").expect("путь конфигурации должен быть относительным"),
    );
    let content = "{\"compilerOptions\":{\"baseUrl\":\".\"}}";
    let config = ProjectConfigInput::new(
        file.clone(),
        ProjectConfigKind::TypeScriptConfig,
        content.to_owned(),
    );

    assert_eq!(config.file(), &file);
    assert_eq!(config.kind(), ProjectConfigKind::TypeScriptConfig);
    assert_eq!(config.content(), content);
    assert_eq!(
        config.revision(),
        DocumentRevision::from_content(content.as_bytes())
    );
}
