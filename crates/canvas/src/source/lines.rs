use std::{ops::Range, sync::Arc};

use super::{SourceSpan, SyntaxClass, SyntaxRole};

// Каждый диапазон содержит начальную границу и по одной конечной на фрагмент.
// Отдельная начальная граница пропускает CR/LF и сохраняет пустые строки.
#[derive(Debug)]
struct Document {
    text: Arc<str>,
    boundaries: Box<[usize]>,
    classes: Box<[SyntaxClass]>,
}

/// Строка исходника. Копии строки ссылаются на тот же документ.
#[derive(Clone)]
pub struct SourceLine {
    document: Arc<Document>,
    range: Range<usize>,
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
    /// Создаёт отдельную строку для сравнения или свёрнутого блока.
    pub fn new(spans: Vec<SourceSpan>) -> Self {
        let mut text = String::new();
        let mut table = Table::default();
        let start = table.begin(0);
        for span in spans {
            text.push_str(span.text());
            table.push(text.len(), span.class());
        }
        let range = start..table.len();
        Self {
            document: table.finish(text.into()),
            range,
        }
    }

    /// Возвращает исходный текст строки без перевода строки.
    pub fn text(&self) -> &str {
        let spans = self.spans();
        let start = spans.bounds.first().copied().unwrap_or_default();
        let end = spans.bounds.last().copied().unwrap_or_default();
        spans.text.get(start..end).unwrap_or_default()
    }

    /// Возвращает фрагменты в порядке исходника без выделения памяти.
    pub fn spans(&self) -> Spans<'_> {
        Spans {
            text: &self.document.text,
            bounds: self
                .document
                .boundaries
                .get(self.range.clone())
                .unwrap_or_default(),
            classes: self
                .document
                .classes
                .get(self.range.clone())
                .unwrap_or_default(),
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

    pub(super) fn begin(&mut self, offset: usize) -> usize {
        let start = self.len();
        self.push(offset, SyntaxClass::PLAIN);
        start
    }

    pub(super) fn push(&mut self, end: usize, class: SyntaxClass) {
        self.boundaries.push(end);
        self.classes.push(class);
    }

    fn finish(self, text: Arc<str>) -> Arc<Document> {
        Arc::new(Document {
            text,
            boundaries: self.boundaries.into(),
            classes: self.classes.into(),
        })
    }

    pub(super) fn lines(self, text: Arc<str>, ranges: Vec<Range<usize>>) -> Vec<SourceLine> {
        let document = self.finish(text);
        ranges
            .into_iter()
            .map(|range| SourceLine {
                document: Arc::clone(&document),
                range,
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
    bounds: &'a [usize],
    classes: &'a [SyntaxClass],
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
        self.bounds.len() <= 1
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
        let [start, rest @ ..] = self.bounds else {
            return None;
        };
        let [end, ..] = rest else { return None };
        let [_, classes @ ..] = self.classes else {
            return None;
        };
        let [class, ..] = classes else { return None };
        self.bounds = rest;
        self.classes = classes;
        Some(SpanRef {
            text: self.text.get(*start..*end)?,
            class: *class,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.bounds.len().saturating_sub(1);
        (len, Some(len))
    }
}

impl ExactSizeIterator for Spans<'_> {}
