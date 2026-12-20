use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Range, RangeInclusive},
    sync::Arc,
};

use codeview_model::FileId;

use super::{DiffKind, DiffRows, projection::working};
use crate::SourceExcerpt;

pub(in crate::canvas) type NoteRanges = BTreeMap<FileId, Vec<RangeInclusive<usize>>>;

#[derive(Clone, Debug)]
pub(in crate::canvas) struct Explanation {
    ranges: Arc<NoteRanges>,
    opened: BTreeMap<FileId, BTreeSet<usize>>,
}

impl Explanation {
    pub(crate) fn new(ranges: NoteRanges) -> Option<Arc<Self>> {
        (!ranges.is_empty()).then(|| {
            Arc::new(Self {
                ranges: Arc::new(ranges),
                opened: BTreeMap::new(),
            })
        })
    }

    pub(crate) fn ranges(&self) -> &NoteRanges {
        &self.ranges
    }

    pub(crate) fn same_request(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ranges, &other.ranges)
    }

    pub(crate) fn open(&mut self, file: FileId, start: usize) -> bool {
        self.opened.entry(file).or_default().insert(start)
    }

    pub(crate) fn same_rows_for(&self, other: &Self, file: &FileId) -> bool {
        self.ranges.get(file) == other.ranges.get(file)
            && self.opened.get(file) == other.opened.get(file)
    }

    pub(crate) fn project(&self, file: &FileId, source: &SourceExcerpt) -> Option<DiffRows> {
        let ranges = self.ranges.get(file)?;
        let opened = self.opened.get(file);
        let limit = source.lines().len();
        let visible = ranges.iter().map(|range| {
            // Переводим номера строк в полуоткрытый диапазон индексов исходника.
            let start = range.start().saturating_sub(1).min(limit);
            start..(*range.end()).min(limit)
        });
        let mut rows = DiffRows::default();
        let mut next = 0;
        for range in visible.chain(std::iter::once(limit..limit)) {
            let hidden = next..range.start;
            if !hidden.is_empty() {
                if opened.is_some_and(|opened| opened.contains(&hidden.start)) {
                    append(&mut rows, source, hidden);
                } else {
                    rows.gap(hidden);
                }
            }
            append(&mut rows, source, next.max(range.start)..range.end);
            next = next.max(range.end);
        }
        Some(rows)
    }
}

fn append(rows: &mut DiffRows, source: &SourceExcerpt, range: Range<usize>) {
    for cell in range.flat_map(|row| working(source, row, DiffKind::Equal)) {
        rows.code(None, Some(cell));
    }
}
