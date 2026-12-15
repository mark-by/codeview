use std::collections::BTreeMap;

use codeview_model::RelativePath;

use crate::{ScanGeneration, SourceChange, SourceChangeKind, SourceFile};

#[derive(Debug)]
pub(super) struct TrackerState {
    pub(super) files: BTreeMap<RelativePath, SourceFile>,
    pub(super) generation: ScanGeneration,
}

impl TrackerState {
    pub(super) const fn new(generation: ScanGeneration) -> Self {
        Self {
            files: BTreeMap::new(),
            generation,
        }
    }
}

pub(super) fn replace_files(
    previous: &mut BTreeMap<RelativePath, SourceFile>,
    next: BTreeMap<RelativePath, SourceFile>,
) -> Vec<SourceChange> {
    let changes = changes_between(previous, &next);
    *previous = next;
    changes
}

pub(super) fn changes_between(
    previous: &BTreeMap<RelativePath, SourceFile>,
    next: &BTreeMap<RelativePath, SourceFile>,
) -> Vec<SourceChange> {
    let mut changes = Vec::new();
    for (path, file) in previous {
        if !next.contains_key(path) {
            changes.push(removal(file));
        }
    }
    for file in next.values() {
        let id = file.metadata().id();
        let kind = match previous.get(id.path()) {
            None => Some(SourceChangeKind::Added),
            Some(old) if old.revision() != file.revision() => Some(SourceChangeKind::Updated),
            Some(_) => None,
        };
        if let Some(kind) = kind {
            changes.push(SourceChange::new(id.clone(), kind, Some(file.revision())));
        }
    }
    changes
}

pub(super) fn apply_file(state: &mut TrackerState, file: SourceFile) -> Vec<SourceChange> {
    let id = file.metadata().id().clone();
    let revision = file.revision();
    let mut changes = remove_descendants(state, id.path());
    let previous = state.files.insert(id.path().clone(), file);
    let kind = match previous {
        None => Some(SourceChangeKind::Added),
        Some(old) if old.revision() != revision => Some(SourceChangeKind::Updated),
        Some(_) => None,
    };
    if let Some(kind) = kind {
        changes.push(SourceChange::new(id, kind, Some(revision)));
    }
    changes
}

pub(super) fn apply_directory(
    state: &mut TrackerState,
    scope: &RelativePath,
    files: BTreeMap<RelativePath, SourceFile>,
) -> Vec<SourceChange> {
    let stale_paths: Vec<_> = scoped_paths(state, scope)
        .into_iter()
        .filter(|path| !files.contains_key(path))
        .collect();
    let mut changes = remove_keys(state, stale_paths);
    for file in files.into_values() {
        changes.extend(apply_file(state, file));
    }
    changes
}

pub(super) fn remove_scope(state: &mut TrackerState, scope: &RelativePath) -> Vec<SourceChange> {
    remove_keys(state, scoped_paths(state, scope))
}

fn remove_descendants(state: &mut TrackerState, scope: &RelativePath) -> Vec<SourceChange> {
    let descendants = scoped_paths(state, scope)
        .into_iter()
        .filter(|path| path != scope)
        .collect();
    remove_keys(state, descendants)
}

fn scoped_paths(state: &TrackerState, scope: &RelativePath) -> Vec<RelativePath> {
    state
        .files
        .range(scope.clone()..)
        .take_while(|(path, _)| path.as_str().starts_with(scope.as_str()))
        .filter(|(path, _)| is_within(path, scope))
        .map(|(path, _)| path.clone())
        .collect()
}

fn remove_keys(state: &mut TrackerState, paths: Vec<RelativePath>) -> Vec<SourceChange> {
    paths
        .into_iter()
        .filter_map(|path| state.files.remove(&path))
        .map(|file| removal(&file))
        .collect()
}

fn removal(file: &SourceFile) -> SourceChange {
    SourceChange::new(
        file.metadata().id().clone(),
        SourceChangeKind::Removed,
        None,
    )
}

fn is_within(path: &RelativePath, scope: &RelativePath) -> bool {
    path == scope
        || path
            .as_str()
            .strip_prefix(scope.as_str())
            .is_some_and(|suffix| suffix.starts_with('/'))
}
