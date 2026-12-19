use std::path::Path;

use codeview_lsp::ServerState;
use gpui_kit::{
    App, Context, Div, ParentElement as _, Styled as _,
    assets::IconName,
    component::{
        ActiveTheme, Disableable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{
    Choice, CodeView, Detail, Page, ServerAction, ServerEditor, ServerInfo,
    list::{language_name, project_name, server_status, text_label},
};
use crate::app::settings::setting_row;

impl ServerEditor {
    pub(super) fn detail(
        &self,
        (detail, owner): (&Detail, &CodeView),
        cx: &Context<'_, Self>,
    ) -> Div {
        let (root, language) = detail.server;
        let info = owner.server_info(root, language);
        let initial = Choice::initial(language, detail.detected.is_some());
        let back_to_choices = detail.page == Page::Choose
            && detail.choice == Choice::Local
            && initial != Choice::Local;
        let heading = h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("language-server-back")
                    .small()
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .accessibility_label(if back_to_choices {
                        "Back to server choices"
                    } else {
                        "Back to language servers"
                    })
                    .disabled(info.operation.busy)
                    .on_click(cx.listener(move |editor, _, _, cx| {
                        if back_to_choices {
                            editor.set_page(Page::Choose, cx);
                        } else {
                            editor.detail = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(language_name(language)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(root.map_or_else(
                                || "Settings for all projects".to_owned(),
                                |root| {
                                    format!(
                                        "Settings for all projects · Session: {}",
                                        project_name(owner, root)
                                    )
                                },
                            )),
                    ),
            );
        let body = if info.operation.busy
            && (info.stage.is_some() && detail.pending.is_none()
                || detail
                    .pending
                    .is_some_and(|attempt| matches!(attempt.choice, Choice::Package(_))))
        {
            Self::progress((detail, &info), cx)
        } else {
            match detail.page {
                Page::Status => Self::status((detail, &info), cx),
                Page::Choose => self.choose((detail, &info), cx),
                Page::Retry(package) => self.retry((package, &info), cx),
                Page::Diagnostics => self.diagnostics(&info, cx),
                Page::Log => Self::log(&info, cx),
            }
        };
        v_flex().w_full().gap_4().child(heading).child(body)
    }

    fn status((detail, info): (&Detail, &ServerInfo), cx: &Context<'_, Self>) -> Div {
        let busy = info.operation.busy || matches!(info.state, ServerState::Starting);
        let (status, color) = server_status(&info.state, cx);
        let status = if status == "Ready" {
            "Ready to start"
        } else {
            status
        };
        let name = info.managed.clone().or_else(|| {
            executable(info)
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
        });
        let toggle = Switch::new("language-server-auto-start")
            .small()
            .accessibility_label("Start when selecting a symbol")
            .checked(info.auto_start)
            .disabled(busy)
            .on_change(cx.listener(|editor, checked, _, cx| {
                editor.dispatch(ServerAction::AutoStart(*checked), cx);
            }));
        let installation = Button::new("language-server-installation")
            .small()
            .ghost()
            .label(if detail.installation { "Hide" } else { "Show" })
            .accessibility_label(if detail.installation {
                "Hide installation"
            } else {
                "Show installation"
            })
            .on_click(cx.listener(|editor, _, _, cx| {
                if let Some(detail) = &mut editor.detail {
                    detail.installation = !detail.installation;
                }
                cx.notify();
            }));
        let diagnostics = Button::new("language-server-diagnostics")
            .small()
            .ghost()
            .label("Open")
            .accessibility_label("Open diagnostics")
            .disabled(busy)
            .on_click(cx.listener(|editor, _, window, cx| {
                let path = editor.detail.as_ref().and_then(|detail| {
                    editor.owner.upgrade().and_then(|owner| {
                        let info = owner.read(cx).server_info(detail.server.0, detail.server.1);
                        executable(&info).map(Path::to_owned)
                    })
                });
                editor.set_path(path, (window, cx));
                editor.set_page(Page::Diagnostics, cx);
            }));
        v_flex()
            .gap_2()
            .children(name.map(|name| div().font_semibold().child(name)))
            .child(text_label("language-server-detail-status", status).text_color(color))
            .children(info.error.as_ref().map(|message| {
                text_label("language-server-operation-error", message.clone())
                    .text_color(cx.theme().danger)
            }))
            .child(setting_row("Start when selecting a symbol", toggle, cx))
            .child(setting_row(
                if info.managed.is_some() {
                    "Installation · CodeView managed"
                } else {
                    "Installation"
                },
                installation,
                cx,
            ))
            .when(detail.installation, |panel| {
                panel.child(installation_details(info, cx))
            })
            .child(setting_row("Diagnostics", diagnostics, cx))
            .when(detail.server.1 == codeview_lsp::Language::CSharp, |panel| {
                panel.child(Self::sdk_info(detail, busy, cx))
            })
            .child(Self::process_buttons((detail, info, busy), cx))
    }

    fn process_buttons(
        (detail, info, busy): (&Detail, &ServerInfo, bool),
        cx: &Context<'_, Self>,
    ) -> Div {
        let change = Button::new("language-server-change")
            .small()
            .outline()
            .label("Change…")
            .disabled(busy)
            .on_click(cx.listener(|editor, _, _, cx| {
                editor.set_page(Page::Choose, cx);
            }));
        let controls = h_flex().gap_2().flex_wrap().pt_2();
        let controls = match (detail.server.0, &info.state) {
            (Some(_), ServerState::Running) => controls
                .child(
                    Button::new("language-server-restart")
                        .small()
                        .outline()
                        .label("Restart")
                        .disabled(busy)
                        .on_click(cx.listener(|editor, _, _, cx| {
                            editor.dispatch(ServerAction::Restart, cx);
                        })),
                )
                .child(
                    Button::new("language-server-stop")
                        .small()
                        .outline()
                        .label("Stop")
                        .disabled(busy)
                        .on_click(cx.listener(|editor, _, _, cx| {
                            editor.dispatch(ServerAction::Stop, cx);
                        })),
                ),
            (
                Some(_),
                ServerState::Ready { .. } | ServerState::Starting | ServerState::Failed { .. },
            ) => controls.child(
                Button::new("language-server-start")
                    .small()
                    .primary()
                    .label("Start")
                    .disabled(busy || executable(info).is_none())
                    .on_click(cx.listener(|editor, _, _, cx| {
                        editor.dispatch(ServerAction::Start, cx);
                    })),
            ),
            _ => controls,
        };
        controls.child(change).when(info.configured, |controls| {
            controls.child(
                Button::new("language-server-reset-executable")
                    .small()
                    .ghost()
                    .label("Detect server automatically")
                    .disabled(busy)
                    .on_click(cx.listener(|editor, _, window, cx| {
                        editor.set_path(None, (window, cx));
                        editor.dispatch(ServerAction::ResetExecutable, cx);
                    })),
            )
        })
    }

    fn diagnostics(&self, info: &ServerInfo, cx: &Context<'_, Self>) -> Div {
        let status_error = match &info.state {
            ServerState::Failed { reason } => Some(reason),
            _ => None,
        };
        v_flex()
            .gap_3()
            .child(div().text_sm().font_semibold().child("Diagnostics"))
            .children(info.error.as_ref().or(status_error).map(|error| {
                text_label("language-server-diagnostic-error", error.clone())
                    .text_color(cx.theme().danger)
            }))
            .child(self.executable_field(info.operation.busy, cx))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(self.verify_button(("Verify again", info.operation.busy), cx))
                    .child(
                        Button::new("language-server-diagnostics-choose")
                            .small()
                            .outline()
                            .label("Choose server…")
                            .disabled(info.operation.busy)
                            .on_click(
                                cx.listener(|editor, _, _, cx| editor.set_page(Page::Choose, cx)),
                            ),
                    )
                    .child(
                        Button::new("language-server-log")
                            .small()
                            .outline()
                            .label("View log…")
                            .disabled(info.operation.busy)
                            .on_click(
                                cx.listener(|editor, _, _, cx| editor.set_page(Page::Log, cx)),
                            ),
                    ),
            )
    }

    fn log(info: &ServerInfo, cx: &Context<'_, Self>) -> Div {
        v_flex()
            .gap_3()
            .child(
                Button::new("language-server-log-back")
                    .small()
                    .ghost()
                    .label("Back to diagnostics")
                    .on_click(
                        cx.listener(|editor, _, _, cx| editor.set_page(Page::Diagnostics, cx)),
                    ),
            )
            .child(log_lines(info, cx))
    }
}

fn installation_details(info: &ServerInfo, cx: &App) -> Div {
    let source = info.managed.as_ref().map_or_else(
        || "Local executable".to_owned(),
        |package| format!("CodeView managed / {package}"),
    );
    let path = executable(info).map(|path| path.display().to_string());
    v_flex()
        .gap_1()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(source)
        .children(path.map(|path| text_label("language-server-executable-path", path)))
}

pub(super) fn executable(info: &ServerInfo) -> Option<&Path> {
    info.executable.as_deref().or(match &info.state {
        ServerState::Ready { executable } => Some(executable.as_path()),
        _ => None,
    })
}

pub(super) fn log_lines(info: &ServerInfo, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .when(info.log.is_empty(), |log| {
            log.child("No diagnostic events recorded.")
        })
        .children(info.log.iter().map(|line| div().child(line.clone())))
}
