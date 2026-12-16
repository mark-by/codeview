use codeview_graph::{ByteSize, FileGraph, GraphDelta};
use codeview_model::{ByteOffset, DependencyRecord, GraphRevision, RootId, TextRange};

use super::*;

#[test]
fn lens_counts_distinct_neighbours_and_limits_the_maximum_to_the_folder() {
    let root = RootId::new();
    let source = FileId::new(root, "src/main.rs".parse().unwrap());
    let target = FileId::new(root, "src2/lib.rs".parse().unwrap());
    let scope = FolderId::new(root, "src".parse().unwrap());
    let edge = |file: &FileId| {
        let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap();
        DependencyRecord::new(source.clone(), "lib".into(), range)
            .with_target(DependencyTarget::Resolved(file.clone()))
    };
    let mut delta = GraphDelta::default();
    let edges = [(0, edge(&source)), (1, edge(&target)), (2, edge(&target))];
    delta.set_file(
        source.clone(),
        FileGraph::new(ByteSize::new(5), edges.into()),
    );
    delta.set_file(
        target.clone(),
        FileGraph::new(ByteSize::new(19), std::collections::BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let lens = |metric, folder| CanvasLens::prepare(&graph, (metric, folder), |_| None);

    let sizes = lens(LensMetric::FileSize, Some(&scope));
    assert_eq!(sizes.maximum(), Some((&source, 5)));
    assert_eq!(sizes.colour(&target), None);
    let original = crate::canvas::palette::file_colour("main.rs");
    assert_ne!(
        crate::canvas::node::file_colour(&source, Some(&sizes)),
        original
    );
    assert_eq!(
        crate::canvas::node::file_colour(&target, Some(&sizes)),
        original
    );
    assert_eq!(crate::canvas::node::file_colour(&source, None), original);
    let incoming = lens(LensMetric::Incoming, None);
    assert_eq!(incoming.maximum(), Some((&target, 1)));
    assert_eq!(
        incoming.colour(&target),
        CanvasLens::scale().last().copied()
    );
    assert_eq!(
        incoming.colour(&source),
        CanvasLens::scale().first().copied()
    );
    let outgoing = lens(LensMetric::Outgoing, Some(&scope));
    assert_eq!(outgoing.maximum(), Some((&source, 1)));
}
