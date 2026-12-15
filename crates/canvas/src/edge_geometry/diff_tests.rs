use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{ByteSize, FileGraph, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RelativePath, RootId,
    TextRange,
};

use super::edit_row_center;
use crate::{
    CanvasContent, CanvasRect, CanvasScene, DiffHunk, DiffMode, DiffOptions, SourceExcerpt,
    Viewport,
};

#[test]
fn unified_route_tracks_wrap_and_gap_without_renumbering() -> Result<(), Box<dyn std::error::Error>>
{
    // Arrange: ссылка после переноса, а цель скрыта в начале второго файла.
    let root = RootId::new();
    let from = FileId::new(root, RelativePath::new("source.rs")?);
    let to = FileId::new(root, RelativePath::new("target.rs")?);
    let call = TextRange::new(ByteOffset::new(100), ByteOffset::new(101))?;
    let target = TextRange::new(ByteOffset::new(4), ByteOffset::new(5))?;
    let reference = DependencyRecord::new(from.clone(), "target".into(), call)
        .with_target(DependencyTarget::Resolved(to.clone()))
        .with_target_range(Some(target));
    let mut delta = GraphDelta::default();
    delta.set_file(
        from.clone(),
        FileGraph::new(ByteSize::new(101), [(1, reference)].into()),
    );
    delta.set_file(
        to.clone(),
        FileGraph::new(ByteSize::new(9), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let source = SourceExcerpt::new(&"x".repeat(101)).with_diff(
        Some(Arc::from("old")),
        vec![DiffHunk {
            old: 0..1,
            new: 0..1,
        }],
    );
    let destination = SourceExcerpt::new("a\nb\nc\nd\ne").with_diff(
        Some(Arc::from("a\nb\nc\nd\nold")),
        vec![DiffHunk {
            old: 4..5,
            new: 4..5,
        }],
    );
    let sources = [
        (from.clone(), Arc::new(source)),
        (to.clone(), Arc::new(destination)),
    ]
    .into();
    let options = DiffOptions {
        mode: DiffMode::Unified,
        collapse: true,
        context: 1,
        ..Default::default()
    };

    // Act: строим видимые маршруты с камерой по умолчанию.
    let content = CanvasContent::new(Arc::new(graph), sources, BTreeSet::new())
        .with_comparison(Some(options));
    let scene = CanvasScene::from_content(content, Viewport::new(5000., 5000.))?;
    let edge = scene.snapshot().edges().first().ok_or("нет ребра")?;

    // Assert: в рабочем файле это строки 0 и 2, а на экране — 2 и 0.
    let top = |file| {
        scene
            .node(&NodeId::File(file))
            .map(CanvasRect::from_world)
            .map(|r| r.origin().y())
    };
    assert_eq!(edge.source_row(), Some(0));
    assert_eq!(edge.target_row(), Some(2));
    assert!((edge.start().y() - top(from).ok_or("источник")? - edit_row_center(2)).abs() < 0.001);
    assert!((edge.end().y() - top(to).ok_or("цель")? - edit_row_center(0)).abs() < 0.001);
    Ok(())
}
