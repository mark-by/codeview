use codeview_model::{
    ByteOffset, DependencyKind, DependencyRecord, DependencyTarget, FileId, GraphRevision, RootId,
    TextRange,
};

use crate::{
    ByteSize, DisplayFilter, EdgeId, FileGraph, FolderId, GraphDelta, GraphError, NodeId,
    ProjectionOptions, StaticGraph,
};

fn file(path: &str) -> FileId {
    let root = RootId::from_uuid("00000000-0000-0000-0000-000000000000".parse().unwrap());
    FileId::new(root, path.parse().unwrap())
}

fn dependency(source: &FileId, target: &FileId) -> DependencyRecord {
    DependencyRecord::new(
        source.clone(),
        "./dep".into(),
        TextRange::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap(),
    )
    .with_target(DependencyTarget::Resolved(target.clone()))
}

#[test]
fn file_graph_clones_share_edge_storage() {
    // Arrange: один набор рёбер нужен графу и снимку.
    let source = file("main.rs");
    let target = file("dep.rs");
    let edges = (0..100_000)
        .map(|key| (key, dependency(&source, &target)))
        .collect();
    let graph = FileGraph::new(ByteSize::new(1), edges);

    // Act: снимок получает копию описания файла.
    let snapshot = graph.clone();

    // Assert: копия не дублирует карту зависимостей.
    assert!(std::ptr::eq(graph.edges(), snapshot.edges()));
}

#[test]
fn projection_keeps_occurrence_locations_independent_of_edge_keys()
-> Result<(), Box<dyn std::error::Error>> {
    let a = file("README.md");
    let b = file("guide.md");
    let id = EdgeId::new(a.clone(), 5);
    for (start, end) in [(10, 11), (40, 41)] {
        let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(end))?;
        let reference = DependencyRecord::new(a.clone(), "guide.md".into(), range)
            .with_target(DependencyTarget::Resolved(b.clone()))
            .with_target_range(Some(range));
        let mut delta = GraphDelta::default();
        delta.set_file(
            a.clone(),
            FileGraph::new(ByteSize::new(60), [(5, reference)].into()),
        );
        delta.set_file(
            b.clone(),
            FileGraph::new(ByteSize::new(15), std::collections::BTreeMap::new()),
        );
        let mut graph = StaticGraph::default();
        graph.apply(GraphRevision::INITIAL, delta)?;
        let projection = graph.project(&ProjectionOptions::default());
        let edge = projection.edges().next().ok_or("в проекции нет связи")?;
        assert!(edge.source_edge_ids().eq([&id]));
        assert!(edge.source_ranges().eq([range]));
        assert!(edge.target_ranges().eq([Some(range)]));
    }
    Ok(())
}

#[test]
fn projection_counts_distinct_facts_per_directed_pair_without_self_loops() {
    let a = file("a.rs");
    let b = file("b.rs");
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(
        a.clone(),
        FileGraph::new(
            ByteSize::new(1),
            [
                (0, dependency(&a, &a)),
                (1, dependency(&a, &b)),
                (2, dependency(&a, &b).with_kind(DependencyKind::Reference)),
            ]
            .into(),
        ),
    );
    delta.set_file(
        b.clone(),
        FileGraph::new(ByteSize::new(1), [(0, dependency(&b, &a))].into()),
    );
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let projection = graph.project(&ProjectionOptions::default());
    let pairs: Vec<_> = projection
        .edges()
        .map(|pair| (pair.source(), pair.target(), pair.source_edge_ids().len()))
        .collect();
    let a_node = NodeId::File(a.clone());
    let b_node = NodeId::File(b);
    assert_eq!(pairs, [(&a_node, &b_node, 2), (&b_node, &a_node, 1)]);
    assert!(graph.edge(&EdgeId::new(a, 0)).is_some());
}

#[test]
fn collapsed_ancestors_aggregate_external_edges_without_losing_provenance() {
    let a = file("pkg/nested/a.rs");
    let b = file("pkg/b.rs");
    let c = file("other/c.rs");
    let outer = FolderId::new(a.root(), "pkg".parse().unwrap());
    let inner = FolderId::new(a.root(), "pkg/nested".parse().unwrap());
    let other = FolderId::new(a.root(), "other".parse().unwrap());
    let expanded = NodeId::File(a.clone());
    assert_eq!(expanded.parent(), Some(inner.clone()));
    assert_eq!(NodeId::Folder(inner.clone()).parent(), Some(outer.clone()));
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(
        a.clone(),
        FileGraph::new(
            ByteSize::new(5),
            [(1, dependency(&a, &c)), (9, dependency(&a, &b))].into(),
        ),
    );
    delta.set_file(
        b.clone(),
        FileGraph::new(
            ByteSize::new(7),
            [(1, dependency(&b, &c).with_kind(DependencyKind::Reference))].into(),
        ),
    );
    delta.set_file(
        c.clone(),
        FileGraph::new(ByteSize::new(3), [(1, dependency(&c, &a))].into()),
    );
    graph.apply(GraphRevision::INITIAL, delta).unwrap();

    let mut options = ProjectionOptions::default();
    for folder in [&outer, &inner, &other] {
        options.set_collapsed(folder.clone(), true);
    }
    let projected = graph.project(&options);
    let outer = NodeId::Folder(outer);
    let other = NodeId::Folder(other);
    assert_eq!(projected.endpoint(&a), Some(&outer));
    assert_eq!(projected.endpoint(&c), Some(&other));
    assert!(!projected.nodes().contains_key(&NodeId::Folder(inner)));
    assert_eq!(projected.nodes().get(&outer), Some(&ByteSize::new(12)));

    let forward = projected
        .edges()
        .find(|edge| edge.source() == &outer)
        .unwrap();
    assert_eq!(forward.target(), &other);
    assert_eq!(
        forward.source_edge_ids().cloned().collect::<Vec<_>>(),
        [EdgeId::new(b.clone(), 1), EdgeId::new(a.clone(), 1)]
    );
    let reverse = projected
        .edges()
        .find(|edge| edge.source() == &other)
        .unwrap();
    assert_eq!(reverse.target(), &outer);
    assert_eq!(
        reverse.source_edge_ids().cloned().collect::<Vec<_>>(),
        [EdgeId::new(c, 1)]
    );
    let mut eye = DisplayFilter::default();
    eye.set_edge_visible(EdgeId::new(a.clone(), 1), false);
    let displayed = projected
        .display_edges(&eye)
        .find(|(edge, _)| edge.source() == &outer)
        .unwrap();
    assert_eq!(displayed.1, [&EdgeId::new(file("pkg/b.rs"), 1)]);
    eye.set_kind_visible(DependencyKind::Reference, false);
    assert!(
        projected
            .display_edges(&eye)
            .all(|(edge, _)| edge.source() != &outer)
    );
    options.set_file_in_layout(b.clone(), false);
    let filtered = graph.project(&options);
    assert_eq!(filtered.endpoint(&b), None);
    assert_eq!(filtered.nodes().get(&outer), Some(&ByteSize::new(5)));
    let forward = filtered
        .edges()
        .find(|edge| edge.source() == &outer)
        .unwrap();
    assert!(forward.source_edge_ids().eq([&EdgeId::new(a.clone(), 1)]));
    options.set_file_in_layout(b, true);
    assert_eq!(graph.project(&options), projected);
    assert!(graph.edge(&EdgeId::new(a, 9)).is_some());
}

#[test]
fn external_dependency_is_stored_but_not_scheduled_for_resolution() -> Result<(), GraphError> {
    let source = file("main.rs");
    let target = file("dep.rs");
    let id = EdgeId::new(source.clone(), 4);
    let external = dependency(&source, &target).with_target(DependencyTarget::External);
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(
        source,
        FileGraph::new(ByteSize::new(4), [(4, external.clone())].into()),
    );
    graph.apply(GraphRevision::INITIAL, delta)?;
    assert_eq!(graph.edge(&id), Some(&external));
    assert_eq!(graph.unresolved(external.specifier()).count(), 0);
    assert_eq!(graph.dependents(&target).count(), 0);
    Ok(())
}

#[test]
fn replacing_files_updates_reverse_indexes_and_rejects_stale_or_invalid_batches() {
    let a = file("a.rs");
    let b = file("b.rs");
    let id = EdgeId::new(a.clone(), 4);
    let resolved = dependency(&a, &b);
    let unresolved = resolved.clone().with_target(DependencyTarget::Unresolved);
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(
        a.clone(),
        FileGraph::new(ByteSize::new(4), [(4, resolved.clone())].into()),
    );
    let revision = graph.apply(GraphRevision::INITIAL, delta).unwrap();
    assert_eq!(graph.dependents(&b).collect::<Vec<_>>(), [&id]);
    let mut invalid = GraphDelta::default();
    invalid.remove_file(a.clone());
    invalid.set_file(
        b.clone(),
        FileGraph::new(ByteSize::new(1), [(4, unresolved.clone())].into()),
    );
    assert_eq!(
        graph.apply(revision, invalid),
        Err(GraphError::MismatchedSource(EdgeId::new(b.clone(), 4)))
    );
    assert_eq!(graph.revision(), revision);
    assert_eq!(graph.edge(&id), Some(&resolved));
    assert!(graph.dependents(&b).eq([&id]));
    assert_eq!(graph.unresolved("./dep").count(), 0);

    let mut stale = GraphDelta::default();
    stale.remove_file(a.clone());
    assert_eq!(
        graph.apply(GraphRevision::INITIAL, stale),
        Err(GraphError::StaleRevision)
    );
    assert_eq!(graph.edge(&id), Some(&resolved));

    let mut replace = GraphDelta::default();
    replace.set_file(
        a.clone(),
        FileGraph::new(ByteSize::new(4), [(4, unresolved)].into()),
    );
    let revision = graph.apply(revision, replace.clone()).unwrap();
    assert_eq!(graph.dependents(&b).count(), 0);
    assert_eq!(graph.unresolved("./dep").cloned().collect::<Vec<_>>(), [id]);
    assert_eq!(graph.apply(revision, replace).unwrap(), revision);

    let mut remove = GraphDelta::default();
    remove.remove_file(a);
    graph.apply(revision, remove).unwrap();
    assert_eq!(graph.unresolved("./dep").count(), 0);
}
