use super::{
    Extent, FolderId, GraphDelta, GraphRevision, NodeId, ProjectionOptions, StaticGraph, TreeMap,
    content, file,
};

#[test]
fn snapshot_from_sizes_matches_expanded_projection() {
    // Вложенные папки, пустой файл и сумма больше u64::MAX.
    let files = [
        (file("src/sub/large"), u64::MAX),
        (file("src/sub/small"), 1),
        (file("src/empty"), 0),
        (file("root"), 37),
    ];
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (id, bytes) in &files {
        delta.set_file(id.clone(), content(id, &[], *bytes));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let extent = Extent::new(1200, 800);
    let mut reference = TreeMap::default();
    reference
        .update(&graph.project(&ProjectionOptions::default()), extent)
        .unwrap();

    let sizes = files
        .iter()
        .map(|(id, bytes)| (id, super::ByteSize::new(*bytes)));
    let revisions = (graph.revision(), reference.snapshot().revision());
    let snapshot = TreeMap::from_sizes(sizes, extent, revisions);

    assert_eq!(&snapshot, reference.snapshot());
}

#[test]
fn tree_map_nests_children_and_assigns_area_in_proportion_to_file_bytes() {
    let a = file("pkg/a.rs");
    let b = file("pkg/b.rs");
    let c = file("c.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, bytes) in [(&a, 30), (&b, 10), (&c, 60)] {
        delta.set_file(node.clone(), content(node, &[], bytes));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let folder = FolderId::new(a.root(), "pkg".parse().unwrap());
    let mut options = ProjectionOptions::default();
    let mut tree = TreeMap::default();
    let bounds = Extent::new(100, 100);
    tree.update(&graph.project(&options), bounds).unwrap();
    let parent = tree
        .snapshot()
        .rect(&NodeId::Folder(folder.clone()))
        .unwrap();
    let child = tree.snapshot().rect(&NodeId::File(a.clone())).unwrap();
    assert!(parent.width().mul_add(parent.height(), -4_000.0).abs() < 1e-8);
    assert!(child.width().mul_add(child.height(), -3_000.0).abs() < 1e-8);
    assert!(child.x() >= parent.x() && child.y() >= parent.y());
    assert!(child.x() + child.width() <= parent.x() + parent.width() + 1e-8);
    assert!(child.y() + child.height() <= parent.y() + parent.height() + 1e-8);

    options.set_collapsed(folder.clone(), true);
    tree.update(&graph.project(&options), bounds).unwrap();
    assert!(tree.snapshot().rect(&NodeId::File(a)).is_none());
    assert_eq!(tree.snapshot().rect(&NodeId::Folder(folder)), Some(parent));
}

#[test]
fn tree_map_preserves_byte_ratios_and_zero_area_when_resized() {
    let small = file("pkg/a.rs");
    let large = file("pkg/b.rs");
    let empty = file("pkg/empty.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, bytes) in [(&small, 1_u64 << 32), (&large, 3_u64 << 32), (&empty, 0)] {
        delta.set_file(node.clone(), content(node, &[], bytes));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let projection = graph.project(&ProjectionOptions::default());
    let mut tree = TreeMap::default();
    tree.update(&projection, Extent::new(120, 80)).unwrap();
    let resized = tree.update(&projection, Extent::new(80, 120)).unwrap();
    assert!(resized.groups().iter().eq([&None]));
    let rect = |node| tree.snapshot().rect(&NodeId::File(node)).unwrap();
    let small = rect(small);
    let large = rect(large);
    let empty = rect(empty);
    assert!((small.height() - 30.0).abs() < 1e-8);
    assert!((large.height() - 90.0).abs() < 1e-8);
    assert!((small.y() + small.height() - large.y()).abs() < 1e-8);
    assert!((large.y() + large.height() - 120.0).abs() < 1e-8);
    assert!(empty.height().abs() < 1e-8);
}
