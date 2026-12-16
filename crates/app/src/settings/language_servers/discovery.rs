use std::path::PathBuf;

use codeview_lsp::{Language, LaunchProfile};
use codeview_persistence::WorkspaceStore;
use gpui_kit::{
    Context, Div, ParentElement as _, Styled as _,
    component::{
        ActiveTheme, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};

use super::{Choice, Detail, Page, ServerEditor, list::text_label};
use crate::app::managed_server::Dotnet;

impl ServerEditor {
    pub(super) fn discover(&mut self, selected: Option<PathBuf>, cx: &Context<'_, Self>) {
        let (Some(detail), Some(owner)) = (&mut self.detail, self.owner.upgrade()) else {
            return;
        };
        let owner = owner.read(cx);
        let (root, language) = detail.server;
        let project = owner
            .coordinator_for(root)
            .map(|c| c.root().path().to_owned());
        let dirs = owner.runtime.directories();
        detail.selected_sdk.clone_from(&selected);
        detail.sdk = None;
        let worker = owner.runtime.spawn(async move {
            let detected = LaunchProfile::standard(language).verify().await.ok();
            let mut path = selected;
            let sdk = if language == Language::CSharp {
                let result = async {
                    if path.is_none()
                        && let Some(project) = project
                    {
                        path = WorkspaceStore::open(&dirs)?
                            .load_servers(&project)?
                            .remove(Dotnet::PREFERENCE)
                            .and_then(|p| p.executable);
                    }
                    Dotnet::detect(path.as_deref()).await
                }
                .await;
                Some(result.map_err(|error| format!("{error:#}")))
            } else {
                None
            };
            (detected, path, sdk)
        });
        // Смена проекта или повторный выбор файла сбрасывает предыдущую задачу UI.
        detail.discovery = Some(cx.spawn(async move |editor, cx| {
            let result = match worker {
                Ok(task) => task.await.map_err(|error| error.to_string()),
                Err(error) => Err(error),
            };
            if let Err(error) = editor.update(cx, |editor, cx| {
                if let Some(detail) = &mut editor.detail {
                    match result {
                        Ok((detected, path, sdk)) => {
                            detail.detected = detail.detected.take().or(detected);
                            detail.selected_sdk = path;
                            detail.sdk = sdk;
                        }
                        Err(error) => detail.sdk = Some(Err(error)),
                    }
                    cx.notify();
                }
            }) {
                tracing::debug!(%error, "Редактор закрыт до завершения поиска сервера");
            }
        }));
    }

    pub(super) fn sdk_info(detail: &Detail, busy: bool, cx: &Context<'_, Self>) -> Div {
        let panel = v_flex().gap_1().text_xs();
        let panel = match &detail.sdk {
            Some(Ok(sdk)) => {
                let panel = panel.child(
                    text_label(
                        "language-server-sdk",
                        format!("Detected .NET SDK {}", sdk.version),
                    )
                    .text_color(cx.theme().success),
                );
                if detail.choice != Choice::Local {
                    return panel;
                }
                panel.child(sdk.path.display().to_string())
            }
            Some(Err(error)) => panel.child(
                text_label("language-server-sdk-error", error.clone())
                    .text_color(cx.theme().danger),
            ),
            None => return panel.child("Looking for the .NET SDK…"),
        };
        panel.child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("language-server-locate-dotnet")
                        .small()
                        .outline()
                        .label("Locate dotnet…")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|editor, _, window, cx| editor.browse(true, (window, cx))),
                        ),
                )
                .child(
                    Button::new("language-server-sdk-diagnostics")
                        .small()
                        .ghost()
                        .label("Diagnostics…")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|editor, _, _, cx| editor.set_page(Page::Diagnostics, cx)),
                        ),
                ),
        )
    }
}
