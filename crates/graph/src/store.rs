use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use codeview_model::{DependencyRecord, DependencyTarget, FileId, GraphRevision};
use thiserror::Error;

use crate::{ByteSize, EdgeId};

/// Метаданные файла и полный набор наблюдений статического анализатора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGraph {
    size: ByteSize,
    edges: BTreeMap<u32, DependencyRecord>,
}

impl FileGraph {
    /// Принимает размер и зависимости по стабильным ключам анализатора внутри файла.
    pub const fn new(size: ByteSize, edges: BTreeMap<u32, DependencyRecord>) -> Self {
        Self { size, edges }
    }

    /// Возвращает размер на диске.
    pub const fn size(&self) -> ByteSize {
        self.size
    }

    /// Возвращает зависимости по стабильным локальным ключам.
    pub const fn edges(&self) -> &BTreeMap<u32, DependencyRecord> {
        &self.edges
    }
}

/// Пакет замен и удалений файлов; для каждого файла действует последнее изменение.
#[derive(Debug, Default, Clone)]
pub struct GraphDelta(BTreeMap<FileId, Option<FileGraph>>);

impl GraphDelta {
    /// Записывает полный новый набор метаданных и зависимостей файла.
    pub fn set_file(&mut self, file: FileId, content: FileGraph) {
        self.0.insert(file, Some(content));
    }

    /// Удаляет файл и его исходящие зависимости.
    pub fn remove_file(&mut self, file: FileId) {
        self.0.insert(file, None);
    }
}

/// Причина отклонения атомарного пакета.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphError {
    /// Пакет рассчитан на другую ревизию графа.
    #[error("graph delta has stale base revision")]
    StaleRevision,
    /// Запись зависимости указывает на другой исходный файл.
    #[error("dependency source differs from its owning file: {0:?}")]
    MismatchedSource(EdgeId),
    /// Невозможно выделить следующую ревизию.
    #[error("graph revision exhausted")]
    RevisionExhausted,
}

/// Владелец исходного графа и обратных индексов в одной ревизии.
#[derive(Debug, Default)]
pub struct StaticGraph {
    revision: GraphRevision,
    files: BTreeMap<FileId, FileGraph>,
    incoming: BTreeMap<FileId, BTreeSet<EdgeId>>,
    unresolved: BTreeMap<String, BTreeSet<EdgeId>>,
}

impl StaticGraph {
    /// Номер последней принятой версии графа.
    pub const fn revision(&self) -> GraphRevision {
        self.revision
    }

    /// Возвращает файлы в порядке идентификаторов.
    pub const fn files(&self) -> &BTreeMap<FileId, FileGraph> {
        &self.files
    }

    /// Разыменовывает исходный идентификатор зависимости.
    pub fn edge(&self, id: &EdgeId) -> Option<&DependencyRecord> {
        self.files.get(id.source())?.edges.get(&id.local())
    }

    /// Возвращает входящие зависимости, даже если целевой файл ещё не загружен.
    pub fn dependents(&self, target: &FileId) -> impl Iterator<Item = &EdgeId> {
        self.incoming.get(target).into_iter().flatten()
    }

    /// Находит кандидатов на повторное разрешение по исходному имени.
    pub fn unresolved(&self, specifier: &str) -> impl Iterator<Item = &EdgeId> {
        self.unresolved.get(specifier).into_iter().flatten()
    }

    /// Применяет пакет по ожидаемой ревизии без обхода неизменённых файлов.
    /// Пакет без изменений не увеличивает ревизию. Ссылки на удалённые цели
    /// остаются в исходных наблюдениях до повторного разрешения анализатором.
    ///
    /// # Errors
    ///
    /// Отклоняет устаревший пакет, несовпадающий источник записи и переполнение ревизии.
    pub fn apply(
        &mut self,
        base: GraphRevision,
        mut delta: GraphDelta,
    ) -> Result<GraphRevision, GraphError> {
        if base != self.revision {
            return Err(GraphError::StaleRevision);
        }
        delta
            .0
            .retain(|file, next| self.files.get(file) != next.as_ref());
        if delta.0.is_empty() {
            return Ok(base);
        }
        let revision = base.checked_next().ok_or(GraphError::RevisionExhausted)?;
        validate_sources(&delta)?;
        for (file, next) in delta.0 {
            self.replace_file(file, next);
        }
        self.revision = revision;
        Ok(revision)
    }

    fn replace_file(&mut self, file: FileId, next: Option<FileGraph>) {
        if let Some(old) = self.files.remove(&file) {
            for (local, record) in old.edges {
                self.remove_index(&EdgeId::new(file.clone(), local), &record);
            }
        }
        if let Some(content) = next {
            for (&local, record) in &content.edges {
                self.insert_index(EdgeId::new(file.clone(), local), record);
            }
            self.files.insert(file, content);
        }
    }

    fn remove_index(&mut self, id: &EdgeId, record: &DependencyRecord) {
        match record.target() {
            DependencyTarget::Resolved(target) => unindex(&mut self.incoming, target, id),
            DependencyTarget::Unresolved => unindex(&mut self.unresolved, record.specifier(), id),
            DependencyTarget::External => {}
        }
    }

    fn insert_index(&mut self, id: EdgeId, record: &DependencyRecord) {
        match record.target() {
            DependencyTarget::Resolved(target) => self.incoming.entry(target.clone()).or_default(),
            DependencyTarget::Unresolved => self
                .unresolved
                .entry(record.specifier().to_owned())
                .or_default(),
            DependencyTarget::External => return,
        }
        .insert(id);
    }
}

fn validate_sources(delta: &GraphDelta) -> Result<(), GraphError> {
    for (file, content) in &delta.0 {
        if let Some(content) = content {
            for (&local, record) in &content.edges {
                if record.source() != file {
                    return Err(GraphError::MismatchedSource(EdgeId::new(
                        file.clone(),
                        local,
                    )));
                }
            }
        }
    }
    Ok(())
}

fn unindex<K, Q>(index: &mut BTreeMap<K, BTreeSet<EdgeId>>, key: &Q, id: &EdgeId)
where
    K: Ord,
    Q: Ord + ToOwned<Owned = K> + ?Sized,
{
    if let Entry::Occupied(mut entry) = index.entry(key.to_owned()) {
        entry.get_mut().remove(id);
        if entry.get().is_empty() {
            entry.remove_entry();
        }
    }
}
