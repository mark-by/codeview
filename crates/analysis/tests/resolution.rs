//! Проверки разрешения зависимостей и обновления индекса проекта.

use std::{error::Error, fs, path::Path};

use codeview_analysis::{
    AnalysisDelta, AnalysisInput, AnalyzerRegistry, Language, ProjectIndex, ProjectUpdate,
    Resolution,
};
use codeview_model::{DependencyTarget, FileId, RelativePath, RootId};
use codeview_source::{SourceSnapshot, SourceTracker};
use tempfile::TempDir;

#[path = "resolution/rust_facts.rs"]
mod rust_facts;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

struct Project {
    dir: TempDir,
    tracker: SourceTracker,
    analyzer: AnalyzerRegistry,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for (path, text) in files {
            write(dir.path(), path, text)?;
        }
        let tracker = SourceTracker::new(RootId::new(), dir.path())?;
        tracker.scan(&tracker.start_scan()?)?;
        Ok(Self {
            dir,
            tracker,
            analyzer: AnalyzerRegistry::new()?,
        })
    }

    fn analyze(&mut self, path: &str, language: Language) -> TestResult<AnalysisDelta> {
        let file = FileId::new(self.tracker.root_id(), RelativePath::new(path)?);
        let source = fs::read_to_string(self.dir.path().join(path))?;
        Ok(self
            .analyzer
            .analyze(&AnalysisInput::new(file, language, source))?)
    }

    fn snapshot(&self) -> SourceSnapshot {
        self.tracker.snapshot()
    }
}

fn write(root: &Path, path: &str, text: &str) -> TestResult {
    let path = root.join(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn assert_targets(result: &Resolution, specifier: &str, expected: &[DependencyTarget]) {
    let targets: Vec<_> = result
        .dependencies()
        .iter()
        .filter(|edge| edge.specifier() == specifier)
        .map(|edge| {
            assert_eq!(edge.source(), result.source());
            edge.target().clone()
        })
        .collect();
    assert_eq!(targets, expected, "{specifier}");
}

fn local(delta: &AnalysisDelta, path: &str) -> TestResult<DependencyTarget> {
    Ok(DependencyTarget::Resolved(FileId::new(
        delta.file().root(),
        RelativePath::new(path)?,
    )))
}

#[test]
fn csharp_namespace_fans_out_and_declaration_rename_invalidates() -> TestResult {
    let mut project = Project::new(&[
        (
            "Program.cs",
            "global using Demo.Store; using static Demo.Store.A; using Alias = Demo.Store.B; using System.Text;",
        ),
        ("A.cs", "namespace Demo.Store; class A {}"),
        ("B.cs", "namespace Demo { namespace Store { class B {} } }"),
    ])?;
    let main = project.analyze("Program.cs", Language::CSharp)?;
    let declarations = [
        project.analyze("A.cs", Language::CSharp)?,
        project.analyze("B.cs", Language::CSharp)?,
    ];
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &declarations);
    let original = index.resolve(&main).ok_or("missing source")?;
    assert_targets(
        &original,
        "Demo.Store",
        &[local(&main, "A.cs")?, local(&main, "B.cs")?],
    );
    assert_targets(&original, "Demo.Store.A", &[local(&main, "A.cs")?]);
    assert_targets(&original, "Demo.Store.B", &[local(&main, "B.cs")?]);
    assert_targets(&original, "System.Text", &[DependencyTarget::External]);

    write(
        project.dir.path(),
        "A.cs",
        "namespace Demo.Other; class A {}",
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("A.cs")?])?;
    let renamed = project.analyze("A.cs", Language::CSharp)?;
    let affected = index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[renamed],
    ));
    assert!(original.is_affected_by(&affected));
    let updated = index.resolve(&main).ok_or("missing source")?;
    assert_targets(&updated, "Demo.Store", &[local(&main, "B.cs")?]);
    assert_targets(&updated, "Demo.Store.A", &[DependencyTarget::Unresolved]);
    Ok(())
}

#[test]
fn go_package_resolves_all_non_test_files_and_follows_module_revision() -> TestResult {
    let mut project = Project::new(&[
        ("apps/go.mod", "module example.com/demo\n"),
        (
            "apps/main.go",
            "package main\nimport (\"example.com/demo/store\"; \"example.com/shared/log\"; \"fmt\")",
        ),
        ("shared/go.mod", "module example.com/shared\n"),
        ("shared/log/log.go", "package log"),
        ("apps/store/a.go", "package store"),
        ("apps/store/b.go", "package store"),
        ("apps/store/a_test.go", "package store"),
    ])?;
    let main = project.analyze("apps/main.go", Language::Go)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let original = index.resolve(&main).ok_or("missing source")?;
    assert_targets(
        &original,
        "example.com/demo/store",
        &[
            local(&main, "apps/store/a.go")?,
            local(&main, "apps/store/b.go")?,
        ],
    );
    assert_targets(&original, "fmt", &[DependencyTarget::External]);
    assert_targets(
        &original,
        "example.com/shared/log",
        &[local(&main, "shared/log/log.go")?],
    );
    fs::remove_file(project.dir.path().join("apps/store/a.go"))?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("apps/store/a.go")?])?;
    assert!(original.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let updated = index.resolve(&main).ok_or("missing source")?;
    assert_targets(
        &updated,
        "example.com/demo/store",
        &[local(&main, "apps/store/b.go")?],
    );
    write(
        project.dir.path(),
        "apps/go.mod",
        "module example.com/other\n",
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("apps/go.mod")?])?;
    assert!(updated.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    assert_targets(
        &index.resolve(&main).ok_or("missing source")?,
        "example.com/demo/store",
        &[DependencyTarget::External],
    );
    Ok(())
}

#[path = "resolution/cargo.rs"]
mod cargo;
#[path = "resolution/modules.rs"]
mod modules;
