use std::path::PathBuf;

use codeview_lsp::{Language, ServerState};
use codeview_model::RootId;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, PathPromptOptions, Render, Subscription,
    WeakEntity, Window,
    component::input::{InputEvent, InputState},
    div,
};

use super::super::shell::CodeView;
use crate::app::{
    managed_server::Package,
    server_control::{ServerAction, ServerInfo},
};

mod detail;
mod discovery;
mod install;
mod list;
#[cfg(test)]
mod tests;

type Server = (Option<RootId>, Language);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Detected,
    Package(Package),
    Local,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Status,
    Choose,
    Retry(Package),
    Diagnostics,
    Log,
}

struct Detail {
    detected: Option<PathBuf>,
    selected_sdk: Option<PathBuf>,
    sdk: Option<Result<crate::app::managed_server::Dotnet, String>>,
    discovery: Option<gpui_kit::Task<()>>,
    server: Server,
    page: Page,
    choice: Choice,
    installation: bool,
    pending: Option<Attempt>,
}

#[derive(Clone, Copy)]
struct Attempt {
    generation: u64,
    choice: Choice,
}

pub(super) struct ServerEditor {
    owner: WeakEntity<CodeView>,
    project: Option<RootId>,
    detail: Option<Detail>,
    input: Entity<InputState>,
    selected_file: Option<PathBuf>,
    picker_error: bool,
    preferences_error: Option<String>,
    _owner_subscription: Option<Subscription>,
    _input_subscription: Subscription,
}

impl ServerEditor {
    pub(super) fn new(
        owner: WeakEntity<CodeView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let project = owner
            .upgrade()
            .and_then(|owner| owner.read(cx).server_root());
        let owner_subscription = owner.upgrade().map(|owner| {
            cx.observe(&owner, |editor, owner, cx| {
                editor.owner_changed(&owner, cx);
                cx.notify();
            })
        });
        if project.is_none() {
            discovery::load_global_preferences(&owner, cx);
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Command or file path"));
        let input_subscription = cx.subscribe_in(&input, window, |editor, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                editor.picker_error = false;
                cx.notify();
            }
        });
        Self {
            owner,
            project,
            detail: None,
            input,
            selected_file: None,
            picker_error: false,
            preferences_error: None,
            _owner_subscription: owner_subscription,
            _input_subscription: input_subscription,
        }
    }

    fn project(&self, owner: &CodeView) -> Option<RootId> {
        self.project
            .filter(|id| {
                owner
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.roots().iter().any(|root| root.id() == *id))
            })
            .or_else(|| owner.server_root())
    }

    fn owner_changed(&mut self, owner: &Entity<CodeView>, cx: &App) {
        let owner = owner.read(cx);
        let project = self.project(owner);
        let Some(detail) = &mut self.detail else {
            return;
        };
        if project != detail.server.0 {
            self.detail = None;
            return;
        }
        let Some(attempt) = detail.pending else {
            return;
        };
        let info = owner.server_info(detail.server.0, detail.server.1);
        if info.operation.busy || info.operation.generation == attempt.generation {
            return;
        }
        detail.pending = None;
        if info.operation.cancelled {
            detail.page = Page::Choose;
        } else if info.error.is_none() {
            detail.page = Page::Status;
        } else if let Choice::Package(package) = attempt.choice {
            detail.page = Page::Retry(package);
            detail.installation = false;
        }
    }

    fn open(&mut self, server: Server, (window, cx): (&mut Window, &mut Context<'_, Self>)) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let info = owner.read(cx).server_info(server.0, server.1);
        let current = detail::executable(&info).map(std::path::Path::to_owned);
        let detected = if info.configured {
            None
        } else {
            current.clone()
        };
        let choice = Choice::initial(server.1, detected.is_some());
        let page = if server.0.is_some()
            && (matches!(info.state, ServerState::NotInstalled)
                || (server.1 == Language::CSharp
                    && detected.is_some()
                    && matches!(info.state, ServerState::Ready { .. })))
        {
            Page::Choose
        } else {
            Page::Status
        };
        self.set_path(current, (window, cx));
        self.detail = Some(Detail {
            detected,
            selected_sdk: None,
            sdk: None,
            discovery: None,
            server,
            page,
            choice,
            installation: false,
            pending: None,
        });
        self.discover(discovery::SdkChoice::Restore, cx);
        cx.notify();
    }

    fn set_path(
        &mut self,
        path: Option<PathBuf>,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let value = path.as_deref().map(|path| path.to_string_lossy());
        self.input.update(cx, |input, cx| {
            input.set_value(value.as_deref().unwrap_or_default(), window, cx);
        });
        self.selected_file = path;
        self.picker_error = false;
    }

    fn browse(&self, sdk: bool, (window, cx): (&Window, &Context<'_, Self>)) {
        let server = self.detail.as_ref().map(|detail| detail.server);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            directories: false,
            files: true,
            multiple: false,
            prompt: Some(
                if sdk {
                    "Locate dotnet"
                } else {
                    "Choose a language server executable"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |editor, cx| {
            let result = paths
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if let Err(error) = editor.update_in(cx, |editor, window, cx| {
                if editor.detail.as_ref().map(|detail| detail.server) != server {
                    return;
                }
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            if sdk {
                                editor.discover(discovery::SdkChoice::Select(path), cx);
                            } else {
                                editor.set_path(Some(path), (window, cx));
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(_) => editor.picker_error = true,
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до выбора исполняемого файла");
            }
        })
        .detach();
    }

    fn verify(&mut self, cx: &mut Context<'_, Self>) {
        let value = self.input.read(cx).value();
        let path = self
            .selected_file
            .as_ref()
            .filter(|path| path.to_string_lossy() == value.as_ref())
            .cloned()
            .unwrap_or_else(|| PathBuf::from(value.trim()));
        if !path.as_os_str().is_empty() {
            self.dispatch(ServerAction::Verify(path), cx);
        }
    }

    fn dispatch(&mut self, action: ServerAction, cx: &mut Context<'_, Self>) {
        let (Some(detail), Some(owner)) = (&mut self.detail, self.owner.upgrade()) else {
            return;
        };
        let server = detail.server;
        let info = owner.read(cx).server_info(server.0, server.1);
        let choice = match &action {
            ServerAction::Verify(_) => Some(Choice::Local),
            ServerAction::Install(package) => Some(Choice::Package(*package)),
            _ => None,
        };
        if let Some(choice) = choice {
            detail.pending = Some(Attempt {
                generation: info.operation.generation,
                choice,
            });
        }
        owner.update(cx, |owner, cx| {
            owner.server_action((server, action), cx);
        });
        self.owner_changed(&owner, cx);
        cx.notify();
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<'_, Self>) {
        if let Some(detail) = &mut self.detail {
            if page == Page::Choose && detail.choice == Choice::Local {
                detail.choice = Choice::initial(detail.server.1, detail.detected.is_some());
            }
            detail.page = page;
        }
        cx.notify();
    }
}

impl Choice {
    fn initial(language: Language, detected: bool) -> Self {
        if detected {
            Self::Detected
        } else {
            Package::choices(language)
                .first()
                .copied()
                .map_or(Self::Local, Choice::Package)
        }
    }
}

impl Render for ServerEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let owner = owner.read(cx);
        self.detail.as_ref().map_or_else(
            || self.list(owner, cx),
            |detail| self.detail((detail, owner), cx),
        )
    }
}
