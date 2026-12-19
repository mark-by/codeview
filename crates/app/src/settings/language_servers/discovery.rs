use std::path::PathBuf;

use codeview_lsp::{Language, LaunchProfile};
use codeview_persistence::WorkspaceStore;
use gpui_kit::{
    Context, Div, ParentElement as _, Styled as _, WeakEntity,
    component::{
        ActiveTheme, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
};

use super::{CodeView, Detail, Page, ServerEditor, list::text_label};
use crate::app::managed_server::Dotnet;

pub(super) enum SdkChoice {
    Restore,
    Select(PathBuf),
    Reset,
}

pub(super) fn load_global_preferences(
    owner: &WeakEntity<CodeView>,
    cx: &Context<'_, ServerEditor>,
) {
    let Some(owner) = owner.upgrade() else {
        return;
    };
    let view = owner.read(cx);
    let dirs = view.runtime.directories();
    let worker = view
        .runtime
        .spawn(async move { WorkspaceStore::open(&dirs)?.load_global_servers() });
    let owner = owner.downgrade();
    cx.spawn(async move |editor, cx| {
        let result = match worker {
            Ok(task) => task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string())),
            Err(error) => Err(error),
        };
        match result {
            Ok(saved) => {
                if let Err(error) = owner.update(cx, |owner, cx| {
                    owner.load_global_server_controls(saved);
                    cx.notify();
                }) {
                    tracing::debug!(%error, "Окно закрыто до чтения настроек LSP");
                }
            }
            Err(error) => {
                if let Err(error) = editor.update(cx, |editor, cx| {
                    editor.preferences_error = Some(error);
                    cx.notify();
                }) {
                    tracing::debug!(%error, "Окно закрыто до чтения настроек LSP");
                }
            }
        }
    })
    .detach();
}

impl ServerEditor {
    pub(super) fn discover(&mut self, choice: SdkChoice, cx: &Context<'_, Self>) {
        let (Some(detail), Some(owner)) = (&mut self.detail, self.owner.upgrade()) else {
            return;
        };
        let owner = owner.read(cx);
        let (root, language) = detail.server;
        let project = root
            .and_then(|root| owner.coordinator_for(root))
            .map(|coordinator| coordinator.root().path().to_owned());
        let dirs = owner.runtime.directories();
        let targets = if matches!(choice, SdkChoice::Restore) {
            Vec::new()
        } else {
            owner.server_targets()
        };
        detail.sdk = None;
        let worker = owner.runtime.spawn(async move {
            let detected = LaunchProfile::standard(language).verify().await.ok();
            let sdk = if language == Language::CSharp {
                let result = match choice {
                    SdkChoice::Restore => restore_sdk(&dirs, project.as_deref()).await,
                    SdkChoice::Select(path) => {
                        let sdk = Dotnet::select(&dirs, &path).await;
                        if let Ok(sdk) = &sdk {
                            update_sdk(&targets, Some(&sdk.path)).await;
                        }
                        sdk.map(|sdk| (Some(sdk.path.clone()), Ok(sdk)))
                    }
                    SdkChoice::Reset => reset_sdk(&dirs, &targets).await,
                };
                Some(result)
            } else {
                None
            };
            (detected, sdk)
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
                        Ok((detected, sdk)) => {
                            detail.detected = detail.detected.take().or(detected);
                            match sdk {
                                Some(Ok((path, sdk))) => {
                                    detail.selected_sdk = path;
                                    detail.sdk = Some(sdk.map_err(|error| format!("{error:#}")));
                                }
                                Some(Err(error)) => detail.sdk = Some(Err(format!("{error:#}"))),
                                None => {}
                            }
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
                panel.children(
                    detail
                        .selected_sdk
                        .as_ref()
                        .map(|path| path.display().to_string()),
                )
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
                .when(detail.selected_sdk.is_some(), |actions| {
                    actions.child(
                        Button::new("language-server-reset-dotnet")
                            .small()
                            .ghost()
                            .label("Detect .NET SDK automatically")
                            .disabled(busy)
                            .on_click(cx.listener(|editor, _, _, cx| {
                                editor.discover(SdkChoice::Reset, cx);
                                cx.notify();
                            })),
                    )
                })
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

type SdkDetection = (Option<PathBuf>, anyhow::Result<Dotnet>);

async fn restore_sdk(
    directories: &codeview_persistence::AppDirectories,
    project: Option<&std::path::Path>,
) -> anyhow::Result<SdkDetection> {
    let store = WorkspaceStore::open(directories)?;
    let mut saved = match project {
        Some(path) => store.load_servers(path)?,
        None => store.load_global_servers()?,
    };
    let path = saved
        .remove(Dotnet::PREFERENCE)
        .and_then(|profile| profile.executable);
    let sdk = Dotnet::detect(path.as_deref()).await;
    Ok((path, sdk))
}

async fn reset_sdk(
    directories: &codeview_persistence::AppDirectories,
    targets: &[crate::app::server_control::SessionTarget],
) -> anyhow::Result<SdkDetection> {
    WorkspaceStore::open(directories)?.save_server_executable(Dotnet::PREFERENCE, None)?;
    update_sdk(targets, None).await;
    Ok((None, Dotnet::detect(None).await))
}

async fn update_sdk(
    targets: &[crate::app::server_control::SessionTarget],
    path: Option<&std::path::Path>,
) {
    for (root, _, lsp) in targets {
        if let Err(error) = lsp
            .set_next_dotnet(path.map(std::path::Path::to_owned))
            .await
        {
            tracing::warn!(%error, ?root, "Не удалось обновить путь dotnet для проекта");
        }
    }
}
