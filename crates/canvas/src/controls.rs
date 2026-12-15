use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable as _, h_flex};
use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::view::CanvasView;
use crate::{CanvasCommand, CanvasMode, CanvasStatus, CanvasTool};

impl CanvasView {
    fn shortcut_tooltip(&self, command: CanvasCommand, title: &'static str) -> SharedString {
        self.shortcut_labels
            .get(&command)
            .map_or_else(|| title.into(), |label| format!("{title} ({label})").into())
    }

    pub(super) fn render_controls(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let enabled = self.status() == CanvasStatus::Ready;
        let selected_tool = self.state().tool();
        let select_active = selected_tool == CanvasTool::Select;
        let move_active = selected_tool == CanvasTool::Move;
        let dependencies = self.state().filters().display().dependencies_visible();
        let dependency_label = if dependencies {
            "Hide dependencies"
        } else {
            "Show dependencies"
        };
        let zoom = zoom_readout(self.state().camera().zoom());

        h_flex()
            .absolute()
            .bottom_4()
            .left_0()
            .right_0()
            .justify_center()
            .child(
                h_flex()
                    .id("canvas-controls")
                    .test_support()
                    .block_mouse_except_scroll()
                    .gap_1()
                    .p_1()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .shadow_md()
                    .when(self.mode() == CanvasMode::TreeMap, |controls| {
                        controls.child(
                            Button::new("canvas-mode-graph")
                                .ghost()
                                .small()
                                .icon(IconName::Code)
                                .accessibility_label("Show code graph")
                                .tooltip("Show code graph")
                                .disabled(!enabled)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.set_mode(CanvasMode::Graph, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("canvas-tool-select")
                            .ghost()
                            .small()
                            .icon(IconName::MousePointer2)
                            .accessibility_label("Select")
                            .tooltip(self.shortcut_tooltip(CanvasCommand::Select, "Select"))
                            .selected(select_active)
                            .toggled(select_active)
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
                            .accessibility_label("Move")
                            .tooltip(self.shortcut_tooltip(CanvasCommand::Move, "Move"))
                            .selected(move_active)
                            .toggled(move_active)
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_tool(CanvasTool::Move, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-display-dependencies")
                            .ghost()
                            .small()
                            .icon(IconName::Link2)
                            .accessibility_label(dependency_label)
                            .tooltip(dependency_label)
                            .selected(dependencies)
                            .disabled(!enabled)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.set_dependencies_visible(!dependencies, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-quick-settings")
                            .ghost()
                            .small()
                            .icon(IconName::Settings2)
                            .accessibility_label("Quick settings")
                            .tooltip("Quick settings")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::OpenQuickSettings), cx);
                            }),
                    )
                    .child(
                        Button::new("canvas-zoom-out")
                            .ghost()
                            .small()
                            .icon(IconName::Minus)
                            .accessibility_label("Zoom out")
                            .tooltip(self.shortcut_tooltip(CanvasCommand::ZoomOut, "Zoom out"))
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.run_command(CanvasCommand::ZoomOut, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("canvas-zoom-value")
                            .role(Role::Status)
                            .aria_label(zoom.clone())
                            .test_support()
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
                            .icon(IconName::Plus)
                            .accessibility_label("Zoom in")
                            .tooltip(self.shortcut_tooltip(CanvasCommand::ZoomIn, "Zoom in"))
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.run_command(CanvasCommand::ZoomIn, cx);
                            })),
                    )
                    .child(
                        Button::new("canvas-fit-all")
                            .ghost()
                            .small()
                            .icon(IconName::Scan)
                            .accessibility_label("Fit all")
                            .tooltip(self.shortcut_tooltip(CanvasCommand::Fit, "Fit all"))
                            .disabled(!enabled)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.fit_all(cx);
                            })),
                    ),
            )
    }
}

fn zoom_readout(zoom: f32) -> String {
    let percent = zoom * 100.0;
    if percent > 0.0 && percent < 1.0 {
        "<1%".to_owned()
    } else {
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::zoom_readout;

    #[test]
    fn positive_zoom_below_one_percent_remains_visible() {
        assert_eq!(zoom_readout(0.001), "<1%");
        assert_eq!(zoom_readout(0.01), "1%");
        assert_eq!(zoom_readout(0.0), "0%");
    }
}
