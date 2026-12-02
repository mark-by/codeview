use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{FolderId, NodeId, Projection};

use crate::CanvasMode;

#[derive(Debug, Default)]
pub(crate) struct FolderFrames {
    parents: BTreeSet<FolderId>,
    graph_labels: BTreeMap<FolderId, Arc<str>>,
    folded_frames: BTreeSet<FolderId>,
    compound_ends: BTreeMap<FolderId, FolderId>,
}

impl FolderFrames {
    pub(crate) fn new(projection: &Projection, mode: CanvasMode) -> Self {
        let mut children = BTreeMap::new();
        for node in projection.nodes().keys() {
            let Some(parent) = node.parent() else {
                continue;
            };
            children
                .entry(parent)
                .and_modify(|only| *only = None)
                .or_insert(match node {
                    NodeId::Folder(child) => Some(child),
                    NodeId::File(_) => None,
                });
        }
        let mut frames = Self {
            parents: children.keys().cloned().collect(),
            ..Self::default()
        };
        if mode == CanvasMode::Graph {
            let mut paths = Vec::new();
            for outer in projection.nodes().keys().filter_map(|id| match id {
                NodeId::Folder(folder) => Some(folder),
                NodeId::File(_) => None,
            }) {
                if frames.folded_frames.contains(outer) {
                    continue;
                }
                let mut end = outer;
                while let Some(Some(child)) = children.get(end) {
                    if !children.contains_key(child) {
                        break;
                    }
                    frames.folded_frames.insert((*child).clone());
                    end = child;
                }
                let minimum = chain_label(outer, end).map_or(1, |label| label.split('/').count());
                if end != outer {
                    frames.compound_ends.insert(outer.clone(), end.clone());
                }
                paths.push((outer, end.path().as_str(), minimum));
            }
            frames.graph_labels = shortest_suffixes(&paths);
        }
        frames
    }

    pub(crate) fn is_collapsed(&self, id: &NodeId) -> bool {
        matches!(id, NodeId::Folder(folder) if !self.parents.contains(folder))
    }

    pub(crate) fn draws_frame(&self, id: &NodeId) -> bool {
        !matches!(id, NodeId::Folder(folder) if self.folded_frames.contains(folder))
    }

    pub(crate) fn graph_label(&self, id: &NodeId) -> Option<Arc<str>> {
        match id {
            NodeId::Folder(folder) => self.graph_labels.get(folder).map(Arc::clone),
            NodeId::File(_) => None,
        }
    }

    pub(crate) fn label_target(&self, outer: &FolderId, from_end: usize) -> FolderId {
        let mut target = self.compound_ends.get(outer).unwrap_or(outer).clone();
        for _ in 0..from_end {
            if target == *outer {
                break;
            }
            if let Some(parent) = target.parent() {
                target = parent;
            }
        }
        target
    }
}

fn suffixes(path: &str) -> impl Iterator<Item = &str> {
    path.rmatch_indices('/')
        .filter_map(|(offset, _)| path.get(offset + 1..))
        .chain(std::iter::once(path))
}

fn shortest_suffixes(paths: &[(&FolderId, &str, usize)]) -> BTreeMap<FolderId, Arc<str>> {
    let mut counts = BTreeMap::<&str, usize>::new();
    for &(_, path, _) in paths {
        for suffix in suffixes(path) {
            *counts.entry(suffix).or_default() += 1;
        }
    }
    paths
        .iter()
        .map(|&(id, path, minimum)| {
            let label = suffixes(path)
                .skip(minimum.saturating_sub(1))
                .find(|suffix| counts.get(suffix) == Some(&1))
                .map_or_else(
                    || {
                        if counts.get(path) == Some(&1) {
                            path.to_owned()
                        } else {
                            format!("/{path}")
                        }
                    },
                    str::to_owned,
                );
            (id.clone(), Arc::from(label))
        })
        .collect()
}

fn chain_label<'a>(outer: &FolderId, end: &'a FolderId) -> Option<&'a str> {
    if end == outer {
        return None;
    }
    let start = outer
        .path()
        .as_str()
        .rsplit_once('/')
        .map_or(0, |(parent, _)| parent.len() + 1);
    end.path().as_str().get(start..)
}
