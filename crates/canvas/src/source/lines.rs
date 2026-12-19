use std::{ops::Range, sync::Arc};

use super::{SourceSpan, SyntaxClass, SyntaxRole};

mod storage;

use storage::{Boundaries, Bounds, LineStarts};

struct Document {
    text: Arc<str>,
    boundaries: Arc<Boundaries>,
    rows: Rows,
}

enum Rows {
    Lines(LineStarts),
    Wrapped(Box<[Fragment]>),
}

#[derive(Default, Clone)]
pub(super) struct Fragment {
    pub(super) bytes: Range<usize>,
    // Индексы конечных границ фрагментов подсветки.
    pub(super) spans: Range<usize>,
}

impl Document {
    fn fragment(&self, index: usize) -> Option<Fragment> {
        match &self.rows {
            Rows::Lines(starts) => {
                // Начальная граница пропускает CR/LF и сохраняет пустые строки.
                let range = starts.range(index)?;
                let start = self.boundaries.offset(range.start)?;
                let end = self.boundaries.offset(range.end.checked_sub(1)?)?;
                Some(Fragment {
                    bytes: start..end,
                    spans: range.start.saturating_add(1)..range.end,
                })
            }
            Rows::Wrapped(fragments) => fragments.get(index).cloned(),
        }
    }
}

/// Строка исходника. Копии строки ссылаются на тот же документ.
#[derive(Clone)]
pub struct SourceLine {
    document: Arc<Document>,
    index: usize,
}

impl std::fmt::Debug for SourceLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.spans()).finish()
    }
}

impl PartialEq for SourceLine {
    fn eq(&self, other: &Self) -> bool {
        self.spans().eq(other.spans())
    }
}

impl Eq for SourceLine {}

impl SourceLine {
    pub(super) fn document(&self) -> &Arc<str> {
        &self.document.text
    }

    /// Создаёт отдельную строку для сравнения или свёрнутого блока.
    pub fn new(spans: Vec<SourceSpan>) -> Self {
        let mut text = String::new();
        let mut table = Table::default();
        table.begin(0);
        for span in spans {
            text.push_str(span.text());
            table.push(text.len(), span.class());
        }
        Self::single(table, text.into())
    }

    fn single(table: Table, text: Arc<str>) -> Self {
        let starts = vec![0, table.len()];
        Self {
            document: table.finish(text, starts),
            index: 0,
        }
    }

    /// Возвращает исходный текст строки без перевода строки.
    pub fn text(&self) -> &str {
        self.document
            .fragment(self.index)
            .and_then(|fragment| self.document.text.get(fragment.bytes))
            .unwrap_or_default()
    }

    /// Возвращает фрагменты в порядке исходника без выделения памяти.
    pub fn spans(&self) -> Spans<'_> {
        let fragment = self.document.fragment(self.index).unwrap_or_default();
        Spans {
            text: &self.document.text,
            bounds: self.document.boundaries.slice(fragment.spans),
            bytes: fragment.bytes,
        }
    }

    pub(crate) fn fragment_text(&self) -> Arc<str> {
        let text = self.text();
        if text.len() == self.document.text.len() {
            Arc::clone(&self.document.text)
        } else {
            Arc::from(text)
        }
    }

    pub(super) fn without_empty_spans(&self) -> Self {
        if self.spans().all(|span| !span.text().is_empty()) {
            return self.clone();
        }
        let mut table = Table::default();
        let mut end = self
            .document
            .fragment(self.index)
            .unwrap_or_default()
            .bytes
            .start;
        table.begin(end);
        for span in self.spans().filter(|span| !span.text().is_empty()) {
            end = end.saturating_add(span.text().len());
            table.push(end, span.class());
        }
        Self::single(table, Arc::clone(&self.document.text))
    }

    pub(super) fn wrapped(
        &self,
        mut fragments: Vec<Fragment>,
    ) -> impl Iterator<Item = (usize, Self)> + use<> {
        let original = self.document.fragment(self.index).unwrap_or_default();
        for fragment in &mut fragments {
            fragment.bytes.start = fragment.bytes.start.saturating_add(original.bytes.start);
            fragment.bytes.end = fragment.bytes.end.saturating_add(original.bytes.start);
            fragment.spans.start = fragment.spans.start.saturating_add(original.spans.start);
            fragment.spans.end = fragment.spans.end.saturating_add(original.spans.start);
        }
        let count = fragments.len();
        let document = Arc::new(Document {
            text: Arc::clone(&self.document.text),
            boundaries: Arc::clone(&self.document.boundaries),
            rows: Rows::Wrapped(fragments.into_boxed_slice()),
        });
        (0..count).filter_map(move |index| {
            let offset = document
                .fragment(index)?
                .bytes
                .start
                .saturating_sub(original.bytes.start);
            Some((
                offset,
                Self {
                    document: Arc::clone(&document),
                    index,
                },
            ))
        })
    }
}

#[derive(Default)]
pub(super) struct Table {
    boundaries: Vec<usize>,
    classes: Vec<SyntaxClass>,
}

impl Table {
    pub(super) const fn len(&self) -> usize {
        self.boundaries.len()
    }

    pub(super) fn begin(&mut self, offset: usize) {
        self.push(offset, SyntaxClass::PLAIN);
    }

    pub(super) fn push(&mut self, end: usize, class: SyntaxClass) {
        self.boundaries.push(end);
        self.classes.push(class);
    }

    fn finish(self, text: Arc<str>, starts: Vec<usize>) -> Arc<Document> {
        Arc::new(Document {
            text,
            boundaries: Arc::new(Boundaries::new(self.boundaries, self.classes)),
            rows: Rows::Lines(LineStarts::new(starts)),
        })
    }

    pub(super) fn lines(self, text: Arc<str>, mut starts: Vec<usize>) -> Vec<SourceLine> {
        let count = starts.len();
        starts.push(self.len());
        let document = self.finish(text, starts);
        (0..count)
            .map(|index| SourceLine {
                document: Arc::clone(&document),
                index,
            })
            .collect()
    }
}

/// Фрагмент подсветки, заимствованный из строки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanRef<'a> {
    text: &'a str,
    class: SyntaxClass,
}

impl<'a> SpanRef<'a> {
    /// Текст с исходными пробелами.
    pub const fn text(self) -> &'a str {
        self.text
    }

    /// Семантическая роль фрагмента.
    pub const fn role(self) -> SyntaxRole {
        self.class.role()
    }

    /// Индекс цвета синтаксической подсветки.
    pub const fn class_index(self) -> u8 {
        self.class.index()
    }

    /// Возвращает цвет фрагмента на общем фоне исходника.
    pub fn ink(self) -> gpui_kit::Hsla {
        self.class.ink()
    }

    pub(in crate::canvas) const fn class(self) -> SyntaxClass {
        self.class
    }

    pub(crate) fn owned(self) -> SourceSpan {
        SourceSpan::from_class(self.text, self.class)
    }
}

/// Представление фрагментов одной строки.
#[derive(Clone, Debug)]
pub struct Spans<'a> {
    text: &'a str,
    bounds: Bounds<'a>,
    bytes: Range<usize>,
}

impl<'a> Spans<'a> {
    /// Начинает обход с текущей позиции.
    pub fn iter(&self) -> <&Self as IntoIterator>::IntoIter {
        self.into_iter()
    }

    /// Возвращает первый фрагмент.
    pub fn first(&self) -> Option<SpanRef<'a>> {
        self.clone().next()
    }

    /// Проверяет, есть ли в строке фрагменты.
    pub const fn is_empty(&self) -> bool {
        self.bounds.len() == 0
    }
}

impl<'a> IntoIterator for &Spans<'a> {
    type Item = SpanRef<'a>;
    type IntoIter = Spans<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.clone()
    }
}

impl<'a> Iterator for Spans<'a> {
    type Item = SpanRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (end, class) = self.bounds.next()?;
        let end = end.min(self.bytes.end);
        let start = std::mem::replace(&mut self.bytes.start, end);
        Some(SpanRef {
            text: self.text.get(start..end)?,
            class,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.bounds.len();
        (len, Some(len))
    }
}

impl ExactSizeIterator for Spans<'_> {}
