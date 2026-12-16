use std::collections::{HashMap, HashSet};

use codeview_model::{
    DependencyKind, DependencyRecord, DependencyTarget, DocumentRevision, FileId, SymbolId,
    TextRange,
};

use super::{AnalysisInput, ExtractionError, Language, languages::rust::Surface};

/// Семантический вид объявления в symbol outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SymbolKind {
    /// Функция.
    Function,
    /// Метод типа.
    Method,
    /// Класс.
    Class,
    /// Структура.
    Struct,
    /// Перечисление.
    Enum,
    /// Trait Rust.
    Trait,
    /// Интерфейс.
    Interface,
    /// Псевдоним типа.
    TypeAlias,
    /// Именованное объявление типа.
    Type,
    /// Модуль.
    Module,
    /// Пространство имён.
    Namespace,
}

impl SymbolKind {
    /// Функция или метод, в том числе без реализации.
    pub const fn is_callable(self) -> bool {
        matches!(self, Self::Function | Self::Method)
    }
}

/// Синтаксическое объявление, включая блоки `impl` без собственного `SymbolId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymbolBlock {
    range: TextRange,
    name_range: TextRange,
    kind: SymbolKind,
    body_range: Option<TextRange>,
}

impl SymbolBlock {
    pub(crate) const fn new(
        (range, name_range): (TextRange, TextRange),
        kind: SymbolKind,
        body_range: Option<TextRange>,
    ) -> Self {
        Self {
            range,
            name_range,
            kind,
            body_range,
        }
    }

    /// Диапазон всего объявления в байтах UTF-8.
    pub const fn range(&self) -> TextRange {
        self.range
    }

    /// Диапазон имени. Для `impl` это имя целевого типа без пути и параметров.
    pub const fn name_range(&self) -> TextRange {
        self.name_range
    }

    /// Диапазон узла тела функции или метода в байтах UTF-8, включая скобки блока.
    pub const fn body_range(&self) -> Option<TextRange> {
        self.body_range
    }

    /// Вид объявления. Блок `impl` имеет вид [`SymbolKind::Type`].
    pub const fn kind(&self) -> SymbolKind {
        self.kind
    }
}

/// Одно именованное объявление со стабильным иерархическим `SymbolId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolOutline {
    id: SymbolId,
    kind: SymbolKind,
    range: TextRange,
}

impl SymbolOutline {
    /// Создаёт элемент outline из доменной identity и диапазона объявления.
    pub const fn new(id: SymbolId, kind: SymbolKind, range: TextRange) -> Self {
        Self { id, kind, range }
    }

    /// Возвращает стабильную identity объявления.
    pub const fn id(&self) -> &SymbolId {
        &self.id
    }

    /// Возвращает вид объявления.
    pub const fn kind(&self) -> SymbolKind {
        self.kind
    }

    /// Возвращает диапазон всего объявления.
    pub const fn range(&self) -> TextRange {
        self.range
    }
}

/// Полная замена результата анализа одной ревизии файла.
#[derive(Debug, Clone)]
pub struct AnalysisDelta {
    file: FileId,
    language: Language,
    revision: DocumentRevision,
    symbols: Box<[SymbolOutline]>,
    symbol_blocks: Box<[SymbolBlock]>,
    dependencies: Box<[DependencyRecord]>,
    errors: Box<[ExtractionError]>,
    python_members: HashMap<TextRange, Vec<String>>,
    pub(crate) exact_paths: HashSet<TextRange>,
    pub(super) rust_surface: Surface,
}

impl AnalysisDelta {
    pub(super) fn from_extraction(input: &AnalysisInput, extraction: Extraction) -> Self {
        Self {
            file: input.file().clone(),
            language: input.language(),
            revision: input.revision(),
            symbols: extraction.symbols.into_boxed_slice(),
            symbol_blocks: extraction.symbol_blocks.into_boxed_slice(),
            dependencies: extraction.dependencies.into_boxed_slice(),
            errors: extraction.errors.into_boxed_slice(),
            python_members: extraction.python_members,
            exact_paths: extraction.exact_paths,
            rust_surface: extraction.rust_surface,
        }
    }

    /// Возвращает файл, результат которого заменяется целиком.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Возвращает язык применённой грамматики.
    pub const fn language(&self) -> Language {
        self.language
    }

    /// Возвращает ревизию исходного содержимого.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Возвращает извлечённые объявления.
    pub fn symbols(&self) -> &[SymbolOutline] {
        &self.symbols
    }

    /// Блоки в порядке обхода дерева: родитель перед вложенными объявлениями.
    pub fn symbol_blocks(&self) -> &[SymbolBlock] {
        &self.symbol_blocks
    }

    /// Возвращает все статические зависимости файла.
    pub fn dependencies(&self) -> &[DependencyRecord] {
        &self.dependencies
    }

    /// Возвращает ошибки extraction без потери остальных результатов.
    pub fn errors(&self) -> &[ExtractionError] {
        &self.errors
    }

    /// Возвращает только зависимости, ожидающие последующего разрешения.
    pub fn unresolved_references(&self) -> impl Iterator<Item = UnresolvedReference<'_>> {
        self.dependencies
            .iter()
            .filter(|record| matches!(record.target(), DependencyTarget::Unresolved))
            .map(UnresolvedReference::new)
    }

    pub(crate) fn python_members(&self, range: TextRange) -> &[String] {
        self.python_members.get(&range).map_or(&[], Vec::as_slice)
    }
}

/// Заимствованная dependency record для resolver и инвалидации unresolved imports.
#[derive(Debug, Clone, Copy)]
pub struct UnresolvedReference<'a> {
    dependency: &'a DependencyRecord,
}

impl<'a> UnresolvedReference<'a> {
    const fn new(dependency: &'a DependencyRecord) -> Self {
        Self { dependency }
    }

    /// Возвращает исходную запись без копирования.
    pub const fn dependency(self) -> &'a DependencyRecord {
        self.dependency
    }

    /// Возвращает файл, содержащий ссылку.
    pub const fn source(self) -> &'a FileId {
        self.dependency.source()
    }

    /// Возвращает specifier для правил разрешения языка.
    pub fn specifier(self) -> &'a str {
        self.dependency.specifier()
    }

    /// Возвращает синтаксическую роль ссылки.
    pub const fn kind(self) -> DependencyKind {
        self.dependency.kind()
    }

    /// Возвращает диапазон specifier.
    pub const fn range(self) -> TextRange {
        self.dependency.range()
    }
}

#[derive(Default)]
pub(super) struct Extraction {
    pub(crate) exact_paths: HashSet<TextRange>,
    pub(crate) symbols: Vec<SymbolOutline>,
    pub(crate) symbol_blocks: Vec<SymbolBlock>,
    pub(crate) dependencies: Vec<DependencyRecord>,
    pub(crate) errors: Vec<ExtractionError>,
    pub(crate) python_members: HashMap<TextRange, Vec<String>>,
    pub(crate) rust_surface: Surface,
}

impl Extraction {
    pub(crate) fn push_dependency(
        &mut self,
        input: &AnalysisInput,
        fact: (&str, DependencyKind, Result<TextRange, ExtractionError>),
    ) {
        let (specifier, kind, range) = fact;
        match range {
            Ok(range) => self.dependencies.push(
                DependencyRecord::new(input.file().clone(), specifier.to_owned(), range)
                    .with_kind(kind),
            ),
            Err(error) => self.errors.push(error),
        }
    }
}
