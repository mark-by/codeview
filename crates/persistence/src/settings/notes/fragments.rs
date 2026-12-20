use std::ops::RangeInclusive;

use codeview_model::{DocumentRevision, FileId};
use serde::{Deserialize, Serialize};

use crate::PersistenceError;

/// Фрагменты одного файла на конкретной ревизии исходника.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Fields")]
pub struct NoteFragments {
    file: FileId,
    revision: DocumentRevision,
    ranges: Box<[RangeInclusive<usize>]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    file: FileId,
    revision: DocumentRevision,
    ranges: Vec<RangeInclusive<usize>>,
}

impl TryFrom<Fields> for NoteFragments {
    type Error = PersistenceError;

    fn try_from(fields: Fields) -> Result<Self, Self::Error> {
        Self::new(fields.file, fields.revision, fields.ranges)
    }
}

impl NoteFragments {
    /// Сортирует и объединяет пересекающиеся и смежные диапазоны.
    ///
    /// # Errors
    /// Отклоняет пустой список, строку 0 и диапазоны с концом раньше начала.
    pub fn new(
        file: FileId,
        revision: DocumentRevision,
        mut ranges: Vec<RangeInclusive<usize>>,
    ) -> Result<Self, PersistenceError> {
        if ranges.is_empty()
            || ranges
                .iter()
                .any(|range| *range.start() == 0 || range.is_empty())
        {
            return Err(PersistenceError::WorkspaceData(
                "неверный диапазон строк заметки",
            ));
        }
        ranges.sort_unstable_by_key(|range| (*range.start(), *range.end()));
        let mut merged: Vec<RangeInclusive<usize>> = Vec::new();
        for range in ranges {
            if let Some(last) = merged.last_mut()
                && *range.start() <= last.end().saturating_add(1)
            {
                *last = *last.start()..=(*last.end()).max(*range.end());
            } else {
                merged.push(range);
            }
        }
        Ok(Self {
            file,
            revision,
            ranges: merged.into_boxed_slice(),
        })
    }

    /// Файл с выбранными фрагментами.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Ревизия, в которой были рассчитаны диапазоны строк.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Номера строк с 1; последняя строка входит в диапазон.
    pub const fn ranges(&self) -> &[RangeInclusive<usize>] {
        &self.ranges
    }
}
