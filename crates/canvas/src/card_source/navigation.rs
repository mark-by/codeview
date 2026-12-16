use std::{ops::Range, sync::Arc};

use gpui_kit::{
    App, Bounds, Font, LineLayout, Pixels, ShapedLine, TextSystem, WindowTextSystem,
    component::ActiveTheme, font, point, px, size,
};

use super::{SourceGeometry, SourceRows, TabOffsets, expand_tabs, styled_line, target_bounds};
use crate::canvas::{SourceExcerpt, SourceLine, navigation::Highlight};

pub(in crate::canvas) fn glyph_width(
    system: &TextSystem,
    (font, size): (&Font, Pixels),
    ch: char,
) -> Pixels {
    system
        .advance(system.resolve_font(font), size, ch)
        .map_or_else(|_| px(f32::from(size) * 0.6), |advance| advance.width)
}

pub(super) fn advances(system: &WindowTextSystem, font: &Font, size: Pixels) -> (Pixels, Pixels) {
    let advance = |ch| glyph_width(system, (font, size), ch);
    let column = advance(' ');
    let digit = ('0'..='9').map(advance).fold(column, Pixels::max);
    (column, digit)
}

pub(super) fn control_width(zoom: f32, width: Pixels) -> Pixels {
    px(72.0 * zoom).min(width)
}

pub(super) fn shape(
    (system, font, size): (&WindowTextSystem, &Font, Pixels),
    line: &SourceLine,
    width: Option<Pixels>,
) -> (ShapedLine, TabOffsets) {
    let (text, runs, tabs) = styled_line(line, font);
    let mut shaped = system.shape_line(text.into(), size, &runs, None);
    if let Some(width) = width.filter(|&width| width > px(0.) && shaped.width > width) {
        let size = px(f32::from(size) * (f32::from(width) / f32::from(shaped.width)));
        shaped = system.shape_line(shaped.text.clone(), size, &runs, None);
    }
    (shaped, tabs)
}

pub(super) fn mark(
    (shaped, tabs): (&LineLayout, &[(usize, usize)]),
    code: Bounds<Pixels>,
    (hit, base): (Highlight, usize),
) -> Option<Bounds<Pixels>> {
    let len = shaped
        .len
        .checked_sub(tabs.iter().map(|(_, n)| n).sum::<usize>())?;
    let bytes = hit.fragment(base, len)?;
    if !bytes.is_empty() {
        return target_bounds((shaped, tabs), (code, code), bytes);
    }
    let x = shaped.x_for_index(expand_tabs(tabs, bytes.start));
    Some(Bounds::new(
        point(px(f32::from(code.left()) + f32::from(x)), code.top()),
        size(px(1.), code.size.height),
    ))
}

/// Измеряем только целевой фрагмент тем же шрифтом и с тем же сжатием, что при рисовании.
pub(in crate::canvas) fn match_span(
    (source, hit): (&SourceExcerpt, Highlight),
    (screen, zoom): (crate::CanvasRect, f32),
    cx: &App,
) -> Option<Range<f32>> {
    let pages = source.pages(hit.row);
    let (_, offset, line) = source.visual_row(pages.start.checked_add(hit.page)?)?;
    let base = source.line_offset(hit.row)?.checked_add(offset)?;
    let system = WindowTextSystem::new(Arc::clone(cx.text_system()));
    let font = font(cx.theme().mono_font_family.clone());
    let font_size = px(f32::from(cx.theme().mono_font_size) * zoom);
    let (_, digit) = advances(&system, &font, font_size);
    let bounds = Bounds::new(
        point(px(screen.origin().x()), px(0.)),
        size(px(screen.width()), px(screen.height())),
    )
    .inset(px(zoom.min(1.)));
    let rows = SourceRows::Edit {
        count: source.lines().len(),
        logical_count: source.lines().len(),
        zoom,
    };
    let geometry = SourceGeometry::new((bounds, bounds), (px(16. * zoom), digit), rows);
    let mut code = geometry.code_row(0);
    if pages.len() > 1 {
        let control = control_width(zoom, code.size.width);
        code.size.width = px(f32::from(code.size.width) - f32::from(control));
    }
    let (shaped, tabs) = shape((&system, &font, font_size), line, Some(code.size.width));
    let mark = mark((&shaped, &tabs), code, (hit, base))?;
    Some(f32::from(mark.left())..f32::from(mark.right()))
}
