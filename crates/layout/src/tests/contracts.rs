use super::{CodeLayout, CodeMeasurements, Extent, TreeMap, content, file};
use codeview_graph::{FolderId, GraphDelta, NodeId, ProjectionOptions, StaticGraph};
use codeview_model::GraphRevision;

#[test]
fn cycle_with_shortcut_to_leaf_preserves_longest_dependency_path() {
    let a = file("a.rs");
    let b = file("b.rs");
    let middle = file("middle.rs");
    let leaf = file("leaf.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, targets) in [
        (&a, [&b, &leaf].as_slice()),
        (&b, [&a, &middle].as_slice()),
        (&middle, [&leaf].as_slice()),
        (&leaf, [].as_slice()),
    ] {
        delta.set_file(node.clone(), content(node, targets, 1));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut code = CodeLayout::default();
    code.update(
        &graph.project(&ProjectionOptions::default()),
        &CodeMeasurements::new(Extent::new(40, 20), 8),
    )
    .unwrap();
    let x = |node| code.snapshot().rect(&NodeId::File(node)).unwrap().x();
    assert!(x(a) < x(b.clone()));
    assert!(x(b) < x(middle.clone()));
    assert!(x(middle.clone()) < x(leaf));
    assert!((x(middle) - 112.0).abs() < 1e-8);
}

#[test]
fn global_rank_places_a_six_step_path_between_the_two_cycle_nodes() {
    let cycle = [file("a.rs"), file("b.rs")];
    let chain = ["c.rs", "d.rs", "e.rs", "f.rs", "g.rs", "h.rs", "i.rs"].map(file);
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, target) in cycle.iter().zip(cycle.iter().rev()) {
        delta.set_file(node.clone(), content(node, &[target], 1));
    }
    for (node, target) in chain.iter().zip(chain.iter().skip(1)) {
        delta.set_file(node.clone(), content(node, &[target], 1));
    }
    let [.., leaf] = &chain;
    delta.set_file(leaf.clone(), content(leaf, &[], 1));
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut code = CodeLayout::default();
    code.update(
        &graph.project(&ProjectionOptions::default()),
        &CodeMeasurements::default(),
    )
    .unwrap();

    // В шкале f2208 у цикла 70 и 60, у начала цепочки 1 + 6 × 10.
    let x = |id| code.snapshot().rect(&NodeId::File(id)).unwrap().x();
    let [first, second] = cycle;
    let [start, ..] = chain;
    assert!(x(first) < x(start.clone()) && x(start) < x(second));
}

#[test]
fn weighted_treemap_turns_strips_as_the_remaining_region_changes_shape() {
    let ids = [file("a.rs"), file("b.rs"), file("c.rs")];
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (id, bytes) in ids.iter().zip([6, 3, 1]) {
        delta.set_file(id.clone(), content(id, &[], bytes));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut tree = TreeMap::default();
    tree.update(
        &graph.project(&ProjectionOptions::default()),
        Extent::new(10, 10),
    )
    .unwrap();

    // Координаты прямой пробы f2927 в docs/reverse/layout.md.
    for (id, expected) in ids.into_iter().zip([
        [0.0, 0.0, 6.0, 10.0],
        [6.0, 0.0, 4.0, 7.5],
        [6.0, 7.5, 4.0, 2.5],
    ]) {
        let rect = tree.snapshot().rect(&NodeId::File(id)).unwrap();
        let actual = [rect.x(), rect.y(), rect.width(), rect.height()];
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-8),
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn treemap_groups_equal_weights_in_a_strip_when_it_improves_the_aspect_ratio() {
    let ids = ["a.rs", "b.rs", "c.rs", "d.rs"].map(file);
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for id in &ids {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut tree = TreeMap::default();
    tree.update(
        &graph.project(&ProjectionOptions::default()),
        Extent::new(10, 10),
    )
    .unwrap();

    for (id, (x, y)) in ids
        .into_iter()
        .zip([(0.0, 0.0), (0.0, 5.0), (5.0, 0.0), (5.0, 5.0)])
    {
        let rect = tree.snapshot().rect(&NodeId::File(id)).unwrap();
        let actual = [rect.x(), rect.y(), rect.width(), rect.height()];
        assert!(
            actual
                .into_iter()
                .zip([x, y, 5.0, 5.0])
                .all(|(a, b)| (a - b).abs() < 1e-8),
            "{rect:?} should be the 5 × 5 square at ({x}, {y})"
        );
    }
}

#[test]
fn independent_code_cards_use_the_best_masonry_trial() {
    let ids = [file("a.rs"), file("b.rs"), file("c.rs")];
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for id in &ids {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut code = CodeLayout::default();
    code.update(
        &graph.project(&ProjectionOptions::default()),
        &CodeMeasurements::new(Extent::new(2, 2), 0),
    )
    .unwrap();

    for (id, (x, y)) in ids.into_iter().zip([(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)]) {
        let rect = code.snapshot().rect(&NodeId::File(id)).unwrap();
        assert!(
            (rect.x() - x).abs() < 1e-8 && (rect.y() - y).abs() < 1e-8,
            "{rect:?} should start at ({x}, {y})"
        );
    }
}

#[test]
fn tall_rank_wraps_sibling_frames_without_moving_targets_before_their_importer() {
    let importer = file("modules/entry.rs");
    let targets: Vec<_> = (0..8)
        .map(|index| file(&format!("modules/pkg-{index}/lib.rs")))
        .collect();
    let mut delta = GraphDelta::default();
    let references: Vec<_> = targets.iter().collect();
    delta.set_file(importer.clone(), content(&importer, &references, 1));
    for file in &targets {
        delta.set_file(file.clone(), content(file, &[], 1));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let parent = NodeId::Folder(FolderId::new(importer.root(), "modules".parse().unwrap()));
    let projection = graph.project(&ProjectionOptions::default());
    let mut layout = CodeLayout::default();
    let measurements = CodeMeasurements::new(Extent::new(100, 240), 20);
    layout.update(&projection, &measurements).unwrap();

    let rect = |node| layout.snapshot().rect(&node).unwrap();
    let parent = rect(parent);
    assert!(parent.height() < 5.0 * 240.0, "{parent:?}");
    let entry = rect(NodeId::File(importer));
    let frames: Vec<_> = targets
        .into_iter()
        .map(|id| rect(NodeId::Folder(NodeId::File(id).parent().unwrap())))
        .collect();
    for (i, frame) in frames.iter().enumerate() {
        assert!(frame.x() >= entry.x() + entry.width() + 40.0);
        for other in frames.iter().skip(i + 1) {
            assert!(
                frame.x() + frame.width() + 20.0 <= other.x()
                    || other.x() + other.width() + 20.0 <= frame.x()
                    || frame.y() + frame.height() + 20.0 <= other.y()
                    || other.y() + other.height() + 20.0 <= frame.y()
            );
        }
    }
}

#[test]
fn two_isolated_cards_use_free_space_beside_tall_dependency_columns() {
    let [entry, library, notes, guide] = ["entry.rs", "lib.rs", "notes.md", "guide.md"].map(file);
    let mut delta = GraphDelta::default();
    delta.set_file(entry.clone(), content(&entry, &[&library], 1));
    for file in [&library, &notes, &guide] {
        delta.set_file(file.clone(), content(file, &[], 1));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut measurements = CodeMeasurements::new(Extent::new(100, 480), 20);
    for file in [&notes, &guide] {
        measurements.set_size(NodeId::File(file.clone()), Extent::new(100, 140));
    }
    let mut layout = CodeLayout::default();
    layout
        .update(&graph.project(&ProjectionOptions::default()), &measurements)
        .unwrap();

    let rect = |id| layout.snapshot().rect(&NodeId::File(id)).unwrap();
    let library = rect(library);
    for file in [notes, guide] {
        let isolated = rect(file);
        assert!(isolated.x() >= library.x() + library.width() + 40.0);
        assert!(isolated.y() + isolated.height() <= library.y() + library.height());
    }
}

#[test]
fn large_sibling_frames_keep_visible_separation_when_fitted() {
    let [entry, library] = ["entry/main.rs", "library/lib.rs"].map(file);
    let mut delta = GraphDelta::default();
    delta.set_file(entry.clone(), content(&entry, &[&library], 1));
    delta.set_file(library.clone(), content(&library, &[], 1));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut layout = CodeLayout::default();
    layout
        .update(
            &graph.project(&ProjectionOptions::default()),
            &CodeMeasurements::new(Extent::new(2000, 2000), 20),
        )
        .unwrap();

    let frame = |file| {
        let parent = NodeId::File(file).parent().unwrap();
        layout.snapshot().rect(&NodeId::Folder(parent)).unwrap()
    };
    let left = frame(entry);
    let right = frame(library);
    let separation = right.x() - (left.x() + left.width());
    assert!(separation > 0.05 * left.width(), "{left:?} {right:?}");
}
