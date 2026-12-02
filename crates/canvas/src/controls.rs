use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::*;

use crate::{CanvasMode, CanvasStatus, CanvasTool, view::CanvasView};

impl CanvasView {
    pub(super) fn render_controls(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let enabled = self.status() == CanvasStatus::Ready;
        let selected_tool = self.state().tool();
        let mode = self.mode();
        let dependencies = self.state().filters().display().dependencies_visible();
        let zoom = format!("{:.0}%", self.state().camera().zoom() * 100.0);

        h_flex()
            .absolute()
            .bottom_4()
            .left_0()
            .right_0()
            .justify_center()
            .child(
                h_flex()
                    .id("canvas-controls")
                    .block_mouse_except_scroll()
                    .gap_1()
                    .p_1()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .shadow_md()
                    .child(
                        Button::new("canvas-mode-graph")
                            .ghost()
                            .small()
                            .icon(IconName::Code)
                            .label("Code")
                            .selected(mode == CanvasMode::Graph)
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_mode(CanvasMode::Graph, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-mode-tree-map")
                            .ghost()
                            .small()
                            .icon(IconName::Map)
                            .label("Map")
                            .selected(mode == CanvasMode::TreeMap)
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_mode(CanvasMode::TreeMap, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-display-dependencies")
                            .ghost()
                            .small()
                            .label("Edges")
                            .selected(dependencies)
                            .disabled(!enabled)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.set_dependencies_visible(!dependencies, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-tool-select")
                            .ghost()
                            .small()
                            .icon(IconName::MousePointer2)
                            .label("Select")
                            .tooltip("Select (V)")
                            .selected(selected_tool == CanvasTool::Select)
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_tool(CanvasTool::Select, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-tool-move")
                            .ghost()
                            .small()
                            .icon(IconName::Hand)
                            .label("Move")
                            .tooltip("Move (M)")
                            .selected(selected_tool == CanvasTool::Move)
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_tool(CanvasTool::Move, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-fit-all")
                            .ghost()
                            .small()
                            .icon(IconName::Maximize2)
                            .accessibility_label("Fit all")
                            .tooltip("Fit all (Shift+F)")
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.fit_all(cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-zoom-out")
                            .ghost()
                            .small()
                            .icon(IconName::ZoomOut)
                            .accessibility_label("Zoom out")
                            .tooltip("Zoom out (Cmd+-)")
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| view.zoom(0.8, cx))),
                    )
                    .child(
                        div()
                            .id("canvas-zoom-value")
                            .min_w_12()
                            .text_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(zoom),
                    )
                    .child(
                        Button::new("canvas-zoom-in")
                            .ghost()
                            .small()
                            .icon(IconName::ZoomIn)
                            .accessibility_label("Zoom in")
                            .tooltip("Zoom in (Cmd+=)")
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| view.zoom(1.25, cx))),
                    ),
            )
    }
}
