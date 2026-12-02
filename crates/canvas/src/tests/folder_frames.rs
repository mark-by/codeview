use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RootId, TextRange,
};

use crate::{
    CanvasContent, CanvasMode, CanvasPoint, CanvasRect, CanvasScene, CanvasState, RenderNode,
    RenderSnapshot, Viewport,
};

fn root() -> RootId {
    RootId::from_uuid(Default::default())
}

fn viewport() -> Viewport {
    Viewport::new(2048.0, 1536.0)
}

#[test]
fn expanded_crate_frames_enclose_ranked_files_and_paint_before_them() {
    let (scene, _) = fixture();
    let snapshot = scene.snapshot();
    let crates = frame(snapshot, "crates");
    // Упаковочный резерв не закрашен и не должен перехватывать щелчок.
    let margin = CanvasPoint::new(
        crates.bounds().origin().x() - 1.0,
        crates.bounds().center().y(),
    );
    assert_eq!(snapshot.hit_test(margin), None);
    assert!(
        !snapshot
            .nodes_in(CanvasRect::new(margin, 0.1, 0.1))
            .contains(crates.id())
    );
    let app = frame(snapshot, "crates/app");
    let canvas = frame(snapshot, "crates/canvas");
    let graph = frame(snapshot, "crates/graph");
    for (parent, child) in [
        (crates, app),
        (crates, canvas),
        (crates, graph),
        (app, frame(snapshot, "crates/app/src")),
        (graph, frame(snapshot, "crates/graph/src")),
        (canvas, card(snapshot, "crates/canvas/src/lib.rs")),
        (canvas, card(snapshot, "crates/canvas/src/scene.rs")),
    ] {
        let parent_index = snapshot
            .nodes()
            .iter()
            .position(|node| node.id() == parent.id());
        let child_index = snapshot
            .nodes()
            .iter()
            .position(|node| node.id() == child.id());
        assert!(parent_index < child_index);
        assert!(parent.bounds().contains(child.bounds().origin()));
        assert!(parent.bounds().contains(CanvasPoint::new(
            child.bounds().right(),
            child.bounds().bottom()
        )));
    }
    for (a, b) in [(app, canvas), (app, graph), (canvas, graph)] {
        assert!(!a.bounds().intersects(b.bounds()));
    }
    assert!(app.bounds().right() < canvas.bounds().origin().x());
    assert!(canvas.bounds().right() < graph.bounds().origin().x());
    let importer = card(snapshot, "crates/canvas/src/lib.rs");
    let imported = card(snapshot, "crates/canvas/src/scene.rs");
    assert!(importer.bounds().right() < imported.bounds().origin().x());
    assert_eq!(
        snapshot.hit_test(importer.bounds().center()),
        Some(importer.id())
    );
}

#[test]
fn repeated_directory_basenames_get_shortest_unique_suffixes() {
    let (scene, _) = fixture();
    let snapshot = scene.snapshot();
    assert_eq!(frame(snapshot, "crates/app/src").label(), "app/src");
    assert_eq!(frame(snapshot, "crates/graph/src").label(), "graph/src");
    assert_eq!(frame(snapshot, "crates/canvas").label(), "canvas/src");
}

#[test]
fn compound_frame_uses_outer_id_without_losing_inner_collapse_endpoint() {
    let (mut scene, mut state) = fixture();
    let outer = folder("crates/canvas");
    let inner = folder("crates/canvas/src");
    let snapshot = scene.snapshot();
    let compound = frame(snapshot, outer.path().as_str());
    assert_eq!(compound.label(), "canvas/src");
    assert!(!compound.is_collapsed());
    assert!(
        !snapshot
            .nodes()
            .iter()
            .any(|node| node.id() == &NodeId::Folder(inner.clone()))
    );
    let origin = compound.bounds().origin();
    let inset = 8.0 * state.camera().zoom();
    let title = CanvasPoint::new(origin.x() + inset, origin.y() + inset);
    assert_eq!(scene.label_target(&outer, 1), NodeId::Folder(outer.clone()));
    assert_eq!(scene.label_target(&outer, 0), NodeId::Folder(inner.clone()));
    let inner_id = NodeId::Folder(inner.clone());
    let inner_bounds = CanvasRect::from_layout(scene.node(&inner_id).unwrap(), state.camera());
    let inner_origin = inner_bounds.origin();
    let inner_title = CanvasPoint::new(inner_origin.x() + inset, inner_origin.y() + inset);
    assert_eq!(title, inner_title);
    assert_eq!(snapshot.hit_test(inner_title), Some(&inner_id));

    assert!(state.expansion_mut().collapse(&inner));
    refresh_fitted(&mut scene, &mut state);
    assert_eq!(
        frame(scene.snapshot(), outer.path().as_str()).label(),
        "canvas"
    );
    assert!(frame(scene.snapshot(), inner.path().as_str()).is_collapsed());
    assert!(
        scene
            .snapshot()
            .edges()
            .iter()
            .any(|edge| edge.target() == &NodeId::Folder(inner.clone()))
    );

    assert!(state.expansion_mut().expand(inner));
    assert!(state.expansion_mut().collapse(&outer));
    refresh_fitted(&mut scene, &mut state);
    assert!(frame(scene.snapshot(), outer.path().as_str()).is_collapsed());
    assert!(
        scene
            .snapshot()
            .edges()
            .iter()
            .any(|edge| edge.target() == &NodeId::Folder(outer.clone()))
    );
}

#[test]
fn dirty_subtree_stays_marked_in_compound_collapsed_and_tree_map_frames() {
    let outer = folder("crates/canvas");
    let inner = folder("crates/canvas/src");
    let (mut scene, mut state) =
        fixture_with_dirty_folders([folder("crates"), outer.clone(), inner.clone()].into());
    let snapshot = scene.snapshot();
    assert_eq!(frame(snapshot, "crates/canvas").label(), "canvas/src");
    assert!(frame(snapshot, "crates/canvas").is_dirty_folder());
    assert!(frame(snapshot, "crates").is_dirty_folder());
    assert!(!frame(snapshot, "crates/app").is_dirty_folder());
    assert!(!card(snapshot, "crates/canvas/src/lib.rs").is_dirty_folder());

    assert!(state.expansion_mut().collapse(&inner));
    state.selection_mut().replace_node(NodeId::Folder(inner));
    for mode in [CanvasMode::Graph, CanvasMode::TreeMap] {
        scene.set_mode(mode);
        refresh_fitted(&mut scene, &mut state);
        let collapsed = frame(scene.snapshot(), "crates/canvas/src");
        assert!(collapsed.is_collapsed());
        assert!(collapsed.is_dirty_folder());
        assert!(collapsed.is_selected());
    }
}

fn fixture() -> (CanvasScene, CanvasState) {
    fixture_with_dirty_folders(BTreeSet::new())
}

fn fixture_with_dirty_folders(dirty_folders: BTreeSet<FolderId>) -> (CanvasScene, CanvasState) {
    let entries = [
        ("crates/app/Cargo.toml", None),
        ("crates/app/src/lib.rs", Some("crates/canvas/src/lib.rs")),
        (
            "crates/canvas/src/lib.rs",
            Some("crates/canvas/src/scene.rs"),
        ),
        (
            "crates/canvas/src/scene.rs",
            Some("crates/graph/src/lib.rs"),
        ),
        ("crates/graph/Cargo.toml", None),
        (
            "crates/graph/src/lib.rs",
            Some("crates/graph/src/projection.rs"),
        ),
        ("crates/graph/src/projection.rs", None),
    ];
    let mut delta = GraphDelta::default();
    let mut state = CanvasState::default();
    for (path, target) in entries {
        let file = file(path);
        let mut parent = NodeId::File(file.clone()).parent();
        while let Some(folder) = parent {
            parent = folder.parent();
            state.expansion_mut().expand(folder);
        }
        let edges = target.map_or_else(BTreeMap::new, |target| {
            let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap();
            let edge = DependencyRecord::new(file.clone(), "dep".into(), range)
                .with_target(DependencyTarget::Resolved(self::file(target)));
            [(0, edge)].into()
        });
        delta.set_file(file, FileGraph::new(ByteSize::new(1), edges));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let content = CanvasContent::new(Arc::new(graph), BTreeMap::new(), dirty_folders);
    let mut scene = CanvasScene::from_content(content, viewport()).unwrap();
    refresh_fitted(&mut scene, &mut state);
    (scene, state)
}

fn refresh_fitted(scene: &mut CanvasScene, state: &mut CanvasState) {
    let viewport = viewport();
    scene.refresh(state, viewport).unwrap();
    assert!(
        state
            .camera_mut()
            .fit_to(scene.snapshot().content(), viewport)
    );
    scene.refresh(state, viewport).unwrap();
}

fn file(path: &str) -> FileId {
    FileId::new(root(), path.parse().unwrap())
}

fn folder(path: &str) -> FolderId {
    FolderId::new(root(), path.parse().unwrap())
}

fn frame<'a>(snapshot: &'a RenderSnapshot, path: &str) -> &'a RenderNode {
    render_node(snapshot, &NodeId::Folder(folder(path)))
}

fn card<'a>(snapshot: &'a RenderSnapshot, path: &str) -> &'a RenderNode {
    render_node(snapshot, &NodeId::File(file(path)))
}

fn render_node<'a>(snapshot: &'a RenderSnapshot, id: &NodeId) -> &'a RenderNode {
    snapshot
        .nodes()
        .iter()
        .find(|node| node.id() == id)
        .unwrap()
}
