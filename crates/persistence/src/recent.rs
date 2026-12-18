use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, TransactionBehavior};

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
        WorkspaceStore::checked_path(&self.path)
    }
}

impl WorkspaceStore {
    pub(crate) fn checked_path(path: &Path) -> Result<&str, PersistenceError> {
        path.to_str()
            .filter(|text| path.is_absolute() && !text.contains('\0'))
            .ok_or(PersistenceError::WorkspaceData("недопустимый путь проекта"))
    }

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
        let canonical = entry
            .root_count
            .is_none()
            .then(|| crate::WorkspaceRoot::identity_path(entry.path()))
            .transpose()?;
        let mut connection = self.connection.lock();
        let db = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        db.execute(
            "INSERT OR REPLACE INTO recent (path, root_count) VALUES (?1, ?2)",
            (path, count),
        )?;
        db.execute("DELETE FROM recent_aliases WHERE path = ?1", [path])?;
        if let Some(target) = canonical
            && target.as_os_str() != entry.path().as_os_str()
        {
            db.execute(
                "INSERT INTO recent_aliases (path, canonical) VALUES (?1, ?2)",
                (path, Self::checked_path(&target)?),
            )?;
        }
        db.commit()?;
        drop(connection);
        Ok(())
    }

    /// Убирает запись из списка. Только для папки удаляет локальную базу дерева.
    ///
    /// # Errors
    /// Возвращает ошибку пути, удаления базы или SQLite.
    pub fn forget(&self, path: &Path) -> Result<(), PersistenceError> {
        let text = Self::checked_path(path)?;
        let mut connection = self.connection.lock();
        let db = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let folder: Option<bool> = db
            .query_row(
                "DELETE FROM recent WHERE path = ?1 RETURNING root_count IS NULL",
                [text],
                |row| row.get(0),
            )
            .optional()?;
        if folder == Some(true) {
            // Ссылка могла сменить цель после открытия. Берём путь на момент записи.
            let target: Option<String> = db
                .query_row(
                    "DELETE FROM recent_aliases WHERE path = ?1 RETURNING canonical",
                    [text],
                    |row| row.get(0),
                )
                .optional()?;
            self.forget_tree(&db, target.as_deref().unwrap_or(text))?;
        }
        db.commit()?;
        drop(connection);
        Ok(())
    }
}
