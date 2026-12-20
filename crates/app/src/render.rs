use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, div,
};

mod panels;
mod tools;

use super::commands::AppCommand;
use super::shell::{
    CodeView, FocusSearch, OpenCommandPalette, OpenSettings, SHELL_KEY_CONTEXT, ShowFindInCode,
    ShowFindInFile, ShowLocalFiles, ShowSymbols, TogglePanels,
};
use panels::Side;

impl CodeView {
    fn command_surface(&self, cx: &Context<'_, Self>) -> gpui_kit::Div {
        div()
            .track_focus(&self.focus_handle)
            .key_context(SHELL_KEY_CONTEXT)
            .on_action(
                cx.listener(|view, _: &super::shell::ShowWorkspace, window, cx| {
                    view.action(AppCommand::ShowWorkspace, (window, cx));
                }),
            )
            .on_action(
                cx.listener(|view, _: &super::shell::ShowNotes, window, cx| {
                    view.action(AppCommand::ShowNotes, (window, cx));
                }),
            )
            .on_action(
                cx.listener(|view, _: &super::shell::ShowHistory, window, cx| {
                    view.action(AppCommand::ShowHistory, (window, cx));
                }),
            )
            .on_action(
                cx.listener(|view, _: &super::shell::ShowChanges, window, cx| {
                    view.action(AppCommand::ShowChanges, (window, cx));
                }),
            )
            .on_action(
                cx.listener(|view, _: &super::shell::ShowLenses, window, cx| {
                    view.action(AppCommand::ShowLenses, (window, cx));
                }),
            )
            .on_action(
                cx.listener(|view, _: &super::shell::ShowSavedViews, window, cx| {
                    view.action(AppCommand::ShowSavedViews, (window, cx));
                }),
            )
            .on_key_down(cx.listener(|view, event, window, cx| {
                view.handle_shortcut(event, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &OpenCommandPalette, window, cx| {
                view.action(AppCommand::CommandPalette, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &OpenSettings, window, cx| {
                view.action(AppCommand::Settings, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &FocusSearch, window, cx| {
                view.action(AppCommand::FocusSearch, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &TogglePanels, window, cx| {
                view.action(AppCommand::TogglePanels, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &ShowLocalFiles, window, cx| {
                view.action(AppCommand::ShowLocalFiles, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &ShowSymbols, window, cx| {
                view.action(AppCommand::ShowSymbols, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &ShowFindInCode, window, cx| {
                view.action(AppCommand::ShowFindInCode, (window, cx));
            }))
            .on_action(cx.listener(|view, _: &ShowFindInFile, window, cx| {
                view.action(AppCommand::ShowFindInFile, (window, cx));
            }))
    }
}

impl Render for CodeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.trace_workspace("render", cx);
        let widths = self.panel_layout(window);
        let viewport = f32::from(window.viewport_size().width)
            - f32::from(widths.left)
            - f32::from(widths.right);
        self.command_surface(cx)
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .children(
                self.canvas_menu
                    .as_ref()
                    .map(crate::app::context_menu::CanvasMenu::element),
            )
            .map(|root| {
                if self.settings.is_none()
                    && self.left_visible
                    && self.canvas.read(cx).status() != codeview_canvas::CanvasStatus::Ready
                    && self.navigation == super::shell::NavigationSection::LocalFiles
                    && self.error.is_none()
                {
                    root.child(
                        div()
                            .id("workspace-viewport")
                            .test_support()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(self.render_welcome(cx)),
                    )
                } else {
                    root.child(
                        h_flex()
                            .relative()
                            .on_drag_move(cx.listener(|view, event, window, cx| {
                                view.resize_panel(event, (window, cx));
                            }))
                            .items_stretch()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when(self.left_visible, |element| {
                                let navigation = self.render_navigation(cx);
                                element.child(Side::Files.panel((widths.left, navigation), cx))
                            })
                            .child(
                                div()
                                    .id("workspace-viewport")
                                    .test_support()
                                    .v_flex()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(self.canvas.clone())
                                    .children(self.lens_legend(cx))
                                    .children(self.render_map_symbol_targets(cx))
                                    .children(self.render_symbol_layer(window, cx))
                                    .children(self.render_symbol_card(cx))
                                    .children(self.note_viewport())
                                    .children(self.note_explanations(cx))
                                    .children(self.note_return_bar(cx))
                                    .children(self.note_fragment_warning(cx))
                                    .when(
                                        self.changes.has_git()
                                            && self.canvas.read(cx).diff_visible(),
                                        |canvas| canvas.child(self.change_navigation(viewport, cx)),
                                    )
                                    .when(!self.left_visible, |canvas| {
                                        canvas.children(self.render_status(cx))
                                    })
                                    .when(self.symbols.is_loading(), |canvas| {
                                        canvas.child(symbol_progress(cx))
                                    }),
                            )
                            .when(self.notes.open, |body| {
                                let notes = self.notes_panel(cx);
                                body.child(Side::Notes.panel((widths.right, notes), cx))
                            })
                            .children(self.note_connector(cx)),
                    )
                }
            })
            .when(self.quick.is_open(), |root| {
                root.child(self.render_path_results(cx))
            })
    }
}

fn symbol_progress(cx: &App) -> impl IntoElement {
    let label = "Finding symbol connections…";
    h_flex()
        .id("symbol-search-progress")
        .role(Role::Status)
        .aria_label(label)
        .test_support()
        .absolute()
        .left_4()
        .bottom_16()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .text_sm()
        .child(Spinner::new().small().color(cx.theme().primary))
        .child(label)
}
