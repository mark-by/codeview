mod curve;
mod fade;

use std::sync::Arc;

use gpui_kit::*;

use crate::{
    CanvasPoint, CanvasRect, RenderEdge, RenderSnapshot, edge_geometry::padded,
    palette::dependency_edge,
};

use self::{
    curve::{Cubic, to_gpui},
    fade::MiddleFade,
};

pub(crate) struct EdgeLayer {
    snapshot: Arc<RenderSnapshot>,
}

impl EdgeLayer {
    pub(crate) fn new(snapshot: Arc<RenderSnapshot>) -> Self {
        Self { snapshot }
    }
}

impl Element for EdgeLayer {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(Path, f32)>;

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
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        let mut paths = Vec::new();
        for edge in self.snapshot.edges() {
            EdgeInk::new(edge, bounds).append(&mut paths);
        }
        paths
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        paths: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let color = dependency_edge().opacity(0.75);
        for (path, kept) in paths.drain(..) {
            window.paint_path(path, color.opacity(kept));
        }
    }
}

struct EdgeInk<'a> {
    edge: &'a RenderEdge,
    bounds: Bounds<Pixels>,
}

impl<'a> EdgeInk<'a> {
    const fn new(edge: &'a RenderEdge, bounds: Bounds<Pixels>) -> Self {
        Self { edge, bounds }
    }

    fn append(&self, paths: &mut Vec<(Path, f32)>) {
        let geometry = &self.edge.geometry;
        let curve = Cubic::from_geometry(geometry);
        let mut solid = self.stroke();
        match MiddleFade::for_layout_endpoints(self.edge.world_endpoints) {
            Some(fade) => paths.extend(self.faded(curve, fade)),
            None => curve.stroke(&mut solid),
        }
        if let Some([left, right]) = geometry.arrow_wings() {
            let [start, _] = geometry.endpoints();
            solid.move_to(to_gpui(left));
            solid.line_to(to_gpui(start));
            solid.line_to(to_gpui(right));
        }
        paths.extend(self.finish(solid, 1.0));
    }

    fn faded(&self, curve: Cubic, fade: MiddleFade) -> impl Iterator<Item = (Path, f32)> + '_ {
        // Запас покрывает половину ширины штриха и сглаживание GPUI.
        let pad = self.edge.geometry.width() * 0.5 + 1.0;
        let viewport = padded(
            CanvasRect::new(
                CanvasPoint::default(),
                f32::from(self.bounds.size.width),
                f32::from(self.bounds.size.height),
            ),
            pad,
        );
        [curve, curve.reversed()].into_iter().flat_map(move |side| {
            fade.spans().filter_map(move |(span, kept)| {
                let part = side.portion(span);
                if !part.intersects(viewport) {
                    return None;
                }
                let mut builder = self.stroke();
                part.stroke(&mut builder);
                self.finish(builder, kept)
            })
        })
    }

    fn stroke(&self) -> PathBuilder {
        PathBuilder::stroke(px(self.edge.geometry.width()))
    }

    fn finish(&self, mut builder: PathBuilder, kept: f32) -> Option<(Path, f32)> {
        builder.translate(self.bounds.origin);
        match builder.build() {
            Ok(path) => Some((path, kept)),
            Err(error) => {
                tracing::warn!(%error, "не удалось построить геометрию связи");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use codeview_graph::{FolderId, NodeId};
    use gpui_kit::{Bounds, ContentMask, PaintedPath, Path, black, point, px, size};

    use super::{CanvasPoint, EdgeInk};
    use crate::{RenderEdge, edge_geometry::EdgePathGeometry};

    fn edge(world_endpoints: [CanvasPoint; 2], zoom: f32) -> RenderEdge {
        let endpoints = world_endpoints.map(|p| CanvasPoint::new(p.x() * zoom, p.y() * zoom));
        RenderEdge {
            source: NodeId::Folder(FolderId::new(
                codeview_model::RootId::from_uuid(Default::default()),
                "source".parse().expect("папка source"),
            )),
            target: NodeId::Folder(FolderId::new(
                codeview_model::RootId::from_uuid(Default::default()),
                "target".parse().expect("папка target"),
            )),
            geometry: EdgePathGeometry::new(endpoints, 1, zoom),
            world_endpoints,
            count: 1,
        }
    }

    #[test]
    fn long_dependency_keeps_both_ends_but_does_not_paint_the_middle() {
        let edge = edge(
            [CanvasPoint::new(0.0, 20.0), CanvasPoint::new(7000.0, 20.0)],
            0.1,
        );
        let mut paints = Vec::new();
        let mask = ContentMask {
            bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(720.0), px(40.0))),
        };
        let paths = paths(
            &edge,
            Bounds::new(point(px(10.0), px(0.0)), mask.bounds.size),
        );
        for (path, kept) in paths {
            PaintedPath::new(path, 1.0, mask, black().opacity(kept).into()).append_to(
                &mut paints,
                &mut Vec::new(),
                &mut Vec::new(),
            );
        }
        let alpha_is = |x, alpha: f32| {
            paints.iter().any(|paint| {
                paint.bounds.left().0 <= x
                    && x <= paint.bounds.right().0
                    && paint
                        .color
                        .as_solid()
                        .is_some_and(|ink| (ink.a - alpha).abs() < 0.001)
            })
        };
        assert!(alpha_is(15.0, 1.0) && alpha_is(705.0, 1.0));
        // При t≈0,024 ожидается примерно 56% базового покрытия.
        assert!(alpha_is(34.6, 0.562_355_34), "{paints:?}");
        assert!(
            !paints
                .iter()
                .any(|paint| paint.bounds.left().0 <= 360.0 && 360.0 <= paint.bounds.right().0),
            "длинное ребро не должно закрывать середину"
        );
    }

    fn paths(edge: &RenderEdge, bounds: Bounds<gpui_kit::Pixels>) -> Vec<(Path, f32)> {
        let mut paths = Vec::new();
        EdgeInk::new(edge, bounds).append(&mut paths);
        paths
    }

    #[test]
    fn diagonal_dependencies_paint_the_arrow_at_the_importer_in_both_directions() {
        for (start_x, end_x, wing_x) in [(20.0, 140.0, 28.0), (140.0, 20.0, 148.0)] {
            let edge = edge(
                [
                    CanvasPoint::new(start_x, 20.0),
                    CanvasPoint::new(end_x, 140.0),
                ],
                1.0,
            );
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(160.0), px(160.0)));
            let mut curves = Vec::new();
            for (path, kept) in paths(&edge, bounds) {
                PaintedPath::new(
                    path,
                    1.0,
                    ContentMask { bounds },
                    black().opacity(kept).into(),
                )
                .append_to(&mut Vec::new(), &mut curves, &mut Vec::new());
            }

            for wing_y in [16.0, 24.0] {
                assert!(
                    curves
                        .iter()
                        .flat_map(|curve| [curve.p0, curve.p1])
                        .any(|p| { (p.x - wing_x).hypot(p.y - wing_y) <= 0.6 }),
                    "нет конца крыла стрелки у ({wing_x}, {wing_y}) для {start_x} → {end_x}",
                );
            }
        }
    }
}
