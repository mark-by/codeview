use codeview_canvas::{CanvasStatus, CanvasView};
use codeview_graph::{FolderId, NodeId};
use codeview_model::SymbolId;
use codeview_persistence::{SavedViewId, ViewSelection, WorkspaceSettings};
use gpui_kit::Context;

use crate::app::{
    CodeView,
    symbol_targets::SymbolTarget,
    view_state::{SnapshotExpansion, apply_snapshot_expansion},
};

mod panel;

pub(super) enum ViewAction {
    Save(String),
    Open(SavedViewId),
    Update(SavedViewId),
    Rename(SavedViewId, String),
    Duplicate(SavedViewId),
    Remove(SavedViewId),
}

fn selection(canvas: &CanvasView) -> ViewSelection {
    let selected = canvas.persistent_view().1.selection();
    let files = selected.selected_files().cloned().collect();
    let folders = selected
        .selected_folders()
        .map(|folder| (folder.root(), folder.path().clone()))
        .collect();
    let symbols = selected.selected_symbols().cloned().collect();
    ViewSelection::new(files, folders, symbols)
}

impl CodeView {
    pub(super) fn view_action(
        &mut self,
        action: ViewAction,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        let canvas = self.canvas.read(cx);
        if self.workspace_load.restore_view || canvas.status() != CanvasStatus::Ready {
            return Err("Wait for the project to open".into());
        }
        let mut settings = self.current_view_settings(canvas)?;
        let mut active = self.active_view;
        let mut restore = None;
        match action {
            ViewAction::Save(name) => {
                let selected = selection(canvas);
                active = Some(
                    settings
                        .save_view(name, selected)
                        .map_err(|e| e.to_string())?,
                );
            }
            ViewAction::Open(id) => {
                restore = Some(settings.restore_view(id).map_err(|e| e.to_string())?);
                active = Some(id);
            }
            ViewAction::Update(id) => {
                let selected = selection(canvas);
                settings
                    .update_view(id, selected)
                    .map_err(|e| e.to_string())?;
                active = Some(id);
            }
            ViewAction::Rename(id, name) => {
                settings.rename_view(id, name).map_err(|e| e.to_string())?;
            }
            ViewAction::Duplicate(id) => {
                settings.duplicate_view(id).map_err(|e| e.to_string())?;
            }
            ViewAction::Remove(id) => {
                settings.remove_view(id).map_err(|e| e.to_string())?;
                active = active.filter(|saved| *saved != id);
            }
        }
        self.runtime.persist(settings.clone())?;
        self.last_persisted = Some(settings.clone());
        self.settings = Some(settings.clone());
        self.active_view = active;
        if let Some(selected) = restore {
            self.leave_note_focus(cx);
            self.apply_saved_view((&settings, selected), cx);
        }
        cx.notify();
        Ok(())
    }

    fn apply_saved_view(
        &mut self,
        (settings, selected): (&WorkspaceSettings, ViewSelection),
        cx: &mut Context<'_, Self>,
    ) {
        for root in settings.roots() {
            if let Some(state) = settings.file_tree_for(root.id())
                && self.files.state_for(root.id()) != Some(state)
            {
                self.files.install_root_visibility(root.id(), state.clone());
            }
        }
        self.restore_file_display(settings.filters(), cx);
        self.refresh_tree(cx);
        let visibility = self.root_visibility(self.search_index.as_deref());
        let mode = Self::restored_mode(settings.mode());
        self.symbols.clear();
        self.symbol_error = None;
        self.canvas.update(cx, |canvas, cx| {
            Self::restore_canvas_state(canvas, settings);
            let anchor = canvas.viewport_center();
            Self::restore_camera(canvas.state_mut().camera_mut(), settings.camera(), anchor);
            apply_snapshot_expansion(
                canvas.state_mut().expansion_mut(),
                self.source_graph.files().keys(),
                SnapshotExpansion::Restore(settings),
            );
            let files = selected
                .files
                .into_iter()
                .filter(|file| {
                    self.snapshot
                        .as_ref()
                        .is_some_and(|s| s.inventory().contains_key(file))
                })
                .map(NodeId::File);
            let folders = selected
                .folders
                .into_iter()
                .filter(|(root, path)| self.files.contains_folder(*root, path))
                .map(|(root, path)| NodeId::Folder(FolderId::new(root, path)));
            let selection = canvas.state_mut().selection_mut();
            selection.clear();
            selection.replace_nodes(files.chain(folders));
            canvas.restore_view((visibility, mode), cx);
        });
        for symbol in selected.symbols {
            if let Some(target) = self.resolve_saved_symbol(&symbol, self.canvas.read(cx)) {
                self.select_symbol((target, true), cx);
            }
        }
    }

    // После правок смещения меняются. Не выбираем другое объявление по старому смещению.
    fn resolve_saved_symbol(&self, id: &SymbolId, canvas: &CanvasView) -> Option<SymbolTarget> {
        let file = id.file();
        let document = self.documents.get(file)?;
        let source = canvas.source_excerpt(file)?;
        let blocks = self.snapshot.as_ref()?.symbol_blocks(file);
        let mut matches = blocks.iter().filter_map(|block| {
            let name = block.name_range();
            let text = document.get(name.start().get() as usize..name.end().get() as usize)?;
            if id.path().last()? != text {
                return None;
            }
            let declaration = source.declaration(name.start())?;
            let target = SymbolTarget::declaration((file, document), source, declaration)?;
            (target.id() == id).then_some(target)
        });
        let target = matches.next()?;
        matches.next().is_none().then_some(target)
    }
}
