use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::{
    AppContext, Axis, Context, Div, DragMoveEvent, Empty, IntoElement, ParentElement, Pixels,
    Render, Styled, Window, div, px, rems,
};

use super::CodeView;

#[derive(Clone, Copy)]
pub(super) enum Side {
    Files,
    Notes,
}

impl Render for Side {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        Empty
    }
}

impl Side {
    pub(super) fn panel(
        self,
        (width, content): (Pixels, impl IntoElement),
        cx: &Context<'_, CodeView>,
    ) -> Div {
        let (id, edge) = match self {
            Self::Files => ("resize-files", HandleEdge::Trailing),
            Self::Notes => ("resize-notes", HandleEdge::Leading),
        };
        let owner = cx.weak_entity();
        let handle = resize_handle(id, Axis::Horizontal)
            .inside(edge)
            .on_drag(self, move |side, _, _, cx| {
                let owner = owner.clone();
                cx.new(|cx| {
                    // Разделитель перекрывает панель, поэтому drop может не дойти до неё.
                    cx.on_release(move |_, cx| {
                        if let Some(view) = owner.upgrade() {
                            view.update(cx, |view, cx| {
                                if view.preferences_ready {
                                    view.save_preferences(cx);
                                }
                            });
                        }
                    })
                    .detach();
                    *side
                })
            })
            .on_double_click(cx.listener(move |view, _, _, cx| {
                if view.preferences_ready {
                    *view.panel_width(self) = None;
                    view.save_preferences(cx);
                }
            }));
        div()
            .relative()
            .w(width)
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .child(content)
            .child(handle)
    }
}

pub(super) struct Layout {
    pub(super) left: Pixels,
    pub(super) right: Pixels,
    available: f32,
}

impl CodeView {
    const fn panel_width(&mut self, side: Side) -> &mut Option<u16> {
        match side {
            Side::Files => &mut self.preferences.navigation_width,
            Side::Notes => &mut self.preferences.notes_width,
        }
    }

    pub(super) fn panel_layout(&self, window: &Window) -> Layout {
        let width = f32::from(window.viewport_size().width);
        let canvas_min = f32::from(rems(20.).to_pixels(window.rem_size()));
        let available = width - (width / 3.).min(canvas_min);
        let left = if self.left_visible {
            px(f32::from(self.preferences.navigation_width.unwrap_or(280)))
                .max(rems(15.).to_pixels(window.rem_size()))
        } else {
            px(0.)
        };
        let right = if self.notes.open {
            self.preferences
                .notes_width
                .map_or_else(
                    || rems(25.).to_pixels(window.rem_size()),
                    |w| px(f32::from(w)),
                )
                .max(rems(21.).to_pixels(window.rem_size()))
        } else {
            px(0.)
        };
        // При сужении окна не теряем размеры, выбранные пользователем.
        let left = f32::from(left);
        let right = f32::from(right);
        let total = left + right;
        let scale = if total > available {
            available / total
        } else {
            1.
        };
        Layout {
            left: px(left * scale),
            right: px(right * scale),
            available,
        }
    }
}

impl CodeView {
    pub(super) fn resize_panel(
        &mut self,
        event: &DragMoveEvent<Side>,
        (window, cx): (&Window, &mut Context<'_, Self>),
    ) {
        let side = *event.drag(cx);
        let layout = self.panel_layout(window);
        let x = f32::from(event.event.position.x);
        let bounds = event.bounds.map(f32::from);
        let (desired, opposite, minimum) = match side {
            Side::Files => (x - bounds.left(), layout.right, rems(15.)),
            Side::Notes => (bounds.right() - x, layout.left, rems(21.)),
        };
        let width = desired
            .max(f32::from(minimum.to_pixels(window.rem_size())))
            .min(layout.available - f32::from(opposite));
        let width = u16::try_from(u32::from(px(width.round()))).unwrap_or(u16::MAX);
        let preference = self.panel_width(side);
        if *preference != Some(width) {
            *preference = Some(width);
            cx.notify();
        }
    }
}
