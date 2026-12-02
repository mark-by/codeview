use codeview_graph::NodeId;
use rstar::{AABB, PointDistance, RTree, RTreeObject};

use crate::{
    Camera, CanvasPoint, CanvasRect, RenderEdge, Selection,
    edge_geometry::{EDGE_SCREEN_MARGIN, EdgeFrame, EdgeGeometry, crowd, padded},
};

#[derive(Debug, Default)]
pub(crate) struct IndexedEdges {
    edges: Vec<EdgeGeometry>,
    bounds: RTree<EdgeBounds>,
}

#[derive(Debug)]
struct EdgeBounds {
    position: usize,
    bounds: AABB<[f32; 2]>,
}

impl RTreeObject for EdgeBounds {
    type Envelope = AABB<[f32; 2]>;

    fn envelope(&self) -> Self::Envelope {
        self.bounds
    }
}

impl IndexedEdges {
    pub(crate) fn new(mut edges: Vec<EdgeGeometry>) -> Self {
        crowd::mark(&mut edges);
        let bounds = RTree::bulk_load(
            edges
                .iter()
                .enumerate()
                .map(|(position, edge)| EdgeBounds {
                    position,
                    bounds: envelope(edge.bounds()),
                })
                .collect(),
        );
        Self { edges, bounds }
    }

    pub(crate) fn visible(
        &self,
        (camera, viewport): (&Camera, CanvasRect),
        selection: &Selection,
    ) -> Vec<RenderEdge> {
        let query = envelope(padded(viewport, EDGE_SCREEN_MARGIN).to_world(camera));
        let crowd = crowd::CrowdCoverage::new(camera.zoom());
        let frame = EdgeFrame::new(camera, viewport);
        let selection = selection.for_edges();
        let mut positions: Vec<_> = self
            .bounds
            .locate_in_envelope_intersecting(&query)
            .map(|entry| entry.position)
            .collect();
        positions.sort_unstable();
        positions
            .into_iter()
            .filter_map(|position| {
                let edge = self.edges.get(position)?;
                edge.visible_with(&frame, edge.coverage(&crowd, selection)?)
            })
            .collect()
    }
}

#[derive(Debug)]
pub(crate) struct IndexedNode {
    pub(crate) id: NodeId,
    pub(crate) bounds: CanvasRect,
}

impl RTreeObject for IndexedNode {
    type Envelope = AABB<[f32; 2]>;

    fn envelope(&self) -> Self::Envelope {
        envelope(self.bounds)
    }
}

impl PointDistance for IndexedNode {
    fn contains_point(&self, point: &[f32; 2]) -> bool {
        self.bounds.contains(CanvasPoint::new(point[0], point[1]))
    }

    fn distance_2(&self, point: &[f32; 2]) -> f32 {
        let dx = (self.bounds.origin.x - point[0])
            .max(0.0)
            .max(point[0] - self.bounds.right());
        let dy = (self.bounds.origin.y - point[1])
            .max(0.0)
            .max(point[1] - self.bounds.bottom());
        dx.mul_add(dx, dy * dy)
    }
}

pub(crate) fn envelope(rect: CanvasRect) -> AABB<[f32; 2]> {
    AABB::from_corners(
        [rect.origin.x, rect.origin.y],
        [rect.right(), rect.bottom()],
    )
}
