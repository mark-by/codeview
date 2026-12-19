use std::path::PathBuf;

use codeview_lsp::{Language, LaunchProfile};
use codeview_persistence::{AppDirectories, WorkspaceStore};
use gpui_kit::{
    Context, Div, Entity, ParentElement as _, Styled as _, WeakEntity,
    component::{
        ActiveTheme, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
};

use super::{CodeView, Detail, Page, Server, ServerEditor, list::text_label};
use crate::app::{
    managed_server::Dotnet,
    server_control::{SessionTarget, sdk::SdkRequest},
};

pub(super) enum SdkChoice {
    Restore,
    Select(PathBuf),
    Reset,
}

enum SdkDiscovery {
    Restore(Option<PathBuf>),
    Change {
        request: SdkRequest,
        path: Option<PathBuf>,
        targets: Vec<SessionTarget>,
    },
}

impl SdkDiscovery {
    fn prepare(
        (owner, dirs): (&Entity<CodeView>, &AppDirectories),
        ((root, language), choice): (Server, SdkChoice),
        cx: &mut Context<'_, ServerEditor>,
    ) -> Option<Self> {
        if language != Language::CSharp {
            return None;
        }
        let path = match choice {
            SdkChoice::Restore => {
                let project = root
                    .and_then(|root| owner.read(cx).coordinator_for(root))
                    .map(|coordinator| coordinator.root().path().to_owned());
                return Some(Self::Restore(project));
            }
            SdkChoice::Select(path) => Some(path),
            SdkChoice::Reset => None,
        };
        Some(Self::Change {
            request: SdkRequest::begin(dirs, cx),
            path,
            targets: owner.read(cx).server_targets(),
        })
    }

    async fn run(self, directories: &AppDirectories) -> anyhow::Result<SdkDetection> {
        match self {
            Self::Restore(project) => restore_sdk(directories, project.as_deref()).await,
            Self::Change {
                request,
                path: Some(path),
                targets,
            } => {
                let sdk = Dotnet::detect(Some(&path)).await?;
                request
                    .commit((directories, &targets), Some(&sdk.path))
                    .await?;
                Ok((Some(sdk.path.clone()), Ok(sdk)))
            }
            Self::Change {
                request,
                path: None,
                targets,
            } => {
                request.commit((directories, &targets), None).await?;
                Ok((None, Dotnet::detect(None).await))
            }
        }
    }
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

type DiscoveryResult = Result<(Option<PathBuf>, Option<anyhow::Result<SdkDetection>>), String>;

impl Detail {
    fn apply_discovery(&mut self, result: DiscoveryResult) {
        match result {
            Ok((detected, sdk)) => {
                self.detected = self.detected.take().or(detected);
                self.sdk = sdk.map(|result| match result {
                    Ok((path, sdk)) => {
                        self.selected_sdk = path;
                        sdk.map_err(|error| format!("{error:#}"))
                    }
                    Err(error) => Err(format!("{error:#}")),
                });
            }
            Err(error) => self.sdk = Some(Err(error)),
        }
    }
}

impl ServerEditor {
    pub(super) fn discover(&mut self, choice: SdkChoice, cx: &mut Context<'_, Self>) {
        let (Some(detail), Some(owner)) = (&mut self.detail, self.owner.upgrade()) else {
            return;
        };
        let (_, language) = detail.server;
        let dirs = owner.read(cx).runtime.directories();
        let sdk = SdkDiscovery::prepare((&owner, &dirs), (detail.server, choice), cx);
        let request = match &sdk {
            Some(SdkDiscovery::Change { request, .. }) => Some(request.clone()),
            Some(SdkDiscovery::Restore(_)) | None => None,
        };
        detail.sdk = None;
        let worker = owner.read(cx).runtime.spawn(async move {
            let detected = LaunchProfile::standard(language).verify().await.ok();
            let sdk = match sdk {
                Some(sdk) => Some(sdk.run(&dirs).await),
                None => None,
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
                    if request.as_ref().is_some_and(SdkRequest::superseded) {
                        editor.discover(SdkChoice::Restore, cx);
                        cx.notify();
                        return;
                    }
                    detail.apply_discovery(result);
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
    directories: &AppDirectories,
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
