use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::{DocumentRevision, FileId};

/// Смещение в байтах от начала документа, а не строка или UTF-16 code unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ByteOffset(u32);

impl ByteOffset {
    /// Создаёт смещение из значения, проверенного адаптером документа.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Возвращает число байтов от начала документа.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Полуоткрытый диапазон байтов `[start, end)` в одном документе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "TextRangeParts")]
pub struct TextRange {
    start: ByteOffset,
    end: ByteOffset,
}

#[derive(Deserialize)]
struct TextRangeParts {
    start: ByteOffset,
    end: ByteOffset,
}

impl TryFrom<TextRangeParts> for TextRange {
    type Error = InvalidTextRange;

    fn try_from(parts: TextRangeParts) -> Result<Self, Self::Error> {
        Self::new(parts.start, parts.end)
    }
}

impl TextRange {
    /// Создаёт диапазон с неубывающими границами.
    ///
    /// # Errors
    ///
    /// Возвращает [`InvalidTextRange`], если конец предшествует началу.
    pub const fn new(start: ByteOffset, end: ByteOffset) -> Result<Self, InvalidTextRange> {
        if start.0 > end.0 {
            return Err(InvalidTextRange { start, end });
        }
        Ok(Self { start, end })
    }

    /// Возвращает начало диапазона.
    pub const fn start(self) -> ByteOffset {
        self.start
    }

    /// Возвращает конец диапазона.
    pub const fn end(self) -> ByteOffset {
        self.end
    }
}

/// Ошибка диапазона, у которого конец предшествует началу.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("text range end {end:?} precedes start {start:?}")]
pub struct InvalidTextRange {
    start: ByteOffset,
    end: ByteOffset,
}

/// Диапазон в файле, принадлежащем одному из корней workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Location {
    file: FileId,
    range: TextRange,
}

impl Location {
    /// Создаёт workspace location из typed identity и диапазона.
    pub const fn new(file: FileId, range: TextRange) -> Self {
        Self { file, range }
    }

    /// Возвращает файл workspace.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Возвращает диапазон внутри файла.
    pub const fn range(&self) -> TextRange {
        self.range
    }
}

/// Location вне корней workspace, идентифицированная абсолютным URI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExternalLocation {
    url: Url,
    range: TextRange,
    revision: DocumentRevision,
}

impl ExternalLocation {
    /// Связывает внешний URI и диапазон с ревизией исходного текста.
    pub const fn new(url: Url, range: TextRange, revision: DocumentRevision) -> Self {
        Self {
            url,
            range,
            revision,
        }
    }

    /// Возвращает абсолютный URI внешнего документа.
    pub const fn url(&self) -> &Url {
        &self.url
    }

    /// Возвращает диапазон внутри внешнего документа.
    pub const fn range(&self) -> TextRange {
        self.range
    }

    /// Возвращает ревизию текста, по которому вычислен диапазон.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }
}

/// Результат навигации, который сохраняет границу workspace и внешних URI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SourceLocation {
    /// Файл принадлежит открытому корню.
    Workspace(Location),
    /// Документ находится вне открытых корней.
    External(ExternalLocation),
}

impl SourceLocation {
    /// Возвращает позицию в рабочей области.
    ///
    /// # Errors
    /// Для внешнего документа возвращает его URI и диапазон вместо позиции в файле проекта.
    pub const fn workspace(&self) -> Result<&Location, &ExternalLocation> {
        match self {
            Self::Workspace(location) => Ok(location),
            Self::External(location) => Err(location),
        }
    }
}
