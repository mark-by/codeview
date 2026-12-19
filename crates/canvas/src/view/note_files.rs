use std::{collections::BTreeSet, sync::Arc};

use codeview_model::FileId;
use gpui_kit::Context;

use crate::{CanvasMode, CanvasState, CanvasView, CanvasVisibility};

pub(super) struct NoteProjection {
    files: Arc<BTreeSet<FileId>>,
    mode: CanvasMode,
    original: CanvasState,
    visibility: CanvasVisibility,
}

impl CanvasView {
    /// Возвращает режим и состояние для автосохранения и именованных видов.
    pub fn persistent_view(&self) -> (CanvasMode, &CanvasState) {
        self.note.as_ref().map_or_else(
            || (self.mode(), self.state()),
            |note| (note.mode, &note.original),
        )
    }

    pub(super) fn note_files(&self) -> Option<Arc<BTreeSet<FileId>>> {
        self.note.as_ref().map(|note| Arc::clone(&note.files))
    }

    /// Показывает только файлы заметки. `None` возвращает вид до первой заметки.
    pub fn set_note_files(&mut self, files: Option<BTreeSet<FileId>>, cx: &mut Context<'_, Self>) {
        let Some(files) = files else {
            if let Some(note) = self.note.take() {
                self.restore_checkpoint(note.original);
                self.restore_view((note.visibility, note.mode), cx);
            }
            return;
        };

        if self.note.as_ref().is_some_and(|note| *note.files == files) {
            return;
        }
        self.navigation = None;
        self.clear_pointer();
        let note = if let Some(note) = &mut self.note {
            note.files = Arc::new(files);
            note
        } else {
            self.note.insert(NoteProjection {
                files: Arc::new(files),
                mode: self.mode(),
                original: self.state.checkpoint(),
                visibility: self
                    .pending_visibility
                    .clone()
                    .or_else(|| self.scene.as_ref().map(|scene| scene.visibility().clone()))
                    .unwrap_or_default(),
            })
        };
        let visibility = note.visibility.clone();
        self.state.expansion_mut().clear();
        for folder in note.files.iter().flat_map(crate::canvas::scene::folders) {
            self.state.expansion_mut().expand(folder);
        }
        self.state
            .filters_mut()
            .layout_mut()
            .set_code_files_only(false);
        self.set_visibility(visibility, cx);
    }
}
