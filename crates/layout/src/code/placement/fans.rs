use std::collections::{BTreeMap, BTreeSet};

use codeview_graph::NodeId;

use crate::{Rect, geometry::Dimensions};

use super::Links;

pub(super) struct Fans<'a> {
    targets: BTreeMap<&'a NodeId, Vec<&'a NodeId>>,
    representatives: BTreeMap<&'a NodeId, &'a NodeId>,
}

impl<'a> Fans<'a> {
    pub(super) fn new(links: &'a Links) -> Self {
        let mut targets = BTreeMap::<_, Vec<_>>::new();
        let mut seen = BTreeSet::new();
        let mut shared = BTreeSet::new();
        for ((source, target), link) in links {
            if link.module && source != target {
                targets.entry(source).or_default().push(target);
                if !seen.insert(target) {
                    shared.insert(target);
                }
            }
        }
        if !targets.is_empty() {
            let mut outgoing = BTreeMap::<_, Vec<_>>::new();
            for ((source, target), link) in links {
                outgoing
                    .entry(source)
                    .or_default()
                    .push((target, link.module));
            }
            targets.retain(|hub, members| {
                members.retain(|member| !shared.contains(member));
                keep_local_targets(hub, members, (&outgoing, &seen));
                members.len() > 1
            });
        }
        let representatives = targets
            .values()
            .flat_map(|members| {
                members
                    .first()
                    .into_iter()
                    .flat_map(|&first| members.iter().map(move |&member| (member, first)))
            })
            .collect();
        Self {
            targets,
            representatives,
        }
    }

    pub(super) const fn representatives(&self) -> &BTreeMap<&'a NodeId, &'a NodeId> {
        &self.representatives
    }

    pub(super) fn center(&self, hub: &NodeId, rects: &mut BTreeMap<NodeId, Rect>) {
        let Some(members) = self.targets.get(hub) else {
            return;
        };
        let (top, bottom) = members
            .iter()
            .filter_map(|member| rects.get(*member))
            .fold((f64::INFINITY, 0.0_f64), |(top, bottom), rect| {
                (top.min(rect.y()), bottom.max(rect.y() + rect.height()))
            });
        if let Some(rect) = rects.get_mut(hub) {
            let y = (top + bottom - rect.height()) * 0.5;
            *rect = Rect::new(
                rect.x(),
                y.max(0.0),
                Dimensions::new(rect.width(), rect.height()),
            );
        }
    }
}

type Outgoing<'a> = BTreeMap<&'a NodeId, Vec<(&'a NodeId, bool)>>;

type Paths<'a, 'g> = (&'g Outgoing<'a>, &'g BTreeSet<&'a NodeId>);

fn keep_local_targets<'a>(hub: &'a NodeId, members: &mut Vec<&'a NodeId>, paths: Paths<'a, '_>) {
    loop {
        let group: BTreeSet<_> = members.iter().copied().collect();
        members.retain(|member| !returns_to_fan((member, hub), &group, paths));
        if members.len() == group.len() {
            break;
        }
    }
}

fn returns_to_fan<'a>(
    (member, hub): (&'a NodeId, &'a NodeId),
    group: &BTreeSet<&'a NodeId>,
    (outgoing, declared_targets): Paths<'a, '_>,
) -> bool {
    let direct = outgoing.get(member).into_iter().flatten();
    let mut pending = Vec::new();
    for &(target, declaration) in direct {
        if target == hub || declaration && group.contains(target) {
            return true;
        }
        if !group.contains(target) {
            pending.push(target);
        }
    }
    let mut visited = BTreeSet::new();
    while let Some(node) = pending.pop() {
        // Учитываем цели других вееров: иначе сжатие двух групп может создать цикл.
        if node == hub || declared_targets.contains(node) {
            return true;
        }
        if visited.insert(node) {
            pending.extend(
                outgoing
                    .get(node)
                    .into_iter()
                    .flatten()
                    .map(|&(target, _)| target),
            );
        }
    }
    false
}
