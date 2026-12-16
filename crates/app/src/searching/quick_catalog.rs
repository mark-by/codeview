use std::sync::Weak;

use codeview_model::Location;
use codeview_search::{PathId, SearchIndex};
use codeview_workspace::RevisionSnapshot;

#[cfg(test)]
#[path = "quick_metrics.rs"]
mod metrics;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Path(PathId),
    Symbol {
        name: String,
        location: Location,
        line: u32,
    },
}

struct Candidate {
    target: Target,
    key: String,
    tree_only: bool,
}

#[derive(Default)]
pub(super) struct Catalog(Vec<Candidate>);

impl Catalog {
    pub(super) fn prepare(
        index: &SearchIndex,
        snapshot: &RevisionSnapshot,
        request: &Weak<()>,
    ) -> Option<Self> {
        let mut catalog = Self(Vec::with_capacity(snapshot.inventory().len()));
        for (path, normalized) in index.paths() {
            if request.strong_count() == 0 {
                return None;
            }
            let tree_only = index.tree_only(&path);
            if let PathId::File(file) = &path
                && !tree_only
                && let Some(source) = snapshot.source().get_file(file)
            {
                for block in snapshot.symbol_blocks(file) {
                    if request.strong_count() == 0 {
                        return None;
                    }
                    let range = block.name_range();
                    let bytes = range.start().get() as usize..range.end().get() as usize;
                    let Some(name) = source
                        .content()
                        .get(bytes)
                        .and_then(|b| std::str::from_utf8(b).ok())
                    else {
                        continue;
                    };
                    let location = Location::new(file.clone(), range);
                    if let Some(line) = index.line_number(&location) {
                        catalog.0.push(Candidate {
                            key: name.to_lowercase(),
                            tree_only: false,
                            target: Target::Symbol {
                                name: name.to_owned(),
                                location,
                                line: line.get(),
                            },
                        });
                    }
                }
            }
            catalog.0.push(Candidate {
                target: Target::Path(path),
                key: normalized.to_owned(),
                tree_only,
            });
        }
        Some(catalog)
    }

    pub(super) fn target(&self, ix: usize) -> Option<&Target> {
        self.0.get(ix).map(|item| &item.target)
    }

    pub(super) fn matches(&self, query: &str, request: &Weak<()>) -> Option<Vec<usize>> {
        let query = query.replace('\\', "/").to_lowercase();
        let mut groups = [const { [const { Vec::new() }; 2] }; 5];
        for (ix, candidate) in self.0.iter().enumerate() {
            if request.strong_count() == 0 {
                return None;
            }
            if let Some(rank) = rank(&candidate.key, &query) {
                groups
                    .get_mut(rank)?
                    .get_mut(usize::from(candidate.tree_only))?
                    .push(ix);
            }
        }
        Some(groups.into_iter().flatten().flatten().collect())
    }
}

fn rank(path: &str, query: &str) -> Option<usize> {
    if query.len() > path.len() {
        return None;
    }
    if query.len() > 1 && !is_subsequence(path, query) {
        return None;
    }
    let name = path.rsplit('/').next()?;
    if name == query || path == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else if path.contains(query) {
        Some(3)
    } else {
        (query.len() > 1).then_some(4)
    }
}

fn is_subsequence(mut path: &str, query: &str) -> bool {
    for ch in query.chars() {
        let Some((_, rest)) = path.split_once(ch) else {
            return false;
        };
        path = rest;
    }
    true
}
