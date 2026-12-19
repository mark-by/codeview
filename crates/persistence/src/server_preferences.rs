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
    /// Загружает настройки языковых серверов. Старые настройки доступны только своему проекту.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    pub fn load_servers(
        &self,
        project: &Path,
    ) -> Result<BTreeMap<String, ServerPreference>, PersistenceError> {
        self.read_servers(Some(checked_path(project, "недопустимый путь проекта")?))
    }

    /// Загружает глобальные настройки без привязки к проекту.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    pub fn load_global_servers(
        &self,
    ) -> Result<BTreeMap<String, ServerPreference>, PersistenceError> {
        self.read_servers(None)
    }

    fn read_servers(
        &self,
        project_path: Option<&str>,
    ) -> Result<BTreeMap<String, ServerPreference>, PersistenceError> {
        self.connection
            .lock()
            .prepare(
                "WITH legacy AS (SELECT * FROM server_preferences WHERE project_path = ?1),
                      languages AS (
                          SELECT lsp_id FROM legacy UNION SELECT lsp_id FROM global_server_preferences
                      )
                 SELECT lsp_id,
                        CASE WHEN global.executable_set THEN global.executable ELSE legacy.executable END,
                        COALESCE(global.auto_start, legacy.auto_start, 1),
                        CASE WHEN global.executable_set THEN global.managed ELSE legacy.managed END
                 FROM languages
                 LEFT JOIN global_server_preferences AS global USING (lsp_id)
                 LEFT JOIN legacy USING (lsp_id)",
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

    /// Сохраняет глобальный путь к серверу. `None` сбрасывает путь к автообнаружению.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    pub fn save_server_executable(
        &self,
        lsp_id: &str,
        executable: Option<(&Path, Option<&str>)>,
    ) -> Result<(), PersistenceError> {
        let (executable, managed) = match executable {
            Some((path, managed)) => (
                Some(checked_path(path, "недопустимый путь к языковому серверу")?),
                managed,
            ),
            None => (None, None),
        };
        // Запись с NULL перекрывает старый путь проекта и после перезапуска.
        self.connection.lock().execute(
            "INSERT INTO global_server_preferences (lsp_id, executable_set, executable, managed)
             VALUES (?1, 1, ?2, ?3)
             ON CONFLICT(lsp_id) DO UPDATE SET
                executable_set = 1, executable = excluded.executable, managed = excluded.managed",
            params![lsp_id, executable, managed],
        )?;
        Ok(())
    }

    /// Сохраняет глобальный автозапуск, не меняя путь к серверу.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite.
    pub fn save_server_auto_start(
        &self,
        lsp_id: &str,
        enabled: bool,
    ) -> Result<(), PersistenceError> {
        self.connection.lock().execute(
            "INSERT INTO global_server_preferences (lsp_id, auto_start) VALUES (?1, ?2)
             ON CONFLICT(lsp_id) DO UPDATE SET auto_start = excluded.auto_start",
            params![lsp_id, enabled],
        )?;
        Ok(())
    }

    /// Записывает настройки в прежнем формате для проверки совместимости.
    ///
    /// # Errors
    /// Возвращает ошибку SQLite или ошибку проверки пути.
    #[cfg(test)]
    pub(crate) fn save_server(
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
