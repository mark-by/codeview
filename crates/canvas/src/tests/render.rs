use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RelativePath, SymbolId,
    TextRange,
};
use gpui_kit::assets::Assets;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, Bounds, HeadlessAppContext, InputEvent as _, Modifiers, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, NoopTextSystem, ScrollDelta, ScrollEvent, Window,
    WindowBounds, WindowOptions, div, point, px, size,
};

use crate::{
    Camera, CanvasContent, CanvasDelta, CanvasMode, CanvasPoint, CanvasRect, CanvasScene,
    CanvasState, CanvasStatus, CanvasTool, CanvasView, NodeDetail, SourceExcerpt, Viewport,
};

mod context;
mod navigation;
mod note_files;

#[test]
fn changes_toggle_preserves_camera_and_wrapped_fragment_geometry() {
    let file = file("main.rs");
    let text = format!("head\n{}tail", "a".repeat(150));
    let source = SourceExcerpt::new(&text)
        .with_change_counts((1, 1), false)
        .with_line_change_runs(vec![(1..2, crate::LineChange::Modified)]);
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(1), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let sources = [(file.clone(), Arc::new(source))].into();
    let scene = CanvasScene::new(Arc::new(graph), sources, Viewport::new(1024., 768.)).unwrap();
    let geometry = Rc::new(Cell::new(None));
    let observed = Rc::clone(&geometry);
    let (mut app, handle, view) =
        open_configured_canvas((scene, CanvasState::default()), None, move |canvas| {
            canvas.with_code_targets(move |_, row, _| {
                if row.index() == 1 {
                    observed.set(Some((row.fragment_offset(), row.glyph_bounds(0..1))));
                }
                vec![]
            })
        });
    app.update_window(handle, |_, window, cx| {
        let start = u32::try_from(text.find("tail").unwrap()).unwrap();
        let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 4)).unwrap();
        let hit = codeview_model::Location::new(file, range);
        view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
        window.render_frame(cx);
        let (fragment_offset, glyph) = geometry.get().expect("видимый фрагмент");
        assert!(fragment_offset > 0);
        assert!(glyph.is_some());
        let camera = *view.read(cx).state().camera();
        let snapshot = Arc::clone(view.read(cx).snapshot().unwrap());
        assert!(!view.read(cx).diff_visible());

        for enabled in [true, false] {
            geometry.set(None);
            view.update(cx, |canvas, cx| canvas.set_diff_visible(enabled, cx));
            window.render_frame(cx);
            let canvas = view.read(cx);
            assert_eq!(canvas.diff_visible(), enabled);
            assert_eq!(*canvas.state().camera(), camera);
            assert!(Arc::ptr_eq(canvas.snapshot().unwrap(), &snapshot));
            assert_eq!(geometry.get(), Some((fragment_offset, glyph)));
        }
    })
    .expect("переключение Diff у длинной строки");
}

#[test]
fn changes_filter_respects_hidden_paths_and_does_not_filter_tree_map() {
    let Fixture {
        scene,
        state,
        a,
        b,
        c,
        ..
    } = fixture(CanvasMode::Graph, true);
    let mut visibility = crate::CanvasVisibility::new(&[c.path().clone()].into(), false);
    visibility.only_changed(Arc::new([a.clone(), c.clone()].into()));
    let viewport = Viewport::new(1024.0, 768.0);
    let (mut app, _, view) = open_canvas(scene, state);
    app.update(|cx| view.update(cx, |canvas, cx| canvas.set_visibility(visibility, cx)));
    app.run_until_parked();

    app.update(|cx| {
        view.update(cx, |canvas, _| {
            let scene = canvas.scene.as_mut().unwrap();
            assert!(scene.node(&NodeId::File(a.clone())).is_some());
            assert!(scene.node(&NodeId::File(b.clone())).is_none());
            assert!(scene.node(&NodeId::File(c.clone())).is_none());
            assert_eq!(scene.snapshot().edges().len(), 0);

            scene.set_mode(CanvasMode::TreeMap);
            scene.refresh(&canvas.state, viewport).unwrap();
            assert!(scene.node(&NodeId::File(a)).is_some());
            assert!(scene.node(&NodeId::File(b)).is_some());
            assert!(scene.node(&NodeId::File(c)).is_none());
        });
    });
}

#[test]
fn changes_metadata_keeps_counts_and_logical_rows_independent() {
    let excerpt = SourceExcerpt::new("猫\r\nnew\nnext")
        .with_change_counts((2, 1), false)
        .with_line_change_runs(vec![(1..2, crate::LineChange::Added)]);

    assert_eq!(excerpt.change_counts(), (2, 1));
    assert!(!excerpt.is_new_file());
    assert_eq!(excerpt.line_change(1), Some(crate::LineChange::Added));
    assert_eq!(excerpt.line_offset(1), Some("猫\r\n".len()));
    assert!(excerpt.with_change_counts((3, 0), true).is_new_file());
}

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
    let root = super::test_root();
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
fn repeated_references_leave_each_displayed_source_and_target_row() {
    let a = file("README.md");
    let b = file("guide.md");
    let text = "# 猫\r\n[one](guide.md) [two](guide.md)\r\n\r\n[last](guide.md)";
    let target_text = "\nsymbol\nsymbol\n\nsymbol";
    let target_ranges = target_text.match_indices("symbol").map(|(byte, _)| {
        let start = u32::try_from(byte).unwrap();
        TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 6)).unwrap()
    });
    let references = text.match_indices('[').zip(target_ranges).enumerate().map(
        |(key, ((byte, _), target_range))| {
            let start = u32::try_from(byte).unwrap();
            let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 1)).unwrap();
            (
                u32::try_from(key).unwrap(),
                DependencyRecord::new(a.clone(), "guide.md".into(), range)
                    .with_target(DependencyTarget::Resolved(b.clone()))
                    .with_target_range(Some(target_range)),
            )
        },
    );
    let mut delta = GraphDelta::default();
    delta.set_file(
        a.clone(),
        FileGraph::new(ByteSize::new(60), references.collect()),
    );
    delta.set_file(
        b.clone(),
        FileGraph::new(ByteSize::new(12), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let sources = [
        (a.clone(), Arc::new(SourceExcerpt::new(text))),
        (b.clone(), Arc::new(SourceExcerpt::new(target_text))),
    ]
    .into();
    let scene = CanvasScene::new(Arc::new(graph), sources, Viewport::new(4000., 4000.)).unwrap();
    let snapshot = scene.snapshot();
    let bounds = |file| CanvasRect::from_world(scene.node(&NodeId::File(file)).unwrap());
    let (source, target) = (bounds(a.clone()), bounds(b.clone()));
    let mut routes = snapshot.edges().to_vec();
    routes.sort_by(|a, b| {
        a.start()
            .y()
            .total_cmp(&b.start().y())
            .then_with(|| a.end().y().total_cmp(&b.end().y()))
    });
    assert_eq!(routes.len(), 3);
    for (edge, (source_y, target_y)) in
        routes
            .iter()
            .zip([(54.89, 54.89), (54.89, 75.59), (96.29, 116.99)])
    {
        assert_eq!(edge.count(), 1);
        assert!((edge.start().x() - source.right()).abs() < 0.001);
        assert!((edge.start().y() - source.origin().y() - source_y).abs() < 0.001);
        assert_eq!(edge.end().x(), target.origin().x());
        assert!((edge.end().y() - target.origin().y() - target_y).abs() < 0.001);
    }
    let rows = |file: FileId| {
        snapshot
            .nodes()
            .iter()
            .find(|node| node.id() == &NodeId::File(file.clone()))
            .expect("видимая карточка")
            .dependency_rows()
    };
    assert_eq!(rows(a), [1, 3]);
    assert_eq!(rows(b), [1, 2, 4]);
}

#[test]
fn selected_file_keeps_dependency_rows_when_incident_edges_leave_viewport() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture
        .state
        .selection_mut()
        .replace_file(fixture.a.clone());
    fixture.refresh_full_graph_at_current_camera();
    let selected = fixture
        .scene
        .snapshot()
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
        .expect("выбранная карточка");
    let bounds = selected.bounds();
    assert_eq!(selected.dependency_rows(), [0]);

    assert!(fixture.state.camera_mut().pan_by(CanvasDelta::new(
        -(bounds.origin().x() + bounds.width() / 4.0),
        -bounds.origin().y(),
    )));
    fixture
        .scene
        .refresh(
            &fixture.state,
            Viewport::new(bounds.width() / 2.0, bounds.height()),
        )
        .expect("видна правая половина выбранной карточки без endpoints");
    let snapshot = fixture.scene.snapshot();
    assert_eq!(snapshot.edges().len(), 0);
    let selected = snapshot
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
        .expect("выбранная карточка остаётся на экране");
    assert_eq!(selected.dependency_rows(), [0]);

    fixture
        .state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(false);
    fixture
        .scene
        .refresh(
            &fixture.state,
            Viewport::new(bounds.width() / 2.0, bounds.height()),
        )
        .expect("скрытие зависимостей");
    let selected = fixture
        .scene
        .snapshot()
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(fixture.a.clone()))
        .expect("выбранная карточка остаётся на экране");
    assert_eq!(selected.dependency_rows().len(), 0);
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
        viewport.width().mul_add(0.5, -center.x()),
        viewport.height().mul_add(0.5, -center.y()),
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
        let expected_bend = 1.25 * bend(before);
        assert!((bend(after) - expected_bend).abs() < 0.001);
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
    let center = edge.start().x().midpoint(edge.end().x());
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
fn ordinary_edge_limit_preserves_layout_and_exempts_multiple_selected_files() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture.refresh_full_graph_at_current_camera();
    let before = Arc::clone(fixture.scene.snapshot());
    assert_eq!(before.edges().len(), 2);
    fixture
        .state
        .filters_mut()
        .display_mut()
        .set_ordinary_edge_limit(1);

    fixture.refresh_full_graph_at_current_camera();
    let limited = fixture.scene.snapshot();
    assert_eq!(limited.revision(), before.revision());
    let [strongest] = limited.edges() else {
        panic!("должна остаться одна обычная связь");
    };
    assert_eq!(strongest.source(), &NodeId::File(fixture.a.clone()));

    fixture.state.selection_mut().replace_nodes([
        NodeId::File(fixture.a.clone()),
        NodeId::File(fixture.b.clone()),
    ]);
    fixture.refresh_full_graph_at_current_camera();
    assert_eq!(fixture.scene.snapshot().edges().len(), 2);

    fixture
        .state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(false);
    fixture.refresh_full_graph_at_current_camera();
    assert_eq!(fixture.scene.snapshot().edges(), &[]);
}

#[test]
fn hiding_dependencies_preserves_layout_and_visible_nodes() {
    let mut fixture = fixture(CanvasMode::Graph, true);
    fixture.refresh_full_graph_at_current_camera();
    let before = Arc::clone(fixture.scene.snapshot());
    assert_ne!(before.edges().len(), 0);
    let revision = fixture.scene.snapshot().revision();
    let content = fixture.scene.snapshot().content();
    fixture
        .state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(false);

    fixture.refresh_full_graph_at_current_camera();

    assert_eq!(fixture.scene.snapshot().edges().len(), 0);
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

#[test]
fn dependency_marks_follow_visible_importer_rows_not_matching_text_or_targets() {
    let a = file("importer.js");
    let b = file("dep.js");
    let c = file("other.js");
    let text = "// './dep.js'\nimport './dep.js'; import './dep.js';\nimport './other.js';\nimport './dep.js';";
    let mut delta = GraphDelta::default();
    let references = text
        .match_indices("'./")
        .skip(1)
        .zip([&b, &b, &c, &b])
        .zip(1..)
        .map(|(((start, _), target), id)| {
            let range = TextRange::new(
                ByteOffset::new(u32::try_from(start).expect("начало ссылки")),
                ByteOffset::new(u32::try_from(start + 1).expect("конец ссылки")),
            )
            .expect("диапазон ссылки");
            let reference = DependencyRecord::new(a.clone(), "dep".into(), range)
                .with_target(DependencyTarget::Resolved(target.clone()));
            (id, reference)
        })
        .collect();
    delta.set_file(a.clone(), FileGraph::new(ByteSize::new(100), references));
    for file in [&b, &c] {
        delta.set_file(
            file.clone(),
            FileGraph::new(ByteSize::new(10), BTreeMap::new()),
        );
    }
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("граф");
    let sources = [&a, &b, &c]
        .into_iter()
        .map(|file| (file.clone(), Arc::new(SourceExcerpt::new(text))))
        .collect();
    let viewport = Viewport::new(5000.0, 1000.0);
    let mut scene = CanvasScene::new(Arc::new(graph), sources, viewport).expect("сцена");
    let mut state = CanvasState::default();
    let assert_rows = |scene: &CanvasScene, expected: &[usize]| {
        let snapshot = scene.snapshot();
        let rows = |file: &FileId| {
            snapshot
                .nodes()
                .iter()
                .find(|node| node.id() == &NodeId::File(file.clone()))
                .expect("видимая карточка")
                .dependency_rows()
        };
        assert_eq!(rows(&a), expected);
        assert!(rows(&b).is_empty() && rows(&c).is_empty());
    };

    assert_rows(&scene, &[1, 2, 3]);
    let importer = scene
        .snapshot()
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(a.clone()))
        .expect("видимый импортёр")
        .bounds();
    assert!(state.camera_mut().pan_by(CanvasDelta::new(
        -importer.origin().x(),
        -importer.origin().y(),
    )));
    scene
        .refresh(
            &state,
            Viewport::new(importer.width() / 2.0, importer.height()),
        )
        .expect("видна только левая часть карточки");
    let snapshot = scene.snapshot();
    let importer = snapshot
        .nodes()
        .iter()
        .find(|node| node.id() == &NodeId::File(a.clone()))
        .expect("карточка по-прежнему видна");
    assert!(snapshot.edges().is_empty() && importer.dependency_rows().is_empty());
    *state.camera_mut() = Camera::default();
    state.selection_mut().replace_file(b.clone());
    scene.refresh(&state, viewport).expect("выбор цели");
    assert_rows(&scene, &[1, 3]);
    state.selection_mut().clear();
    state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(false);
    scene.refresh(&state, viewport).expect("выключение рёбер");
    assert_rows(&scene, &[]);
    state
        .filters_mut()
        .display_mut()
        .set_dependencies_visible(true);
    assert!(state.camera_mut().zoom_by(0.25));
    scene.refresh(&state, viewport).expect("отдаление");
    assert_rows(&scene, &[]);
}

#[test]
fn file_clicks_focus_incident_edges_until_selection_is_cleared() {
    let Fixture {
        scene,
        state,
        a,
        b,
        c,
        ..
    } = fixture(CanvasMode::Graph, true);
    let symbol = SymbolId::new(a.clone(), vec!["run".into()]).expect("символ run");
    let [a, b, c] = [a, b, c].map(NodeId::File);
    let (mut cx, window, view) = open_canvas(scene, state);

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let pairs = |cx: &App| {
            view.read(cx)
                .snapshot()
                .expect("canvas frame")
                .edges()
                .iter()
                .map(|edge| (edge.source().clone(), edge.target().clone()))
                .collect::<std::collections::BTreeSet<_>>()
        };
        let center = |cx: &App, id: &NodeId| {
            let canvas = view.read(cx);
            let snapshot = canvas.snapshot().expect("canvas frame");
            snapshot
                .nodes()
                .iter()
                .find(|node| node.id() == id)
                .unwrap_or_else(|| {
                    panic!(
                        "missing {id:?}: viewport {:?}; nodes {:?}",
                        canvas.viewport,
                        snapshot.nodes()
                    )
                })
                .bounds()
                .center()
        };
        let all = [(a.clone(), c.clone()), (b.clone(), c.clone())].into();
        assert_eq!(pairs(cx), all);
        let a_center = center(cx, &a);
        let b_center = center(cx, &b);
        click(window, cx, (a_center, Modifiers::default()));
        assert_eq!(pairs(cx), [(a.clone(), c.clone())].into());

        let is_mac = cx.platform_info().is_mac();
        let secondary = Modifiers {
            platform: is_mac,
            control: !is_mac,
            ..Default::default()
        };
        click(window, cx, (b_center, secondary));
        assert_eq!(pairs(cx), all);
        click(window, cx, (a_center, secondary));
        assert_eq!(pairs(cx), [(b.clone(), c.clone())].into());
        view.update(cx, |view, cx| view.set_dependencies_visible(false, cx));
        assert!(pairs(cx).is_empty());
        view.update(cx, |view, cx| view.set_dependencies_visible(true, cx));
        assert_eq!(pairs(cx), [(b.clone(), c.clone())].into());
        window.press("escape", cx);
        assert_eq!(pairs(cx), all);

        click(window, cx, (a_center, Modifiers::default()));
        assert_eq!(pairs(cx), [(a.clone(), c.clone())].into());
        click(
            window,
            cx,
            (CanvasPoint::new(990.0, 40.0), Modifiers::default()),
        );
        assert_eq!(pairs(cx), all);

        click(window, cx, (a_center, Modifiers::default()));
        assert_eq!(pairs(cx), [(a.clone(), c)].into());
        view.update(cx, |view, cx| {
            view.update_selection(
                |selection| {
                    selection.clear();
                    selection.replace_symbol(symbol);
                },
                cx,
            );
        });
        assert_eq!(pairs(cx), all, "замена выбора символом возвращает обзор");
    })
    .expect("dispatch selection events");
}

#[test]
fn pointer_hover_prioritizes_files_without_selecting_or_exceeding_limit() {
    let Fixture {
        scene,
        mut state,
        a,
        b,
        ..
    } = fixture(CanvasMode::Graph, true);
    state.filters_mut().display_mut().set_ordinary_edge_limit(1);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let [a, b] = [a, b].map(NodeId::File);
        let center = |id: &NodeId| {
            view.read(cx)
                .snapshot()
                .expect("кадр")
                .nodes()
                .iter()
                .find(|node| node.id() == id)
                .expect("видимый файл")
                .bounds()
                .center()
        };
        let (a_center, b_center) = (center(&a), center(&b));
        let assert_route = |cx: &App, source: &NodeId, selected: bool| {
            let canvas = view.read(cx);
            assert_eq!(canvas.state().selection().has_selection(), selected);
            let [edge] = canvas.snapshot().expect("кадр").edges() else {
                panic!("видна ровно одна связь");
            };
            assert_eq!(edge.source(), source);
        };
        assert_route(cx, &a, false);

        move_pointer(window, cx, (b_center, Modifiers::default()));
        assert_route(cx, &b, false);
        let hovered = Arc::clone(view.read(cx).snapshot().expect("кадр наведения"));
        move_pointer(
            window,
            cx,
            (
                CanvasPoint::new(b_center.x() + 1.0, b_center.y()),
                Modifiers::default(),
            ),
        );
        assert!(Arc::ptr_eq(
            view.read(cx).snapshot().expect("кадр"),
            &hovered
        ));
        let pan = |window: &mut Window, cx: &mut App, dx: f32| {
            window.dispatch_event(
                ScrollEvent {
                    position: point(px(b_center.x()), px(b_center.y())),
                    delta: ScrollDelta::Pixels(point(px(dx), px(0.0))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        };
        pan(window, cx, 180.0);
        assert!(view.read(cx).state().hovered_file().is_none());
        pan(window, cx, -180.0);
        assert_route(cx, &b, false);
        move_pointer(window, cx, (a_center, Modifiers::default()));
        assert_route(cx, &a, false);
        move_pointer(window, cx, (b_center, Modifiers::default()));
        window.dispatch_event(
            MouseExitEvent {
                position: point(px(b_center.x()), px(b_center.y())),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert_route(cx, &a, false);

        click(window, cx, (b_center, Modifiers::default()));
        move_pointer(window, cx, (a_center, Modifiers::default()));
        assert_route(cx, &b, true);
        window.press("escape", cx);
        assert_route(cx, &a, false);
    })
    .expect("события указателя");
}

#[test]
fn idle_canvas_publishes_exact_bundles_without_another_input_event()
-> Result<(), Box<dyn std::error::Error>> {
    let a = file("from.rs");
    let b = file("to.rs");
    let rows = 1100;
    let mut records = BTreeMap::new();
    for row in 0..rows {
        let start = 2 * row;
        let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 1))?;
        records.insert(
            start,
            DependencyRecord::new(a.clone(), "to".into(), range)
                .with_target(DependencyTarget::Resolved(b.clone())),
        );
    }
    let mut delta = GraphDelta::default();
    delta.set_file(a.clone(), FileGraph::new(ByteSize::new(2200), records));
    delta.set_file(b, FileGraph::new(ByteSize::new(1), BTreeMap::new()));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let sources = [(a, Arc::new(SourceExcerpt::new(&"x\n".repeat(1100))))].into();
    let scene = CanvasScene::new(Arc::new(graph), sources, Viewport::new(1024., 768.))?;
    let (mut cx, window, view) = open_canvas(scene, CanvasState::default());
    let initial = cx
        .update_window(window, |_, _, cx| {
            view.update(cx, |view, cx| {
                let camera = view.state.camera_mut();
                *camera = Camera::default();
                assert!(camera.zoom_by(0.01));
                view.refresh(cx);
                view.snapshot().cloned()
            })
        })?
        .ok_or("нет предварительного кадра")?;
    assert!(futures::executor::block_on(
        initial.pending_bundles().ok_or("нет ожидаемого индекса")?
    ));
    cx.run_until_parked();
    let published = cx
        .update_window(window, |_, _, cx| view.read(cx).snapshot().cloned())?
        .ok_or("нет кадра")?;
    assert!(published.pending_bundles().is_none());
    assert!(Arc::ptr_eq(&initial.edge_index, &published.edge_index));
    assert!(published.edges().iter().any(|edge| edge.count() > 1));
    cx.run_until_parked();
    assert!(cx.update_window(window, |_, _, cx| {
        view.read(cx)
            .snapshot()
            .is_some_and(|s| Arc::ptr_eq(s, &published))
    })?);
    Ok(())
}

#[test]
fn temporal_edges_request_frames_without_rebuilding_the_canonical_snapshot() {
    let Fixture {
        scene,
        mut state,
        b,
        ..
    } = fixture(CanvasMode::Graph, true);
    state.filters_mut().display_mut().set_ordinary_edge_limit(1);
    let (mut cx, window, view) = open_canvas(scene, state);
    let target = NodeId::File(b);
    let snapshot = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            let center = view
                .read(cx)
                .snapshot()
                .expect("кадр")
                .nodes()
                .iter()
                .find(|node| node.id() == &target)
                .expect("видимый файл")
                .bounds()
                .center();
            move_pointer(window, cx, (center, Modifiers::default()));
            window.render_frame(cx);
            let snapshot = Arc::clone(view.read(cx).snapshot().expect("канонический кадр"));
            let [edge] = snapshot.edges() else {
                panic!("одна каноническая связь")
            };
            assert_eq!(edge.source(), &target);
            assert_eq!(window.simulate_next_frame(cx), 1);
            snapshot
        })
        .expect("запуск перехода");

    cx.advance_clock(Duration::from_millis(32));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(Arc::ptr_eq(
            view.read(cx).snapshot().expect("кадр после тика"),
            &snapshot
        ));
        assert_eq!(window.simulate_next_frame(cx), 1);
        cx.set_reduce_motion(true);
        window.render_frame(cx);
        assert_eq!(window.simulate_next_frame(cx), 0);
    })
    .expect("кадр анимации и reduced motion");
}

fn wheel_scene() -> (CanvasScene, CanvasState) {
    let mut delta = GraphDelta::default();
    let a = file("a.rs");
    let mut imports = BTreeMap::new();
    let line = "import './b';\n";
    for row in 0_usize..96 {
        let b = file(&format!("b{row:02}.rs"));
        let offset = row.checked_mul(line.len()).expect("смещение строки");
        let start = u32::try_from(offset).expect("import offset");
        let end = start.checked_add(1).expect("конец импорта");
        let range =
            TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).expect("import range");
        imports.insert(
            u32::try_from(row).expect("row index"),
            DependencyRecord::new(a.clone(), "b".into(), range)
                .with_target(DependencyTarget::Resolved(b.clone())),
        );
        delta.set_file(b, FileGraph::new(ByteSize::new(1), BTreeMap::new()));
    }
    delta.set_file(a.clone(), FileGraph::new(ByteSize::new(1), imports));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("graph");
    let viewport = Viewport::new(1024.0, 768.0);
    let sources = BTreeMap::from([(a, Arc::new(SourceExcerpt::new(&line.repeat(96))))]);
    let scene = CanvasScene::new(Arc::new(graph), sources, viewport).expect("scene");
    let mut state = CanvasState::default();
    state
        .filters_mut()
        .display_mut()
        .set_ordinary_edge_limit(32);
    (scene, state)
}

fn assert_continuing_ink(
    before: &[crate::canvas::edge::paint_probe::PaintedRoute],
    after: &[crate::canvas::edge::paint_probe::PaintedRoute],
    dy: f32,
) {
    let mut continuing = false;
    for route in before {
        let moved = route
            .endpoints
            .map(|point| CanvasPoint::new(point.x(), point.y() + dy));
        if let Some(matched) =
            after.iter().find(|candidate| {
                candidate.id == route.id
                    && candidate.endpoints.iter().zip(moved).all(|(p, q)| {
                        (p.x() - q.x()).abs() < 0.001 && (p.y() - q.y()).abs() < 0.001
                    })
            })
        {
            assert_eq!(route.opacity.to_bits(), matched.opacity.to_bits());
            continuing = true;
        }
    }
    assert!(
        continuing,
        "при смене направления должны остаться общие маршруты"
    );
}

fn set_wheel_camera(view: &mut CanvasView, cx: &mut gpui_kit::Context<'_, CanvasView>) {
    let camera = view.state_mut().camera_mut();
    *camera = Camera::default();
    assert!(camera.zoom_by(0.3));
    assert!(camera.pan_by(CanvasDelta::new(0.0, -200.0)));
    view.refresh(cx);
}

#[test]
fn wheel_reversal_preserves_edge_ink_and_settles_to_exact_canonical_paint() {
    use crate::canvas::edge::paint_probe;

    let (scene, state) = wheel_scene();
    let (mut app, handle, view) = open_canvas(scene, state);
    let wheel = |pointer: CanvasPoint, delta| {
        ScrollEvent {
            position: point(px(pointer.x()), px(pointer.y())),
            delta: ScrollDelta::Pixels(point(px(0.0), px(delta))),
            ..Default::default()
        }
        .to_platform_input()
    };
    paint_probe::enable();
    let (camera, canonical, initial, initial_raster, pointer) = app
        .update_window(handle, |_, window, cx| {
            cx.set_reduce_motion(true);
            view.update(cx, set_wheel_camera);
            window.render_frame(cx);
            let pointer = CanvasPoint::new(700.0, 350.0);
            let initial = paint_probe::take();
            let canvas = view.read(cx);
            let snapshot = Arc::clone(canvas.snapshot().expect("initial snapshot"));
            assert_eq!(snapshot.edges().len(), 32);
            assert!((1..=32).contains(&initial.len()));
            cx.set_reduce_motion(false);
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            let initial_raster = paint_probe::take_raster();
            assert_ne!(initial_raster.len(), 0);
            (
                *view.read(cx).state().camera(),
                snapshot,
                initial,
                initial_raster,
                pointer,
            )
        })
        .expect("initialize canonical paint");

    let outgoing = app
        .update_window(handle, |_, window, cx| {
            window.dispatch_event(wheel(pointer, 200.0), cx);
            let canvas = view.read(cx);
            assert_ne!(canvas.state().camera(), &camera);
            let snapshot = canvas.snapshot().expect("after outward wheel");
            assert_eq!(snapshot.edges().len(), 32);
            let routes = |frame: &crate::RenderSnapshot| {
                frame
                    .edges()
                    .iter()
                    .map(|edge| edge.route)
                    .collect::<Vec<_>>()
            };
            assert_ne!(routes(snapshot), routes(&canonical));
            window.render_frame(cx);
            *view.read(cx).state().camera()
        })
        .expect("wheel dispatched outward");

    app.advance_clock(Duration::from_millis(32));
    app.update_window(handle, |_, window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 1);
        window.draw(cx).clear(cx);
        let before = paint_probe::take();
        assert!((1..=32).contains(&before.len()));
        window.dispatch_event(wheel(pointer, -200.0), cx);
        assert_eq!(view.read(cx).state().camera(), &camera);
        window.draw(cx).clear(cx);
        let after = paint_probe::take();
        assert!((1..=32).contains(&after.len()));
        let dy = camera.offset().y() - outgoing.offset().y();
        assert_continuing_ink(&before, &after, dy);
    })
    .expect("wheel reversed before handoff");

    let mut live_frames = 0;
    let mut last_paint = Vec::new();
    let mut last_raster = Vec::new();
    for _ in 0..24 {
        app.advance_clock(Duration::from_millis(17));
        app.update_window(handle, |_, window, cx| {
            let callbacks = window.simulate_next_frame(cx);
            assert!(callbacks <= 1);
            if callbacks == 1 {
                live_frames += 1;
                window.draw(cx).clear(cx);
                last_paint = paint_probe::take();
                last_raster = paint_probe::take_raster();
                assert!((1..=32).contains(&last_paint.len()));
            }
        })
        .expect("advance GPUI animation");
    }
    assert!(live_frames > 0);
    app.update_window(handle, |_, window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 0);
        let snapshot = view.read(cx).snapshot().expect("settled snapshot");
        assert_eq!(snapshot.edges(), canonical.edges());
        assert_eq!(last_paint, initial);
        assert_eq!(last_raster, initial_raster);
    })
    .expect("exact final drawing with frame chain idle");
}

#[test]
fn canvas_controls_block_file_hover_but_keep_scroll_and_button_input() {
    let Fixture {
        scene, state, b, ..
    } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let zoom_in = "canvas-zoom-in";
        let button = window.find(zoom_in).bounds().center();
        let file = NodeId::File(b);
        let center = view
            .read(cx)
            .snapshot()
            .expect("кадр")
            .nodes()
            .iter()
            .find(|node| node.id() == &file)
            .expect("видимый файл")
            .bounds()
            .center();
        let dx = f32::from(button.x) - center.x();
        let dy = f32::from(button.y) - center.y();
        window.dispatch_event(
            ScrollEvent {
                position: point(px(center.x()), px(center.y())),
                delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        let position = CanvasPoint::new(f32::from(button.x), f32::from(button.y));
        assert_eq!(
            view.read(cx).snapshot().expect("кадр").hit_test(position),
            Some(&file)
        );
        window.hover(zoom_in, cx);
        assert!(view.read(cx).state().hovered_file().is_none());
        let previous = view.read(cx).state().camera().offset().x();
        window.scroll(zoom_in, ScrollDelta::Pixels(point(px(10.0), px(0.0))), cx);
        assert!((view.read(cx).state().camera().offset().x() - previous - 10.0).abs() < 0.001);
        let previous = view.read(cx).state().camera().zoom();
        window.click(zoom_in, cx);
        let state = view.read(cx).state();
        assert!(state.camera().zoom() > previous);
        assert!(!state.selection().has_selection());
    })
    .expect("панель управления");
}

#[test]
fn graph_toolbar_has_compact_named_controls_without_mode_switch() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("canvas-mode-graph").is_none());
        assert!(window.try_find("canvas-mode-tree-map").is_none());
        for (id, name) in [
            ("canvas-tool-select", "Select"),
            ("canvas-tool-move", "Move"),
            ("canvas-display-dependencies", "Hide dependencies"),
            ("canvas-quick-settings", "Quick settings"),
            ("canvas-zoom-out", "Zoom out"),
            ("canvas-zoom-in", "Zoom in"),
            ("canvas-fit-all", "Fit all"),
        ] {
            let control = window.find(id);
            assert_eq!(control.label(), Some(name), "{id}");
            let bounds = control.bounds();
            assert!(bounds.left() >= px(0.0), "{id} обрезан слева");
            assert!(bounds.right() <= px(1024.0), "{id} обрезан справа");
        }
        assert!(window.find("canvas-zoom-value").visible());

        window.click("canvas-display-dependencies", cx);
        assert!(
            !view
                .read(cx)
                .state()
                .filters()
                .display()
                .dependencies_visible()
        );
        assert_eq!(
            window.find("canvas-display-dependencies").label(),
            Some("Show dependencies")
        );
    })
    .expect("компактная toolbar графа");
}

#[test]
fn toolbar_switches_tools_and_updates_selected_indicators() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("canvas-tool-select").checked(), Some(true));
        assert_eq!(window.find("canvas-tool-move").checked(), Some(false));

        window.click("canvas-tool-move", cx);
        assert_eq!(view.read(cx).state().tool(), CanvasTool::Move);
        assert_eq!(window.find("canvas-tool-select").checked(), Some(false));
        assert_eq!(window.find("canvas-tool-move").checked(), Some(true));

        window.click("canvas-tool-select", cx);
        assert_eq!(view.read(cx).state().tool(), CanvasTool::Select);
        assert_eq!(window.find("canvas-tool-select").checked(), Some(true));
        assert_eq!(window.find("canvas-tool-move").checked(), Some(false));
    })
    .expect("Select и Move переключают состояние и selected indicator");
}

#[test]
fn toolbar_zoom_out_decreases_camera_zoom() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let previous = view.read(cx).state().camera().zoom();
        window.click("canvas-zoom-out", cx);
        assert!(view.read(cx).state().camera().zoom() < previous);
    })
    .expect("Zoom out уменьшает масштаб камеры");
}

#[test]
fn toolbar_fit_all_restores_camera_after_pan_and_zoom() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).is_fitted());
        view.update(cx, |view, cx| {
            assert!(view.state.camera_mut().pan_by(CanvasDelta::new(80.0, 40.0)));
            assert!(view.state.camera_mut().zoom_by(1.25));
            view.refresh(cx);
        });
        window.render_frame(cx);
        assert!(!view.read(cx).is_fitted());

        window.click("canvas-fit-all", cx);
        assert!(view.read(cx).is_fitted());
    })
    .expect("Fit all восстанавливает вмещение после pan и zoom");
}

#[test]
fn toolbar_disables_canvas_actions_while_loading() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |view, cx| view.set_status(CanvasStatus::Loading, cx));
        window.render_frame(cx);
        for id in [
            "canvas-tool-select",
            "canvas-tool-move",
            "canvas-display-dependencies",
            "canvas-zoom-out",
            "canvas-zoom-in",
            "canvas-fit-all",
        ] {
            assert_eq!(window.find(id).disabled(), Some(true), "{id}");
        }
        let tool = view.read(cx).state().tool();
        let zoom = view.read(cx).state().camera().zoom();
        let dependencies = view
            .read(cx)
            .state()
            .filters()
            .display()
            .dependencies_visible();

        window.click("canvas-tool-move", cx);
        window.click("canvas-zoom-in", cx);
        window.click("canvas-display-dependencies", cx);

        let canvas = view.read(cx);
        assert_eq!(canvas.state().tool(), tool);
        assert_eq!(canvas.state().camera().zoom(), zoom);
        assert_eq!(
            canvas.state().filters().display().dependencies_visible(),
            dependencies
        );
    })
    .expect("Loading отключает canvas actions и блокирует click");
}

#[test]
fn tree_map_toolbar_retains_return_to_graph() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::TreeMap, true);
    let (mut cx, window, view) = open_canvas(scene, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("canvas-mode-tree-map").is_none());
        window.click("canvas-mode-graph", cx);
        assert_eq!(view.read(cx).mode(), CanvasMode::Graph);
        assert!(window.try_find("canvas-mode-graph").is_none());
    })
    .expect("возврат из legacy TreeMap в граф");
}

#[test]
fn quick_settings_button_dispatches_action_to_parent() {
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let opened = Rc::new(Cell::new(0));
    let (mut cx, window, _) = open_canvas_with_probe(scene, state, Some(Rc::clone(&opened)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("canvas-quick-settings", cx);
    })
    .expect("кнопка Quick settings принимает click");
    cx.run_until_parked();
    assert_eq!(opened.get(), 1);
}

#[test]
fn scene_changes_clear_hover_even_when_a_file_remains_under_the_pointer() {
    let id = file("main.rs");
    let mut delta = GraphDelta::default();
    delta.set_file(
        id.clone(),
        FileGraph::new(ByteSize::new(1), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph
        .apply(GraphRevision::INITIAL, delta)
        .expect("граф с одним файлом");
    let graph = Arc::new(graph);
    let scene = CanvasScene::new(
        Arc::clone(&graph),
        BTreeMap::new(),
        Viewport::new(1024.0, 768.0),
    )
    .expect("сцена с одним файлом");
    let (mut cx, window, view) = open_canvas(scene, CanvasState::default());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let center = CanvasPoint::new(512.0, 384.0);
        let assert_file_at_center = |cx: &App| {
            assert_eq!(
                view.read(cx).snapshot().expect("кадр").hit_test(center),
                Some(&NodeId::File(id.clone()))
            );
        };
        assert_file_at_center(cx);
        move_pointer(window, cx, (center, Modifiers::default()));
        assert_eq!(view.read(cx).state().hovered_file(), Some(&id));

        view.update(cx, |view, cx| view.set_mode(CanvasMode::TreeMap, cx));
        assert_file_at_center(cx);
        assert!(view.read(cx).state().hovered_file().is_none());
        window.render_frame(cx);
        move_pointer(window, cx, (center, Modifiers::default()));
        assert_eq!(view.read(cx).state().hovered_file(), Some(&id));

        let replacement = CanvasContent::new(graph, BTreeMap::new(), BTreeSet::new());
        view.update(cx, |view, cx| view.set_content(replacement, cx));
        assert_file_at_center(cx);
        assert!(view.read(cx).state().hovered_file().is_none());
    })
    .expect("смена сцены с неподвижным указателем");
}

fn open_canvas(
    scene: CanvasScene,
    state: CanvasState,
) -> (
    HeadlessAppContext,
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<CanvasView>,
) {
    open_canvas_with_probe(scene, state, None)
}

fn open_canvas_with_probe(
    scene: CanvasScene,
    state: CanvasState,
    quick_settings: Option<Rc<Cell<u32>>>,
) -> (
    HeadlessAppContext,
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<CanvasView>,
) {
    open_configured_canvas((scene, state), quick_settings, std::convert::identity)
}

fn open_configured_canvas(
    (scene, state): (CanvasScene, CanvasState),
    quick_settings: Option<Rc<Cell<u32>>>,
    configure: impl FnOnce(CanvasView) -> CanvasView + 'static,
) -> (
    HeadlessAppContext,
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<CanvasView>,
) {
    open_sized_canvas((scene, state, 1024.), quick_settings, configure)
}

fn open_sized_canvas(
    (scene, state, width): (CanvasScene, CanvasState, f32),
    quick_settings: Option<Rc<Cell<u32>>>,
    configure: impl FnOnce(CanvasView) -> CanvasView + 'static,
) -> (
    HeadlessAppContext,
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<CanvasView>,
) {
    let mut cx = HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
    let mut canvas = None;
    let (window, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    gpui_kit::Point::default(),
                    size(px(width), px(768.0)),
                ))),
                show: false,
                ..Default::default()
            },
            cx,
            |window, cx| {
                let view = cx.new(|cx| {
                    let mut view = configure(CanvasView::new(window, cx));
                    view.scene = Some(scene);
                    view.state = state;
                    view.fit_all(cx);
                    view
                });
                canvas = Some(view.clone());
                cx.new(|_| FittedCanvas(view, quick_settings, width))
            },
        )
        .expect("headless canvas")
    });
    (cx, window, canvas.expect("canvas created"))
}

struct FittedCanvas(gpui_kit::Entity<CanvasView>, Option<Rc<Cell<u32>>>, f32);

impl Render for FittedCanvas {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<'_, Self>) -> impl IntoElement {
        div()
            .key_context("CanvasTestParent")
            .w(px(self.2))
            .h(px(768.0))
            .flex()
            .flex_col()
            .when_some(self.1.clone(), |element, opened| {
                element.on_action(move |_: &crate::OpenQuickSettings, _, _| {
                    opened.set(opened.get().checked_add(1).expect("число открытий"));
                })
            })
            .child(self.0.clone())
    }
}

fn click(window: &mut Window, cx: &mut App, (center, modifiers): (CanvasPoint, Modifiers)) {
    let position = point(px(center.x()), px(center.y()));
    move_pointer(window, cx, (center, modifiers));
    window.dispatch_event(
        MouseDownEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(
        MouseUpEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

fn move_pointer(window: &mut Window, cx: &mut App, (center, modifiers): (CanvasPoint, Modifiers)) {
    window.dispatch_event(
        MouseMoveEvent {
            position: point(px(center.x()), px(center.y())),
            modifiers,
            pressed_button: None,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}
