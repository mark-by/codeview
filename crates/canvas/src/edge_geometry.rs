use codeview_graph::{NodeId, Projection};
use codeview_layout::LayoutSnapshot;

use crate::{Camera, CanvasPoint, CanvasRect, RenderEdge};

mod lanes;

/// Мировая геометрия связей, общая для всех положений камеры одной раскладки.
#[derive(Debug)]
pub(crate) struct EdgeGeometry {
    source: NodeId,
    target: NodeId,
    world: EdgePathGeometry,
    count: usize,
}

impl EdgeGeometry {
    pub(crate) fn build(projection: &Projection, layout: &LayoutSnapshot) -> Vec<Self> {
        let mut edges: Vec<_> = projection
            .edges()
            .filter_map(|edge| {
                let source = CanvasRect::from_world(layout.rect(edge.source())?);
                let target = CanvasRect::from_world(layout.rect(edge.target())?);
                let endpoints = [
                    CanvasPoint::new(source.right(), source.center().y()),
                    CanvasPoint::new(target.origin().x(), target.center().y()),
                ];
                let count = edge.source_edge_ids().len();
                Some(Self {
                    world: EdgePathGeometry::new(endpoints, count, 1.0),
                    source: edge.source().clone(),
                    target: edge.target().clone(),
                    count,
                })
            })
            .collect();
        let bends = lanes::offsets(edges.iter().map(|edge| edge.world.endpoints()));
        for (edge, bend) in edges.iter_mut().zip(bends) {
            edge.world.controls = controls(edge.world.endpoints(), bend, BACK_HANDLE);
        }
        edges
    }

    pub(crate) fn bounds(&self) -> CanvasRect {
        self.world.hull()
    }

    pub(crate) fn visible(&self, camera: &Camera, viewport: CanvasRect) -> Option<RenderEdge> {
        let geometry = self.world.to_screen(camera);
        geometry.intersects(viewport).then(|| RenderEdge {
            source: self.source.clone(),
            target: self.target.clone(),
            world_endpoints: self.world.endpoints(),
            geometry,
            count: self.count,
        })
    }
}

const BACK_HANDLE: f32 = 480.0;
const MAX_STROKE: f32 = 5.0;
const ARROW_LENGTH: f32 = 8.0;
const MAX_MITER: f32 = 4.0;
pub(crate) const EDGE_SCREEN_MARGIN: f32 = ARROW_LENGTH + MAX_MITER * MAX_STROKE * 0.5;

/// Координаты кривой и экранная ширина её штриха.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EdgePathGeometry {
    endpoints: [CanvasPoint; 2],
    controls: [CanvasPoint; 2],
    width: f32,
}

impl EdgePathGeometry {
    pub(crate) fn new(endpoints: [CanvasPoint; 2], count: usize, zoom: f32) -> Self {
        let count = u8::try_from(count).unwrap_or(25);
        Self {
            endpoints,
            controls: controls(endpoints, 0.0, BACK_HANDLE * zoom),
            width: f32::from(count).sqrt().clamp(1.0, MAX_STROKE),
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
            width: self.width,
        }
    }

    pub(crate) const fn endpoints(&self) -> [CanvasPoint; 2] {
        self.endpoints
    }

    pub(crate) const fn width(&self) -> f32 {
        self.width
    }

    pub(crate) const fn controls(&self) -> [CanvasPoint; 2] {
        self.controls
    }

    pub(crate) fn arrow_wings(&self) -> Option<[CanvasPoint; 2]> {
        let [start, end] = self.endpoints;
        // render.md §3: острие dependency находится у импортёра, ось выходит по +x.
        (start != end).then(|| {
            [
                CanvasPoint::new(start.x() + ARROW_LENGTH, start.y() - 4.0),
                CanvasPoint::new(start.x() + ARROW_LENGTH, start.y() + 4.0),
            ]
        })
    }

    fn hull(&self) -> CanvasRect {
        let [start, end] = self.endpoints;
        let [first, last] = self.controls;
        CanvasRect::between(start, end).union(CanvasRect::between(first, last))
    }

    fn intersects(&self, viewport: CanvasRect) -> bool {
        let [start, _] = self.endpoints;
        let half_width = self.width * 0.5;
        if padded(self.hull(), half_width).intersects(viewport) {
            return true;
        }
        self.arrow_wings().is_some_and(|[left, right]| {
            let bounds = CanvasRect::between(left, right).union(CanvasRect::between(start, start));
            // Стандартный miter GPUI выступает не более чем на четыре полуширины.
            padded(bounds, MAX_MITER * half_width).intersects(viewport)
        })
    }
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

pub(crate) fn padded(bounds: CanvasRect, amount: f32) -> CanvasRect {
    CanvasRect::new(
        CanvasPoint::new(bounds.origin().x() - amount, bounds.origin().y() - amount),
        bounds.width() + 2.0 * amount,
        bounds.height() + 2.0 * amount,
    )
}

#[cfg(test)]
mod tests {
    use codeview_graph::{FolderId, NodeId};
    use codeview_model::RootId;

    use super::{
        BACK_HANDLE, Camera, CanvasPoint, CanvasRect, EdgeGeometry, EdgePathGeometry, controls,
    };
    use crate::index::IndexedEdges;

    fn backwards_edge(start: CanvasPoint, end: CanvasPoint, count: usize) -> EdgeGeometry {
        let root = RootId::from_uuid(Default::default());
        EdgeGeometry {
            source: NodeId::Folder(FolderId::new(root, "source".parse().expect("папка source"))),
            target: NodeId::Folder(FolderId::new(root, "target".parse().expect("папка target"))),
            world: EdgePathGeometry::new([start, end], count, 1.0),
            count,
        }
    }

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
                .visible(&Camera::default(), viewport)
                .len(),
            1
        );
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
                .visible(&Camera::default(), viewport)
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
    fn backwards_edge_visibility_includes_arrow_wing_outside_endpoint_bounds() {
        let edge = backwards_edge(
            CanvasPoint::new(80.0, -2.0),
            CanvasPoint::new(20.0, -40.0),
            1,
        );
        let viewport = CanvasRect::new(CanvasPoint::default(), 100.0, 100.0);

        assert_eq!(
            IndexedEdges::new(vec![edge])
                .visible(&Camera::default(), viewport)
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
