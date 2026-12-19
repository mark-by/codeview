use codeview_canvas::CodeSide;
use codeview_graph::FolderId;
use codeview_model::FileId;
use codeview_search::PathId;
use gpui_kit::{App, AppContext as _, ClipboardItem, Context, Window};

use super::{CodeView, ContextCommand, ContextTarget, contextual::Operation};

impl CodeView {
    pub(super) fn target_reason(
        &self,
        command: ContextCommand,
        (target, cx): (&ContextTarget, &App),
    ) -> Option<&'static str> {
        let operation = command.operation;
        match target {
            ContextTarget::Background => match operation {
                Operation::ShowAll if !self.files.has_hidden_paths() => Some("No hidden files"),
                Operation::Fit if self.canvas.read(cx).snapshot().is_none() => {
                    Some("No graph to fit")
                }
                _ => None,
            },
            ContextTarget::File(file) => self.file_reason(file, operation),
            ContextTarget::Folder(folder) => self.folder_reason(folder, operation),
            ContextTarget::Symbol { .. } | ContextTarget::BaseSymbol { .. }
                if operation == Operation::ClearSymbols =>
            {
                self.symbols
                    .state()
                    .selection()
                    .symbols()
                    .is_empty()
                    .then_some("Select a symbol")
            }
            ContextTarget::Symbol { file, offset } => {
                self.symbol_reason((file, *offset, CodeSide::Current), (operation, cx))
            }
            ContextTarget::BaseSymbol { file, offset } => {
                self.symbol_reason((file, *offset, CodeSide::Base), (operation, cx))
            }
            _ => Some("Unsupported canvas command target"),
        }
    }

    fn file_reason(&self, file: &FileId, operation: Operation) -> Option<&'static str> {
        let available = self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.roots().iter().any(|root| root.id() == file.root())
                && (snapshot.inventory().contains_key(file)
                    || self.source_graph.files().contains_key(file))
        });
        if !available {
            return Some("File no longer available");
        }
        if operation == Operation::FileOutline && !self.documents.contains_key(file) {
            return Some("Select a code file");
        }
        if operation == Operation::FileOutline
            && self
                .settings
                .as_ref()
                .and_then(|settings| settings.options_for(file.root()))
                .is_some_and(|options| !options.symbol_outline())
        {
            return Some("Enable Symbol outline for this folder");
        }
        let needs_visible = matches!(
            operation,
            Operation::FocusFile | Operation::HideFile | Operation::FileOutline
        );
        (needs_visible
            && self
                .files
                .is_root_path_hidden(file.root(), file.path().as_str()))
        .then_some("File is hidden")
    }

    fn folder_reason(&self, folder: &FolderId, operation: Operation) -> Option<&'static str> {
        if self.snapshot.as_ref().is_none_or(|snapshot| {
            !snapshot
                .roots()
                .iter()
                .any(|root| root.id() == folder.root())
        }) {
            return Some("Folder no longer available");
        }
        if self
            .files
            .is_root_path_hidden(folder.root(), folder.path().as_str())
        {
            return Some("Folder is hidden");
        }
        if operation == Operation::ToggleFolder
            && self
                .search_index
                .as_ref()
                .is_some_and(|index| index.tree_only(&folder_path(folder)))
        {
            return Some("Folder is outside the code graph");
        }
        None
    }

    pub(super) fn execute_context(
        &mut self,
        command: ContextCommand,
        (target, window, cx): (Option<&ContextTarget>, &mut Window, &mut Context<'_, Self>),
    ) {
        let operation = command.operation;
        match target {
            Some(ContextTarget::File(file)) if operation == Operation::NoteFile => {
                let body = crate::app::notes::markdown_link(file.path().as_str(), file, None);
                Self::new_note_dialog(body, (window, cx));
            }
            Some(ContextTarget::Symbol { file, offset }) if operation == Operation::NoteSymbol => {
                if let Some(target) = self.resolve_symbol((file, *offset, CodeSide::Current), cx) {
                    let name = target.id().path().join(".");
                    let fragment = format!("symbol={name}");
                    let body = crate::app::notes::markdown_link(&name, file, Some(&fragment));
                    Self::new_note_dialog(body, (window, cx));
                }
            }
            Some(ContextTarget::File(file)) => self.execute_file((file, operation), (window, cx)),
            Some(ContextTarget::Folder(folder)) if operation == Operation::ExcludeFolder => {
                self.open_exclusion(folder, (window, cx));
            }
            Some(ContextTarget::Folder(folder)) => self.execute_folder((folder, operation), cx),
            Some(ContextTarget::Background) => self.execute_background(operation, (window, cx)),
            Some(ContextTarget::Symbol { .. } | ContextTarget::BaseSymbol { .. })
                if operation == Operation::ClearSymbols =>
            {
                self.clear_symbols(cx);
            }
            Some(ContextTarget::Symbol { file, offset }) => {
                self.execute_symbol(((file, *offset, CodeSide::Current), operation), cx);
            }
            Some(ContextTarget::BaseSymbol { file, offset }) => {
                self.execute_symbol(((file, *offset, CodeSide::Base), operation), cx);
            }
            Some(_) => self.error = Some("Unsupported canvas command target".into()),
            None => self.error = Some("Missing command target".into()),
        }
    }

    fn execute_background(
        &mut self,
        operation: Operation,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        match operation {
            Operation::Fit => self.canvas.update(cx, codeview_canvas::CanvasView::fit_all),
            Operation::ShowAll => self.show_all_tree_paths(cx),
            Operation::SaveView => self.prompt_save_view(window, cx),
            Operation::GraphSettings => self.open_settings(window, cx),
            _ => self.error = Some("Expected a canvas command".into()),
        }
    }

    fn execute_file(
        &mut self,
        (file, operation): (&FileId, Operation),
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let path = file.path().as_str();
        match operation {
            Operation::FocusFile => self.navigate_path(&PathId::File(file.clone()), cx),
            Operation::FileOutline => self.open_file_outline((file, window), cx),
            Operation::CopyPath => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.to_owned()));
            }
            Operation::HideFile => self.hide_root_tree_path((file.root(), path), cx),
            Operation::OpenEditor => self.open_editor(file, cx),
            _ => self.error = Some("Expected a file command".into()),
        }
    }

    fn execute_folder(
        &mut self,
        (folder, operation): (&FolderId, Operation),
        cx: &mut Context<'_, Self>,
    ) {
        match operation {
            Operation::FocusFolder => self.navigate_path(&folder_path(folder), cx),
            Operation::ToggleFolder => self
                .canvas
                .update(cx, |canvas, cx| canvas.toggle_folder(folder.clone(), cx)),
            Operation::HideFolder => {
                self.hide_root_tree_path((folder.root(), folder.path().as_str()), cx);
            }
            _ => self.error = Some("Expected a folder command".into()),
        }
    }

    fn open_editor(&self, file: &FileId, cx: &Context<'_, Self>) {
        let Some(snapshot) = self.snapshot_for(file.root()) else {
            return;
        };
        let absolute = snapshot.root().path().join(file.path().as_str());
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_spawn(async move { launch_editor(&absolute) })
                .await;
            if let Err(error) = result
                && let Err(closed) = owner.update(cx, |view, cx| {
                    view.error = Some(format!("Cannot open editor: {error}").into());
                    cx.notify();
                })
            {
                tracing::debug!(%closed, "Окно закрыто до запуска редактора");
            }
        })
        .detach();
    }
}

fn folder_path(folder: &FolderId) -> PathId {
    PathId::Folder(codeview_search::FolderId::new(
        folder.root(),
        folder.path().clone(),
    ))
}

fn launch_editor(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut editor = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "macos")]
    editor.arg("-t");
    #[cfg(target_os = "windows")]
    let mut editor = std::process::Command::new("notepad.exe");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut editor = std::process::Command::new("sensible-editor");
    let status = editor.arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(status.to_string()))
    }
}
