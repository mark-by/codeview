use std::collections::{BTreeMap, BTreeSet};

use codeview_graph::{FolderId, NodeId};
use codeview_model::{GraphRevision, LayoutRevision};
use thiserror::Error;

use crate::Rect;

/// Неизменяемая геометрия с ревизиями исходного графа и раскладки.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LayoutSnapshot {
    pub(super) graph_revision: GraphRevision,
    pub(super) revision: LayoutRevision,
    pub(super) rects: BTreeMap<NodeId, Rect>,
}

impl LayoutSnapshot {
    /// Ревизия графа, для которой актуальна геометрия.
    pub const fn graph_revision(&self) -> GraphRevision {
        self.graph_revision
    }

    /// Ревизия раскладки, не зависящая от фильтра отрисовки.
    pub const fn revision(&self) -> LayoutRevision {
        self.revision
    }

    /// Возвращает геометрию видимого узла.
    pub fn rect(&self, node: &NodeId) -> Option<Rect> {
        self.rects.get(node).copied()
    }

    /// Возвращает прямоугольники в порядке идентификаторов.
    pub const fn rects(&self) -> &BTreeMap<NodeId, Rect> {
        &self.rects
    }

    pub(super) fn next_revision(&self, dirty: &DirtyLayout) -> Result<LayoutRevision, LayoutError> {
        if dirty.is_clean() {
            Ok(self.revision)
        } else {
            self.revision
                .checked_next()
                .ok_or(LayoutError::RevisionExhausted)
        }
    }
}

/// Группы с инвалидацией локальной раскладки; `None` обозначает верхний уровень.
/// Положение дочерней группы в мировых координатах может измениться при переносе предка.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DirtyLayout(pub(super) BTreeSet<Option<FolderId>>);

impl DirtyLayout {
    /// Группы, чьи входы или локальная геометрия изменились, включая удалённые.
    pub const fn groups(&self) -> &BTreeSet<Option<FolderId>> {
        &self.0
    }

    /// Проверяет, что локальная геометрия пригодна для повторного использования.
    pub fn is_clean(&self) -> bool {
        self.0.is_empty()
    }
}

/// Ошибка обновления снимка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum LayoutError {
    /// Закончились номера ревизий раскладки.
    #[error("layout revision exhausted")]
    RevisionExhausted,
}
