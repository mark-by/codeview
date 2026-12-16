use std::collections::{BTreeMap, BTreeSet};

use codeview_graph::NodeId;

use crate::{Dimensions, Rect};

use super::{
    RankInput,
    path_order::{self, PathRanks},
    ranks::{Links, ranks},
};

mod fans;
mod masonry;
mod root;
mod spacing;

use self::{
    fans::Fans,
    masonry::{compactness, pack, pack_columns},
    spacing::sibling_spacing,
};

type Column<'a> = Vec<(&'a NodeId, Dimensions)>;
type Incoming<'a> = BTreeMap<&'a NodeId, Vec<(&'a NodeId, usize)>>;
type Slot<'a> = (&'a NodeId, Dimensions, f64);
const MAX_FAN_LANE: usize = 8;

pub(super) fn place(input: &RankInput, at_root: bool) -> (BTreeMap<NodeId, Rect>, Dimensions) {
    let RankInput {
        children,
        dependencies,
        gap,
        ..
    } = input;
    let links = &dependencies.local;
    let spacing = sibling_spacing(children, f64::from(*gap));
    let linked: BTreeSet<_> = links.keys().flat_map(|(a, b)| [a, b]).collect();
    let fans = Fans::new(links);
    let mut independent = Vec::new();
    let mut columns: BTreeMap<_, Column<'_>> = BTreeMap::new();
    for (node, rank) in ranks(children.keys(), links, fans.representatives()) {
        if let Some(size) = children.get(node) {
            if linked.contains(node) {
                columns.entry(rank).or_default().push((node, *size));
            } else {
                independent.push((node, *size));
            }
        }
    }

    let mut incoming = Incoming::new();
    for ((source, target), link) in links {
        incoming
            .entry(target)
            .or_default()
            .push((source, link.weight));
    }
    let mut placed = Placement {
        spacing,
        incoming,
        natural: path_order::natural(children.keys()),
        ..Placement::default()
    };
    let columns: Vec<_> = columns
        .into_values()
        .rev()
        .map(|column| {
            let lanes = fan_lanes(&column, &fans);
            let footprint = rank_footprint(&column, lanes, spacing.width);
            (column, lanes, footprint)
        })
        .collect();
    let mut width_to_place: f64 = columns.iter().map(|(_, _, width)| width).sum();
    let mut singleton_columns = Vec::new();
    let mut folder_columns = Vec::new();
    for (column, lanes, footprint) in columns {
        width_to_place -= footprint;
        if let [(node, _)] = column.as_slice() {
            singleton_columns.push(*node);
        }
        if let Some(lanes) = lanes {
            placed.place_fan(column, lanes);
        } else {
            let x = placed.next_column_x();
            if let Some(height) = placed.place_rank(column, width_to_place.max(0.0)) {
                folder_columns.push((x, placed.size.width, height));
            }
        }
    }
    for node in singleton_columns.into_iter().rev() {
        fans.center(node, &mut placed.rects);
    }
    placed.center_folder_columns(&folder_columns);
    if at_root && linked.is_empty() {
        placed.place_root_folders(&mut independent);
    }
    if !independent.is_empty() {
        placed.place_unlinked(&independent);
    }
    (placed.rects, placed.size)
}

fn fan_lanes(rank: &Column<'_>, fans: &Fans<'_>) -> Option<usize> {
    rank.iter()
        .any(|(node, _)| fans.representatives().contains_key(node))
        .then(|| rank.len().div_ceil(MAX_FAN_LANE))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Число колонок используется в координатах холста"
)]
fn rank_footprint(rank: &Column<'_>, lanes: Option<usize>, gap: f64) -> f64 {
    gap.mul_add(2.0, rank_width(rank)) * lanes.unwrap_or(1) as f64
}

fn rank_width(rank: &Column<'_>) -> f64 {
    rank.iter().map(|(_, size)| size.width).fold(0.0, f64::max)
}

#[derive(Default)]
struct Placement<'a> {
    rects: BTreeMap<NodeId, Rect>,
    size: Dimensions,
    spacing: Dimensions,
    incoming: Incoming<'a>,
    natural: PathRanks<'a>,
}

impl Placement<'_> {
    fn next_column_x(&self) -> f64 {
        if self.rects.is_empty() {
            0.0
        } else {
            self.spacing.width.mul_add(2.0, self.size.width)
        }
    }

    fn sorted_slots<'a>(&self, column: Column<'a>) -> Vec<Slot<'a>> {
        let mut slots: Vec<_> = column
            .into_iter()
            .map(|(node, size)| {
                let center = barycenter(self.incoming.get(node).into_iter().flatten(), &self.rects);
                (node, size, center)
            })
            .collect();
        slots.sort_by(|(a, _, ay), (b, _, by)| ay.total_cmp(by).then_with(|| a.cmp(b)));
        slots
    }

    fn place_fan(&mut self, column: Column<'_>, lanes: usize) {
        let mut slots = self.sorted_slots(column);
        let lane_size = slots.len().div_ceil(lanes);
        for lane in slots.chunks_mut(lane_size) {
            let x = self.next_column_x();
            align_column(lane, self.spacing.height);
            for &(node, size, y) in lane.iter() {
                self.insert(node, Rect::new(x, y, size));
            }
        }
    }

    fn place_rank(&mut self, column: Column<'_>, remaining_width: f64) -> Option<f64> {
        let x = self.next_column_x();
        let width = rank_width(&column);
        let folders = column
            .iter()
            .any(|(node, _)| matches!(node, NodeId::Folder(_)));
        let mut slots = self.sorted_slots(column);
        let bottom = align_column(&mut slots, self.spacing.height);
        let top = if folders {
            slots.first().map_or(0.0, |(_, _, y)| *y)
        } else {
            0.0
        };
        let height = bottom - top;
        let score = |size: Dimensions| {
            compactness(Dimensions::new(
                x + size.width + remaining_width,
                self.size.height.max(size.height),
            ))
        };
        // Колонка из одного-двух узлов сохраняет выравнивание по связям.
        // Длинный ранг можно разбить, но следующий ранг начинается за всеми его узлами.
        if slots.len() > 2 && height > (x + width + remaining_width).max(self.size.height) {
            let sizes = slots.iter().map(|(_, size, _)| *size);
            let packed = if folders {
                pack_columns(&sizes, self.spacing, score)
            } else {
                pack(
                    slots
                        .iter()
                        .map(|(node, size, _)| (*size, self.natural_rank(node))),
                    self.spacing,
                    score,
                )
            };
            if score(packed.size) < score(Dimensions::new(width, height)) {
                for ((node, size, _), (dx, y)) in slots.into_iter().zip(packed.positions) {
                    self.insert(node, Rect::new(x + dx, y, size));
                }
                return folders.then_some(packed.size.height);
            }
        }
        for (node, size, y) in slots {
            self.insert(node, Rect::new(x, y - top, size));
        }
        folders.then_some(height)
    }

    fn center_folder_columns(&mut self, columns: &[(f64, f64, f64)]) {
        if columns.is_empty() {
            return;
        }
        for rect in self.rects.values_mut() {
            let x = rect.x();
            let index = columns.partition_point(|&(_, right, _)| right <= x);
            if let Some(&(_, _, height)) = columns.get(index).filter(|&&(left, _, _)| x >= left) {
                *rect = shifted(*rect, 0.0, (self.size.height - height) * 0.5);
            }
        }
    }

    fn place_unlinked(&mut self, nodes: &[(&NodeId, Dimensions)]) {
        let sizes = nodes.iter().map(|(_, size)| *size);
        let folders = nodes
            .iter()
            .any(|(node, _)| matches!(node, NodeId::Folder(_)));
        let (below, right) = if self.rects.is_empty() {
            (0.0, 0.0)
        } else {
            (self.size.height + self.spacing.height, self.next_column_x())
        };
        let base = self.size;
        let below_score = |size: Dimensions| {
            compactness(Dimensions::new(
                base.width.max(size.width),
                below + size.height,
            ))
        };
        let right_score = |size: Dimensions| {
            compactness(Dimensions::new(
                right + size.width,
                base.height.max(size.height),
            ))
        };
        let pack = |score: &dyn Fn(Dimensions) -> f64| {
            if folders {
                pack_columns(&sizes, self.spacing, score)
            } else {
                pack(
                    nodes
                        .iter()
                        .map(|(node, size)| (*size, self.natural_rank(node))),
                    self.spacing,
                    score,
                )
            }
        };
        let bottom_pack = pack(&below_score);
        let (chosen, dx, dy) = if self.rects.is_empty() {
            (bottom_pack, 0.0, 0.0)
        } else {
            let right_pack = pack(&right_score);
            if right_score(right_pack.size) < below_score(bottom_pack.size) {
                let dy = (base.height - right_pack.size.height) * 0.5;
                if dy < 0.0 {
                    self.shift_all(0.0, -dy);
                }
                (right_pack, right, dy.max(0.0))
            } else {
                let dx = (base.width - bottom_pack.size.width) * 0.5;
                if dx < 0.0 {
                    self.shift_all(-dx, 0.0);
                }
                (bottom_pack, dx.max(0.0), below)
            }
        };
        for ((node, size), (x, y)) in nodes.iter().zip(chosen.positions) {
            self.insert(node, Rect::new(dx + x, dy + y, *size));
        }
    }

    fn natural_rank(&self, node: &NodeId) -> usize {
        self.natural.get(node).copied().unwrap_or_default()
    }

    fn shift_all(&mut self, dx: f64, dy: f64) {
        for rect in self.rects.values_mut() {
            *rect = shifted(*rect, dx, dy);
        }
        self.size.width += dx;
        self.size.height += dy;
    }

    fn insert(&mut self, node: &NodeId, rect: Rect) {
        self.size.width = self.size.width.max(rect.x() + rect.width());
        self.size.height = self.size.height.max(rect.y() + rect.height());
        self.rects.insert(node.clone(), rect);
    }
}

fn shifted(rect: Rect, dx: f64, dy: f64) -> Rect {
    rect.translated(Rect::new(dx, dy, Dimensions::default()))
}

fn align_column(slots: &mut [Slot<'_>], gap: f64) -> f64 {
    let mut previous_bottom = None;
    for (_, size, center) in slots {
        let desired_top = size.height.mul_add(-0.5, *center);
        let y = previous_bottom.map_or_else(
            || desired_top.max(0.0),
            |bottom: f64| desired_top.clamp(bottom + gap, gap.mul_add(2.0, bottom)),
        );
        *center = y;
        previous_bottom = Some(y + size.height);
    }
    previous_bottom.unwrap_or_default()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Число записей используется только как вес средней координаты"
)]
fn barycenter<'a>(
    neighbors: impl Iterator<Item = &'a (&'a NodeId, usize)>,
    rects: &BTreeMap<NodeId, Rect>,
) -> f64 {
    let (sum, total) = neighbors.fold((0.0, 0.0), |(sum, total), (source, weight)| {
        rects.get(*source).map_or((sum, total), |rect| {
            let weight = *weight as f64;
            let half_height = rect.height() * 0.5;
            let center = rect.y() + half_height;
            (center.mul_add(weight, sum), total + weight)
        })
    });
    sum / total.max(1.0)
}
