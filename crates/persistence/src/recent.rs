use std::path::{Path, PathBuf};

use crate::{PersistenceError, WorkspaceStore};

const INVALID_COUNT: PersistenceError = PersistenceError::WorkspaceData("неверное число корней");

/// Папка или сохранённая рабочая область в списке недавних проектов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentWorkspace {
    path: PathBuf,
    root_count: Option<usize>,
}

impl RecentWorkspace {
    /// Создаёт запись для папки.
    pub const fn folder(path: PathBuf) -> Self {
        Self {
            path,
            root_count: None,
        }
    }

    /// Создаёт запись для файла рабочей области.
    pub const fn workspace(path: PathBuf, root_count: usize) -> Self {
        Self {
            path,
            root_count: Some(root_count),
        }
    }

    /// Возвращает путь к папке или файлу.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Для файла возвращает число проектов. Для папки возвращает `None`.
    pub const fn root_count(&self) -> Option<usize> {
        self.root_count
    }

    fn checked_path(&self) -> Result<&str, PersistenceError> {
        if self.root_count == Some(0) {
            return Err(INVALID_COUNT);
        }
        checked_path(&self.path)
    }
}

fn checked_path(path: &Path) -> Result<&str, PersistenceError> {
    path.to_str()
        .filter(|text| path.is_absolute() && !text.contains('\0'))
        .ok_or(PersistenceError::WorkspaceData("недопустимый путь проекта"))
}

impl WorkspaceStore {
    /// Возвращает недавние проекты от новых к старым.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку данных записи.
    pub fn load_recent(&self) -> Result<Vec<RecentWorkspace>, PersistenceError> {
        self.connection
            .lock()
            .prepare("SELECT path, root_count FROM recent ORDER BY sequence DESC")?
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
            })?
            .map(|row| {
                let (path, count) = row?;
                let entry = RecentWorkspace {
                    path: path.into(),
                    root_count: count
                        .map(usize::try_from)
                        .transpose()
                        .map_err(|_| INVALID_COUNT)?,
                };
                entry.checked_path()?;
                Ok(entry)
            })
            .collect()
    }

    /// Перемещает проект в начало списка и обновляет число корней.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку данных записи.
    pub fn remember(&self, entry: &RecentWorkspace) -> Result<(), PersistenceError> {
        let path = entry.checked_path()?;
        let count = entry
            .root_count
            .map(i64::try_from)
            .transpose()
            .map_err(|_| INVALID_COUNT)?;
        self.connection.lock().execute(
            "INSERT OR REPLACE INTO recent (path, root_count) VALUES (?1, ?2)",
            (path, count),
        )?;
        Ok(())
    }

    /// Убирает запись из списка, даже если проект уже недоступен.
    ///
    /// # Errors
    /// Возвращает ошибку пути или SQLite.
    pub fn forget(&self, path: &Path) -> Result<(), PersistenceError> {
        self.connection
            .lock()
            .execute("DELETE FROM recent WHERE path = ?1", [checked_path(path)?])?;
        Ok(())
    }
}
