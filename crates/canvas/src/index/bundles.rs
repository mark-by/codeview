use std::{cmp::Reverse, collections::HashMap};

use rstar::{AABB, RTree, RTreeObject};
use smallvec::SmallVec;

use super::{EdgeFrame, EdgeGeometry, HOVER_TIER, VisibleRoute, crowd, envelope};
use crate::canvas::{
    CanvasPoint, CanvasRect, Selection,
    edge_geometry::{EdgeCoverage, RouteInk},
};

mod cache;
pub(super) use cache::{Band, Cache};

// Разность двух кубик — кривая Безье из разностей контрольных точек.
// Совпадение всех четырёх ячеек ограничивает отклонение на всём маршруте.
#[derive(Hash, PartialEq, Eq)]
struct Key {
    cells: [[u64; 2]; 4],
    direction: (bool, bool),
}

impl Key {
    fn new(points: [CanvasPoint; 4], scale: f64) -> Self {
        let [a, _, _, d] = points;
        let dx = d.x() - a.x();
        let dy = d.y() - a.y();
        let horizontal = dx.abs() >= dy.abs();
        let quantize = |v| (f64::from(v) * scale).floor().to_bits();
        Self {
            cells: points.map(|p| [quantize(p.x()), quantize(p.y())]),
            direction: (
                horizontal,
                (if horizontal { dx } else { dy }).is_sign_negative(),
            ),
        }
    }
}

#[derive(Debug)]
struct Bundle {
    primary: usize,
    members: SmallVec<[usize; 1]>,
    bounds: CanvasRect,
    count: usize,
    strength: (usize, usize),
    levels: crowd::Levels,
}

impl RTreeObject for Bundle {
    type Envelope = AABB<[f32; 2]>;
    fn envelope(&self) -> Self::Envelope {
        envelope(self.bounds)
    }
}

struct Seed<'a> {
    bundle: Bundle,
    strongest: &'a EdgeGeometry,
}

impl<'a> Seed<'a> {
    fn from_edge(position: usize, edge: &'a EdgeGeometry) -> Self {
        Self {
            bundle: Bundle {
                primary: position,
                members: SmallVec::new(),
                bounds: edge.bounds(),
                count: 0,
                strength: edge.strength(),
                levels: [0; 5],
            },
            strongest: edge,
        }
    }

    fn add(&mut self, position: usize, edge: &'a EdgeGeometry) {
        if edge.strength() > self.strongest.strength() {
            self.strongest = edge;
            self.bundle.primary = position;
        }
        let bundle = &mut self.bundle;
        bundle.members.push(position);
        bundle.bounds = bundle.bounds.union(edge.bounds());
        bundle.count = bundle.count.saturating_add(edge.strength().1);
        bundle.strength = (self.strongest.strength().0.max(bundle.count), bundle.count);
    }
}

#[derive(Debug)]
pub(super) struct Bundles(RTree<Bundle>);

impl Bundles {
    fn build(edges: &[EdgeGeometry], scale: f64, current: impl Fn() -> bool) -> Option<Self> {
        let mut groups = HashMap::new();
        for (position, edge) in edges.iter().enumerate() {
            if position % 1024 == 0 && !current() {
                return None;
            }
            groups
                .entry(Key::new(edge.polygon(), scale))
                .or_insert_with(|| Seed::from_edge(position, edge))
                .add(position, edge);
        }
        let mut seeds: Vec<_> = groups.into_values().collect();
        seeds.sort_unstable_by_key(|seed| seed.bundle.primary);
        if !current() {
            return None;
        }
        let levels = crowd::levels(
            &seeds,
            |seed| seed.bundle.strength.0,
            |seed| seed.strongest.samples(),
        );
        if !current() {
            return None;
        }
        let bundles = seeds
            .into_iter()
            .zip(levels)
            .map(|(seed, levels)| Bundle {
                levels,
                ..seed.bundle
            })
            .collect();
        Some(Self(RTree::bulk_load(bundles)))
    }

    pub(super) fn candidates<'a>(
        &self,
        query: &AABB<[f32; 2]>,
        view: &View<'a>,
    ) -> Vec<VisibleRoute<'a>> {
        self.0
            .locate_in_envelope_intersecting(query)
            .filter_map(|bundle| bundle.visible(view.edges, view))
            .collect()
    }
}

pub(super) struct View<'a> {
    pub(super) edges: &'a [EdgeGeometry],
    pub(super) frame: &'a EdgeFrame<'a>,
    pub(super) world: CanvasRect,
    pub(super) crowd: &'a crowd::CrowdCoverage,
    pub(super) selection: &'a Selection,
}

impl Bundle {
    fn visible<'a>(&self, edges: &'a [EdgeGeometry], view: &View<'_>) -> Option<VisibleRoute<'a>> {
        let ordinary = view.crowd.for_edge(self.levels, self.strength.0);
        if view.frame.hovered_file.is_none() && !view.selection.has_selection() {
            let coverage = ordinary?;
            let primary = edges.get(self.primary)?;
            let tier = primary.visible_card_count(view.world);
            if self.members.len() == 1 || tier == 2 {
                let ink = RouteInk::for_count(EdgeCoverage::Sampled(coverage), self.count);
                if let Some(geometry) = primary.geometry_with_ink(view.frame, ink) {
                    return Some(VisibleRoute {
                        position: self.primary,
                        edge: primary,
                        geometry,
                        tier,
                        strength: self.strength,
                        count: self.count,
                    });
                }
            }
        }
        self.members
            .iter()
            .filter_map(|&position| {
                let edge = edges.get(position)?;
                let hovered = view
                    .frame
                    .hovered_file
                    .is_some_and(|id| edge.touches_file(id));
                let (tier, coverage) = if hovered {
                    (HOVER_TIER, [1.0; 5])
                } else if edge.touches_selection(view.selection) {
                    (edge.visible_card_count(view.world), [1.0; 5])
                } else {
                    (edge.visible_card_count(view.world), ordinary?)
                };
                let geometry = edge.geometry_with_ink(
                    view.frame,
                    RouteInk::for_count(EdgeCoverage::Sampled(coverage), self.count),
                )?;
                Some(VisibleRoute {
                    position,
                    edge,
                    geometry,
                    tier,
                    strength: self.strength,
                    count: self.count,
                })
            })
            .max_by_key(|route| {
                (
                    route.tier,
                    route.edge.touches_selection(view.selection),
                    route.edge.strength(),
                    Reverse(route.position),
                )
            })
    }
}
