use codeview_lsp::Language;
use gpui_kit::{
    App, Context, Div, ParentElement as _, Styled as _,
    component::{
        ActiveTheme, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{
    Choice, Detail, Package, Page, ServerAction, ServerEditor, ServerInfo, detail::log_lines,
    list::text_label,
};
use crate::managed_server::Stage;

impl ServerEditor {
    pub(super) fn choose(
        &self,
        (detail, info): (&Detail, &ServerInfo),
        cx: &Context<'_, Self>,
    ) -> Div {
        let python = detail.server.1 == Language::Python;
        let busy = info.busy;
        let buttons = h_flex().flex_wrap().gap_2().child(
            Button::new("language-server-choose-cancel")
                .small()
                .ghost()
                .label("Cancel")
                .disabled(busy)
                .on_click(cx.listener(|editor, _, _, cx| editor.leave_chooser(cx))),
        );
        v_flex()
            .gap_3()
            .child(div().text_sm().font_semibold().child("Choose a server"))
            .when(python, |panel| {
                panel
                    .child(choice_button(
                        Choice::Package(Package::Pyright),
                        (detail.choice, busy),
                        cx,
                    ))
                    .child(choice_button(
                        Choice::Package(Package::Basedpyright),
                        (detail.choice, busy),
                        cx,
                    ))
                    .child(choice_button(Choice::Local, (detail.choice, busy), cx))
            })
            .child(match detail.choice {
                Choice::Package(package) => {
                    v_flex().gap_3().child(package_source(package, cx)).child(
                        buttons.child(
                            Button::new("language-server-install")
                                .small()
                                .primary()
                                .label("Install")
                                .disabled(busy)
                                .on_click(cx.listener(move |editor, _, _, cx| {
                                    editor.dispatch(ServerAction::Install(package), cx);
                                })),
                        ),
                    )
                }
                Choice::Local => v_flex()
                    .gap_3()
                    .child(self.executable_field(busy, cx))
                    .children(info.error.as_ref().map(|error| {
                        text_label("language-server-verify-error", error.clone())
                            .text_color(cx.theme().danger)
                    }))
                    .child(buttons.child(self.verify_button(("Verify", busy), cx))),
            })
    }

    pub(super) fn executable_field(&self, busy: bool, cx: &Context<'_, Self>) -> Div {
        v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("Local executable"))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .id("language-server-executable")
                                .w_full()
                                .disabled(busy),
                        ),
                    )
                    .child(
                        Button::new("language-server-browse")
                            .small()
                            .outline()
                            .label("Browse…")
                            .accessibility_label("Browse for a local executable")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|editor, _, window, cx| editor.browse(window, cx)),
                            ),
                    ),
            )
            .when(self.picker_error, |form| {
                form.child(
                    text_label(
                        "language-server-picker-error",
                        "Could not open the file picker.",
                    )
                    .text_color(cx.theme().danger),
                )
            })
    }

    pub(super) fn verify_button(
        &self,
        (label, busy): (&'static str, bool),
        cx: &Context<'_, Self>,
    ) -> Button {
        Button::new("language-server-verify")
            .small()
            .primary()
            .label(if busy { "Verifying…" } else { label })
            .disabled(busy || self.input.read(cx).value().trim().is_empty())
            .on_click(cx.listener(|editor, _, _, cx| editor.verify(cx)))
    }

    pub(super) fn progress((detail, info): (&Detail, &ServerInfo), cx: &Context<'_, Self>) -> Div {
        let stage = info.stage.unwrap_or(Stage::Download);
        let label = match stage {
            Stage::Download => "Downloading",
            Stage::Install => "Installing",
            Stage::Verify => "Verifying executable",
        };
        let package = detail.pending.and_then(|attempt| match attempt.choice {
            Choice::Package(package) => Some(package),
            Choice::Local => None,
        });
        v_flex()
            .gap_3()
            .children(package.map(|package| package_source(package, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(Spinner::new().small().color(cx.theme().primary))
                    .child(text_label("language-server-stage", label)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Download · Install · Verify executable"),
            )
            .child(
                Button::new("language-server-install-cancel")
                    .small()
                    .outline()
                    .label("Cancel")
                    .on_click(
                        cx.listener(|editor, _, _, cx| editor.dispatch(ServerAction::Cancel, cx)),
                    ),
            )
    }

    pub(super) fn retry(
        &self,
        (package, info): (Package, &ServerInfo),
        cx: &Context<'_, Self>,
    ) -> Div {
        let error = info
            .error
            .as_deref()
            .unwrap_or("Could not install this server.");
        v_flex()
            .gap_3()
            .child(package_source(package, cx))
            .child(
                text_label("language-server-install-error", error.to_owned())
                    .text_color(cx.theme().danger),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("language-server-retry")
                            .small()
                            .primary()
                            .label("Retry")
                            .on_click(cx.listener(move |editor, _, _, cx| {
                                editor.dispatch(ServerAction::Install(package), cx);
                            })),
                    )
                    .child(
                        Button::new("language-server-choose-another")
                            .small()
                            .outline()
                            .label("Choose another")
                            .on_click(
                                cx.listener(|editor, _, _, cx| editor.set_page(Page::Choose, cx)),
                            ),
                    ),
            )
            .child(log_lines_toggle(self, info, cx))
    }

    fn leave_chooser(&mut self, cx: &mut Context<'_, Self>) {
        let (Some(detail), Some(owner)) = (&mut self.detail, self.owner.upgrade()) else {
            return;
        };
        let info = owner.read(cx).server_info(detail.server.0, detail.server.1);
        if matches!(info.state, codeview_lsp::ServerState::NotInstalled) {
            self.detail = None;
        } else {
            detail.page = Page::Status;
        }
        cx.notify();
    }
}

fn choice_button(
    choice: Choice,
    (selected, busy): (Choice, bool),
    cx: &Context<'_, ServerEditor>,
) -> Button {
    let (id, label) = match choice {
        Choice::Package(Package::Pyright) => ("language-server-choice-pyright", "Pyright"),
        Choice::Package(Package::Basedpyright) => {
            ("language-server-choice-basedpyright", "Basedpyright")
        }
        Choice::Local => ("language-server-choice-local", "Local executable"),
    };
    Button::new(id)
        .small()
        .outline()
        .w_full()
        .label(label)
        .selected(selected == choice)
        .disabled(busy)
        .on_click(cx.listener(move |editor, _, _, cx| {
            if let Some(detail) = &mut editor.detail {
                detail.choice = choice;
            }
            cx.notify();
        }))
}

fn package_source(package: Package, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .child(div().text_sm().font_semibold().child(package.executable()))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("npm / {} · CodeView", package.name())),
        )
}

fn log_lines_toggle(
    editor: &ServerEditor,
    info: &ServerInfo,
    cx: &Context<'_, ServerEditor>,
) -> Div {
    let expanded = editor
        .detail
        .as_ref()
        .is_some_and(|detail| detail.installation);
    v_flex()
        .gap_2()
        .child(
            Button::new("language-server-install-details")
                .small()
                .ghost()
                .label(if expanded { "Hide details" } else { "Details" })
                .on_click(cx.listener(|editor, _, _, cx| {
                    if let Some(detail) = &mut editor.detail {
                        detail.installation = !detail.installation;
                    }
                    cx.notify();
                })),
        )
        .when(expanded, |panel| panel.child(log_lines(info, cx)))
}
