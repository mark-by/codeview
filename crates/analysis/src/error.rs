use std::str::Utf8Error;

use codeview_model::{EmptySymbolPath, FileId, InvalidTextRange, TextRange};
use thiserror::Error;

use crate::Language;

/// Ошибка инициализации или выполнения анализатора до получения delta.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AnalysisError {
    /// Tree-sitter отклонил выбранную грамматику.
    #[error("failed to initialize {language:?} grammar")]
    Grammar {
        /// Язык, грамматика которого не загрузилась.
        language: Language,
        /// Исходная ошибка Tree-sitter.
        #[source]
        source: tree_sitter::LanguageError,
    },
    /// Parser не вернул дерево, например после внешней отмены.
    #[error("parser returned no tree for {file:?}")]
    ParseUnavailable {
        /// Файл, для которого отсутствует дерево.
        file: FileId,
    },
    /// Парсер Markdown не смог построить дерево.
    #[error("could not parse Markdown: {0}")]
    MarkdownParse(markdown::message::Message),
    /// Вход нельзя передать анализатору другого языка.
    #[error("analyzer for {expected:?} received {actual:?} input")]
    LanguageMismatch {
        /// Язык владельца parser.
        expected: Language,
        /// Язык входного документа.
        actual: Language,
    },
    /// Реестр не содержит запрошенный анализатор.
    #[error("analyzer for {language:?} is not registered")]
    AnalyzerNotRegistered {
        /// Отсутствующий язык.
        language: Language,
    },
}

/// Ошибка части extraction, не отбрасывающая остальные результаты файла.
#[derive(Debug, Clone, Error)]
#[non_exhaustive]
pub enum ExtractionError {
    /// Грамматика создала ERROR или missing node.
    #[error("syntax error at {range:?}")]
    Syntax {
        /// Диапазон ошибочного синтаксического узла.
        range: TextRange,
    },
    /// Смещение Tree-sitter нельзя представить доменным `ByteOffset`.
    #[error("source byte offset {offset} exceeds u32")]
    OffsetOverflow {
        /// Исходное смещение в байтах.
        offset: usize,
    },
    /// Tree-sitter вернул диапазон с нарушенным порядком границ.
    #[error("invalid source range")]
    InvalidRange(#[from] InvalidTextRange),
    /// Объявление не смогло сформировать стабильный `SymbolId`.
    #[error("invalid symbol outline")]
    InvalidSymbol(#[from] EmptySymbolPath),
    /// Узел объявления не содержит непустого имени.
    #[error("symbol at {range:?} has no name")]
    MissingSymbolName {
        /// Диапазон объявления.
        range: TextRange,
    },
    /// Импорт не содержит поддерживаемого строкового literal.
    #[error("dependency at {range:?} has no valid literal")]
    MalformedDependency {
        /// Диапазон импорта или literal.
        range: TextRange,
    },
    /// Байты узла не образуют корректный UTF-8.
    #[error("source node text is not UTF-8")]
    TextEncoding(#[from] Utf8Error),
}
