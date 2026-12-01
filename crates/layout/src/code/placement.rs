use std::collections::{BTreeMap, BTreeSet};

use codeview_graph::NodeId;

use crate::{Rect, geometry::Dimensions};

use super::ranks::{Links, ranks};

mod masonry;

use self::masonry::{compactness, pack};

type Column<'a> = Vec<(&'a NodeId, Dimensions)>;
type Incoming<'a> = BTreeMap<&'a NodeId, Vec<(&'a NodeId, usize)>>;
type Slot<'a> = (&'a NodeId, Dimensions, f64);

pub(super) fn place(
    children: &BTreeMap<NodeId, Dimensions>,
    links: &Links,
    gap: f64,
) -> (BTreeMap<NodeId, Rect>, Dimensions) {
    let gap = sibling_gap(children, gap);
    let linked: BTreeSet<_> = links.keys().flat_map(|(a, b)| [a, b]).collect();
    let mut independent = Vec::new();
    let mut columns: BTreeMap<_, Column<'_>> = BTreeMap::new();
    for (node, rank) in ranks(children.keys(), links) {
        if let Some(size) = children.get(node) {
            if linked.contains(node) {
                columns.entry(rank).or_default().push((node, *size));
            } else {
                independent.push((node, *size));
            }
        }
    }

    let mut incoming = Incoming::new();
    for ((source, target), &weight) in links {
        incoming.entry(target).or_default().push((source, weight));
    }
    let mut placed = Placement {
        gap,
        incoming,
        ..Placement::default()
    };
    let mut width_to_place: f64 = columns
        .values()
        .map(|rank| rank_width(rank) + 2.0 * gap)
        .sum();
    for column in columns.into_values().rev() {
        width_to_place -= rank_width(&column) + 2.0 * gap;
        placed.place_rank(column, width_to_place.max(0.0));
    }
    if !independent.is_empty() {
        placed.place_unlinked(&independent);
    }
    (placed.rects, placed.size)
}

fn sibling_gap(children: &BTreeMap<NodeId, Dimensions>, base_gap: f64) -> f64 {
    // У крупных раскрытых рамок базовый зазор почти исчезает после Fit.
    // Вторая по размеру рамка не даёт одному большому узлу растянуть всю группу.
    let (_, second) = children
        .iter()
        .filter(|(node, _)| matches!(node, NodeId::Folder(_)))
        .map(|(_, size)| size.width.min(size.height))
        .fold((0.0_f64, 0.0_f64), |(largest, second), side| {
            (largest.max(side), second.max(largest.min(side)))
        });
    base_gap.max(second * 0.04)
}

fn rank_width(rank: &Column<'_>) -> f64 {
    rank.iter().map(|(_, size)| size.width).fold(0.0, f64::max)
}

#[derive(Default)]
struct Placement<'a> {
    rects: BTreeMap<NodeId, Rect>,
    size: Dimensions,
    gap: f64,
    incoming: Incoming<'a>,
}

impl Placement<'_> {
    fn place_rank(&mut self, column: Column<'_>, remaining_width: f64) {
        let gap = self.gap;
        let column_gap = 2.0 * gap;
        let x = if self.rects.is_empty() {
            0.0
        } else {
            self.size.width + column_gap
        };
        let width = rank_width(&column);
        let mut slots: Vec<_> = column
            .into_iter()
            .map(|(node, size)| {
                let center = barycenter(self.incoming.get(node).into_iter().flatten(), &self.rects);
                (node, size, center)
            })
            .collect();
        let bottom = align_column(&mut slots, gap);
        let score = |size: Dimensions| {
            compactness(Dimensions::new(
                x + size.width + remaining_width,
                self.size.height.max(size.height),
            ))
        };
        // Колонка из одного-двух узлов сохраняет выравнивание по связям.
        // Длинный ранг можно разбить, но следующий ранг начинается за всеми его узлами.
        if slots.len() > 2 && bottom > (x + width + remaining_width).max(self.size.height) {
            let packed = pack(slots.iter().map(|(_, size, _)| *size), gap, score);
            if score(packed.size) < score(Dimensions::new(width, bottom)) {
                for ((node, size, _), (dx, y)) in slots.into_iter().zip(packed.positions) {
                    self.insert(node, Rect::new(x + dx, y, size));
                }
                return;
            }
        }
        for (node, size, y) in slots {
            self.insert(node, Rect::new(x, y, size));
        }
    }

    fn place_unlinked(&mut self, nodes: &[(&NodeId, Dimensions)]) {
        let sizes = nodes.iter().map(|(_, size)| *size);
        let (below, right) = if self.rects.is_empty() {
            (0.0, 0.0)
        } else {
            (
                self.size.height + self.gap,
                self.size.width + 2.0 * self.gap,
            )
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
        let bottom_pack = pack(sizes.clone(), self.gap, below_score);
        let (chosen, dx, dy) = if self.rects.is_empty() {
            (bottom_pack, 0.0, 0.0)
        } else {
            let right_pack = pack(sizes, self.gap, right_score);
            if right_score(right_pack.size) < below_score(bottom_pack.size) {
                (right_pack, right, 0.0)
            } else {
                (bottom_pack, 0.0, below)
            }
        };
        for ((node, size), (x, y)) in nodes.iter().zip(chosen.positions) {
            self.insert(node, Rect::new(dx + x, dy + y, *size));
        }
    }

    fn insert(&mut self, node: &NodeId, rect: Rect) {
        self.size.width = self.size.width.max(rect.x() + rect.width());
        self.size.height = self.size.height.max(rect.y() + rect.height());
        self.rects.insert(node.clone(), rect);
    }
}

fn align_column(slots: &mut [Slot<'_>], gap: f64) -> f64 {
    slots.sort_by(|(a, _, ay), (b, _, by)| ay.total_cmp(by).then_with(|| a.cmp(b)));
    let mut previous_bottom = None;
    for (_, size, center) in slots {
        let desired_top = *center - size.height * 0.5;
        let y = previous_bottom.map_or_else(
            || desired_top.max(0.0),
            |bottom: f64| desired_top.clamp(bottom + gap, bottom + 2.0 * gap),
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
