use codeview_graph::{ByteSize, FileGraph, GraphDelta, ProjectionOptions, StaticGraph};
use codeview_layout::{CodeLayout, CodeMeasurements, Extent};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, GraphRevision, RelativePath, RootId,
};

use super::*;
use crate::canvas::card_source::EDIT_WIDTH;

#[test]
fn column_route_keeps_logical_rows() -> Result<(), Box<dyn std::error::Error>> {
    // Arrange: ссылка в первой колонке ведёт на первую строку второй.
    let root = RootId::new();
    let from = FileId::new(root, RelativePath::new("source.rs")?);
    let to = FileId::new(root, RelativePath::new("target.rs")?);
    let call = TextRange::new(ByteOffset::new(0), ByteOffset::new(1))?;
    let target = TextRange::new(ByteOffset::new(200), ByteOffset::new(201))?;
    let reference = DependencyRecord::new(from.clone(), "x".into(), call)
        .with_target(DependencyTarget::Resolved(to.clone()))
        .with_target_range(Some(target));
    let mut delta = GraphDelta::default();
    let size = ByteSize::new(399);
    delta.set_file(from.clone(), FileGraph::new(size, [(1, reference)].into()));
    delta.set_file(to.clone(), FileGraph::new(size, BTreeMap::new()));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let projection = graph.project(&ProjectionOptions::default());
    let source = Arc::new(SourceExcerpt::new("x\n".repeat(200).trim_end()));
    let sources = [(from.clone(), Arc::clone(&source)), (to.clone(), source)].into();
    let mut layout = CodeLayout::default();
    let measurements = CodeMeasurements::new(Extent::new(2 * EDIT_WIDTH, 2100), 24);
    layout.update(&projection, &measurements)?;
    let snapshot = layout.snapshot();

    // Act: строим маршрут в мировых координатах.
    let edges = EdgeGeometry::build(&projection, snapshot, Some(&sources));
    let edge = edges.first().ok_or("нет ребра")?;
    let [start, end] = edge.world_endpoints();

    // Assert: обе точки лежат на средней границе, но номера строк различаются.
    let card = |file| {
        snapshot
            .rect(&NodeId::File(file))
            .map(CanvasRect::from_world)
    };
    let left = card(from).ok_or("нет источника")?;
    let right = card(to).ok_or("нет цели")?;
    assert_eq!(
        edge.row_endpoints().map(|(_, row)| row),
        [Some(0), Some(100)]
    );
    assert_eq!(start.x(), left.center().x());
    assert_eq!(end.x(), right.center().x());
    assert_eq!(start.y(), left.origin().y() + edit_row_center(0));
    assert_eq!(end.y(), right.origin().y() + edit_row_center(0));
    Ok(())
}
