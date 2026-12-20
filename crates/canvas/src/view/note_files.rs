use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
    sync::Arc,
};

use codeview_model::FileId;
use gpui_kit::Context;

use crate::{
    CanvasMode, CanvasState, CanvasView, CanvasVisibility,
    canvas::{
        diff::explanation::{Explanation, NoteRanges},
        scene::ExpandedBodies,
    },
};

pub(super) struct NoteProjection {
    files: Arc<BTreeSet<FileId>>,
    explanation: Option<Arc<Explanation>>,
    mode: CanvasMode,
    original: CanvasState,
    folds: Option<ExpandedBodies>,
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

    pub(super) fn note_explanation(&self) -> Option<Arc<Explanation>> {
        self.note.as_ref()?.explanation.clone()
    }

    /// Показывает только файлы заметки. `None` возвращает вид до первой заметки.
    pub fn set_note_files(&mut self, files: Option<BTreeSet<FileId>>, cx: &mut Context<'_, Self>) {
        let Some(files) = files else {
            if let Some(note) = self.note.take() {
                self.restore_checkpoint(note.original);
                self.folds = note.folds;
                self.restore_view((note.visibility, note.mode), cx);
            }
            return;
        };

        self.set_note_explanation((files, NoteRanges::new()), cx);
    }

    /// Показывает включительные диапазоны заметки с нумерацией от единицы.
    /// Диапазоны должны быть отсортированы и объединены. Файл вне `ranges` виден целиком.
    pub fn set_note_explanation(
        &mut self,
        (files, ranges): (
            BTreeSet<FileId>,
            BTreeMap<FileId, Vec<RangeInclusive<usize>>>,
        ),
        cx: &mut Context<'_, Self>,
    ) {
        if self.note.as_ref().is_some_and(|note| {
            *note.files == files
                && note.explanation.as_ref().map_or_else(
                    || ranges.is_empty(),
                    |explanation| *explanation.ranges() == ranges,
                )
        }) {
            return;
        }
        self.navigation = None;
        self.clear_pointer();
        let explanation = Explanation::new(ranges);
        let show_graph = explanation.is_some();
        let note = if let Some(note) = &mut self.note {
            note.files = Arc::new(files);
            note.explanation = explanation;
            note
        } else {
            self.note.insert(NoteProjection {
                files: Arc::new(files),
                explanation,
                mode: self.mode(),
                original: self.state.checkpoint(),
                folds: self.folds.clone(),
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
        if show_graph && let Some(scene) = &mut self.scene {
            scene.set_mode(CanvasMode::Graph);
        }
        self.set_visibility(visibility, cx);
    }

    pub(crate) fn expand_gap(&mut self, (file, start): (FileId, usize), cx: &Context<'_, Self>) {
        let Some(scene) = &self.scene else { return };
        let Some(displayed) = scene.explanation() else {
            if self
                .note
                .as_ref()
                .is_none_or(|note| note.explanation.is_none())
            {
                self.expand_diff_gap((file, start), cx);
            }
            return;
        };
        let Some(current) = self
            .note
            .as_mut()
            .and_then(|note| note.explanation.as_mut())
        else {
            return;
        };
        if !current.same_request(displayed)
            || scene
                .diff_rows(&file)
                .and_then(|rows| rows.expanded_gap(start))
                != Some(start)
            || !Arc::make_mut(current).open(file.clone(), start)
        {
            return;
        }
        let visibility = scene.visibility().clone();
        self.auto_fit = false;
        self.prepare_anchored((visibility, Some((file, start))), cx);
    }
}
