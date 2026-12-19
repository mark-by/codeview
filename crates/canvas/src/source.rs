use std::{ops::Range, sync::Arc};

use codeview_model::FileId;

use crate::canvas::diff::{Comparison, DiffHunk, DiffOptions, DiffRows};

mod lines;
mod palette;
mod syntax;
mod visual_rows;

pub(super) use crate::canvas::palette::code_paper;
pub use lines::{SourceLine, SpanRef, Spans};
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
    lines: Arc<[SourceLine]>,
    visual_rows: Arc<[visual_rows::Row]>,
    line_offsets: Arc<[usize]>,
    changes: Box<[(Range<usize>, LineChange)]>,
    change_counts: (usize, usize),
    new_file: bool,
    comparison: Option<Arc<Comparison>>,
    pub(crate) blocks: Box<[crate::CodeBlock]>,
}

impl SourceExcerpt {
    /// Выполняет лексическую подсветку в общем режиме без учёта имени файла.
    pub fn new(source: &str) -> Self {
        Self::highlighted(Arc::from(source), None)
    }

    /// Выполняет лексическую подсветку с профилем, выбранным по расширению файла.
    pub fn for_path(source: &str, path: &str) -> Self {
        Self::from_document(Arc::from(source), path)
    }

    /// Использует общий текст документа для всех строк подсветки.
    pub fn from_document(source: Arc<str>, path: &str) -> Self {
        Self::highlighted(source, Some(path))
    }

    fn highlighted(source: Arc<str>, path: Option<&str>) -> Self {
        let line_offsets = std::iter::once(0)
            .chain(
                source
                    .match_indices('\n')
                    .map(|(index, _)| index.saturating_add(1)),
            )
            .take_while(|&offset| offset < source.len())
            .chain(std::iter::once(source.len()))
            .collect();
        let mut excerpt = Self::from_lines(syntax::highlight(source, path));
        excerpt.line_offsets = line_offsets;
        excerpt
    }

    /// Принимает уже классифицированные строки из анализатора.
    pub fn from_lines(lines: Vec<SourceLine>) -> Self {
        let mut visual_rows = Vec::new();
        for (line, source) in lines.iter().enumerate() {
            visual_rows::append(&mut visual_rows, line, source);
        }
        Self {
            lines: lines.into(),
            visual_rows: visual_rows.into(),
            line_offsets: Arc::default(),
            changes: Box::default(),
            change_counts: (0, 0),
            new_file: false,
            comparison: None,
            blocks: Box::default(),
        }
    }

    /// Использует готовые строки и страницы без аннотаций Git и объявлений.
    #[must_use]
    pub fn without_annotations(&self) -> Self {
        Self {
            lines: Arc::clone(&self.lines),
            visual_rows: Arc::clone(&self.visual_rows),
            line_offsets: Arc::clone(&self.line_offsets),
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

    /// Общий буфер, из которого получены номера строк и смещения.
    pub fn document(&self) -> Option<&Arc<str>> {
        self.line_offsets.first()?;
        self.lines.first().map(SourceLine::document)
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
        self.project_diff_reusing_base((file, options), None)
    }

    pub(super) fn project_diff_reusing_base(
        &self,
        (file, options): (&FileId, &DiffOptions),
        previous: Option<(&Self, &DiffRows)>,
    ) -> Option<DiffRows> {
        let previous =
            previous.and_then(|(source, rows)| Some((source.comparison.as_deref()?, rows)));
        DiffRows::project(
            self,
            (self.comparison.as_deref(), previous),
            (file, options),
        )
    }

    pub(super) fn base_document(&self) -> Option<&str> {
        self.comparison.as_ref()?.base_document()
    }

    pub(super) fn pages(&self, logical: usize) -> visual_rows::Pages<'_> {
        let start = self.visual_rows.partition_point(|row| row.line < logical);
        let tail = self.visual_rows.get(start..).unwrap_or_default();
        let count = tail.partition_point(|row| row.line == logical);
        visual_rows::Pages::new(
            self.lines.get(logical),
            tail.get(..count).unwrap_or_default(),
        )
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
        let page = pages.page(relative);
        let (offset, line) = pages.get(page)?;
        let local = relative.checked_sub(offset)?;
        let text = line.text();
        // CR и LF не входят в отрисованный текст.
        (local > text.len() || text.is_char_boundary(local)).then_some(page)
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
    use super::{LineChange, SourceExcerpt, SourceLine, SourceSpan, SyntaxClass, SyntaxRole};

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
    fn boundary_and_empty_lines_keep_the_original_page() {
        let text = format!("\n{}\n{}猫", "x".repeat(100), "x".repeat(100));
        let source = SourceExcerpt::new(&text);
        let empty = source.pages(0).get(0).expect("пустая строка").1;
        assert!(empty.spans().is_empty());
        assert_eq!(empty.spans().len(), 0);
        let full = source.pages(1).get(0).expect("полная строка").1;
        assert!(std::ptr::eq(full, source.lines().get(1).unwrap()));
        assert_eq!(full.spans().len(), 1);
        assert!(source.pages(1).get(1).is_none());
        assert_eq!(source.page_for_byte(2, 202), Some(1));
        assert_eq!(source.page_for_byte(2, 203), None);
        assert_eq!(source.pages(3).len(), 0);
    }

    #[test]
    fn wrapped_fragments_share_document_text_and_keep_native_classes() {
        let name = "猫".repeat(205);
        let excerpt = SourceExcerpt::new(&format!("head\r\n{name}()"));
        let line = excerpt.lines().get(1).expect("строка функции");
        let pages = excerpt.pages(1);
        assert_eq!(pages.len(), 3);

        for (page, (offset, fragment)) in pages.iter().enumerate() {
            let start = page * 100 * '猫'.len_utf8();
            let end = if page == 2 {
                line.text().len()
            } else {
                start + 300
            };
            let expected = line.text().get(start..end).expect("диапазон страницы");
            assert_eq!(offset, start);
            assert!(std::ptr::eq(fragment.text(), expected));
            let classes = fragment.spans().map(super::SpanRef::class_index);
            assert!(classes.eq(if page == 2 { &[6, 0][..] } else { &[6] }.iter().copied()));
        }
    }

    #[test]
    fn source_line_handle_fits_two_machine_words() {
        assert!(size_of::<SourceLine>() <= 2 * size_of::<usize>());
    }

    #[test]
    fn wrapped_supplied_spans_skip_empty_runs_at_a_page_boundary() {
        let line = SourceLine::new(vec![
            SourceSpan::new("x".repeat(100), SyntaxRole::Keyword),
            SourceSpan::new("", SyntaxRole::String),
            SourceSpan::new("猫", SyntaxRole::Comment),
        ]);
        let excerpt = SourceExcerpt::from_lines(vec![line.clone()]);
        let pages = excerpt.pages(0);

        assert_eq!(line.spans().len(), 3);
        assert_eq!(pages.len(), 2);
        let (_, first) = pages.get(0).expect("первая страница");
        let (offset, second) = pages.get(1).expect("вторая страница");
        assert_eq!(offset, 100);
        assert!(std::ptr::eq(
            second.text(),
            line.text().get(offset..).expect("конец строки")
        ));
        assert!(
            first
                .spans()
                .map(super::SpanRef::role)
                .eq([SyntaxRole::Keyword])
        );
        assert!(
            second
                .spans()
                .map(super::SpanRef::role)
                .eq([SyntaxRole::Comment])
        );
    }

    #[test]
    fn without_annotations_shares_prepared_source_and_clears_metadata() {
        use codeview_model::{ByteOffset, TextRange};

        let text = format!("fn main() {{ {} }}\r\nend", "x".repeat(100));
        let range =
            |start, end| TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
        let prepared = SourceExcerpt::new(&text);
        let source = prepared
            .clone()
            .with_blocks([(range(0, 7), range(3, 7), true)])
            .with_line_change_runs(vec![(0..1, LineChange::Added)])
            .with_change_counts((1, 2), true)
            .with_diff(Some("base".into()), Vec::new());
        assert_eq!(source.blocks.len(), 1);
        assert!(source.comparison.is_some());

        let clean = source.without_annotations();

        assert_eq!(clean, prepared);
        assert!(std::ptr::eq(clean.lines(), source.lines()));
        assert!(std::ptr::eq(
            clean.visual_rows.as_ref(),
            source.visual_rows.as_ref()
        ));
        assert!(std::ptr::eq(
            clean.line_offsets.as_ref(),
            source.line_offsets.as_ref()
        ));
    }

    #[test]
    fn wrapped_rows_keep_utf8_offsets_tab_stops_and_change_ranges() {
        let line = format!("{}\t猫 value {}", " ".repeat(97), "z".repeat(98));
        let text = format!("head\r\n{line}\r\nend");
        let source =
            SourceExcerpt::new(&text).with_line_change_runs(vec![(1..2, LineChange::Modified)]);
        let rows: Vec<_> = (0..source.lines().len())
            .flat_map(|logical| {
                source.pages(logical).iter().map(move |(offset, row)| {
                    let text: String = row.spans().map(super::SpanRef::text).collect();
                    (logical, offset, text)
                })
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
