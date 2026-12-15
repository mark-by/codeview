use std::ops::Range;

use codeview_model::FileId;

use super::SearchIndex;
use crate::{CodeMatch, CodeQuery};

/// Совпадения одного файла в общем списке результатов.
#[derive(Debug)]
pub struct CodeGroup {
    file: FileId,
    range: Range<usize>,
}

impl CodeGroup {
    /// Файл с учётом корня проекта.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Диапазон индексов в [`CodeResults::hits`].
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}

/// Завершённый поиск. Пустые файлы в группы не входят.
#[derive(Debug, Default)]
pub struct CodeResults {
    hits: Vec<CodeMatch>,
    groups: Vec<CodeGroup>,
}

impl CodeResults {
    /// Совпадения в порядке `FileId`, затем по смещению в файле.
    pub fn hits(&self) -> &[CodeMatch] {
        &self.hits
    }

    /// Непересекающиеся группы в порядке обхода совпадений.
    pub fn groups(&self) -> &[CodeGroup] {
        &self.groups
    }
}

/// Ход поиска по снимку индекса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchProgress {
    scanned: usize,
    total: usize,
    matches: usize,
}

impl SearchProgress {
    /// Число обработанных файлов, включая пропущенные по маске.
    pub const fn scanned(self) -> usize {
        self.scanned
    }

    /// Число файлов в индексе кода, без дополнительных путей дерева.
    pub const fn total(self) -> usize {
        self.total
    }

    /// Число непустых совпадений, включая текущий файл.
    pub const fn matches(self) -> usize {
        self.matches
    }
}

impl SearchIndex {
    /// Ищет непустые совпадения во всех индексированных текстах.
    /// Фоновая задача может разделять снимок с интерфейсом через `Arc<SearchIndex>`.
    /// Если обработчик возвращает `false`, поиск отбрасывает частичный ответ и возвращает `None`.
    pub fn search_code(
        &self,
        query: &CodeQuery,
        mut proceed: impl FnMut(SearchProgress) -> bool,
    ) -> Option<CodeResults> {
        let mut results = CodeResults::default();
        let mut progress = SearchProgress {
            scanned: 0,
            total: self.files.len(),
            matches: 0,
        };
        for (id, file) in &self.files {
            proceed(progress).then_some(())?;
            if let Some(text) = file.content.text().filter(|_| {
                query.includes(id.path().as_str())
                    || (self.has_multiple_roots() && query.includes(&self.display_path(id)))
            }) {
                let start = results.hits.len();
                for (i, bytes) in text.ranges(query).enumerate() {
                    // Проверяем отмену и для выражений, которые находят только пустые строки.
                    if i != 0 && i % 256 == 0 {
                        proceed(progress).then_some(())?;
                    }
                    if !bytes.is_empty() {
                        results.hits.push(text.hit(id, bytes));
                        progress.matches = results.hits.len();
                    }
                }
                if start != results.hits.len() {
                    results.groups.push(CodeGroup {
                        file: id.clone(),
                        range: start..results.hits.len(),
                    });
                }
            }
            progress.scanned = progress.scanned.saturating_add(1);
        }
        proceed(progress).then_some(results)
    }

    /// Возвращает первую строку совпадения без перевода строки и без копирования.
    /// Если файл исчез или его версия изменилась, возвращает `None`.
    pub fn snippet(&self, hit: &CodeMatch) -> Option<&str> {
        self.files
            .get(hit.location().file())?
            .content
            .text()?
            .snippet(hit)
    }
}
