use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use codeview_model::{ByteOffset, FileId};
use gpui_kit::{component::ActiveTheme, *};
use smallvec::SmallVec;

use crate::{
    LineChange, SourceExcerpt, SourceLine,
    palette::dependency_edge,
    source::{SyntaxClass, code_paper},
};

mod geometry;
mod navigation;
mod tail;

use crate::navigation::Highlight;
pub(crate) use geometry::{
    BODY_INSETS, EDIT_DETAIL_ZOOM, EDIT_ROW, EDIT_WIDTH, column_advance, edit_row_center, edit_size,
};
use geometry::{SourceGeometry, SourceRows};
pub(crate) use navigation::match_span;

type RenderTargets = dyn Fn(&FileId, CodeRow<'_>, &App) -> Vec<(Range<usize>, AnyElement)>;

pub(crate) type CodeTargets = Rc<CodeTargetLayer>;

pub(crate) struct CodeTargetLayer {
    render: Box<RenderTargets>,
    visible: RefCell<Vec<(Bounds<Pixels>, ByteOffset)>>,
}

impl CodeTargetLayer {
    pub(crate) const fn new(render: Box<RenderTargets>) -> Self {
        Self {
            render,
            visible: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn begin_frame(&self) {
        self.visible.borrow_mut().clear();
    }

    fn record(
        &self,
        bounds: Bounds<Pixels>,
        (line, fragment, start): (Option<usize>, usize, usize),
    ) {
        if let Some(byte) = line
            .and_then(|line| line.checked_add(fragment))
            .and_then(|base| base.checked_add(start))
            .and_then(|byte| u32::try_from(byte).ok())
        {
            self.visible
                .borrow_mut()
                .push((bounds, ByteOffset::new(byte)));
        }
    }

    pub(crate) fn offset_at(&self, position: Point<Pixels>) -> Option<ByteOffset> {
        self.visible
            .borrow()
            .iter()
            .rev()
            .find_map(|(bounds, offset)| bounds.contains(&position).then_some(*offset))
    }
}

/// Строка карточки до расширения табуляции: диапазоны задаются в байтах UTF-8.
#[derive(Debug)]
pub struct CodeRow<'a> {
    index: usize,
    excerpt: &'a SourceExcerpt,
    source: &'a SourceLine,
    line_offset: Option<usize>,
    fragment_offset: usize,
    shaped: &'a LineLayout,
    code: Bounds<Pixels>,
    tabs: &'a [(usize, usize)],
}

impl<'a> CodeRow<'a> {
    /// Границы глифов в окне. Диапазон задан в байтах видимого фрагмента до расширения табуляции.
    pub fn glyph_bounds(&self, bytes: Range<usize>) -> Option<Bounds<Pixels>> {
        target_bounds(self.shaped, self.code, self.code, self.tabs, bytes)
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
    targets: Vec<AnyElement>,
    clip: Bounds<Pixels>,
}

impl Frame {
    fn element(
        &mut self,
        (bounds, mut element): (Bounds<Pixels>, AnyElement),
        (window, cx): (&mut Window, &mut App),
    ) {
        let clip = self.clip.intersect(&bounds);
        if clip.size.width > px(0.) && clip.size.height > px(0.) {
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                element.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
            });
            self.targets.push(element);
        }
    }

    fn paint(self, window: &mut Window, cx: &mut App) {
        for (bounds, color) in self.marks {
            window.paint_quad(fill(bounds, color));
        }
        for number in self.numbers {
            number.paint(self.row, window, cx);
        }
        window.with_content_mask(Some(ContentMask { bounds: self.clip }), |window| {
            for mut target in self.targets {
                target.paint(window, cx);
            }
            for row in self.text {
                row.paint(self.row, window, cx);
            }
        });
    }
}

impl TextRow {
    fn paint(self, row: Pixels, window: &mut Window, cx: &mut App) {
        if let Err(error) = self
            .shaped
            .paint(self.origin, row, TextAlign::Left, None, window, cx)
        {
            tracing::debug!(%error, "не удалось нарисовать строку исходника");
        }
    }
}

struct CardSource {
    highlight: Option<Highlight>,
    source: Arc<SourceExcerpt>,
    zoom: f32,
    strips: bool,
    graph: bool,
    diff_visible: bool,
    highlight_changes: bool,
    font: Font,
    font_size: Pixels,
    targets: Option<(FileId, CodeTargets)>,
    dependency_rows: Option<Arc<[usize]>>,
}

impl CardSource {
    fn prepaint(self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Frame {
        let system = window.text_system();
        let (column, digit) = navigation::advances(system, &self.font, self.font_size);
        let clip = if self.strips {
            strip_clip(window)
        } else {
            window.content_mask().bounds
        };
        let lines = self.source.lines();
        let rows = if self.graph {
            SourceRows::Edit {
                count: lines.len(),
                zoom: self.zoom,
            }
        } else {
            SourceRows::Dynamic(lines.len())
        };
        let geometry = SourceGeometry::new(
            bounds,
            clip,
            if self.graph {
                px(16.)
            } else {
                window.rem_size()
            } * self.zoom,
            digit,
            rows,
        );
        let mut frame = Frame {
            row: geometry.row_height(),
            marks: Vec::new(),
            numbers: Vec::new(),
            text: Vec::new(),
            targets: Vec::new(),
            clip: geometry.code_clip(),
        };
        let theme = cx.theme();
        let number_ink = theme.muted_foreground;
        let rows = geometry.visible_rows();
        if self.diff_visible {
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
        for index in visible {
            if !self.strips && geometry.numbers_visible() {
                let number = index.saturating_add(1).to_string();
                let run = text_run(&self.font, number_ink, number.len());
                let number =
                    window
                        .text_system()
                        .shape_line(number.into(), self.font_size, &[run], None);
                frame.numbers.push(TextRow {
                    origin: geometry.number_origin(index, number.width),
                    shaped: number,
                });
            }
            let mut code = geometry.code_row(index);
            let (offset, line) = if self.graph {
                let pages = self.source.pages(index);
                let mut page = 0;
                if pages.len() > 1 && !self.strips {
                    let parts = tail::LineParts::new(self.source.clone(), index, pages.len());
                    let initial = self
                        .highlight
                        .filter(|hit| hit.row == index)
                        .map(|hit| hit.page);
                    let state = window.use_keyed_state(parts.key(initial), cx, |_, cx| {
                        tail::Tail::new(initial.unwrap_or_default(), cx)
                    });
                    page = state.read(cx).page(pages.len());
                    let width = navigation::control_width(self.zoom, code.size.width);
                    code.size.width -= width;
                    let control = Bounds::new(code.top_right(), size(width, code.size.height));
                    let reader = state.read(cx).reader(code.size.height);
                    frame.element((control, parts.control(state, self.zoom, cx)), (window, cx));
                    if let Some(reader) = reader {
                        frame.element((code, reader), (window, cx));
                        continue;
                    }
                }
                let Some((_, offset, line)) = self.source.visual_row(pages.start + page) else {
                    continue;
                };
                (offset, line)
            } else {
                let Some(line) = lines.get(index) else {
                    continue;
                };
                (0, line)
            };
            if self.strips {
                if !code.intersects(&frame.clip) {
                    continue;
                }
                code.size.width = code.size.width.min(frame.clip.right() - code.left());
                let cell = column
                    .min(geometry.code_row(index).size.width / crate::source::TEXT_CELLS as f32);
                if let Some(block) = self.source.block_at_row(index) {
                    let columns = block.columns();
                    let left = code.left() + cell * columns.start as f32;
                    let right = code.right().min(code.left() + cell * columns.end as f32);
                    if left < right {
                        let bounds = Bounds::from_corners(
                            point(left, code.top()),
                            point(right, code.bottom()),
                        );
                        frame.marks.push((bounds, dependency_edge().opacity(0.42)));
                    }
                }
                frame.marks.extend(
                    run_rects(line, code, cell)
                        .filter(|(rect, _)| clip.intersects(rect))
                        .map(|(rect, class)| (rect, class.ink())),
                );
                continue;
            }
            if !code.intersects(&frame.clip)
                || (line.spans().is_empty() && self.highlight.is_none_or(|hit| hit.row != index))
            {
                continue;
            }
            let (shaped, tabs) = navigation::shape(
                (window.text_system(), &self.font, self.font_size),
                line,
                self.graph.then_some(code.size.width),
            );
            if let Some(hit) = self.highlight
                && let Some(base) = self.source.line_offset(index)
                && let Some(bounds) = navigation::mark((&shaped, &tabs), code, (hit, base + offset))
                && bounds.intersects(&frame.clip)
            {
                frame.marks.push((
                    bounds.intersect(&frame.clip),
                    cx.theme().warning.opacity(0.5),
                ));
            }
            if let Some((file, targets)) = &self.targets {
                let clip = frame.clip.intersect(&code);
                let mask = Some(ContentMask { bounds: clip });
                window.with_content_mask(mask, |window| {
                    for (range, mut element) in (targets.render)(
                        file,
                        CodeRow {
                            index,
                            excerpt: &self.source,
                            source: line,
                            line_offset: self.source.line_offset(index),
                            fragment_offset: offset,
                            shaped: &shaped,
                            code,
                            tabs: &tabs,
                        },
                        cx,
                    ) {
                        let start = range.start;
                        if let Some(bounds) = target_bounds(&shaped, code, clip, &tabs, range) {
                            targets.record(bounds, (self.source.line_offset(index), offset, start));
                            let available = bounds.size.map(AvailableSpace::Definite);
                            element.prepaint_as_root(bounds.origin, available, window, cx);
                            frame.targets.push(element);
                        }
                    }
                });
            }
            frame.text.push(TextRow {
                origin: code.origin,
                shaped,
            });
        }
        frame
    }

    fn paint_changes(
        &self,
        (frame, geometry, rows): (&mut Frame, &SourceGeometry, Range<usize>),
        (window, cx): (&Window, &App),
    ) {
        let theme = cx.theme();
        for (range, change) in self.source.line_change_runs(rows) {
            let (glyph, color) = match change {
                LineChange::Added => ("+", theme.success),
                LineChange::Modified => ("~", theme.info),
            };
            let bounds = if self.strips {
                geometry.marker(range.clone())
            } else {
                geometry.change_mark(range.clone())
            };
            if self.highlight_changes && bounds.size.width > px(0.0) && bounds.size.height > px(0.0)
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
                let line =
                    window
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
        geometry
            .dependency_marks(dependencies, rows)
            .map(move |bounds| (bounds, color))
    }
}

fn expand_tabs(tabs: &[(usize, usize)], byte: usize) -> usize {
    byte + tabs
        .iter()
        .take_while(|(at, _)| *at < byte)
        .map(|(_, extra)| extra)
        .sum::<usize>()
}

fn target_bounds(
    shaped: &LineLayout,
    code: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    tabs: &[(usize, usize)],
    range: Range<usize>,
) -> Option<Bounds<Pixels>> {
    let range = expand_tabs(tabs, range.start)..expand_tabs(tabs, range.end);
    let (left, right) = shaped_extent(shaped, range)?;
    let bounds = Bounds::new(
        code.origin + point(left, px(0.0)),
        size(right - left, code.size.height),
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
    pub(super) highlight: Option<Highlight>,
    pub(super) zoom: f32,
    pub(super) strips: bool,
    pub(super) targets: Option<(FileId, CodeTargets)>,
    pub(super) dependency_rows: Option<Arc<[usize]>>,
}

pub(super) fn render(
    source: Arc<SourceExcerpt>,
    (graph, diff_visible, highlight_changes): (Option<GraphSource>, bool, bool),
    cx: &App,
) -> impl IntoElement {
    let is_graph = graph.is_some();
    let GraphSource {
        highlight,
        zoom,
        strips,
        targets,
        dependency_rows,
    } = graph.unwrap_or(GraphSource {
        highlight: None,
        zoom: 1.0,
        strips: false,
        targets: None,
        dependency_rows: None,
    });
    let source = CardSource {
        highlight,
        source,
        zoom,
        strips,
        graph: is_graph,
        diff_visible,
        highlight_changes,
        font: font(cx.theme().mono_font_family.clone()),
        font_size: cx.theme().mono_font_size * zoom,
        targets,
        dependency_rows,
    };
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(code_paper())
        .child(
            canvas(
                move |bounds, window, cx| source.prepaint(bounds, window, cx),
                |_, frame, window, cx| frame.paint(window, cx),
            )
            .size_full(),
        )
}

fn strip_clip(window: &Window) -> Bounds<Pixels> {
    // GPUI привязывает границы штриха к пикселям и округляет маску наружу.
    let margin = px(2.0 / window.scale_factor());
    let mask = window.content_mask().bounds;
    Bounds::from_corners(
        point(mask.left() - margin, mask.top() - margin),
        point(mask.right() + margin, mask.bottom() + margin),
    )
}

type TabOffsets = SmallVec<[(usize, usize); 4]>;

fn styled_line(line: &SourceLine, font: &Font) -> (String, Vec<TextRun>, TabOffsets) {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(line.spans().len());
    let mut tabs = TabOffsets::new();
    let mut offset = 0;
    let mut column = 0;
    for span in line.spans() {
        let start = text.len();
        for ch in span.text().chars() {
            let advance = column_advance(ch, column);
            if ch == '\t' {
                text.extend(std::iter::repeat_n(' ', advance));
                if advance > 1 {
                    tabs.push((offset, advance - 1));
                }
            } else {
                text.push(ch);
            }
            column += advance;
            offset += ch.len_utf8();
        }
        runs.push(text_run(font, span.class().ink(), text.len() - start));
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

fn run_rects(
    line: &SourceLine,
    bounds: Bounds<Pixels>,
    column: Pixels,
) -> impl Iterator<Item = (Bounds<Pixels>, SyntaxClass)> + '_ {
    line_runs(line).map_while(move |(start, end, class)| {
        let left = column * start as f32;
        if left >= bounds.size.width {
            return None;
        }
        let right = (column * end as f32).min(bounds.size.width);
        let rect = Bounds::new(
            bounds.origin + point(left, bounds.size.height / 3.0),
            size(right - left, bounds.size.height / 3.0),
        );
        Some((rect, class))
    })
}

fn line_runs(line: &SourceLine) -> impl Iterator<Item = (usize, usize, SyntaxClass)> + '_ {
    let mut column = 0;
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
            column += column_advance(ch, column);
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
        assert!((Rgba::from(keyword.color).g - rgb(0xff7b72).g).abs() <= 0.5 / 255.0);
        assert!((Rgba::from(declaration.color).g - rgb(0xffa657).g).abs() <= 0.5 / 255.0);
    }

    #[test]
    fn panned_row_ten_uses_shaped_unicode_and_tab_positions_without_gutter_hits() {
        let source = SourceExcerpt::new("\t猫 café");
        let (text, _, tabs) = styled_line(&source.lines()[0], &font("monospace"));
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
            SourceGeometry::new(body, viewport, px(16.), px(8.), SourceRows::Dynamic(20));
        assert_eq!(geometry.visible_rows(), 8..10);
        let row = geometry.code_row(9);
        let target = target_bounds(&shaped, row, geometry.code_clip(), &tabs, 5..10)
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
