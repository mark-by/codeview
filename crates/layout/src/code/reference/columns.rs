use std::collections::BTreeMap;

use codeview_graph::NodeId;

use crate::{Rect, geometry::Dimensions};

use super::ranking::Siblings;

const BREAK_RANKS: f64 = 6.0;
const RANK_SLOT_HEIGHT: f64 = 1650.0;

pub(super) fn split_tall(mut columns: Vec<Vec<usize>>, graph: &Siblings<'_>) -> Vec<Vec<usize>> {
    let mut cuts = Cuts {
        positions: vec![None; graph.nodes.len()],
        crossings: Vec::new(),
    };
    while rank_ratio(&columns) > BREAK_RANKS {
        let mut best = None;
        let mut longest = 1;
        for (rank, column) in columns.iter().enumerate() {
            if column.len() <= longest {
                continue;
            }
            if let Some(cut) = cuts.split_point(column, graph) {
                best = Some((rank, cut));
                longest = column.len();
            }
        }
        let Some((rank, cut)) = best else { break };
        let Some(column) = columns.get_mut(rank) else {
            break;
        };
        let right = column.split_off(cut);
        columns.insert(rank + 1, right);
    }
    columns
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Число узлов и колонок переводится в геометрический порог"
)]
fn rank_ratio(columns: &[Vec<usize>]) -> f64 {
    let longest = columns.iter().map(Vec::len).max().unwrap_or_default();
    (longest as f64 * RANK_SLOT_HEIGHT)
        / (columns.len() as f64 * super::REFERENCE_CARD_WIDTH).max(1.0)
}

struct Cuts {
    positions: Vec<Option<usize>>,
    crossings: Vec<isize>,
}

impl Cuts {
    fn split_point(&mut self, column: &[usize], graph: &Siblings<'_>) -> Option<usize> {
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
                    *start += 1;
                }
                if let Some(end) = self.crossings.get_mut(i.max(j)) {
                    *end -= 1;
                }
            }
        }
        for &node in column {
            if let Some(position) = self.positions.get_mut(node) {
                *position = None;
            }
        }
        let mut active = 0;
        self.crossings
            .iter()
            .take(column.len().saturating_sub(1))
            .enumerate()
            .filter_map(|(i, delta)| {
                active += delta;
                (active == 0).then_some(i + 1)
            })
            .min_by_key(|&cut| (cut.abs_diff(column.len().div_ceil(2)), cut))
    }
}

pub(super) fn place(
    columns: &[Vec<usize>],
    graph: &Siblings<'_>,
    gap: f64,
) -> (BTreeMap<NodeId, Rect>, Dimensions) {
    let metrics: Vec<_> = columns
        .iter()
        .map(|column| {
            let width = column
                .iter()
                .filter_map(|&node| graph.nodes.get(node))
                .map(|card| card.size.width)
                .fold(0., f64::max);
            let height = column
                .iter()
                .filter_map(|&node| graph.nodes.get(node))
                .map(|card| card.size.height + gap)
                .sum::<f64>()
                - gap;
            Dimensions::new(width, height)
        })
        .collect();
    let height = metrics.iter().map(|size| size.height).fold(0., f64::max);
    let mut rects = BTreeMap::new();
    let mut x = 0.0;
    for (column, size) in columns.iter().zip(metrics) {
        let mut y = (height - size.height) * 0.5;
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
