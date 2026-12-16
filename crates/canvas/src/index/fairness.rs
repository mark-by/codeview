use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use codeview_model::FileId;

use super::VisibleRoute;
use crate::CanvasRect;

const fn strength_order(route: &VisibleRoute<'_>) -> (Reverse<(usize, usize)>, usize) {
    (Reverse(route.strength), route.position)
}

pub(super) fn representatives(
    routes: &[VisibleRoute<'_>],
    viewport: CanvasRect,
    tier: u8,
) -> HashMap<usize, u8> {
    let mut files: HashMap<&FileId, bool> = HashMap::new();
    let mut covered = HashSet::new();
    let mut candidates = Vec::new();
    for route in routes {
        if route.tier > tier {
            covered.extend(route.edge.visible_files(viewport));
        } else if route.tier == tier {
            let mut endpoints = route.edge.visible_files(viewport);
            let first = endpoints.next();
            let second = endpoints.next().filter(|file| Some(*file) != first);
            for file in [first, second].into_iter().flatten() {
                files
                    .entry(file)
                    .and_modify(|repeated| *repeated = true)
                    .or_insert(false);
            }
            if first.is_some() {
                candidates.push((route, [first, second]));
            }
        }
    }

    candidates.sort_unstable_by_key(|(route, _)| strength_order(route));
    let mut chosen = HashMap::new();
    // У одного файла могут быть отдельные маршруты с нескольких строк к тому
    // же соседу. Они не должны вытеснять первый маршрут независимой пары.
    for (route, endpoints) in &candidates {
        let fresh = endpoints
            .iter()
            .flatten()
            .filter(|file| !covered.contains(*file));
        if fresh.count() >= usize::from(tier) {
            chosen.insert(route.position, 2);
            covered.extend(endpoints.iter().flatten().copied());
        }
    }
    for (route, endpoints) in candidates {
        if endpoints
            .into_iter()
            .flatten()
            .any(|file| !covered.contains(file) && files.get(file) == Some(&true))
        {
            chosen.insert(route.position, 1);
            covered.extend(endpoints.into_iter().flatten());
        }
    }
    chosen
}
