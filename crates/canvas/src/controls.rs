use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, div, prelude::FluentBuilder as _,
};

use crate::canvas::view::CanvasView;
use crate::{CanvasCommand, CanvasMode, CanvasStatus, CanvasTool};

type CommandButton = (&'static str, CanvasCommand, IconName, &'static str);

const SELECT: CommandButton = (
    "canvas-tool-select",
    CanvasCommand::Select,
    IconName::MousePointer2,
    "Select",
);
const MOVE: CommandButton = (
    "canvas-tool-move",
    CanvasCommand::Move,
    IconName::Hand,
    "Move",
);
const ZOOM_OUT: CommandButton = (
    "canvas-zoom-out",
    CanvasCommand::ZoomOut,
    IconName::Minus,
    "Zoom out",
);
const ZOOM_IN: CommandButton = (
    "canvas-zoom-in",
    CanvasCommand::ZoomIn,
    IconName::Plus,
    "Zoom in",
);
const FIT: CommandButton = (
    "canvas-fit-all",
    CanvasCommand::Fit,
    IconName::Scan,
    "Fit all",
);

impl CanvasView {
    fn shortcut_tooltip(&self, command: CanvasCommand, title: &'static str) -> SharedString {
        self.shortcut_labels
            .get(&command)
            .map_or_else(|| title.into(), |label| format!("{title} ({label})").into())
    }

    fn command_button(
        &self,
        (id, command, icon, title): CommandButton,
        cx: &Context<'_, Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .accessibility_label(title)
            .tooltip(self.shortcut_tooltip(command, title))
            .disabled(self.status() != CanvasStatus::Ready)
            .on_click(cx.listener(move |view, _, _, cx| view.run_command(command, cx)))
    }

    fn settings_buttons(&self, cx: &Context<'_, Self>) -> AnyElement {
        if let Some(settings) = &self.settings_controls {
            return settings(self, cx);
        }
        let dependencies = self.state().filters().display().dependencies_visible();
        let dependency_label = if dependencies {
            "Hide dependencies"
        } else {
            "Show dependencies"
        };
        h_flex()
            .gap_1()
            .child(
                Button::new("canvas-display-dependencies")
                    .ghost()
                    .small()
                    .icon(IconName::Link2)
                    .accessibility_label(dependency_label)
                    .tooltip(dependency_label)
                    .selected(dependencies)
                    .disabled(self.status() != CanvasStatus::Ready)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.set_dependencies_visible(!dependencies, cx);
                    })),
            )
            .child(
                Button::new("canvas-quick-settings")
                    .ghost()
                    .small()
                    .icon(IconName::Settings2)
                    .accessibility_label("Quick Settings")
                    .tooltip("Quick Settings")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::OpenQuickSettings), cx);
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_controls(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let enabled = self.status() == CanvasStatus::Ready;
        let selected_tool = self.state().tool();
        let select_active = selected_tool == CanvasTool::Select;
        let move_active = selected_tool == CanvasTool::Move;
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
                        self.command_button(SELECT, cx)
                            .selected(select_active)
                            .toggled(select_active),
                    )
                    .child(
                        self.command_button(MOVE, cx)
                            .selected(move_active)
                            .toggled(move_active),
                    )
                    .child(self.settings_buttons(cx))
                    .child(self.command_button(ZOOM_OUT, cx))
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
                    .child(self.command_button(ZOOM_IN, cx))
                    .child(self.command_button(FIT, cx)),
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
