use std::collections::BTreeSet;

use codeview_graph::FolderId;
use codeview_model::RootId;

pub(super) fn add(dirty: &mut BTreeSet<FolderId>, id: RootId, path: &[u8]) {
    // Даже имя файла вне UTF-8 не должно скрывать изменение в его папке.
    for (end, _) in path.iter().enumerate().filter(|(_, byte)| **byte == b'/') {
        let Some(folder) = path
            .get(..end)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
        else {
            continue;
        };
        if let Ok(folder) = folder.parse() {
            dirty.insert(FolderId::new(id, folder));
        }
    }
}
