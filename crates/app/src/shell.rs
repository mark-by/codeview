use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use codeview_canvas::{BlockPressed, CanvasView};
use codeview_commands::CommandRegistry;
use codeview_lsp::{Language, ServerState};
use codeview_persistence::{AppDirectories, WorkspaceSettings};
use codeview_search::{CodeMatch, PathId, SearchIndex};
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::commands::{AppCommand, registry};
use super::lsp_workspace::LspWorkspace;
use super::runtime::WorkspaceRuntime;
use super::symbols::SymbolController;

pub(super) const SHELL_KEY_CONTEXT: &str = "CodeViewShell";

actions!(
    codeview,
    [
        FocusSearch,
        OpenCommandPalette,
        OpenSettings,
        TogglePanels,
        ShowLocalFiles,
        ShowTreeMap,
        ShowFindInCode,
        ShowFindInFile
    ]
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NavigationSection {
    #[default]
    LocalFiles,
    TreeMap,
    FindInCode,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PanelSide {
    Left,
    Right,
}

/// Главное окно локального workspace и владелец прикладных подписок.
pub struct CodeView {
    pub(super) search: Entity<InputState>,
    pub(super) code_query: Entity<InputState>,
    pub(super) file_query: Entity<InputState>,
    pub(super) tree_query: Entity<InputState>,
    pub(super) files: super::file_tree::FileTree,
    pub(super) canvas: Entity<CanvasView>,
    pub(super) runtime: WorkspaceRuntime,
    pub(super) coordinator: Option<Arc<WorkspaceCoordinator>>,
    pub(super) snapshot: Option<Arc<RevisionSnapshot>>,
    pub(super) search_index: Option<Arc<SearchIndex>>,
    pub(super) prepared_revision:
        Option<(codeview_model::RootRevision, codeview_model::GraphRevision)>,
    pub(super) settings: Option<WorkspaceSettings>,
    pub(super) last_persisted: Option<WorkspaceSettings>,
    pub(super) servers: BTreeMap<Language, ServerState>,
    pub(super) lsp: Option<Arc<LspWorkspace>>,
    pub(super) source_graph: Arc<codeview_graph::StaticGraph>,
    pub(super) documents: BTreeMap<codeview_model::FileId, Arc<str>>,
    pub(super) symbols: SymbolController,
    pub(super) symbol_anchors: super::symbol_layer::Anchors,
    pub(super) symbol_error: Option<SharedString>,
    pub(super) error: Option<SharedString>,
    pub(super) opening: bool,
    pub(super) restore_view: bool,
    pub(super) path_results: Vec<PathId>,
    pub(super) code_results: Vec<CodeMatch>,
    pub(super) file_results: Vec<CodeMatch>,
    pub(super) search_message: Option<SharedString>,
    pub(super) commands: Option<CommandRegistry>,
    pub(super) command_receiver: std::sync::mpsc::Receiver<AppCommand>,
    pub(super) navigation: NavigationSection,
    pub(super) left_visible: bool,
    pub(super) right_visible: bool,
    hidden_panels: Option<(bool, bool)>,
    pub(super) focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    pub(super) _open_task: Option<Task<()>>,
    pub(super) _snapshot_task: Option<Task<()>>,
}

impl std::fmt::Debug for CodeView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodeView")
            .field("navigation", &self.navigation)
            .field("opening", &self.opening)
            .finish_non_exhaustive()
    }
}

impl CodeView {
    /// Создаёт приложение с изолированными каталогами и необязательным CLI-корнем.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        directories: AppDirectories,
        startup_root: Option<PathBuf>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Files and folders in workspace"));
        let code_query = cx.new(|cx| InputState::new(window, cx).placeholder("Find in code"));
        let tree_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name, *.rs, src/, a|b"));
        let file_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find in selected file"));
        let owner = cx.entity().downgrade();
        let canvas = cx.new(|cx| {
            CanvasView::new(window, cx).with_code_targets(move |file, row, cx| {
                super::symbol_overlay::graph_symbol_targets(&owner, file, row, cx)
            })
        });
        let (commands, command_receiver, command_error) = match registry() {
            Ok((commands, receiver)) => (Some(commands), receiver, None),
            Err(error) => {
                let (_, receiver) = std::sync::mpsc::channel();
                (None, receiver, Some(error.to_string().into()))
            }
        };
        let subscriptions = vec![
            cx.subscribe(&tree_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.filter_tree(cx);
                }
            }),
            cx.subscribe(&search, |view, _, event: &InputEvent, cx| match event {
                InputEvent::Change => view.refresh_search(cx),
                InputEvent::PressEnter { .. } => {
                    if let Some(path) = view.path_results.first().cloned() {
                        view.navigate_path(&path, cx);
                    }
                }
                _ => {}
            }),
            cx.subscribe(&code_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refresh_search(cx);
                }
            }),
            cx.subscribe(&file_query, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refresh_search(cx);
                }
            }),
            cx.subscribe(&canvas, |view, _, event: &BlockPressed, cx| {
                view.select_block(event, cx);
            }),
            cx.observe(&canvas, |view, _, cx| {
                view.synchronize_symbol_selection(cx);
                view.view_state_changed(cx);
            }),
        ];
        let mut view = Self {
            search,
            code_query,
            file_query,
            tree_query,
            files: super::file_tree::FileTree::default(),
            canvas,
            runtime: WorkspaceRuntime::new(directories),
            coordinator: None,
            snapshot: None,
            search_index: None,
            prepared_revision: None,
            settings: None,
            last_persisted: None,
            servers: BTreeMap::new(),
            lsp: None,
            source_graph: Arc::default(),
            documents: BTreeMap::new(),
            symbols: SymbolController::default(),
            symbol_anchors: super::symbol_layer::Anchors::default(),
            symbol_error: None,
            error: command_error,
            opening: false,
            restore_view: false,
            path_results: Vec::new(),
            code_results: Vec::new(),
            file_results: Vec::new(),
            search_message: None,
            commands,
            command_receiver,
            navigation: NavigationSection::LocalFiles,
            left_visible: true,
            right_visible: true,
            hidden_panels: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
            _open_task: None,
            _snapshot_task: None,
        };
        view.open_root(startup_root, cx);
        view
    }

    pub(super) fn set_navigation(
        &mut self,
        navigation: NavigationSection,
        cx: &mut Context<'_, Self>,
    ) {
        self.navigation = navigation;
        self.left_visible = true;
        self.hidden_panels = None;
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn toggle_panel(&mut self, side: PanelSide, cx: &mut Context<'_, Self>) {
        match side {
            PanelSide::Left => self.left_visible = !self.left_visible,
            PanelSide::Right => self.right_visible = !self.right_visible,
        }
        self.hidden_panels = None;
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn toggle_panels(&mut self, cx: &mut Context<'_, Self>) {
        if self.left_visible || self.right_visible {
            self.hidden_panels = Some((self.left_visible, self.right_visible));
            self.left_visible = false;
            self.right_visible = false;
        } else {
            let (left, right) = self.hidden_panels.take().unwrap_or((true, true));
            self.left_visible = left;
            self.right_visible = right;
        }
        self.view_state_changed(cx);
        cx.notify();
    }
}

/// Регистрирует общие клавиатурные команды приложения.
pub fn bind_keys(cx: &mut App) {
    super::palette::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-p", FocusSearch, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-k", OpenCommandPalette, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-,", OpenSettings, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-.", TogglePanels, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-shift-e", ShowLocalFiles, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-shift-t", ShowTreeMap, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-shift-f", ShowFindInCode, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-f", ShowFindInFile, Some(SHELL_KEY_CONTEXT)),
    ]);
}
