use codeview_canvas::{CanvasStatus, CanvasView, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonGroup},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, WeakEntity, Window, assets::IconName, div, px, rems,
};

use super::super::shell::CodeView;
use super::{DisplayFilterControl, setting_row, update_display_filters};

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
        let toolbar_clearance = f32::from(rems(6.).to_pixels(rem_size));
        let viewport_height = f32::from(window.viewport_size().height);
        let available =
            viewport_height - toolbar_clearance - f32::from(rems(2.).to_pixels(rem_size));
        let panel_height = px(available).clamp(rem_size, rems(33.).to_pixels(rem_size));
        let margin_top =
            px(viewport_height - f32::from(panel_height) - toolbar_clearance).max(rem_size);
        let owner = cx.weak_entity();
        let connections = cx.new(|cx| ConnectionsView::new(owner, &self.canvas, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Connections")
                .w(panel_width)
                .h(panel_height)
                .margin_top(margin_top)
                .overlay(false)
                .bg(cx.theme().popover)
                .child(connections.clone())
        });
    }

    fn file_view_control(&self, folded: bool, ready: bool) -> ButtonGroup {
        let canvas = self.canvas.clone();
        ButtonGroup::new("connections-file-view")
            .small()
            .outline()
            .children(
                [
                    (false, "connections-file-view-full", "Full"),
                    (true, "connections-file-view-folded", "Folded"),
                ]
                .map(|(mode, id, label)| {
                    let canvas = canvas.clone();
                    Button::new(id)
                        .label(label)
                        .selected(mode == folded)
                        .disabled(!ready)
                        .on_click(move |_, _, cx| {
                            canvas.update(cx, |canvas, cx| canvas.set_folded(mode, cx));
                        })
                }),
            )
    }

    fn connection_depth_control(&self, depth: usize, ready: bool) -> impl IntoElement {
        let previous_depth = depth.saturating_sub(1).max(1);
        let next_depth = depth.saturating_add(1);
        let decrease_canvas = self.canvas.clone();
        let increase_canvas = self.canvas.clone();
        h_flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("connections-depth-decrement")
                    .small()
                    .outline()
                    .icon(IconName::Minus)
                    .accessibility_label("Decrease depth")
                    .tooltip("Decrease depth")
                    .disabled(!ready || depth == 1)
                    .on_click(move |_, _, cx| {
                        update_display_filters(&decrease_canvas, cx, |filters| {
                            filters.set_depth(previous_depth);
                        });
                    }),
            )
            .child(
                div()
                    .w(rems(2.))
                    .text_center()
                    .text_sm()
                    .child(depth.to_string()),
            )
            .child(
                Button::new("connections-depth-increment")
                    .small()
                    .outline()
                    .icon(IconName::Plus)
                    .accessibility_label("Increase depth")
                    .tooltip("Increase depth")
                    .disabled(!ready || depth == usize::MAX)
                    .on_click(move |_, _, cx| {
                        update_display_filters(&increase_canvas, cx, |filters| {
                            filters.set_depth(next_depth);
                        });
                    }),
            )
    }

    fn reset_connections_button(&self, ready: bool) -> Button {
        let canvas = self.canvas.clone();
        Button::new("connections-reset-filters")
            .small()
            .outline()
            .icon(IconName::RotateCcw)
            .label("Reset filters")
            .disabled(!ready)
            .on_click(move |_, _, cx| {
                update_display_filters(&canvas, cx, |filters| {
                    filters.reset_connections();
                });
            })
    }
}

struct ConnectionsView {
    owner: WeakEntity<CodeView>,
    _canvas_subscription: Subscription,
}

impl ConnectionsView {
    fn new(
        owner: WeakEntity<CodeView>,
        canvas: &Entity<CanvasView>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let canvas_subscription = cx.observe(canvas, |_, _, cx| cx.notify());
        Self {
            owner,
            _canvas_subscription: canvas_subscription,
        }
    }
}

impl Render for ConnectionsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let content = self.owner.upgrade().map_or_else(v_flex, |owner| {
            let view = owner.read(cx);
            let canvas = view.canvas.read(cx);
            let display = *canvas.state().filters().display();
            let folded = canvas.folded();
            let ready = canvas.status() == CanvasStatus::Ready;
            v_flex()
                .gap_0()
                .child(setting_row(
                    "File view",
                    view.file_view_control(folded, ready),
                    cx,
                ))
                .child(setting_row(
                    "Show dependencies",
                    view.dependencies_control("connections-dependencies", cx)
                        .small(),
                    cx,
                ))
                .child(setting_row(
                    "Incoming",
                    view.display_filter_control(DisplayFilterControl {
                        id: "connections-incoming",
                        label: "Incoming",
                        checked: display.incoming(),
                        ready,
                        update: DisplayFilters::set_incoming,
                    }),
                    cx,
                ))
                .child(setting_row(
                    "Outgoing",
                    view.display_filter_control(DisplayFilterControl {
                        id: "connections-outgoing",
                        label: "Outgoing",
                        checked: display.outgoing(),
                        ready,
                        update: DisplayFilters::set_outgoing,
                    }),
                    cx,
                ))
                .child(setting_row(
                    "Depth",
                    view.connection_depth_control(display.depth(), ready),
                    cx,
                ))
                .child(setting_row(
                    "Only selected paths",
                    view.display_filter_control(DisplayFilterControl {
                        id: "connections-only-selected-paths",
                        label: "Only selected paths",
                        checked: display.only_selected_paths(),
                        ready,
                        update: DisplayFilters::set_only_selected_paths,
                    }),
                    cx,
                ))
                .child(
                    div()
                        .py_4()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            view.ordinary_edge_limit_button("connections-ordinary-edge-limit", cx),
                        ),
                )
                .child(div().pt_4().child(view.reset_connections_button(ready)))
        });
        content
            .id("connections-content")
            .h_full()
            .min_h_0()
            .overflow_y_scrollbar()
    }
}
