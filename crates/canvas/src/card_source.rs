use std::{ops::Range, rc::Rc, sync::Arc};

use codeview_model::FileId;
use gpui_kit::{component::ActiveTheme, *};
use smallvec::SmallVec;

use crate::{
    LineChange, SourceExcerpt, SourceLine,
    source::{SyntaxClass, code_paper},
};

mod geometry;

use geometry::SourceGeometry;
pub(crate) use geometry::{BODY_INSETS, ROW, column_advance, estimated_gutter};

pub(crate) type CodeTargets =
    Rc<dyn Fn(&FileId, CodeRow<'_>, &App) -> Vec<(Range<usize>, AnyElement)>>;

/// Строка карточки до расширения табуляции: диапазоны задаются в байтах UTF-8.
#[derive(Debug)]
pub struct CodeRow<'a> {
    index: usize,
    source: &'a SourceLine,
}

impl<'a> CodeRow<'a> {
    /// Индекс строки с нуля в блоке исходника.
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Исходные фрагменты без преобразований для экрана.
    pub const fn source(&self) -> &'a SourceLine {
        self.source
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
    source: Arc<SourceExcerpt>,
    zoom: f32,
    strips: bool,
    font: Font,
    font_size: Pixels,
    targets: Option<(FileId, CodeTargets)>,
}

impl CardSource {
    fn prepaint(self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Frame {
        let system = window.text_system();
        let digit_advance = |ch| {
            system
                .advance(system.resolve_font(&self.font), self.font_size, ch)
                .map_or(self.font_size * 0.6, |advance| advance.width)
        };
        let column = digit_advance(' ');
        let digit = (b'0'..=b'9')
            .map(|ch| digit_advance(char::from(ch)))
            .fold(column, Pixels::max);
        let clip = if self.strips {
            strip_clip(window)
        } else {
            window.content_mask().bounds
        };
        let lines = self.source.lines();
        let geometry = SourceGeometry::new(
            bounds,
            clip,
            window.rem_size() * self.zoom,
            digit,
            lines.len(),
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
        let (added, modified, number_ink) = (theme.success, theme.info, theme.muted_foreground);
        let rows = geometry.visible_rows(lines.len());
        let mut next = rows.start;
        while next < rows.end {
            let start = next;
            next += 1;
            if let Some(change) = self.source.line_change(start) {
                while next < rows.end && self.source.line_change(next) == Some(change) {
                    next += 1;
                }
                let color = match change {
                    LineChange::Added => added,
                    LineChange::Modified => modified,
                };
                frame.marks.push((geometry.marker(start..next), color));
            }
        }
        for (index, line) in lines.iter().enumerate().skip(rows.start).take(rows.len()) {
            let code = geometry.code_row(index);
            if self.strips {
                frame.marks.extend(
                    run_rects(line, code, column)
                        .filter(|(rect, _)| clip.intersects(rect))
                        .map(|(rect, class)| (rect, class.ink())),
                );
                continue;
            }
            let number = (index + 1).to_string();
            let run = text_run(&self.font, number_ink, number.len());
            let number =
                window
                    .text_system()
                    .shape_line(number.into(), self.font_size, &[run], None);
            frame.numbers.push(TextRow {
                origin: geometry.number_origin(index, number.width),
                shaped: number,
            });
            if !code.intersects(&frame.clip) || line.spans().is_empty() {
                continue;
            }
            let (text, runs, tabs) = styled_line(line, &self.font);
            let shaped = window
                .text_system()
                .shape_line(text.into(), self.font_size, &runs, None);
            if let Some((file, targets)) = &self.targets {
                let clip = frame.clip;
                let mask = Some(ContentMask { bounds: clip });
                window.with_content_mask(mask, |window| {
                    for (range, mut element) in targets(
                        file,
                        CodeRow {
                            index,
                            source: line,
                        },
                        cx,
                    ) {
                        if let Some(bounds) = target_bounds(&shaped, code, clip, &tabs, range) {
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
}

fn target_bounds(
    shaped: &LineLayout,
    code: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    tabs: &[(usize, usize)],
    range: Range<usize>,
) -> Option<Bounds<Pixels>> {
    let expand = |byte: usize| {
        byte + tabs
            .iter()
            .take_while(|(at, _)| *at < byte)
            .map(|(_, extra)| extra)
            .sum::<usize>()
    };
    let range = expand(range.start)..expand(range.end);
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

pub(crate) fn render(
    source: Arc<SourceExcerpt>,
    zoom: f32,
    strips: bool,
    targets: Option<(FileId, CodeTargets)>,
    cx: &App,
) -> impl IntoElement {
    let source = CardSource {
        source,
        zoom,
        strips,
        font: font(cx.theme().mono_font_family.clone()),
        font_size: cx.theme().mono_font_size * zoom,
        targets,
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
        SourceExcerpt, SourceGeometry, SyntaxClass, line_runs, styled_line, target_bounds,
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
        let geometry = SourceGeometry::new(body, viewport, px(16.), px(8.), 20);
        assert_eq!(geometry.visible_rows(20), 8..10);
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
