use std::collections::BTreeSet;

use codeview_model::RootId;
use serde::{Deserialize, Serialize};

use crate::{ExpansionState, FileTreeState, PersistenceError, WorkspaceRoot, WorkspaceSettings};

mod indexing;
use indexing::Exclusions;

/// Независимые настройки одного проекта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RootOptions {
    pub(super) display: RootDisplay,
    sync_changes: bool,
    respect_gitignore: bool,
    excluded_patterns: Exclusions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct RootDisplay {
    show_code: bool,
    show_dependencies: bool,
    symbol_outline: bool,
}

impl Default for RootOptions {
    fn default() -> Self {
        Self {
            display: RootDisplay::default(),
            sync_changes: true,
            respect_gitignore: true,
            excluded_patterns: Exclusions::default(),
        }
    }
}

impl Default for RootDisplay {
    fn default() -> Self {
        Self {
            show_code: true,
            show_dependencies: true,
            symbol_outline: true,
        }
    }
}

impl RootOptions {
    /// Показывать ли код.
    pub const fn show_code(&self) -> bool {
        self.display.show_code
    }

    /// Меняет видимость кода.
    pub const fn set_show_code(&mut self, enabled: bool) {
        self.display.show_code = enabled;
    }

    /// Показывать ли зависимости.
    pub const fn show_dependencies(&self) -> bool {
        self.display.show_dependencies
    }

    /// Меняет видимость зависимостей.
    pub const fn set_show_dependencies(&mut self, enabled: bool) {
        self.display.show_dependencies = enabled;
    }

    /// Синхронизировать ли изменения.
    pub const fn sync_changes(&self) -> bool {
        self.sync_changes
    }

    /// Включает или отключает синхронизацию изменений.
    pub const fn set_sync_changes(&mut self, enabled: bool) {
        self.sync_changes = enabled;
    }

    /// Показывать ли структуру символов.
    pub const fn symbol_outline(&self) -> bool {
        self.display.symbol_outline
    }

    /// Меняет видимость структуры символов.
    pub const fn set_symbol_outline(&mut self, enabled: bool) {
        self.display.symbol_outline = enabled;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    pub(super) root: WorkspaceRoot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) expansion: Option<ExpansionState>,
    #[serde(default)]
    pub(super) file_tree: FileTreeState,
    #[serde(default)]
    pub(super) options: RootOptions,
}

impl Record {
    fn new(root: WorkspaceRoot) -> Self {
        Self {
            root,
            expansion: None,
            file_tree: FileTreeState::default(),
            options: RootOptions::default(),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct StoredRoots {
    pub(super) skip_gitignore: Option<bool>,
    #[serde(flatten)]
    pub(super) primary: Record,
    #[serde(default)]
    pub(super) additional_roots: Vec<Record>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredRoots")]
pub(super) struct RootSet {
    #[serde(flatten)]
    pub(super) primary: Record,
    additional_roots: Vec<Record>,
    // Срез идентификаторов для UI. Обновляется только при изменении состава.
    #[serde(skip)]
    ordered: Vec<WorkspaceRoot>,
}

impl TryFrom<StoredRoots> for RootSet {
    type Error = PersistenceError;

    fn try_from(stored: StoredRoots) -> Result<Self, Self::Error> {
        let mut roots = Self {
            primary: stored.primary,
            additional_roots: stored.additional_roots,
            ordered: Vec::new(),
        };
        // До появления настроек каждого проекта флаг действовал на все открытые корни.
        if let Some(respect) = stored.skip_gitignore {
            for record in std::iter::once(&mut roots.primary).chain(&mut roots.additional_roots) {
                record.options.respect_gitignore = respect;
            }
        }
        roots.ordered = roots.records().map(|record| record.root.clone()).collect();
        roots.validate()?;
        Ok(roots)
    }
}

impl RootSet {
    pub(super) fn new(root: WorkspaceRoot) -> Self {
        let mut primary = Record::new(root.clone());
        primary.expansion = Some(ExpansionState::default());
        Self {
            ordered: vec![root],
            primary,
            additional_roots: Vec::new(),
        }
    }

    pub(super) fn records(&self) -> impl Iterator<Item = &Record> {
        std::iter::once(&self.primary).chain(&self.additional_roots)
    }

    pub(super) fn records_mut(&mut self) -> impl Iterator<Item = &mut Record> {
        std::iter::once(&mut self.primary).chain(&mut self.additional_roots)
    }

    fn record_mut(&mut self, id: RootId) -> Option<&mut Record> {
        self.records_mut().find(|record| record.root.id() == id)
    }

    fn validate(&self) -> Result<(), PersistenceError> {
        let mut ids = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for root in &self.ordered {
            if !ids.insert(root.id()) || !paths.insert(WorkspaceRoot::identity_path(root.path())?) {
                return Err(PersistenceError::WorkspaceData("повтор корня"));
            }
        }
        Ok(())
    }
}

impl WorkspaceSettings {
    pub(crate) fn project_trees(
        &self,
    ) -> impl Iterator<Item = (&WorkspaceRoot, &FileTreeState, &RootOptions)> {
        self.roots
            .records()
            .map(|record| (&record.root, &record.file_tree, &record.options))
    }

    pub(crate) fn clear_project_trees(&mut self) {
        for record in self.roots.records_mut() {
            record.file_tree = FileTreeState::default();
            record.options = RootOptions::default();
        }
        self.view.filters = crate::WorkspaceFilters::default();
    }

    pub(crate) fn validate_roots(&self) -> Result<(), PersistenceError> {
        self.roots.validate()
    }

    /// Возвращает корни в порядке открытия. Первый корень всегда основной.
    pub fn roots(&self) -> &[WorkspaceRoot] {
        &self.roots.ordered
    }

    /// Добавляет проект в конец списка. Проверяет пути на диске.
    ///
    /// # Errors
    /// Отклоняет повторный идентификатор, повторную папку или ошибку доступа.
    pub fn add_root(&mut self, root: WorkspaceRoot) -> Result<(), PersistenceError> {
        self.roots.ordered.push(root.clone());
        if let Err(error) = self.roots.validate() {
            self.roots.ordered.pop();
            return Err(error);
        }
        self.roots.additional_roots.push(Record::new(root));
        Ok(())
    }

    /// Отключает проект без удаления файлов. Не отключает последний проект.
    pub fn remove_root(&mut self, id: RootId) -> bool {
        if self.roots.additional_roots.is_empty() {
            return false;
        }
        if self.root().id() == id {
            self.roots.primary = self.roots.additional_roots.remove(0);
        } else if let Some(index) = self
            .roots
            .additional_roots
            .iter()
            .position(|r| r.root.id() == id)
        {
            self.roots.additional_roots.remove(index);
        } else {
            return false;
        }
        self.roots.ordered.retain(|root| root.id() != id);
        true
    }

    /// Отсутствие записи означает, что папки проекта нужно раскрыть при загрузке.
    pub fn expansions(&self) -> impl Iterator<Item = (RootId, Option<&ExpansionState>)> {
        self.roots
            .records()
            .map(|record| (record.root.id(), record.expansion.as_ref()))
    }

    /// Заменяет раскрытие подключённых проектов, включая полностью свёрнутые.
    pub fn replace_expansions<'a>(
        &mut self,
        folders: impl Iterator<Item = (RootId, &'a codeview_model::RelativePath)>,
    ) {
        let mut states: std::collections::BTreeMap<_, _> = std::iter::once(&mut self.roots.primary)
            .chain(&mut self.roots.additional_roots)
            .map(|record| {
                (
                    record.root.id(),
                    record.expansion.insert(ExpansionState::default()),
                )
            })
            .collect();
        for (root, path) in folders {
            if let Some(state) = states.get_mut(&root) {
                state.expand(path.clone());
            }
        }
    }

    /// Возвращает состояние дерева указанного проекта.
    pub fn file_tree_for(&self, id: RootId) -> Option<&FileTreeState> {
        self.roots
            .records()
            .find(|r| r.root.id() == id)
            .map(|r| &r.file_tree)
    }

    /// Обновляет дерево, если проект ещё подключён.
    pub fn set_file_tree_for(&mut self, id: RootId, state: FileTreeState) -> bool {
        let Some(record) = self.roots.record_mut(id) else {
            return false;
        };
        record.file_tree = state;
        true
    }

    /// Возвращает переключатели указанного проекта.
    pub fn options_for(&self, id: RootId) -> Option<&RootOptions> {
        self.roots
            .records()
            .find(|r| r.root.id() == id)
            .map(|r| &r.options)
    }

    /// Возвращает переключатели проекта для изменения.
    pub fn options_for_mut(&mut self, id: RootId) -> Option<&mut RootOptions> {
        self.roots.record_mut(id).map(|r| &mut r.options)
    }
}
