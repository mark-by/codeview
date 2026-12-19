use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};

use super::database::{WORKSPACE_SCHEMA, open_with_schema};
use crate::{AppDirectories, AppPreferences, PersistenceError, StorageKind, WorkspaceSettings};

/// Durable workspace store; не содержит runtime-процессов, задач и LSP answers.
#[derive(Debug)]
pub struct WorkspaceStore {
    pub(crate) connection: Mutex<Connection>,
    pub(super) projects: PathBuf,
}

impl WorkspaceStore {
    /// Открывает или создаёт versioned workspace store в Application Support.
    ///
    /// # Errors
    ///
    /// Возвращает filesystem, SQLite или schema-version ошибку без сброса durable-данных.
    pub fn open(directories: &AppDirectories) -> Result<Self, PersistenceError> {
        directories.create_application_support()?;
        let connection =
            open_with_schema(&directories.workspace_database_path(), &WORKSPACE_SCHEMA)?;
        // Старые базы версии 1 содержат только таблицу workspace.
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS preferences (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                settings TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS recent (
                sequence INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                root_count INTEGER CHECK (root_count > 0)
            );
            CREATE TABLE IF NOT EXISTS recent_aliases (
                path TEXT PRIMARY KEY NOT NULL,
                canonical TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS server_preferences (
                project_path TEXT NOT NULL,
                lsp_id TEXT NOT NULL,
                executable TEXT,
                auto_start INTEGER NOT NULL CHECK (auto_start IN (0, 1)),
                managed TEXT,
                PRIMARY KEY (project_path, lsp_id)
            );
            CREATE TABLE IF NOT EXISTS global_server_preferences (
                lsp_id TEXT PRIMARY KEY NOT NULL,
                executable_set INTEGER NOT NULL DEFAULT 0 CHECK (executable_set IN (0, 1)),
                executable TEXT,
                auto_start INTEGER CHECK (auto_start IN (0, 1)),
                managed TEXT
            );",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
            projects: directories.application_support_dir().join("projects"),
        })
    }

    /// Загружает настройки приложения. Без записи возвращает настройки по умолчанию.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку SQLite или ошибку проверки сохранённых настроек.
    pub fn load_preferences(&self) -> Result<AppPreferences, PersistenceError> {
        let encoded = self
            .connection
            .lock()
            .query_row(
                "SELECT settings FROM preferences WHERE singleton = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(json) = encoded else {
            return Ok(AppPreferences::default());
        };
        let preferences: AppPreferences =
            serde_json::from_str(&json).map_err(PersistenceError::DecodePreferences)?;
        preferences.validate()?;
        Ok(preferences)
    }

    /// Атомарно заменяет настройки приложения без изменения рабочей области.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку проверки, кодирования JSON или записи в SQLite.
    pub fn save_preferences(&self, preferences: &AppPreferences) -> Result<(), PersistenceError> {
        preferences.validate()?;
        let encoded =
            serde_json::to_string(preferences).map_err(|source| PersistenceError::Encode {
                kind: StorageKind::Workspace,
                source,
            })?;
        self.connection.lock().execute(
            "INSERT INTO preferences (singleton, settings) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET settings = excluded.settings",
            params![encoded],
        )?;
        Ok(())
    }

    /// Атомарно заменяет durable-снимок workspace.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку JSON-кодирования или SQLite; предыдущий снимок сохраняется.
    pub fn save(&self, settings: &WorkspaceSettings) -> Result<(), PersistenceError> {
        settings.validate_roots()?;
        self.with_projects(|db| self.save_snapshot(db, settings))
    }

    pub(super) fn save_snapshot(
        &self,
        db: &Connection,
        settings: &WorkspaceSettings,
    ) -> Result<(), PersistenceError> {
        let mut snapshot = settings.clone();
        snapshot.clear_project_trees();
        let encoded =
            serde_json::to_string(&snapshot).map_err(|source| PersistenceError::Encode {
                kind: StorageKind::Workspace,
                source,
            })?;
        self.write_projects(db, settings)?;
        db.execute(
            "INSERT INTO workspace (singleton, settings) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET settings = excluded.settings",
            params![encoded],
        )?;
        Ok(())
    }

    /// Загружает durable-снимок или `None` для нового workspace.
    ///
    /// # Errors
    ///
    /// Повреждённые durable-данные возвращают ошибку и не подменяются значениями по умолчанию.
    pub fn load(&self) -> Result<Option<WorkspaceSettings>, PersistenceError> {
        self.load_matching(None)
    }

    /// Загружает снимок только для указанной основной папки.
    ///
    /// # Errors
    /// Возвращает ошибку снимка или чтения деревьев совпавшей рабочей области.
    pub fn load_for_folder(
        &self,
        canonical: &Path,
    ) -> Result<Option<WorkspaceSettings>, PersistenceError> {
        Self::checked_path(canonical)?;
        self.load_matching(Some(canonical))
    }

    fn load_matching(
        &self,
        canonical: Option<&Path>,
    ) -> Result<Option<WorkspaceSettings>, PersistenceError> {
        self.with_projects(|db| {
            let Some(mut settings) = Self::read_snapshot(db)? else {
                return Ok(None);
            };
            if let Some(path) = canonical
                && crate::WorkspaceRoot::identity_path(settings.root().path())? != path
            {
                return Ok(None);
            }
            self.overlay_trees(db, &mut settings)?;
            Ok(Some(settings))
        })
    }

    pub(super) fn read_snapshot(
        db: &Connection,
    ) -> Result<Option<WorkspaceSettings>, PersistenceError> {
        let encoded = db
            .query_row(
                "SELECT settings FROM workspace WHERE singleton = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        encoded
            .map(|json| serde_json::from_str(&json).map_err(PersistenceError::InvalidWorkspace))
            .transpose()
    }
}
