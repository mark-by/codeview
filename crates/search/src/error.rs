use codeview_model::FileId;
use thiserror::Error;

/// Ошибка выбранного файла или применения изменений source snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum SearchError {
    /// Identity отсутствует в актуальном индексе.
    #[error("file is not present in the search index: {0:?}")]
    UnknownFile(FileId),
    /// Изменение добавления или обновления не имеет файла в переданном snapshot.
    #[error("changed file is absent from the source snapshot: {0:?}")]
    MissingChangedFile(FileId),
    /// Snapshot содержит другую identity или ревизию для изменённого файла.
    #[error("source snapshot is inconsistent with the change for file: {0:?}")]
    InconsistentSnapshot(FileId),
    /// Literal search поддерживает только UTF-8 исходники.
    #[error("selected source file is not valid UTF-8: {0:?}")]
    NonUtf8(FileId),
    /// Доменные `ByteOffset` не представляют содержимое длиннее `u32::MAX`.
    #[error("selected source file exceeds the supported byte-offset range: {0:?}")]
    FileTooLarge(FileId),
    /// Новый вид source change требует явной поддержки в индексе.
    #[error("source change kind is not supported by the search index")]
    UnsupportedChange,
}
