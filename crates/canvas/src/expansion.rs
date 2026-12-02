use std::collections::BTreeSet;

pub use codeview_graph::FolderId;

/// Раскрытые папки; исходный graph при переключении не изменяется.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExpansionState {
    expanded: BTreeSet<FolderId>,
}

impl ExpansionState {
    /// Раскрытые папки, включая папки без участников графа кода.
    pub fn folders(&self) -> impl Iterator<Item = &FolderId> {
        self.expanded.iter()
    }

    /// Раскрывает папку и возвращает, изменилось ли состояние.
    pub fn expand(&mut self, folder: FolderId) -> bool {
        self.expanded.insert(folder)
    }

    /// Сворачивает папку и возвращает, изменилось ли состояние.
    pub fn collapse(&mut self, folder: &FolderId) -> bool {
        self.expanded.remove(folder)
    }

    /// Переключает папку между раскрытым и свёрнутым состоянием.
    pub fn toggle(&mut self, folder: FolderId) {
        if self.is_expanded(&folder) {
            self.collapse(&folder);
        } else {
            self.expand(folder);
        }
    }

    /// Возвращает `true`, если потомки папки должны быть видимыми.
    pub fn is_expanded(&self, folder: &FolderId) -> bool {
        self.expanded.contains(folder)
    }

    /// Очищает раскрытие без изменения selection или camera.
    pub fn clear(&mut self) {
        self.expanded.clear();
    }
}
