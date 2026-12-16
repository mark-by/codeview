use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use rusqlite::params;

use crate::{PersistenceError, WorkspaceStore};

/// Локальные настройки языкового сервера. Не входят в переносимую рабочую область.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct ServerPreference {
    /// Явно выбранный абсолютный путь к исполняемому файлу.
    pub executable: Option<PathBuf>,
    /// Разрешает приложению автоматически запускать сервер.
    pub auto_start: bool,
    /// Идентификатор управляемой установки.
    pub managed: Option<String>,
}

impl ServerPreference {
    /// Задаёт путь к серверу и оставляет остальные настройки по умолчанию.
    pub fn with_executable(path: PathBuf) -> Self {
        Self {
            executable: Some(path),
            ..Self::default()
        }
    }
}

impl Default for ServerPreference {
    fn default() -> Self {
        Self {
            executable: None,
            auto_start: true,
            managed: None,
        }
    }
}

impl WorkspaceStore {
    /// Загружает сохранённые настройки языковых серверов для абсолютного пути проекта.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    pub fn load_servers(
        &self,
        project: &Path,
    ) -> Result<BTreeMap<String, ServerPreference>, PersistenceError> {
        let project_path = checked_path(project, "недопустимый путь проекта")?;
        self.connection
            .lock()
            .prepare(
                "SELECT lsp_id, executable, auto_start, managed
                 FROM server_preferences WHERE project_path = ?1",
            )?
            .query_map([project_path], |row| {
                let preference = ServerPreference {
                    executable: row.get::<_, Option<String>>(1)?.map(PathBuf::from),
                    auto_start: row.get(2)?,
                    managed: row.get(3)?,
                };
                Ok((row.get(0)?, preference))
            })?
            .map(|row| {
                let (lsp_id, preference) = row?;
                executable_path(&preference)?;
                Ok((lsp_id, preference))
            })
            .collect()
    }

    /// Сохраняет локальные настройки одного языка, не меняя настройки остальных языков.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    pub fn save_server(
        &self,
        project: &Path,
        entry: (&str, &ServerPreference),
    ) -> Result<(), PersistenceError> {
        let (lsp_id, preference) = entry;
        let project_path = checked_path(project, "недопустимый путь проекта")?;
        let executable = executable_path(preference)?;
        self.connection.lock().execute(
            "INSERT INTO server_preferences (project_path, lsp_id, executable, auto_start, managed)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(project_path, lsp_id) DO UPDATE SET
                executable = excluded.executable,
                auto_start = excluded.auto_start,
                managed = excluded.managed",
            params![
                project_path,
                lsp_id,
                executable,
                preference.auto_start,
                preference.managed
            ],
        )?;
        Ok(())
    }
}

fn executable_path(preference: &ServerPreference) -> Result<Option<&str>, PersistenceError> {
    preference
        .executable
        .as_deref()
        .map(|path| checked_path(path, "недопустимый путь к языковому серверу"))
        .transpose()
}

fn checked_path<'a>(path: &'a Path, error: &'static str) -> Result<&'a str, PersistenceError> {
    path.to_str()
        .filter(|text| path.is_absolute() && !text.contains('\0'))
        .ok_or(PersistenceError::InvalidPreferences(error))
}
