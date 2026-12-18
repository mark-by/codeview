use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use codeview_model::DocumentRevision;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::database::{PROJECT_SCHEMA, open_with_schema};
use crate::{
    FileTreeState, PersistenceError, StorageKind, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};

fn digest(bytes: &[u8]) -> [u8; 32] {
    *DocumentRevision::from_content(bytes)
        .content_hash()
        .as_bytes()
}

fn project_key(path: &Path) -> Result<String, PersistenceError> {
    WorkspaceStore::checked_path(path)?;
    let canonical = WorkspaceRoot::identity_path(path)?;
    canonical_key(WorkspaceStore::checked_path(&canonical)?)
}

fn canonical_key(canonical: &str) -> Result<String, PersistenceError> {
    let mut key = String::with_capacity(64);
    for byte in digest(canonical.as_bytes()) {
        write!(key, "{byte:02x}")
            .map_err(|_| PersistenceError::WorkspaceData("неверный ключ проекта"))?;
    }
    Ok(key)
}

fn revision(db: &Connection, key: &str) -> Result<Option<Vec<u8>>, PersistenceError> {
    Ok(db
        .query_row(
            "SELECT revision FROM project_trees WHERE project = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()?)
}

impl WorkspaceStore {
    pub(super) fn with_projects<T>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<T, PersistenceError>,
    ) -> Result<T, PersistenceError> {
        let mut connection = self.connection.lock();
        let db = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.migrate_trees(&db)?;
        let result = operation(&db)?;
        db.commit()?;
        drop(connection);
        Ok(result)
    }

    pub(crate) fn forget_tree(
        &self,
        db: &Connection,
        canonical: &str,
    ) -> Result<(), PersistenceError> {
        self.migrate_trees(db)?;
        let key = canonical_key(canonical)?;
        db.execute("DELETE FROM project_trees WHERE project = ?1", [&key])?;
        match fs::remove_file(self.project_path(&key)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn migrate_trees(&self, db: &Connection) -> Result<(), PersistenceError> {
        let migrated: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'project_trees')",
            [],
            |row| row.get(0),
        )?;
        if !migrated {
            db.execute_batch(
                "CREATE TABLE project_trees (
                project TEXT PRIMARY KEY NOT NULL,
                revision BLOB NOT NULL
            );",
            )?;
            if let Some(legacy) = Self::read_snapshot(db)? {
                self.save_snapshot(db, &legacy)?;
            }
        }
        Ok(())
    }

    /// Подставляет локальные деревья. Если данных нет, оставляет дерево из файла.
    ///
    /// # Errors
    /// При ошибке пути, чтения или формата сохраняет переданные настройки без изменений.
    pub fn restore_project_trees(
        &self,
        settings: &mut WorkspaceSettings,
    ) -> Result<(), PersistenceError> {
        self.with_projects(|db| self.overlay_trees(db, settings))
    }

    pub(super) fn overlay_trees(
        &self,
        db: &Connection,
        settings: &mut WorkspaceSettings,
    ) -> Result<(), PersistenceError> {
        let mut restored = Vec::new();
        for root in settings.roots() {
            if let Some(tree) = self.read_tree(db, root.path())? {
                restored.push((root.id(), tree));
            }
        }
        for (id, tree) in restored {
            settings.set_file_tree_for(id, tree);
        }
        Ok(())
    }

    fn project_path(&self, key: &str) -> PathBuf {
        self.projects.join(format!("{key}.sqlite3"))
    }

    /// Загружает дерево локальной папки независимо от текущей рабочей области.
    ///
    /// # Errors
    /// Возвращает ошибку пути, доступа к базе или формата дерева.
    pub fn load_project_tree(
        &self,
        path: &Path,
    ) -> Result<Option<FileTreeState>, PersistenceError> {
        self.with_projects(|db| self.read_tree(db, path))
    }

    fn read_tree(
        &self,
        db: &Connection,
        path: &Path,
    ) -> Result<Option<FileTreeState>, PersistenceError> {
        let key = project_key(path)?;
        let Some(current) = revision(db, &key)? else {
            return Ok(None);
        };
        let file = self.project_path(&key);
        if !file.try_exists()? {
            return Ok(None);
        }
        let project = open_with_schema(&file, &PROJECT_SCHEMA)?;
        let json: String = project.query_row(
            "SELECT state FROM file_tree WHERE revision = ?1",
            [current],
            |row| row.get(0),
        )?;
        serde_json::from_str(&json)
            .map(Some)
            .map_err(PersistenceError::InvalidWorkspace)
    }

    pub(super) fn write_tree(
        &self,
        db: &Connection,
        (root, tree): (&WorkspaceRoot, &FileTreeState),
    ) -> Result<(), PersistenceError> {
        let key = project_key(root.path())?;
        let json = serde_json::to_string(tree).map_err(|source| PersistenceError::Encode {
            kind: StorageKind::Project,
            source,
        })?;
        let next = digest(json.as_bytes());
        let previous = revision(db, &key)?;
        let file = self.project_path(&key);
        if previous.as_deref() == Some(next.as_slice()) && file.try_exists()? {
            return Ok(());
        }
        fs::create_dir_all(&self.projects)?;
        let mut project = open_with_schema(&file, &PROJECT_SCHEMA)?;
        let update = project.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Сохраняем предыдущую ревизию до фиксации общего снимка. Если другой
        // корень не запишется, старый снимок по-прежнему читает свои деревья.
        update.execute("DELETE FROM file_tree WHERE revision IS NOT ?1", [previous])?;
        update.execute(
            "INSERT INTO file_tree (revision, state) VALUES (?1, ?2)",
            (next.as_slice(), json),
        )?;
        update.commit()?;
        db.execute(
            "INSERT OR REPLACE INTO project_trees (project, revision) VALUES (?1, ?2)",
            (key, next.as_slice()),
        )?;
        Ok(())
    }
}
