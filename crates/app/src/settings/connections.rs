use codeview_canvas::CanvasView;
use gpui_kit::component::{ActiveTheme, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::shell::CodeView;

impl CodeView {
    pub(crate) fn open_connections(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }
        let rem_size = window.rem_size();
        let panel_width = rems(20.).to_pixels(rem_size);
        let bottom_offset = rems(14.).to_pixels(rem_size);
        let margin_top =
            (window.viewport_size().height - bottom_offset).max(rems(1.).to_pixels(rem_size));
        let owner = cx.weak_entity();
        let canvas = self.canvas.clone();
        let connections = cx.new(|cx| ConnectionsView::new(owner, canvas, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Connections")
                .w(panel_width)
                .margin_top(margin_top)
                .overlay(false)
                .bg(cx.theme().popover)
                .child(connections.clone())
        });
    }
}

struct ConnectionsView {
    owner: WeakEntity<CodeView>,
    _canvas_subscription: Subscription,
}

impl ConnectionsView {
    fn new(
        owner: WeakEntity<CodeView>,
        canvas: Entity<CanvasView>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let canvas_subscription = cx.observe(&canvas, |_, _, cx| cx.notify());
        Self {
            owner,
            _canvas_subscription: canvas_subscription,
        }
    }
}

impl Render for ConnectionsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.owner.upgrade().map_or_else(v_flex, |owner| {
            let view = owner.read(cx);
            v_flex()
                .gap_0()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .pb_3()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(div().text_sm().child("Show dependencies"))
                        .child(
                            view.dependencies_control("connections-dependencies", cx)
                                .small(),
                        ),
                )
                .child(
                    div().pt_3().child(
                        view.ordinary_edge_limit_button("connections-ordinary-edge-limit", cx),
                    ),
                )
        })
    }
}
