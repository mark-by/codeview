use std::collections::BTreeSet;

use codeview_graph::{FolderId, NodeId};
use codeview_model::{FileId, SymbolId};

/// Выделение файлов и символов по стабильным доменным идентификаторам.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    files: BTreeSet<FileId>,
    folders: BTreeSet<FolderId>,
    symbols: BTreeSet<SymbolId>,
    file_anchor: Option<FileId>,
}

#[derive(Clone, Copy)]
pub(super) enum EdgeSelection<'a> {
    Overview(&'a Selection),
    Files(&'a BTreeSet<FileId>),
}

impl Selection {
    pub(super) fn for_edges(&self) -> EdgeSelection<'_> {
        if self.files.is_empty() {
            EdgeSelection::Overview(self)
        } else {
            EdgeSelection::Files(&self.files)
        }
    }

    /// Заменяет выделение любым видимым узлом.
    pub fn replace_node(&mut self, node: NodeId) {
        self.files.clear();
        self.folders.clear();
        self.symbols.clear();
        match node.into_file() {
            Ok(file) => self.replace_file(file),
            Err(folder) => {
                self.folders.insert(folder);
            }
        }
    }

    /// Переключает файл или папку без изменения остальных узлов.
    pub fn toggle_node(&mut self, node: NodeId) {
        match node.into_file() {
            Ok(file) => self.toggle_file(file),
            Err(folder) => {
                if !self.folders.remove(&folder) {
                    self.folders.insert(folder);
                }
            }
        }
    }

    /// Заменяет выделение результатом box selection.
    pub fn replace_nodes(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.files.clear();
        self.folders.clear();
        self.symbols.clear();
        for node in nodes {
            match node.into_file() {
                Ok(file) => {
                    self.files.insert(file);
                }
                Err(folder) => {
                    self.folders.insert(folder);
                }
            }
        }
    }

    /// Проверяет членство видимого узла.
    pub fn is_node_selected(&self, node: &NodeId) -> bool {
        match node.try_file() {
            Ok(file) => self.files.contains(file),
            Err(folder) => self.folders.contains(folder),
        }
    }

    /// Заменяет файловое выделение одним файлом и задаёт range anchor.
    pub fn replace_file(&mut self, file: FileId) {
        self.files.clear();
        self.files.insert(file.clone());
        self.file_anchor = Some(file);
    }

    pub(super) fn replace_file_preserving_symbols(&mut self, file: FileId) {
        self.folders.clear();
        self.replace_file(file);
    }

    /// Переключает членство файла без изменения остальных выбранных файлов.
    pub fn toggle_file(&mut self, file: FileId) {
        if !self.files.remove(&file) {
            self.files.insert(file.clone());
        }
        self.file_anchor = Some(file);
    }

    /// Выделяет диапазон в переданном порядке видимых файлов.
    pub fn select_file_range(&mut self, target: FileId, ordered_files: &[FileId]) {
        let Some(anchor) = self.file_anchor.as_ref() else {
            self.replace_file(target);
            return;
        };
        let anchor_ix = ordered_files.iter().position(|file| file == anchor);
        let target_ix = ordered_files.iter().position(|file| file == &target);
        let (Some(anchor_ix), Some(target_ix)) = (anchor_ix, target_ix) else {
            self.replace_file(target);
            return;
        };
        let start = anchor_ix.min(target_ix);
        let end = anchor_ix.max(target_ix);
        self.files = ordered_files
            .iter()
            .enumerate()
            .filter(|(index, _)| start <= *index && *index <= end)
            .map(|(_, file)| file.clone())
            .collect();
    }

    /// Заменяет символьное выделение одним символом.
    pub fn replace_symbol(&mut self, symbol: SymbolId) {
        self.symbols.clear();
        self.symbols.insert(symbol);
    }

    /// Переключает членство символа без изменения остальных символов.
    pub fn toggle_symbol(&mut self, symbol: SymbolId) {
        if !self.symbols.remove(&symbol) {
            self.symbols.insert(symbol);
        }
    }

    /// Перечисляет выбранные файлы в детерминированном порядке их ID.
    pub fn selected_files(&self) -> impl Iterator<Item = &FileId> {
        self.files.iter()
    }

    /// Перечисляет выбранные папки в порядке их ID.
    pub fn selected_folders(&self) -> impl Iterator<Item = &FolderId> {
        self.folders.iter()
    }

    /// Перечисляет выбранные символы в детерминированном порядке их ID.
    pub fn selected_symbols(&self) -> impl Iterator<Item = &SymbolId> {
        self.symbols.iter()
    }

    /// Возвращает `true`, если выбран хотя бы один файл или символ.
    pub fn has_selection(&self) -> bool {
        !self.files.is_empty() || !self.folders.is_empty() || !self.symbols.is_empty()
    }

    /// Очищает оба вида выделения и начало файлового диапазона.
    pub fn clear(&mut self) {
        self.files.clear();
        self.folders.clear();
        self.symbols.clear();
        self.file_anchor = None;
    }
}
