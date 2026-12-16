use std::sync::mpsc::{Receiver, Sender};

use codeview_canvas::CanvasCommand;
use codeview_commands::{
    Capability, CommandDescriptor, CommandExecutionError, CommandId, CommandOrigin,
    CommandRegistry, DispatchContext, EnabledPolicy, HumanOrigin, WorkspaceContext,
};
use gpui_kit::{App, Context, Focusable as _, Window};

use super::shell::{CodeView, NavigationSection};

mod contextual;
mod handlers;
mod symbols;

pub(crate) use codeview_canvas::CanvasContextTarget as ContextTarget;
use contextual::CONTEXT_COMMANDS;
pub(crate) use contextual::{ContextAction, ContextCommand};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppCommand {
    OpenFolder,
    AddFolder,
    OpenWorkspace,
    SaveWorkspace,
    ShowWorkspace,
    ShowSavedViews,
    ShowLenses,
    ShowChanges,
    ShowHistory,
    ShowNotes,
    CompareRevisions,
    NextDiffMode,
    PreviousDiffMode,
    ToggleContext,
    Rescan,
    Cancel,
    FocusSearch,
    CommandPalette,
    Canvas(CanvasCommand),
    FocusSelection,
    TogglePanels,
    Settings,
    ShowLocalFiles,
    ShowSymbols,
    ShowFindInCode,
    ShowFindInFile,
    GraphMode,
    ToggleGitignore,
    Context(ContextCommand),
}

impl AppCommand {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::OpenFolder => "workspace.open_folder",
            Self::AddFolder => "workspace.add_folder",
            Self::OpenWorkspace => "workspace.open",
            Self::SaveWorkspace => "workspace.save",
            Self::ShowWorkspace => "panel.workspace",
            Self::ShowSavedViews => "panel.saved_views",
            Self::ShowLenses => "panel.lenses",
            Self::ShowChanges => "panel.changes",
            Self::ShowHistory => "panel.history",
            Self::ShowNotes => "panel.notes",
            Self::CompareRevisions => "git.compare",
            Self::NextDiffMode => "git.next_diff_mode",
            Self::PreviousDiffMode => "git.previous_diff_mode",
            Self::ToggleContext => "git.toggle_context",
            Self::Rescan => "workspace.rescan",
            Self::Cancel => "workspace.cancel",
            Self::FocusSearch => "search.paths",
            Self::CommandPalette => "workspace.command_palette",
            Self::Canvas(command) => match command {
                CanvasCommand::MaximumZoom => "canvas.zoom_maximum",
                CanvasCommand::ZoomIn => "canvas.zoom_in",
                CanvasCommand::ZoomOut => "canvas.zoom_out",
                CanvasCommand::Fit => "canvas.fit",
                CanvasCommand::Select => "canvas.tool_select",
                CanvasCommand::Move => "canvas.tool_move",
                CanvasCommand::Clear => "canvas.clear_selection",
            },
            Self::FocusSelection => "canvas.focus_selection",
            Self::TogglePanels => "workspace.toggle_panels",
            Self::Settings => "workspace.settings",
            Self::ShowLocalFiles => "panels.local_files",
            Self::ShowSymbols => "panels.symbols",
            Self::ShowFindInCode => "search.code",
            Self::ShowFindInFile => "search.file",
            Self::GraphMode => "canvas.graph",
            Self::ToggleGitignore => "workspace.toggle_gitignore",
            Self::Context(command) => command.id,
        }
    }

    fn descriptor(self) -> anyhow::Result<CommandDescriptor> {
        let (title, capability) = match self {
            Self::Context(command) => return command.descriptor(),
            Self::OpenFolder => ("Open folder…", Capability::MutateWorkspace),
            Self::OpenWorkspace => ("Open workspace…", Capability::MutateWorkspace),
            Self::SaveWorkspace => ("Save workspace…", Capability::MutateWorkspace),
            Self::AddFolder => ("Add folder…", Capability::MutateWorkspace),
            Self::ShowWorkspace => ("Workspace", Capability::MutateView),
            Self::ShowSavedViews => ("Saved views", Capability::MutateView),
            Self::ShowLenses => ("Lenses", Capability::MutateView),
            Self::ShowChanges => ("Changes", Capability::MutateView),
            Self::ShowHistory => ("History", Capability::MutateView),
            Self::ShowNotes => ("Notes", Capability::MutateView),
            Self::CompareRevisions => ("Compare revisions…", Capability::MutateView),
            Self::NextDiffMode => ("Next diff mode", Capability::MutateView),
            Self::PreviousDiffMode => ("Previous diff mode", Capability::MutateView),
            Self::ToggleContext => ("Collapse or expand unchanged lines", Capability::MutateView),
            Self::Rescan => ("Rescan", Capability::MutateWorkspace),
            Self::Cancel => ("Cancel scan", Capability::MutateWorkspace),
            Self::FocusSearch => ("Go to file…", Capability::ReadWorkspace),
            Self::CommandPalette => ("Command palette", Capability::MutateView),
            Self::FocusSelection => ("Focus selection", Capability::MutateView),
            Self::Canvas(command) => (
                match command {
                    CanvasCommand::MaximumZoom => "Zoom to maximum",
                    CanvasCommand::ZoomIn => "Zoom in",
                    CanvasCommand::ZoomOut => "Zoom out",
                    CanvasCommand::Select => "Select tool",
                    CanvasCommand::Move => "Move tool",
                    CanvasCommand::Clear => "Clear canvas selection",
                    CanvasCommand::Fit => "Fit project",
                },
                Capability::MutateView,
            ),
            Self::TogglePanels => ("Toggle panels", Capability::MutateView),
            Self::Settings => ("Settings…", Capability::MutateView),
            Self::ShowLocalFiles => ("Files", Capability::MutateView),
            Self::ShowSymbols => ("Symbols", Capability::MutateView),
            Self::ShowFindInCode => ("Find in code", Capability::ReadWorkspace),
            Self::ShowFindInFile => ("Find in file", Capability::ReadWorkspace),
            Self::GraphMode => ("Show code graph", Capability::MutateView),
            Self::ToggleGitignore => (
                "Toggle skipping .gitignore paths as code",
                Capability::MutateWorkspace,
            ),
        };
        let descriptor = CommandDescriptor::new(CommandId::new(self.id())?, title, capability);
        Ok(match self {
            Self::Rescan
            | Self::ShowChanges
            | Self::ShowHistory
            | Self::ShowNotes
            | Self::CompareRevisions
            | Self::NextDiffMode
            | Self::PreviousDiffMode
            | Self::ToggleContext
            | Self::SaveWorkspace
            | Self::Cancel
            | Self::ToggleGitignore
            | Self::Canvas(_)
            | Self::FocusSelection => {
                descriptor.with_enabled_policy(EnabledPolicy::dynamic(|context| {
                    context.workspace().is_some()
                }))
            }
            _ => descriptor,
        })
    }

    pub(super) const fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::FocusSearch => Some("cmd-p"),
            Self::CommandPalette => Some("cmd-k"),
            Self::TogglePanels => Some("cmd-."),
            Self::Settings => Some("cmd-,"),
            Self::ShowLocalFiles => Some("cmd-shift-e"),
            Self::ShowFindInCode => Some("cmd-shift-f"),
            Self::ShowFindInFile => Some("cmd-f"),
            Self::NextDiffMode => Some("d"),
            Self::PreviousDiffMode => Some("shift-d"),
            Self::ToggleContext => Some("c"),
            Self::Canvas(command) => Some(command.default_key()),
            Self::Context(ContextCommand {
                operation: contextual::Operation::Fit,
                ..
            }) => Some(CanvasCommand::Fit.default_key()),
            _ => None,
        }
    }
}

pub(super) fn app_commands() -> impl Iterator<Item = AppCommand> {
    [
        AppCommand::OpenFolder,
        AppCommand::AddFolder,
        AppCommand::OpenWorkspace,
        AppCommand::SaveWorkspace,
        AppCommand::ShowWorkspace,
        AppCommand::ShowSavedViews,
        AppCommand::ShowLenses,
        AppCommand::ShowChanges,
        AppCommand::ShowHistory,
        AppCommand::ShowNotes,
        AppCommand::CompareRevisions,
        AppCommand::NextDiffMode,
        AppCommand::PreviousDiffMode,
        AppCommand::ToggleContext,
        AppCommand::Rescan,
        AppCommand::Cancel,
        AppCommand::FocusSearch,
        AppCommand::CommandPalette,
        AppCommand::FocusSelection,
        AppCommand::TogglePanels,
        AppCommand::Settings,
        AppCommand::ShowLocalFiles,
        AppCommand::ShowSymbols,
        AppCommand::ShowFindInCode,
        AppCommand::ShowFindInFile,
        AppCommand::GraphMode,
        AppCommand::ToggleGitignore,
    ]
    .into_iter()
    // Fit уже зарегистрирован в контекстном меню фона.
    .chain(CanvasCommand::ALL.into_iter().filter(|command| *command != CanvasCommand::Fit).map(AppCommand::Canvas))
    .chain(CONTEXT_COMMANDS.iter().copied().map(AppCommand::Context))
}

pub(crate) fn registry() -> anyhow::Result<(CommandRegistry, Receiver<AppCommand>)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut registry = CommandRegistry::default();
    for command in app_commands() {
        register(&mut registry, &sender, command)?;
    }
    crate::mcp::register(&mut registry)?;
    Ok((registry, receiver))
}

fn register(
    registry: &mut CommandRegistry,
    sender: &Sender<AppCommand>,
    command: AppCommand,
) -> anyhow::Result<()> {
    let mut descriptor = command.descriptor()?;
    if let Some(shortcut) = command.shortcut() {
        descriptor = descriptor.with_shortcut(&crate::shortcuts::label(shortcut));
    }
    let id = descriptor.id().clone();
    let sender = sender.clone();
    registry.register(descriptor, move |_| {
        sender
            .send(command)
            .map_err(|_| CommandExecutionError::OwnerUnavailable)
    })?;
    registry.allowlist_mut().allow_human(id);
    Ok(())
}

impl CodeView {
    pub(super) fn dispatch(
        &mut self,
        command: AppCommand,
        origin: HumanOrigin,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let id = match CommandId::new(command.id()) {
            Ok(id) => id,
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        self.dispatch_id(&id, origin, window, cx);
    }

    pub(super) fn command_context(&self, origin: HumanOrigin) -> DispatchContext {
        let mut context = DispatchContext::new(CommandOrigin::Human(origin));
        if let Some(snapshot) = &self.snapshot {
            context = context.with_workspace(WorkspaceContext::new(
                snapshot.root().id(),
                snapshot.root_revision(),
            ));
        }
        context
    }

    pub(super) fn command_enabled(
        &self,
        id: &CommandId,
        context: &DispatchContext,
        cx: &App,
    ) -> bool {
        self.command_disabled_reason(id, (context, cx)).is_none()
    }

    pub(crate) fn command_disabled_reason(
        &self,
        id: &CommandId,
        (context, cx): (&DispatchContext, &App),
    ) -> Option<&'static str> {
        if !matches!(context.origin(), CommandOrigin::Human(_)) {
            return Some("Human command only");
        }
        if let Some(command) = ContextCommand::lookup(id) {
            return self.palette_action(command, cx).err();
        }
        if [AppCommand::ShowHistory, AppCommand::CompareRevisions]
            .iter()
            .any(|command| command.id() == id.as_str())
            && self.changes.data.repositories.is_empty()
        {
            return Some("Open a Git repository");
        }
        if [
            AppCommand::NextDiffMode,
            AppCommand::PreviousDiffMode,
            AppCommand::ToggleContext,
        ]
        .iter()
        .any(|command| command.id() == id.as_str())
            && !self.canvas.read(cx).diff_visible()
        {
            return Some("Enable Diff first");
        }
        if id.as_str() == AppCommand::FocusSelection.id() {
            let selection = self.canvas.read(cx).state().selection();
            if selection.selected_files().next().is_none()
                && selection.selected_folders().next().is_none()
            {
                return Some("Select a file or folder");
            }
        }
        if id.as_str() == AppCommand::Cancel.id()
            && self
                .snapshot
                .as_ref()
                .is_none_or(|snapshot| snapshot.status().is_terminal())
        {
            return Some("No scan in progress");
        }
        if id.as_str() == AppCommand::ShowFindInFile.id() && self.selected_file(cx).is_none() {
            return Some("Select a file");
        }
        self.registry_reason(id, context)
    }

    fn registry_reason(&self, id: &CommandId, context: &DispatchContext) -> Option<&'static str> {
        let Some(registry) = &self.commands else {
            return Some("Command registry unavailable");
        };
        match registry.is_enabled(id, context) {
            Ok(true) => None,
            Ok(false) => Some("Open a folder"),
            Err(_) => Some("Command unavailable"),
        }
    }

    pub(super) fn dispatch_id(
        &mut self,
        id: &CommandId,
        origin: HumanOrigin,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(command) = ContextCommand::lookup(id) {
            match self.palette_action(command, cx) {
                Ok(action) => action.dispatch_from(self, (origin, window, cx)),
                Err(reason) => {
                    self.error = Some(reason.into());
                    cx.notify();
                }
            }
            return;
        }
        let context = self.command_context(origin);
        self.route((id, context, None), (window, cx));
    }

    fn route(
        &mut self,
        (id, context, target): (&CommandId, DispatchContext, Option<&ContextTarget>),
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let result = self
            .commands
            .as_ref()
            .ok_or_else(|| "Command registry is unavailable".to_owned())
            .and_then(|commands| {
                commands
                    .dispatch(id, &context)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = result {
            self.error = Some(error.into());
        } else if let Ok(command) = self.command_receiver.try_recv() {
            self.execute(command, (context.origin(), target, window, cx));
        }
        cx.notify();
    }

    fn execute(
        &mut self,
        command: AppCommand,
        (origin, target, window, cx): (
            CommandOrigin,
            Option<&ContextTarget>,
            &mut Window,
            &mut Context<'_, Self>,
        ),
    ) {
        match command {
            AppCommand::Context(command) => self.execute_context(command, (target, window, cx)),
            AppCommand::OpenFolder => self.pick_root(window, cx),
            AppCommand::AddFolder => self.choose_workspace_path(true, cx),
            AppCommand::OpenWorkspace => self.choose_workspace_path(false, cx),
            AppCommand::SaveWorkspace => self.choose_save_path(cx),
            AppCommand::ShowWorkspace => self.set_navigation(NavigationSection::Workspace, cx),
            AppCommand::ShowSavedViews => self.set_navigation(NavigationSection::SavedViews, cx),
            AppCommand::ShowLenses => self.set_navigation(NavigationSection::Lenses, cx),
            AppCommand::ShowChanges => self.set_navigation(NavigationSection::Changes, cx),
            AppCommand::ShowHistory => self.show_history(cx),
            AppCommand::ShowNotes => self.toggle_notes(cx),
            AppCommand::CompareRevisions => self.open_comparison(window, cx),
            AppCommand::NextDiffMode => self.cycle_diff(false, cx),
            AppCommand::PreviousDiffMode => self.cycle_diff(true, cx),
            AppCommand::ToggleContext => {
                let collapse = !self.canvas.read(cx).diff_options().collapse;
                self.change_action(crate::changes::ChangeAction::Collapse(collapse), cx);
            }
            AppCommand::Rescan => {
                self.error = None;
                self.rescan(cx);
            }
            AppCommand::Cancel => self.cancel(cx),
            AppCommand::CommandPalette => self.open_command_palette(window, cx),
            AppCommand::FocusSelection => self
                .canvas
                .update(cx, codeview_canvas::CanvasView::focus_selection),
            AppCommand::Canvas(CanvasCommand::Clear)
                if self.dismiss_note_excerpt(cx)
                    || self.dismiss_note_links(cx)
                    || self.leave_note_focus(cx) => {}
            AppCommand::Canvas(CanvasCommand::Clear)
                if origin == CommandOrigin::Human(HumanOrigin::Shortcut)
                    && (self.history.previewing() || self.history.live_branch.is_some()) =>
            {
                self.history_action(crate::history::HistoryAction::Exit, cx);
            }
            AppCommand::Canvas(command) => self.canvas.update(cx, |canvas, cx| {
                if command == CanvasCommand::MaximumZoom
                    && origin == CommandOrigin::Human(HumanOrigin::Palette)
                {
                    canvas.zoom_to_center(cx);
                } else {
                    canvas.run_command(command, cx);
                }
            }),
            AppCommand::FocusSearch => {
                self.open_paths(window, cx);
            }
            AppCommand::TogglePanels => self.toggle_panels(cx),
            AppCommand::Settings => self.open_settings(window, cx),
            AppCommand::ShowLocalFiles => self.set_navigation(NavigationSection::LocalFiles, cx),
            AppCommand::ShowSymbols => self.set_navigation(NavigationSection::Symbols, cx),
            AppCommand::ShowFindInCode | AppCommand::ShowFindInFile => {
                self.set_navigation(NavigationSection::FindInCode, cx);
                let input = if command == AppCommand::ShowFindInCode {
                    self.code_query.clone()
                } else {
                    self.file_query.clone()
                };
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            AppCommand::GraphMode => self.set_mode(codeview_canvas::CanvasMode::Graph, cx),
            AppCommand::ToggleGitignore => self.toggle_gitignore(cx),
        }
    }

    fn toggle_gitignore(&mut self, cx: &mut Context<'_, Self>) {
        let Some(settings) = &self.settings else {
            return;
        };
        let id = settings.root().id();
        let mut rules = crate::indexing::Rules::from_settings(settings, id);
        rules.respect_gitignore = !rules.respect_gitignore;
        if let Err(error) = self.apply_indexing((id, rules), cx) {
            self.error = Some(error.into());
        }
        cx.notify();
    }

    pub(super) fn action(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.dispatch(command, HumanOrigin::Shortcut, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_lists_saved_views() {
        let (registry, receiver) = registry().unwrap();
        let origin = CommandOrigin::Human(HumanOrigin::Palette);
        let saved_views = registry
            .descriptors_for(origin)
            .find(|command| command.title() == "Saved views")
            .expect("В палитре есть Saved Views");

        registry
            .dispatch(saved_views.id(), &DispatchContext::new(origin))
            .unwrap();

        assert_eq!(receiver.try_recv().unwrap().id(), "panel.saved_views");
    }

    #[test]
    fn palette_opens_via_the_shortcut_registry_without_a_workspace() {
        // Arrange: приложение запущено без проекта.
        let (registry, receiver) = registry().unwrap();
        let origin = CommandOrigin::Human(HumanOrigin::Shortcut);
        let palette = registry
            .descriptors_for(origin)
            .find(|command| command.shortcut() == Some("Cmd+K"))
            .expect("Реестр должен предоставлять команду палитры");

        // Act: запускаем команду через ту же проверку прав, что и другие сочетания.
        registry
            .dispatch(palette.id(), &DispatchContext::new(origin))
            .unwrap();

        // Assert: владелец получает именно открытие палитры.
        assert_eq!(
            receiver.try_recv().unwrap().id(),
            "workspace.command_palette"
        );
    }

    #[test]
    fn palette_cannot_dispatch_callers_without_a_symbol() {
        // Arrange: палитра открыта без выбранного символа.
        let (registry, receiver) = registry().unwrap();
        let context = DispatchContext::new(CommandOrigin::Human(HumanOrigin::Palette));
        let callers = CommandId::new("symbol.callers").unwrap();

        // Act: пробуем выполнить команду, минуя кнопку.
        let result = registry.dispatch(&callers, &context);

        // Assert: реестр знает команду, но не передаёт её владельцу.
        assert!(matches!(
            result,
            Err(codeview_commands::DispatchError::Disabled { .. })
        ));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn mcp_cannot_open_an_editor() {
        // Arrange: редактор запускает только человек.
        let (registry, receiver) = registry().unwrap();
        let editor = CommandId::new("file.open_in_editor").unwrap();

        // Act: вызываем ту же команду от MCP.
        let result = registry.dispatch(&editor, &DispatchContext::new(CommandOrigin::Mcp));

        // Assert: авторизация предшествует проверке цели.
        assert!(matches!(
            result,
            Err(codeview_commands::DispatchError::OriginDenied { .. })
        ));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn palette_offers_graph_return_without_legacy_map_entry_points() {
        let (registry, receiver) = registry().unwrap();
        let origin = CommandOrigin::Human(HumanOrigin::Palette);
        assert!(registry.descriptors_for(origin).all(|item| {
            !matches!(item.id().as_str(), "panels.tree_map" | "canvas.tree_map")
                && item.shortcut() != Some("Cmd+Shift+T")
        }));
        let graph = CommandId::new("canvas.graph").unwrap();
        registry
            .dispatch(&graph, &DispatchContext::new(origin))
            .unwrap();
        assert_eq!(receiver.try_recv().unwrap(), AppCommand::GraphMode);
    }

    #[test]
    fn settings_can_be_dispatched_from_palette_without_a_workspace() {
        let (registry, receiver) = registry().unwrap();
        let origin = CommandOrigin::Human(HumanOrigin::Palette);
        let settings = registry
            .descriptors_for(origin)
            .find(|command| command.id().as_str() == "workspace.settings")
            .expect("Settings is listed in the palette");
        assert_eq!(settings.shortcut(), Some("Cmd+,"));
        registry
            .dispatch(settings.id(), &DispatchContext::new(origin))
            .unwrap();
        assert_eq!(receiver.try_recv().unwrap().id(), "workspace.settings");
    }

    #[test]
    fn palette_dispatches_registered_commands_but_cannot_rescan_without_a_workspace() {
        let (registry, receiver) = registry().expect("registered app commands");
        let origin = CommandOrigin::Human(HumanOrigin::Palette);
        let context = DispatchContext::new(origin);
        let descriptors = registry.descriptors_for(origin).collect::<Vec<_>>();
        let rescan = descriptors
            .iter()
            .find(|item| item.title() == "Rescan")
            .unwrap();
        assert!(!registry.is_enabled(rescan.id(), &context).unwrap());
        assert!(registry.dispatch(rescan.id(), &context).is_err());
        assert!(receiver.try_recv().is_err());

        let toggle = descriptors
            .iter()
            .find(|item| item.title() == "Toggle panels")
            .unwrap();
        registry
            .dispatch(toggle.id(), &context)
            .expect("palette can toggle panels");
        assert_eq!(receiver.try_recv().unwrap(), AppCommand::TogglePanels);
    }
}
