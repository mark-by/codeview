use std::collections::BTreeMap;

use codeview_graph::NodeId;

use crate::{Dimensions, Rect};

use super::ranking::Siblings;

const BREAK_RANKS: f64 = 6.0;
const RANK_SLOT_HEIGHT: f64 = 1650.0;

pub(super) fn split_tall(
    mut columns: Vec<Vec<usize>>,
    graph: &Siblings<'_>,
    packing: super::Packing,
) -> Vec<Vec<usize>> {
    let gap = packing.gap;
    let mut cuts = Cuts {
        packing,
        positions: vec![None; graph.nodes.len()],
        crossings: Vec::new(),
    };
    let variable_height = columns
        .iter()
        .filter(|rank| rank.len() > 1)
        .flatten()
        .filter_map(|&node| graph.nodes.get(node))
        .any(|card| card.size.height > gap);
    if graph.nodes.len() > 2 && variable_height {
        return cuts.balance(columns, graph);
    }
    while needs_split(&columns) {
        let mut best = None;
        let mut longest = 1;
        for (rank, column) in columns.iter().enumerate() {
            if column.len() <= longest {
                continue;
            }
            if let Some(cut) = cuts
                .legal(column, graph)
                .min_by_key(|&cut| (cut.abs_diff(column.len().div_ceil(2)), cut))
            {
                best = Some((rank, cut));
                longest = column.len();
            }
        }
        let Some((rank, cut)) = best else { break };
        let Some(column) = columns.get_mut(rank) else {
            break;
        };
        let right = column.split_off(cut);
        columns.insert(rank.saturating_add(1), right);
    }
    columns
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Число узлов и колонок переводится в геометрический порог"
)]
fn needs_split(columns: &[Vec<usize>]) -> bool {
    let longest = columns.iter().map(Vec::len).max().unwrap_or_default();
    (longest as f64 * RANK_SLOT_HEIGHT)
        / (columns.len() as f64 * super::REFERENCE_CARD_WIDTH).max(1.0)
        > BREAK_RANKS
}

struct Cuts {
    packing: super::Packing,
    positions: Vec<Option<usize>>,
    crossings: Vec<isize>,
}

impl Cuts {
    fn balance(&mut self, columns: Vec<Vec<usize>>, graph: &Siblings<'_>) -> Vec<Vec<usize>> {
        let gap = self.packing.gap;
        let mut bands: Vec<_> = columns
            .into_iter()
            .map(|column| (measure(&column, graph, gap), column))
            .collect();
        let mut width = bands.iter().map(|(size, _)| size.width + gap).sum::<f64>() - gap;
        while let Some((index, (size, column))) = bands
            .iter_mut()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.0.height.total_cmp(&b.0.height))
        {
            let budget = size.height * self.packing.aspect;
            let Some(cut) = self.midpoint(column, graph) else {
                break;
            };
            let (first, last) = column.split_at(cut);
            let left = measure(first, graph, gap);
            let right = measure(last, graph, gap);
            width += left.width.min(right.width) + gap;
            if width > budget {
                break;
            }
            let rest = column.split_off(cut);
            *size = left;
            bands.insert(index.saturating_add(1), (right, rest));
        }
        let height = bands.iter().map(|(size, _)| size.height).fold(0., f64::max);
        for (size, column) in &mut bands {
            if column.len() >= 3 && size.height.total_cmp(&height).is_eq() {
                self.center(column, graph);
            }
        }
        bands.into_iter().map(|(_, column)| column).collect()
    }

    fn center(&mut self, column: &mut [usize], graph: &Siblings<'_>) {
        let gap = self.packing.gap;
        let Some(pivot) = anchor(column, graph, gap) else {
            return;
        };
        let height = measure(column, graph, gap).height;
        let middle = height * 0.5;
        let mut closest = (0, (pivot - middle).abs());
        for (cut, prefix) in self.offsets(column, graph) {
            let shifted = (pivot - prefix).rem_euclid(height + gap);
            let distance = (shifted - middle).abs();
            if distance < closest.1 {
                closest = (cut, distance);
            }
        }
        column.rotate_left(closest.0);
    }

    fn midpoint(&mut self, column: &[usize], graph: &Siblings<'_>) -> Option<usize> {
        let gap = self.packing.gap;
        let middle = measure(column, graph, gap).height.midpoint(gap);
        self.offsets(column, graph)
            .min_by(|a, b| (a.1 - middle).abs().total_cmp(&(b.1 - middle).abs()))
            .map(|(cut, _)| cut)
    }

    fn offsets<'a>(
        &'a mut self,
        column: &'a [usize],
        graph: &'a Siblings<'_>,
    ) -> impl Iterator<Item = (usize, f64)> + 'a {
        let gap = self.packing.gap;
        let mut prefix = 0.0;
        let mut cards = column.iter().enumerate().peekable();
        self.legal(column, graph).map(move |cut| {
            while let Some((_, id)) = cards.next_if(|(index, _)| *index < cut) {
                if let Some(card) = graph.nodes.get(*id) {
                    prefix += card.size.height + gap;
                }
            }
            (cut, prefix)
        })
    }

    fn legal(
        &mut self,
        column: &[usize],
        graph: &Siblings<'_>,
    ) -> impl Iterator<Item = usize> + '_ {
        self.crossings.clear();
        self.crossings.resize(column.len(), 0);
        for (i, &node) in column.iter().enumerate() {
            if let Some(position) = self.positions.get_mut(node) {
                *position = Some(i);
            }
        }
        for (i, card) in column
            .iter()
            .enumerate()
            .filter_map(|(i, &node)| graph.nodes.get(node).map(|card| (i, card)))
        {
            for j in card
                .outgoing
                .iter()
                .filter_map(|&node| self.positions.get(node).copied().flatten())
            {
                if let Some(start) = self.crossings.get_mut(i.min(j)) {
                    *start = start.saturating_add(1);
                }
                if let Some(end) = self.crossings.get_mut(i.max(j)) {
                    *end = end.saturating_sub(1);
                }
            }
        }
        for &node in column {
            if let Some(position) = self.positions.get_mut(node) {
                *position = None;
            }
        }
        let mut active = 0_isize;
        self.crossings
            .split_last()
            .map_or(&[][..], |(_, rest)| rest)
            .iter()
            .enumerate()
            .filter_map(move |(i, delta)| {
                active = active.saturating_add(*delta);
                (active == 0).then_some(i.saturating_add(1))
            })
    }
}

fn anchor(column: &[usize], graph: &Siblings<'_>, gap: f64) -> Option<f64> {
    let mut largest = 0.0;
    let mut center = None;
    let mut top = 0.0;
    for card in column.iter().filter_map(|&index| graph.nodes.get(index)) {
        let area = card.size.width * card.size.height;
        if matches!(card.id, NodeId::Folder(_)) && area > largest {
            largest = area;
            center = Some(card.size.height.mul_add(0.5, top));
        }
        top += card.size.height + gap;
    }
    center
}

fn measure(column: &[usize], graph: &Siblings<'_>, gap: f64) -> Dimensions {
    let mut size = Dimensions::default();
    for card in column.iter().filter_map(|&index| graph.nodes.get(index)) {
        size.width = size.width.max(card.size.width);
        size.height += card.size.height + gap;
    }
    size.height -= gap;
    size
}

pub(super) fn place(
    columns: &[Vec<usize>],
    graph: &Siblings<'_>,
    gap: f64,
) -> (BTreeMap<NodeId, Rect>, Dimensions) {
    let metrics: Vec<_> = columns
        .iter()
        .map(|column| measure(column, graph, gap))
        .collect();
    let height = metrics.iter().map(|size| size.height).fold(0., f64::max);
    let mut rects = BTreeMap::new();
    let mut x = 0.0;
    for (column, size) in columns.iter().zip(metrics) {
        let pivot = anchor(column, graph, gap).unwrap_or(size.height * 0.5);
        let mut y = height.mul_add(0.5, -pivot).clamp(0.0, height - size.height);
        for card in column.iter().filter_map(|&node| graph.nodes.get(node)) {
            rects.insert(
                card.id.clone(),
                Rect::new(x + (size.width - card.size.width), y, card.size),
            );
            y += card.size.height + gap;
        }
        x += size.width + gap;
    }
    (rects, Dimensions::new((x - gap).max(0.0), height))
}
