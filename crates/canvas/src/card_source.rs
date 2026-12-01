use std::sync::Arc;

use gpui_kit::{component::ActiveTheme, *};

use crate::{
    SourceExcerpt, SourceLine,
    source::{SyntaxClass, code_paper},
};

const TAB_COLUMNS: usize = 4;
const INSET_REMS: f32 = 0.5;
const ROW_REMS: f32 = 1.125;

pub(crate) fn render(
    source: Arc<SourceExcerpt>,
    zoom: f32,
    strips: bool,
    cx: &App,
) -> impl IntoElement {
    let font_size = cx.theme().mono_font_size * zoom;
    let family = cx.theme().mono_font_family.clone();
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(code_paper())
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let rem = window.rem_size();
                    let inset = rem * (INSET_REMS * zoom);
                    let row = rem * (ROW_REMS * zoom);
                    let width = bounds.size.width - inset * 2.0;
                    let height = bounds.size.height - inset * 2.0;
                    if width <= px(0.0) || height <= px(0.0) || row <= px(0.0) {
                        return;
                    }
                    let font = font(family.clone());
                    let system = window.text_system();
                    let column = system
                        .advance(system.resolve_font(&font), font_size, ' ')
                        .map_or(font_size * 0.6, |advance| advance.width);
                    let origin = bounds.origin + point(inset, inset);
                    let rows = (height / row).floor() as usize;
                    let clip = strips.then(|| strip_clip(window));
                    if clip.is_some_and(|clip| {
                        !clip.intersects(&Bounds::new(origin, size(width, height)))
                    }) {
                        return;
                    }
                    for (index, line) in source.lines().iter().take(rows).enumerate() {
                        let at = origin + point(px(0.0), row * index as f32);
                        if let Some(clip) = clip {
                            if at.y + row < clip.top() {
                                continue;
                            }
                            if at.y > clip.bottom() {
                                break;
                            }
                        }
                        if !strips {
                            let (text, runs) = styled_line(line, &font);
                            let shaped = window.text_system().shape_line(
                                text.into(),
                                font_size,
                                &runs,
                                None,
                            );
                            if let Err(error) =
                                shaped.paint(at, row, TextAlign::Left, None, window, cx)
                            {
                                tracing::debug!(%error, "не удалось нарисовать строку исходника");
                            }
                        } else {
                            for rect in run_rects(line, Bounds::new(at, size(width, row)), column) {
                                if clip.is_none_or(|clip| clip.intersects(&rect)) {
                                    window.paint_quad(fill(rect, cx.theme().primary));
                                }
                            }
                        }
                    }
                },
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

fn styled_line(line: &SourceLine, font: &Font) -> (String, Vec<TextRun>) {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(line.spans().len());
    let mut column = 0;
    for span in line.spans() {
        let start = text.len();
        for ch in span.text().chars() {
            let advance = column_advance(ch, column);
            if ch == '\t' {
                text.extend(std::iter::repeat_n(' ', advance));
            } else {
                text.push(ch);
            }
            column += advance;
        }
        runs.push(TextRun {
            len: text.len() - start,
            font: font.clone(),
            color: span.class().ink(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    (text, runs)
}

fn run_rects(
    line: &SourceLine,
    bounds: Bounds<Pixels>,
    column: Pixels,
) -> impl Iterator<Item = Bounds<Pixels>> + '_ {
    line_runs(line).map_while(move |(start, end, _class)| {
        let left = column * start as f32;
        if left >= bounds.size.width {
            return None;
        }
        let right = (column * end as f32).min(bounds.size.width);
        let rect = Bounds::new(
            bounds.origin + point(left, bounds.size.height / 3.0),
            size(right - left, bounds.size.height / 3.0),
        );
        Some(rect)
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

const fn column_advance(ch: char, column: usize) -> usize {
    if ch == '\t' {
        TAB_COLUMNS - column % TAB_COLUMNS
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceExcerpt, SyntaxClass, line_runs, styled_line};
    use gpui_kit::{Rgba, font, rgb};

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
        let (text, runs) = styled_line(line, &font("monospace"));
        assert_eq!(text, "    let type");
        let keyword = runs.get(1).expect("цвет слова let");
        let declaration = runs.last().expect("цвет слова type");
        assert_eq!(keyword.len, 3);
        assert_eq!(declaration.len, 4);
        assert!((Rgba::from(keyword.color).g - rgb(0xff7b72).g).abs() <= 0.5 / 255.0);
        assert!((Rgba::from(declaration.color).g - rgb(0xffa657).g).abs() <= 0.5 / 255.0);
    }
}
