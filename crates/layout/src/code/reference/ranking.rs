use std::{borrow::Cow, cmp::Reverse, collections::BTreeMap};

use codeview_graph::NodeId;

use crate::Dimensions;

use super::super::{
    dependency_groups::ExternalLinks,
    path_order::{self, PathRanks},
};
use super::RankInput;

pub(super) struct Siblings<'a> {
    pub(super) nodes: Vec<Card<'a>>,
}

pub(super) struct Card<'a> {
    pub(super) id: &'a NodeId,
    pub(super) size: Dimensions,
    pub(super) incoming: Vec<usize>,
    pub(super) outgoing: Vec<usize>,
    predecessors: Vec<usize>,
    natural: usize,
    incidence: usize,
    external: bool,
}

impl<'a> Siblings<'a> {
    pub(super) fn new(input: &'a RankInput) -> Self {
        let natural = path_order::natural(input.children.keys());
        let mut nodes: Vec<_> = input
            .children
            .iter()
            .map(|(id, size)| {
                let external = input.dependencies.external.get(id);
                Card {
                    id,
                    size: *size,
                    incoming: Vec::new(),
                    outgoing: Vec::new(),
                    predecessors: Vec::new(),
                    natural: natural.get(id).copied().unwrap_or_default(),
                    incidence: external.map_or(0, ExternalLinks::incidence),
                    external: external.is_some(),
                }
            })
            .collect();
        let index: BTreeMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id, i))
            .collect();
        let links: BTreeMap<_, _> = input
            .dependencies
            .local
            .iter()
            .filter_map(|((source, target), link)| {
                Some(((*index.get(source)?, *index.get(target)?), link.weight))
            })
            .collect();
        for (&(source, target), &weight) in &links {
            if let Some(card) = nodes.get_mut(source) {
                card.outgoing.push(target);
                card.incidence = card.incidence.saturating_add(weight.saturating_mul(7));
            }
            if let Some(card) = nodes.get_mut(target) {
                card.incoming.push(source);
                card.incidence = card.incidence.saturating_add(weight.saturating_mul(3));
                if weight > links.get(&(target, source)).copied().unwrap_or_default() {
                    card.predecessors.push(source);
                }
            }
        }
        Self { nodes }
    }

    pub(super) fn columns(&self) -> Vec<Vec<usize>> {
        // Ранг растёт в сторону более сильной связи. Обе стороны пары
        // по-прежнему влияют на порядок и допустимость разреза.
        let mut ranked: Vec<_> = self.incoming_depths().into_iter().enumerate().collect();
        ranked.sort_by(|&(a, a_rank), &(b, b_rank)| {
            let key = |i: usize| {
                self.nodes
                    .get(i)
                    .map(|card| (Reverse(card.incidence), card.natural))
            };
            a_rank.total_cmp(&b_rank).then_with(|| key(a).cmp(&key(b)))
        });
        ranked
            .chunk_by(|a, b| a.1.total_cmp(&b.1).is_eq())
            .map(|column| column.iter().map(|&(index, _)| index).collect())
            .collect()
    }

    fn incoming_depths(&self) -> Vec<f64> {
        let mut search = Search {
            visits: vec![Visit::Unseen; self.nodes.len()],
            stack: Vec::new(),
            scale: RankScale::Local,
            byte_ranks: self
                .nodes
                .iter()
                .any(|card| card.external)
                .then(|| path_order::bytes(self.nodes.iter().map(|card| card.id))),
        };
        self.visit_components(&mut search);
        search
            .visits
            .into_iter()
            .map(|visit| match visit {
                Visit::Done(rank) => rank,
                Visit::Unseen | Visit::Active => 50.0,
            })
            .collect()
    }

    fn visit_components<'g>(&'g self, search: &mut Search<'g>) {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut seen = vec![false; self.nodes.len()];
        let mut pending = Vec::new();
        // f868 строит слабые компоненты стеком: исходящие, затем входящие
        // соседи; последний добавленный сосед посещается первым.
        for root in 0..self.nodes.len() {
            if seen.get(root) == Some(&true) {
                continue;
            }
            order.clear();
            pending.push(root);
            let mut external = false;
            while let Some(node) = pending.pop() {
                let (Some(card), Some(visited)) = (self.nodes.get(node), seen.get_mut(node)) else {
                    continue;
                };
                if std::mem::replace(visited, true) {
                    continue;
                }
                order.push(node);
                external |= card.external;
                pending.extend(
                    card.outgoing
                        .iter()
                        .chain(&card.incoming)
                        .copied()
                        .filter(|&neighbor| seen.get(neighbor) == Some(&false)),
                );
            }
            search.scale = if external {
                RankScale::External
            } else {
                RankScale::Local
            };
            for &node in &order {
                self.visit(node, search);
            }
            // Локальные ранги смещаются только после завершения DFS.
            for &node in &order {
                if let Some(Visit::Done(rank)) = search.visits.get_mut(node) {
                    *rank += search.scale.offset();
                }
            }
        }
    }

    fn visit<'g>(&'g self, root: usize, search: &mut Search<'g>) {
        let Search {
            visits,
            stack,
            scale,
            byte_ranks,
        } = search;
        let new_frame = |node, card: &'g Card<'_>| {
            let mut predecessors = Cow::Borrowed(card.predecessors.as_slice());
            // f2208 сортирует соседей только в проходе без маски.
            if let (RankScale::External, Some(ranks)) = (*scale, byte_ranks.as_ref())
                && predecessors.len() > 1
            {
                predecessors.to_mut().sort_by_key(|&i| {
                    self.nodes
                        .get(i)
                        .and_then(|card| ranks.get(card.id))
                        .copied()
                });
            }
            Frame {
                node,
                predecessors,
                cursor: 0,
                best: 0.0,
            }
        };
        let (Some(card), Some(visit @ Visit::Unseen)) =
            (self.nodes.get(root), visits.get_mut(root))
        else {
            return;
        };
        *visit = Visit::Active;
        stack.push(new_frame(root, card));
        while let Some(mut frame) = stack.pop() {
            let Some(&source) = frame.predecessors.get(frame.cursor) else {
                let depth = frame.depth(*scale);
                if let Some(visit) = visits.get_mut(frame.node) {
                    *visit = Visit::Done(depth);
                }
                if let Some(parent) = stack.last_mut() {
                    parent.best = parent.best.max(depth);
                }
                continue;
            };
            frame.cursor = frame.cursor.saturating_add(1);
            match (self.nodes.get(source), visits.get_mut(source)) {
                (Some(card), Some(visit @ Visit::Unseen)) => {
                    *visit = Visit::Active;
                    stack.push(frame);
                    stack.push(new_frame(source, card));
                }
                (_, Some(Visit::Active)) => {
                    frame.best = frame.best.max(scale.cycle());
                    stack.push(frame);
                }
                (_, Some(Visit::Done(depth))) => {
                    frame.best = frame.best.max(*depth);
                    stack.push(frame);
                }
                _ => stack.push(frame),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Visit {
    Unseen,
    Active,
    Done(f64),
}

#[derive(Clone, Copy)]
enum RankScale {
    External,
    Local,
}

impl RankScale {
    const fn offset(self) -> f64 {
        match self {
            Self::External => 0.0,
            Self::Local => 100.0,
        }
    }

    const fn cycle(self) -> f64 {
        match self {
            Self::External => 50.0,
            Self::Local => 0.0,
        }
    }
}

struct Search<'a> {
    visits: Vec<Visit>,
    stack: Vec<Frame<'a>>,
    scale: RankScale,
    byte_ranks: Option<PathRanks<'a>>,
}

struct Frame<'a> {
    node: usize,
    predecessors: Cow<'a, [usize]>,
    cursor: usize,
    best: f64,
}

impl Frame<'_> {
    fn depth(&self, scale: RankScale) -> f64 {
        match (scale, self.predecessors.is_empty()) {
            (RankScale::External, true) => 1.0,
            (RankScale::External, false) => self.best + 10.0,
            (RankScale::Local, true) => 0.0,
            (RankScale::Local, false) => self.best + 0.1,
        }
    }
}
