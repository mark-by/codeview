use super::{Language, Project, ProjectIndex, TestResult};
use codeview_model::{DependencyKind, DependencyRecord, DependencyTarget};

#[test]
fn links_qualified_values_and_types_through_declared_modules_and_reexports() -> TestResult {
    let mut project = Project::new(&[
        (
            "Cargo.toml",
            "[package]\nname = 'demo'\n[lib]\nname = 'demo_api'",
        ),
        ("src/lib.rs", "mod engine; pub use engine::*;"),
        (
            "src/engine.rs",
            "pub struct Driver; pub const LIMIT: usize = 3;",
        ),
        ("src/stray.rs", "pub struct Driver;"),
        (
            "src/main.rs",
            r#"
                struct Local;
                impl Local { fn run() {} }
                fn f(_: demo_api::Driver) {
                    let _ = demo_api::LIMIT + demo_api::LIMIT;
                    Local::run();
                    stray::Driver;
                    demo_api::Missing::new();
                    // demo_api::Driver
                    let _ = "demo_api::Driver";
                }
            "#,
        ),
    ])?;
    let deltas = ["src/lib.rs", "src/engine.rs", "src/stray.rs", "src/main.rs"]
        .map(|path| project.analyze(path, Language::Rust))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let index = ProjectIndex::from_snapshot(&project.snapshot(), &deltas);
    let main = deltas.last().ok_or("missing fixture")?;
    let resolution = index.resolve(main).ok_or("missing source")?;
    let resolved: Vec<_> = resolution
        .dependencies()
        .iter()
        .filter_map(|record| match record.target() {
            DependencyTarget::Resolved(file) if record.kind() == DependencyKind::Reference => {
                Some((record.specifier(), file.path().as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        resolved,
        [
            ("demo_api::Driver", "src/engine.rs"),
            ("demo_api::LIMIT", "src/engine.rs"),
            ("demo_api::LIMIT", "src/engine.rs"),
        ]
    );
    let engine = "pub struct Driver; pub const LIMIT: usize = 3;";
    for (specifier, declaration) in [
        ("demo_api::Driver", "pub struct Driver;"),
        ("demo_api::LIMIT", "pub const LIMIT: usize = 3;"),
    ] {
        let range = resolution
            .dependencies()
            .iter()
            .find(|record| record.specifier() == specifier)
            .and_then(DependencyRecord::target_range)
            .ok_or("диапазон целевого объявления")?;
        let start = usize::try_from(range.start().get())?;
        let end = usize::try_from(range.end().get())?;
        assert_eq!(engine.get(start..end), Some(declaration));
    }
    Ok(())
}

#[test]
fn links_glob_imported_types_and_associated_paths() -> TestResult {
    let mut project = Project::new(&[
        ("Cargo.toml", "[package]\nname = 'demo'"),
        ("src/lib.rs", "mod api; mod engine;"),
        (
            "src/engine.rs",
            "pub struct Driver; pub enum Mode { Fast } pub enum Other { Fast } pub fn make() {} pub fn default() {} pub fn Fast() {}",
        ),
        (
            "src/api.rs",
            "pub use crate::engine::{Driver, Other}; pub fn helper() {}",
        ),
        (
            "src/main.rs",
            r#"
                use crate::api::*;
                use crate::engine::{Driver as Alias, Mode, make as build};
                fn f(_: Alias, _: Mode, _: Driver, _: Driver) {
                    Alias::new();
                    Mode::Fast;
                    build();
                    helper();
                    Driver::default();
                    Other::Fast;
                }
            "#,
        ),
    ])?;
    let deltas = ["src/lib.rs", "src/engine.rs", "src/api.rs", "src/main.rs"]
        .map(|path| project.analyze(path, Language::Rust))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let index = ProjectIndex::from_snapshot(&project.snapshot(), &deltas);
    let main = deltas.last().ok_or("missing fixture")?;
    let resolution = index.resolve(main).ok_or("missing source")?;
    let resolved: Vec<_> = resolution
        .dependencies()
        .iter()
        .filter_map(|record| match record.target() {
            DependencyTarget::Resolved(file) if record.kind() == DependencyKind::Reference => {
                Some((record.specifier(), file.path().as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        resolved,
        [
            ("Driver", "src/engine.rs"),
            ("Driver::default", "src/engine.rs"),
            ("Other::Fast", "src/engine.rs"),
        ]
    );
    for specifier in ["Driver::default", "Other::Fast"] {
        let range = resolution
            .dependencies()
            .iter()
            .find(|record| record.specifier() == specifier)
            .and_then(DependencyRecord::target_range);
        assert_eq!(range, None, "{specifier} не получает чужой top-level range");
    }
    let driver = resolution
        .dependencies()
        .iter()
        .find(|record| record.specifier() == "Driver")
        .and_then(DependencyRecord::target_range)
        .ok_or("диапазон непосредственного объявления Driver")?;
    assert_eq!((driver.start().get(), driver.end().get()), (0, 18));
    Ok(())
}

#[test]
fn includes_only_static_local_files_and_observes_missing_targets() -> TestResult {
    use super::{ProjectUpdate, RelativePath, write};

    let mut project = Project::new(&[
        ("app/Cargo.toml", "[package]\nname = 'demo'"),
        ("app/src/data.txt", "a"),
        ("payload.bin", "b"),
        (
            "app/src/main.rs",
            r##"
                const A: &str = include_str!(r#"data.txt"#);
                const B: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../", "payload.bin"));
                const C: &str = include_str!(concat!("later", ".txt"));
                const D: &str = helpers::include_str!("data.txt");
                const E: &str = include_str!(concat!(env!("OUT_DIR"), "/data.txt"));
                const F: &str = include_str!("../../../payload.bin");
            "##,
        ),
    ])?;
    let source = project.analyze("app/src/main.rs", Language::Rust)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let resolution = index.resolve(&source).ok_or("missing source")?;
    let includes = |resolution: &super::Resolution| {
        resolution
            .dependencies()
            .iter()
            .filter_map(|record| match record.target() {
                DependencyTarget::Resolved(file) if record.kind() == DependencyKind::Include => {
                    Some(file.path().as_str().to_owned())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(includes(&resolution), ["app/src/data.txt", "payload.bin"]);
    write(project.dir.path(), "app/src/later.txt", "c")?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("app/src/later.txt")?])?;
    assert!(resolution.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[],
    ))));
    let updated = index.resolve(&source).ok_or("missing source")?;
    assert_eq!(
        includes(&updated),
        ["app/src/data.txt", "payload.bin", "app/src/later.txt"]
    );
    Ok(())
}
