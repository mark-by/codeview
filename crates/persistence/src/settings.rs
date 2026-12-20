use std::path::{Path, PathBuf};
use std::sync::Arc;

use codeview_model::RootId;
use serde::{Deserialize, Serialize};

mod notes;
mod roots;
mod saved_views;
mod workspace_file;

use crate::{
    Camera, ExpansionState, FileTreeState, PanelStates, PersistenceError, RootPathError,
    WorkspaceFilters,
};
use notes::Notes;
pub use notes::{Note, NoteFragments, NoteId, NoteSource};
pub use roots::RootOptions;
use roots::RootSet;
use saved_views::SavedViews;
pub use saved_views::{SavedView, SavedViewId, ViewSelection};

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
    pub(crate) fn identity_path(path: &Path) -> Result<PathBuf, PersistenceError> {
        match path.canonicalize() {
            Ok(path) if path.is_dir() => Ok(path),
            Ok(_) => Err(PersistenceError::WorkspaceData("корень не является папкой")),
            // Сохранённая папка может находиться на отключённом диске.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path.to_owned()),
            Err(error) => Err(error.into()),
        }
    }

    /// Создаёт корень с абсолютным путём.
    ///
    /// # Errors
    ///
    /// Возвращает [`RootPathError`], если путь не абсолютен.
    pub fn new(id: RootId, path: PathBuf) -> Result<Self, RootPathError> {
        if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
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
    #[serde(flatten)]
    roots: RootSet,
    #[serde(flatten)]
    view: WorkspaceView,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct WorkspaceView {
    mode: WorkspaceMode,
    camera: Camera,
    panels: PanelStates,
    filters: WorkspaceFilters,
    #[serde(default)]
    saved_views: Arc<SavedViews>,
    #[serde(default)]
    notes: Arc<Notes>,
}

impl WorkspaceSettings {
    /// Создаёт workspace с начальными camera, expansion, panels и filters.
    pub fn new(root: WorkspaceRoot) -> Self {
        Self {
            roots: RootSet::new(root),
            view: WorkspaceView {
                mode: WorkspaceMode::default(),
                camera: Camera::default(),
                panels: PanelStates::default(),
                filters: WorkspaceFilters::default(),
                saved_views: Arc::default(),
                notes: Arc::default(),
            },
        }
    }

    /// Возвращает сохраняемый корень.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.roots.primary.root
    }

    /// Возвращает режим canvas.
    pub const fn mode(&self) -> WorkspaceMode {
        self.view.mode
    }

    /// Заменяет режим canvas.
    pub const fn set_mode(&mut self, mode: WorkspaceMode) {
        self.view.mode = mode;
    }

    /// Возвращает камеру.
    pub const fn camera(&self) -> Camera {
        self.view.camera
    }

    /// Заменяет камеру проверенным значением.
    pub const fn set_camera(&mut self, camera: Camera) {
        self.view.camera = camera;
    }

    /// Раскрытые папки основного проекта.
    pub const fn expansion(&self) -> &ExpansionState {
        static EMPTY: ExpansionState = ExpansionState::EMPTY;
        match &self.roots.primary.expansion {
            Some(saved) => saved,
            None => &EMPTY,
        }
    }

    /// Раскрытые папки основного проекта для изменения.
    pub fn expansion_mut(&mut self) -> &mut ExpansionState {
        self.roots.primary.expansion.get_or_insert_default()
    }

    /// Возвращает состояние дерева файлов левой панели.
    pub const fn file_tree(&self) -> &FileTreeState {
        &self.roots.primary.file_tree
    }

    /// Заменяет состояние дерева файлов, не меняя раскрытие папок на холсте.
    pub fn set_file_tree(&mut self, state: FileTreeState) {
        self.roots.primary.file_tree = state;
    }

    /// Возвращает состояние панелей.
    pub const fn panels(&self) -> &PanelStates {
        &self.view.panels
    }

    /// Возвращает состояние панелей для изменения.
    pub const fn panels_mut(&mut self) -> &mut PanelStates {
        &mut self.view.panels
    }

    /// Возвращает раздельные фильтры.
    pub const fn filters(&self) -> &WorkspaceFilters {
        &self.view.filters
    }

    /// Возвращает раздельные фильтры для изменения.
    pub const fn filters_mut(&mut self) -> &mut WorkspaceFilters {
        &mut self.view.filters
    }
}
