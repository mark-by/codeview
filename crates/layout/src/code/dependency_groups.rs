use std::collections::BTreeMap;

use codeview_graph::{NodeId, Projection};
use codeview_model::DependencyKind;

use crate::Groups;

use super::ranks::Links;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct GroupLinks {
    pub(super) local: Links,
    pub(super) external: BTreeMap<NodeId, ExternalLinks>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ExternalLinks {
    outgoing: usize,
    incoming: usize,
}

impl ExternalLinks {
    pub(super) const fn incidence(&self) -> usize {
        self.outgoing
            .saturating_mul(4)
            .saturating_add(self.incoming.saturating_mul(2))
    }
}

pub(super) fn collect(projection: &Projection, edit: bool) -> Groups<GroupLinks> {
    let mut groups = Groups::<GroupLinks>::new();
    for edge in projection.edges() {
        let mut source = branch(edge.source());
        let mut target = branch(edge.target());
        while source.last().is_some() && source.last() == target.last() {
            source.pop();
            target.pop();
        }
        let weight = edge.source_edge_ids().len();
        if !source.is_empty()
            && !target.is_empty()
            && let (Some(a), Some(b)) = (source.pop(), target.pop())
        {
            let module = matches!((&a, &b), (NodeId::File(_), NodeId::File(_)))
                && edge.has_kind(DependencyKind::Module);
            let link = groups
                .entry(a.parent())
                .or_default()
                .local
                .entry((a, b))
                .or_default();
            link.weight = link.weight.saturating_add(weight);
            link.module |= module;
        }
        if edit {
            // f4789 переносит записи до предков; выше общей папки оба
            // конца принадлежат одной ветви и не дают внешнего вклада.
            for node in source {
                let links = external(&mut groups, node);
                links.outgoing = links.outgoing.saturating_add(weight);
            }
            for node in target {
                let links = external(&mut groups, node);
                links.incoming = links.incoming.saturating_add(weight);
            }
        }
    }
    groups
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

fn external(groups: &mut Groups<GroupLinks>, node: NodeId) -> &mut ExternalLinks {
    groups
        .entry(node.parent())
        .or_default()
        .external
        .entry(node)
        .or_default()
}
