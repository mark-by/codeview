use std::{ops::Range, sync::Arc};

use codeview_model::FileId;

use crate::canvas::diff::{Comparison, DiffHunk, DiffOptions, DiffRows};

mod palette;
mod syntax;
mod visual_rows;

pub(super) use crate::canvas::palette::code_paper;
pub(super) use visual_rows::TEXT_CELLS;

/// Класс лексера с индексом цвета в палитре.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyntaxClass(pub(crate) u8);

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
#[non_exhaustive]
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

    pub(super) fn from_class(text: impl Into<Arc<str>>, class: SyntaxClass) -> Self {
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

    pub(super) const fn class(&self) -> SyntaxClass {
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

    pub(crate) fn fragment_text(&self) -> Arc<str> {
        match self.spans() {
            [span] => Arc::clone(&span.text),
            spans => spans
                .iter()
                .map(SourceSpan::text)
                .collect::<String>()
                .into(),
        }
    }
}

/// Изменение существующей строки исходника относительно Git HEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineChange {
    /// Новая строка без соответствия в HEAD.
    Added,
    /// Строка, заменившая строку из HEAD.
    Modified,
}

/// Подготовленные строки карточки исходника. Для открытого файла это весь текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceExcerpt {
    lines: Box<[SourceLine]>,
    visual_rows: Box<[visual_rows::Row]>,
    line_offsets: Box<[usize]>,
    changes: Box<[(Range<usize>, LineChange)]>,
    change_counts: (usize, usize),
    new_file: bool,
    comparison: Option<Arc<Comparison>>,
    pub(crate) blocks: Box<[crate::CodeBlock]>,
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
        let mut excerpt = Self::from_lines(syntax::highlight(source, path));
        excerpt.line_offsets = std::iter::once(0)
            .chain(
                source
                    .match_indices('\n')
                    .map(|(index, _)| index.saturating_add(1)),
            )
            .take(excerpt.lines.len())
            .chain(std::iter::once(source.len()))
            .collect();
        excerpt
    }

    /// Принимает уже классифицированные строки из анализатора.
    pub fn from_lines(lines: Vec<SourceLine>) -> Self {
        let mut visual_rows = Vec::with_capacity(lines.len());
        for (line, source) in lines.iter().enumerate() {
            visual_rows::append(&mut visual_rows, line, source);
        }
        Self {
            lines: lines.into(),
            visual_rows: visual_rows.into(),
            line_offsets: Box::default(),
            changes: Box::default(),
            change_counts: (0, 0),
            new_file: false,
            comparison: None,
            blocks: Box::default(),
        }
    }

    /// Строки в порядке исходника.
    pub fn lines(&self) -> &[SourceLine] {
        &self.lines
    }

    /// Прикрепляет базовую версию и упорядоченные блоки изменений без строк контекста.
    #[must_use]
    pub fn with_diff(mut self, base: Option<Arc<str>>, hunks: Vec<DiffHunk>) -> Self {
        self.comparison = Some(Arc::new(Comparison::new(base, hunks)));
        self
    }

    /// Готовит строки сравнения в фоновом потоке вызывающей стороны.
    /// В режиме Changes без сворачивания карточка использует обычный исходник.
    pub fn project_diff(&self, file: &FileId, options: &DiffOptions) -> Option<DiffRows> {
        DiffRows::project(self, self.comparison.as_deref(), (file, options))
    }

    pub(crate) fn pages(&self, logical: usize) -> Range<usize> {
        let start = self.visual_rows.partition_point(|row| row.line < logical);
        let end = self.visual_rows.partition_point(|row| row.line <= logical);
        start..end
    }

    pub(crate) fn visual_row(&self, index: usize) -> Option<(usize, usize, &SourceLine)> {
        let entry = self.visual_rows.get(index)?;
        let (offset, line) = entry.continuation.as_ref().map_or_else(
            || self.lines.get(entry.line).map(|line| (0, line)),
            |(offset, line)| Some((*offset, line)),
        )?;
        Some((entry.line, offset, line))
    }

    /// Смещение начала логической строки в байтах UTF-8. Индекс строки начинается с нуля.
    /// Возвращает `None`, если строка вне исходника или смещения не были подготовлены.
    pub fn line_offset(&self, index: usize) -> Option<usize> {
        let (_, starts) = self.line_offsets.split_last()?;
        starts.get(index).copied()
    }

    // Двоичный поиск по готовым частям строки. Проверяем UTF-8 только в найденной части.
    pub(crate) fn page_for_byte(&self, row: usize, byte: usize) -> Option<usize> {
        let relative = byte.checked_sub(self.line_offset(row)?)?;
        let pages = self.pages(row);
        let page = self
            .visual_rows
            .get(pages.clone())?
            .partition_point(|entry| {
                entry
                    .continuation
                    .as_ref()
                    .is_none_or(|(offset, _)| *offset <= relative)
            })
            .checked_sub(1)?;
        let (_, offset, line) = self.visual_row(pages.start.checked_add(page)?)?;
        let mut local = relative.checked_sub(offset)?;
        for span in line.spans() {
            if local <= span.text().len() {
                return span.text().is_char_boundary(local).then_some(page);
            }
            local = local.saturating_sub(span.text().len());
        }
        // CR и LF не входят в отрисованный текст.
        Some(page)
    }

    /// Возвращает индекс первой строки диапазона с нуля, если диапазон входит в исходник.
    pub fn reference_row(&self, range: codeview_model::TextRange) -> Option<usize> {
        let (&end, starts) = self.line_offsets.split_last()?;
        let byte = range.start().get() as usize;
        if byte >= end || range.end().get() as usize > end {
            return None;
        }
        starts
            .partition_point(|&start| start <= byte)
            .checked_sub(1)
    }

    /// Задаёт счётчики добавленных и удалённых строк и признак нового файла.
    #[must_use]
    pub const fn with_change_counts(mut self, counts: (usize, usize), new_file: bool) -> Self {
        self.change_counts = counts;
        self.new_file = new_file;
        self
    }

    /// Возвращает число добавленных и удалённых строк относительно Git HEAD.
    pub const fn change_counts(&self) -> (usize, usize) {
        self.change_counts
    }

    /// Проверяет, отсутствовал ли файл в Git HEAD.
    pub const fn is_new_file(&self) -> bool {
        self.new_file
    }

    /// Заменяет метки строк. Диапазоны должны идти по порядку, без пересечений.
    #[must_use]
    pub fn with_line_change_runs(mut self, changes: Vec<(Range<usize>, LineChange)>) -> Self {
        let mut runs: Vec<(Range<usize>, LineChange)> = Vec::new();
        for (range, change) in changes {
            let end = range.end.min(self.lines.len());
            let start = runs
                .last()
                .map_or(range.start, |(previous, _)| range.start.max(previous.end));
            if start >= end {
                continue;
            }
            if let Some((previous, kind)) = runs.last_mut()
                && previous.end == start
                && *kind == change
            {
                previous.end = end;
            } else {
                runs.push((start..end, change));
            }
        }
        self.changes = runs.into_boxed_slice();
        self
    }

    /// Возвращает изменение строки по индексу от нуля, если она отмечена.
    pub fn line_change(&self, index: usize) -> Option<LineChange> {
        self.line_change_runs(index..index.saturating_add(1))
            .next()
            .map(|(_, change)| change)
    }

    pub(crate) fn line_change_runs(
        &self,
        rows: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, LineChange)> + '_ {
        let start = self
            .changes
            .partition_point(|(range, _)| range.end <= rows.start);
        self.changes
            .iter()
            .skip(start)
            .map_while(move |(range, change)| {
                let start = range.start.max(rows.start);
                let end = range.end.min(rows.end);
                (start < end).then_some((start..end, *change))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{LineChange, SourceExcerpt, SourceSpan, SyntaxClass, SyntaxRole};

    #[test]
    fn references_use_only_rows_with_known_document_offsets() {
        use codeview_model::{ByteOffset, TextRange};

        let range =
            |start, end| TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
        let excerpt = SourceExcerpt::for_path("猫\r\nb\n", "a.md");
        assert_eq!(excerpt.reference_row(range(5, 6)), Some(1));
        assert_eq!(excerpt.reference_row(range(6, 8)), None);
        assert_eq!(excerpt.reference_row(range(7, 7)), None);
        assert_eq!(excerpt.line_offset(2), None);
        let unlocated = SourceExcerpt::from_lines(excerpt.lines().to_vec());
        assert_eq!(unlocated.reference_row(range(0, 1)), None);
    }

    #[test]
    fn wrapped_rows_keep_utf8_offsets_tab_stops_and_change_ranges() {
        let line = format!("{}\t猫 value {}", " ".repeat(97), "z".repeat(98));
        let text = format!("head\r\n{line}\r\nend");
        let source =
            SourceExcerpt::new(&text).with_line_change_runs(vec![(1..2, LineChange::Modified)]);
        let rows: Vec<_> = (0..source.lines().len())
            .flat_map(|line| source.pages(line))
            .map(|index| {
                let (logical, offset, row) = source.visual_row(index).expect("prepared row");
                let text: String = row.spans().iter().map(SourceSpan::text).collect();
                (logical, offset, text)
            })
            .collect();
        assert_eq!(
            rows,
            [
                (0, 0, "head".to_owned()),
                (1, 0, format!("{}\t", " ".repeat(97))),
                (1, 98, format!("猫 value {}", "z".repeat(92))),
                (1, 200, "z".repeat(6)),
                (2, 0, "end".to_owned()),
            ]
        );
        assert_eq!(source.line_offset(2), Some(6 + line.len() + 2));
        assert_eq!(
            source.line_change_runs(0..3).collect::<Vec<_>>(),
            [(1..2, LineChange::Modified)]
        );
    }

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
