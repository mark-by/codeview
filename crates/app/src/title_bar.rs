mod panels;

use codeview_commands::HumanOrigin;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, MoveDown, MoveUp};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Sizable as _, StyledExt as _, TitleBar, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::commands::AppCommand;
use super::shell::CodeView;

impl CodeView {
    pub(super) fn render_title_bar(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let trailing_width = if cfg!(target_os = "macos") {
            // TitleBar добавляет 80 px слева под traffic lights; 5rem компенсируют смещение центра.
            rems(21.)
        } else {
            rems(16.)
        };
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
                                .accessibility_label("Open folder…")
                                .tooltip(
                                    self.shortcuts
                                        .tooltip(AppCommand::OpenFolder, "Open folder"),
                                )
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
                                .disabled(self.coordinator.is_none())
                                .accessibility_label("Rescan workspace")
                                .tooltip(
                                    self.shortcuts
                                        .tooltip(AppCommand::Rescan, "Rescan workspace"),
                                )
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
                    div().flex_1().min_w_0().flex().justify_center().child(
                        div()
                            .w(rems(24.5))
                            .max_w_full()
                            .min_w_0()
                            .capture_any_mouse_down(cx.listener(
                                |view, event: &MouseDownEvent, window, cx| {
                                    if event.button == MouseButton::Left {
                                        view.open_paths(window, cx);
                                    }
                                },
                            ))
                            .capture_action(cx.listener(|view, _: &MoveDown, _, cx| {
                                view.move_quick(1, cx);
                            }))
                            .capture_action(cx.listener(|view, _: &MoveUp, _, cx| {
                                view.move_quick(-1, cx);
                            }))
                            .capture_action(cx.listener(|view, _: &Escape, window, cx| {
                                if view.quick.is_open() {
                                    view.dismiss_quick(window, cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(
                                Input::new(&self.search)
                                    .id("workspace-search")
                                    .small()
                                    .aria_label("Go to file, folder or symbol")
                                    .prefix(Icon::new(IconName::Search).small())
                                    .when_some(
                                        self.shortcuts.keycap(AppCommand::FocusSearch),
                                        |input, key| {
                                            input.suffix(Kbd::label(key).appearance(false))
                                        },
                                    )
                                    .cleanable(true),
                            ),
                    ),
                )
                .child(
                    h_flex()
                        .w(trailing_width)
                        .justify_end()
                        .gap_1()
                        .children(self.update_toolbar(cx))
                        .child(
                            Button::new("open-command-palette")
                                .ghost()
                                .small()
                                .icon(IconName::Command)
                                .accessibility_label("Command palette")
                                .tooltip(
                                    self.shortcuts
                                        .tooltip(AppCommand::CommandPalette, "Command palette"),
                                )
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dispatch(
                                        AppCommand::CommandPalette,
                                        HumanOrigin::Panel,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("open-notes")
                                .ghost()
                                .small()
                                .icon(IconName::MessageSquare)
                                .accessibility_label("Notes")
                                .tooltip(self.shortcuts.tooltip(AppCommand::ShowNotes, "Notes"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dispatch(
                                        AppCommand::ShowNotes,
                                        HumanOrigin::Panel,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(panels::panels_menu(self, cx))
                        .child(
                            Button::new("open-settings")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .accessibility_label("Settings…")
                                .tooltip(self.shortcuts.tooltip(AppCommand::Settings, "Settings"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dispatch(
                                        AppCommand::Settings,
                                        HumanOrigin::Panel,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
        )
    }
}
