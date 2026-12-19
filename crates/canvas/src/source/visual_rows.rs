use crate::canvas::{SourceLine, SourceSpan, card_source::column_advance};

pub(in crate::canvas) const TEXT_CELLS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(crate) line: usize,
    offset: usize,
    fragment: SourceLine,
}

/// Только перенесённые строки занимают место в таблице страниц.
#[derive(Clone, Copy)]
pub(in crate::canvas) struct Pages<'a> {
    original: Option<&'a SourceLine>,
    fragments: &'a [Row],
}

impl<'a> Pages<'a> {
    pub(super) const fn new(original: Option<&'a SourceLine>, fragments: &'a [Row]) -> Self {
        Self {
            original,
            fragments,
        }
    }

    pub(crate) fn len(self) -> usize {
        self.fragments
            .len()
            .max(usize::from(self.original.is_some()))
    }

    pub(crate) fn get(self, page: usize) -> Option<(usize, &'a SourceLine)> {
        if self.fragments.is_empty() {
            return (page == 0).then_some((0, self.original?));
        }
        let row = self.fragments.get(page)?;
        Some((row.offset, &row.fragment))
    }

    pub(super) fn page(self, relative: usize) -> usize {
        self.fragments
            .partition_point(|entry| entry.offset <= relative)
            .saturating_sub(1)
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = (usize, &'a SourceLine)> {
        (0..self.len()).filter_map(move |index| self.get(index))
    }
}

pub(super) fn append(rows: &mut Vec<Row>, line: usize, source: &SourceLine) {
    let columns = source.text().chars().try_fold(0_usize, |col, ch| {
        let end = col.saturating_add(column_advance(ch, col));
        (end <= TEXT_CELLS).then_some(end)
    });
    if columns.is_some() {
        return;
    }

    let mut spans = Vec::new();
    let mut first = 0;
    let mut offset = 0_usize;
    let mut col = 0_usize;
    for span in source.spans() {
        let mut start = 0;
        for (byte, ch) in span.text().char_indices() {
            if col.saturating_add(column_advance(ch, col)) > TEXT_CELLS {
                push_span(&mut spans, span, start..byte);
                rows.push(fragment(line, first, std::mem::take(&mut spans)));
                first = offset.saturating_add(byte);
                start = byte;
                col = 0;
            }
            col = col.saturating_add(column_advance(ch, col));
        }
        push_span(&mut spans, span, start..span.text().len());
        offset = offset.saturating_add(span.text().len());
    }
    rows.push(fragment(line, first, spans));
}

fn fragment(line: usize, offset: usize, spans: Vec<SourceSpan>) -> Row {
    Row {
        line,
        offset,
        fragment: SourceLine::new(spans),
    }
}

fn push_span(spans: &mut Vec<SourceSpan>, span: super::SpanRef<'_>, range: std::ops::Range<usize>) {
    if let Some(text) = span.text().get(range).filter(|text| !text.is_empty()) {
        spans.push(SourceSpan::from_class(text, span.class()));
    }
}
