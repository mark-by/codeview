use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RelativePath, RootId,
    TextRange,
};

use crate::{
    Camera, CanvasDelta, CanvasMode, CanvasPoint, CanvasRect, CanvasScene, CanvasState, NodeDetail,
    SourceExcerpt, Viewport,
};

struct Fixture {
    scene: CanvasScene,
    state: CanvasState,
    a: FileId,
    b: FileId,
    c: FileId,
    src: FolderId,
    other: FolderId,
}

fn file(path: &str) -> FileId {
    let root = RootId::from_uuid(Default::default());
    let path = RelativePath::new(path).expect("тестовый путь должен быть валидным");
    FileId::new(root, path)
}

fn dependency(source: &FileId, target: &FileId) -> DependencyRecord {
    let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(1))
        .expect("тестовый диапазон должен быть валидным");
    DependencyRecord::new(source.clone(), "dep".into(), range)
        .with_target(DependencyTarget::Resolved(target.clone()))
}

fn fixture(mode: CanvasMode, expanded: bool) -> Fixture {
    let a = file("src/a.rs");
    let b = file("src/b.rs");
    let c = file("other/c.rs");
    let src = FolderId::new(a.root(), "src".parse().expect("папка src"));
    let other = FolderId::new(a.root(), "other".parse().expect("папка other"));
    let mut graph = StaticGraph::default();
    let mut delta = GraphDelta::default();
    delta.set_file(
        a.clone(),
        FileGraph::new(
            ByteSize::new(30),
            [(1, dependency(&a, &c)), (2, dependency(&a, &c))].into(),
        ),
    );
    delta.set_file(
        b.clone(),
        FileGraph::new(ByteSize::new(10), [(1, dependency(&b, &c))].into()),
    );
    delta.set_file(
        c.clone(),
        FileGraph::new(ByteSize::new(60), BTreeMap::new()),
    );
    graph
        .apply(GraphRevision::INITIAL, delta)
        .expect("тестовый graph должен приниматься");
    let sources = [(
        a.clone(),
        Arc::new(SourceExcerpt::new(
            "pub fn run() {\n    let count = 42;\n    use_count(count);\n}",
        )),
    )]
    .into();
    let viewport = Viewport::new(1024.0, 768.0);
    let mut scene = CanvasScene::new(Arc::new(graph), sources, viewport)
        .expect("тестовый scene должен строиться");
    scene.set_mode(mode);
    let mut state = CanvasState::default();
    if expanded {
        state.expansion_mut().expand(src.clone());
        state.expansion_mut().expand(other.clone());
        scene.refresh(&state, viewport).expect("раскрытие folders");
    }
    Fixture {
        scene,
        state,
        a,
        b,
        c,
        src,
        other,
    }
}

#[test]
fn collapsed_graph_projects_visible_geometry_and_aggregates_edge_counts() {
    let fixture = fixture(CanvasMode::Graph, false);
    let snapshot = fixture.scene.snapshot();

    assert_eq!(snapshot.nodes().len(), 2);
    assert!(snapshot.nodes().iter().all(|node| {
        node.is_collapsed() && node.bounds().width() > 0.0 && node.bounds().height() > 0.0
    }));
    let edge = snapshot.edges().first().expect("связь между folders");
    assert_eq!(edge.source(), &NodeId::Folder(fixture.src));
    assert_eq!(edge.target(), &NodeId::Folder(fixture.other));
    assert_eq!(edge.count(), 3);
}

#[test]
fn graph_culling_hit_testing_and_code_lod_use_distinct_coordinate_spaces() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture
        .state
        .camera_mut()
        .pan_by(CanvasDelta::new(50.0, 30.0));
    fixture.refresh_full_graph_at_current_camera();
    let snapshot = fixture.scene.snapshot();

    assert_eq!(snapshot.nodes().len(), 5);
    let a = snapshot
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
        .expect("видимая code card");
    assert_eq!(a.detail(), NodeDetail::Code);
    assert!(a.source().is_some());
    assert_eq!(snapshot.hit_test(a.bounds().center()), Some(a.id()));
    assert!(snapshot.nodes_in(a.bounds()).contains(a.id()));

    let c = fixture
        .scene
        .node(&NodeId::File(fixture.c.clone()))
        .unwrap();
    let center = CanvasRect::from_world(c).center();
    let viewport = Viewport::new(200.0, 150.0);
    *fixture.state.camera_mut() = Camera::default();
    assert!(fixture.state.camera_mut().pan_by(CanvasDelta::new(
        viewport.width() * 0.5 - center.x(),
        viewport.height() * 0.5 - center.y(),
    )));
    fixture
        .scene
        .refresh(&fixture.state, viewport)
        .expect("culling refresh");
    let visible = fixture.scene.snapshot();
    assert_eq!(visible.nodes().len(), 2);
    assert!(
        visible
            .nodes()
            .iter()
            .any(|node| { node.id() == &NodeId::File(fixture.c.clone()) })
    );
    assert!(
        visible
            .nodes()
            .iter()
            .any(|node| { node.id() == &NodeId::Folder(fixture.other.clone()) })
    );
}

#[test]
fn graph_curve_spacing_stays_in_world_space_when_camera_moves() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture.refresh_full_graph_at_current_camera();
    let original = Arc::clone(fixture.scene.snapshot());
    let bend = |edge: &crate::RenderEdge| {
        let [first, last] = edge.geometry.controls();
        (first.x() + last.x() - edge.start().x() - edge.end().x()) * 0.5
    };

    assert!(
        original.edges().iter().any(|edge| bend(edge).abs() >= 0.5),
        "диагональные связи не получили смещения полос: {:?}",
        original.edges()
    );
    assert!(
        fixture
            .state
            .camera_mut()
            .pan_by(CanvasDelta::new(1.0, 3.0))
    );
    assert!(fixture.state.camera_mut().zoom_by(1.25));
    fixture.refresh_full_graph_at_current_camera();

    let updated = fixture.scene.snapshot();
    assert_eq!(updated.revision(), original.revision());
    assert_eq!(updated.edges().len(), original.edges().len());
    for (before, after) in original.edges().iter().zip(updated.edges()) {
        let bits = |point: CanvasPoint| [point.x().to_bits(), point.y().to_bits()];
        assert_eq!(
            after.world_endpoints.map(bits),
            [before.start(), before.end()].map(bits),
        );
        assert_eq!(
            (after.source(), after.target(), after.count()),
            (before.source(), before.target(), before.count())
        );
        assert!((bend(after) - 1.25 * bend(before)).abs() < 0.001);
    }
}

#[test]
fn graph_keeps_source_at_zoom_levels_below_the_old_card_threshold() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    for zoom in [0.61, 0.59, 0.49, 0.04] {
        *fixture.state.camera_mut() = Camera::default();
        assert!(fixture.state.camera_mut().zoom_by(zoom));
        fixture
            .scene
            .refresh(&fixture.state, Viewport::new(1024.0, 768.0))
            .expect("camera refresh");
        let card = fixture
            .scene
            .snapshot()
            .nodes()
            .iter()
            .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
            .expect("visible file card");
        let source = card
            .source()
            .unwrap_or_else(|| panic!("missing source at {zoom}"));
        assert_eq!(
            source
                .lines()
                .get(1)
                .and_then(|line| line.spans().first())
                .map(crate::SourceSpan::text),
            Some("    ")
        );
    }
}

#[test]
fn tree_map_produces_nested_visible_areas_proportional_to_disk_bytes() {
    let fixture = fixture(CanvasMode::TreeMap, true);
    let snapshot = fixture.scene.snapshot();
    let area = |file: &FileId| {
        let node = snapshot
            .nodes()
            .iter()
            .find(|node| node.id() == &NodeId::File(file.clone()))
            .expect("видимый tree-map block");
        f64::from(node.bounds().width()) * f64::from(node.bounds().height())
    };

    assert_eq!(snapshot.nodes().len(), 5);
    assert!((area(&fixture.a) / area(&fixture.b) - 3.0).abs() < 0.000_001);
    assert!((area(&fixture.c) / area(&fixture.b) - 6.0).abs() < 0.000_001);
}

#[test]
fn render_content_bounds_stay_in_world_space_when_camera_changes() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    let original = fixture.scene.snapshot().content();
    let mut camera = Camera::default();
    camera.pan_by(CanvasDelta::new(75.0, 40.0));
    camera.zoom_at(CanvasPoint::new(100.0, 80.0), 2.0);
    *fixture.state.camera_mut() = camera;

    fixture
        .scene
        .refresh(&fixture.state, Viewport::new(1024.0, 768.0))
        .expect("camera refresh");

    assert_eq!(fixture.scene.snapshot().content(), original);
}

#[test]
fn panned_viewport_keeps_crossing_edge_with_both_nodes_off_screen() {
    let mut fixture = fixture(CanvasMode::Graph, false);
    let edge = fixture
        .scene
        .snapshot()
        .edges()
        .first()
        .expect("связь между папками")
        .clone();
    let center = (edge.start().x() + edge.end().x()) * 0.5;
    fixture
        .state
        .camera_mut()
        .pan_by(CanvasDelta::new(1.0 - center, 1.0 - edge.start().y()));

    fixture
        .scene
        .refresh(&fixture.state, Viewport::new(2.0, 2.0))
        .expect("camera refresh");

    let snapshot = fixture.scene.snapshot();
    assert!(snapshot.nodes().is_empty());
    assert_eq!(snapshot.edges().len(), 1);
    let crossing = snapshot.edges().first().expect("связь пересекает viewport");
    assert_eq!(crossing.source(), edge.source());
    assert_eq!(crossing.target(), edge.target());
    assert_eq!(crossing.count(), 3);
    assert!(crossing.start().x() < 0.0 && crossing.end().x() > 2.0);
}

#[test]
fn selection_and_box_projection_mark_only_selected_domain_nodes() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture.refresh_full_graph_at_current_camera();
    let area = fixture
        .scene
        .snapshot()
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
        .expect("code card")
        .bounds();
    let nodes = fixture.scene.snapshot().nodes_in(area);
    fixture.state.selection_mut().replace_nodes(nodes);

    fixture.refresh_full_graph_at_current_camera();

    let snapshot = fixture.scene.snapshot();
    assert!(
        snapshot
            .nodes()
            .iter()
            .any(|node| { node.id() == &NodeId::File(fixture.a.clone()) && node.is_selected() })
    );
    assert!(
        snapshot
            .nodes()
            .iter()
            .any(|node| { node.id() == &NodeId::File(fixture.b.clone()) && !node.is_selected() })
    );
}

#[test]
fn hiding_dependencies_preserves_layout_and_visible_nodes() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture.refresh_full_graph_at_current_camera();
    let before = Arc::clone(fixture.scene.snapshot());
    assert!(!before.edges().is_empty());
    let revision = fixture.scene.snapshot().revision();
    let content = fixture.scene.snapshot().content();
    fixture
        .state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(false);

    fixture.refresh_full_graph_at_current_camera();

    assert!(fixture.scene.snapshot().edges().is_empty());
    assert_eq!(fixture.scene.snapshot().nodes().len(), 5);
    let geometry = |snapshot: &crate::RenderSnapshot| {
        snapshot
            .nodes()
            .iter()
            .map(|node| (node.id().clone(), node.bounds()))
            .collect::<Vec<_>>()
    };
    assert_eq!(geometry(fixture.scene.snapshot()), geometry(&before));
    assert_eq!(fixture.scene.snapshot().revision(), revision);
    assert_eq!(fixture.scene.snapshot().content(), content);
}

impl Fixture {
    fn refresh_full_graph_at_current_camera(&mut self) {
        let content = self
            .scene
            .snapshot()
            .content()
            .to_screen(self.state.camera());
        let viewport = Viewport::new(content.right() + 1.0, content.bottom() + 1.0);
        self.scene
            .refresh(&self.state, viewport)
            .expect("full graph");
    }
}
