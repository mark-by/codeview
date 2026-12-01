use codeview_commands::HumanOrigin;
use codeview_workspace::WorkspaceStatus;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use super::{commands::AppCommand, shell::CodeView};

impl CodeView {
    pub(super) fn render_status(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let loading = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| match snapshot.status() {
                WorkspaceStatus::Loading(progress) => Some(format!(
                    "{:?} {}/{}",
                    progress.stage(),
                    progress.completed(),
                    progress.total()
                )),
                _ => None,
            });
        let status = self
            .error
            .as_ref()
            .map(ToString::to_string)
            .or(loading)
            .unwrap_or_else(|| {
                self.snapshot.as_ref().map_or_else(
                    || "Open a local folder".to_owned(),
                    |snapshot| {
                        format!(
                            "{} files · {:?}",
                            snapshot.source().len(),
                            snapshot.status()
                        )
                    },
                )
            });
        h_flex()
            .gap_2()
            .p_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(status)
            .when(
                self.snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !snapshot.status().is_terminal()),
                |element| {
                    element.child(
                        Button::new("workspace-cancel")
                            .ghost()
                            .xsmall()
                            .label("Cancel")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dispatch(AppCommand::Cancel, HumanOrigin::Panel, window, cx);
                            })),
                    )
                },
            )
    }
}
