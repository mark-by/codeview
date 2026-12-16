#![forbid(unsafe_code)]
//! Детерминированные раскладки без зависимости от интерфейса.

mod code;
mod geometry;
mod snapshot;
mod tree_map;

use std::collections::BTreeMap;

use codeview_graph::{FolderId, NodeId, Projection};

pub use code::{CodeLayout, CodeMeasurements};
pub use geometry::{Extent, Rect};
pub use snapshot::{DirtyLayout, LayoutError, LayoutSnapshot};
pub use tree_map::TreeMap;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Dimensions {
    width: f64,
    height: f64,
}

impl Dimensions {
    const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

type GroupId = Option<FolderId>;
type Groups<T> = BTreeMap<GroupId, T>;

fn group_nodes<T>(
    projection: &Projection,
    measure: impl Fn(&NodeId) -> T,
) -> Groups<BTreeMap<NodeId, T>> {
    let mut groups = Groups::<BTreeMap<_, _>>::new();
    for node in projection.nodes().keys() {
        groups
            .entry(node.parent())
            .or_default()
            .insert(node.clone(), measure(node));
    }
    groups
}

#[cfg(test)]
mod tests;
