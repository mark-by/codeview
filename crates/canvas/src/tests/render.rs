use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RelativePath, RootId,
    SymbolId, TextRange,
};
use gpui_kit::{
    App, AppContext as _, Bounds, HeadlessAppContext, InputEvent as _, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, NoopTextSystem, Window, WindowBounds,
    WindowOptions, assets::Assets, div, point, prelude::*, px, size, test::TestWindowExt as _,
};

use crate::{
    Camera, CanvasDelta, CanvasMode, CanvasPoint, CanvasRect, CanvasScene, CanvasState, CanvasView,
    NodeDetail, SourceExcerpt, Viewport,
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
fn repeated_references_leave_each_displayed_source_row_but_share_a_file_target() {
    let a = file("README.md");
    let b = file("guide.md");
    let text = "# 猫\r\n[one](guide.md) [two](guide.md)\r\n\r\n[last](guide.md)";
    let references = text.match_indices('[').enumerate().map(|(key, (byte, _))| {
        let start = u32::try_from(byte).unwrap();
        let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 1)).unwrap();
        (
            u32::try_from(key).unwrap(),
            DependencyRecord::new(a.clone(), "guide.md".into(), range)
                .with_target(DependencyTarget::Resolved(b.clone())),
        )
    });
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
    let sources = [(a.clone(), Arc::new(SourceExcerpt::new(text)))].into();
    let scene = CanvasScene::new(Arc::new(graph), sources, Viewport::new(4000., 4000.)).unwrap();
    let snapshot = scene.snapshot();
    let bounds = |file| CanvasRect::from_world(scene.node(&NodeId::File(file)).unwrap());
    let (source, target) = (bounds(a), bounds(b));
    let mut routes = snapshot.edges().to_vec();
    routes.sort_by(|a, b| a.start().y().total_cmp(&b.start().y()));
    assert_eq!(routes.len(), 2);
    for (edge, (local_y, count)) in routes.iter().zip([(54.89, 2), (96.29, 1)]) {
        assert_eq!(edge.count(), count);
        assert!((edge.start().x() - source.right()).abs() < 0.001);
        assert!((edge.start().y() - source.origin().y() - local_y).abs() < 0.001);
        assert_eq!(
            edge.end(),
            CanvasPoint::new(target.origin().x(), target.center().y())
        );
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
    let mut cx = HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
    let mut canvas = None;
    let (window, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1024.0), px(768.0)),
                ))),
                show: false,
                ..Default::default()
            },
            cx,
            |window, cx| {
                let view = cx.new(|cx| {
                    let mut view = CanvasView::new(window, cx);
                    view.scene = Some(scene);
                    view.state = state;
                    view.fit_all(cx);
                    view
                });
                canvas = Some(view.clone());
                cx.new(|_| FittedCanvas(view))
            },
        )
        .expect("headless canvas")
    });
    let view = canvas.expect("canvas created");

    cx.update_window(window.into(), |_, window, cx| {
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
        click(window, cx, a_center, Modifiers::default());
        assert_eq!(pairs(cx), [(a.clone(), c.clone())].into());

        let is_mac = cx.platform_info().is_mac();
        let secondary = Modifiers {
            platform: is_mac,
            control: !is_mac,
            ..Default::default()
        };
        click(window, cx, b_center, secondary);
        assert_eq!(pairs(cx), all);
        click(window, cx, a_center, secondary);
        assert_eq!(pairs(cx), [(b.clone(), c.clone())].into());
        view.update(cx, |view, cx| view.set_dependencies_visible(false, cx));
        assert!(pairs(cx).is_empty());
        view.update(cx, |view, cx| view.set_dependencies_visible(true, cx));
        assert_eq!(pairs(cx), [(b.clone(), c.clone())].into());
        window.press("escape", cx);
        assert_eq!(pairs(cx), all);

        click(window, cx, a_center, Modifiers::default());
        assert_eq!(pairs(cx), [(a.clone(), c.clone())].into());
        click(
            window,
            cx,
            CanvasPoint::new(990.0, 40.0),
            Modifiers::default(),
        );
        assert_eq!(pairs(cx), all);

        click(window, cx, a_center, Modifiers::default());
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

struct FittedCanvas(gpui_kit::Entity<CanvasView>);

impl Render for FittedCanvas {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<'_, Self>) -> impl IntoElement {
        div()
            .w(px(1024.0))
            .h(px(768.0))
            .flex()
            .flex_col()
            .child(self.0.clone())
    }
}

fn click(window: &mut Window, cx: &mut App, center: CanvasPoint, modifiers: Modifiers) {
    let position = point(px(center.x()), px(center.y()));
    window.dispatch_event(
        MouseMoveEvent {
            position,
            modifiers,
            pressed_button: None,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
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
