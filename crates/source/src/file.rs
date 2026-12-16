use std::{collections::BTreeMap, sync::Arc, time::SystemTime};

use bytes::Bytes;
use codeview_model::{DocumentRevision, FileId, RelativePath, RootId};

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
    pub(crate) fn is_code_member(path: &RelativePath, content: &[u8]) -> bool {
        match std::str::from_utf8(content) {
            Ok(_) => !content.contains(&0),
            // Сохраняем существующие узлы ресурсов и диагностику повреждённых
            // исходников; открытие dot-путей добавляет только текст.
            Err(_) => !path.as_str().split('/').any(|name| name.starts_with('.')),
        }
    }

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
    roots: BTreeMap<RootId, Arc<BTreeMap<RelativePath, SourceFile>>>,
}

impl SourceSnapshot {
    /// Строит снимок кода и полный инвентарь одного корня без доступа к диску.
    pub fn from_blobs(
        root: RootId,
        blobs: BTreeMap<RelativePath, Vec<u8>>,
    ) -> (Self, BTreeMap<FileId, u64>) {
        let mut files = BTreeMap::new();
        let mut inventory = BTreeMap::new();
        for (path, content) in blobs {
            let id = FileId::new(root, path.clone());
            let size = u64::try_from(content.len()).unwrap_or(u64::MAX);
            if SourceFile::is_code_member(&path, &content) {
                let metadata = FileMetadata::new(id.clone(), size, None);
                files.insert(path, SourceFile::new(metadata, Bytes::from(content)));
            }
            inventory.insert(id, size);
        }
        (Self::from_files(root, files), inventory)
    }

    pub(crate) fn root_files(&self, root: RootId) -> Option<&BTreeMap<RelativePath, SourceFile>> {
        self.roots.get(&root).map(AsRef::as_ref)
    }

    pub(crate) fn from_files(root: RootId, files: BTreeMap<RelativePath, SourceFile>) -> Self {
        Self {
            roots: BTreeMap::from([(root, Arc::new(files))]),
        }
    }

    /// Объединяет индексы корней без копирования файлов.
    ///
    /// # Errors
    /// Возвращает идентификатор первого повторного корня.
    pub fn combine<'a>(snapshots: impl IntoIterator<Item = &'a Self>) -> Result<Self, RootId> {
        let mut roots = BTreeMap::new();
        for snapshot in snapshots {
            for (&root, files) in &snapshot.roots {
                if roots.insert(root, Arc::clone(files)).is_some() {
                    return Err(root);
                }
            }
        }
        Ok(Self { roots })
    }

    /// Возвращает файл, только если путь однозначен во всём снимке.
    pub fn get(&self, path: &RelativePath) -> Option<&SourceFile> {
        let mut matches = self.roots.values().filter_map(|files| files.get(path));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    /// Ищет файл только в указанном корне.
    pub fn get_file(&self, file: &FileId) -> Option<&SourceFile> {
        self.roots.get(&file.root())?.get(file.path())
    }

    /// Перечисляет файлы по идентификатору корня и относительному пути.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &SourceFile> {
        Files {
            iter: self.roots.values().flat_map(|files| files.values()),
            remaining: self.len(),
        }
    }

    /// Возвращает число файлов в snapshot.
    pub fn len(&self) -> usize {
        self.roots.values().map(|files| files.len()).sum()
    }

    /// Сообщает, содержит ли snapshot хотя бы один файл.
    pub fn is_empty(&self) -> bool {
        self.roots.values().all(|files| files.is_empty())
    }
}

struct Files<I> {
    iter: I,
    remaining: usize,
}

impl<I: Iterator> Iterator for Files<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let file = self.iter.next()?;
        self.remaining = self.remaining.saturating_sub(1);
        Some(file)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl<I: Iterator> ExactSizeIterator for Files<I> {}
