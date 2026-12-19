use num_traits::AsPrimitive;
use std::ops::Range;

use codeview_graph::NodeId;
use codeview_model::{ByteOffset, FileId, TextRange};
use gpui_kit::{App, EventEmitter, Window, component::ActiveTheme, font, px};

use crate::canvas::{
    CanvasMode, CanvasPoint, CanvasRect, CanvasView, DiffMode, DiffRow, DiffRows, SourceExcerpt,
    card_source::{BODY_INSETS, EDIT_ROW, EditColumns, column_advance, edit_row_center},
    source::TEXT_CELLS,
};

#[cfg(test)]
mod column_tests;
#[cfg(test)]
mod diff_tests;

/// Объявление в исходнике. Номера строк отсчитываются от нуля.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    range: TextRange,
    name: TextRange,
    rows: Range<usize>,
    indent: usize,
    end_column: usize,
    parent: Option<usize>,
    callable: bool,
    pub(crate) body: Option<TextRange>,
}

impl CodeBlock {
    /// Диапазон имени для запроса LSP.
    pub const fn name_range(&self) -> TextRange {
        self.name
    }

    /// Строки от начала объявления до конца тела включительно.
    pub fn rows(&self) -> Range<usize> {
        self.rows.clone()
    }

    /// Функция или метод.
    pub const fn is_callable(&self) -> bool {
        self.callable
    }

    pub(crate) const fn columns(&self) -> Range<usize> {
        self.indent..self.end_column
    }
}

impl SourceExcerpt {
    /// Добавляет диапазоны из прямого обхода дерева: объявление, имя, признак функции.
    /// Индекс строится при подготовке исходника, а не при движении камеры.
    #[must_use]
    pub fn with_blocks(
        self,
        declarations: impl IntoIterator<Item = (TextRange, TextRange, bool)>,
    ) -> Self {
        self.with_bodies(
            declarations
                .into_iter()
                .map(|(range, name, callable)| (range, name, callable, None)),
        )
    }

    /// Добавляет объявления и точные диапазоны тел из дерева той же ревизии.
    #[must_use]
    pub fn with_bodies(
        mut self,
        declarations: impl IntoIterator<Item = (TextRange, TextRange, bool, Option<TextRange>)>,
    ) -> Self {
        let mut blocks: Vec<CodeBlock> = Vec::new();
        for (range, name, callable, body) in declarations {
            let Some(mut block) = self.block((range, name, callable)) else {
                continue;
            };
            block.body = body.filter(|b| {
                callable && b.start() >= name.end() && b.start() < b.end() && b.end() <= range.end()
            });
            let mut parent = blocks.len().checked_sub(1);
            while let Some(outer) = parent.and_then(|index| blocks.get(index)) {
                if outer.range.end() >= block.range.end() {
                    break;
                }
                parent = outer.parent;
            }
            block.parent = parent;
            blocks.push(block);
        }
        self.blocks = blocks.into_boxed_slice();
        self
    }

    fn block(&self, (range, name, callable): (TextRange, TextRange, bool)) -> Option<CodeBlock> {
        if name.start() < range.start() || name.end() > range.end() || name.start() == name.end() {
            return None;
        }
        let rows = self.block_rows(range)?;
        let lines = self.lines().get(rows.clone())?;
        let indent = lines
            .first()?
            .text()
            .chars()
            .take_while(|ch| ch.is_whitespace())
            .fold(0usize, |col, ch| {
                col.saturating_add(column_advance(ch, col))
            });
        let end_column = lines
            .iter()
            .map(|line| {
                line.text()
                    .chars()
                    .take(TEXT_CELLS)
                    .fold(0usize, |col, ch| {
                        col.saturating_add(column_advance(ch, col))
                    })
            })
            .max()?
            .min(TEXT_CELLS);
        Some(CodeBlock {
            range,
            name,
            rows,
            indent,
            end_column,
            parent: None,
            callable,
            body: None,
        })
    }

    fn block_rows(&self, range: TextRange) -> Option<Range<usize>> {
        let start = self.reference_row(range)?;
        let last = ByteOffset::new(range.end().get().checked_sub(1)?);
        let last_row = self.reference_row(TextRange::new(last, range.end()).ok()?)?;
        Some(start..last_row.checked_add(1)?)
    }

    /// Находит объявление именно по имени, а не по вхождению в его тело.
    pub fn declaration(&self, offset: ByteOffset) -> Option<&CodeBlock> {
        let past = self
            .blocks
            .partition_point(|block| block.range.start() <= offset);
        let block = self.blocks.get(past.checked_sub(1)?)?;
        self.ancestors(block)
            .find(|b| b.name.start() <= offset && offset < b.name.end())
    }

    /// Путь от блока к внешним объявлениям.
    pub fn ancestors<'a>(&'a self, block: &'a CodeBlock) -> impl Iterator<Item = &'a CodeBlock> {
        std::iter::successors(Some(block), |inner| self.blocks.get(inner.parent?))
    }

    pub(crate) fn block_at_row(&self, row: usize) -> Option<&CodeBlock> {
        let past = self.blocks.partition_point(|block| block.rows.start <= row);
        let block = self.blocks.get(past.checked_sub(1)?)?;
        self.ancestors(block).find(|b| b.rows.contains(&row))
    }
}

/// Проекция исходника на граф, в том числе за границами окна.
#[derive(Debug, Clone, Copy)]
pub struct CodeCard<'a> {
    source: &'a SourceExcerpt,
    diff: Option<(&'a DiffRows, DiffMode)>,
    bounds: CanvasRect,
    zoom: f32,
}

impl<'a> CodeCard<'a> {
    pub(crate) const fn new(source: &'a SourceExcerpt, bounds: CanvasRect, zoom: f32) -> Self {
        Self {
            source,
            diff: None,
            bounds,
            zoom,
        }
    }

    pub(crate) fn with_diff(mut self, rows: Option<&'a DiffRows>, mode: DiffMode) -> Self {
        self.diff = rows.map(|rows| (rows, mode));
        self
    }

    /// Исходник в активной сцене.
    pub const fn source(self) -> &'a SourceExcerpt {
        self.source
    }

    /// Переводит позицию LSP в строку карточки.
    pub fn at(self, offset: ByteOffset) -> Option<CanvasRect> {
        let range = TextRange::new(offset, offset).ok()?;
        let logical = self.source.reference_row(range)?;
        let Some((rows, _)) = self.diff else {
            return Some(self.line(logical));
        };
        let byte = (offset.get() as usize).checked_sub(self.source.line_offset(logical)?)?;
        Some(self.display_line(rows.row_for_byte(logical, byte)?))
    }

    pub(super) fn base_token(
        self,
        range: TextRange,
        column: f32,
    ) -> Option<(CanvasRect, Option<CanvasRect>)> {
        let (rows, mode) = self.diff?;
        let source = rows.base().unwrap_or(self.source);
        let logical = source.reference_row(range)?;
        let start = source.line_offset(logical)?;
        let byte = range.start().get() as usize;
        let page = source.page_for_byte(logical, byte)?;
        let (offset, _) = source.pages(logical).get(page)?;
        let (display, cell) = rows.base_cell((logical, offset))?;
        let row = self.display_line(display);
        let row = if mode == DiffMode::Split {
            CanvasRect::new(row.origin, row.width * 0.5, row.height)
        } else {
            row
        };
        let start = start.checked_add(offset)?;
        let local = byte.checked_sub(start)?..(range.end().get() as usize).checked_sub(start)?;
        let inset = AsPrimitive::<f32>::as_(BODY_INSETS) * 0.5;
        let gutter = crate::canvas::diff_paint::gutter_columns(mode);
        let left = inset.mul_add(self.zoom, row.origin.x + self.zoom.min(1.));
        let token = token_columns(cell.text().chars(), local).map(|columns| {
            let x = column.mul_add(AsPrimitive::<f32>::as_(columns.start) + gutter, left);
            CanvasRect::new(
                CanvasPoint::new(x, row.origin.y),
                AsPrimitive::<f32>::as_(columns.len()) * column,
                row.height,
            )
        });
        Some((row, token))
    }

    /// Положение имени на миниатюре или за экраном, где нет сформированных глифов.
    pub fn token(self, range: TextRange, column: f32) -> Option<CanvasRect> {
        let index = self.source.reference_row(range)?;
        let start = self.source.line_offset(index)?;
        let bytes = (range.start().get() as usize).checked_sub(start)?
            ..(range.end().get() as usize).checked_sub(start)?;
        let (row, columns) = self.token_row(index, bytes)?;
        let x = column.mul_add(
            AsPrimitive::<f32>::as_(columns.start),
            self.code_left(row, column),
        );
        let width = AsPrimitive::<f32>::as_(columns.len()) * column;
        Some(CanvasRect::new(
            CanvasPoint::new(x, row.origin.y),
            width,
            row.height,
        ))
    }

    fn token_row(self, index: usize, bytes: Range<usize>) -> Option<(CanvasRect, Range<usize>)> {
        if let Some((rows, _)) = self.diff.filter(|(rows, _)| !rows.is_folded()) {
            let display = rows.row_for_byte(index, bytes.start)?;
            let DiffRow::Code {
                right: Some(cell), ..
            } = rows.rows().get(display)?
            else {
                return None;
            };
            let local =
                bytes.start.checked_sub(cell.offset)?..bytes.end.checked_sub(cell.offset)?;
            Some((
                self.display_line(display),
                token_columns(cell.text().chars(), local)?,
            ))
        } else {
            let line = self.source.lines().get(index)?;
            let chars = line.text().chars();
            Some((self.line(index), token_columns(chars, bytes)?))
        }
    }

    fn code_left(self, row: CanvasRect, column: f32) -> f32 {
        if let Some((_, mode)) = self.diff.filter(|(rows, _)| !rows.is_folded()) {
            let left = match mode {
                DiffMode::Split => self.bounds.center().x,
                DiffMode::Changes | DiffMode::Unified => self.bounds.origin.x + self.zoom.min(1.),
            };
            let inset = AsPrimitive::<f32>::as_(BODY_INSETS) * 0.5;
            return crate::canvas::diff_paint::gutter_columns(mode)
                .mul_add(column, inset.mul_add(self.zoom, left));
        }
        let gutter =
            AsPrimitive::<f32>::as_(self.source.lines().len().max(1).ilog10().saturating_add(1));
        gutter.mul_add(column, self.zoom.mul_add(28.0, row.origin.x))
    }

    fn columns(self) -> Option<EditColumns> {
        self.diff.is_none().then(|| {
            EditColumns::from_width(self.source.lines().len(), self.bounds.width / self.zoom)
        })
    }

    pub(crate) fn line(self, row: usize) -> CanvasRect {
        if let Some((rows, _)) = self.diff {
            return self.display_line(rows.display_row(row).unwrap_or(row));
        }
        self.display_line(row)
    }

    fn display_line(self, row: usize) -> CanvasRect {
        let (x, width, row) =
            self.columns()
                .map_or((self.bounds.origin.x, self.bounds.width, row), |columns| {
                    let (index, local) = columns.position(row);
                    let width = self.bounds.width / AsPrimitive::<f32>::as_(columns.count());
                    (
                        width.mul_add(AsPrimitive::<f32>::as_(index), self.bounds.origin.x),
                        width,
                        local,
                    )
                });
        let height = AsPrimitive::<f32>::as_(EDIT_ROW) * self.zoom;
        let center = edit_row_center(row).mul_add(self.zoom, self.bounds.origin.y);
        let y = height.mul_add(-0.5, center);
        CanvasRect::new(CanvasPoint::new(x, y), width, height)
    }

    /// Общие границы всех частей объявления.
    pub fn outline(self, block: &CodeBlock, metrics: (f32, bool)) -> CanvasRect {
        self.outlines(block, metrics)
            .reduce(CanvasRect::union)
            .unwrap_or_default()
    }

    /// По одному контуру на каждую колонку, которую занимает объявление.
    pub fn outlines<'b>(
        self,
        block: &'b CodeBlock,
        metrics: (f32, bool),
    ) -> impl Iterator<Item = CanvasRect> + 'b
    where
        'a: 'b,
    {
        let columns = self.columns();
        let mut start = block.rows.start;
        std::iter::from_fn(move || {
            if start >= block.rows.end {
                return None;
            }
            let end = columns.map_or(block.rows.end, |columns| {
                let (_, local) = columns.position(start);
                block
                    .rows
                    .end
                    .min(start.saturating_add(columns.rows().saturating_sub(local)))
            });
            let rect = self.outline_part((block, start..end), metrics);
            start = end;
            Some(rect)
        })
    }

    fn outline_part(
        self,
        (block, rows): (&CodeBlock, Range<usize>),
        (column, miniature): (f32, bool),
    ) -> CanvasRect {
        let first = self.line(rows.start);
        let logical = rows.end.saturating_sub(1);
        let last = if let Some((rows, _)) = self.diff
            && !rows.is_folded()
            && let Some(display) = rows.display_row(logical)
            && rows.expanded_gap(logical).is_none()
        {
            let continuations = self.source.pages(logical).len().saturating_sub(1);
            self.display_line(display.saturating_add(continuations))
        } else {
            self.line(logical)
        };
        let x = self.code_left(first, column);
        let left = column.mul_add(AsPrimitive::<f32>::as_(block.indent), x);
        let right = self.zoom.mul_add(-8.0, first.right());
        let right = if miniature {
            right.min(column.mul_add(AsPrimitive::<f32>::as_(block.end_column), x))
        } else {
            right
        };
        CanvasRect::new(
            CanvasPoint::new(left.min(right), first.origin.y),
            (right - left).max(0.),
            last.bottom() - first.origin.y,
        )
    }

    fn logical_row_at(self, point: CanvasPoint) -> Option<usize> {
        let first = self.display_line(0);
        if point.y < first.origin.y || !self.bounds.contains(point) {
            return None;
        }
        let index = AsPrimitive::<usize>::as_(((point.y - first.origin.y) / first.height).floor());
        if let Some((rows, mode)) = self.diff {
            if mode == DiffMode::Split && point.x < self.bounds.center().x {
                return None;
            }
            if !rows.is_folded() && !matches!(rows.rows().get(index)?, DiffRow::Code { .. }) {
                return None;
            }
            rows.logical_row(index)
        } else {
            let columns = self.columns()?;
            let column =
                AsPrimitive::<usize>::as_(((point.x - first.origin.x) / first.width).floor());
            if column >= columns.count() || index >= columns.rows() {
                return None;
            }
            column.checked_mul(columns.rows())?.checked_add(index)
        }
    }

    pub(crate) fn hit(self, point: CanvasPoint, metrics: (f32, bool)) -> Option<&'a CodeBlock> {
        let logical = self.logical_row_at(point)?;
        let block = self.source.block_at_row(logical)?;
        self.source
            .ancestors(block)
            .find(|b| self.outlines(b, metrics).any(|rect| rect.contains(point)))
    }
}

fn token_columns(chars: impl Iterator<Item = char>, bytes: Range<usize>) -> Option<Range<usize>> {
    let mut byte = 0_usize;
    let mut col = 0_usize;
    let mut first = None;
    for ch in chars {
        if byte >= bytes.end || col >= TEXT_CELLS {
            break;
        }
        if byte == bytes.start {
            first = Some(col);
        }
        byte = byte.saturating_add(ch.len_utf8());
        col = col.saturating_add(column_advance(ch, col));
    }
    Some(first?..col)
}

/// Выбор тела объявления, когда под указателем нет отдельного токена.
#[derive(Debug)]
pub struct BlockPressed {
    file: FileId,
    offset: ByteOffset,
    additive: bool,
}

impl BlockPressed {
    pub(crate) fn new(file: &FileId, block: &CodeBlock, additive: bool) -> Self {
        Self {
            file: file.clone(),
            offset: block.name.start(),
            additive,
        }
    }

    /// Файл объявления.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Позиция имени, а не позиция указателя в теле.
    pub const fn offset(&self) -> ByteOffset {
        self.offset
    }

    /// Shift добавляет символ к выбору.
    pub const fn additive(&self) -> bool {
        self.additive
    }
}

impl EventEmitter<BlockPressed> for CanvasView {}

impl CanvasView {
    /// Возвращает строку и примерные границы имени для якоря связи на указанной стороне.
    pub fn symbol_anchor(
        &self,
        (file, side): (&FileId, crate::CodeSide),
        (range, column): (TextRange, f32),
    ) -> Option<(CanvasRect, Option<CanvasRect>)> {
        match side {
            crate::CodeSide::Current => {
                let card = self.code_card(file)?;
                Some((card.at(range.start())?, card.token(range, column)))
            }
            crate::CodeSide::Base => {
                let scene = self.scene.as_ref()?;
                let rows = scene.diff_rows(file)?;
                let source = scene.diff_source(file)?;
                let rect = scene.node(&NodeId::File(file.clone()))?;
                let camera = self.state.camera();
                let bounds = CanvasRect::from_layout(rect, camera);
                CodeCard::new(source, bounds, camera.zoom())
                    .with_diff(Some(rows), scene.diff_mode())
                    .base_token(range, column)
            }
        }
    }

    /// Метрика шрифта совпадает с карточкой. Подпись заменяет нечитаемое имя.
    pub fn block_metrics(&self, window: &Window, cx: &App) -> (f32, bool) {
        let zoom = self.state.camera().zoom();
        let system = window.text_system();
        let font = font(cx.theme().mono_font_family.clone());
        let size = px(f32::from(cx.theme().mono_font_size) * zoom);
        let column = crate::canvas::card_source::glyph_width(system, (&font, size), ' ');
        (
            f32::from(column),
            size < crate::canvas::node::SOURCE_GLYPH_THRESHOLD,
        )
    }

    /// Видимая область без боковых панелей.
    pub fn visible_bounds(&self) -> CanvasRect {
        self.viewport.bounds()
    }

    /// Геометрия развёрнутого файла на графе.
    pub fn code_card(&self, file: &FileId) -> Option<CodeCard<'_>> {
        self.project_card(&NodeId::File(file.clone()), file)
    }

    fn project_card(&self, node: &NodeId, file: &FileId) -> Option<CodeCard<'_>> {
        let scene = self
            .scene
            .as_ref()
            .filter(|s| s.mode() == CanvasMode::Graph)?;
        let rect = scene.node(node)?;
        let camera = self.state.camera();
        let bounds = CanvasRect::from_layout(rect, camera);
        Some(
            CodeCard::new(scene.source(file)?, bounds, camera.zoom())
                .with_diff(scene.diff_rows(file), scene.diff_mode()),
        )
    }

    /// Самый глубокий блок под указателем.
    pub fn hovered_block(&self, metrics: (f32, bool)) -> Option<(&FileId, &CodeBlock)> {
        self.block_at(self.pointer?, metrics)
    }

    pub(crate) fn block_at(
        &self,
        point: CanvasPoint,
        metrics: (f32, bool),
    ) -> Option<(&FileId, &CodeBlock)> {
        let node = self.snapshot()?.hit_test(point)?;
        let NodeId::File(file) = node else {
            return None;
        };
        let card = self.project_card(node, file)?;
        if crate::canvas::node::solid(card.bounds) {
            return None;
        }
        Some((file, card.hit(point, metrics)?))
    }
}
