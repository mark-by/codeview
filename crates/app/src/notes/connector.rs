use std::rc::Rc;

use codeview_canvas::{CanvasRect, CanvasView};
use gpui_kit::{component::ActiveTheme as _, *};

use super::{CodeView, LinkKey, NoteAction, Notes, Target};

mod curve;
use curve::Curve;

pub(super) fn note_ink(cx: &App) -> Hsla {
    if cx.theme().is_dark() {
        rgb(0x00c0_abff).into()
    } else {
        rgb(0x006a_3cca).into()
    }
}

impl Notes {
    fn preview(&self) -> Option<LinkKey> {
        self.curve_hover.or(self.hovered)
    }

    fn has_connectors(&self) -> bool {
        self.highlights && (self.preview().is_some() || !self.pinned.is_empty())
    }

    pub(super) fn link_measurement(&self, key: LinkKey) -> Option<AnyElement> {
        if !self.highlights || !(self.preview() == Some(key) || self.pinned.contains(&key)) {
            return None;
        }
        let bounds = Rc::clone(&self.bounds);
        Some(
            canvas(
                move |link, window, _| {
                    if window.content_mask().bounds.contains(&link.center()) {
                        bounds.borrow_mut().push((key, link));
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
            .into_any_element(),
        )
    }
}

impl CodeView {
    pub(crate) fn note_viewport(&self) -> Option<impl IntoElement> {
        self.notes.has_connectors().then(|| {
            let area = Rc::clone(&self.notes.viewport);
            canvas(
                move |viewport, _, _| area.set(Some(viewport)),
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
        })
    }

    /// Используем измерения только видимых ссылок текущего кадра.
    pub(crate) fn note_connector(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        if !self.notes.has_connectors() {
            return None;
        }
        let owner = cx.weak_entity();
        let links = Rc::clone(&self.notes.bounds);
        links.borrow_mut().clear();
        let area = Rc::clone(&self.notes.viewport);
        area.set(None);
        let ink = note_ink(cx);
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, cx| {
                    let (Some(view), Some(viewport)) = (owner.upgrade(), area.get()) else {
                        return;
                    };
                    let view = view.read(cx);
                    for &(key, link) in links.borrow().iter() {
                        let Some(anchor) = view
                            .note_target(key)
                            .ok()
                            .and_then(|target| note_anchor(view.canvas.read(cx), target, cx))
                        else {
                            continue;
                        };
                        let target =
                            visible_target(window_bounds(anchor, viewport.origin), viewport);
                        let curve = Curve(connector_ends(link, target));
                        paint_highlight(target, ink, window);
                        let pinned = view.notes.pinned.contains(&key);
                        curve.paint((pinned, ink), window);
                        bind_curve((curve, key, link), owner.clone(), window);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
    }
}

fn bind_curve(
    (curve, key, link): (Curve, LinkKey, Bounds<Pixels>),
    owner: WeakEntity<CodeView>,
    window: &mut Window,
) {
    let hover_owner = owner.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if !phase.capture() {
            return;
        }
        let Some(view) = hover_owner.upgrade() else {
            return;
        };
        let notes = &view.read(cx).notes;
        let was_hovered = notes.curve_hover == Some(key);
        let hovered = !link.contains(&event.position) && curve.contains(event.position);
        if hovered != was_hovered {
            view.update(cx, |view, cx| {
                view.notes.curve_hover = hovered.then_some(key);
                cx.notify();
            });
        }
    });
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.capture()
            && event.button == MouseButton::Left
            && !link.contains(&event.position)
            && curve.contains(event.position)
        {
            cx.stop_propagation();
            window.prevent_default();
            super::panel::dispatch_note(&owner, NoteAction::Pin(key), cx);
        }
    });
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
    let y = if target.center().y < link.center().y {
        link.top()
    } else {
        link.bottom()
    };
    if target.center().x <= link.center().x {
        [
            point(link.left(), y),
            point(target.right(), target.center().y),
        ]
    } else {
        [
            point(link.right(), y),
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

fn dot_center(from: Point<Pixels>, delta: Point<Pixels>, ratio: f32) -> Point<Pixels> {
    point(from.x + delta.x * ratio, from.y + delta.y * ratio)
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
            [point(px(500.), px(40.)), point(px(160.), px(90.))],
        );
        assert_eq!(
            connector_ends(link, right),
            [point(px(540.), px(40.)), point(px(700.), px(90.))],
        );
        let above = Bounds::new(point(px(100.), px(0.)), left.size);
        assert_eq!(
            connector_ends(link, above),
            [point(px(500.), px(20.)), point(px(160.), px(10.))],
        );
    }
}
