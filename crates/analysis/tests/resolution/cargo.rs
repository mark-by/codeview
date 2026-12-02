use codeview_model::{DependencyTarget, RelativePath};

use super::{
    Language, Project, ProjectIndex, ProjectUpdate, TestResult, assert_targets, local, write,
};

#[test]
fn workspace_dependency_resolves_codeview_graph_to_its_library() -> TestResult {
    let mut project = Project::new(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = ['crates/app', 'crates/graph']\n[workspace.dependencies]\ncodeview-graph = { path = 'crates/graph' }\n",
        ),
        (
            "crates/app/Cargo.toml",
            "[package]\nname = 'app'\n[dependencies]\ncodeview-graph.workspace = true\n",
        ),
        ("crates/app/src/lib.rs", "use codeview_graph::NodeId;"),
        (
            "crates/graph/Cargo.toml",
            "[package]\nname = 'codeview-graph'\n",
        ),
        ("crates/graph/src/lib.rs", "pub use ids::NodeId; mod ids;"),
        ("crates/graph/src/ids.rs", "pub struct NodeId;"),
    ])?;
    let source = project.analyze("crates/app/src/lib.rs", Language::Rust)?;
    let result = ProjectIndex::from_snapshot(&project.snapshot(), &[])
        .resolve(&source)
        .ok_or("missing source")?;
    assert_targets(
        &result,
        "codeview_graph::NodeId",
        &[local(&source, "crates/graph/src/lib.rs")?],
    );
    Ok(())
}

#[test]
fn cargo_rename_and_custom_library_path_do_not_guess_by_package_or_symbol() -> TestResult {
    let mut project = Project::new(&[
        (
            "app/Cargo.toml",
            "[package]\nname = 'app'\n[dependencies.\"graph-alias\"]\npackage = 'codeview-graph'\npath = '../graph'\n[dependencies]\n",
        ),
        (
            "app/src/lib.rs",
            "use graph_alias::NodeId; use codeview_graph::NodeId; use NodeId; use std::fmt;",
        ),
        (
            "graph/Cargo.toml",
            r#"[package]
name = 'codeview-graph'
description = '''
[lib]
path = 'decoy.rs'
'''
[lib]
path = "code/graph\u002Ers" # explicit library entry
"#,
        ),
        ("graph/code/graph.rs", "pub struct NodeId;"),
        ("graph/src/lib.rs", "pub struct NodeId;"),
    ])?;
    let source = project.analyze("app/src/lib.rs", Language::Rust)?;
    let result = ProjectIndex::from_snapshot(&project.snapshot(), &[])
        .resolve(&source)
        .ok_or("missing source")?;
    assert_targets(
        &result,
        "graph_alias::NodeId",
        &[local(&source, "graph/code/graph.rs")?],
    );
    for specifier in ["codeview_graph::NodeId", "NodeId", "std::fmt"] {
        assert_targets(&result, specifier, &[DependencyTarget::External]);
    }
    Ok(())
}

#[test]
fn cargo_workspace_and_library_manifest_edits_retarget_existing_imports() -> TestResult {
    let mut project = Project::new(&[
        (
            "vendor/Cargo.toml",
            "[workspace.dependencies]\nhelper = { path = './old', package = 'tool' }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = 'app'\nworkspace = '../vendor'\n[dependencies]\nhelper = { workspace = true }\n",
        ),
        ("app/src/lib.rs", "use helper::Thing;"),
        ("vendor/old/Cargo.toml", "[package]\nname = 'tool'\n"),
        ("vendor/old/src/lib.rs", "pub struct Thing;"),
        (
            "vendor/new/Cargo.toml",
            "[package]\nname = 'tool'\n[lib]\npath = 'entry.rs'\n",
        ),
        ("vendor/new/entry.rs", "pub struct Thing;"),
    ])?;
    let source = project.analyze("app/src/lib.rs", Language::Rust)?;
    let mut index = ProjectIndex::from_snapshot(&project.snapshot(), &[]);
    let original = index.resolve(&source).ok_or("missing source")?;
    assert_targets(
        &original,
        "helper::Thing",
        &[local(&source, "vendor/old/src/lib.rs")?],
    );

    write(
        project.dir.path(),
        "vendor/Cargo.toml",
        "[workspace.dependencies.helper]\npath = 'new'\npackage = 'tool'\n",
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("vendor/Cargo.toml")?])?;
    assert!(original.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let moved = index.resolve(&source).ok_or("missing source")?;
    assert_targets(
        &moved,
        "helper::Thing",
        &[local(&source, "vendor/new/entry.rs")?],
    );

    write(
        project.dir.path(),
        "vendor/new/Cargo.toml",
        "[package]\nname = 'tool'\n[lib]\npath = 'missing.rs'\n",
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("vendor/new/Cargo.toml")?])?;
    assert!(moved.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let missing = index.resolve(&source).ok_or("missing source")?;
    assert_targets(&missing, "helper::Thing", &[DependencyTarget::Unresolved]);
    write(
        project.dir.path(),
        "vendor/new/missing.rs",
        "pub struct Thing;",
    )?;
    let changes = project
        .tracker
        .reconcile_paths(&[RelativePath::new("vendor/new/missing.rs")?])?;
    assert!(missing.is_affected_by(&index.update(ProjectUpdate::new(
        &project.snapshot(),
        &changes,
        &[]
    ))));
    let created = index.resolve(&source).ok_or("missing source")?;
    assert_targets(
        &created,
        "helper::Thing",
        &[local(&source, "vendor/new/missing.rs")?],
    );
    Ok(())
}
