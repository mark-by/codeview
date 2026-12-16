use codeview_canvas::ExpansionState;
use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, StaticGraph};
use codeview_model::{FileId, GraphRevision, RootId};
use codeview_persistence::{WorkspaceRoot, WorkspaceSettings};

use crate::app::view_state::{SnapshotExpansion, apply_snapshot_expansion};

#[test]
fn expand_all_and_saved_view_include_explicitly_opened_dependencies() {
    let root = RootId::new();
    let file = FileId::new(root, "vendor/pkg/lib.go".parse().unwrap());
    let vendor = FolderId::new(root, "vendor".parse().unwrap());
    let mut expansion = ExpansionState::default();
    apply_snapshot_expansion(&mut expansion, [&file].into_iter(), SnapshotExpansion::All);
    assert!(expansion.is_expanded(&vendor));

    let mut saved = WorkspaceSettings::new(WorkspaceRoot::new(root, "/keeper".into()).unwrap());
    saved.expansion_mut().expand(vendor.path().clone());
    expansion.clear();
    apply_snapshot_expansion(
        &mut expansion,
        [&file].into_iter(),
        SnapshotExpansion::new(true, Some(&saved)),
    );
    assert!(expansion.is_expanded(&vendor));
    assert!(!expansion.is_expanded(&FolderId::new(root, "vendor/pkg".parse().unwrap())));
}

#[test]
fn fresh_project_folds_dependencies_but_one_click_restores_their_children() {
    let root = RootId::new();
    let files = [
        "vendor/example.org/lib/main.go",
        "web/node_modules/example/index.js",
        "internal/vendor_api/store.go",
    ]
    .map(|path| FileId::new(root, path.parse().unwrap()));
    let folder = |path: &str| FolderId::new(root, path.parse().unwrap());
    let mut expansion = ExpansionState::default();
    apply_snapshot_expansion(
        &mut expansion,
        files.iter(),
        SnapshotExpansion::new(true, None),
    );

    for path in ["vendor", "web/node_modules"] {
        assert!(!expansion.is_expanded(&folder(path)), "{path}");
    }
    for path in [
        "vendor/example.org",
        "vendor/example.org/lib",
        "web",
        "web/node_modules/example",
        "internal/vendor_api",
    ] {
        assert!(expansion.is_expanded(&folder(path)), "{path}");
    }
    expansion.toggle(folder("vendor"));
    apply_snapshot_expansion(
        &mut expansion,
        files.iter(),
        SnapshotExpansion::new(false, None),
    );
    assert!(expansion.is_expanded(&folder("vendor")));
}

#[test]
fn fresh_root_shows_files_below_the_third_folder_without_clicking() {
    let (graph, [crates, canvas, src, detail]) = fixture();
    let mut expansion = ExpansionState::default();

    apply_snapshot_expansion(
        &mut expansion,
        graph.files().keys(),
        SnapshotExpansion::new(true, None),
    );

    assert!(expansion.is_expanded(&crates));
    assert!(expansion.is_expanded(&canvas));
    assert!(expansion.is_expanded(&src));
    assert!(expansion.is_expanded(&detail));
}

#[test]
fn saved_empty_and_partial_expansion_override_fresh_defaults() {
    let (graph, [crates, canvas, src, _]) = fixture();
    let root = WorkspaceRoot::new(crates.root(), "/overview-fixture".into()).unwrap();
    let mut saved = WorkspaceSettings::new(root);
    for keep_crates in [false, true] {
        if keep_crates {
            saved.expansion_mut().expand(crates.path().clone());
        }
        let mut expansion = ExpansionState::default();
        expansion.expand(canvas.clone());
        expansion.expand(src.clone());

        apply_snapshot_expansion(
            &mut expansion,
            graph.files().keys(),
            SnapshotExpansion::new(true, Some(&saved)),
        );

        assert_eq!(expansion.is_expanded(&crates), keep_crates);
        assert!(!expansion.is_expanded(&canvas));
        assert!(!expansion.is_expanded(&src));
    }
}

#[test]
fn later_snapshots_keep_manual_collapse_and_expansion() {
    let (graph, [crates, canvas, src, detail]) = fixture();
    let mut expansion = ExpansionState::default();
    for folder in [&crates, &canvas, &src, &detail] {
        expansion.expand(folder.clone());
    }
    assert!(expansion.collapse(&canvas));

    apply_snapshot_expansion(
        &mut expansion,
        graph.files().keys(),
        SnapshotExpansion::new(false, None),
    );

    assert!(!expansion.is_expanded(&canvas));
    assert!(expansion.is_expanded(&crates));
    assert!(expansion.is_expanded(&src));
    assert!(expansion.is_expanded(&detail));
}

fn fixture() -> (StaticGraph, [FolderId; 4]) {
    let root = RootId::from_uuid(uuid::Uuid::nil());
    let file = FileId::new(root, "crates/canvas/src/tests/render.rs".parse().unwrap());
    let mut delta = GraphDelta::default();
    delta.set_file(
        file,
        FileGraph::new(ByteSize::new(1), std::collections::BTreeMap::default()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let folders = [
        "crates",
        "crates/canvas",
        "crates/canvas/src",
        "crates/canvas/src/tests",
    ]
    .map(|path| FolderId::new(root, path.parse().unwrap()));
    (graph, folders)
}
