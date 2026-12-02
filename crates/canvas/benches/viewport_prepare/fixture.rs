use std::{collections::BTreeMap, sync::Arc};

use codeview_canvas::{CanvasScene, SourceExcerpt, Viewport};
use codeview_graph::{ByteSize, FileGraph, GraphDelta, ProjectionOptions, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RelativePath, RootId,
    TextRange,
};

use crate::BenchResult;

const ROWS: usize = 100;
const COLUMNS: usize = 100;
const OUTGOING: usize = 10;
pub(super) const NODES: usize = ROWS * COLUMNS;
pub(super) const EDGES: usize = NODES * OUTGOING;

pub(super) fn scene(viewport: Viewport) -> BenchResult<CanvasScene> {
    let graph = graph()?;
    let excerpt = Arc::new(SourceExcerpt::new("pub fn value() -> u32 {\n    42\n}"));
    let sources = graph
        .files()
        .keys()
        .map(|file| (file.clone(), Arc::clone(&excerpt)))
        .collect();
    Ok(CanvasScene::new(Arc::new(graph), sources, viewport)?)
}

fn graph() -> BenchResult<StaticGraph> {
    let root = RootId::from_uuid(Default::default());
    let files = (0..NODES)
        .map(|index| {
            let path = RelativePath::new(&format!("file_{index:05}.rs"))?;
            Ok(FileId::new(root, path))
        })
        .collect::<BenchResult<Vec<_>>>()?;
    let mut delta = GraphDelta::default();
    for (index, source) in files.iter().enumerate() {
        let mut dependencies = BTreeMap::new();
        for slot in 0..OUTGOING {
            let target = files
                .get(target_index(index, slot))
                .ok_or("edge target outside fixture")?;
            let slot = u32::try_from(slot)?;
            let range = TextRange::new(ByteOffset::new(slot), ByteOffset::new(slot + 1))?;
            dependencies.insert(
                slot,
                DependencyRecord::new(source.clone(), target.path().as_str().to_owned(), range)
                    .with_target(DependencyTarget::Resolved(target.clone())),
            );
        }
        delta.set_file(
            source.clone(),
            FileGraph::new(ByteSize::new(256), dependencies),
        );
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let projection = graph.project(&ProjectionOptions::default());
    assert_eq!(projection.nodes().len(), NODES);
    assert_eq!(projection.edges().count(), EDGES);
    assert!(
        projection
            .edges()
            .all(|edge| { edge.source() != edge.target() && edge.source_edge_ids().len() == 1 })
    );
    Ok(graph)
}

// Циклы внутри колонки дают один rank; одно ребро в следующую колонку задаёт сетку.
fn target_index(index: usize, slot: usize) -> usize {
    let column = index / ROWS;
    let row = index % ROWS;
    if slot == OUTGOING - 1 && column + 1 < COLUMNS {
        (column + 1) * ROWS + row
    } else {
        column * ROWS + (row + slot + 1) % ROWS
    }
}
