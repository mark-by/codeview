use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
};
use gpui_kit::*;

use super::{
    commands::AppCommand,
    shell::{CodeView, PanelSide},
};
use codeview_commands::HumanOrigin;

impl CodeView {
    pub(super) fn render_title_bar(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        TitleBar::new().bg(cx.theme().title_bar).child(
            h_flex()
                .size_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_64()
                        .gap_2()
                        .child(div().font_semibold().child("CodeView"))
                        .child(
                            Button::new("workspace-open-folder")
                                .ghost()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("Open…")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dispatch(
                                        AppCommand::OpenFolder,
                                        HumanOrigin::Panel,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("workspace-rescan")
                                .ghost()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label("Rescan")
                                .disabled(self.coordinator.is_none())
                                .tooltip("Rescan the local workspace")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dispatch(
                                        AppCommand::Rescan,
                                        HumanOrigin::Panel,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.search)
                            .id("workspace-search")
                            .small()
                            .aria_label("Search files and folders")
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
                )
                .child(
                    h_flex()
                        .w_64()
                        .justify_end()
                        .gap_1()
                        .child(
                            Button::new("open-command-palette")
                                .ghost()
                                .small()
                                .label("Commands…")
                                .tooltip("Command palette (⌘K)")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_command_palette(window, cx);
                                })),
                        )
                        .child(
                            Button::new("toggle-left-sidebar")
                                .ghost()
                                .small()
                                .icon(IconName::PanelLeft)
                                .selected(self.left_visible)
                                .accessibility_label("Toggle left sidebar")
                                .tooltip("Toggle left sidebar")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_panel(PanelSide::Left, cx)
                                })),
                        )
                        .child(
                            Button::new("toggle-right-sidebar")
                                .ghost()
                                .small()
                                .icon(IconName::PanelRight)
                                .selected(self.right_visible)
                                .accessibility_label("Toggle right sidebar")
                                .tooltip("Toggle right sidebar")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_panel(PanelSide::Right, cx)
                                })),
                        ),
                ),
        )
    }
}
