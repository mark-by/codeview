use std::collections::BTreeMap;

use codeview_model::FileId;
use codeview_source::{SourceChange, SourceChangeKind, SourceFile, SourceSnapshot};

use crate::SearchError;

pub(super) enum PreparedChange<'a> {
    Upsert(&'a SourceFile),
    Remove(FileId),
}

pub(super) fn prepare_changes<'a>(
    snapshot: &'a SourceSnapshot,
    changes: &[SourceChange],
) -> Result<Vec<PreparedChange<'a>>, SearchError> {
    let mut latest = BTreeMap::new();
    for change in changes {
        latest.insert(change.file(), change);
    }
    latest
        .into_iter()
        .map(|(id, change)| prepare_change(snapshot, id, change))
        .collect()
}

fn prepare_change<'a>(
    snapshot: &'a SourceSnapshot,
    id: &FileId,
    change: &SourceChange,
) -> Result<PreparedChange<'a>, SearchError> {
    match change.kind() {
        SourceChangeKind::Added | SourceChangeKind::Updated => {
            let file = snapshot
                .get(id.path())
                .ok_or_else(|| SearchError::MissingChangedFile(id.clone()))?;
            if file.metadata().id() != id || change.revision() != Some(file.revision()) {
                return Err(SearchError::InconsistentSnapshot(id.clone()));
            }
            Ok(PreparedChange::Upsert(file))
        }
        SourceChangeKind::Removed => Ok(PreparedChange::Remove(id.clone())),
        kind => {
            tracing::warn!(?kind, "получен неподдерживаемый вид source change");
            Err(SearchError::UnsupportedChange)
        }
    }
}
