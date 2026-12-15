use std::{cell::Cell, rc::Rc};

use codeview_canvas::{CanvasRect, CanvasView};
use gpui_kit::{component::ActiveTheme as _, *};

use super::{CodeView, Target};

const DOT_PERIOD: f32 = 6.;
const DOT_RADIUS: f32 = 1.;

pub(super) fn note_ink(cx: &App) -> Hsla {
    if cx.theme().is_dark() {
        rgb(0x00b8_a1ff).into()
    } else {
        rgb(0x006a_3cca).into()
    }
}

/// Измеряет элемент в координатах окна до отрисовки общей линии.
pub(super) fn capture_note_link_bounds(
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> impl IntoElement {
    canvas(
        move |link, _, _| {
            bounds.set(Some(link));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

impl CodeView {
    pub(crate) fn note_viewport(&self) -> Option<impl IntoElement> {
        self.notes.hovered?;
        Some(capture_note_link_bounds(Rc::clone(&self.notes.viewport)))
    }

    /// Рисует одну временную связь hovered-ссылки без изменения состояния canvas.
    pub(crate) fn note_connector(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        if !self.notes.highlights {
            return None;
        }
        let key = self.notes.hovered?;
        let view = self.canvas.read(cx);
        let target = note_anchor(view, self.note_target(key).ok()?, cx)?;
        let link = Rc::clone(&self.notes.bounds);
        link.set(None);
        let area = Rc::clone(&self.notes.viewport);
        area.set(None);
        let ink = note_ink(cx);
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let (Some(link), Some(viewport)) = (link.get(), area.get()) else {
                        return;
                    };
                    let target = visible_target(window_bounds(target, viewport.origin), viewport);
                    paint_highlight(target, ink, window);
                    paint_dots(connector_ends(link, target), ink, window);
                },
            )
            .absolute()
            .size_full(),
        )
    }
}

fn note_anchor(canvas: &CanvasView, target: &Target, cx: &App) -> Option<CanvasRect> {
    match target {
        Target::File(file) => canvas.note_file_anchor(file),
        Target::Line(location) => canvas.note_line_anchor(location),
        Target::Symbol(location) => canvas.note_symbol_anchor(location, cx),
    }
}

fn window_bounds(area: CanvasRect, offset: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        offset + point(px(area.origin().x()), px(area.origin().y())),
        size(px(area.width()), px(area.height())),
    )
}

fn visible_target(target: Bounds<Pixels>, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
    if viewport.intersects(&target) {
        return viewport.intersect(&target);
    }
    let center = target.center();
    let inset = px(6.)
        .min(viewport.size.width / 2.)
        .min(viewport.size.height / 2.);
    let x = center
        .x
        .clamp(viewport.left() + inset, viewport.right() - inset);
    let y = center
        .y
        .clamp(viewport.top() + inset, viewport.bottom() - inset);
    Bounds::new(point(x - px(5.), y - px(5.)), size(px(10.), px(10.)))
}

fn connector_ends(link: Bounds<Pixels>, target: Bounds<Pixels>) -> [Point<Pixels>; 2] {
    if target.center().x <= link.center().x {
        [
            point(link.left(), link.center().y),
            point(target.right(), target.center().y),
        ]
    } else {
        [
            point(link.right(), link.center().y),
            point(target.left(), target.center().y),
        ]
    }
}

fn paint_highlight(target: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    window.paint_quad(
        fill(target, ink.opacity(0.12))
            .border_widths(px(1.))
            .border_color(ink.opacity(0.65)),
    );
}

fn paint_dots([from, to]: [Point<Pixels>; 2], ink: Hsla, window: &mut Window) {
    let delta = to - from;
    let length = px(f32::from(delta.x).hypot(f32::from(delta.y)));
    if length <= px(0.) {
        paint_dot(from, ink, window);
        return;
    }
    let mut traveled = px(0.);
    let mut previous = from;
    while traveled <= length {
        previous = dot_center(from, delta, traveled / length);
        paint_dot(previous, ink, window);
        traveled += px(DOT_PERIOD);
    }
    if previous != to {
        paint_dot(to, ink, window);
    }
}

fn dot_center(from: Point<Pixels>, delta: Point<Pixels>, ratio: f32) -> Point<Pixels> {
    point(from.x + delta.x * ratio, from.y + delta.y * ratio)
}

fn paint_dot(center: Point<Pixels>, ink: Hsla, window: &mut Window) {
    let radius = px(DOT_RADIUS);
    window.paint_quad(
        fill(
            Bounds::new(
                center - point(radius, radius),
                size(radius * 2., radius * 2.),
            ),
            ink.opacity(0.75),
        )
        .corner_radii(radius),
    );
}

#[cfg(test)]
mod tests {
    use super::{Bounds, connector_ends, dot_center, point, px, size};

    #[test]
    fn dotted_connector_interpolates_both_directions() {
        let from = point(px(100.), px(40.));
        let to = point(px(112.), px(52.));
        let delta = to - from;

        let center = dot_center(from, delta, 0.5);

        assert_eq!(center, point(px(106.), px(46.)));
    }

    #[test]
    fn connector_meets_facing_edges_in_either_direction() {
        let link = Bounds::new(point(px(500.), px(20.)), size(px(40.), px(20.)));
        let left = Bounds::new(point(px(100.), px(80.)), size(px(60.), px(20.)));
        let right = Bounds::new(point(px(700.), px(80.)), left.size);

        assert_eq!(
            connector_ends(link, left),
            [point(px(500.), px(30.)), point(px(160.), px(90.))],
        );
        assert_eq!(
            connector_ends(link, right),
            [point(px(540.), px(30.)), point(px(700.), px(90.))],
        );
    }
}
