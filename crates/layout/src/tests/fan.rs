use super::{CodeLayout, CodeMeasurements, DependencyKind, Extent, GraphDelta, GraphRevision};
use super::{FileGraph, FileId, FolderId, NodeId, ProjectionOptions, StaticGraph, content, file};

use std::collections::BTreeMap;

fn declarations(imports: &FileGraph) -> FileGraph {
    let edges = imports
        .edges()
        .iter()
        .map(|(&id, edge)| (id, edge.clone().with_kind(DependencyKind::Module)))
        .collect();
    FileGraph::new(imports.size(), edges)
}

#[test]
fn module_declarations_form_one_column_despite_a_cycle_between_targets() {
    let entry = file("pkg/src/entry.rs");
    let a = file("pkg/src/a.rs");
    let b = file("pkg/src/b.rs");
    let c = file("pkg/src/c.rs");
    let mut baseline = GraphDelta::default();
    let imports = content(&entry, &[&a, &b, &c], 1);
    baseline.set_file(entry.clone(), declarations(&imports));
    baseline.set_file(a.clone(), content(&a, &[&b], 1));
    baseline.set_file(b.clone(), content(&b, &[&a, &c], 1));
    baseline.set_file(c.clone(), content(&c, &[], 1));
    let mut graph = StaticGraph::default();
    let revision = graph.apply(GraphRevision::INITIAL, baseline).unwrap();
    let mut layout = CodeLayout::default();
    let measurements = CodeMeasurements::new(Extent::new(100, 100), 20);
    let options = ProjectionOptions::default();
    let projection = graph.project(&options);
    assert_eq!(projection.edges().count(), 6);
    layout.update(&projection, &measurements).unwrap();

    let rect = |layout: &CodeLayout, file| layout.snapshot().rect(&NodeId::File(file)).unwrap();
    let hub = rect(&layout, entry.clone());
    let mut targets = [a.clone(), b.clone(), c.clone()].map(|file| rect(&layout, file));
    targets.sort_by(|left, right| left.y().total_cmp(&right.y()));
    assert!(
        targets
            .iter()
            .all(|target| target.x() >= hub.x() + hub.width() + 40.0)
    );
    for (top, bottom) in targets.iter().zip(targets.iter().skip(1)) {
        assert!((top.x() - bottom.x()).abs() < 1e-8, "{targets:?}");
        assert!(top.y() + top.height() + 20.0 <= bottom.y());
    }
    let [first, _, last] = targets;
    let target_center = (first.y() + last.y() + last.height()) * 0.5;
    assert!((hub.height().mul_add(0.5, hub.y()) - target_center).abs() < 1e-8);

    let mut change = GraphDelta::default();
    change.set_file(entry, imports);
    graph.apply(revision, change).unwrap();
    let ordinary_projection = graph.project(&options);
    assert!(
        !layout
            .update(&ordinary_projection, &measurements)
            .unwrap()
            .is_clean()
    );
    assert!(rect(&layout, a).x() < rect(&layout, b).x());
    assert!(rect(&layout, c).x() > hub.x());
}

#[test]
fn module_edges_collapsed_to_folder_siblings_keep_compact_outer_ranks() {
    let entry = file("workspace/entry/lib.rs");
    let modules =
        ["a", "b", "c", "d", "e", "f"].map(|name| file(&format!("workspace/{name}/lib.rs")));
    let targets: Vec<_> = modules.iter().collect();
    let imports = content(&entry, &targets, 1);
    let mut delta = GraphDelta::default();
    delta.set_file(entry.clone(), declarations(&imports));
    for file in &modules {
        delta.set_file(file.clone(), content(file, &[], 1));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut options = ProjectionOptions::default();
    let folder = |file: &FileId| NodeId::File(file.clone()).parent().unwrap();
    for file in std::iter::once(&entry).chain(&modules) {
        options.set_collapsed(folder(file), true);
    }
    let mut layout = CodeLayout::default();
    let measurements = CodeMeasurements::new(Extent::new(100, 100), 20);
    layout
        .update(&graph.project(&options), &measurements)
        .unwrap();

    let rect = |file| {
        layout
            .snapshot()
            .rect(&NodeId::Folder(folder(file)))
            .unwrap()
    };
    assert!(modules.iter().all(|file| rect(file).x() > rect(&entry).x()));
    let [first, ..] = &modules;
    assert!(modules.iter().any(|file| rect(file).x() > rect(first).x()));
}

#[test]
fn large_module_fan_uses_compact_vertical_lanes_inside_the_outer_layout() {
    let entry = file("workspace/pkg/src/entry.rs");
    let modules: Vec<_> = (0..23)
        .map(|i| file(&format!("workspace/pkg/src/m{i:02}.rs")))
        .collect();
    let peers = ["workspace/other/a.rs", "workspace/tool/b.rs"].map(file);
    let mut delta = GraphDelta::default();
    let targets: Vec<_> = modules.iter().collect();
    delta.set_file(entry.clone(), declarations(&content(&entry, &targets, 1)));
    for file in modules.iter().chain(&peers) {
        delta.set_file(file.clone(), content(file, &[], 1));
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut layout = CodeLayout::default();
    let mut measurements = CodeMeasurements::new(Extent::new(100, 100), 20);
    for file in &peers {
        measurements.set_size(NodeId::File(file.clone()), Extent::new(840, 840));
    }
    let projection = graph.project(&ProjectionOptions::default());
    layout.update(&projection, &measurements).unwrap();

    let rect = |file: &FileId| layout.snapshot().rect(&NodeId::File(file.clone())).unwrap();
    let hub = rect(&entry);
    let mut lanes = BTreeMap::new();
    for target in modules.iter().map(rect) {
        assert!(target.x() > hub.x() + hub.width());
        lanes
            .entry(target.x().to_bits())
            .or_insert_with(Vec::new)
            .push(target);
    }
    let counts: Vec<_> = lanes.values().map(Vec::len).collect();
    assert_eq!(counts, [8, 8, 7]);
    for lane in lanes.values_mut() {
        lane.sort_by(|a, b| a.y().total_cmp(&b.y()));
        for (a, b) in lane.iter().zip(lane.iter().skip(1)) {
            assert!(a.y() + a.height() + 20.0 <= b.y());
        }
    }
    let src = layout
        .snapshot()
        .rect(&NodeId::Folder(FolderId::new(
            entry.root(),
            "workspace/pkg/src".parse().unwrap(),
        )))
        .unwrap();
    let outer = layout
        .snapshot()
        .rect(&NodeId::Folder(FolderId::new(
            entry.root(),
            "workspace".parse().unwrap(),
        )))
        .unwrap();
    assert!(src.height() <= 1_000.0);
    assert!(outer.height() / outer.width() < 1.5);
}

#[test]
fn dependency_chain_through_another_folder_keeps_its_order_across_fan_targets() {
    let entry = file("pkg/start.rs");
    let a = file("pkg/a.rs");
    let b = file("pkg/b.rs");
    let other = file("pkg/other/step.rs");
    let mut delta = GraphDelta::default();
    delta.set_file(entry.clone(), declarations(&content(&entry, &[&a, &b], 1)));
    delta.set_file(a.clone(), content(&a, &[&other], 1));
    delta.set_file(other.clone(), content(&other, &[&b], 1));
    delta.set_file(b.clone(), content(&b, &[], 1));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut layout = CodeLayout::default();
    layout
        .update(
            &graph.project(&ProjectionOptions::default()),
            &CodeMeasurements::default(),
        )
        .unwrap();

    let rect = |id| layout.snapshot().rect(&id).unwrap();
    let first = rect(NodeId::File(a));
    let last = rect(NodeId::File(b));
    let middle = rect(NodeId::Folder(NodeId::File(other).parent().unwrap()));
    assert!(rect(NodeId::File(entry)).x() < first.x());
    assert!(first.x() < middle.x() && middle.x() < last.x());
}
