use std::sync::Arc;

use codeview_graph::{ByteSize, FileGraph, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RootId, TextRange,
};

use crate::{CanvasScene, CanvasState, RenderSnapshot, SourceExcerpt, Viewport};

fn file(path: &str) -> FileId {
    static ROOT: std::sync::LazyLock<RootId> = std::sync::LazyLock::new(RootId::new);
    FileId::new(*ROOT, path.parse().unwrap())
}

fn viewport() -> Viewport {
    Viewport::new(12000., 12000.)
}

fn scene() -> CanvasScene {
    let mut delta = GraphDelta::default();
    let mut sources = std::collections::BTreeMap::new();
    for (name, targets) in [
        ("a.rs", &["b.rs"][..]),
        ("b.rs", &["c.rs", "side.rs"]),
        ("c.rs", &["d.rs"]),
        ("d.rs", &["e.rs"]),
        ("e.rs", &["d.rs"]),
        ("side.rs", &[]),
        ("other.rs", &["d.rs"]),
    ] {
        let source = file(name);
        let dependencies = (0_u32..)
            .zip(targets)
            .map(|(key, target)| {
                let start = key.checked_mul(2).unwrap();
                let end = start.checked_add(1).unwrap();
                let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
                let record = DependencyRecord::new(source.clone(), "dep".into(), range)
                    .with_target(DependencyTarget::Resolved(file(target)));
                (key, record)
            })
            .collect();
        if name != "d.rs" {
            sources.insert(source.clone(), Arc::new(SourceExcerpt::new("x\ny")));
        }
        delta.set_file(source, FileGraph::new(ByteSize::new(3), dependencies));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    CanvasScene::new(Arc::new(graph), sources, viewport()).unwrap()
}

fn pairs(snapshot: &RenderSnapshot) -> Vec<(NodeId, NodeId)> {
    let mut pairs: Vec<_> = snapshot
        .edges()
        .iter()
        .map(|edge| (edge.source().clone(), edge.target().clone()))
        .collect();
    pairs.sort();
    pairs
}

fn pair(source: &str, target: &str) -> (NodeId, NodeId) {
    (NodeId::File(file(source)), NodeId::File(file(target)))
}

#[test]
fn depth_follows_each_direction_without_turning_at_intermediate_nodes() {
    let mut scene = scene();
    let revision = scene.snapshot().revision();
    let mut state = CanvasState::default();
    state.selection_mut().replace_file(file("c.rs"));
    let display = state.filters_mut().display_mut();
    display.set_depth(2);
    display.set_ordinary_edge_limit(0);

    scene.refresh(&state, viewport()).unwrap();

    let snapshot = scene.snapshot();
    assert_eq!(snapshot.revision(), revision);
    assert_eq!(
        pairs(snapshot),
        [
            pair("a.rs", "b.rs"),
            pair("b.rs", "c.rs"),
            pair("c.rs", "d.rs"),
            pair("d.rs", "e.rs"),
        ]
    );
    let b = snapshot
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(file("b.rs")))
        .unwrap();
    assert_eq!(b.dependency_rows(), [0]);
}

#[test]
fn direction_and_selection_changes_replace_focused_routes_even_in_a_cycle() {
    let mut scene = scene();
    let mut state = CanvasState::default();
    for (name, outgoing, depth, expected) in [
        (
            "c.rs",
            true,
            10,
            vec![
                pair("c.rs", "d.rs"),
                pair("d.rs", "e.rs"),
                pair("e.rs", "d.rs"),
            ],
        ),
        ("c.rs", true, 1, vec![pair("c.rs", "d.rs")]),
        (
            "c.rs",
            false,
            10,
            vec![pair("a.rs", "b.rs"), pair("b.rs", "c.rs")],
        ),
        ("b.rs", false, 10, vec![pair("a.rs", "b.rs")]),
    ] {
        state.selection_mut().replace_file(file(name));
        let display = state.filters_mut().display_mut();
        display.set_depth(depth);
        display.set_incoming(!outgoing);
        display.set_outgoing(outgoing);

        scene.refresh(&state, viewport()).unwrap();

        assert_eq!(pairs(scene.snapshot()), expected);
    }
}

#[test]
fn hidden_static_routes_leave_no_row_highlights_in_overview_or_focus() {
    let mut scene = scene();
    assert_ne!(scene.snapshot().edges().len(), 0);
    for paths_only in [true, false] {
        let mut state = CanvasState::default();
        let display = state.filters_mut().display_mut();
        display.set_only_selected_paths(paths_only);
        display.set_incoming(paths_only);
        display.set_outgoing(paths_only);
        for selected in [false, true] {
            if selected {
                state.selection_mut().replace_file(file("c.rs"));
            }

            scene.refresh(&state, viewport()).unwrap();

            let snapshot = scene.snapshot();
            assert_eq!(snapshot.edges().len(), 0);
            assert!(
                snapshot
                    .nodes()
                    .iter()
                    .all(|node| node.dependency_rows().is_empty())
            );
        }
    }
}

#[test]
fn disabling_highlight_keeps_focused_routes_outside_the_ordinary_budget() {
    let mut scene = scene();
    let mut state = CanvasState::default();
    state.selection_mut().replace_file(file("c.rs"));
    let display = state.filters_mut().display_mut();
    display.set_ordinary_edge_limit(0);
    display.set_highlight_selected_connections(false);

    scene.refresh(&state, viewport()).unwrap();

    let snapshot = scene.snapshot();
    assert_eq!(
        pairs(snapshot),
        [pair("b.rs", "c.rs"), pair("c.rs", "d.rs")]
    );
    assert!(
        snapshot
            .edges()
            .iter()
            .all(|edge| !edge.geometry.is_file_focused())
    );
}
