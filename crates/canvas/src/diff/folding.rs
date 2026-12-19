use super::DiffRows;
use crate::{SourceExcerpt, SourceLine, SourceSpan, SyntaxRole};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Folds {
    count: usize,
    visible: Vec<usize>,
    controls: BTreeMap<usize, Option<ClosedBody>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClosedBody {
    line: SourceLine,
    start: usize,
}

fn signature(
    source: &SourceExcerpt,
    body: codeview_model::TextRange,
) -> Option<(usize, SourceLine)> {
    let first = source.reference_row(body)?;
    let byte = (body.start().get() as usize).checked_sub(source.line_offset(first)?)?;
    let line = source.lines().get(first)?;
    let text = line.fragment_text();
    let (prefix, rest) = text.split_at_checked(byte)?;
    let prefix = prefix.trim_end();
    let (row, mut spans) = signature_prefix(source, first, prefix.len())?;
    let marker = if rest.starts_with('{') {
        " {…}"
    } else {
        " …"
    };
    spans.push(SourceSpan::new(marker, SyntaxRole::Plain));
    Some((row, SourceLine::new(spans)))
}

fn signature_prefix(
    source: &SourceExcerpt,
    first: usize,
    len: usize,
) -> Option<(usize, Vec<SourceSpan>)> {
    if len == 0 {
        let row = first.checked_sub(1)?;
        Some((
            row,
            source
                .lines()
                .get(row)?
                .spans()
                .map(crate::SpanRef::owned)
                .collect(),
        ))
    } else {
        Some((first, prefix_spans(source.lines().get(first)?, len)?))
    }
}

fn prefix_spans(line: &SourceLine, mut left: usize) -> Option<Vec<SourceSpan>> {
    let mut spans = Vec::new();
    for span in line.spans() {
        if left == 0 {
            break;
        }
        if left < span.text().len() {
            spans.push(SourceSpan::from_class(
                span.text().get(..left)?,
                span.class(),
            ));
            break;
        }
        spans.push(span.owned());
        left = left.saturating_sub(span.text().len());
    }
    Some(spans)
}

impl DiffRows {
    pub(crate) const fn is_folded(&self) -> bool {
        self.folds.is_some()
    }

    pub(crate) fn folded(source: &SourceExcerpt, expanded: &BTreeSet<usize>) -> Option<Self> {
        let mut controls = BTreeMap::new();
        let mut visible = Vec::new();
        let mut next = 0;
        for block in &source.blocks {
            let Some(body) = block.body else { continue };
            if block.rows().start < next {
                continue;
            }
            let Some((header, line)) = signature(source, body) else {
                continue;
            };
            if controls.contains_key(&header) {
                continue;
            }
            if expanded.contains(&header) {
                controls.insert(header, None);
            } else {
                visible.extend(next..=header);
                next = block.rows().end;
                controls.insert(
                    header,
                    Some(ClosedBody {
                        line,
                        start: body.start().get() as usize,
                    }),
                );
            }
        }
        if controls.is_empty() {
            return None;
        }
        visible.extend(next..source.lines().len());
        Some(Self {
            folds: Some(Folds {
                visible,
                controls,
                count: source.lines().len(),
            }),
            ..Self::default()
        })
    }

    pub(crate) fn display_len(&self) -> usize {
        self.folds
            .as_ref()
            .map_or(self.rows.len(), |f| f.visible.len())
    }

    pub(crate) fn fold_control(&self, logical: usize) -> Option<bool> {
        self.folds
            .as_ref()?
            .controls
            .get(&logical)
            .map(Option::is_none)
    }

    pub(crate) fn folded_line(&self, logical: usize) -> Option<&SourceLine> {
        Some(&self.folds.as_ref()?.controls.get(&logical)?.as_ref()?.line)
    }

    pub(crate) fn hiding_body(&self, logical: usize, byte: usize) -> Option<usize> {
        let folds = self.folds.as_ref()?;
        let header = folds.logical(folds.display(logical)?)?;
        let closed = folds.controls.get(&header)?.as_ref()?;
        (byte >= closed.start).then_some(header)
    }
}

impl Folds {
    pub(super) fn logical(&self, display: usize) -> Option<usize> {
        self.visible.get(display).copied()
    }

    pub(super) fn display(&self, logical: usize) -> Option<usize> {
        if logical >= self.count {
            return None;
        }
        self.visible
            .partition_point(|&row| row <= logical)
            .checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codeview_model::{ByteOffset, TextRange};

    #[test]
    fn folded_calls_keep_their_source_rows_when_reopened() -> Result<(), Box<dyn std::error::Error>>
    {
        let range = |a, b| TextRange::new(ByteOffset::new(a), ByteOffset::new(b));
        let source = SourceExcerpt::new("fn f()\n{\n  g();\n}\nnext").with_bodies([(
            range(0, 17)?,
            range(3, 4)?,
            true,
            Some(range(7, 17)?),
        )]);
        let closed = DiffRows::folded(&source, &BTreeSet::new()).ok_or("нет проекции")?;
        assert_eq!(closed.display_row(2), Some(0));
        assert_eq!(closed.logical_row(1), Some(4));
        assert_eq!(closed.display_row(5), None);
        assert_eq!(closed.hiding_body(0, 3), None);
        assert_eq!(closed.hiding_body(2, 11), Some(0));
        assert_eq!(
            &*closed
                .folded_line(0)
                .ok_or("нет сигнатуры")?
                .fragment_text(),
            "fn f() {…}"
        );
        let open = DiffRows::folded(&source, &[0].into()).ok_or("нет проекции")?;
        assert_eq!(open.display_row(2), Some(2));
        assert_eq!(open.logical_row(4), Some(4));
        Ok(())
    }
}
