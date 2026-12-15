use std::path::PathBuf;

use thiserror::Error;

use crate::StorageKind;

/// Типизированная ошибка границы хранения `CodeView`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PersistenceError {
    /// Операционная система не предоставила стандартные каталоги приложения.
    #[error("application directories are unavailable")]
    DirectoriesUnavailable,
    /// Не удалось создать каталог приложения.
    #[error("failed to create directory {path:?}: {source}")]
    CreateDirectory {
        /// Путь создаваемого каталога.
        path: PathBuf,
        /// Исходная filesystem-ошибка.
        #[source]
        source: std::io::Error,
    },
    /// SQLite отклонил операцию или схему.
    #[error("sqlite operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Не удалось сериализовать сохраняемое значение.
    #[error("failed to encode {kind:?}: {source}")]
    Encode {
        /// Вид хранилища.
        kind: StorageKind,
        /// Ошибка JSON-кодирования.
        #[source]
        source: serde_json::Error,
    },
    /// Durable-запись повреждена и требует явного восстановления.
    #[error("failed to decode durable workspace: {0}")]
    InvalidWorkspace(#[source] serde_json::Error),
    /// Нарушены ограничения формата рабочей области.
    #[error("Недопустимая рабочая область: {0}")]
    WorkspaceData(&'static str),
    /// Сканер отклонил шаблоны исключений проекта.
    #[error("Недопустимые шаблоны исключений: {0}")]
    InvalidExclusions(#[source] codeview_source::SourceError),
    /// Не удалось прочитать или сохранить локальную рабочую область.
    #[error("Ошибка доступа к рабочей области: {0}")]
    WorkspaceIo(#[from] std::io::Error),
    /// Запись настроек приложения не соответствует формату JSON.
    #[error("Не удалось прочитать настройки приложения: {0}")]
    DecodePreferences(#[source] serde_json::Error),
    /// Поле настроек приложения содержит недопустимое значение.
    #[error("Недопустимое значение настройки: {0}")]
    InvalidPreferences(&'static str),
    /// Схема хранилища относится к другой версии приложения.
    #[error("unsupported {kind:?} schema {found}; expected {expected}")]
    UnsupportedSchema {
        /// Вид хранилища.
        kind: StorageKind,
        /// Обнаруженная версия.
        found: u32,
        /// Поддерживаемая версия.
        expected: u32,
    },
    /// Новый writer уже отозвал право записи у текущего writer.
    #[error("stale cache writer token {actual}; current token is {expected}")]
    StaleWriter {
        /// Актуальный fencing token.
        expected: u64,
        /// Token устаревшего writer.
        actual: u64,
    },
    /// Исчерпан монотонный диапазон generations или fencing tokens.
    #[error("{0} counter exhausted")]
    CounterExhausted(&'static str),
    /// Не удалось отложить повреждённую derived-базу.
    #[error("failed to quarantine malformed derived cache {path:?}: {source}")]
    QuarantineCache {
        /// Путь к повреждённой базе.
        path: PathBuf,
        /// Исходная filesystem-ошибка.
        #[source]
        source: std::io::Error,
    },
}

impl PersistenceError {
    pub(crate) const fn create_dir(path: PathBuf, source: std::io::Error) -> Self {
        Self::CreateDirectory { path, source }
    }
}

/// Настройки камеры имеют конечные координаты и положительный масштаб.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum CameraError {
    /// Координата или масштаб не являются конечным числом.
    #[error("camera values must be finite")]
    NonFinite,
    /// Нулевой или отрицательный масштаб недопустим.
    #[error("camera zoom must be positive")]
    NonPositiveZoom,
}

/// Абсолютный путь необходим для однозначного восстановления корня.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("workspace root path must be absolute")]
#[non_exhaustive]
pub struct RootPathError;
