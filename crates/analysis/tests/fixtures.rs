//! Исполняемые fixtures шести языковых адаптеров без языковых серверов.

use std::error::Error;

use codeview_analysis::{AnalysisDelta, AnalysisInput, AnalyzerRegistry, Language, SymbolKind};
use codeview_model::{DependencyTarget, DocumentRevision, FileId, RelativePath, RootId, TextRange};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

#[derive(Clone, Copy)]
struct FixtureExpectation<'a> {
    source: &'a str,
    specifiers: &'a [&'a str],
    symbol_path: &'a [&'a str],
    symbol_kind: SymbolKind,
}

fn analyze(language: Language, path: &str, source: &str) -> TestResult<AnalysisDelta> {
    let file = FileId::new(RootId::new(), RelativePath::new(path)?);
    let input = AnalysisInput::new(file, language, source.to_owned());
    let mut registry = AnalyzerRegistry::new()?;
    Ok(registry.analyze(&input)?)
}

fn fragment(source: &str, range: TextRange) -> TestResult<&str> {
    let start = usize::try_from(range.start().get())?;
    let end = usize::try_from(range.end().get())?;
    source
        .get(start..end)
        .ok_or_else(|| "неверный диапазон UTF-8".into())
}

#[test]
fn nested_rust_blocks_include_impl_and_local_function() -> TestResult {
    // Arrange: смещения после кириллицы отличаются от индексов символов.
    let method = "fn edit(&self) { fn local() {} }";
    let implementation = format!("impl<T> View for ui::Editor<T> {{ {method} }}");
    let source = format!("// редактор\n{implementation}\n");

    // Act: разбираем весь файл.
    let delta = analyze(Language::Rust, "editor.rs", &source)?;
    let spans = delta
        .symbol_blocks()
        .iter()
        .map(|symbol| fragment(&source, symbol.range()))
        .collect::<TestResult<Vec<_>>>()?;

    // Assert: каждый диапазон охватывает ровно одно объявление.
    assert_eq!(spans, [implementation.as_str(), method, "fn local() {}"]);
    let names = delta
        .symbol_blocks()
        .iter()
        .map(|block| Ok((block.kind(), fragment(&source, block.name_range())?)))
        .collect::<TestResult<Vec<_>>>()?;
    assert_eq!(
        names,
        [
            (SymbolKind::Type, "Editor"),
            (SymbolKind::Method, "edit"),
            (SymbolKind::Function, "local"),
        ]
    );
    let paths: Vec<_> = delta
        .symbols()
        .iter()
        .map(|symbol| symbol.id().path())
        .collect();
    assert_eq!(paths, [&["edit"][..], &["edit", "local"][..]]);
    Ok(())
}

#[test]
fn callable_bodies_exclude_multiline_signatures_and_surrounding_declarations() -> TestResult {
    // Arrange: проверяем точный текст тел в порядке обхода дерева.
    type Case<'a> = (Language, &'a str, &'a str, &'a [Option<&'a str>]);
    let cases: &[Case<'_>] = &[
        (
            Language::CSharp,
            "C.cs",
            "abstract class C { abstract void A(); int B(\n int x\n) => x; void D()\n{ B(1); } }",
            &[None, None, Some("=> x"), Some("{ B(1); }")],
        ),
        (
            Language::Rust,
            "lib.rs",
            "// я\r\nimpl C { fn run<T>(\r\n &self, x: T\r\n) where T: Copy\r\n{ fn f() {} } }",
            &[None, Some("{ fn f() {} }"), Some("{}")],
        ),
        (
            Language::Python,
            "main.py",
            "def run(\n    x: int = 1,\n):\n    y = x\n    return y\nprint(run())\n",
            &[Some("y = x\n    return y")],
        ),
        (
            Language::Go,
            "main.go",
            "package main\nfunc (c C) Run() { f() }\nfunc f() {}\n",
            &[Some("{ f() }"), Some("{}")],
        ),
        (
            Language::JavaScript,
            "main.js",
            "function f(x = {}) { return x; }",
            &[Some("{ return x; }")],
        ),
        (
            Language::TypeScript,
            "main.ts",
            "class C { f(): { x: number } { return { x: 1 }; } }",
            &[None, Some("{ return { x: 1 }; }")],
        ),
        (
            Language::Tsx,
            "main.tsx",
            "function App() { return <div/>; }",
            &[Some("{ return <div/>; }")],
        ),
    ];
    for &(language, path, source, expected) in cases {
        // Act: берём фрагменты исходника по байтовым смещениям анализатора.
        let delta = analyze(language, path, source)?;
        let bodies = delta
            .symbol_blocks()
            .iter()
            .map(|block| {
                block
                    .body_range()
                    .map(|range| fragment(source, range))
                    .transpose()
            })
            .collect::<TestResult<Vec<_>>>()?;

        // Assert: классы, impl и объявления без реализации не имеют тела функции.
        assert!(delta.errors().is_empty(), "{path}: {:?}", delta.errors());
        assert_eq!(bodies, expected, "{path}");
    }
    Ok(())
}

fn assert_fixture(delta: &AnalysisDelta, expected: FixtureExpectation<'_>) -> TestResult {
    assert!(
        delta.errors().is_empty(),
        "ошибки разбора: {:?}",
        delta.errors()
    );
    assert_eq!(
        delta.revision(),
        DocumentRevision::from_content(expected.source.as_bytes())
    );

    let dependencies = delta.dependencies();
    assert_eq!(dependencies.len(), expected.specifiers.len());
    for (dependency, &specifier) in dependencies.iter().zip(expected.specifiers) {
        assert_eq!(dependency.specifier(), specifier);
        assert_eq!(dependency.target(), &DependencyTarget::Unresolved);
        let start = usize::try_from(dependency.range().start().get())?;
        let end = usize::try_from(dependency.range().end().get())?;
        assert_eq!(expected.source.get(start..end), Some(specifier));
    }
    assert_eq!(
        delta.unresolved_references().count(),
        expected.specifiers.len()
    );

    let symbol = delta
        .symbols()
        .iter()
        .find(|symbol| symbol.kind() == expected.symbol_kind)
        .ok_or("fixture должен содержать ожидаемый symbol outline")?;
    assert_eq!(symbol.id().path(), expected.symbol_path);
    let block = delta
        .symbol_blocks()
        .iter()
        .find(|block| block.range() == symbol.range())
        .ok_or("нет блока объявления")?;
    assert_eq!(block.kind(), expected.symbol_kind);
    assert_eq!(
        fragment(expected.source, block.name_range())?,
        *expected.symbol_path.last().ok_or("нет имени")?
    );
    Ok(())
}

#[test]
fn csharp_fixture_extracts_using_and_class_outline() {
    let source = include_str!("fixtures/csharp.cs");
    let delta = analyze(Language::CSharp, "src/Greeter.cs", source)
        .expect("C# fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &["System.Text"],
            symbol_path: &["Demo", "Greeter"],
            symbol_kind: SymbolKind::Class,
        },
    )
    .expect("C# fixture должен сохранять dependency и outline");
}

#[test]
fn rust_fixture_extracts_use_and_function_outline() {
    let source = include_str!("fixtures/rust.rs");
    let delta = analyze(Language::Rust, "src/main.rs", source)
        .expect("Rust fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &["crate::store", "store::load"],
            symbol_path: &["load"],
            symbol_kind: SymbolKind::Function,
        },
    )
    .expect("Rust fixture должен сохранять dependency и outline");
}

#[test]
fn go_fixture_extracts_import_and_function_outline() {
    let source = include_str!("fixtures/go.go");
    let delta =
        analyze(Language::Go, "main.go", source).expect("Go fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &["example.com/demo/store"],
            symbol_path: &["Load"],
            symbol_kind: SymbolKind::Function,
        },
    )
    .expect("Go fixture должен сохранять dependency и outline");
}

#[test]
fn python_fixture_extracts_relative_import_and_function_outline() {
    let source = include_str!("fixtures/python.py");
    let delta = analyze(Language::Python, "demo/main.py", source)
        .expect("Python fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &[".store"],
            symbol_path: &["load_project"],
            symbol_kind: SymbolKind::Function,
        },
    )
    .expect("Python fixture должен сохранять dependency и outline");
}

#[test]
fn typescript_fixture_extracts_import_and_function_outline() {
    let source = include_str!("fixtures/typescript.ts");
    let delta = analyze(Language::TypeScript, "src/main.ts", source)
        .expect("TypeScript fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &["./store.js"],
            symbol_path: &["loadProject"],
            symbol_kind: SymbolKind::Function,
        },
    )
    .expect("TypeScript fixture должен сохранять dependency и outline");
}

#[test]
fn javascript_fixture_extracts_import_and_function_outline() {
    let source = include_str!("fixtures/javascript.js");
    let delta = analyze(Language::JavaScript, "src/main.js", source)
        .expect("JavaScript fixture должен анализироваться");

    assert_fixture(
        &delta,
        FixtureExpectation {
            source,
            specifiers: &["./store.js"],
            symbol_path: &["loadProject"],
            symbol_kind: SymbolKind::Function,
        },
    )
    .expect("JavaScript fixture должен сохранять dependency и outline");
}
