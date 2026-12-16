use std::{collections::BTreeSet, ops::Range, sync::Arc};

use codeview_model::FileId;

mod folding;
mod projection;
#[cfg(test)]
mod tests;

/// Способ показа изменений во всех карточках.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffMode {
    /// Рабочая версия с отметками у изменённых строк.
    #[default]
    Changes,
    /// Общая колонка для обеих версий.
    Unified,
    /// Базовая и рабочая версии рядом.
    Split,
}

impl DiffMode {
    /// Возвращает соседний режим в цикле переключения версий.
    #[must_use]
    pub const fn cycle(self, reverse: bool) -> Self {
        match (self, reverse) {
            (Self::Changes, false) | (Self::Split, true) => Self::Unified,
            (Self::Unified, false) | (Self::Changes, true) => Self::Split,
            (Self::Split, false) | (Self::Unified, true) => Self::Changes,
        }
    }
}

/// Общие настройки сравнения и локально раскрытые промежутки.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiffOptions {
    /// Расположение версий в карточке.
    pub mode: DiffMode,
    /// Подсветка изменений не влияет на геометрию строк.
    pub highlight: bool,
    /// Скрывать неизменённые строки вне контекста.
    pub collapse: bool,
    /// Число строк с каждой стороны блока.
    pub context: usize,
    /// Файл и индекс первой скрытой строки рабочей версии.
    pub expanded: BTreeSet<(FileId, usize)>,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            mode: DiffMode::Changes,
            highlight: true,
            collapse: false,
            context: 2,
            expanded: BTreeSet::new(),
        }
    }
}

/// Блок изменений. Индексы строк начинаются с нуля, конец диапазона не входит в блок.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiffHunk {
    /// Диапазон базовой версии. Пуст при вставке.
    pub old: Range<usize>,
    /// Диапазон рабочей версии. Пуст при удалении.
    pub new: Range<usize>,
}

impl DiffHunk {
    /// Связывает диапазоны строк базовой и рабочей версий.
    pub const fn from_ranges(old: Range<usize>, new: Range<usize>) -> Self {
        Self { old, new }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Comparison {
    base: Option<Arc<str>>,
    hunks: Box<[DiffHunk]>,
}

impl Comparison {
    pub(crate) fn new(base: Option<Arc<str>>, hunks: Vec<DiffHunk>) -> Self {
        Self {
            base,
            hunks: hunks.into(),
        }
    }
}

/// Отметка фрагмента строки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffKind {
    /// Строка одинакова в обеих версиях.
    Equal,
    /// Добавленная строка.
    Added,
    /// Удалённая строка.
    Removed,
    /// Замена в рабочей версии в режиме Changes.
    Modified,
}

/// Видимая часть логической строки в одной колонке.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiffCell {
    /// Индекс строки базовой версии с нуля.
    pub old: Option<usize>,
    /// Индекс строки рабочей версии с нуля.
    pub new: Option<usize>,
    /// Характер изменения.
    pub kind: DiffKind,
    /// Текст без перевода строки.
    pub text: Arc<str>,
    /// Смещение первого байта фрагмента от начала строки.
    pub offset: usize,
    /// Продолжение после переноса.
    pub continued: bool,
}

/// Одна экранная строка карточки.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffRow {
    /// Заголовок колонок Split.
    Heading,
    /// Разделитель вместо неизменённых строк.
    Gap {
        /// Индекс первой скрытой строки рабочей версии.
        start: usize,
        /// Число скрытых логических строк.
        count: usize,
    },
    /// Фрагменты кода. В режимах Changes и Unified заполнена только правая колонка.
    Code {
        /// Базовая версия в Split.
        left: Option<DiffCell>,
        /// Рабочая версия либо общая колонка.
        right: Option<DiffCell>,
    },
}

/// Готовая проекция с индексом переходов из рабочей версии.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffRows {
    folds: Option<folding::Folds>,
    rows: Vec<DiffRow>,
    starts: Vec<usize>,
}

impl DiffRows {
    /// Экранные строки в порядке показа.
    pub fn rows(&self) -> &[DiffRow] {
        &self.rows
    }

    /// Первый фрагмент строки или разделитель, который её скрывает.
    pub fn display_row(&self, logical: usize) -> Option<usize> {
        if let Some(folds) = &self.folds {
            return folds.display(logical);
        }
        self.starts.get(logical).copied()
    }

    /// Индекс рабочей строки. Разделитель указывает на первую скрытую строку.
    pub fn logical_row(&self, display: usize) -> Option<usize> {
        if let Some(folds) = &self.folds {
            return folds.logical(display);
        }
        match self.rows.get(display)? {
            DiffRow::Heading => None,
            DiffRow::Gap { start, .. } => Some(*start),
            DiffRow::Code { right, .. } => right.as_ref()?.new,
        }
    }

    /// Находит фрагмент по смещению в байтах от начала рабочей строки.
    pub fn row_for_byte(&self, logical: usize, byte_in_line: usize) -> Option<usize> {
        let start = self.display_row(logical)?;
        if self.is_folded() {
            return Some(start);
        }
        if matches!(self.rows.get(start)?, DiffRow::Gap { .. }) {
            return Some(start);
        }
        let end = self
            .display_row(logical.checked_add(1)?)
            .unwrap_or(self.rows.len());
        let count = self.rows.get(start..end)?.partition_point(|row| {
            matches!(row, DiffRow::Code { right: Some(cell), .. }
                if cell.new == Some(logical) && cell.offset <= byte_in_line)
        });
        let display = start.checked_add(count.checked_sub(1)?)?;
        let DiffRow::Code {
            right: Some(cell), ..
        } = self.rows.get(display)?
        else {
            return None;
        };
        cell.text
            .is_char_boundary(byte_in_line.checked_sub(cell.offset)?)
            .then_some(display)
    }

    /// Возвращает ключ промежутка, который нужно раскрыть перед переходом.
    pub fn expanded_gap(&self, logical: usize) -> Option<usize> {
        match self.rows.get(self.display_row(logical)?)? {
            DiffRow::Gap { start, .. } => Some(*start),
            DiffRow::Heading | DiffRow::Code { .. } => None,
        }
    }
}
