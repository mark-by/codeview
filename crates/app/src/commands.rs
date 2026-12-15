use std::sync::mpsc::{Receiver, Sender};

use codeview_commands::{
    Capability, CommandDescriptor, CommandExecutionError, CommandId, CommandOrigin,
    CommandRegistry, DispatchContext, EnabledPolicy, HumanOrigin, WorkspaceContext,
};
use gpui_kit::component::input::InputState;
use gpui_kit::{App, Context, Entity, Focusable as _, Window};

use super::shell::{CodeView, NavigationSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppCommand {
    OpenFolder,
    Rescan,
    Cancel,
    FocusSearch,
    TogglePanels,
    Settings,
    ShowLocalFiles,
    ShowSymbols,
    ShowFindInCode,
    ShowFindInFile,
    GraphMode,
    ToggleGitignore,
}

impl AppCommand {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::OpenFolder => "workspace.open_folder",
            Self::Rescan => "workspace.rescan",
            Self::Cancel => "workspace.cancel",
            Self::FocusSearch => "search.paths",
            Self::TogglePanels => "workspace.toggle_panels",
            Self::Settings => "workspace.settings",
            Self::ShowLocalFiles => "panels.local_files",
            Self::ShowSymbols => "panels.symbols",
            Self::ShowFindInCode => "search.code",
            Self::ShowFindInFile => "search.file",
            Self::GraphMode => "canvas.graph",
            Self::ToggleGitignore => "workspace.toggle_gitignore",
        }
    }

    fn descriptor(self) -> anyhow::Result<CommandDescriptor> {
        let (title, capability) = match self {
            Self::OpenFolder => ("Open folder…", Capability::MutateWorkspace),
            Self::Rescan => ("Rescan", Capability::MutateWorkspace),
            Self::Cancel => ("Cancel scan", Capability::MutateWorkspace),
            Self::FocusSearch => ("Go to file…", Capability::ReadWorkspace),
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
            Self::Rescan | Self::Cancel | Self::ToggleGitignore => {
                descriptor.with_enabled_policy(EnabledPolicy::dynamic(|context| {
                    context.workspace().is_some()
                }))
            }
            _ => descriptor,
        })
    }

    const fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::FocusSearch => Some("Cmd+P"),
            Self::TogglePanels => Some("Cmd+."),
            Self::Settings => Some("Cmd+,"),
            Self::ShowLocalFiles => Some("Cmd+Shift+E"),
            Self::ShowFindInCode => Some("Cmd+Shift+F"),
            Self::ShowFindInFile => Some("Cmd+F"),
            _ => None,
        }
    }
}

pub(crate) fn registry() -> anyhow::Result<(CommandRegistry, Receiver<AppCommand>)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut registry = CommandRegistry::default();
    for command in [
        AppCommand::OpenFolder,
        AppCommand::Rescan,
        AppCommand::Cancel,
        AppCommand::FocusSearch,
        AppCommand::TogglePanels,
        AppCommand::Settings,
        AppCommand::ShowLocalFiles,
        AppCommand::ShowSymbols,
        AppCommand::ShowFindInCode,
        AppCommand::ShowFindInFile,
        AppCommand::GraphMode,
        AppCommand::ToggleGitignore,
    ] {
        register(&mut registry, &sender, command)?;
    }
    Ok((registry, receiver))
}

fn register(
    registry: &mut CommandRegistry,
    sender: &Sender<AppCommand>,
    command: AppCommand,
) -> anyhow::Result<()> {
    let mut descriptor = command.descriptor()?;
    if let Some(shortcut) = command.shortcut() {
        descriptor = descriptor.with_shortcut(shortcut);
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
        let owner_ready = if id.as_str() == AppCommand::Cancel.id() {
            self.snapshot
                .as_ref()
                .is_some_and(|snapshot| !snapshot.status().is_terminal())
        } else if id.as_str() == AppCommand::ShowFindInFile.id() {
            self.selected_file(cx).is_some()
        } else {
            true
        };
        owner_ready
            && self
                .commands
                .as_ref()
                .is_some_and(|registry| registry.is_enabled(id, context).unwrap_or(false))
    }

    pub(super) fn dispatch_id(
        &mut self,
        id: &CommandId,
        origin: HumanOrigin,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let context = self.command_context(origin);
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
        }
        while let Ok(command) = self.command_receiver.try_recv() {
            self.execute(command, window, cx);
        }
        cx.notify();
    }

    fn execute(&mut self, command: AppCommand, window: &mut Window, cx: &mut Context<'_, Self>) {
        match command {
            AppCommand::OpenFolder => self.pick_root(window, cx),
            AppCommand::Rescan => {
                self.error = None;
                self.rescan(cx);
            }
            AppCommand::Cancel => self.cancel(cx),
            AppCommand::FocusSearch => {
                self.set_navigation(NavigationSection::LocalFiles, cx);
                self.focus_input(&self.search.clone(), window, cx);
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
                self.focus_input(&input, window, cx);
            }
            AppCommand::GraphMode => self.set_mode(codeview_canvas::CanvasMode::Graph, cx),
            AppCommand::ToggleGitignore => self.toggle_gitignore(cx),
        }
    }

    fn toggle_gitignore(&mut self, cx: &mut Context<'_, Self>) {
        let (Some(settings), Some(coordinator)) = (&mut self.settings, &self.coordinator) else {
            return;
        };
        let enabled = !settings.skip_gitignore();
        match coordinator.set_skip_gitignore(enabled) {
            Ok(_) => {
                settings.set_skip_gitignore(enabled);
                match self.runtime.persist(settings.clone()) {
                    Ok(()) => self.last_persisted = Some(settings.clone()),
                    Err(error) => self.error = Some(error.into()),
                }
            }
            Err(error) => self.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    fn focus_input(&mut self, input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
        let focus = input.read(cx).focus_handle(cx).clone();
        focus.focus(window, cx);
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
