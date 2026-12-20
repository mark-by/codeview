use std::{ops::Range, sync::Arc};

use codeview_model::FileId;

use super::{Comparison, DiffCell, DiffHunk, DiffKind, DiffMode, DiffOptions, DiffRow, DiffRows};
use crate::SourceExcerpt;

struct Projection<'a> {
    file: &'a FileId,
    options: &'a DiffOptions,
    source: &'a SourceExcerpt,
    base: Option<&'a SourceExcerpt>,
    output: DiffRows,
}

impl DiffRows {
    pub(in crate::canvas) fn project(
        source: &SourceExcerpt,
        (comparison, previous): (Option<&Comparison>, Option<(&Comparison, &Self)>),
        (file, options): (&FileId, &DiffOptions),
    ) -> Option<Self> {
        if options.mode == DiffMode::Changes && !options.collapse {
            return None;
        }
        let hunks = comparison.map_or(&[][..], |data| &data.hunks);
        let base = comparison
            .filter(|_| options.mode != DiffMode::Changes)
            .and_then(|data| data.base_excerpt(file, previous));
        let mut projection = Projection {
            file,
            options,
            source,
            base: base.as_deref(),
            output: Self {
                base_starts: (options.mode != DiffMode::Changes).then(Vec::new),
                ..Self::default()
            },
        };
        if options.mode == DiffMode::Split {
            projection.output.rows.push(DiffRow::Heading);
        }
        if source.is_new_file() && hunks.is_empty() {
            projection.changed(&DiffHunk {
                old: 0..0,
                new: 0..source.lines().len(),
            });
        } else {
            projection.build(hunks)?;
        }
        let mut output = projection.output;
        output.base = base;
        Some(output)
    }

    pub(super) fn code(&mut self, left: Option<DiffCell>, right: Option<DiffCell>) {
        if right
            .as_ref()
            .is_some_and(|cell| cell.new.is_some() && !cell.continued)
        {
            self.starts.push(self.rows.len());
        }
        let row = DiffRow::Code { left, right };
        if let Some(starts) = &mut self.base_starts
            && row.base_cell().is_some_and(|cell| !cell.continued)
        {
            starts.push(self.rows.len());
        }
        self.rows.push(row);
    }

    pub(super) fn gap(&mut self, hidden: Range<usize>) {
        self.starts.resize(hidden.end, self.rows.len());
        self.rows.push(DiffRow::Gap {
            start: hidden.start,
            count: hidden.len(),
        });
    }
}

impl Comparison {
    fn base_excerpt(
        &self,
        file: &FileId,
        previous: Option<(&Self, &DiffRows)>,
    ) -> Option<Arc<SourceExcerpt>> {
        let text = self.base.as_ref()?;
        if let Some((old, rows)) = previous
            && let Some(old_text) = &old.base
            && Arc::ptr_eq(text, old_text)
            && let Some(base) = &rows.base
        {
            return Some(Arc::clone(base));
        }
        Some(Arc::new(SourceExcerpt::from_document(
            Arc::clone(text),
            file.path().as_str(),
        )))
    }
}

impl Projection<'_> {
    fn build(&mut self, hunks: &[DiffHunk]) -> Option<()> {
        let mut previous = None;
        for hunk in hunks {
            if hunk.new.end > self.source.lines().len()
                || hunk.new.start > hunk.new.end
                || hunk.old.start > hunk.old.end
            {
                return None;
            }
            if self.options.mode != DiffMode::Changes
                && !hunk.old.is_empty()
                && hunk.old.end > self.base?.lines().len()
            {
                return None;
            }
            self.equal(previous, Some(hunk))?;
            self.changed(hunk);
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
            if let Some(starts) = &mut self.output.base_starts {
                let base_end = old.checked_add(end.checked_sub(range.start)?)?;
                starts.resize(base_end, self.output.rows.len());
            }
            self.output.gap(start..end);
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
            let mut base = self
                .base
                .into_iter()
                .flat_map(|source| source.pages(old).iter());
            for mut cell in working(self.source, new, DiffKind::Equal) {
                match self.options.mode {
                    DiffMode::Split => {
                        let (offset, line) = base.next().unwrap_or((cell.offset, &cell.line));
                        let left = DiffCell {
                            old: Some(old),
                            new: None,
                            line: line.clone(),
                            offset,
                            continued: offset != 0,
                            kind: cell.kind,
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

    fn changed(&mut self, hunk: &DiffHunk) {
        let mut old = if self.base.is_some() {
            hunk.old.clone()
        } else {
            0..0
        };
        let previous = |index| {
            self.base.into_iter().flat_map(move |source| {
                source
                    .pages(index)
                    .iter()
                    .map(move |(offset, line)| DiffCell {
                        old: Some(index),
                        new: None,
                        kind: DiffKind::Removed,
                        line: line.clone(),
                        offset,
                        continued: offset != 0,
                    })
            })
        };
        match self.options.mode {
            DiffMode::Unified | DiffMode::Changes => {
                for cell in old.flat_map(previous) {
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
                for _ in 0..old.len().max(new.len()) {
                    let mut left = old.next().into_iter().flat_map(previous);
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

pub(super) fn working(
    source: &SourceExcerpt,
    new: usize,
    kind: DiffKind,
) -> impl Iterator<Item = DiffCell> {
    source
        .pages(new)
        .iter()
        .map(move |(offset, line)| DiffCell {
            old: None,
            new: Some(new),
            kind,
            line: line.clone(),
            offset,
            continued: offset != 0,
        })
}
