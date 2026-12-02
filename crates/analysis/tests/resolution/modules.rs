use super::{
    Language, Project, ProjectIndex, ProjectUpdate, TestResult, assert_targets, local, write,
};
use codeview_model::{DependencyTarget, RelativePath};

#[test]
fn rust_mod_and_grouped_crate_paths_resolve_to_distinct_module_files() -> TestResult {
    let mut project = Project::new(&[
        ("crate/Cargo.toml", "[package]\nname = 'demo'"),
        (
            "crate/src/lib.rs",
            "mod net; use crate::{net::Client, util::helper as h}; use std::fmt; pub fn run() {}",
        ),
        ("crate/src/net/mod.rs", "pub struct Client; mod inner;"),
        (
            "crate/src/net/inner.rs",
            "use super::Client; use crate::util::helper; use crate::missing; use crate::run;",
        ),
        ("crate/src/util.rs", "pub fn helper() {}"),
    ])?;
    let main = project.analyze("crate/src/lib.rs", Language::Rust)?;
    let inner = project.analyze("crate/src/net/inner.rs", Language::Rust)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), std::slice::from_ref(&main));
    let original = index.resolve(&main).ok_or("missing source")?;
    assert_targets(&original, "net", &[local(&main, "crate/src/net/mod.rs")?]);
    assert_targets(
        &original,
        "crate::net::Client",
        &[local(&main, "crate/src/net/mod.rs")?],
    );
    assert_targets(
        &original,
        "crate::util::helper",
        &[local(&main, "crate/src/util.rs")?],
    );
    assert_targets(&original, "std::fmt", &[DependencyTarget::External]);
    let nested = index.resolve(&inner).ok_or("missing source")?;
    assert_targets(&nested, "crate::run", &[local(&inner, "crate/src/lib.rs")?]);
    assert_targets(&nested, "crate::missing", &[DependencyTarget::Unresolved]);
    assert_targets(
        &nested,
        "super::Client",
        &[local(&inner, "crate/src/net/mod.rs")?],
    );
    std::fs::remove_file(project.dir.path().join("crate/src/util.rs"))?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("crate/src/util.rs")?])?;
    let affected = index.update(ProjectUpdate::new(&project.snapshot(), &changes, &[]));
    assert!(nested.is_affected_by(&affected));
    let nested = index.resolve(&inner).ok_or("missing source")?;
    assert_targets(
        &nested,
        "crate::util::helper",
        &[DependencyTarget::Unresolved],
    );
    Ok(())
}

#[test]
fn python_absolute_and_relative_imports_find_packages_and_sibling_modules() -> TestResult {
    let mut project = Project::new(&[
        (
            "pyproject.toml",
            "[project]\nname = 'example'\ndependencies = ['requests>=2']\n",
        ),
        (
            "src/demo/sub/main.py",
            "import demo\nfrom .. import helper\nfrom .nested import x\nimport json\nimport requests.sessions\n",
        ),
        ("src/demo/__init__.py", ""),
        ("src/demo/helper.py", "def run(): pass"),
        ("src/demo/sub/nested/__init__.py", "x = 1"),
    ])?;
    let main = project.analyze("src/demo/sub/main.py", Language::Python)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let result = index.resolve(&main).ok_or("missing source")?;
    assert_targets(&result, "demo", &[local(&main, "src/demo/__init__.py")?]);
    assert_targets(&result, "..", &[local(&main, "src/demo/helper.py")?]);
    assert_targets(
        &result,
        ".nested",
        &[local(&main, "src/demo/sub/nested/__init__.py")?],
    );
    for specifier in ["json", "requests.sessions"] {
        assert_targets(&result, specifier, &[DependencyTarget::External]);
    }
    std::fs::remove_file(project.dir.path().join("src/demo/sub/nested/__init__.py"))?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("src/demo/sub/nested/__init__.py")?])?;
    assert!(result.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    assert_targets(
        &index.resolve(&main).ok_or("missing source")?,
        ".nested",
        &[DependencyTarget::Unresolved],
    );
    Ok(())
}

#[test]
fn typescript_prefers_substitution_and_tracks_missing_alias_candidates() -> TestResult {
    let mut project = Project::new(&[
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"paths":{"@app/*":["src/*"],"@app/exact":["vendor/entry"]}}}"#,
        ),
        (
            "src/main.ts",
            "import './store.js'; import '@app/features'; import '@app/exact'; import '@app/later';",
        ),
        ("src/store.ts", "export {};"),
        ("src/store.js", "export {};"),
        ("src/features/index.ts", "export {};"),
        ("vendor/entry.ts", "export {};"),
    ])?;
    let main = project.analyze("src/main.ts", Language::TypeScript)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let result = index.resolve(&main).ok_or("missing source")?;
    for (specifier, path) in [
        ("./store.js", "src/store.ts"),
        ("@app/features", "src/features/index.ts"),
        ("@app/exact", "vendor/entry.ts"),
    ] {
        assert_targets(&result, specifier, &[local(&main, path)?]);
    }
    assert_targets(&result, "@app/later", &[DependencyTarget::Unresolved]);
    write(project.dir.path(), "src/unrelated.ts", "export {};")?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("src/unrelated.ts")?])?;
    assert!(!result.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    write(project.dir.path(), "src/later.ts", "export {};")?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("src/later.ts")?])?;
    assert!(result.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let updated = index.resolve(&main).ok_or("missing source")?;
    assert_targets(&updated, "@app/later", &[local(&main, "src/later.ts")?]);
    let clean = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    assert_eq!(
        updated.dependencies(),
        clean.resolve(&main).ok_or("missing source")?.dependencies()
    );
    Ok(())
}

#[test]
fn javascript_uses_nearest_jsonc_config_and_missing_relative_stays_unresolved() -> TestResult {
    let mut project = Project::new(&[
        (
            "app/jsconfig.json",
            "{ // aliases\n \"compilerOptions\": {\"baseUrl\":\"./lib\", \"paths\":{\"alias\":[\"missing\",\"feature\"],},},}",
        ),
        (
            "app/src/main.js",
            "import 'alias'; import 'feature'; import '../lib/feature/index.js'; import './missing'; import 'node:path';",
        ),
        ("app/lib/feature/index.js", "export {};"),
    ])?;
    let main = project.analyze("app/src/main.js", Language::JavaScript)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let result = index.resolve(&main).ok_or("missing source")?;
    for specifier in ["alias", "feature", "../lib/feature/index.js"] {
        assert_targets(
            &result,
            specifier,
            &[local(&main, "app/lib/feature/index.js")?],
        );
    }
    assert_targets(&result, "./missing", &[DependencyTarget::Unresolved]);
    assert_targets(&result, "node:path", &[DependencyTarget::External]);
    write(
        project.dir.path(),
        "app/jsconfig.json",
        r#"{"compilerOptions":{"baseUrl":"./lib","paths":{"alias":["unknown"]}}}"#,
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("app/jsconfig.json")?])?;
    assert!(result.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let updated = index.resolve(&main).ok_or("missing source")?;
    assert_targets(&updated, "alias", &[DependencyTarget::Unresolved]);
    Ok(())
}
