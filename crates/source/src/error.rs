use std::{io, path::PathBuf};

use codeview_model::RelativePathError;
use thiserror::Error;

/// Ошибка чтения, наблюдения или поколения сканирования.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SourceError {
    /// Маска должна занимать одну непустую строку.
    #[error("Некорректная маска исключения: {0:?}")]
    InvalidPattern(String),
    /// Не удалось скомпилировать набор масок.
    #[error("Ошибка маски исключения: {0}")]
    Glob(#[from] globset::Error),
    /// Не удалось прочитать или канонизировать корень.
    #[error("failed to inspect source root {path}: {source}")]
    Root {
        /// Путь корня.
        path: PathBuf,
        /// Исходная ошибка filesystem.
        #[source]
        source: io::Error,
    },
    /// Корень существует, но не является каталогом.
    #[error("source root is not a directory: {0}")]
    NotDirectory(PathBuf),
    /// Путь события находится вне наблюдаемого корня.
    #[error("path is outside its source root: {0}")]
    OutsideRoot(PathBuf),
    /// Модель поддерживает только UTF-8 относительные пути.
    #[error("source path is not valid UTF-8: {0}")]
    NonUtf8Path(PathBuf),
    /// Относительный путь нарушает инварианты доменной модели.
    #[error(transparent)]
    InvalidRelativePath(#[from] RelativePathError),
    /// Traversal или чтение ignore-файла завершились ошибкой.
    #[error(transparent)]
    Ignore(#[from] ignore::Error),
    /// Не удалось прочитать содержимое файла.
    #[error("failed to read source file {path}: {source}")]
    Read {
        /// Абсолютный путь файла.
        path: PathBuf,
        /// Исходная ошибка filesystem.
        #[source]
        source: io::Error,
    },
    /// Не удалось получить metadata файла.
    #[error("failed to read source metadata {path}: {source}")]
    Metadata {
        /// Абсолютный путь файла.
        path: PathBuf,
        /// Исходная ошибка filesystem.
        #[source]
        source: io::Error,
    },
    /// Ошибка создания watcher или асинхронного события watcher.
    #[error(transparent)]
    Watch(#[from] notify::Error),
    /// Поколение было отменено до завершения операции.
    #[error("scan generation {generation} was cancelled")]
    Cancelled {
        /// Отменённое поколение.
        generation: u64,
    },
    /// Результат устарел после запуска более нового поколения.
    #[error("scan generation {generation} is stale; current generation is {current}")]
    StaleGeneration {
        /// Поколение завершившейся операции.
        generation: u64,
        /// Актуальное поколение tracker.
        current: u64,
    },
    /// Монотонный номер поколения исчерпан.
    #[error("scan generation counter is exhausted")]
    GenerationExhausted,
}
