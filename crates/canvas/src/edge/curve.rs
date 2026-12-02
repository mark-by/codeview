use std::ops::Range;

use gpui_kit::{PathBuilder, Pixels, Point, px};

use crate::{CanvasPoint, CanvasRect, edge_geometry::EdgePathGeometry};

#[derive(Clone, Copy)]
pub(super) struct Cubic([CanvasPoint; 4]);

impl Cubic {
    pub(super) const fn from_geometry(geometry: &EdgePathGeometry) -> Self {
        let [start, end] = geometry.endpoints();
        let [first, last] = geometry.controls();
        Self([start, first, last, end])
    }

    pub(super) const fn reversed(self) -> Self {
        let Self([a, b, c, d]) = self;
        Self([d, c, b, a])
    }

    pub(super) fn portion(self, span: Range<f32>) -> Self {
        let (prefix, _) = self.split(span.end);
        prefix.split(span.start / span.end).1
    }

    fn split(self, t: f32) -> (Self, Self) {
        let Self([start, first, last, end]) = self;
        let ab = interpolate(start, first, t);
        let bc = interpolate(first, last, t);
        let cd = interpolate(last, end, t);
        let ab_bc = interpolate(ab, bc, t);
        let bc_cd = interpolate(bc, cd, t);
        let joint = interpolate(ab_bc, bc_cd, t);
        (
            Self([start, ab, ab_bc, joint]),
            Self([joint, bc_cd, cd, end]),
        )
    }

    pub(super) fn intersects(self, viewport: CanvasRect) -> bool {
        let Self([a, b, c, d]) = self;
        CanvasRect::between(a, b)
            .union(CanvasRect::between(c, d))
            .intersects(viewport)
    }

    pub(super) fn stroke(self, builder: &mut PathBuilder) {
        let Self([start, first, last, end]) = self;
        builder.move_to(to_gpui(start));
        builder.cubic_bezier_to(to_gpui(end), to_gpui(first), to_gpui(last));
    }
}

fn interpolate(a: CanvasPoint, b: CanvasPoint, t: f32) -> CanvasPoint {
    CanvasPoint::new(
        (b.x() - a.x()).mul_add(t, a.x()),
        (b.y() - a.y()).mul_add(t, a.y()),
    )
}

pub(super) const fn to_gpui(point: CanvasPoint) -> Point<Pixels> {
    gpui_kit::point(px(point.x()), px(point.y()))
}
