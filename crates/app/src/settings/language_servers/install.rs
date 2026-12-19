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
use crate::app::managed_server::Stage;

impl ServerEditor {
    pub(super) fn choose(
        &self,
        (detail, info): (&Detail, &ServerInfo),
        cx: &Context<'_, Self>,
    ) -> Div {
        let language = detail.server.1;
        let busy = info.operation.busy;
        let buttons = h_flex().justify_end().flex_wrap().gap_2().child(
            Button::new("language-server-choose-cancel")
                .small()
                .ghost()
                .label("Cancel")
                .disabled(busy)
                .on_click(cx.listener(|editor, _, _, cx| editor.leave_chooser(cx))),
        );
        let options = if detail.choice == Choice::Local {
            v_flex()
        } else {
            Self::choices(detail, busy, cx)
        };
        options
            .gap_2()
            .when(
                language == Language::CSharp && detail.choice == Choice::Detected,
                |panel| panel.child(Self::sdk_info(detail, busy, cx)),
            )
            .child(self.choice_body((detail, info), (buttons, cx)))
    }

    fn choices(detail: &Detail, busy: bool, cx: &Context<'_, Self>) -> Div {
        v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("Choose a server"))
            .children(detail.detected.as_ref().map(|path| {
                choice_button(Choice::Detected, (detail, busy), cx)
                    .accessibility_label("Use detected server")
                    .child(choice_text(
                        format!(
                            "{} · Found on this Mac",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        path.display().to_string(),
                        cx,
                    ))
            }))
            .children(Package::choices(detail.server.1).iter().map(|package| {
                let label = match package {
                    Package::Pyright => "Pyright",
                    Package::Basedpyright => "Basedpyright",
                    _ => "Install in CodeView",
                };
                choice_button(Choice::Package(*package), (detail, busy), cx)
                    .accessibility_label(label)
                    .child(choice_text(label.into(), source_text(*package), cx))
            }))
            .child(
                choice_button(Choice::Local, (detail, busy), cx)
                    .accessibility_label("Local executable")
                    .child(choice_text(
                        "Local executable".into(),
                        "Choose a different file…".into(),
                        cx,
                    )),
            )
    }

    fn choice_body(
        &self,
        (detail, info): (&Detail, &ServerInfo),
        (buttons, cx): (Div, &Context<'_, Self>),
    ) -> Div {
        let busy = info.operation.busy;
        let language = detail.server.1;
        match detail.choice {
            Choice::Detected => {
                let path = detail.detected.clone();
                let ready = language != Language::CSharp || detail.sdk.is_some();
                v_flex()
                    .gap_2()
                    .children(info.error.as_ref().map(|error| {
                        text_label("language-server-verify-error", error.clone())
                            .text_color(cx.theme().danger)
                    }))
                    .child(
                        buttons.child(
                            Button::new("language-server-use")
                                .small()
                                .primary()
                                .disabled(busy || path.is_none() || !ready)
                                .label(if busy {
                                    "Verifying…"
                                } else if info.error.is_some() {
                                    "Retry"
                                } else {
                                    "Use server"
                                })
                                .on_click(cx.listener(move |editor, _, _, cx| {
                                    if let Some(path) = path.clone() {
                                        editor.dispatch(ServerAction::Verify(path), cx);
                                    }
                                })),
                        ),
                    )
            }
            Choice::Package(package) => v_flex()
                .gap_2()
                .when(
                    language == Language::CSharp && matches!(detail.sdk, Some(Err(_))),
                    |panel| panel.child(Self::sdk_info(detail, busy, cx)),
                )
                .child(
                    div()
                        .text_xs()
                        .child("The local installation will not change."),
                )
                .child(
                    buttons.child(
                        Button::new("language-server-install")
                            .small()
                            .primary()
                            .label("Install")
                            .disabled(
                                busy || (language == Language::CSharp && detail.sdk.is_none()),
                            )
                            .on_click(cx.listener(move |editor, _, _, cx| {
                                editor.dispatch(ServerAction::Install(package), cx);
                            })),
                    ),
                ),
            Choice::Local => v_flex()
                .gap_3()
                .child(self.executable_field(busy, cx))
                .when(language == Language::CSharp, |panel| {
                    panel.child(Self::sdk_info(detail, busy, cx))
                })
                .children(info.error.as_ref().map(|error| {
                    text_label("language-server-verify-error", error.clone())
                        .text_color(cx.theme().danger)
                }))
                .child(buttons.child(self.verify_button(
                    (
                        if info.error.is_some() {
                            "Retry"
                        } else {
                            "Verify"
                        },
                        busy || (language == Language::CSharp && detail.sdk.is_none()),
                    ),
                    cx,
                ))),
        }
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
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.browse(false, (window, cx));
                            })),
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
            Choice::Local | Choice::Detected => None,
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
    (detail, busy): (&Detail, bool),
    cx: &Context<'_, ServerEditor>,
) -> Button {
    let id = match choice {
        Choice::Detected => "language-server-choice-detected",
        Choice::Package(Package::CSharp) => "language-server-choice-csharp",
        Choice::Package(Package::Rust) => "language-server-choice-rust",
        Choice::Package(Package::Go) => "language-server-choice-go",
        Choice::Package(Package::TypeScript) => "language-server-choice-typescript",
        Choice::Package(Package::Pyright) => "language-server-choice-pyright",
        Choice::Package(Package::Basedpyright) => "language-server-choice-basedpyright",
        Choice::Local => "language-server-choice-local",
    };
    let selected = detail.choice == choice;
    Button::new(id)
        .small()
        .outline()
        .w_full()
        .h(gpui_kit::rems(3.5))
        .justify_start()
        .child(
            h_flex()
                .size_4()
                .rounded_full()
                .border_1()
                .border_color(if selected {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .justify_center()
                .items_center()
                .when(selected, |ring| {
                    ring.child(div().size_2().rounded_full().bg(cx.theme().primary))
                }),
        )
        .selected(selected)
        .disabled(busy)
        .on_click(cx.listener(move |editor, _, _, cx| {
            if let Some(detail) = &mut editor.detail {
                detail.choice = choice;
            }
            cx.notify();
        }))
}

fn package_source(package: Package, cx: &App) -> Div {
    choice_text(package.executable().into(), source_text(package), cx)
}

fn choice_text(title: String, subtitle: String, cx: &App) -> Div {
    v_flex()
        .min_w_0()
        .gap_1()
        .child(div().text_sm().font_semibold().truncate().child(title))
        .child(
            div()
                .text_xs()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle),
        )
}

fn source_text(package: Package) -> String {
    format!(
        "{} / {} · {}",
        package.source(),
        package.name(),
        match package {
            Package::CSharp => "Requires the .NET 10 SDK",
            Package::Go => "Requires Go",
            Package::Rust => "Requires rustup · Includes a minimal Rust toolchain",
            Package::TypeScript => "Requires Node.js and npm · Includes TypeScript",
            Package::Pyright | Package::Basedpyright => "Requires Node.js and npm",
        }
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
