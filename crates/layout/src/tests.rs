use codeview_graph::{
    ByteSize, DisplayFilter, FileGraph, FolderId, GraphDelta, NodeId, ProjectionOptions,
    StaticGraph,
};
use codeview_model::{
    ByteOffset, DependencyKind, DependencyRecord, DependencyTarget, FileId, GraphRevision, RootId,
    TextRange,
};

use crate::{CodeLayout, CodeMeasurements, Extent, TreeMap};

mod contracts;
mod fan;
mod reference;
mod spacing;
mod tree_map;

fn file(path: &str) -> FileId {
    let root = RootId::from_uuid("00000000-0000-0000-0000-000000000000".parse().unwrap());
    FileId::new(root, path.parse().unwrap())
}

fn content(source: &FileId, targets: &[&FileId], bytes: u64) -> FileGraph {
    FileGraph::new(
        ByteSize::new(bytes),
        targets
            .iter()
            .zip(0..)
            .map(|(target, id)| {
                let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap();
                let edge = DependencyRecord::new(source.clone(), "dep".into(), range)
                    .with_target(DependencyTarget::Resolved((*target).clone()));
                (id, edge)
            })
            .collect(),
    )
}

#[test]
fn eye_hides_edges_without_relayout_but_layout_filter_changes_columns() {
    let a = file("a.rs");
    let b = file("b.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(a.clone(), content(&a, &[&b], 1));
    delta.set_file(b.clone(), content(&b, &[], 1));
    graph.apply(GraphRevision::INITIAL, delta).unwrap();

    let mut options = ProjectionOptions::default();
    let projection = graph.project(&options);
    let mut code = CodeLayout::default();
    let measurements = CodeMeasurements::default();
    code.update(&projection, &measurements).unwrap();
    let initial = code.snapshot().clone();
    let a = NodeId::File(a);
    let b = NodeId::File(b);
    assert!(initial.rect(&a).unwrap().x() < initial.rect(&b).unwrap().x());

    let mut eye = DisplayFilter::default();
    eye.set_kind_visible(DependencyKind::Import, false);
    assert_eq!(projection.display_edges(&eye).count(), 0);
    assert!(code.update(&projection, &measurements).unwrap().is_clean());
    assert_eq!(code.snapshot(), &initial);

    options.set_kind_in_layout(DependencyKind::Import, false);
    let filtered = graph.project(&options);
    assert_eq!(filtered.edges().count(), 0);
    assert!(!code.update(&filtered, &measurements).unwrap().is_clean());
    assert!(
        (code.snapshot().rect(&a).unwrap().x() - code.snapshot().rect(&b).unwrap().x()).abs()
            < 1e-8
    );
}

#[test]
fn incremental_graph_and_layout_match_clean_rebuild_and_skip_unaffected_folder() {
    let a = file("pkg/a.rs");
    let b = file("pkg/b.rs");
    let c = file("other/c.rs");
    let mut graph = StaticGraph::default();
    let mut baseline = GraphDelta::default();
    for node in [&a, &b, &c] {
        baseline.set_file(node.clone(), content(node, &[], 3));
    }
    let revision = graph
        .apply(GraphRevision::INITIAL, baseline.clone())
        .unwrap();
    let options = ProjectionOptions::default();
    let measurements = CodeMeasurements::default();
    let mut incremental = CodeLayout::default();
    let mut tree = TreeMap::default();
    let bounds = Extent::new(200, 100);
    let before = graph.project(&options);
    tree.update(&before, bounds).unwrap();
    incremental.update(&before, &measurements).unwrap();

    let mut change = GraphDelta::default();
    change.set_file(a.clone(), content(&a, &[&b], 9));
    graph.apply(revision, change).unwrap();
    let projection = graph.project(&options);
    let dirty = incremental.update(&projection, &measurements).unwrap();
    let pkg = FolderId::new(a.root(), "pkg".parse().unwrap());
    let other = FolderId::new(a.root(), "other".parse().unwrap());
    assert!(dirty.groups().contains(&Some(pkg.clone())));
    assert!(!dirty.groups().contains(&Some(other.clone())));
    let tree_dirty = tree.update(&projection, bounds).unwrap();
    assert!(tree_dirty.groups().contains(&Some(pkg)));
    assert!(!tree_dirty.groups().contains(&Some(other)));

    baseline.set_file(a.clone(), content(&a, &[&b], 9));
    let mut clean_graph = StaticGraph::default();
    clean_graph.apply(GraphRevision::INITIAL, baseline).unwrap();
    let clean_projection = clean_graph.project(&options);
    assert!(projection.edges().eq(clean_projection.edges()));
    assert_eq!(projection.nodes(), clean_projection.nodes());
    assert!(graph.dependents(&b).eq(clean_graph.dependents(&b)));
    let mut clean = CodeLayout::default();
    clean.update(&clean_projection, &measurements).unwrap();
    assert_eq!(incremental.snapshot().rects(), clean.snapshot().rects());
    let mut clean_tree = TreeMap::default();
    clean_tree.update(&clean_projection, bounds).unwrap();
    assert_eq!(tree.snapshot().rects(), clean_tree.snapshot().rects());
}

#[test]
fn dependency_cycles_use_distinct_ranks_and_cross_folder_edges_rank_sibling_groups() {
    let entry = file("z-entry/entry.rs");
    let first = file("a-lib/a.rs");
    let second = file("a-lib/b.rs");
    let leaf = file("a-lib/c.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, targets) in [
        (&entry, [&first].as_slice()),
        (&first, [&second].as_slice()),
        (&second, [&first, &leaf].as_slice()),
        (&leaf, [].as_slice()),
    ] {
        delta.set_file(node.clone(), content(node, targets, 1));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut code = CodeLayout::default();
    code.update(
        &graph.project(&ProjectionOptions::default()),
        &CodeMeasurements::default(),
    )
    .unwrap();
    let rect = |node| code.snapshot().rect(&NodeId::File(node)).unwrap();
    let entry = rect(entry);
    let first = rect(first);
    let second = rect(second);
    assert!(entry.x() < first.x());
    assert!(first.x() < second.x());
    assert!(second.x() < rect(leaf).x());
}

#[test]
fn weighted_sibling_links_reorder_and_align_the_next_rank() {
    let tall = file("pkg/a-tall/a.rs");
    let low = file("pkg/b-low/b.rs");
    let first = file("pkg/c-first/c.rs");
    let second = file("pkg/d-second/d.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for (node, targets) in [
        (&tall, [&first, &second, &second, &second].as_slice()),
        (&low, [&first, &first, &first, &second].as_slice()),
        (&first, [].as_slice()),
        (&second, [].as_slice()),
    ] {
        delta.set_file(node.clone(), content(node, targets, 1));
    }
    let revision = graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut measurements = CodeMeasurements::new(Extent::new(100, 40), 20);
    measurements.set_size(NodeId::File(tall.clone()), Extent::new(100, 400));
    let mut layout = CodeLayout::default();
    let options = ProjectionOptions::default();
    layout
        .update(&graph.project(&options), &measurements)
        .unwrap();
    let folder_rect = |layout: &CodeLayout, file: &FileId| {
        let parent = NodeId::File(file.clone()).parent().unwrap();
        layout.snapshot().rect(&NodeId::Folder(parent)).unwrap()
    };
    let a = folder_rect(&layout, &tall);
    let b = folder_rect(&layout, &low);
    let c = folder_rect(&layout, &first);
    let d = folder_rect(&layout, &second);
    let center = |r: crate::Rect| r.height().mul_add(0.5, r.y());
    assert!(d.y() + d.height() <= c.y());
    assert!(d.y() > a.y());
    assert!(d.x() - (a.x() + a.width()) >= 40.0);
    assert!((center(a) - center(d)).abs() < (center(a) - center(c)).abs());
    assert!((center(b) - center(c)).abs() < (center(b) - center(d)).abs());

    let mut change = GraphDelta::default();
    change.set_file(
        tall.clone(),
        content(&tall, &[&first, &first, &first, &second], 1),
    );
    change.set_file(
        low.clone(),
        content(&low, &[&first, &second, &second, &second], 1),
    );
    graph.apply(revision, change).unwrap();
    let changed = graph.project(&options);
    let dirty = layout.update(&changed, &measurements).unwrap();
    let pkg = FolderId::new(tall.root(), "pkg".parse().unwrap());
    assert!(dirty.groups().contains(&Some(pkg)));
    assert!(folder_rect(&layout, &first).y() < folder_rect(&layout, &second).y());
    let mut clean = CodeLayout::default();
    clean.update(&changed, &measurements).unwrap();
    assert_eq!(layout.snapshot().rects(), clean.snapshot().rects());
}

#[test]
fn unrelated_siblings_pack_in_multiple_columns_without_overlap() {
    let ids: Vec<_> = (0..8).map(|i| file(&format!("pkg/{i}.rs"))).collect();
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    for id in &ids {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let projection = graph.project(&ProjectionOptions::default());
    let measurements = CodeMeasurements::default();
    let mut layout = CodeLayout::default();
    layout.update(&projection, &measurements).unwrap();
    let rects: Vec<_> = ids
        .into_iter()
        .map(|id| layout.snapshot().rect(&NodeId::File(id)).unwrap())
        .collect();

    let top = rects.iter().map(|r| r.y()).fold(f64::INFINITY, f64::min);
    let bottom = rects.iter().map(|r| r.y() + r.height()).fold(0.0, f64::max);
    assert!(bottom - top < 8.0 * 80.0);
    for (i, a) in rects.iter().enumerate() {
        for b in rects.iter().skip(i + 1) {
            assert!(
                a.x() + a.width() <= b.x()
                    || b.x() + b.width() <= a.x()
                    || a.y() + a.height() <= b.y()
                    || b.y() + b.height() <= a.y()
            );
        }
    }
    let mut rebuilt = CodeLayout::default();
    rebuilt.update(&projection, &measurements).unwrap();
    assert_eq!(layout.snapshot(), rebuilt.snapshot());
}
