use std::sync::{Arc, Weak};

use codeview_canvas::{CanvasLens, LensMetric};
use codeview_graph::{FolderId, NodeId};
use codeview_model::FileId;
use gpui_kit::{App, AppContext as _, Context, Task};

use crate::app::{CodeView, git_lines::WorkingChanges};

mod panel;

#[derive(Default)]
pub(super) struct Lenses {
    metric: Option<LensMetric>,
    scope: Option<FolderId>,
    source: Weak<WorkingChanges>,
    task: Option<Task<()>>,
}

impl CodeView {
    // При публикации снимка граф и WorkingChanges заменяются вместе.
    // Перемещение камеры и изменение выделения не требуют пересчёта.
    pub(super) fn sync_lens(&mut self, cx: &mut Context<'_, Self>) {
        if (self.lenses.metric.is_none() && self.lenses.scope.is_none())
            || self
                .lenses
                .source
                .ptr_eq(&Arc::downgrade(&self.changes.data))
        {
            return;
        }
        if self.prepared_revision.is_none() {
            self.lenses = Lenses::default();
        } else if self
            .lenses
            .scope
            .as_ref()
            .is_some_and(|folder| !self.files.contains_folder(folder.root(), folder.path()))
        {
            self.lenses.scope = None;
        }
        self.prepare_lens(cx);
    }

    fn select_lens(&mut self, metric: Option<LensMetric>, cx: &mut Context<'_, Self>) {
        self.lenses.metric = metric.filter(|next| Some(*next) != self.lenses.metric);
        if self.lenses.metric.is_none() {
            self.lenses.scope = None;
        }
        self.prepare_lens(cx);
    }

    fn selected_folder(&self, cx: &App) -> Option<FolderId> {
        let selection = self.canvas.read(cx).state().selection();
        selection
            .selected_folders()
            .next()
            .cloned()
            .or_else(|| NodeId::File(selection.selected_files().next()?.clone()).parent())
    }

    fn toggle_lens_scope(&mut self, cx: &mut Context<'_, Self>) {
        if self.lenses.scope.take().is_none() {
            self.lenses.scope = self.selected_folder(cx);
        }
        self.prepare_lens(cx);
    }

    fn prepare_lens(&mut self, cx: &mut Context<'_, Self>) {
        self.lenses.task = None;
        self.canvas
            .update(cx, |canvas, cx| canvas.set_lens(None, cx));
        cx.notify();
        self.lenses.source = Arc::downgrade(&self.changes.data);
        let Some(metric) = self.lenses.metric else {
            return;
        };
        let graph = Arc::clone(&self.source_graph);
        let changes = Arc::clone(&self.changes.data);
        if metric == LensMetric::RecentChanges && self.history.comparison.is_some() {
            return;
        }
        let scope = self.lenses.scope.clone();
        self.lenses.task = Some(cx.spawn(async move |owner, cx| {
            let source = Arc::downgrade(&changes);
            let lens = cx
                .background_spawn(async move {
                    CanvasLens::prepare(&graph, (metric, scope.as_ref()), |file| {
                        changed_lines(&changes, file)
                    })
                })
                .await;
            if let Err(error) = owner.update(cx, |view, cx| {
                if source.ptr_eq(&Arc::downgrade(&view.changes.data)) {
                    view.lenses.task = None;
                    view.canvas
                        .update(cx, |canvas, cx| canvas.set_lens(Some(lens), cx));
                    cx.notify();
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения расчёта линзы");
            }
        }));
    }
}

fn changed_lines(changes: &WorkingChanges, file: &FileId) -> Option<u64> {
    let root = file.root();
    changes.repositories.get(&root)?.head.as_ref()?;
    if changes.errors.contains_key(&root) {
        return None;
    }
    match changes.files.get(file) {
        None => Some(0),
        Some(change) if change.binary => None,
        Some(change) => u64::try_from(change.added.saturating_add(change.removed)).ok(),
    }
}
