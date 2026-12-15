use std::{cmp::Reverse, collections::BTreeMap, sync::Arc};

use codeview_graph::NodeId;
use codeview_model::FileId;
use rstar::{AABB, PointDistance, RTree, RTreeObject};
use smallvec::SmallVec;

use crate::{
    CanvasPoint, CanvasRect, RenderEdge, Selection,
    edge_geometry::{
        EDGE_SCREEN_MARGIN, EdgeCoverage, EdgeFrame, EdgeGeometry, EdgePathGeometry, crowd, padded,
    },
    selection::EdgeSelection,
};

const HOVER_TIER: u8 = 3;

mod bundles;
mod fairness;
pub(super) type PendingBand = futures::future::Shared<futures::channel::oneshot::Receiver<()>>;

struct VisibleRoute<'a> {
    position: usize,
    edge: &'a EdgeGeometry,
    geometry: EdgePathGeometry,
    tier: u8,
    strength: (usize, usize),
    count: usize,
}

fn keep_best_routes(routes: &mut Vec<VisibleRoute<'_>>, limit: usize, viewport: CanvasRect) {
    for route in &mut *routes {
        if route.tier != HOVER_TIER {
            route.tier = route.edge.visible_card_count(viewport);
        }
    }
    let (_, boundary, _) = routes.select_nth_unstable_by_key(limit - 1, |route| {
        (Reverse((route.tier, route.strength)), route.position)
    });
    let tier = boundary.tier;
    if limit > 1 && tier != 0 && tier != HOVER_TIER {
        let representatives = fairness::representatives(routes, viewport, tier);
        if !representatives.is_empty() {
            routes.select_nth_unstable_by_key(limit - 1, |route| {
                (
                    Reverse((
                        route.tier,
                        representatives
                            .get(&route.position)
                            .copied()
                            .unwrap_or_default(),
                        route.strength,
                    )),
                    route.position,
                )
            });
        }
    }
    routes.truncate(limit);
}

#[derive(Debug, Default)]
pub(crate) struct IndexedEdges {
    edges: Arc<Vec<EdgeGeometry>>,
    bounds: RTree<EdgeBounds>,
    incident: BTreeMap<FileId, SmallVec<[usize; 2]>>,
    bundles: bundles::Cache,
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
    pub(super) fn paint_route(
        &self,
        position: usize,
        frame: &EdgeFrame<'_>,
        ink: crate::edge_geometry::RouteInk,
    ) -> Option<([CanvasPoint; 2], EdgePathGeometry)> {
        let edge = self.edges.get(position)?;
        Some((edge.world_endpoints(), edge.geometry_with_ink(frame, ink)?))
    }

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
        let mut incident = BTreeMap::<_, SmallVec<[usize; 2]>>::new();
        for (position, edge) in edges.iter().enumerate() {
            for (id, row) in edge.row_endpoints() {
                if row.is_some()
                    && let NodeId::File(file) = id
                {
                    incident.entry(file.clone()).or_default().push(position);
                }
            }
        }
        Self {
            edges: Arc::new(edges),
            bounds,
            incident,
            bundles: bundles::Cache::default(),
        }
    }

    pub(super) fn selected_dependency_rows<'a>(
        &'a self,
        selection: &'a Selection,
    ) -> impl Iterator<Item = (&'a NodeId, Option<usize>)> + 'a {
        selection
            .selected_files()
            .filter_map(|file| self.incident.get(file))
            .flatten()
            .filter_map(|position| self.edges.get(*position))
            .flat_map(EdgeGeometry::row_endpoints)
    }

    #[cfg(test)]
    pub(crate) fn visible(&self, frame: &EdgeFrame<'_>, selection: &Selection) -> Vec<RenderEdge> {
        self.frame_routes(frame, selection).0
    }

    pub(super) fn cancel_bundles(&self) {
        self.bundles.cancel();
    }

    pub(super) fn frame_routes(
        &self,
        frame: &EdgeFrame<'_>,
        selection: &Selection,
    ) -> (Vec<RenderEdge>, Option<PendingBand>) {
        let selection = selection.for_edges();
        let (limit, hovered_file) = match selection {
            EdgeSelection::Files(_) => (usize::MAX, None),
            EdgeSelection::Overview(_) => (frame.ordinary_limit, frame.hovered_file),
        };
        if limit == 0 {
            self.cancel_bundles();
            return (Vec::new(), None);
        }
        let query = envelope(padded(frame.viewport, EDGE_SCREEN_MARGIN).to_world(frame.camera));
        let crowd = crowd::CrowdCoverage::new(frame.camera.zoom());
        let world = frame.viewport.to_world(frame.camera);
        let band = if matches!(selection, EdgeSelection::Overview(_)) {
            self.bundles.at(frame.camera.zoom(), &self.edges)
        } else {
            self.cancel_bundles();
            bundles::Band::Plain
        };
        let mut pending = None;
        let mut visible = match (band, selection) {
            (bundles::Band::Ready(bundles), EdgeSelection::Overview(selection)) => bundles
                .candidates(
                    &query,
                    &bundles::View {
                        edges: &self.edges,
                        frame,
                        world,
                        crowd: &crowd,
                        selection,
                    },
                ),
            (band, _) => {
                if let bundles::Band::Pending(receipt) = band {
                    pending = Some(receipt);
                }
                self.bounds
                    .locate_in_envelope_intersecting(&query)
                    .filter_map(|entry| {
                        let edge = self.edges.get(entry.position)?;
                        let hovered = hovered_file.is_some_and(|file| edge.touches_file(file));
                        let (coverage, tier) = if hovered {
                            // Снимаем прореживание, не отключая обычное затухание длинных связей.
                            (EdgeCoverage::Sampled([1.0; 5]), HOVER_TIER)
                        } else {
                            (edge.coverage(&crowd, selection)?, 0)
                        };
                        let geometry = edge.visible_geometry(frame, coverage)?;
                        Some(VisibleRoute {
                            position: entry.position,
                            edge,
                            geometry,
                            tier,
                            strength: edge.strength(),
                            count: edge.strength().1,
                        })
                    })
                    .collect()
            }
        };
        if visible.len() > limit {
            // Лимит применяем после отсечения, сортируем только оставшиеся маршруты.
            keep_best_routes(&mut visible, limit, world);
        }
        visible.sort_unstable_by_key(|route| route.position);
        let rendered = visible
            .into_iter()
            .map(|route| {
                let mut rendered = route.edge.render(route.geometry, route.position);
                rendered.count = route.count;
                rendered
            })
            .collect();
        (rendered, pending)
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
