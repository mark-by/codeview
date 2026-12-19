use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use codeview_model::DocumentRevision;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::database::{PROJECT_SCHEMA, open_with_schema};
use crate::{
    FileTreeState, PersistenceError, RootOptions, StorageKind, WorkspaceFilters, WorkspaceRoot,
    WorkspaceSettings, WorkspaceStore,
};

#[derive(Deserialize, Serialize)]
struct ProjectState<T = FileTreeState, O = RootOptions> {
    #[serde(flatten)]
    tree: T,
    // В первой версии база проекта содержала только дерево.
    options: Option<O>,
}

// Дерево и правила принадлежат каждому корню. Фильтры всего холста принадлежат
// основной папке и не изменяются, когда папку подключают как дополнительную.
struct ProjectKeys {
    root: String,
    filters: String,
}

struct ProjectWrite {
    keys: ProjectKeys,
    state: String,
    filters: Option<String>,
}

struct ProjectRevision {
    key: String,
    hash: [u8; 32],
    json: String,
}

#[derive(Default)]
struct PreviousRevisions {
    state: Option<Vec<u8>>,
    filters: Option<Vec<u8>>,
}

impl ProjectRevision {
    fn changed(key: String, json: String, previous: Option<&[u8]>) -> Option<Self> {
        let hash = digest(json.as_bytes());
        (previous != Some(hash.as_slice())).then_some(Self { key, hash, json })
    }
}

impl ProjectKeys {
    fn new(root: String) -> Self {
        let filters = format!("filters:{root}");
        Self { root, filters }
    }

    fn forget_revisions(&self, db: &Connection) -> Result<(), PersistenceError> {
        db.execute(
            "DELETE FROM project_revisions WHERE project IN (?1, ?2)",
            [&self.root, &self.filters],
        )?;
        Ok(())
    }

    fn previous(
        &self,
        db: &Connection,
        file: &Path,
    ) -> Result<PreviousRevisions, PersistenceError> {
        if !file.try_exists()? {
            // Ссылки на потерянную базу недействительны, даже если изменилось только дерево.
            self.forget_revisions(db)?;
            return Ok(PreviousRevisions::default());
        }
        Ok(PreviousRevisions {
            state: revision(db, &self.root)?,
            filters: revision(db, &self.filters)?,
        })
    }
}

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
            "SELECT revision FROM project_revisions WHERE project = ?1",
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
        let keys = ProjectKeys::new(canonical_key(canonical)?);
        keys.forget_revisions(db)?;
        match fs::remove_file(self.project_path(&keys.root)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn migrate_trees(&self, db: &Connection) -> Result<(), PersistenceError> {
        let migrated: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'project_revisions')",
            [],
            |row| row.get(0),
        )?;
        if !migrated {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS project_trees (
                    project TEXT PRIMARY KEY NOT NULL,
                    revision BLOB NOT NULL
                );
                ALTER TABLE project_trees RENAME TO project_revisions;",
            )?;
            if let Some(mut legacy) = Self::read_snapshot(db)? {
                // В предыдущей схеме деревья уже лежали в базах папок, а параметры — в снимке.
                self.overlay_trees(db, &mut legacy)?;
                self.save_snapshot(db, &legacy)?;
            }
        }
        Ok(())
    }

    /// Подставляет деревья и параметры проектов. Если данных нет, оставляет значения из файла.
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
            let primary = root.id() == settings.root().id();
            if let Some(state) = self.read_project(db, (root.path(), primary))? {
                restored.push((root.id(), state));
            }
        }
        for (id, (state, filters)) in restored {
            settings.set_file_tree_for(id, state.tree);
            if let (Some(target), Some(options)) = (settings.options_for_mut(id), state.options) {
                *target = options;
            }
            if let Some(filters) = filters {
                *settings.filters_mut() = filters;
            }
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
        self.with_projects(|db| {
            Ok(self
                .read_project(db, (path, false))?
                .map(|(state, _)| state.tree))
        })
    }

    fn read_project(
        &self,
        db: &Connection,
        (path, primary): (&Path, bool),
    ) -> Result<Option<(ProjectState, Option<WorkspaceFilters>)>, PersistenceError> {
        let keys = ProjectKeys::new(project_key(path)?);
        let Some(current) = revision(db, &keys.root)? else {
            return Ok(None);
        };
        let file = self.project_path(&keys.root);
        if !file.try_exists()? {
            return Ok(None);
        }
        let project = open_with_schema(&file, &PROJECT_SCHEMA)?;
        let state = read_state(&project, &current)?;
        let filters = if primary {
            revision(db, &keys.filters)?
                .map(|rev| read_state(&project, &rev))
                .transpose()?
        } else {
            None
        };
        Ok(Some((state, filters)))
    }

    pub(super) fn write_projects(
        &self,
        db: &Connection,
        settings: &WorkspaceSettings,
    ) -> Result<(), PersistenceError> {
        for (root, tree, options) in settings.project_trees() {
            let keys = ProjectKeys::new(project_key(root.path())?);
            let state = ProjectState {
                tree,
                options: Some(options),
            };
            let filters = (root.id() == settings.root().id()).then_some(settings.filters());
            let project = ProjectWrite {
                keys,
                state: encode(&state)?,
                filters: filters.map(encode).transpose()?,
            };
            self.write_project(db, project)?;
        }
        Ok(())
    }

    fn write_project(
        &self,
        db: &Connection,
        ProjectWrite {
            keys,
            state,
            filters,
        }: ProjectWrite,
    ) -> Result<(), PersistenceError> {
        let file = self.project_path(&keys.root);
        let previous = keys.previous(db, &file)?;
        let state = ProjectRevision::changed(keys.root, state, previous.state.as_deref());
        let filters = filters.and_then(|json| {
            ProjectRevision::changed(keys.filters, json, previous.filters.as_deref())
        });
        if state.is_none() && filters.is_none() {
            return Ok(());
        }
        fs::create_dir_all(&self.projects)?;
        let mut project = open_with_schema(&file, &PROJECT_SCHEMA)?;
        let pending = state.into_iter().chain(filters);
        previous.replace((db, &mut project), pending)
    }
}

impl PreviousRevisions {
    fn replace(
        self,
        (db, project): (&Connection, &mut Connection),
        pending: impl Iterator<Item = ProjectRevision>,
    ) -> Result<(), PersistenceError> {
        let update = project.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Сохраняем предыдущую ревизию до фиксации общего снимка. Если другой
        // корень не запишется, старый снимок по-прежнему читает свои деревья.
        update.execute(
            "DELETE FROM file_tree WHERE revision IS NOT ?1 AND revision IS NOT ?2",
            (self.state, self.filters),
        )?;
        for next in pending {
            update.execute(
                "INSERT INTO file_tree (revision, state) VALUES (?1, ?2)",
                (next.hash.as_slice(), next.json),
            )?;
            db.execute(
                "INSERT OR REPLACE INTO project_revisions (project, revision) VALUES (?1, ?2)",
                (next.key, next.hash.as_slice()),
            )?;
        }
        update.commit()?;
        Ok(())
    }
}

fn read_state<T: serde::de::DeserializeOwned>(
    project: &Connection,
    current: &[u8],
) -> Result<T, PersistenceError> {
    let json: String = project.query_row(
        "SELECT state FROM file_tree WHERE revision = ?1",
        [current],
        |row| row.get(0),
    )?;
    serde_json::from_str(&json).map_err(PersistenceError::InvalidWorkspace)
}

fn encode(value: &impl Serialize) -> Result<String, PersistenceError> {
    serde_json::to_string(value).map_err(|source| PersistenceError::Encode {
        kind: StorageKind::Project,
        source,
    })
}
