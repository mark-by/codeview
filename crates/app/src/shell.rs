use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use codeview_canvas::{BlockPressed, CanvasView};
use codeview_commands::CommandRegistry;
use codeview_lsp::{Language, ServerState};
use codeview_persistence::{AppDirectories, AppPreferences, WorkspaceSettings};
use codeview_search::{CodeMatch, SearchIndex};
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, SharedString, Subscription, Task, Window,
    actions,
};
use tokio::sync::{oneshot, watch};

use super::commands::{AppCommand, registry};
use super::lsp_workspace::LspWorkspace;
use super::runtime::WorkspaceRuntime;
use super::symbols::SymbolController;

pub(super) const SHELL_KEY_CONTEXT: &str = "CodeViewShell";

actions!(
    codeview,
    [
        #[derive(Eq)]
        FocusSearch,
        #[derive(Eq)]
        OpenCommandPalette,
        #[derive(Eq)]
        OpenSettings,
        #[derive(Eq)]
        TogglePanels,
        #[derive(Eq)]
        ShowLocalFiles,
        #[derive(Eq)]
        ShowWorkspace,
        #[derive(Eq)]
        ShowSavedViews,
        #[derive(Eq)]
        ShowLenses,
        #[derive(Eq)]
        ShowChanges,
        #[derive(Eq)]
        ShowHistory,
        #[derive(Eq)]
        ShowNotes,
        #[derive(Eq)]
        ShowSymbols,
        #[derive(Eq)]
        ShowFindInCode,
        #[derive(Eq)]
        ShowFindInFile
    ]
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NavigationSection {
    #[default]
    LocalFiles,
    Workspace,
    SavedViews,
    Lenses,
    Changes,
    History,
    FindInCode,
    Symbols,
}

#[derive(Default)]
pub(super) struct WorkspaceLoad {
    pub(super) opening: bool,
    pub(super) restore_view: bool,
    preferences_pending: Option<watch::Receiver<()>>,
}

impl WorkspaceLoad {
    pub(super) fn wait_for_preferences(&self) -> impl Future<Output = bool> + use<> {
        let pending = self.preferences_pending.clone();
        async move {
            match pending {
                Some(mut pending) => pending.changed().await.is_ok(),
                None => true,
            }
        }
    }
}

/// Главное окно локального workspace и владелец прикладных подписок.
pub struct CodeView {
    pub(super) search: Entity<InputState>,
    pub(super) code_query: Entity<InputState>,
    pub(super) code_mask: Entity<InputState>,
    pub(super) file_query: Entity<InputState>,
    pub(super) tree_query: Entity<InputState>,
    pub(super) files: super::file_tree::FileTree,
    pub(super) outline: Option<Entity<crate::app::file_outline::FileOutlineView>>,
    pub(super) canvas: Entity<CanvasView>,
    pub(super) canvas_menu: Option<crate::app::context_menu::CanvasMenu>,
    pub(super) runtime: WorkspaceRuntime,
    pub(crate) preferences: AppPreferences,
    pub(crate) preferences_ready: bool,
    pub(super) updates: crate::app::updates::Updates,
    pub(super) shortcuts: crate::app::shortcuts::Shortcuts,
    pub(super) coordinator: Option<Arc<WorkspaceCoordinator>>,
    pub(super) roots: crate::app::roots::RootSessions,
    pub(super) recent_projects: Vec<crate::app::welcome::RecentProject>,
    pub(crate) server_selection: Option<codeview_model::RootId>,
    pub(crate) active_view: Option<codeview_persistence::SavedViewId>,
    pub(super) snapshot: Option<Arc<RevisionSnapshot>>,
    pub(super) search_index: Option<Arc<SearchIndex>>,
    pub(super) prepared_revision:
        Option<(codeview_model::RootRevision, codeview_model::GraphRevision)>,
    pub(super) settings: Option<WorkspaceSettings>,
    pub(super) last_persisted: Option<WorkspaceSettings>,
    pub(super) servers: BTreeMap<Language, ServerState>,
    pub(super) lsp: Option<Arc<LspWorkspace>>,
    pub(super) source_graph: Arc<codeview_graph::StaticGraph>,
    pub(super) lenses: crate::app::lenses::Lenses,
    pub(super) changes: crate::app::changes::Changes,
    pub(super) history: crate::app::history::History,
    pub(super) documents: BTreeMap<codeview_model::FileId, Arc<str>>,
    pub(super) symbols: SymbolController,
    pub(super) symbol_anchors: super::symbol_layer::Anchors,
    pub(super) symbol_error: Option<SharedString>,
    pub(super) error: Option<SharedString>,
    pub(super) workspace_load: WorkspaceLoad,
    pub(super) quick: crate::app::searching::quick::QuickOpen,
    pub(super) code_search: crate::app::searching::code::CodeSearch,
    pub(super) searched_file: Option<codeview_model::FileId>,
    pub(super) file_results: Vec<CodeMatch>,
    pub(super) search_message: Option<SharedString>,
    pub(super) commands: Option<CommandRegistry>,
    pub(super) mcp: crate::app::mcp::Mcp,
    pub(super) notes: crate::app::notes::Notes,
    pub(super) command_receiver: std::sync::mpsc::Receiver<AppCommand>,
    pub(super) navigation: NavigationSection,
    pub(super) left_visible: bool,
    pub(super) focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    pub(super) open_task: Option<Task<()>>,
    pub(super) snapshot_task: Option<Task<()>>,
}

impl std::fmt::Debug for CodeView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodeView")
            .field("navigation", &self.navigation)
            .field("opening", &self.workspace_load.opening)
            .finish_non_exhaustive()
    }
}

impl CodeView {
    /// Создаёт приложение с изолированными каталогами и необязательным CLI-корнем.
    pub fn new(
        (window, cx): (&mut Window, &mut Context<'_, Self>),
        directories: AppDirectories,
        startup_root: Option<PathBuf>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Go to file…"));
        let code_query = cx.new(|cx| InputState::new(window, cx).placeholder("Find in code"));
        let code_mask = cx.new(|cx| InputState::new(window, cx).placeholder("File mask: *.rs"));
        let tree_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name, *.rs, src/, a|b"));
        let file_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find in selected file"));
        let owner = cx.entity().downgrade();
        let tools = owner.clone();
        let canvas = cx.new(|cx| {
            CanvasView::new(window, cx)
                .with_workspace_file_fit(window)
                .with_settings_controls(move |canvas, cx| {
                    Self::toolbar_settings(&tools, canvas, cx)
                })
                .with_code_targets(super::symbol_overlay::graph_symbol_targets(owner))
        });
        let (commands, command_receiver, command_error) = match registry() {
            Ok((commands, receiver)) => (Some(commands), receiver, None),
            Err(error) => {
                let (_, receiver) = std::sync::mpsc::channel();
                (None, receiver, Some(error.to_string().into()))
            }
        };
        let subscriptions = Self::subscriptions(
            (
                &canvas,
                [&tree_query, &search, &code_query, &code_mask, &file_query],
            ),
            window,
            cx,
        );
        let mut view = Self {
            search,
            code_query,
            code_mask,
            file_query,
            tree_query,
            files: super::file_tree::FileTree::default(),
            outline: None,
            canvas,
            canvas_menu: None,
            runtime: WorkspaceRuntime::new(directories),
            preferences: AppPreferences::default(),
            preferences_ready: false,
            updates: crate::app::updates::Updates::default(),
            shortcuts: crate::app::shortcuts::Shortcuts::default(),
            coordinator: None,
            roots: crate::app::roots::RootSessions::default(),
            recent_projects: Vec::new(),
            server_selection: None,
            active_view: None,
            snapshot: None,
            search_index: None,
            prepared_revision: None,
            settings: None,
            last_persisted: None,
            servers: BTreeMap::new(),
            lsp: None,
            source_graph: Arc::default(),
            lenses: crate::app::lenses::Lenses::default(),
            changes: crate::app::changes::Changes::default(),
            history: crate::app::history::History::default(),
            documents: BTreeMap::new(),
            symbols: SymbolController::default(),
            symbol_anchors: super::symbol_layer::Anchors::default(),
            symbol_error: None,
            error: command_error,
            workspace_load: WorkspaceLoad::default(),
            quick: crate::app::searching::quick::QuickOpen::default(),
            code_search: crate::app::searching::code::CodeSearch::default(),
            searched_file: None,
            file_results: Vec::new(),
            search_message: None,
            commands,
            mcp: crate::app::mcp::Mcp::default(),
            notes: crate::app::notes::Notes::default(),
            command_receiver,
            navigation: NavigationSection::LocalFiles,
            left_visible: true,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
            open_task: None,
            snapshot_task: None,
        };
        view.apply_shortcuts(window, cx);
        view.focus_handle.focus(window, cx);
        view.start_workspace(startup_root, (window, cx));
        view.refresh_recent(cx);
        view
    }

    fn start_workspace(
        &mut self,
        startup_root: Option<PathBuf>,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let error = match self.runtime.load_preferences() {
            Ok(loaded) => {
                let (applied, pending) = watch::channel(());
                self.workspace_load.preferences_pending = Some(pending);
                Self::restore_preferences((loaded, applied), window, cx);
                None
            }
            Err(error) => {
                self.apply_appearance(window, cx);
                Some(error.into())
            }
        };
        self.open_root(startup_root, cx);
        if let Some(error) = error {
            self.error = Some(error);
        }
    }

    fn subscriptions(
        (canvas, [tree_query, search, code_query, code_mask, file_query]): (
            &Entity<CanvasView>,
            [&Entity<InputState>; 5],
        ),
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Vec<Subscription> {
        vec![
            cx.subscribe_in(canvas, window, |view, _, event, window, cx| {
                view.open_canvas_menu(event, (window, cx));
            }),
            cx.subscribe(tree_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.filter_tree(cx);
                }
            }),
            cx.subscribe_in(
                search,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Focus => view.open_paths(window, cx),
                    InputEvent::Blur => view.close_quick(cx),
                    InputEvent::Change => view.refresh_quick(cx),
                    InputEvent::PressEnter { .. } => {
                        view.accept_quick(window, cx);
                    }
                },
            ),
            cx.subscribe(code_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refresh_code(cx);
                }
            }),
            cx.subscribe(code_mask, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refresh_code(cx);
                }
            }),
            cx.subscribe(file_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refresh_file(cx);
                }
            }),
            cx.subscribe(canvas, |view, _, event: &BlockPressed, cx| {
                view.select_block(event, cx);
            }),
            CanvasView::subscribe_base_navigation_failure(
                canvas,
                |view, location, cx| {
                    let path = location.file().path().as_str();
                    view.fail_symbol(
                        format!("Строка базовой версии недоступна на холсте: {path}"),
                        cx,
                    );
                },
                cx,
            ),
            cx.observe(canvas, |view, _, cx| {
                view.sync_tree_focus(cx);
                view.sync_lens(cx);
                view.synchronize_symbol_selection(cx);
                if !view.file_query.read(cx).value().is_empty()
                    && view.searched_file != view.selected_file(cx)
                {
                    view.refresh_file(cx);
                }
                view.view_state_changed(cx);
            }),
        ]
    }
    fn restore_preferences(
        (loaded, applied): (
            oneshot::Receiver<anyhow::Result<AppPreferences>>,
            watch::Sender<()>,
        ),
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        cx.spawn_in(window, async move |view, cx| {
            let loaded = loaded
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if let Err(error) = view.update_in(cx, |view, window, cx| {
                let error = match loaded {
                    Ok(preferences) => {
                        view.preferences_ready = true;
                        view.preferences = preferences;
                        view.apply_mcp_preference(cx);
                        view.check_updates_at_startup(cx);
                        view.apply_shortcuts(window, cx);
                        None
                    }
                    Err(error) => Some(error.to_string().into()),
                };
                view.apply_appearance(window, cx);
                if let Err(error) = applied.send(()) {
                    tracing::debug!(%error, "Открытие проекта больше не ждёт настройки");
                }
                view.workspace_load.preferences_pending = None;
                if let Some(error) = error {
                    view.error = Some(error);
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до загрузки настроек");
            }
        })
        .detach();
    }

    pub(super) fn apply_appearance(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        super::theme::apply(&self.preferences.appearance, window, cx);
        self.apply_maximum_code_zoom(cx);
    }

    pub(super) fn apply_maximum_code_zoom(&self, cx: &mut Context<'_, Self>) {
        let maximum = self.preferences.appearance.maximum_code_zoom.factor();
        self.canvas.update(cx, |canvas, cx| {
            canvas.set_maximum_code_zoom(maximum, cx);
        });
    }

    pub(crate) fn save_preferences(&mut self, cx: &mut Context<'_, Self>) {
        if let Err(error) = self.runtime.persist_preferences(self.preferences.clone()) {
            self.error = Some(error.into());
        }
        cx.notify();
    }

    pub(super) fn set_navigation(
        &mut self,
        navigation: NavigationSection,
        cx: &mut Context<'_, Self>,
    ) {
        self.navigation = navigation;
        self.outline = None;
        self.left_visible = true;
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn toggle_panels(&mut self, cx: &mut Context<'_, Self>) {
        self.left_visible = !self.left_visible;
        self.view_state_changed(cx);
        cx.notify();
    }
}

/// Регистрирует общие клавиатурные команды приложения.
pub fn bind_keys(cx: &mut App) {
    super::palette::bind_keys(cx);
    super::symbol_panel::modal::bind_keys(cx);
}
