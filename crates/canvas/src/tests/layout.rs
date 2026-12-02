use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{FileId, GraphRevision, RootId};

use crate::{CanvasDelta, CanvasPoint, CanvasScene, CanvasState, SourceExcerpt, Viewport};

#[test]
fn graph_card_height_follows_preview_rows_without_unbounded_width() {
    let path = "workspace/WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let (mut scene, mut state, [short, long, wide]) = graph_scene([
        (&format!("{path}/filter.rs"), "\tlet x = 1;\n".repeat(101)),
        (&format!("{path}/store.rs"), "\tlet x = 1;\n".repeat(220)),
        (&format!("{path}/wide.rs"), "x".repeat(10_000)),
    ]);

    let [a, b, c] = [&short, &long, &wide].map(|id| scene.node(id).unwrap());
    assert!(b.height() > a.height() * 2.0);
    assert!((a.width() - b.width()).abs() < f64::EPSILON);
    assert!(c.width() > a.width() && c.width() <= 1_000.0);
    assert!(c.height() < a.height());

    let revision = scene.snapshot().revision();
    assert!(state.camera_mut().pan_by(CanvasDelta::new(31.0, -27.0)));
    assert!(
        state
            .camera_mut()
            .zoom_at(CanvasPoint::new(75.0, 100.0), 0.25)
    );
    scene.refresh(&state, Viewport::new(600.0, 400.0)).unwrap();
    assert_eq!(scene.snapshot().revision(), revision);
    assert_eq!(
        [&short, &long, &wide].map(|id| scene.node(id).unwrap()),
        [a, b, c]
    );
}

#[test]
fn graph_card_reserves_an_extra_gutter_digit_without_stealing_code_width() {
    let line = format!("{}\n", "x".repeat(77));
    let (scene, _, [short, long]) =
        graph_scene([("short.rs", line.repeat(99)), ("long.rs", line.repeat(100))]);

    let short = scene.node(&short).unwrap();
    let long = scene.node(&long).unwrap();
    assert!(long.width() > short.width(), "{long:?} vs {short:?}");
}

#[test]
fn expanded_nested_folder_reserves_its_label_band_and_name_width() {
    let name = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let (scene, _, [file]) =
        graph_scene([(&format!("workspace/{name}/lib.rs"), "fn main() {}\n".into())]);
    let root = RootId::from_uuid(Default::default());
    let outer = scene
        .node(&NodeId::Folder(FolderId::new(
            root,
            "workspace".parse().unwrap(),
        )))
        .unwrap();
    let inner = scene
        .node(&NodeId::Folder(FolderId::new(
            root,
            format!("workspace/{name}").parse().unwrap(),
        )))
        .unwrap();
    let file = scene.node(&file).unwrap();

    assert!(inner.width() > 500.0, "{inner:?}");
    for (parent, child) in [(outer, inner), (inner, file)] {
        assert!(child.x() > parent.x());
        assert!(child.y() >= parent.y() + 40.0);
        assert!(child.x() + child.width() < parent.x() + parent.width());
        assert!(child.y() + child.height() < parent.y() + parent.height());
    }
}

fn graph_scene<const N: usize>(
    entries: [(&str, String); N],
) -> (CanvasScene, CanvasState, [NodeId; N]) {
    let root = RootId::from_uuid(Default::default());
    let mut delta = GraphDelta::default();
    let mut sources = BTreeMap::new();
    let mut state = CanvasState::default();
    let ids = entries.map(|(path, source)| {
        let file = FileId::new(root, path.parse().unwrap());
        let node = NodeId::File(file.clone());
        let mut parent = node.parent();
        while let Some(folder) = parent {
            parent = folder.parent();
            state.expansion_mut().expand(folder);
        }
        sources.insert(file.clone(), Arc::new(SourceExcerpt::new(&source)));
        delta.set_file(file, FileGraph::new(ByteSize::new(1), BTreeMap::new()));
        node
    });
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let viewport = Viewport::new(1024.0, 768.0);
    let mut scene = CanvasScene::new(Arc::new(graph), sources, viewport).unwrap();
    scene.refresh(&state, viewport).unwrap();
    (scene, state, ids)
}
