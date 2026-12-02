use std::collections::BTreeMap;

use codeview_graph::{NodeId, Projection};
use codeview_model::DependencyKind;

use crate::groups::{Groups, branch};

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
        4 * self.outgoing + 2 * self.incoming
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
            link.weight += weight;
            link.module |= module;
        }
        if edit {
            // f4789 переносит записи до предков; выше общей папки оба
            // конца принадлежат одной ветви и не дают внешнего вклада.
            for node in source {
                external(&mut groups, node).outgoing += weight;
            }
            for node in target {
                external(&mut groups, node).incoming += weight;
            }
        }
    }
    groups
}

fn external(groups: &mut Groups<GroupLinks>, node: NodeId) -> &mut ExternalLinks {
    groups
        .entry(node.parent())
        .or_default()
        .external
        .entry(node)
        .or_default()
}
