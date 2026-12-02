use codeview_model::{ByteOffset, FileId, QueryId, RootRevision};

use crate::QueryKind;

/// Файл, byte offset и вид symbol query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTarget {
    pub(crate) file: FileId,
    pub(crate) offset: ByteOffset,
    pub(crate) kind: QueryKind,
}

impl QueryTarget {
    /// Создаёт цель запроса в координатах доменной модели.
    pub const fn new(file: FileId, offset: ByteOffset, kind: QueryKind) -> Self {
        Self { file, offset, kind }
    }

    /// Возвращает файл выбранного символа.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Возвращает byte offset выбранного символа.
    pub const fn offset(&self) -> ByteOffset {
        self.offset
    }

    /// Возвращает вид запроса.
    pub const fn kind(&self) -> QueryKind {
        self.kind
    }
}

/// Запрос с стабильным ID и ожидаемой ревизией корня.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolQuery {
    pub(crate) id: QueryId,
    pub(crate) target: QueryTarget,
    pub(crate) root_revision: RootRevision,
}

impl SymbolQuery {
    /// Создаёт revision-tagged запрос выбранного символа.
    pub const fn new(id: QueryId, target: QueryTarget, root_revision: RootRevision) -> Self {
        Self {
            id,
            target,
            root_revision,
        }
    }

    /// Возвращает идентификатор, который будет сохранён в ответе.
    pub const fn query_id(&self) -> QueryId {
        self.id
    }

    /// Возвращает файл, offset и вид запроса.
    pub const fn target(&self) -> &QueryTarget {
        &self.target
    }

    /// Возвращает ожидаемую ревизию корня.
    pub const fn root_revision(&self) -> RootRevision {
        self.root_revision
    }

    /// Создаёт копию запроса с другим byte offset.
    #[must_use]
    pub const fn with_offset(mut self, offset: ByteOffset) -> Self {
        self.target.offset = offset;
        self
    }
}
