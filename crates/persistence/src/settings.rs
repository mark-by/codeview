use std::path::{Path, PathBuf};

use codeview_model::RootId;
use serde::{Deserialize, Serialize};

use crate::{Camera, ExpansionState, FileTreeState, PanelStates, RootPathError, WorkspaceFilters};

/// Сохраняемая identity и абсолютный путь локального корня.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WorkspaceRootParts", into = "WorkspaceRootParts")]
pub struct WorkspaceRoot {
    id: RootId,
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct WorkspaceRootParts {
    id: RootId,
    path: PathBuf,
}

impl WorkspaceRoot {
    /// Создаёт корень с абсолютным путём.
    ///
    /// # Errors
    ///
    /// Возвращает [`RootPathError`], если путь не абсолютен.
    pub fn new(id: RootId, path: PathBuf) -> Result<Self, RootPathError> {
        if !path.is_absolute() {
            return Err(RootPathError);
        }
        Ok(Self { id, path })
    }

    /// Возвращает стабильный идентификатор корня.
    pub const fn id(&self) -> RootId {
        self.id
    }

    /// Возвращает абсолютный путь корня.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl TryFrom<WorkspaceRootParts> for WorkspaceRoot {
    type Error = RootPathError;

    fn try_from(parts: WorkspaceRootParts) -> Result<Self, Self::Error> {
        Self::new(parts.id, parts.path)
    }
}

impl From<WorkspaceRoot> for WorkspaceRootParts {
    fn from(root: WorkspaceRoot) -> Self {
        Self {
            id: root.id,
            path: root.path,
        }
    }
}

/// Основной режим восстановленного canvas.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum WorkspaceMode {
    /// Dependency code graph.
    #[default]
    CodeGraph,
    /// Размерная tree map.
    TreeMap,
}

/// Durable-состояние workspace без процессов, задач и LSP answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    root: WorkspaceRoot,
    mode: WorkspaceMode,
    camera: Camera,
    expansion: ExpansionState,
    #[serde(default)]
    file_tree: FileTreeState,
    panels: PanelStates,
    filters: WorkspaceFilters,
    #[serde(default = "skip_by_default")]
    skip_gitignore: bool,
}

const fn skip_by_default() -> bool {
    true
}

impl WorkspaceSettings {
    /// Создаёт workspace с начальными camera, expansion, panels и filters.
    pub fn new(root: WorkspaceRoot) -> Self {
        Self {
            root,
            mode: WorkspaceMode::default(),
            camera: Camera::default(),
            expansion: ExpansionState::default(),
            file_tree: FileTreeState::default(),
            panels: PanelStates::default(),
            filters: WorkspaceFilters::default(),
            skip_gitignore: skip_by_default(),
        }
    }

    /// Возвращает сохраняемый корень.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    /// Исключать ли из кода пути по проектным .gitignore.
    pub const fn skip_gitignore(&self) -> bool {
        self.skip_gitignore
    }

    /// Меняет только политику членства исходников.
    pub const fn set_skip_gitignore(&mut self, enabled: bool) {
        self.skip_gitignore = enabled;
    }

    /// Возвращает режим canvas.
    pub const fn mode(&self) -> WorkspaceMode {
        self.mode
    }

    /// Заменяет режим canvas.
    pub const fn set_mode(&mut self, mode: WorkspaceMode) {
        self.mode = mode;
    }

    /// Возвращает камеру.
    pub const fn camera(&self) -> Camera {
        self.camera
    }

    /// Заменяет камеру проверенным значением.
    pub const fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    /// Возвращает expansion state.
    pub const fn expansion(&self) -> &ExpansionState {
        &self.expansion
    }

    /// Возвращает expansion state для изменения.
    pub const fn expansion_mut(&mut self) -> &mut ExpansionState {
        &mut self.expansion
    }

    /// Возвращает состояние дерева файлов левой панели.
    pub const fn file_tree(&self) -> &FileTreeState {
        &self.file_tree
    }

    /// Заменяет состояние дерева файлов, не меняя раскрытие папок на холсте.
    pub fn set_file_tree(&mut self, state: FileTreeState) {
        self.file_tree = state;
    }

    /// Возвращает состояние панелей.
    pub const fn panels(&self) -> &PanelStates {
        &self.panels
    }

    /// Возвращает состояние панелей для изменения.
    pub const fn panels_mut(&mut self) -> &mut PanelStates {
        &mut self.panels
    }

    /// Возвращает раздельные фильтры.
    pub const fn filters(&self) -> &WorkspaceFilters {
        &self.filters
    }

    /// Возвращает раздельные фильтры для изменения.
    pub const fn filters_mut(&mut self) -> &mut WorkspaceFilters {
        &mut self.filters
    }
}
