use codeview_canvas::{CanvasStatus, CanvasView, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonGroup},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, TestSupportExt, WeakEntity, Window, assets::IconName, div, rems,
};

use super::super::shell::CodeView;
use super::{DisplayFilterControl, update_display_filters};

impl CodeView {
    pub(crate) fn quick_controls(owner: &Entity<Self>, cx: &mut App) -> gpui_kit::AnyView {
        let canvas = owner.read(cx).canvas.clone();
        cx.new(|cx| ConnectionsView::new(owner.downgrade(), &canvas, cx))
            .into()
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

    fn code_files_only_control(&self, checked: bool, ready: bool) -> Switch {
        let canvas = self.canvas.clone();
        Switch::new("layout-code-files-only")
            .small()
            .accessibility_label("Code files only")
            .checked(checked)
            .disabled(!ready)
            .on_change(move |checked, _, cx| {
                canvas.update(cx, |canvas, cx| canvas.set_code_files_only(*checked, cx));
            })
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
            let filters = canvas.state().filters();
            let display = filters.display();
            let ready = canvas.status() == CanvasStatus::Ready;
            let file_view = view.file_view_control(canvas.folded(), ready);
            let code_files_only =
                view.code_files_only_control(filters.layout().code_files_only(), ready);
            let dependencies = view
                .dependencies_control("connections-dependencies", cx)
                .small();
            let incoming = view.display_filter_control(DisplayFilterControl {
                id: "connections-incoming",
                label: "Incoming",
                checked: display.incoming(),
                ready,
                update: DisplayFilters::set_incoming,
            });
            let outgoing = view.display_filter_control(DisplayFilterControl {
                id: "connections-outgoing",
                label: "Outgoing",
                checked: display.outgoing(),
                ready,
                update: DisplayFilters::set_outgoing,
            });
            let only_selected_paths = view.display_filter_control(DisplayFilterControl {
                id: "connections-only-selected-paths",
                label: "Only selected paths",
                checked: display.only_selected_paths(),
                ready,
                update: DisplayFilters::set_only_selected_paths,
            });
            let edge_limit = view.ordinary_edge_limit_button("connections-ordinary-edge-limit", cx);
            v_flex()
                .child(section_heading("quick-files", "Files", cx))
                .child(quick_row("File view", file_view))
                .child(quick_row("Code files only", code_files_only))
                .child(
                    div()
                        .mt_2()
                        .child(section_heading("quick-connections", "Connections", cx)),
                )
                .child(quick_row("Show dependencies", dependencies))
                .child(quick_row("Incoming", incoming))
                .child(quick_row("Outgoing", outgoing))
                .child(quick_row(
                    "Depth",
                    view.connection_depth_control(display.depth(), ready),
                ))
                .child(quick_row("Only selected paths", only_selected_paths))
                .child(div().mt_2().child(edge_limit))
                .child(
                    h_flex()
                        .mt_2()
                        .justify_end()
                        .child(view.reset_connections_button(ready)),
                )
        });
        content.id("connections-content")
    }
}

fn section_heading(id: &'static str, title: &'static str, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(title)
}

fn quick_row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .min_h_9()
        .justify_between()
        .gap_3()
        .text_sm()
        .child(div().flex_1().min_w_0().child(label))
        .child(div().flex_shrink_0().child(control))
}
