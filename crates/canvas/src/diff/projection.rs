use std::ops::Range;

use codeview_model::FileId;

use super::{Comparison, DiffCell, DiffHunk, DiffKind, DiffMode, DiffOptions, DiffRow, DiffRows};
use crate::{SourceExcerpt, SourceLine, SourceSpan, SyntaxRole};

struct Projection<'a> {
    file: &'a FileId,
    options: &'a DiffOptions,
    source: &'a SourceExcerpt,
    output: DiffRows,
}

impl DiffRows {
    pub(in crate::canvas) fn project(
        source: &SourceExcerpt,
        comparison: Option<&Comparison>,
        (file, options): (&FileId, &DiffOptions),
    ) -> Option<Self> {
        if options.mode == DiffMode::Changes && !options.collapse {
            return None;
        }
        let mut projection = Projection {
            file,
            options,
            source,
            output: Self::default(),
        };
        if options.mode == DiffMode::Split {
            projection.output.rows.push(DiffRow::Heading);
        }
        let hunks = comparison.map_or(&[][..], |data| &data.hunks);
        if source.is_new_file() && hunks.is_empty() {
            projection.changed(
                &DiffHunk {
                    old: 0..0,
                    new: 0..source.lines().len(),
                },
                None,
            );
        } else {
            let base = comparison.and_then(|data| data.base.as_deref());
            projection.build(base, hunks)?;
        }
        Some(projection.output)
    }

    fn code(&mut self, left: Option<DiffCell>, right: Option<DiffCell>) {
        if right
            .as_ref()
            .is_some_and(|cell| cell.new.is_some() && !cell.continued)
        {
            self.starts.push(self.rows.len());
        }
        self.rows.push(DiffRow::Code { left, right });
    }
}

impl Projection<'_> {
    fn build(&mut self, base: Option<&str>, hunks: &[DiffHunk]) -> Option<()> {
        let mut lines = base.unwrap_or_default().lines().enumerate();
        let mut previous = None;
        for hunk in hunks {
            if hunk.new.end > self.source.lines().len()
                || hunk.new.start > hunk.new.end
                || hunk.old.start > hunk.old.end
            {
                return None;
            }
            self.equal(previous, Some(hunk))?;
            let removed = if self.options.mode == DiffMode::Changes || hunk.old.is_empty() {
                None
            } else {
                // Вставки не читают HEAD, поэтому ищем начало удаления по абсолютному номеру.
                let rows: Vec<_> = lines
                    .by_ref()
                    .skip_while(|(index, _)| *index < hunk.old.start)
                    .take(hunk.old.len())
                    .map(|(_, text)| {
                        SourceLine::new(vec![SourceSpan::new(text, SyntaxRole::Plain)])
                    })
                    .collect();
                if rows.len() != hunk.old.len() {
                    return None;
                }
                Some(SourceExcerpt::from_lines(rows))
            };
            self.changed(hunk, removed.as_ref());
            previous = Some(hunk);
        }
        self.equal(previous, None)
    }

    fn equal(&mut self, previous: Option<&DiffHunk>, next: Option<&DiffHunk>) -> Option<()> {
        let old = previous.map_or(0, |hunk| hunk.old.end);
        let new = previous.map_or(0, |hunk| hunk.new.end);
        let range = new..next.map_or_else(|| self.source.lines().len(), |hunk| hunk.new.start);
        if let Some(hunk) = next
            && hunk.old.start.checked_sub(old)? != range.end.checked_sub(new)?
        {
            return None;
        }
        let context = self.options.context;
        let start = if previous.is_some() {
            range.start.saturating_add(context)
        } else {
            range.start
        };
        let end = if next.is_some() {
            range.end.saturating_sub(context)
        } else {
            range.end
        };
        if self.options.collapse
            && start < end
            && !self.options.expanded.contains(&(self.file.clone(), start))
        {
            self.visible(range.start..start, old);
            self.output.starts.resize(end, self.output.rows.len());
            self.output.rows.push(DiffRow::Gap {
                start,
                count: end.saturating_sub(start),
            });
            self.visible(
                end..range.end,
                old.saturating_add(end.saturating_sub(range.start)),
            );
        } else {
            self.visible(range, old);
        }
        Some(())
    }

    fn visible(&mut self, range: Range<usize>, old: usize) {
        for (new, old) in range.zip(old..) {
            for mut cell in working(self.source, new, DiffKind::Equal) {
                match self.options.mode {
                    DiffMode::Split => {
                        let left = DiffCell {
                            old: Some(old),
                            new: None,
                            ..cell.clone()
                        };
                        self.output.code(Some(left), Some(cell));
                    }
                    DiffMode::Unified | DiffMode::Changes => {
                        cell.old = Some(old);
                        self.output.code(None, Some(cell));
                    }
                }
            }
        }
    }

    fn changed(&mut self, hunk: &DiffHunk, removed: Option<&SourceExcerpt>) {
        let old_count = removed.map_or(0, |source| source.lines().len());
        let previous = |index| {
            removed.into_iter().flat_map(move |source| {
                fragments(source, index).map(move |(offset, text)| DiffCell {
                    old: hunk.old.start.checked_add(index),
                    new: None,
                    kind: DiffKind::Removed,
                    text,
                    offset,
                    continued: offset != 0,
                })
            })
        };
        match self.options.mode {
            DiffMode::Unified | DiffMode::Changes => {
                for cell in (0..old_count).flat_map(previous) {
                    self.output.code(None, Some(cell));
                }
                for (index, new) in hunk.new.clone().enumerate() {
                    let kind = if self.options.mode == DiffMode::Changes && index < hunk.old.len() {
                        DiffKind::Modified
                    } else {
                        DiffKind::Added
                    };
                    for cell in working(self.source, new, kind) {
                        self.output.code(None, Some(cell));
                    }
                }
            }
            DiffMode::Split => {
                let mut new = hunk.new.clone();
                for index in 0..old_count.max(hunk.new.len()) {
                    let mut left = previous(index);
                    let mut right = new
                        .next()
                        .into_iter()
                        .flat_map(|row| working(self.source, row, DiffKind::Added));
                    loop {
                        let pair = (left.next(), right.next());
                        if pair == (None, None) {
                            break;
                        }
                        self.output.code(pair.0, pair.1);
                    }
                }
            }
        }
    }
}

fn working(source: &SourceExcerpt, new: usize, kind: DiffKind) -> impl Iterator<Item = DiffCell> {
    fragments(source, new).map(move |(offset, text)| DiffCell {
        old: None,
        new: Some(new),
        kind,
        text,
        offset,
        continued: offset != 0,
    })
}

fn fragments(
    source: &SourceExcerpt,
    line: usize,
) -> impl Iterator<Item = (usize, std::sync::Arc<str>)> {
    source.pages(line).filter_map(move |page| {
        let (_, offset, row) = source.visual_row(page)?;
        Some((offset, row.fragment_text()))
    })
}
