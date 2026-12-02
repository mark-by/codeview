use std::{collections::BTreeMap, time::SystemTime};

use bytes::Bytes;
use codeview_model::{DocumentRevision, FileId, RelativePath};

/// Filesystem metadata, достаточная для tree map и быстрой проверки кандидата.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMetadata {
    id: FileId,
    size: u64,
    modified: Option<SystemTime>,
}

impl FileMetadata {
    pub(crate) const fn new(id: FileId, size: u64, modified: Option<SystemTime>) -> Self {
        Self { id, size, modified }
    }

    /// Возвращает стабильную identity файла.
    pub const fn id(&self) -> &FileId {
        &self.id
    }

    /// Возвращает размер файла в байтах на момент чтения metadata.
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// Возвращает mtime, если filesystem его предоставляет.
    pub const fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
}

/// Файл графа, его metadata и content-based ревизия.
/// Содержимое двоичного ресурса может не быть текстом UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    metadata: FileMetadata,
    revision: DocumentRevision,
    content: Bytes,
}

impl SourceFile {
    pub(crate) fn new(metadata: FileMetadata, content: Bytes) -> Self {
        let revision = DocumentRevision::from_content(&content);
        Self {
            metadata,
            revision,
            content,
        }
    }

    /// Возвращает filesystem metadata файла.
    pub const fn metadata(&self) -> &FileMetadata {
        &self.metadata
    }

    /// Возвращает fingerprint содержимого как ревизию документа.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Возвращает неизменяемый буфер содержимого без копирования.
    pub const fn content(&self) -> &Bytes {
        &self.content
    }
}

/// Тип точечного изменения source snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SourceChangeKind {
    /// Файла не было в предыдущем snapshot.
    Added,
    /// Content fingerprint существующего файла изменился.
    Updated,
    /// Файл исчез или стал игнорируемым.
    Removed,
}

/// Одно атомарно применённое изменение source snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceChange {
    file: FileId,
    kind: SourceChangeKind,
    revision: Option<DocumentRevision>,
}

impl SourceChange {
    pub(crate) const fn new(
        file: FileId,
        kind: SourceChangeKind,
        revision: Option<DocumentRevision>,
    ) -> Self {
        Self {
            file,
            kind,
            revision,
        }
    }

    /// Возвращает identity затронутого файла.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Возвращает тип изменения.
    pub const fn kind(&self) -> SourceChangeKind {
        self.kind
    }

    /// Возвращает новую ревизию или `None` для удаления.
    pub const fn revision(&self) -> Option<DocumentRevision> {
        self.revision
    }
}

/// Согласованный снимок файлов графа кода (не полный инвентарь tree map).
#[derive(Debug, Clone, Default)]
pub struct SourceSnapshot {
    files: BTreeMap<RelativePath, SourceFile>,
}

impl SourceSnapshot {
    pub(crate) const fn from_files(files: BTreeMap<RelativePath, SourceFile>) -> Self {
        Self { files }
    }

    /// Возвращает файл по нормализованному относительному пути.
    pub fn get(&self, path: &RelativePath) -> Option<&SourceFile> {
        self.files.get(path)
    }

    /// Перечисляет файлы в детерминированном лексикографическом порядке.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &SourceFile> {
        self.files.values()
    }

    /// Возвращает число файлов в snapshot.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Сообщает, содержит ли snapshot хотя бы один файл.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}
