mod batch;
mod curve;
mod fade;
#[cfg(test)]
pub(super) mod paint_probe;
mod raster;
mod temporal;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui_kit::{
    App, Bounds, Context, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Path, PathBuilder, Pixels, Render, RenderImage, Size, Style, Window,
    component::ActiveTheme, px, relative,
};

use crate::canvas::{
    CanvasPoint, CanvasRect, RenderEdge, RenderSnapshot,
    edge_geometry::{EdgeFrame, EdgePathGeometry, RouteInk, crowd::MIN_COVERAGE, padded},
    palette::dependency_edge,
};

use self::{
    batch::PaintBatch,
    curve::{Cubic, to_gpui},
    fade::MiddleFade,
    temporal::RouteFades,
};

#[derive(Default)]
pub(super) struct EdgeView {
    snapshot: Option<Arc<RenderSnapshot>>,
    fades: RouteFades,
    immediate: bool,
    frame_pending: bool,
    images: ImageCache,
}

impl EdgeView {
    pub(super) fn new(cx: &Context<'_, Self>) -> Self {
        cx.on_release(|view, cx| {
            for image in view.images.borrow_mut().drain(..) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self::default()
    }

    pub(super) fn set_snapshot(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|prev| Arc::ptr_eq(prev, snapshot))
        {
            return;
        }
        let same_layout = self
            .snapshot
            .as_ref()
            .is_some_and(|prev| Arc::ptr_eq(&prev.edge_index, &snapshot.edge_index));
        let immediate = snapshot.edge_immediate || cx.reduce_motion();
        let targets = targets(snapshot);
        if immediate {
            self.fades = RouteFades::default();
        } else if self.immediate || !same_layout {
            self.fades.reset(targets);
        } else {
            if self.snapshot.as_ref().is_some_and(|prev| {
                prev.edge_camera != snapshot.edge_camera
                    || prev.edge_viewport != snapshot.edge_viewport
            }) {
                let frame = edge_frame(snapshot);
                self.fades.cull(|id, coverage| {
                    snapshot
                        .edge_index
                        .paint_route((id, coverage), &frame)
                        .is_some()
                });
            }
            self.fades.retarget(
                targets,
                (cx.background_executor().now(), snapshot.edge_limit),
            );
        }
        self.immediate = immediate;
        self.snapshot = Some(Arc::clone(snapshot));
        cx.notify();
    }

    fn schedule_frame(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.frame_pending {
            return;
        }
        self.frame_pending = true;
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    view.frame_pending = false;
                    if view.fades.is_active() {
                        view.fades.advance(cx.background_executor().now());
                        cx.notify();
                        window.refresh();
                    }
                });
            }
        });
    }
}

fn edge_frame(snapshot: &RenderSnapshot) -> EdgeFrame<'_> {
    EdgeFrame::new(
        &snapshot.edge_camera,
        snapshot.edge_viewport,
        snapshot.edge_limit,
    )
}

fn targets(snapshot: &RenderSnapshot) -> impl Iterator<Item = (usize, RouteInk)> + '_ {
    snapshot
        .edges()
        .iter()
        .map(|edge| (edge.route, edge.geometry.route_ink()))
}

impl Render for EdgeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let mut routes = Vec::new();
        if let Some(snapshot) = &self.snapshot {
            let immediate = snapshot.edge_immediate || cx.reduce_motion();
            if immediate {
                if !self.immediate {
                    self.fades = RouteFades::default();
                }
                routes.extend(snapshot.edges().iter().map(PaintRoute::canonical));
            } else {
                if self.immediate {
                    self.fades.reset(targets(snapshot));
                }
                let now = cx.background_executor().now();
                self.fades.advance(now);
                if self.fades.is_active() {
                    let frame = edge_frame(snapshot);
                    routes.extend(self.fades.frame(now).filter_map(|(id, coverage, opacity)| {
                        let (endpoints, geometry) =
                            snapshot.edge_index.paint_route((id, coverage), &frame)?;
                        Some(PaintRoute {
                            #[cfg(test)]
                            id,
                            endpoints,
                            geometry,
                            opacity,
                        })
                    }));
                    self.schedule_frame(window, cx);
                } else {
                    routes.extend(snapshot.edges().iter().map(PaintRoute::canonical));
                }
            }
            self.immediate = immediate;
        }
        EdgeLayer {
            routes,
            images: Rc::clone(&self.images),
        }
    }
}

struct PaintRoute {
    #[cfg(test)]
    id: usize,
    endpoints: [CanvasPoint; 2],
    geometry: EdgePathGeometry,
    opacity: f32,
}

impl PaintRoute {
    const fn canonical(edge: &RenderEdge) -> Self {
        Self {
            #[cfg(test)]
            id: edge.route,
            endpoints: edge.world_endpoints,
            geometry: edge.geometry,
            opacity: 1.0,
        }
    }
}

struct EdgeLayer {
    routes: Vec<PaintRoute>,
    images: ImageCache,
}

impl EdgeLayer {
    fn color(&self, cx: &App) -> Hsla {
        if self
            .routes
            .first()
            .is_some_and(|edge| edge.geometry.is_file_focused())
        {
            cx.theme().selection
        } else {
            dependency_edge().opacity(0.75)
        }
    }
}

type ImageCache = Rc<RefCell<Vec<Arc<RenderImage>>>>;

enum EdgePaint {
    Raster(raster::Grid, Vec<raster::Tile>),
    Paths(Vec<PaintBatch>),
}

impl Element for EdgeLayer {
    type RequestLayoutState = ();
    type PrepaintState = EdgePaint;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("canvas-edges".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout = window.request_layout(
            Style {
                size: Size {
                    width: relative(1.0).into(),
                    height: relative(1.0).into(),
                },
                ..Style::default()
            },
            Vec::new(),
            cx,
        );
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(grid) = raster::Grid::new(bounds, window.scale_factor()) {
            let tiles = grid.draw(&self.routes, self.color(cx).a);
            #[cfg(test)]
            paint_probe::record_raster(&self.routes, &tiles);
            EdgePaint::Raster(grid, tiles)
        } else {
            EdgePaint::Paths(PaintBatch::prepare(&self.routes, bounds))
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        batches: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // При выборе файла весь слой содержит только его выделенные связи.
        let color = self.color(cx);
        let previous = std::mem::take(&mut *self.images.borrow_mut());
        match batches {
            EdgePaint::Raster(grid, tiles) => {
                let images = raster::paint((*grid, std::mem::take(tiles)), color, window);
                *self.images.borrow_mut() = images;
            }
            EdgePaint::Paths(batches) => {
                window.paint_layer(|window| {
                    for (path, kept) in batches.drain(..).flat_map(PaintBatch::into_paths) {
                        window.paint_path(path, color.opacity(kept));
                    }
                });
            }
        }
        // Не возвращаем предыдущие слоты в атлас до размещения нового кадра.
        for image in previous {
            if let Err(error) = window.drop_image(image) {
                tracing::warn!(%error, "не удалось освободить тайл связей");
            }
        }
    }
}

struct EdgeInk<'a> {
    edge: &'a PaintRoute,
    bounds: Bounds<Pixels>,
}

impl<'a> EdgeInk<'a> {
    const fn new(edge: &'a PaintRoute, bounds: Bounds<Pixels>) -> Self {
        Self { edge, bounds }
    }

    fn append(&self, paths: &mut Vec<(Path, f32)>) {
        let geometry = &self.edge.geometry;
        let curve = Cubic::from_geometry(geometry);
        let coverage = geometry.coverage();
        let arrow = geometry.arrow_wings();
        let fade = if geometry.is_file_focused() {
            None
        } else {
            MiddleFade::for_layout_endpoints(self.edge.endpoints)
        };
        match fade {
            Some(fade) => paths.extend(self.faded(curve, fade)),
            None if uniform_coverage(coverage) => {
                if coverage[0] >= MIN_COVERAGE {
                    let mut solid = self.stroke();
                    curve.stroke(&mut solid);
                    paths.extend(self.finish(solid, coverage[0]));
                }
            }
            None => {
                paths.extend(
                    covered_spans(0.0..1.0, coverage)
                        .filter_map(|span| self.stroke_curve(curve, span)),
                );
            }
        }
        if let Some([left, right]) = arrow {
            let mut head = PathBuilder::fill();
            head.move_to(to_gpui(left));
            head.line_to(to_gpui(geometry.endpoints()[0]));
            head.line_to(to_gpui(right));
            head.close();
            paths.extend(self.finish(head, coverage[0]));
        }
    }

    fn faded(&self, curve: Cubic, fade: MiddleFade) -> impl Iterator<Item = (Path, f32)> + '_ {
        let coverage = self.edge.geometry.coverage();
        let mut reversed = coverage;
        reversed.reverse();
        [(curve, coverage), (curve.reversed(), reversed)]
            .into_iter()
            .flat_map(move |(side, samples)| {
                fade.spans().flat_map(move |(span, fade)| {
                    covered_spans(span, samples).filter_map(move |(span, kept)| {
                        self.stroke_curve(side, (span, kept * fade))
                    })
                })
            })
    }

    fn stroke_curve(
        &self,
        curve: Cubic,
        (span, kept): (std::ops::Range<f32>, f32),
    ) -> Option<(Path, f32)> {
        if kept < MIN_COVERAGE {
            return None;
        }
        let part = curve.portion(span);
        // Запас покрывает половину ширины штриха и сглаживание GPUI.
        let pad = self.edge.geometry.width().mul_add(0.5, 1.0);
        let viewport = padded(
            CanvasRect::new(
                CanvasPoint::default(),
                f32::from(self.bounds.size.width),
                f32::from(self.bounds.size.height),
            ),
            pad,
        );
        if !part.intersects(viewport) {
            return None;
        }
        let mut builder = self.stroke();
        part.stroke(&mut builder);
        self.finish(builder, kept)
    }

    fn stroke(&self) -> PathBuilder {
        PathBuilder::stroke(px(self.edge.geometry.width()))
    }

    fn finish(&self, mut builder: PathBuilder, kept: f32) -> Option<(Path, f32)> {
        builder.translate(self.bounds.origin);
        match builder.build() {
            Ok(path) => Some((path, kept * self.edge.opacity)),
            Err(error) => {
                tracing::warn!(%error, "не удалось построить геометрию связи");
                None
            }
        }
    }
}

fn uniform_coverage(values: [f32; 5]) -> bool {
    let [first, ..] = values;
    values
        .iter()
        .all(|value| value.partial_cmp(&first) == Some(std::cmp::Ordering::Equal))
}

fn covered_spans(
    span: std::ops::Range<f32>,
    [first, quarter, middle, three_quarters, last]: [f32; 5],
) -> impl Iterator<Item = (std::ops::Range<f32>, f32)> {
    let pairs: [(f32, f32, f32); 4] = [
        (0.0, first, quarter),
        (0.25, quarter, middle),
        (0.5, middle, three_quarters),
        (0.75, three_quarters, last),
    ];
    let constant = uniform_coverage([first, quarter, middle, three_quarters, last]);
    let whole = constant.then(|| (span.clone(), first));
    whole
        .into_iter()
        .chain(
            pairs
                .into_iter()
                .filter(move |_| !constant)
                .flat_map(move |(start, from, to)| {
                    // У штриха GPUI постоянная альфа, поэтому переход делим на полосы.
                    let part = start.max(span.start)..(start + 0.25).min(span.end);
                    let increment = if from.to_bits() == to.to_bits() {
                        1.0
                    } else {
                        0.25
                    };
                    [0.0_f32, 0.25, 0.5, 0.75]
                        .into_iter()
                        .take(if increment < 1.0 { 4 } else { 1 })
                        .filter_map(move |step| {
                            let width = part.end - part.start;
                            if width <= 0.0 {
                                return None;
                            }
                            let lo = step.mul_add(width, part.start);
                            let hi = (step + increment).mul_add(width, part.start);
                            let t = (f32::midpoint(lo, hi) - start) * 4.0;
                            Some((lo..hi, (to - from).mul_add(t, from)))
                        })
                }),
        )
}

#[cfg(test)]
mod tests {
    mod hub_repro;

    use std::{collections::BTreeMap, sync::Arc, time::Duration};

    use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
    use codeview_model::{
        ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, TextRange,
    };
    use gpui_kit::{AppContext as _, Bounds, HeadlessAppContext, NoopTextSystem, point, px, size};

    use super::{CanvasPoint, EdgeView};
    use crate::canvas::{
        CanvasScene, CanvasState, RenderEdge, Viewport, edge_geometry::EdgePathGeometry,
    };

    #[test]
    fn gpui_frame_chain_settles_after_repeated_retargeting() {
        let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
        let viewport = Viewport::new(1024.0, 768.0);
        let root = crate::canvas::test_root();
        let [a, b, target] = ["a.rs", "b.rs", "target.rs"]
            .map(|path| FileId::new(root, path.parse().expect("путь")));
        let mut delta = GraphDelta::default();
        let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(1)).expect("диапазон");
        for id in [&a, &b] {
            let dependency = DependencyRecord::new(id.clone(), "target".into(), range)
                .with_target(DependencyTarget::Resolved(target.clone()));
            delta.set_file(
                id.clone(),
                FileGraph::new(ByteSize::new(1), [(1, dependency)].into()),
            );
        }
        delta.set_file(target, FileGraph::new(ByteSize::new(1), BTreeMap::new()));
        let mut graph = StaticGraph::default();
        graph.apply(GraphRevision::INITIAL, delta).expect("граф");
        let mut scene =
            CanvasScene::new(Arc::new(graph), BTreeMap::new(), viewport).expect("сцена");
        let mut state = CanvasState::default();
        state.filters_mut().display_mut().set_ordinary_edge_limit(1);
        scene
            .refresh(&state, viewport)
            .expect("первый канонический кадр");
        let window = app
            .open_window(size(px(1024.0), px(768.0)), |_, cx| {
                cx.new(|cx| {
                    let mut view = EdgeView::default();
                    view.set_snapshot(scene.snapshot(), cx);
                    view
                })
            })
            .expect("headless GPUI window");
        for file in [&b, &a, &b] {
            assert!(state.set_hovered_file(Some(file)));
            scene.refresh(&state, viewport).expect("канонический кадр");
            let [expected] = scene.snapshot().edges() else {
                panic!("один маршрут")
            };
            assert_eq!(expected.source(), &NodeId::File(file.clone()));
            app.update_window(window.into(), |root, window, cx| {
                let view = root.downcast::<EdgeView>().expect("слой связей");
                view.update(cx, |view, cx| view.set_snapshot(scene.snapshot(), cx));
                window.draw(cx).clear(cx);
                assert_eq!(window.simulate_next_frame(cx), 1);
            })
            .expect("первый кадр");

            for frame in 1..=14 {
                app.advance_clock(Duration::from_millis(17));
                app.update_window(window.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let callbacks = window.simulate_next_frame(cx);
                    assert!(callbacks <= 1);
                    if frame == 1 {
                        assert_eq!(callbacks, 1);
                    }
                })
                .expect("тик GPUI");
            }
            app.advance_clock(Duration::from_millis(762));
            app.update_window(window.into(), |root, window, cx| {
                let view = root.downcast::<EdgeView>().expect("слой связей");
                assert!(!view.read(cx).fades.is_active());
                let now = cx.background_executor().now();
                assert_eq!(
                    view.read(cx).fades.frame(now).collect::<Vec<_>>(),
                    [(expected.route, expected.geometry.route_ink(), 1.0)]
                );
                assert_eq!(window.simulate_next_frame(cx), 0);
                assert!(Arc::ptr_eq(
                    view.read(cx).snapshot.as_ref().expect("слой"),
                    scene.snapshot()
                ));
            })
            .expect("переход завершился без нового ввода");
        }
    }

    pub(super) fn edge(world_endpoints: [CanvasPoint; 2], zoom: f32) -> RenderEdge {
        let endpoints = world_endpoints.map(|p| CanvasPoint::new(p.x() * zoom, p.y() * zoom));
        RenderEdge {
            route: 0,
            source: NodeId::Folder(FolderId::new(
                crate::canvas::test_root(),
                "source".parse().expect("папка source"),
            )),
            target: NodeId::Folder(FolderId::new(
                crate::canvas::test_root(),
                "target".parse().expect("папка target"),
            )),
            geometry: EdgePathGeometry::new(endpoints, zoom, [1.0; 5]),
            world_endpoints,
            count: 1,
            source_row: None,
            target_row: None,
        }
    }

    #[test]
    fn density_hides_curve_sections_and_arrow() {
        let mut edge = edge(
            [CanvasPoint::new(10.0, 20.0), CanvasPoint::new(130.0, 20.0)],
            1.0,
        );
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(160.0), px(50.0)));
        let endpoints = edge.geometry.endpoints();
        edge.geometry = EdgePathGeometry::new(endpoints, 1.0, [0.0; 5]);
        let grid = super::raster::Grid::new(bounds, 2.).expect("raster viewport");
        let draw = |edge: &RenderEdge| grid.draw(&[super::PaintRoute::canonical(edge)], 1.);
        assert!(draw(&edge).is_empty());

        edge.geometry = EdgePathGeometry::new(endpoints, 1.0, [0.0, 0.0, 0.0, 1.0, 1.0]);
        let tiles = draw(&edge);
        assert!((0..130).all(|x| super::raster::test_alpha(&tiles, x, 39) == 0));
        assert!(super::raster::test_alpha(&tiles, 258, 39) > 200);
    }

    #[test]
    fn diagonal_dependencies_fill_the_arrow_at_the_importer_in_both_directions() {
        for (start_x, end_x, wing_x) in [(20.0, 140.0, 28.0), (140.0, 20.0, 148.0)] {
            let edge = edge(
                [
                    CanvasPoint::new(start_x, 20.0),
                    CanvasPoint::new(end_x, 140.0),
                ],
                1.0,
            );
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(160.0), px(160.0)));
            let grid = super::raster::Grid::new(bounds, 2.).expect("raster viewport");
            let tiles = grid.draw(&[super::PaintRoute::canonical(&edge)], 1.);
            let alpha = |x, y| super::raster::test_alpha(&tiles, x, y);
            let base = num_traits::AsPrimitive::<usize>::as_(wing_x * 2.);
            assert!(alpha(base - 2, 34) > 200, "нет заливки верхнего крыла");
            assert!(alpha(base - 2, 45) > 200, "нет заливки нижнего крыла");
            assert_eq!(alpha(base + 1, 34), 0, "заливка за основанием стрелки");
        }
    }
}
