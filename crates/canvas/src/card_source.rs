use num_traits::AsPrimitive;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use codeview_model::{ByteOffset, FileId};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Font, Hsla, InteractiveElement,
    IntoElement, LineLayout, MouseButton, ParentElement, Pixels, Point, Role, ShapedLine,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, TextAlign, TextRun,
    WeakEntity, Window, canvas,
    component::{ActiveTheme, Icon, Sizable as _},
    div, fill, font, point, px, size,
};
use smallvec::SmallVec;

use crate::canvas::{
    CanvasView, DiffRows, LineChange, SourceExcerpt, SourceLine,
    palette::dependency_edge,
    source::{SyntaxClass, code_paper},
};

mod columns;
mod geometry;
mod navigation;
mod tail;

use crate::canvas::navigation::Highlight;
pub(super) use columns::{EditColumns, RowBudget};
pub(super) use geometry::{
    BODY_INSETS, EDIT_ROW, EDIT_WIDTH, column_advance, edit_detail_zoom, edit_row_center, edit_size,
};
use geometry::{SourceGeometry, SourceRows};
pub(super) use navigation::{glyph_width, match_span, shape};

type RenderTargets = dyn Fn(&FileId, CodeRow<'_>, &App) -> Vec<(Range<usize>, AnyElement)>;

pub(super) type CodeTargets = Rc<CodeTargetLayer>;

pub(super) struct CodeTargetLayer {
    render: Box<RenderTargets>,
    visible: RefCell<Vec<(Bounds<Pixels>, CodeSide, ByteOffset)>>,
    frame: Cell<u64>,
}

impl CodeTargetLayer {
    pub(crate) const fn new(render: Box<RenderTargets>) -> Self {
        Self {
            render,
            visible: RefCell::new(Vec::new()),
            frame: Cell::new(0),
        }
    }

    pub(crate) fn begin_frame(&self) {
        self.visible.borrow_mut().clear();
        self.frame.set(self.frame.get().wrapping_add(1));
    }

    fn record(
        &self,
        bounds: Bounds<Pixels>,
        (side, line, fragment, start): (CodeSide, Option<usize>, usize, usize),
    ) {
        if let Some(byte) = line
            .and_then(|line| line.checked_add(fragment))
            .and_then(|base| base.checked_add(start))
            .and_then(|byte| u32::try_from(byte).ok())
        {
            self.visible
                .borrow_mut()
                .push((bounds, side, ByteOffset::new(byte)));
        }
    }

    pub(crate) fn offset_at(&self, position: Point<Pixels>) -> Option<(CodeSide, ByteOffset)> {
        self.visible
            .borrow()
            .iter()
            .rev()
            .find_map(|(bounds, side, offset)| {
                bounds.contains(&position).then_some((*side, *offset))
            })
    }

    pub(super) fn elements<'a>(
        &'a self,
        (file, mut row): (&FileId, CodeRow<'a>),
        (clip, cx): (Bounds<Pixels>, &App),
    ) -> impl Iterator<Item = (Bounds<Pixels>, AnyElement)> + 'a {
        let (shaped, code, tabs) = (row.shaped, row.code, row.tabs);
        let (side, line, offset) = (row.side, row.line_offset, row.fragment_offset);
        row.target_frame = self.frame.get();
        (self.render)(file, row, cx)
            .into_iter()
            .filter_map(move |(range, element)| {
                let start = range.start;
                let bounds = target_bounds((shaped, tabs), (code, clip), range)?;
                self.record(bounds, (side, line, offset, start));
                Some((bounds, element))
            })
    }
}

/// Версия исходника, задающая координаты строки и символа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodeSide {
    /// Текущий исходник сцены.
    #[default]
    Current,
    /// Базовый исходник сравнения.
    Base,
}

/// Строка карточки до расширения табуляции: диапазоны задаются в байтах UTF-8.
#[derive(Debug)]
pub struct CodeRow<'a> {
    side: CodeSide,
    index: usize,
    excerpt: &'a SourceExcerpt,
    source: &'a SourceLine,
    line_offset: Option<usize>,
    base_line_offset: Option<usize>,
    fragment_offset: usize,
    target_frame: u64,
    shaped: &'a LineLayout,
    code: Bounds<Pixels>,
    tabs: &'a [(usize, usize)],
}

impl<'a> CodeRow<'a> {
    pub(super) fn new(
        (side, index, excerpt): (CodeSide, usize, &'a SourceExcerpt),
        (fragment_offset, source): (usize, &'a SourceLine),
        (shaped, code, tabs): (&'a LineLayout, Bounds<Pixels>, &'a [(usize, usize)]),
    ) -> Self {
        Self {
            side,
            index,
            excerpt,
            source,
            line_offset: excerpt.line_offset(index),
            base_line_offset: None,
            fragment_offset,
            target_frame: 0,
            shaped,
            code,
            tabs,
        }
    }

    /// Версия, которой принадлежат байтовые смещения.
    pub const fn side(&self) -> CodeSide {
        self.side
    }

    pub(super) const fn with_base_line_offset(mut self, offset: Option<usize>) -> Self {
        self.base_line_offset = offset;
        self
    }

    /// Смещение базовой строки, если обе стороны используют общий текст в Unified.
    pub const fn base_line_offset(&self) -> Option<usize> {
        self.base_line_offset
    }

    /// Границы глифов в окне. Диапазон задан в байтах видимого фрагмента до расширения табуляции.
    pub fn glyph_bounds(&self, bytes: Range<usize>) -> Option<Bounds<Pixels>> {
        target_bounds((self.shaped, self.tabs), (self.code, self.code), bytes)
    }

    /// Исходник с диапазонами объявлений той же ревизии.
    pub const fn excerpt(&self) -> &'a SourceExcerpt {
        self.excerpt
    }

    /// Индекс строки с нуля в блоке исходника.
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Исходные фрагменты без преобразований для экрана.
    pub const fn source(&self) -> &'a SourceLine {
        self.source
    }

    /// Смещение исходной строки от начала документа, включая CRLF.
    pub const fn line_offset(&self) -> Option<usize> {
        self.line_offset
    }

    /// Смещение фрагмента от начала исходной строки в байтах UTF-8.
    pub const fn fragment_offset(&self) -> usize {
        self.fragment_offset
    }

    /// Метка для переиспользования целей только в пределах одного кадра холста.
    pub const fn target_frame(&self) -> impl Copy + Eq + use<> {
        self.target_frame
    }
}

struct TextRow {
    origin: Point<Pixels>,
    shaped: ShapedLine,
}

struct Frame {
    row: Pixels,
    marks: Vec<(Bounds<Pixels>, Hsla)>,
    numbers: Vec<TextRow>,
    text: Vec<TextRow>,
    elements: Vec<(Bounds<Pixels>, AnyElement)>,
    clip: Bounds<Pixels>,
    control_clip: Bounds<Pixels>,
}

impl Frame {
    fn element(
        &mut self,
        (bounds, element): (Bounds<Pixels>, AnyElement),
        (window, cx): (&mut Window, &mut App),
    ) {
        let clip = self.clip;
        self.push_element((clip, bounds, element), (window, cx));
    }

    fn push_element(
        &mut self,
        (clip, bounds, mut element): (Bounds<Pixels>, Bounds<Pixels>, AnyElement),
        (window, cx): (&mut Window, &mut App),
    ) {
        let clip = clip.intersect(&bounds);
        if clip.size.width > px(0.) && clip.size.height > px(0.) {
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                element.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
            });
            self.elements.push((clip, element));
        }
    }

    fn paint(self, window: &mut Window, cx: &mut App) {
        for (bounds, color) in self.marks {
            window.paint_quad(fill(bounds, color));
        }
        for number in self.numbers {
            number.paint(self.row, (window, cx));
        }
        for (clip, mut element) in self.elements {
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                element.paint(window, cx);
            });
        }
        window.with_content_mask(Some(ContentMask { bounds: self.clip }), |window| {
            for row in self.text {
                row.paint(self.row, (window, cx));
            }
        });
    }
}

impl TextRow {
    fn paint(self, row: Pixels, (window, cx): (&mut Window, &mut App)) {
        if let Err(error) = self
            .shaped
            .paint(self.origin, row, TextAlign::Left, None, window, cx)
        {
            tracing::debug!(%error, "не удалось нарисовать строку исходника");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeMarks {
    Hidden,
    Gutter,
    Highlighted,
}

struct CardSource {
    columns: EditColumns,
    highlight: Option<Highlight>,
    source: Arc<SourceExcerpt>,
    zoom: f32,
    strips: bool,
    graph: bool,
    changes: ChangeMarks,
    font: Font,
    font_size: Pixels,
    targets: Option<(FileId, CodeTargets)>,
    dependency_rows: Option<Arc<[usize]>>,
    folded: Option<(FileId, Arc<DiffRows>, WeakEntity<CanvasView>)>,
}

impl CardSource {
    fn prepaint(
        self,
        bounds: Bounds<Pixels>,
        (window, cx): (&mut Window, &mut App),
    ) -> SmallVec<[Frame; 1]> {
        let clip = window.content_mask().bounds;
        let mut frames = SmallVec::new();
        let width = f32::from(bounds.size.width) / AsPrimitive::<f32>::as_(self.columns.count());
        for column in 0..self.columns.count() {
            let mut region = bounds;
            region.origin.x =
                px(width.mul_add(AsPrimitive::<f32>::as_(column), bounds.left().into()));
            region.size.width = px(width);
            if !region.intersects(&clip) {
                continue;
            }
            let start = column.saturating_mul(self.columns.rows());
            let end = start
                .saturating_add(self.columns.rows())
                .min(self.display_len());
            frames.push(self.paint_column((region, start..end), (window, cx)));
        }
        frames
    }

    fn paint_column(
        &self,
        (bounds, range): (Bounds<Pixels>, Range<usize>),
        (window, cx): (&mut Window, &mut App),
    ) -> Frame {
        let system = window.text_system();
        let (column, digit) = navigation::advances(system, &self.font, self.font_size);
        let clip = if self.strips {
            strip_clip(window)
        } else {
            window.content_mask().bounds
        };
        let geometry = self
            .geometry((bounds, clip), (digit, window))
            .in_column(range);
        let mut frame = Frame {
            row: geometry.row_height(),
            marks: Vec::new(),
            numbers: Vec::new(),
            text: Vec::new(),
            elements: Vec::new(),
            clip: geometry.code_clip(),
            control_clip: geometry.gutter_clip(),
        };
        let number_ink = cx.theme().muted_foreground;
        let rows = geometry.visible_rows();
        if self.changes != ChangeMarks::Hidden {
            self.paint_changes((&mut frame, &geometry, rows.clone()), (window, cx));
        }
        frame
            .marks
            .extend(self.dependency_marks(&geometry, rows.clone()));
        let visible = if self.strips {
            geometry.strip_rows(rows, window.scale_factor())
        } else {
            rows.step_by(1)
        };
        let mut painter = ColumnPainter {
            card: self,
            geometry,
            frame: &mut frame,
            clip,
            column,
            number_ink,
        };
        for index in visible {
            painter.paint_row(index, (window, cx));
        }
        frame
    }

    fn geometry(
        &self,
        (bounds, clip): (Bounds<Pixels>, Bounds<Pixels>),
        (digit, window): (Pixels, &Window),
    ) -> SourceGeometry {
        let count = self.display_len();
        let (rem, rows) = if self.graph {
            let zoom = self.zoom;
            (
                px(16.),
                SourceRows::Edit {
                    count,
                    logical_count: self.source.lines().len(),
                    zoom,
                },
            )
        } else {
            (window.rem_size(), SourceRows::Dynamic(count))
        };
        SourceGeometry::new(
            (bounds, clip),
            (px(f32::from(rem) * self.zoom), digit),
            rows,
        )
    }

    fn display_len(&self) -> usize {
        self.folded.as_ref().map_or_else(
            || self.source.lines().len(),
            |(_, rows, _)| rows.display_len(),
        )
    }

    fn paint_changes(
        &self,
        (frame, geometry, rows): (&mut Frame, &SourceGeometry, Range<usize>),
        (window, cx): (&Window, &App),
    ) {
        if let Some((_, folded, _)) = &self.folded {
            for display in rows {
                let Some(logical) = folded.logical_row(display) else {
                    continue;
                };
                let Some(change) = self.source.line_change(logical) else {
                    continue;
                };
                self.paint_change(
                    (frame, geometry, display..display.saturating_add(1), change),
                    (window, cx),
                );
            }
            return;
        }
        for (range, change) in self.source.line_change_runs(rows) {
            self.paint_change((frame, geometry, range, change), (window, cx));
        }
    }

    fn paint_change(
        &self,
        (frame, geometry, range, change): (&mut Frame, &SourceGeometry, Range<usize>, LineChange),
        (window, cx): (&Window, &App),
    ) {
        let theme = cx.theme();
        let (glyph, color) = match change {
            LineChange::Added => ("+", theme.success),
            LineChange::Modified => ("~", theme.info),
        };
        let bounds = if self.strips {
            geometry.marker(range.clone())
        } else {
            geometry.change_mark(range.clone())
        };
        if self.changes == ChangeMarks::Highlighted
            && bounds.size.width > px(0.0)
            && bounds.size.height > px(0.0)
        {
            frame.marks.push((
                bounds,
                if self.strips {
                    color
                } else {
                    color.opacity(0.24)
                },
            ));
        }
        if !self.strips && geometry.numbers_visible() {
            let run = text_run(&self.font, color, glyph.len());
            let line = window
                .text_system()
                .shape_line(glyph.into(), self.font_size, &[run], None);
            for index in range {
                frame.numbers.push(TextRow {
                    origin: geometry.change_marker_origin(index),
                    shaped: line.clone(),
                });
            }
        }
    }

    fn dependency_marks<'a>(
        &'a self,
        geometry: &'a SourceGeometry,
        rows: Range<usize>,
    ) -> impl Iterator<Item = (Bounds<Pixels>, Hsla)> + 'a {
        let dependencies = self
            .dependency_rows
            .as_deref()
            .filter(|_| !self.strips)
            .unwrap_or_default();
        let color = dependency_edge().opacity(0.55);
        let folded = self.folded.as_ref().map(|(_, rows, _)| rows.as_ref());
        geometry
            .dependency_marks((dependencies, rows), folded)
            .map(move |bounds| (bounds, color))
    }
}

struct ColumnPainter<'a> {
    card: &'a CardSource,
    geometry: SourceGeometry,
    frame: &'a mut Frame,
    clip: Bounds<Pixels>,
    column: Pixels,
    number_ink: Hsla,
}

struct RowFragment<'a> {
    display: usize,
    index: usize,
    code: Bounds<Pixels>,
    offset: usize,
    line: &'a SourceLine,
}

impl<'a> ColumnPainter<'a> {
    fn paint_row(&mut self, index: usize, (window, cx): (&mut Window, &mut App)) {
        let Some(row) = self.fragment(index, (window, cx)) else {
            return;
        };
        if !self.card.strips && self.geometry.numbers_visible() {
            self.paint_number((row.display, row.index), window);
        }
        if !row.code.intersects(&self.frame.clip) {
            return;
        }
        if self.card.strips {
            self.paint_strip(&row);
        } else {
            self.paint_text(&row, (window, cx));
        }
    }

    fn paint_number(&mut self, (display, logical): (usize, usize), window: &Window) {
        let number = logical.saturating_add(1).to_string();
        let run = text_run(&self.card.font, self.number_ink, number.len());
        let shaped =
            window
                .text_system()
                .shape_line(number.into(), self.card.font_size, &[run], None);
        self.frame.numbers.push(TextRow {
            origin: self.geometry.number_origin(display, shaped.width),
            shaped,
        });
    }

    fn projected_line(
        &mut self,
        index: usize,
        (window, cx): (&mut Window, &mut App),
    ) -> Option<(usize, Option<&'a SourceLine>)> {
        let Some((file, rows, owner)) = &self.card.folded else {
            return Some((index, None));
        };
        let logical = rows.logical_row(index)?;
        if !self.card.strips
            && let Some(expanded) = rows.fold_control(logical)
        {
            self.paint_fold_control((file, owner, logical, expanded, index), (window, cx));
        }
        Some((logical, rows.folded_line(logical)))
    }

    fn fragment(
        &mut self,
        display: usize,
        (window, cx): (&mut Window, &mut App),
    ) -> Option<RowFragment<'a>> {
        let mut code = self.geometry.code_row(display);
        let source = &self.card.source;
        let (index, folded_line) = self.projected_line(display, (window, cx))?;
        let (offset, line) = if let Some(line) = folded_line {
            (0, line)
        } else if self.card.graph {
            let pages = source.pages(index);
            let page = if pages.len() > 1 && !self.card.strips {
                self.paint_controls((index, pages.len(), &mut code), (window, cx))?
            } else {
                0
            };
            pages.get(page)?
        } else {
            (0, source.lines().get(index)?)
        };
        Some(RowFragment {
            display,
            index,
            code,
            offset,
            line,
        })
    }

    fn paint_fold_control(
        &mut self,
        (file, owner, logical, expanded, display): (
            &FileId,
            &WeakEntity<CanvasView>,
            usize,
            bool,
            usize,
        ),
        (window, cx): (&mut Window, &mut App),
    ) {
        let action = if expanded { "Collapse" } else { "Expand" };
        let id = SharedString::from(format!(
            "fold-body:{}:{}:{logical}",
            file.root().as_uuid(),
            file.path().as_str()
        ));
        let file = file.clone();
        let owner = owner.clone();
        let icon = if expanded {
            gpui_kit::assets::IconName::ChevronDown
        } else {
            gpui_kit::assets::IconName::ChevronRight
        };
        let control = div()
            .id(id)
            .test_support()
            .role(Role::Button)
            .aria_label(format!(
                "{action} body at line {}",
                logical.saturating_add(1)
            ))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .cursor_pointer()
            .block_mouse_except_scroll()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(view) = owner.upgrade() {
                    view.update(cx, |view, cx| {
                        view.toggle_body((file.clone(), logical), cx);
                    });
                }
            })
            .child(
                Icon::new(icon)
                    .xsmall()
                    .size(px(f32::from(self.card.font_size) * 0.75)),
            )
            .into_any_element();
        let bounds = self.geometry.fold_control(display);
        self.frame
            .push_element((self.frame.control_clip, bounds, control), (window, cx));
    }

    fn paint_controls(
        &mut self,
        (index, pages, code): (usize, usize, &mut Bounds<Pixels>),
        (window, cx): (&mut Window, &mut App),
    ) -> Option<usize> {
        let card = self.card;
        let parts = tail::LineParts::new(Arc::clone(&card.source), index, pages);
        let initial = card
            .highlight
            .filter(|hit| hit.row == index)
            .map(|hit| hit.page);
        let state = window.use_keyed_state(parts.key(initial), cx, |_, cx| {
            tail::Tail::new(initial.unwrap_or_default(), cx)
        });
        let page = state.read(cx).page(pages);
        let width = navigation::control_width(card.zoom, code.size.width);
        code.size.width = px(f32::from(code.size.width) - f32::from(width));
        let control = Bounds::new(code.top_right(), size(width, code.size.height));
        let reader = state.read(cx).reader(code.size.height);
        let element = parts.control((state, card.zoom), cx);
        self.frame.element((control, element), (window, cx));
        if let Some(reader) = reader {
            self.frame.element((*code, reader), (window, cx));
            return None;
        }
        Some(page)
    }

    fn paint_strip(&mut self, row: &RowFragment<'_>) {
        let mut code = row.code;
        let cell = f32::from(self.column).min(
            f32::from(code.size.width) / AsPrimitive::<f32>::as_(crate::canvas::source::TEXT_CELLS),
        );
        let origin = f32::from(code.left());
        code.size.width = code
            .size
            .width
            .min(px(f32::from(self.frame.clip.right()) - origin));
        if let Some(block) = self.card.source.block_at_row(row.index) {
            let columns = block.columns();
            let left = px(cell.mul_add(AsPrimitive::<f32>::as_(columns.start), origin));
            let right = code.right().min(px(
                cell.mul_add(AsPrimitive::<f32>::as_(columns.end), origin)
            ));
            if left < right {
                let bounds =
                    Bounds::from_corners(point(left, code.top()), point(right, code.bottom()));
                self.frame
                    .marks
                    .push((bounds, dependency_edge().opacity(0.42)));
            }
        }
        self.frame.marks.extend(
            run_rects(row.line, code, cell)
                .filter(|(rect, _)| self.clip.intersects(rect))
                .map(|(rect, class)| (rect, class.ink())),
        );
    }

    fn paint_text(&mut self, row: &RowFragment<'_>, (window, cx): (&mut Window, &mut App)) {
        let card = self.card;
        if row.line.spans().is_empty() && card.highlight.is_none_or(|hit| hit.row != row.index) {
            return;
        }
        let (shaped, tabs) = navigation::shape(
            (window.text_system(), &card.font, card.font_size),
            row.line,
            card.graph.then_some(row.code.size.width),
        );
        if card.highlight.is_some() || card.targets.is_some() {
            let code = CodeRow::new(
                (CodeSide::Current, row.index, &card.source),
                (row.offset, row.line),
                (&shaped, row.code, &tabs),
            );
            self.paint_highlight(&code, cx);
            self.paint_targets(code, (window, cx));
        }
        self.frame.text.push(TextRow {
            origin: row.code.origin,
            shaped,
        });
    }

    fn paint_highlight(&mut self, row: &CodeRow<'_>, cx: &App) {
        let (Some(hit), Some(base)) = (self.card.highlight, row.line_offset) else {
            return;
        };
        let location = (hit, base.saturating_add(row.fragment_offset));
        if let Some(bounds) = navigation::mark((row.shaped, row.tabs), row.code, location)
            && bounds.intersects(&self.frame.clip)
        {
            self.frame.marks.push((
                bounds.intersect(&self.frame.clip),
                cx.theme().warning.opacity(0.5),
            ));
        }
    }

    fn paint_targets(&mut self, row: CodeRow<'_>, (window, cx): (&mut Window, &mut App)) {
        let Some((file, targets)) = &self.card.targets else {
            return;
        };
        let clip = self.frame.clip.intersect(&row.code);
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for (bounds, mut element) in targets.elements((file, row), (clip, cx)) {
                let available = bounds.size.map(AvailableSpace::Definite);
                element.prepaint_as_root(bounds.origin, available, window, cx);
                self.frame.elements.push((clip, element));
            }
        });
    }
}

pub(super) fn expand_tabs(tabs: &[(usize, usize)], byte: usize) -> usize {
    tabs.iter()
        .take_while(|(at, _)| *at < byte)
        .fold(byte, |offset, (_, extra)| offset.saturating_add(*extra))
}

fn target_bounds(
    (shaped, tabs): (&LineLayout, &[(usize, usize)]),
    (code, clip): (Bounds<Pixels>, Bounds<Pixels>),
    range: Range<usize>,
) -> Option<Bounds<Pixels>> {
    let range = expand_tabs(tabs, range.start)..expand_tabs(tabs, range.end);
    let (left, right) = shaped_extent(shaped, range)?;
    let bounds = Bounds::new(
        point(px(f32::from(code.left()) + f32::from(left)), code.top()),
        size(px(f32::from(right) - f32::from(left)), code.size.height),
    )
    .intersect(&clip);
    (bounds.size.width > px(0.0) && bounds.size.height > px(0.0)).then_some(bounds)
}

fn shaped_extent(shaped: &LineLayout, range: Range<usize>) -> Option<(Pixels, Pixels)> {
    let glyphs = || shaped.runs.iter().flat_map(|run| &run.glyphs);
    if glyphs().map(|glyph| glyph.index).is_sorted() {
        return Some((
            shaped.x_for_index(range.start),
            shaped.x_for_index(range.end),
        ));
    }

    // В строках с bidi логический byte offset и порядок глифов различаются.
    let mut positions = glyphs()
        .filter(|glyph| range.contains(&glyph.index))
        .map(|glyph| glyph.position.x);
    let first = positions.next()?;
    let (left, last) = positions.fold((first, first), |(left, right), x| {
        (left.min(x), right.max(x))
    });
    let right = glyphs()
        .map(|glyph| glyph.position.x)
        .filter(|&x| x > last)
        .fold(shaped.width, Pixels::min);
    Some((left, right))
}

pub(super) struct GraphSource {
    pub(super) world_width: f32,
    pub(super) highlight: Option<Highlight>,
    pub(super) zoom: f32,
    pub(super) strips: bool,
    pub(super) targets: Option<(FileId, CodeTargets)>,
    pub(super) dependency_rows: Option<Arc<[usize]>>,
    pub(super) folded: Option<(FileId, Arc<DiffRows>, WeakEntity<CanvasView>)>,
}

pub(super) fn render(
    source: Arc<SourceExcerpt>,
    (graph, diff_visible, highlight_changes): (Option<GraphSource>, bool, bool),
    cx: &App,
) -> impl IntoElement {
    let is_graph = graph.is_some();
    let GraphSource {
        world_width,
        highlight,
        zoom,
        strips,
        targets,
        dependency_rows,
        folded,
    } = graph.unwrap_or(GraphSource {
        world_width: AsPrimitive::<f32>::as_(EDIT_WIDTH),
        highlight: None,
        zoom: 1.0,
        strips: false,
        targets: None,
        dependency_rows: None,
        folded: None,
    });
    let display_len = folded
        .as_ref()
        .map_or_else(|| source.lines().len(), |(_, rows, _)| rows.display_len());
    let column_width = if folded.is_some() {
        AsPrimitive::<f32>::as_(EDIT_WIDTH)
    } else {
        world_width
    };
    let source = CardSource {
        columns: EditColumns::from_width(display_len, column_width),
        highlight,
        source,
        zoom,
        strips,
        graph: is_graph,
        changes: if !diff_visible {
            ChangeMarks::Hidden
        } else if highlight_changes {
            ChangeMarks::Highlighted
        } else {
            ChangeMarks::Gutter
        },
        font: font(cx.theme().mono_font_family.clone()),
        font_size: px(f32::from(cx.theme().mono_font_size) * zoom),
        targets,
        dependency_rows,
        folded,
    };
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(code_paper())
        .child(
            canvas(
                move |bounds, window, cx| source.prepaint(bounds, (window, cx)),
                |_, frames, window, cx| {
                    for frame in frames {
                        frame.paint(window, cx);
                    }
                },
            )
            .size_full(),
        )
}

fn strip_clip(window: &Window) -> Bounds<Pixels> {
    // GPUI привязывает границы штриха к пикселям и округляет маску наружу.
    let margin = px(2.0 / window.scale_factor());
    window.content_mask().bounds.dilate(margin)
}

type TabOffsets = SmallVec<[(usize, usize); 4]>;

fn styled_line(line: &SourceLine, font: &Font) -> (String, Vec<TextRun>, TabOffsets) {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(line.spans().len());
    let mut tabs = TabOffsets::new();
    let mut offset = 0_usize;
    let mut column = 0_usize;
    for span in line.spans() {
        let start = text.len();
        for ch in span.text().chars() {
            let advance = column_advance(ch, column);
            if ch == '\t' {
                text.extend(std::iter::repeat_n(' ', advance));
                if advance > 1 {
                    tabs.push((offset, advance.saturating_sub(1)));
                }
            } else {
                text.push(ch);
            }
            column = column.saturating_add(advance);
            offset = offset.saturating_add(ch.len_utf8());
        }
        runs.push(text_run(
            font,
            span.class().ink(),
            text.len().saturating_sub(start),
        ));
    }
    (text, runs, tabs)
}

fn text_run(font: &Font, color: Hsla, len: usize) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

pub(super) fn run_rects(
    line: &SourceLine,
    bounds: Bounds<Pixels>,
    column: f32,
) -> impl Iterator<Item = (Bounds<Pixels>, SyntaxClass)> + '_ {
    let bounds = bounds.map(f32::from);
    let height = bounds.size.height / 3.0;
    line_runs(line).map_while(move |(start, end, class)| {
        let left = column * AsPrimitive::<f32>::as_(start);
        if left >= bounds.size.width {
            return None;
        }
        let right = (column * AsPrimitive::<f32>::as_(end)).min(bounds.size.width);
        let rect = Bounds::new(
            point(px(bounds.left() + left), px(bounds.top() + height)),
            size(px(right - left), px(height)),
        );
        Some((rect, class))
    })
}

fn line_runs(line: &SourceLine) -> impl Iterator<Item = (usize, usize, SyntaxClass)> + '_ {
    let mut column = 0_usize;
    let mut run = None;
    line.spans()
        .iter()
        .flat_map(|span| span.text().chars().map(move |ch| Some((ch, span.class()))))
        .chain(std::iter::once(None))
        .filter_map(move |item| {
            let Some((ch, class)) = item else {
                return run.take();
            };
            let start = column;
            column = column.saturating_add(column_advance(ch, column));
            if ch.is_whitespace() {
                return run.take();
            }
            if let Some((_, end, previous)) = &mut run
                && *previous == class
            {
                *end = column;
                return None;
            }
            run.replace((start, column, class))
        })
}

#[cfg(test)]
mod tests {
    use super::{
        SourceExcerpt, SourceGeometry, SourceRows, SyntaxClass, line_runs, styled_line,
        target_bounds,
    };
    use gpui_kit::{
        Bounds, FontId, GlyphId, LineLayout, Rgba, ShapedGlyph, ShapedRun, font, point, px, rgb,
        size,
    };

    #[test]
    fn distant_runs_keep_indent_tab_stops_gaps_and_syntax_roles() {
        let source = SourceExcerpt::new(" \tlet n = 42;");
        assert_eq!(
            line_runs(source.lines().first().expect("source line")).collect::<Vec<_>>(),
            [
                (4, 7, SyntaxClass::KEYWORD),
                (8, 9, SyntaxClass::PLAIN),
                (10, 11, SyntaxClass::PLAIN),
                (12, 14, SyntaxClass::NUMBER),
                (14, 15, SyntaxClass::PLAIN),
            ]
        );
    }

    #[test]
    fn shaped_text_runs_keep_distinct_colors_for_keyword_and_declaration() {
        let source = SourceExcerpt::new("\tlet type");
        let line = source.lines().first().expect("строка исходника");
        let (text, runs, _) = styled_line(line, &font("monospace"));
        assert_eq!(text, "    let type");
        let keyword = runs.get(1).expect("цвет слова let");
        let declaration = runs.last().expect("цвет слова type");
        assert_eq!(keyword.len, 3);
        assert_eq!(declaration.len, 4);
        assert!((Rgba::from(keyword.color).g - rgb(0x00ff_7b72).g).abs() <= 0.5 / 255.0);
        assert!((Rgba::from(declaration.color).g - rgb(0x00ff_a657).g).abs() <= 0.5 / 255.0);
    }

    #[test]
    fn panned_row_ten_uses_shaped_unicode_and_tab_positions_without_gutter_hits() {
        let source = SourceExcerpt::new("\t猫 café");
        let line = source.lines().first().expect("строка исходника");
        let (text, _, tabs) = styled_line(line, &font("monospace"));
        assert_eq!(text, "    猫 café");
        // Модель результата шейпера: CJK-глиф шире ASCII, а é занимает два байта.
        let shaped = LineLayout {
            width: px(56.0),
            len: text.len(),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: [
                    (0, 0.),
                    (1, 5.),
                    (2, 10.),
                    (3, 15.),
                    (4, 20.),
                    (7, 33.),
                    (8, 38.),
                    (9, 43.),
                    (10, 48.),
                    (11, 51.),
                ]
                .into_iter()
                .map(|(index, x)| ShapedGlyph {
                    id: GlyphId(0),
                    position: point(px(x), px(0.)),
                    index,
                    is_emoji: false,
                })
                .collect(),
            }],
            ..LineLayout::default()
        };
        let viewport = Bounds::new(point(px(170.), px(0.)), size(px(28.), px(20.)));
        let body = Bounds::new(point(px(100.), px(-164.)), size(px(130.), px(400.)));
        let geometry =
            SourceGeometry::new((body, viewport), (px(16.), px(8.)), SourceRows::Dynamic(20));
        assert_eq!(geometry.visible_rows(), 8..10);
        let row = geometry.code_row(9);
        let target = target_bounds((&shaped, &tabs), (row, geometry.code_clip()), 5..10)
            .expect("visible identifier on row ten");
        assert_eq!(
            target,
            Bounds::new(point(px(182.), px(6.)), size(px(16.), px(14.)))
        );
        assert!(
            !target.contains(&point(px(171.), px(7.))),
            "blank before identifier"
        );
        assert!(
            !target.contains(&geometry.marker(9..10).origin),
            "git gutter"
        );
    }
}
