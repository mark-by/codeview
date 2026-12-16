use num_traits::AsPrimitive;
use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{NodeId, Projection};
use codeview_layout::LayoutSnapshot;
use codeview_model::{FileId, TextRange};

use crate::canvas::{
    Camera, CanvasPoint, CanvasRect, RenderEdge, SourceExcerpt,
    card_source::{EditColumns, edit_row_center},
};

#[cfg(test)]
mod column_tests;
pub(super) mod crowd;
#[cfg(test)]
mod diff_tests;
mod lanes;

type Sources = BTreeMap<FileId, Arc<SourceExcerpt>>;
type Rows = BTreeMap<FileId, Arc<crate::DiffRows>>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Anchor {
    logical: usize,
    display: usize,
}

impl Anchor {
    fn resolve(
        source: &SourceExcerpt,
        diff: Option<&crate::DiffRows>,
        range: TextRange,
    ) -> Option<Self> {
        let logical = source.reference_row(range)?;
        let display = if let Some(rows) = diff {
            let byte = (range.start().get() as usize).checked_sub(source.line_offset(logical)?)?;
            rows.row_for_byte(logical, byte)
                .or_else(|| rows.display_row(logical))?
        } else {
            logical
        };
        Some(Self { logical, display })
    }

    fn point(
        anchor: Option<Self>,
        (card, columns): (CanvasRect, Option<EditColumns>),
        outgoing: bool,
    ) -> CanvasPoint {
        let edge = if outgoing {
            card.right()
        } else {
            card.origin().x()
        };
        let Some(anchor) = anchor else {
            return CanvasPoint::new(edge, card.center().y());
        };
        let (x, row) = columns.map_or((edge, anchor.display), |columns| {
            let (column, row) = columns.position(anchor.logical);
            let width = card.width() / AsPrimitive::<f32>::as_(columns.count());
            let boundary = column.saturating_add(usize::from(outgoing));
            (
                width.mul_add(AsPrimitive::<f32>::as_(boundary), card.origin().x()),
                row,
            )
        });
        CanvasPoint::new(x, card.origin().y() + edit_row_center(row))
    }
}

/// Мировая геометрия связей, общая для всех положений камеры одной раскладки.
#[derive(Debug)]
pub(super) struct EdgeGeometry {
    source: NodeId,
    target: NodeId,
    world: EdgeCurve,
    cards: [CanvasRect; 2],
    count: usize,
    pair_count: usize,
    source_row: Option<usize>,
    target_row: Option<usize>,
    width: f32,
    crowd: crowd::Levels,
}

impl EdgeGeometry {
    pub(crate) fn build(
        projection: &Projection,
        layout: &LayoutSnapshot,
        sources: Option<&Sources>,
    ) -> Vec<Self> {
        Self::build_diff(projection, layout, (sources, &Rows::new()))
    }

    pub(crate) fn build_diff(
        projection: &Projection,
        layout: &LayoutSnapshot,
        (sources, diff): (Option<&Sources>, &Rows),
    ) -> Vec<Self> {
        let mut edges = Vec::new();
        let anchors = |node: &NodeId, card: CanvasRect| {
            let data = node.file().and_then(|file| {
                let source = sources?.get(file)?;
                Some((source, diff.get(file).map(AsRef::as_ref)))
            });
            let columns = match data {
                Some((source, None)) => {
                    Some(EditColumns::from_width(source.lines().len(), card.width()))
                }
                _ => None,
            };
            let resolve =
                move |range| data.and_then(|(source, rows)| Anchor::resolve(source, rows, range));
            (resolve, columns)
        };
        for edge in projection.edges() {
            let (Some(source), Some(target)) =
                (layout.rect(edge.source()), layout.rect(edge.target()))
            else {
                continue;
            };
            let source = CanvasRect::from_world(source);
            let target = CanvasRect::from_world(target);
            let pair_count = edge.source_ranges().len();
            let (source_anchor, source_columns) = anchors(edge.source(), source);
            let (target_anchor, target_columns) = anchors(edge.target(), target);
            let mut rows = BTreeMap::new();
            for (source_range, target_range) in edge.source_ranges().zip(edge.target_ranges()) {
                let key = (
                    source_anchor(source_range),
                    target_range.and_then(target_anchor),
                );
                let count = rows.entry(key).or_insert(0_usize);
                *count = count.saturating_add(1);
            }
            for ((source_row, target_row), count) in rows {
                let endpoints = [
                    Anchor::point(source_row, (source, source_columns), true),
                    Anchor::point(target_row, (target, target_columns), false),
                ];
                edges.push(Self {
                    world: EdgeCurve::new(endpoints, 1.0),
                    cards: [source, target],
                    source: edge.source().clone(),
                    target: edge.target().clone(),
                    count,
                    pair_count,
                    source_row: source_row.map(|row| row.logical),
                    target_row: target_row.map(|row| row.logical),
                    width: stroke_width(count),
                    crowd: [0; 5],
                });
            }
        }
        let bends = lanes::offsets(edges.iter().map(|edge| edge.world.endpoints()));
        for (edge, bend) in edges.iter_mut().zip(bends) {
            edge.world.controls = controls(edge.world.endpoints(), bend, BACK_HANDLE);
        }
        edges
    }

    pub(crate) fn bounds(&self) -> CanvasRect {
        self.world.hull()
    }

    pub(super) const fn world_endpoints(&self) -> [CanvasPoint; 2] {
        self.world.endpoints()
    }

    pub(super) const fn row_endpoints(&self) -> [(&NodeId, Option<usize>); 2] {
        [
            (&self.source, self.source_row),
            (&self.target, self.target_row),
        ]
    }

    pub(super) const fn polygon(&self) -> [CanvasPoint; 4] {
        let [a, d] = self.world.endpoints();
        let [b, c] = self.world.controls;
        [a, b, c, d]
    }

    pub(super) fn samples(&self) -> [CanvasPoint; 5] {
        self.world.samples()
    }

    pub(super) fn touches_selection(&self, selection: &crate::Selection) -> bool {
        selection.is_node_selected(&self.source) || selection.is_node_selected(&self.target)
    }

    pub(crate) const fn strength(&self) -> (usize, usize) {
        (self.pair_count, self.count)
    }

    pub(super) fn visible_card_count(&self, viewport: CanvasRect) -> u8 {
        let [source, target] = self.cards;
        u8::from(source.intersects(viewport)).saturating_add(u8::from(target.intersects(viewport)))
    }

    pub(super) fn visible_files(&self, viewport: CanvasRect) -> impl Iterator<Item = &FileId> {
        [&self.source, &self.target]
            .into_iter()
            .zip(self.cards)
            .filter(move |(_, card)| card.intersects(viewport))
            .filter_map(|(node, _)| node.file())
    }

    pub(super) fn touches_file(&self, file: &FileId) -> bool {
        [&self.source, &self.target]
            .into_iter()
            .any(|node| matches!(node, NodeId::File(endpoint) if endpoint == file))
    }

    #[cfg(test)]
    fn visible(&self, camera: &Camera, viewport: CanvasRect) -> Option<RenderEdge> {
        self.visible_geometry(
            &EdgeFrame::new(camera, viewport, usize::MAX),
            EdgeCoverage::Sampled([1.0; 5]),
        )
        .map(|geometry| self.render(geometry, 0))
    }

    pub(crate) fn coverage(
        &self,
        crowd: &crowd::CrowdCoverage,
        selection: &crate::Selection,
    ) -> Option<EdgeCoverage> {
        if self.touches_selection(selection) {
            Some(EdgeCoverage::Sampled([1.0; 5]))
        } else {
            crowd
                .for_edge(self.crowd, self.pair_count)
                .map(EdgeCoverage::Sampled)
        }
    }

    pub(crate) fn visible_geometry(
        &self,
        frame: &EdgeFrame<'_>,
        coverage: EdgeCoverage,
    ) -> Option<EdgePathGeometry> {
        self.geometry_with_ink(
            frame,
            RouteInk {
                coverage,
                width: self.width,
            },
        )
    }

    pub(super) fn geometry_with_ink(
        &self,
        frame: &EdgeFrame<'_>,
        ink: RouteInk,
    ) -> Option<EdgePathGeometry> {
        let geometry = EdgePathGeometry {
            curve: self.world.to_screen(frame.camera),
            width: ink.width,
            arrow_length: frame.arrow_length,
            coverage: ink.coverage,
        };
        geometry.intersects(frame.viewport).then_some(geometry)
    }

    pub(crate) fn render(&self, geometry: EdgePathGeometry, route: usize) -> RenderEdge {
        RenderEdge {
            route,
            source: self.source.clone(),
            target: self.target.clone(),
            world_endpoints: self.world.endpoints(),
            geometry,
            count: self.count,
            source_row: self.source_row,
            target_row: self.target_row,
        }
    }
}

pub(super) struct EdgeFrame<'a> {
    pub(super) camera: &'a Camera,
    pub(super) viewport: CanvasRect,
    pub(super) ordinary_limit: usize,
    pub(super) hovered_file: Option<&'a FileId>,
    arrow_length: f32,
}

impl<'a> EdgeFrame<'a> {
    pub(crate) fn new(camera: &'a Camera, viewport: CanvasRect, ordinary_limit: usize) -> Self {
        Self {
            camera,
            viewport,
            ordinary_limit,
            hovered_file: None,
            arrow_length: arrow_length(camera.zoom()),
        }
    }

    pub(super) const fn with_hovered_file(mut self, file: Option<&'a FileId>) -> Self {
        self.hovered_file = file;
        self
    }
}

const BACK_HANDLE: f32 = 480.0;
const MAX_STROKE: f32 = 5.0;
const ARROW_LENGTH: f32 = 8.0;
// Минимальная длина читаемой стрелки.
const MIN_ARROW_LENGTH: f32 = 5.0;
const MAX_MITER: f32 = 4.0;
pub(super) const EDGE_SCREEN_MARGIN: f32 = ARROW_LENGTH + MAX_MITER * MAX_STROKE * 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum EdgeCoverage {
    Sampled([f32; 5]),
    SelectedFile,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RouteInk {
    pub(super) coverage: EdgeCoverage,
    pub(super) width: f32,
}

impl RouteInk {
    pub(super) fn for_count(coverage: EdgeCoverage, count: usize) -> Self {
        Self {
            coverage,
            width: stroke_width(count),
        }
    }
}

/// Координаты кривой и экранная ширина её штриха.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EdgePathGeometry {
    curve: EdgeCurve,
    width: f32,
    arrow_length: f32,
    coverage: EdgeCoverage,
}

impl EdgePathGeometry {
    pub(super) const fn route_ink(self) -> RouteInk {
        RouteInk {
            coverage: self.coverage,
            width: self.width,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(endpoints: [CanvasPoint; 2], zoom: f32, coverage: [f32; 5]) -> Self {
        Self {
            curve: EdgeCurve::new(endpoints, zoom),
            width: stroke_width(1),
            arrow_length: arrow_length(zoom),
            coverage: EdgeCoverage::Sampled(coverage),
        }
    }

    pub(crate) const fn endpoints(&self) -> [CanvasPoint; 2] {
        self.curve.endpoints()
    }

    pub(crate) const fn width(&self) -> f32 {
        self.width
    }

    pub(crate) const fn controls(&self) -> [CanvasPoint; 2] {
        self.curve.controls
    }

    pub(crate) const fn coverage(&self) -> [f32; 5] {
        match self.coverage {
            EdgeCoverage::Sampled(samples) => samples,
            EdgeCoverage::SelectedFile => [1.0; 5],
        }
    }

    pub(crate) const fn is_file_focused(&self) -> bool {
        matches!(self.coverage, EdgeCoverage::SelectedFile)
    }

    pub(crate) fn arrow_wings(&self) -> Option<[CanvasPoint; 2]> {
        let [start, end] = self.endpoints();
        // render.md §3: острие dependency находится у импортёра, ось выходит по +x.
        (start != end
            && self.arrow_length >= MIN_ARROW_LENGTH
            && self.coverage()[0] >= crowd::MIN_COVERAGE)
            .then(|| {
                let x = start.x() + self.arrow_length;
                let half = self.arrow_length * 0.5;
                [
                    CanvasPoint::new(x, start.y() - half),
                    CanvasPoint::new(x, start.y() + half),
                ]
            })
    }

    fn intersects(&self, viewport: CanvasRect) -> bool {
        let [start, _] = self.endpoints();
        let half_width = self.width * 0.5;
        if padded(self.curve.hull(), half_width).intersects(viewport) {
            return true;
        }
        self.arrow_wings().is_some_and(|[left, right]| {
            let bounds = CanvasRect::between(left, right).union(CanvasRect::between(start, start));
            // Стандартный miter GPUI выступает не более чем на четыре полуширины.
            padded(bounds, MAX_MITER * half_width).intersects(viewport)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct EdgeCurve {
    endpoints: [CanvasPoint; 2],
    controls: [CanvasPoint; 2],
}

impl EdgeCurve {
    fn new(endpoints: [CanvasPoint; 2], zoom: f32) -> Self {
        Self {
            endpoints,
            controls: controls(endpoints, 0.0, BACK_HANDLE * zoom),
        }
    }

    fn to_screen(self, camera: &Camera) -> Self {
        let zoom = camera.zoom();
        let offset = camera.offset();
        let point = |p: CanvasPoint| {
            CanvasPoint::new(
                p.x().mul_add(zoom, offset.x()),
                p.y().mul_add(zoom, offset.y()),
            )
        };
        Self {
            endpoints: self.endpoints.map(point),
            controls: self.controls.map(point),
        }
    }

    const fn endpoints(&self) -> [CanvasPoint; 2] {
        self.endpoints
    }

    fn samples(&self) -> [CanvasPoint; 5] {
        let [start, end] = self.endpoints;
        let [first, last] = self.controls;
        let between = |t: f32| {
            let u = 1.0 - t;
            let [wa, wb, wc, wd] = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let coordinate = |a, b, c, d| {
                let head = wb.mul_add(b, wa * a);
                wd.mul_add(d, wc.mul_add(c, head))
            };
            CanvasPoint::new(
                coordinate(start.x(), first.x(), last.x(), end.x()),
                coordinate(start.y(), first.y(), last.y(), end.y()),
            )
        };
        [start, between(0.25), between(0.5), between(0.75), end]
    }

    fn hull(&self) -> CanvasRect {
        let [start, end] = self.endpoints;
        let [first, last] = self.controls;
        CanvasRect::between(start, end).union(CanvasRect::between(first, last))
    }
}

fn stroke_width(count: usize) -> f32 {
    f32::from(u8::try_from(count).unwrap_or(25))
        .sqrt()
        .clamp(1.0, MAX_STROKE)
}

fn arrow_length(zoom: f32) -> f32 {
    // render.md §3: слабая степенная зависимость от проекции единицы раскладки.
    ARROW_LENGTH * zoom.min(1.0).powf(0.1)
}

fn controls([start, end]: [CanvasPoint; 2], bend: f32, back_cap: f32) -> [CanvasPoint; 2] {
    let dx = end.x() - start.x();
    let handle = if dx >= 0.0 {
        dx * 0.5
    } else {
        (-dx * 0.5).min(back_cap)
    };
    [
        CanvasPoint::new(start.x() + (handle + bend).max(0.0), start.y()),
        CanvasPoint::new(end.x() - (handle - bend).max(0.0), end.y()),
    ]
}

pub(super) fn padded(bounds: CanvasRect, amount: f32) -> CanvasRect {
    CanvasRect::new(
        CanvasPoint::new(bounds.origin().x() - amount, bounds.origin().y() - amount),
        amount.mul_add(2.0, bounds.width()),
        amount.mul_add(2.0, bounds.height()),
    )
}

#[cfg(test)]
pub(super) mod tests {
    mod fairness;

    use codeview_graph::{FolderId, NodeId};
    use codeview_model::{FileId, SymbolId};

    use super::{
        BACK_HANDLE, Camera, CanvasPoint, CanvasRect, EdgeCurve, EdgeFrame, EdgeGeometry, controls,
        stroke_width,
    };
    use crate::canvas::{CanvasDelta, Selection, index::IndexedEdges, test_root};

    fn backwards_edge(start: CanvasPoint, end: CanvasPoint, count: usize) -> EdgeGeometry {
        let root = test_root();
        EdgeGeometry {
            source: NodeId::Folder(FolderId::new(root, "source".parse().expect("папка source"))),
            target: NodeId::Folder(FolderId::new(root, "target".parse().expect("папка target"))),
            world: EdgeCurve::new([start, end], 1.0),
            cards: [start, end].map(|point| CanvasRect::between(point, point)),
            count,
            pair_count: count,
            source_row: None,
            target_row: None,
            width: stroke_width(count),
            crowd: [0; 5],
        }
    }

    pub(in crate::canvas) fn focused_long_edge() -> crate::RenderEdge {
        focused_long_edge_with_display(&crate::DisplayFilters::default())
    }

    pub(in crate::canvas) fn focused_long_edge_with_display(
        display: &crate::DisplayFilters,
    ) -> crate::RenderEdge {
        let mut edge = backwards_edge(
            CanvasPoint::new(0.0, 20.0),
            CanvasPoint::new(7000.0, 20.0),
            1,
        );
        edge.target = NodeId::File(FileId::new(
            test_root(),
            "target.rs".parse().expect("путь выбранного файла"),
        ));
        let mut selection = Selection::default();
        selection.replace_node(edge.target.clone());
        let mut camera = Camera::default();
        assert!(camera.zoom_by(0.1));
        let viewport = CanvasRect::new(CanvasPoint::default(), 720.0, 40.0);
        let edges = IndexedEdges::new(vec![edge]);
        let routes = edges.routes(&selection, display);
        let frame = EdgeFrame::new(&camera, viewport, display.ordinary_edge_limit());
        edges
            .render_routes(&frame, &routes)
            .0
            .into_iter()
            .next()
            .expect("выбранная длинная связь")
    }

    mod bundles;

    #[test]
    fn backwards_curve_entering_viewport_beyond_both_endpoints_is_kept() {
        let edge = backwards_edge(
            CanvasPoint::new(-20.0, 50.0),
            CanvasPoint::new(-420.0, 50.0),
            1,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert_eq!(
            IndexedEdges::new(vec![edge])
                .visible(
                    &EdgeFrame::new(&Camera::default(), viewport, 1),
                    &Selection::default(),
                )
                .len(),
            1
        );
    }

    #[test]
    fn far_bundles_fill_budget_after_merging_different_cards_and_rows()
    -> Result<(), Box<dyn std::error::Error>> {
        let hovered = FileId::new(test_root(), "hover.rs".parse()?);
        let mut routes = Vec::new();
        for (row, (y, count)) in [(10., 2), (11., 3), (12., 1), (200., 4)]
            .into_iter()
            .enumerate()
        {
            let mut route =
                backwards_edge(CanvasPoint::new(0., y), CanvasPoint::new(1000., y), count);
            route.source_row = Some(row);
            route.pair_count = 12;
            if row == 2 {
                route.source = NodeId::File(hovered.clone());
            }
            routes.push(route);
        }
        let edges = IndexedEdges::new(routes);
        let mut camera = Camera::default();
        assert!(camera.zoom_by(0.04));
        let viewport = CanvasRect::new(CanvasPoint::default(), 100., 100.);
        let ordinary = Selection::default();
        let frame = EdgeFrame::new(&camera, viewport, 2).with_hovered_file(Some(&hovered));
        let visible = edges.visible(&frame, &ordinary);
        let [first, second] = visible.as_slice() else {
            return Err("нужны два маршрута".into());
        };
        assert_eq!(
            (first.source_row(), first.count(), second.count()),
            (Some(2), 6, 4)
        );
        assert!((first.geometry.width() - 6_f32.sqrt()).abs() < 0.001);
        Ok(())
    }

    #[test]
    fn overview_budget_prefers_strong_visible_pairs_without_reordering_draws() {
        let route = |y, pair_count, count| {
            let mut edge = backwards_edge(
                CanvasPoint::new(-200.0, y),
                CanvasPoint::new(200.0, y),
                count,
            );
            edge.pair_count = pair_count;
            edge
        };
        let edges = IndexedEdges::new(vec![
            route(10.0, 5, 2),
            route(20.0, 4, 4),
            route(30.0, 5, 2),
            route(40.0, 5, 4),
            route(-8.0, 10, 10),
        ]);
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        let visible = edges.visible(
            &EdgeFrame::new(&Camera::default(), viewport, 2),
            &Selection::default(),
        );

        assert_eq!(
            visible
                .iter()
                .map(crate::RenderEdge::start)
                .collect::<Vec<_>>(),
            [
                CanvasPoint::new(-200.0, 10.0),
                CanvasPoint::new(-200.0, 40.0)
            ]
        );
    }

    #[test]
    fn outgoing_route_projects_against_current_camera_after_leaving_target_set() {
        let edge = backwards_edge(
            CanvasPoint::new(-20.0, 40.0),
            CanvasPoint::new(120.0, 40.0),
            1,
        );
        let edges = IndexedEdges::new(vec![edge]);
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);
        let mut camera = Camera::default();
        let first = edges.visible(&EdgeFrame::new(&camera, viewport, 1), &Selection::default());
        let [route] = first.as_slice() else {
            panic!("один маршрут до смещения")
        };

        assert!(camera.pan_by(CanvasDelta::new(15.0, 20.0)));
        let moved = EdgeFrame::new(&camera, viewport, 0);
        assert_eq!(edges.visible(&moved, &Selection::default()), []);
        let (_, outgoing) = edges
            .paint_route((route.route, route.geometry.route_ink()), &moved)
            .expect("уходящий маршрут всё ещё пересекает viewport");
        assert_eq!(
            outgoing.endpoints(),
            [CanvasPoint::new(-5.0, 60.0), CanvasPoint::new(135.0, 60.0)]
        );
    }

    #[test]
    fn budget_prefers_partially_visible_cards_to_stronger_crossing_routes() {
        let through = backwards_edge(
            CanvasPoint::new(-200.0, 20.0),
            CanvasPoint::new(200.0, 20.0),
            12,
        );
        let mut one_card = backwards_edge(
            CanvasPoint::new(-200.0, 40.0),
            CanvasPoint::new(80.0, 40.0),
            6,
        );
        one_card.cards[1] = CanvasRect::new(CanvasPoint::new(80.0, 30.0), 50.0, 20.0);
        let mut two_cards = backwards_edge(
            CanvasPoint::new(130.0, 65.0),
            CanvasPoint::new(-20.0, 65.0),
            1,
        );
        two_cards.cards = [
            CanvasRect::new(CanvasPoint::new(80.0, 55.0), 50.0, 20.0),
            CanvasRect::new(CanvasPoint::new(-20.0, 55.0), 50.0, 20.0),
        ];
        let edges = IndexedEdges::new(vec![through, one_card, two_cards]);
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);
        let camera = Camera::default();
        let selection = Selection::default();

        for (limit, expected) in [(1, &[1][..]), (2, &[6, 1][..]), (3, &[12, 6, 1][..])] {
            let visible = edges.visible(&EdgeFrame::new(&camera, viewport, limit), &selection);
            assert_eq!(
                visible
                    .iter()
                    .map(crate::RenderEdge::count)
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn indexed_bounds_include_the_lane_shift_beyond_an_unrouted_handle() {
        let start = CanvasPoint::new(-150.0, 40.0);
        let end = CanvasPoint::new(-350.0, 60.0);
        let mut edge = backwards_edge(start, end, 1);
        edge.world.controls = controls([start, end], 64.0, BACK_HANDLE);
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert_eq!(
            IndexedEdges::new(vec![edge])
                .visible(
                    &EdgeFrame::new(&Camera::default(), viewport, usize::MAX),
                    &Selection::default(),
                )
                .len(),
            1
        );
    }

    #[test]
    fn backwards_curve_handle_cap_scales_with_the_camera() {
        let edge = backwards_edge(
            CanvasPoint::new(0.0, 100.0),
            CanvasPoint::new(-2000.0, 100.0),
            1,
        );
        let mut camera = Camera::default();
        assert!(camera.zoom_by(0.5));

        let visible = edge
            .visible(
                &camera,
                CanvasRect::new(CanvasPoint::default(), 300.0, 100.0),
            )
            .expect("обратная кривая попадает во viewport");
        let [first, last] = visible.geometry.controls();

        assert!((first.x() - 240.0).abs() < 0.001);
        assert!((last.x() + 1240.0).abs() < 0.001);
    }

    #[test]
    fn arrowhead_shrinks_then_disappears_while_the_dependency_remains_visible() {
        let edge = backwards_edge(
            CanvasPoint::new(0.0, 20.0),
            CanvasPoint::new(120.0, 80.0),
            1,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 160.0, 100.0);
        let visible = |zoom| {
            let mut camera = Camera::default();
            assert!(camera.zoom_by(zoom));
            edge.visible(&camera, viewport)
                .expect("ребро остаётся во viewport")
        };
        let arrow_length = |edge: crate::RenderEdge| {
            let [wing, _] = edge.geometry.arrow_wings().expect("наконечник читаем");
            wing.x() - edge.start().x()
        };

        assert!(arrow_length(visible(0.5)) < arrow_length(visible(1.0)));
        assert!(visible(0.005).geometry.arrow_wings().is_none());
    }

    #[test]
    fn overview_thins_dense_dependencies_without_dropping_an_isolated_neighbor() {
        let (edges, camera, viewport, sources) = dense_overview();
        let selection = Selection::default();
        let visible = |camera: &Camera| {
            edges
                .visible(&EdgeFrame::new(camera, viewport, usize::MAX), &selection)
                .into_iter()
                .map(|edge| edge.source().clone())
                .collect::<Vec<_>>()
        };
        let overview = visible(&camera);
        assert_eq!(
            overview,
            [sources[0].clone(), sources[1].clone(), sources[9].clone()]
        );

        let mut moved = camera;
        assert!(moved.pan_by(CanvasDelta::new(4.0, 5.0)));
        assert_eq!(visible(&moved), overview);
        assert!(moved.zoom_by(2000.0));
        assert!(visible(&moved).contains(&sources[8]));
        assert!(moved.zoom_by(0.0005));
        assert_eq!(visible(&moved), overview);
    }

    #[test]
    fn hover_restores_crowd_hidden_incident_routes_within_the_ordinary_budget() {
        let hovered = FileId::new(test_root(), "hovered.rs".parse().expect("путь файла"));
        let route = |count: u16| {
            // Соседние маршруты конкурируют за квоту плотности, но не за одну геометрическую группу.
            let y = f32::from(count) * 600.0;
            backwards_edge(
                CanvasPoint::new(0.0, y),
                CanvasPoint::new(1000.0, y),
                usize::from(count),
            )
        };
        let mut incoming = route(2);
        incoming.target = NodeId::File(hovered.clone());
        let mut outgoing = route(1);
        outgoing.source = NodeId::File(hovered.clone());
        let selected_source = NodeId::File(FileId::new(
            hovered.root(),
            "selected.rs".parse().expect("путь выбранного файла"),
        ));
        let mut strongest = route(4);
        strongest.source = selected_source.clone();
        let edges = IndexedEdges::new(vec![strongest, route(3), incoming, outgoing]);
        let mut camera = Camera::default();
        assert!(camera.zoom_by(0.002));
        let viewport = CanvasRect::new(CanvasPoint::new(-1.0, -1.0), 10.0, 10.0);
        let frame = EdgeFrame::new(&camera, viewport, 1);
        let mut selection = Selection::default();

        let baseline = edges.visible(&EdgeFrame::new(&camera, viewport, 4), &selection);
        assert_eq!(
            baseline
                .iter()
                .map(crate::RenderEdge::count)
                .collect::<Vec<_>>(),
            [4, 3]
        );
        let hover_frame = EdgeFrame::new(&camera, viewport, 1).with_hovered_file(Some(&hovered));
        let visible = edges.visible(&hover_frame, &selection);
        let [edge] = visible.as_slice() else {
            panic!("наведение не должно превышать лимит");
        };
        assert_eq!(edge.target(), &NodeId::File(hovered.clone()));
        assert_eq!(edge.geometry.coverage(), [1.0; 5]);
        assert!(!edge.geometry.is_file_focused());
        let hidden = EdgeFrame::new(&camera, viewport, 0).with_hovered_file(Some(&hovered));
        assert_eq!(edges.visible(&hidden, &selection), []);

        selection.replace_node(selected_source);
        let selected = edges.visible(&hover_frame, &selection);
        let [edge] = selected.as_slice() else {
            panic!("выбор файла скрывает остальные связи");
        };
        assert_eq!(edge.count(), 4);
        assert!(edge.geometry.is_file_focused());
        selection.clear();
        assert_eq!(edges.visible(&frame, &selection).first(), baseline.first());
    }

    #[test]
    fn selecting_an_endpoint_restores_its_thinned_dependency() {
        let (edges, camera, viewport, sources) = dense_overview();
        let mut selection = Selection::default();
        assert!(
            !edges
                .visible(&EdgeFrame::new(&camera, viewport, usize::MAX), &selection,)
                .iter()
                .any(|edge| edge.source() == &sources[8])
        );
        selection.replace_node(sources[8].clone());
        let selected = edges
            .visible(&EdgeFrame::new(&camera, viewport, usize::MAX), &selection)
            .into_iter()
            .find(|edge| edge.source() == &sources[8])
            .expect("выделенная зависимость не прореживается");
        assert_eq!(selected.geometry.coverage(), [1.0; 5]);
    }

    #[test]
    fn file_focus_restores_a_thinned_incoming_dependency_and_hides_other_routes() {
        let file = FileId::new(
            test_root(),
            "target.rs".parse().expect("путь выбранного файла"),
        );
        let target = NodeId::File(file.clone());
        let (edges, camera, viewport, sources) = dense_overview_with_target(target.clone());
        let mut selection = Selection::default();
        let overview = edges.visible(&EdgeFrame::new(&camera, viewport, usize::MAX), &selection);
        assert!(!overview.iter().any(|edge| edge.target() == &target));

        selection.replace_symbol(SymbolId::new(file, vec!["run".into()]).expect("символ"));
        assert_eq!(
            edges.visible(&EdgeFrame::new(&camera, viewport, usize::MAX), &selection,),
            overview
        );

        selection.replace_node(target.clone());
        selection.toggle_node(sources[9].clone());
        let focused = edges.visible(&EdgeFrame::new(&camera, viewport, 0), &selection);
        let [edge] = focused.as_slice() else {
            panic!("должна остаться ровно одна входящая связь: {focused:?}");
        };
        assert_eq!((edge.source(), edge.target()), (&sources[8], &target));
        assert_eq!(edge.geometry.coverage(), [1.0; 5]);

        selection.clear();
        assert_eq!(
            edges.visible(&EdgeFrame::new(&camera, viewport, usize::MAX), &selection,),
            overview
        );
    }

    fn dense_overview() -> (IndexedEdges, Camera, CanvasRect, [NodeId; 10]) {
        let root = test_root();
        dense_overview_with_target(NodeId::Folder(FolderId::new(
            root,
            "target".parse().expect("папка target"),
        )))
    }

    fn dense_overview_with_target(
        target: NodeId,
    ) -> (IndexedEdges, Camera, CanvasRect, [NodeId; 10]) {
        let edge = |source: &str, y| {
            let mut edge = backwards_edge(CanvasPoint::new(0.0, y), CanvasPoint::new(1000.0, y), 1);
            edge.source = NodeId::Folder(FolderId::new(
                test_root(),
                source.parse().expect("имя папки"),
            ));
            edge
        };
        let dense = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        let mut edges: Vec<_> = (10_u16..)
            .zip(dense)
            .map(|(y, name)| {
                let mut route = edge(name, f32::from(y) * 8.0);
                let control = &mut route.world.controls[0];
                control.x = (f32::from(y) - 10.0).mul_add(600.0, control.x);
                route
            })
            .chain([edge("isolated", 30_000.0)])
            .collect();
        edges.get_mut(8).expect("девятая плотная связь").target = target;
        let sources = edges
            .iter()
            .map(|edge| edge.source.clone())
            .collect::<Vec<_>>()
            .try_into()
            .expect("десять связей в сцене");
        let mut camera = Camera::default();
        assert!(camera.zoom_by(0.002));
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 640.0);
        (IndexedEdges::new(edges), camera, viewport, sources)
    }

    #[test]
    fn backwards_edge_visibility_includes_arrow_wing_outside_endpoint_bounds() {
        let edge = backwards_edge(
            CanvasPoint::new(80.0, -2.0),
            CanvasPoint::new(20.0, -40.0),
            1,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert_eq!(
            IndexedEdges::new(vec![edge])
                .visible(
                    &EdgeFrame::new(&Camera::default(), viewport, usize::MAX),
                    &Selection::default(),
                )
                .len(),
            1
        );
    }

    #[test]
    fn backwards_edge_visibility_includes_stroke_outside_endpoint_bounds() {
        let edge = backwards_edge(
            CanvasPoint::new(140.0, -1.0),
            CanvasPoint::new(-20.0, -1.0),
            25,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert!(edge.visible(&Camera::default(), viewport).is_some());
    }

    #[test]
    fn backwards_diagonal_edge_crossing_viewport_preserves_endpoint_order() {
        let start = CanvasPoint::new(140.0, 10.0);
        let end = CanvasPoint::new(-20.0, 90.0);
        let edge = backwards_edge(start, end, 3);
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        let visible = edge
            .visible(&Camera::default(), viewport)
            .expect("связь пересекает viewport");

        assert_eq!((visible.start(), visible.end()), (start, end));
        assert_eq!(
            (visible.source(), visible.target()),
            (&edge.source, &edge.target)
        );
    }

    #[test]
    fn backwards_edge_clear_of_viewport_is_culled() {
        let edge = backwards_edge(
            CanvasPoint::new(140.0, -60.0),
            CanvasPoint::new(-20.0, -30.0),
            25,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert!(edge.visible(&Camera::default(), viewport).is_none());
    }
}
