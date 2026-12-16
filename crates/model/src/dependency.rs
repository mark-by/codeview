use serde::{Deserialize, Serialize};

use crate::{FileId, TextRange};

macro_rules! replacing_builder {
    ($method:ident, $field:ident, $type:ty, $summary:literal $(, $qualifier:ident)?) => {
        #[doc = $summary]
        #[must_use]
        pub $($qualifier)? fn $method(mut self, $field: $type) -> Self {
            self.$field = $field;
            self
        }
    };
}

/// Синтаксическая роль статической зависимости.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DependencyKind {
    /// Импорт модуля или пакета.
    Import,
    /// Текстовое или модульное включение исходника.
    Include,
    /// Объявление связи между модулями.
    Module,
    /// Ссылка на другой файл без семантики импорта.
    Reference,
}

/// Результат разрешения dependency specifier на момент анализа.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DependencyTarget {
    /// Specifier разрешён в файл открытого workspace.
    Resolved(FileId),
    /// Зависимость принадлежит внешнему пакету или стандартной библиотеке.
    External,
    /// Файл не найден; запись остаётся кандидатом на повторное разрешение.
    Unresolved,
}

impl DependencyTarget {
    /// Извлекает файл, если анализатор разрешил зависимость внутри проекта.
    pub fn into_file(self) -> Option<FileId> {
        match self {
            Self::Resolved(file) => Some(file),
            Self::External | Self::Unresolved => None,
        }
    }
}

/// Одно наблюдение зависимости в конкретной ревизии исходного файла.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DependencyRecord {
    source: FileId,
    specifier: String,
    kind: DependencyKind,
    target: DependencyTarget,
    range: TextRange,
    #[serde(default)]
    target_range: Option<TextRange>,
}

impl DependencyRecord {
    /// Создаёт unresolved import; builders уточняют kind и target.
    pub const fn new(source: FileId, specifier: String, range: TextRange) -> Self {
        Self {
            source,
            specifier,
            kind: DependencyKind::Import,
            target: DependencyTarget::Unresolved,
            range,
            target_range: None,
        }
    }

    replacing_builder!(
        with_kind,
        kind,
        DependencyKind,
        "Заменяет синтаксическую роль зависимости.",
        const
    );
    replacing_builder!(
        with_target,
        target,
        DependencyTarget,
        "Заменяет результат разрешения без изменения source и specifier."
    );
    replacing_builder!(
        with_target_range,
        target_range,
        Option<TextRange>,
        "Заменяет диапазон целевого объявления, если resolver его установил.",
        const
    );

    /// Возвращает файл, содержащий dependency specifier.
    pub const fn source(&self) -> &FileId {
        &self.source
    }

    /// Возвращает исходный specifier без предположений о языковой грамматике.
    pub fn specifier(&self) -> &str {
        &self.specifier
    }

    /// Возвращает синтаксическую роль зависимости.
    pub const fn kind(&self) -> DependencyKind {
        self.kind
    }

    /// Возвращает текущий результат разрешения.
    pub const fn target(&self) -> &DependencyTarget {
        &self.target
    }

    /// Возвращает файл или имя для повторного разрешения. Внешние зависимости не индексируются.
    pub fn workspace_target(&self) -> Option<Result<&FileId, &str>> {
        match &self.target {
            DependencyTarget::Resolved(file) => Some(Ok(file)),
            DependencyTarget::Unresolved => Some(Err(self.specifier())),
            DependencyTarget::External => None,
        }
    }

    /// Возвращает диапазон specifier в исходном файле.
    pub const fn range(&self) -> TextRange {
        self.range
    }

    /// Возвращает диапазон объявления в целевом файле, если он известен.
    pub const fn target_range(&self) -> Option<TextRange> {
        self.target_range
    }
}
