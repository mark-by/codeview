use std::collections::BTreeMap;

use codeview_graph::{FolderId, NodeId, Projection};

pub(super) type GroupId = Option<FolderId>;
pub(super) type Groups<T> = BTreeMap<GroupId, T>;

pub(super) fn group_nodes<T>(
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

pub(super) fn sibling_pair(
    source: &NodeId,
    target: &NodeId,
) -> Option<(GroupId, (NodeId, NodeId))> {
    let mut source = branch(source).into_iter().rev();
    let mut target = branch(target).into_iter().rev();
    let mut parent = None;
    while let (Some(source), Some(target)) = (source.next(), target.next()) {
        if source != target {
            return Some((parent, (source, target)));
        }
        if let NodeId::Folder(folder) = source {
            parent = Some(folder);
        }
    }
    None
}

fn branch(node: &NodeId) -> Vec<NodeId> {
    let mut nodes = vec![node.clone()];
    let mut parent = node.parent();
    while let Some(folder) = parent {
        parent = folder.parent();
        nodes.push(NodeId::Folder(folder));
    }
    nodes
}
