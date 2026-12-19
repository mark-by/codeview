use std::{ops::Range, sync::Arc};

use codeview_model::{ByteOffset, DocumentRevision, FileId, Location, TextRange};
use codeview_source::SourceFile;

use crate::SearchError;

#[derive(Debug)]
pub(super) enum IndexedContent {
    Text(IndexedText),
    NonUtf8,
    TooLarge,
}

#[derive(Debug)]
pub(super) struct IndexedText {
    revision: DocumentRevision,
    pub(super) text: Arc<str>,
    line_starts: Box<[u32]>,
}

/// Однобазовый номер строки, содержащей совпадение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineNumber(u32);

impl LineNumber {
    /// Возвращает номер строки, начиная с единицы.
    pub const fn get(self) -> u32 {
        self.0
    }

    fn from_index(index: usize) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "число строк не превышает число байтов уже проверенного текста"
        )]
        let zero_based = u32::try_from(index).expect("индекс строки должен помещаться в u32");
        #[expect(
            clippy::expect_used,
            reason = "последняя допустимая строка имеет однобазовый номер u32::MAX"
        )]
        Self(
            zero_based
                .checked_add(1)
                .expect("номер строки не должен переполняться"),
        )
    }
}

/// Одно непересекающееся совпадение в конкретной версии исходного файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeMatch {
    revision: DocumentRevision,
    location: Location,
    line: LineNumber,
}

impl CodeMatch {
    /// Возвращает версию текста, к которой относится диапазон.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Возвращает файл и полуоткрытый байтовый диапазон совпадения.
    pub const fn location(&self) -> &Location {
        &self.location
    }

    /// Возвращает однобазовый номер строки совпадения.
    pub const fn line(&self) -> LineNumber {
        self.line
    }
}

impl IndexedContent {
    pub(crate) fn from_source(file: &SourceFile) -> Self {
        let Ok(text) = std::str::from_utf8(file.content()) else {
            return Self::NonUtf8;
        };
        if u32::try_from(text.len()).is_err() {
            return Self::TooLarge;
        }
        let mut line_starts = vec![0];
        for (index, _) in text.match_indices('\n') {
            let Some(next) = index
                .checked_add(1)
                .and_then(|value| u32::try_from(value).ok())
            else {
                return Self::TooLarge;
            };
            line_starts.push(next);
        }
        Self::Text(IndexedText {
            revision: file.revision(),
            text: Arc::from(text),
            line_starts: line_starts.into_boxed_slice(),
        })
    }

    pub(crate) const fn text(&self) -> Option<&IndexedText> {
        match self {
            Self::Text(text) => Some(text),
            Self::NonUtf8 | Self::TooLarge => None,
        }
    }

    pub(crate) fn search(&self, file: &FileId, query: &str) -> Result<Vec<CodeMatch>, SearchError> {
        match self {
            Self::Text(text) => Ok(text.search(file, query)),
            Self::NonUtf8 => Err(SearchError::NonUtf8(file.clone())),
            Self::TooLarge => Err(SearchError::FileTooLarge(file.clone())),
        }
    }
}

impl IndexedText {
    pub(crate) fn line_number(&self, range: TextRange) -> Option<LineNumber> {
        let start = usize::try_from(range.start().get()).ok()?;
        let end = usize::try_from(range.end().get()).ok()?;
        self.text.get(start..end)?;
        Some(self.line_at(range.start()))
    }

    fn line_at(&self, offset: ByteOffset) -> LineNumber {
        let line_index = self
            .line_starts
            .partition_point(|line_start| *line_start <= offset.get())
            .saturating_sub(1);
        LineNumber::from_index(line_index)
    }

    pub(super) fn snippet(&self, hit: &CodeMatch) -> Option<&str> {
        if self.revision != hit.revision {
            return None;
        }
        let line = usize::try_from(hit.line.get()).ok()?;
        let start = usize::try_from(*self.line_starts.get(line.checked_sub(1)?)?).ok()?;
        let end = match self.line_starts.get(line) {
            Some(next) => usize::try_from(*next).ok()?,
            None => self.text.len(),
        };
        Some(self.text.get(start..end)?.trim_end_matches(['\r', '\n']))
    }

    pub(super) fn ranges(&self, query: &crate::CodeQuery) -> impl Iterator<Item = Range<usize>> {
        query
            .pattern()
            .find_iter(&self.text)
            .map(|found| found.range())
    }

    pub(super) fn hit(&self, file: &FileId, bytes: Range<usize>) -> CodeMatch {
        let start = ByteOffset::new(byte_offset(bytes.start));
        let end = ByteOffset::new(byte_offset(bytes.end));
        #[expect(
            clippy::expect_used,
            reason = "поиск возвращает неубывающие границы совпадения"
        )]
        let range = TextRange::new(start, end).expect("диапазон совпадения должен быть валидным");
        CodeMatch {
            revision: self.revision,
            location: Location::new(file.clone(), range),
            line: self.line_at(start),
        }
    }

    pub(crate) fn search(&self, file: &FileId, query: &str) -> Vec<CodeMatch> {
        self.text
            .match_indices(query)
            .map(|(start, matched)| {
                let end = matched.len().checked_add(start);
                #[expect(
                    clippy::expect_used,
                    reason = "конец совпадения принадлежит уже проверенному тексту"
                )]
                let end = end.expect("диапазон совпадения должен существовать");
                self.hit(file, start..end)
            })
            .collect()
    }
}

fn byte_offset(value: usize) -> u32 {
    #[expect(
        clippy::expect_used,
        reason = "размер индексируемого текста заранее ограничен u32::MAX"
    )]
    u32::try_from(value).expect("байтовое смещение должно помещаться в u32")
}
