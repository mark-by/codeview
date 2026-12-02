use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::PersistenceError;

/// Раздельные каталоги долговременных данных и удаляемых производных данных.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirectories {
    application_support: PathBuf,
    cache: PathBuf,
}

impl AppDirectories {
    /// Определяет стандартные каталоги `CodeView` для текущей платформы.
    ///
    /// # Errors
    ///
    /// Возвращает [`PersistenceError::DirectoriesUnavailable`], если домашний каталог неизвестен.
    pub fn platform() -> Result<Self, PersistenceError> {
        let project = ProjectDirs::from("dev", "CodeView", "CodeView")
            .ok_or(PersistenceError::DirectoriesUnavailable)?;
        Ok(Self::from_roots(project.data_dir(), project.cache_dir()))
    }

    /// Создаёт независимые пути, например для изолированного запуска или теста.
    pub fn from_roots(application_support: &Path, cache: &Path) -> Self {
        Self {
            application_support: application_support.to_path_buf(),
            cache: cache.to_path_buf(),
        }
    }

    /// Возвращает каталог Application Support.
    pub fn application_support_dir(&self) -> &Path {
        &self.application_support
    }

    /// Возвращает каталог Caches.
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// Возвращает путь к durable-базе workspace.
    pub fn workspace_database_path(&self) -> PathBuf {
        self.application_support.join("workspace.sqlite3")
    }

    /// Возвращает путь к disposable-базе derived cache.
    pub fn derived_database_path(&self) -> PathBuf {
        self.cache.join("derived.sqlite3")
    }

    pub(crate) fn create_application_support(&self) -> Result<(), PersistenceError> {
        create_directory(&self.application_support)
    }

    pub(crate) fn create_cache(&self) -> Result<(), PersistenceError> {
        create_directory(&self.cache)
    }
}

fn create_directory(path: &Path) -> Result<(), PersistenceError> {
    std::fs::create_dir_all(path)
        .map_err(|source| PersistenceError::create_dir(path.to_path_buf(), source))
}
