use std::collections::{BTreeSet, HashSet};

use codeview_model::{DependencyKind, FileId};

use crate::{EdgeId, FolderId};

/// Параметры видимой топологии; изменения могут влиять на раскладку.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProjectionOptions {
    collapsed: BTreeSet<FolderId>,
    excluded_files: BTreeSet<FileId>,
    excluded_kinds: HashSet<DependencyKind>,
}

impl ProjectionOptions {
    /// Задаёт состояние папки независимо от состояния её предков.
    pub fn set_collapsed(&mut self, folder: FolderId, collapsed: bool) {
        set_membership(&mut self.collapsed, folder, collapsed);
    }

    /// Исключает или возвращает файл и его связи в раскладку.
    pub fn set_file_in_layout(&mut self, file: FileId, included: bool) {
        set_membership(&mut self.excluded_files, file, !included);
    }

    /// Исключает или возвращает вид зависимостей в раскладку.
    pub fn set_kind_in_layout(&mut self, kind: DependencyKind, included: bool) {
        set_kind(&mut self.excluded_kinds, kind, included);
    }

    pub(super) fn is_collapsed(&self, folder: &FolderId) -> bool {
        self.collapsed.contains(folder)
    }

    pub(super) fn includes_file(&self, file: &FileId) -> bool {
        !self.excluded_files.contains(file)
    }

    pub(super) fn includes_kind(&self, kind: DependencyKind) -> bool {
        !self.excluded_kinds.contains(&kind)
    }
}

/// Видимость зависимостей при отрисовке; не является входом раскладки.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DisplayFilter {
    hidden_edges: BTreeSet<EdgeId>,
    hidden_kinds: HashSet<DependencyKind>,
}

impl DisplayFilter {
    /// Показывает или скрывает отдельную исходную зависимость.
    pub fn set_edge_visible(&mut self, id: EdgeId, visible: bool) {
        set_membership(&mut self.hidden_edges, id, !visible);
    }

    /// Показывает или скрывает вид зависимостей.
    pub fn set_kind_visible(&mut self, kind: DependencyKind, visible: bool) {
        set_kind(&mut self.hidden_kinds, kind, visible);
    }

    pub(super) fn shows(&self, id: &EdgeId, kind: DependencyKind) -> bool {
        !self.hidden_edges.contains(id) && !self.hidden_kinds.contains(&kind)
    }
}

fn set_kind(exclusions: &mut HashSet<DependencyKind>, kind: DependencyKind, included: bool) {
    if included {
        exclusions.remove(&kind);
    } else {
        exclusions.insert(kind);
    }
}

fn set_membership<T: Ord>(set: &mut BTreeSet<T>, value: T, present: bool) {
    if present {
        set.insert(value);
    } else {
        set.remove(&value);
    }
}
