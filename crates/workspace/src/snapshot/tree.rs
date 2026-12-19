use std::{collections::BTreeMap, sync::OnceLock};

use codeview_graph::ByteSize;
use codeview_layout::{LayoutError, LayoutSnapshot, TreeMap};
use codeview_model::{FileId, GraphRevision, LayoutRevision};

use super::GraphSnapshot;

/// Снимок хранит только отличия размеров от инвентаря. Холст строит отдельную
/// проекцию с фильтрами и не запрашивает полную геометрию рабочей области.
#[derive(Debug, Default)]
pub(in crate::engine) struct SnapshotTree {
    revision: LayoutRevision,
    graph_revision: GraphRevision,
    overrides: BTreeMap<FileId, ByteSize>,
    layout: OnceLock<LayoutSnapshot>,
}

impl SnapshotTree {
    pub(in crate::engine) fn next(
        &self,
        graph: &GraphSnapshot,
        inventory: &BTreeMap<FileId, u64>,
    ) -> Result<Self, LayoutError> {
        let revision = self
            .revision
            .checked_next()
            .ok_or(LayoutError::RevisionExhausted)?;
        // Как и в проекции графа, размер исходника имеет приоритет.
        let overrides = graph
            .files()
            .iter()
            .filter(|(id, file)| inventory.get(*id) != Some(&file.size().get()))
            .map(|(id, file)| (id.clone(), file.size()))
            .collect();
        Ok(Self {
            revision,
            graph_revision: graph.revision(),
            overrides,
            layout: OnceLock::new(),
        })
    }

    pub(super) fn layout(&self, inventory: &BTreeMap<FileId, u64>) -> &LayoutSnapshot {
        self.layout.get_or_init(|| {
            let disk = inventory
                .iter()
                .filter(|(id, _)| !self.overrides.contains_key(*id))
                .map(|(id, size)| (id, ByteSize::new(*size)));
            let files = disk.chain(self.overrides.iter().map(|(id, size)| (id, *size)));
            TreeMap::from_sizes(
                files,
                crate::TREE_EXTENT,
                (self.graph_revision, self.revision),
            )
        })
    }
}
