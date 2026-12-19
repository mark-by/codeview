use codeview_commands::CommandScope;
use codeview_lsp::QueryKind;

use super::{
    Capability, CodeView, CommandDescriptor, CommandId, Context, ContextTarget, EnabledPolicy,
    HumanOrigin, Window, WorkspaceContext,
};
use gpui_kit::App;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Operation {
    FocusFile,
    FileOutline,
    OpenEditor,
    CopyPath,
    HideFile,
    NoteFile,
    NoteSymbol,
    FocusFolder,
    ToggleFolder,
    HideFolder,
    ExcludeFolder,
    Fit,
    ShowAll,
    SaveView,
    GraphSettings,
    Symbol(QueryKind),
    ClearSymbols,
}

impl Operation {
    const fn scope(self) -> CommandScope {
        match self {
            Self::FocusFile
            | Self::FileOutline
            | Self::OpenEditor
            | Self::CopyPath
            | Self::NoteFile
            | Self::HideFile => CommandScope::File,
            Self::FocusFolder | Self::ToggleFolder | Self::HideFolder | Self::ExcludeFolder => {
                CommandScope::Folder
            }
            Self::Fit | Self::ShowAll | Self::SaveView | Self::GraphSettings => {
                CommandScope::Background
            }
            Self::Symbol(_) | Self::ClearSymbols | Self::NoteSymbol => CommandScope::Symbol,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) struct ContextCommand {
    pub(super) id: &'static str,
    title: &'static str,
    pub(super) operation: Operation,
}

const fn command(id: &'static str, title: &'static str, operation: Operation) -> ContextCommand {
    ContextCommand {
        id,
        title,
        operation,
    }
}

pub(super) const CONTEXT_COMMANDS: &[ContextCommand] = {
    use Operation::{
        ClearSymbols, CopyPath, ExcludeFolder, FileOutline, Fit, FocusFile, FocusFolder,
        GraphSettings, HideFile, HideFolder, NoteFile, NoteSymbol, OpenEditor, SaveView, ShowAll,
        Symbol, ToggleFolder,
    };
    &[
        command("file.focus", "Focus file", FocusFile),
        command("file.outline", "File structure", FileOutline),
        command("file.open_in_editor", "Open in editor", OpenEditor),
        command("file.copy_relative_path", "Copy relative path", CopyPath),
        command("file.hide", "Hide file", HideFile),
        command("file.note", "Add note…", NoteFile),
        command("folder.focus", "Focus folder", FocusFolder),
        command("folder.toggle", "Expand or collapse folder", ToggleFolder),
        command("folder.hide", "Hide folder", HideFolder),
        command("folder.exclude", "Exclude from index…", ExcludeFolder),
        command("canvas.fit", "Fit project", Fit),
        command("canvas.show_all", "Show all files", ShowAll),
        command("canvas.save_view", "Save view…", SaveView),
        command("canvas.settings", "Graph settings…", GraphSettings),
        command(
            "symbol.definition",
            "Show definition",
            Symbol(QueryKind::Definition),
        ),
        command(
            "symbol.references",
            "Show references",
            Symbol(QueryKind::References),
        ),
        command("symbol.callers", "Show callers", Symbol(QueryKind::Callers)),
        command("symbol.note", "Add note…", NoteSymbol),
        command("symbol.callees", "Show callees", Symbol(QueryKind::Callees)),
        command(
            "symbol.implementation",
            "Show implementations",
            Symbol(QueryKind::Implementation),
        ),
        command(
            "symbol.type_definition",
            "Show type definition",
            Symbol(QueryKind::TypeDefinition),
        ),
        command(
            "symbol.ancestors",
            "Show ancestors",
            Symbol(QueryKind::Ancestors),
        ),
        command(
            "symbol.descendants",
            "Show descendants",
            Symbol(QueryKind::Descendants),
        ),
        command("symbol.clear", "Clear selection", ClearSymbols),
    ]
};

impl ContextCommand {
    pub(super) fn lookup(id: &CommandId) -> Option<Self> {
        CONTEXT_COMMANDS
            .iter()
            .find(|item| item.id == id.as_str())
            .copied()
    }

    pub(super) fn descriptor(self) -> anyhow::Result<CommandDescriptor> {
        let scope = self.operation.scope();
        let policy = EnabledPolicy::dynamic(move |context| {
            context.scope() == Some(scope)
                && (self.operation == Operation::GraphSettings || context.workspace().is_some())
        });
        let capability = match self.operation {
            Operation::OpenEditor | Operation::CopyPath => Capability::ReadWorkspace,
            Operation::ExcludeFolder
            | Operation::SaveView
            | Operation::NoteFile
            | Operation::NoteSymbol => Capability::MutateWorkspace,
            _ => Capability::MutateView,
        };
        Ok(
            CommandDescriptor::new(CommandId::new(self.id)?, self.title, capability)
                .with_enabled_policy(policy),
        )
    }
}

const fn scope(target: &ContextTarget) -> Result<CommandScope, &'static str> {
    match target {
        ContextTarget::Background => Ok(CommandScope::Background),
        ContextTarget::File(_) => Ok(CommandScope::File),
        ContextTarget::Folder(_) => Ok(CommandScope::Folder),
        ContextTarget::Symbol { .. } | ContextTarget::BaseSymbol { .. } => Ok(CommandScope::Symbol),
        _ => Err("Unsupported canvas command target"),
    }
}

#[derive(Clone)]
pub(in crate::app) struct ContextAction {
    command: ContextCommand,
    scope: CommandScope,
    target: ContextTarget,
    workspace: Option<WorkspaceContext>,
    reason: Option<&'static str>,
}

impl ContextAction {
    pub(crate) const fn title(&self) -> &'static str {
        self.command.title
    }

    pub(crate) const fn disabled_reason(&self) -> Option<&'static str> {
        self.reason
    }

    pub(crate) fn dispatch(
        &self,
        view: &mut CodeView,
        (window, cx): (&mut Window, &mut Context<'_, CodeView>),
    ) {
        self.dispatch_from(view, (HumanOrigin::Panel, window, cx));
    }

    pub(super) fn dispatch_from(
        &self,
        view: &mut CodeView,
        (origin, window, cx): (HumanOrigin, &mut Window, &mut Context<'_, CodeView>),
    ) {
        let context = view.command_context(origin).with_scope(self.scope);
        if self.reason.is_some() || self.workspace.as_ref() != context.workspace() {
            return;
        }
        if let Some(reason) = view.target_reason(self.command, (&self.target, cx)) {
            view.error = Some(reason.into());
            cx.notify();
            return;
        }
        match CommandId::new(self.command.id) {
            Ok(id) => view.route((&id, context, Some(&self.target)), (window, cx)),
            Err(error) => {
                view.error = Some(error.to_string().into());
                cx.notify();
            }
        }
    }
}

impl CodeView {
    pub(in crate::app) fn context_actions(
        &self,
        target: &ContextTarget,
        cx: &App,
    ) -> Vec<ContextAction> {
        let scope = match scope(target) {
            Ok(scope) => scope,
            Err(reason) => {
                tracing::warn!(%reason, "Не удалось определить команды контекстного меню");
                return Vec::new();
            }
        };
        CONTEXT_COMMANDS
            .iter()
            .filter(|command| command.operation.scope() == scope)
            .map(|&command| self.bind_action(command, (target, scope, cx)))
            .collect()
    }

    fn bind_action(
        &self,
        mut command: ContextCommand,
        (target, scope, cx): (&ContextTarget, CommandScope, &App),
    ) -> ContextAction {
        let context = self.command_context(HumanOrigin::Panel).with_scope(scope);
        let reason = CommandId::new(command.id).map_or(Some("Invalid command"), |id| {
            self.registry_reason(&id, &context)
                .or_else(|| self.target_reason(command, (target, cx)))
        });
        if let (Operation::ToggleFolder, ContextTarget::Folder(folder)) =
            (command.operation, target)
        {
            command.title = if self.canvas.read(cx).state().expansion().is_expanded(folder) {
                "Collapse folder"
            } else {
                "Expand folder"
            };
        }
        ContextAction {
            command,
            scope,
            target: target.clone(),
            workspace: context.workspace().copied(),
            reason,
        }
    }

    pub(super) fn palette_action(
        &self,
        command: ContextCommand,
        cx: &App,
    ) -> Result<ContextAction, &'static str> {
        let target = self.palette_target(command.operation.scope(), cx)?;
        let action = self.bind_action(command, (&target, scope(&target)?, cx));
        action.reason.map_or(Ok(action), Err)
    }

    fn palette_target(&self, scope: CommandScope, cx: &App) -> Result<ContextTarget, &'static str> {
        let selection = self.canvas.read(cx).state().selection();
        match scope {
            CommandScope::Background => Ok(ContextTarget::Background),
            CommandScope::File => selection
                .selected_files()
                .next()
                .cloned()
                .map(ContextTarget::File)
                .ok_or("Select a file"),
            CommandScope::Folder => selection
                .selected_folders()
                .next()
                .cloned()
                .map(ContextTarget::Folder)
                .ok_or("Select a folder"),
            CommandScope::Symbol => self
                .symbols
                .current_symbol()
                .map(|symbol| {
                    let file = symbol.id().file().clone();
                    let offset = symbol.offset();
                    if symbol.id().side() == codeview_model::SymbolSide::Base {
                        ContextTarget::BaseSymbol { file, offset }
                    } else {
                        ContextTarget::Symbol { file, offset }
                    }
                })
                .ok_or("Select a symbol"),
            _ => Err("Unsupported command scope"),
        }
    }
}
