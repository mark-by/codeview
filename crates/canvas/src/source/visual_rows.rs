use crate::{SourceLine, SourceSpan, card_source::column_advance};

pub(crate) const TEXT_CELLS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) line: usize,
    pub(crate) continuation: Option<(usize, SourceLine)>,
}

pub(super) fn append(rows: &mut Vec<Row>, line: usize, source: &SourceLine) {
    let columns = source
        .spans()
        .iter()
        .flat_map(|span| span.text().chars())
        .try_fold(0, |col, ch| {
            let end = col + column_advance(ch, col);
            (end <= TEXT_CELLS).then_some(end)
        });
    if columns.is_some() {
        rows.push(Row {
            line,
            continuation: None,
        });
        return;
    }

    let mut spans = Vec::new();
    let mut first = 0;
    let mut offset = 0;
    let mut col = 0;
    for span in source.spans() {
        let mut start = 0;
        for (byte, ch) in span.text().char_indices() {
            if col + column_advance(ch, col) > TEXT_CELLS {
                push_span(&mut spans, span, start, byte);
                rows.push(fragment(line, first, std::mem::take(&mut spans)));
                first = offset + byte;
                start = byte;
                col = 0;
            }
            col += column_advance(ch, col);
        }
        push_span(&mut spans, span, start, span.text().len());
        offset += span.text().len();
    }
    rows.push(fragment(line, first, spans));
}

fn fragment(line: usize, offset: usize, spans: Vec<SourceSpan>) -> Row {
    Row {
        line,
        continuation: Some((offset, SourceLine::new(spans))),
    }
}

fn push_span(spans: &mut Vec<SourceSpan>, span: &SourceSpan, start: usize, end: usize) {
    if let Some(text) = span.text().get(start..end).filter(|text| !text.is_empty()) {
        spans.push(SourceSpan::from_class(text, span.class()));
    }
}
