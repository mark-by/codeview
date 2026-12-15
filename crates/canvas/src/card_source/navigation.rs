use super::*;

pub(super) fn advances(system: &WindowTextSystem, font: &Font, size: Pixels) -> (Pixels, Pixels) {
    let advance = |ch| {
        system
            .advance(system.resolve_font(font), size, ch)
            .map_or(size * 0.6, |advance| advance.width)
    };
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
        let size = size * (width / shaped.width);
        shaped = system.shape_line(shaped.text.clone(), size, &runs, None);
    }
    (shaped, tabs)
}

pub(super) fn mark(
    (shaped, tabs): (&LineLayout, &[(usize, usize)]),
    code: Bounds<Pixels>,
    (hit, base): (Highlight, usize),
) -> Option<Bounds<Pixels>> {
    let len = shaped.len - tabs.iter().map(|(_, n)| n).sum::<usize>();
    let bytes = hit.fragment(base, len)?;
    if !bytes.is_empty() {
        return target_bounds(shaped, code, code, tabs, bytes);
    }
    let x = shaped.x_for_index(expand_tabs(tabs, bytes.start));
    Some(Bounds::new(
        code.origin + point(x, px(0.)),
        size(px(1.), code.size.height),
    ))
}

/// Измеряем только целевой фрагмент тем же шрифтом и с тем же сжатием, что при рисовании.
pub(crate) fn match_span(
    (source, hit): (&SourceExcerpt, Highlight),
    (screen, zoom): (crate::CanvasRect, f32),
    cx: &App,
) -> Option<Range<f32>> {
    let pages = source.pages(hit.row);
    let (_, offset, line) = source.visual_row(pages.start + hit.page)?;
    let base = source.line_offset(hit.row)? + offset;
    let system = WindowTextSystem::new(cx.text_system().clone());
    let font = font(cx.theme().mono_font_family.clone());
    let font_size = cx.theme().mono_font_size * zoom;
    let (_, digit) = advances(&system, &font, font_size);
    let inset = px(zoom.min(1.));
    let bounds = Bounds::new(
        point(px(screen.origin().x()) + inset, inset),
        size(
            px(screen.width()) - inset * 2.,
            px(screen.height()) - inset * 2.,
        ),
    );
    let rows = SourceRows::Edit {
        count: source.lines().len(),
        zoom,
    };
    let geometry = SourceGeometry::new(bounds, bounds, px(16.) * zoom, digit, rows);
    let mut code = geometry.code_row(0);
    if pages.len() > 1 {
        code.size.width -= control_width(zoom, code.size.width);
    }
    let (shaped, tabs) = shape((&system, &font, font_size), line, Some(code.size.width));
    let mark = mark((&shaped, &tabs), code, (hit, base))?;
    Some(f32::from(mark.left())..f32::from(mark.right()))
}
