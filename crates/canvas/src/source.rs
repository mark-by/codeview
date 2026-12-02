use std::sync::Arc;

mod palette;
mod syntax;

pub(crate) use crate::palette::code_paper;

/// Нативный класс лексера; номера совпадают с индексами палитры Code Canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SyntaxClass(pub(crate) u8);

impl SyntaxClass {
    pub(crate) const PLAIN: Self = Self(0);
    pub(crate) const KEYWORD: Self = Self(1);
    pub(crate) const STRING: Self = Self(2);
    pub(crate) const COMMENT: Self = Self(3);
    pub(crate) const NUMBER: Self = Self(4);
    pub(crate) const DECLARATION: Self = Self(5);
    pub(crate) const FUNCTION: Self = Self(6);
    pub(crate) const MACRO: Self = Self(8);

    pub(crate) const fn from_role(role: SyntaxRole) -> Self {
        match role {
            SyntaxRole::Plain => Self::PLAIN,
            SyntaxRole::Keyword => Self::KEYWORD,
            SyntaxRole::String => Self::STRING,
            SyntaxRole::Comment => Self::COMMENT,
            SyntaxRole::Number => Self::NUMBER,
        }
    }

    pub(crate) const fn role(self) -> SyntaxRole {
        match self.0 {
            1 | 5 => SyntaxRole::Keyword,
            2 => SyntaxRole::String,
            3 => SyntaxRole::Comment,
            4 => SyntaxRole::Number,
            _ => SyntaxRole::Plain,
        }
    }

    pub(crate) const fn index(self) -> u8 {
        self.0
    }
}

/// Семантическая роль фрагмента исходной строки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxRole {
    /// Обычный исходный текст.
    Plain,
    /// Ключевое слово или примитивный тип.
    Keyword,
    /// Строковый или символьный литерал.
    String,
    /// Комментарий.
    Comment,
    /// Числовой литерал.
    Number,
}

/// Один непрерывный фрагмент с единым нативным синтаксическим классом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpan {
    text: Arc<str>,
    class: SyntaxClass,
}

impl SourceSpan {
    /// Создаёт классифицированный фрагмент без дополнительной проверки.
    pub fn new(text: impl Into<Arc<str>>, role: SyntaxRole) -> Self {
        Self {
            text: text.into(),
            class: SyntaxClass::from_role(role),
        }
    }

    pub(crate) fn from_class(text: impl Into<Arc<str>>, class: SyntaxClass) -> Self {
        Self {
            text: text.into(),
            class,
        }
    }

    /// Текст фрагмента без изменения исходных пробелов.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Совместимая семантическая роль для consumers без поддержки всех классов.
    pub const fn role(&self) -> SyntaxRole {
        self.class.role()
    }

    /// Номер нативного класса до ограничения индекса палитры.
    pub const fn class_index(&self) -> u8 {
        self.class.index()
    }

    pub(crate) const fn class(&self) -> SyntaxClass {
        self.class
    }
}

/// Строка, разбитая на синтаксические фрагменты.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    spans: Box<[SourceSpan]>,
}

impl SourceLine {
    /// Создаёт строку из классифицированных фрагментов.
    pub fn new(spans: Vec<SourceSpan>) -> Self {
        Self {
            spans: spans.into_boxed_slice(),
        }
    }

    /// Фрагменты в исходном порядке.
    pub fn spans(&self) -> &[SourceSpan] {
        &self.spans
    }
}

/// Изменение существующей строки исходника относительно Git HEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineChange {
    /// Новая строка без соответствия в HEAD.
    Added,
    /// Строка, заменившая строку из HEAD.
    Modified,
}

/// Лениво переданный вызывающей стороной фрагмент исходника для code card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceExcerpt {
    lines: Box<[SourceLine]>,
    changes: Box<[Option<LineChange>]>,
}

impl SourceExcerpt {
    /// Выполняет лексическую подсветку в общем режиме без учёта имени файла.
    pub fn new(source: &str) -> Self {
        Self::highlighted(source, None)
    }

    /// Выполняет лексическую подсветку с профилем, выбранным по расширению файла.
    pub fn for_path(source: &str, path: &str) -> Self {
        Self::highlighted(source, Some(path))
    }

    fn highlighted(source: &str, path: Option<&str>) -> Self {
        Self::from_lines(syntax::highlight(source, path))
    }

    /// Принимает уже классифицированные строки из анализатора.
    pub fn from_lines(lines: Vec<SourceLine>) -> Self {
        Self {
            lines: lines.into(),
            changes: Box::default(),
        }
    }

    /// Строки в порядке исходника.
    pub fn lines(&self) -> &[SourceLine] {
        &self.lines
    }

    /// Заменяет метки строк. Индексы вне фрагмента игнорируются.
    #[must_use]
    pub fn with_line_changes(
        mut self,
        changes: impl IntoIterator<Item = (usize, LineChange)>,
    ) -> Self {
        self.changes = Box::default();
        for (index, change) in changes {
            if index < self.lines.len() {
                if self.changes.is_empty() {
                    self.changes = vec![None; self.lines.len()].into_boxed_slice();
                }
                if let Some(row) = self.changes.get_mut(index) {
                    *row = Some(change);
                }
            }
        }
        self
    }

    /// Возвращает изменение строки по индексу от нуля, если она отмечена.
    pub fn line_change(&self, index: usize) -> Option<LineChange> {
        self.changes.get(index).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceSpan, SyntaxClass, SyntaxRole};

    #[test]
    fn supplied_roles_and_native_classes_keep_compatible_semantic_roles() {
        for role in [
            SyntaxRole::Plain,
            SyntaxRole::Keyword,
            SyntaxRole::String,
            SyntaxRole::Comment,
            SyntaxRole::Number,
        ] {
            assert_eq!(SourceSpan::new("x", role).role(), role);
        }
        assert_eq!(SyntaxClass::DECLARATION.role(), SyntaxRole::Keyword);
        assert_eq!(SyntaxClass::FUNCTION.role(), SyntaxRole::Plain);
        assert_eq!(SyntaxClass::MACRO.role(), SyntaxRole::Plain);
    }
}
