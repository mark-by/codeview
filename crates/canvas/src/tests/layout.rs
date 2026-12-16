use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{FileId, GraphRevision};

use crate::{CanvasDelta, CanvasPoint, CanvasScene, CanvasState, SourceExcerpt, Viewport};

#[test]
fn outlier_keeps_one_file_identity_but_flows_into_columns() {
    let (scene, _, ids) = graph_scene([
        ("generated.go", "x\n".repeat(54_301)),
        ("a.go", "x\n".repeat(80)),
        ("b.go", "x\n".repeat(80)),
        ("c.go", "x\n".repeat(80)),
        ("d.go", "x\n".repeat(80)),
        ("e.go", "x\n".repeat(80)),
        ("f.go", "x\n".repeat(80)),
        ("g.go", "x\n".repeat(80)),
        ("h.go", "x\n".repeat(80)),
    ]);
    let file = scene.node(&ids[0]).unwrap();
    let normal = scene.node(&ids[1]).unwrap();
    let columns = file.width() / normal.width();
    assert!(columns > 1., "Ширина: {}", file.width());
    assert_eq!(columns.fract(), 0.);
    let rows = (54_301.0 / columns).ceil();
    let expected_height = (rows + 1.2) * 20.7;
    assert!((file.height() - expected_height).abs() < 1e-8);
}

#[test]
fn graph_card_fits_all_rows_and_columns_without_camera_dependent_layout() {
    let path = "workspace/WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let (mut scene, mut state, [short, long, wide]) = graph_scene([
        (&format!("{path}/filter.rs"), "\tlet x = 1;\n".repeat(101)),
        (&format!("{path}/store.rs"), "\tlet x = 1;\n".repeat(220)),
        (
            &format!("{path}/wide.rs"),
            format!("{}\tlast", "x\n".repeat(240) + &"x".repeat(10_003)),
        ),
    ]);

    let [a, b, c] = [&short, &long, &wide].map(|id| scene.node(id).unwrap());
    assert!(b.height() > a.height() * 2.0);
    assert!((a.width() - b.width()).abs() < f64::EPSILON);
    assert_eq!(c.width(), b.width());
    assert!((c.height() - 5_013.54).abs() < 1e-9);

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
fn ordinary_file_extents_match_the_one_column_probes() {
    let (scene, _, ids) = graph_scene([
        ("engineering.rs", "x\n".repeat(229)),
        ("request.rs", "x\n".repeat(230)),
        (
            "optimization.rs",
            format!("{}\t猫{}\n", "x\n".repeat(414), "x".repeat(300)),
        ),
        ("package-lock.json", "x\n".repeat(14_677)),
    ]);
    for (id, raw_height) in ids.iter().zip([529.46, 531.76, 957.26, 33_759.86]) {
        let rect = scene.node(id).unwrap();
        assert_eq!(rect.width(), 999.0);
        let expected_height = raw_height * 9.0;
        assert!((rect.height() - expected_height).abs() <= 1e-10);
    }
}

#[test]
fn graph_card_width_is_independent_of_line_number_digits() {
    let line = format!("{}\n", "x".repeat(100));
    let (scene, _, [short, long]) =
        graph_scene([("short.rs", line.repeat(99)), ("long.rs", line.repeat(100))]);

    let short = scene.node(&short).unwrap();
    let long = scene.node(&long).unwrap();
    assert_eq!(long.width(), short.width());
}

#[test]
fn expanded_nested_folder_wraps_visible_children_without_a_label_band() {
    let name = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let (scene, _, [file, other]) = graph_scene([
        (&format!("workspace/{name}/lib.rs"), "fn main() {}\n".into()),
        ("workspace/main.rs", "fn main() {}\n".into()),
    ]);
    let root = super::test_root();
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

    let other = scene.node(&other).unwrap();
    assert_eq!(inner, file);
    let pad = 999.0 * 80.0 / 650.0;
    assert!((inner.x().min(other.x()) - outer.x() - pad).abs() < 1e-8);
    assert!((inner.y().min(other.y()) - outer.y() - pad).abs() < 1e-8);
    assert!(
        (outer.x() + outer.width()
            - (inner.x() + inner.width()).max(other.x() + other.width())
            - pad)
            .abs()
            < 1e-8
    );
    assert!(
        (outer.y() + outer.height()
            - (inner.y() + inner.height()).max(other.y() + other.height())
            - pad)
            .abs()
            < 1e-8
    );
}

pub(super) fn graph_scene<const N: usize>(
    entries: [(&str, String); N],
) -> (CanvasScene, CanvasState, [NodeId; N]) {
    let root = super::test_root();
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
