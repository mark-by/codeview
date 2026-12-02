use std::collections::{BTreeMap, btree_map::Entry};

use codeview_graph::NodeId;

use super::path_order;

pub(super) type Links = BTreeMap<(NodeId, NodeId), Link>;
type Adjacency<'a> = BTreeMap<&'a NodeId, Vec<&'a NodeId>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) weight: usize,
    pub(super) module: bool,
}

/// Глобальная шкала f2208; больший ранг располагается левее.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Rank(usize);

enum Visit {
    Active,
    Ready(Rank),
}

struct Frame<'a, 'g> {
    node: &'a NodeId,
    remaining: &'g [&'a NodeId],
    rank: Rank,
}

impl<'a, 'g> Frame<'a, 'g> {
    fn new(node: &'a NodeId, edges: &'g Adjacency<'a>) -> Self {
        let neighbors = edges.get(node).map_or(&[][..], Vec::as_slice);
        Self {
            node,
            remaining: neighbors,
            rank: Rank(if neighbors.is_empty() { 1 } else { 10 }),
        }
    }

    fn include(&mut self, neighbor: Rank) {
        self.rank = self.rank.max(Rank(neighbor.0.saturating_add(10)));
    }
}

pub(super) fn ranks<'a>(
    nodes: impl Iterator<Item = &'a NodeId>,
    links: &'a Links,
    representatives: &BTreeMap<&'a NodeId, &'a NodeId>,
) -> BTreeMap<&'a NodeId, Rank> {
    let representative = |node: &'a NodeId| representatives.get(node).copied().unwrap_or(node);
    let nodes: Vec<_> = nodes.collect();
    let mut edges = Adjacency::new();
    for (source, target) in links.keys() {
        let pair = (representative(source), representative(target));
        if pair.0 != pair.1 || source == target && !representatives.contains_key(source) {
            edges.entry(pair.0).or_default().push(pair.1);
        }
    }
    sort_neighbors(&mut edges, &nodes);
    let mut visits = BTreeMap::new();
    let mut stack = Vec::new();
    for node in nodes.iter().copied().map(representative) {
        if let Entry::Vacant(entry) = visits.entry(node) {
            entry.insert(Visit::Active);
            stack.push(Frame::new(node, &edges));
            finish(&mut stack, &edges, &mut visits);
        }
    }
    nodes
        .into_iter()
        .filter_map(|node| match visits.get(representative(node)) {
            Some(Visit::Ready(rank)) => Some((node, *rank)),
            Some(Visit::Active) | None => None,
        })
        .collect()
}

fn sort_neighbors(edges: &mut Adjacency<'_>, nodes: &[&NodeId]) {
    if edges.values().any(|neighbors| neighbors.len() > 1) {
        let byte_ranks = path_order::bytes(nodes.iter().copied());
        for neighbors in edges.values_mut() {
            neighbors.sort_by_key(|node| byte_ranks.get(node).copied());
        }
    }
}

fn finish<'a, 'g>(
    stack: &mut Vec<Frame<'a, 'g>>,
    edges: &'g Adjacency<'a>,
    visits: &mut BTreeMap<&'a NodeId, Visit>,
) {
    while let Some(mut frame) = stack.pop() {
        if let Some((&neighbor, rest)) = frame.remaining.split_first() {
            frame.remaining = rest;
            match visits.entry(neighbor) {
                Entry::Occupied(entry) => frame.include(match entry.get() {
                    Visit::Active => Rank(50),
                    Visit::Ready(rank) => *rank,
                }),
                Entry::Vacant(entry) => {
                    entry.insert(Visit::Active);
                    stack.push(frame);
                    stack.push(Frame::new(neighbor, edges));
                    continue;
                }
            }
            stack.push(frame);
        } else {
            visits.insert(frame.node, Visit::Ready(frame.rank));
            if let Some(parent) = stack.last_mut() {
                parent.include(frame.rank);
            }
        }
    }
}
