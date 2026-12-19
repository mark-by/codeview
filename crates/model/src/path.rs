use std::{fmt, path::PathBuf, str::FromStr, sync::Arc};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Нормализованный относительный путь файла внутри корня workspace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelativePath(Arc<str>);

impl RelativePath {
    /// Нормализует разделители и удаляет лишние текущие каталоги.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для пустого, абсолютного или выходящего за корень пути.
    pub fn new(value: &str) -> Result<Self, RelativePathError> {
        if value.contains('\0') {
            return Err(RelativePathError::Nul);
        }
        let portable = value.replace('\\', "/");
        if portable.starts_with('/') || has_windows_drive_prefix(&portable) {
            return Err(RelativePathError::Absolute);
        }

        let mut segments = Vec::new();
        for segment in portable.split('/') {
            match segment {
                "" | "." => {}
                ".." => return Err(RelativePathError::ParentDirectory),
                segment => segments.push(segment),
            }
        }
        if segments.is_empty() {
            return Err(RelativePathError::Empty);
        }
        Ok(Self(segments.join("/").into()))
    }

    /// Возвращает путь с разделителями `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Присоединяет относительный путь к переданному корню без filesystem I/O.
    pub fn resolve(&self, root: &std::path::Path) -> PathBuf {
        root.join(self.as_str())
    }
}

impl fmt::Display for RelativePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl TryFrom<String> for RelativePath {
    type Error = RelativePathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl FromStr for RelativePath {
    type Err = RelativePathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl From<RelativePath> for String {
    fn from(path: RelativePath) -> Self {
        path.as_str().to_owned()
    }
}

/// Ошибка построения нормализованного относительного пути.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RelativePathError {
    /// Путь не содержит ни одного сегмента.
    #[error("relative path is empty")]
    Empty,
    /// Абсолютный путь не может идентифицировать файл внутри корня.
    #[error("relative path must not be absolute")]
    Absolute,
    /// Родительский каталог может вывести путь за пределы корня.
    #[error("relative path must not contain a parent directory")]
    ParentDirectory,
    /// NUL недопустим в путях поддерживаемых filesystem.
    #[error("relative path must not contain NUL")]
    Nul,
}

fn has_windows_drive_prefix(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic()
    )
}
