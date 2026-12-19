use std::sync::Arc;

use codeview_canvas::{CanvasContent, CanvasStatus};
use codeview_workspace::WorkspaceStatus;
use gpui_kit::Context;

use super::{
    runtime::PreparedSnapshot,
    shell::CodeView,
    view_state::{SnapshotExpansion, apply_snapshot_expansion},
};

pub(super) fn prepare_live(
    snapshot: &codeview_workspace::RevisionSnapshot,
    branch: Option<&crate::app::git_lines::history::picker::Branch>,
    cache: Option<&mut super::runtime::SourceCache>,
) -> anyhow::Result<PreparedSnapshot> {
    let changes = super::git_lines::collect_against(snapshot, branch);
    super::runtime::prepare_comparison(snapshot, changes, cache)
}

impl CodeView {
    pub(super) fn accept_snapshot(
        &mut self,
        snapshot: &Arc<codeview_workspace::RevisionSnapshot>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.history.comparison.is_some() {
            return false;
        }
        let changed_source = self
            .snapshot
            .as_ref()
            .is_none_or(|current| current.root_revision() != snapshot.root_revision());
        let trace_changed = changed_source
            || self.snapshot.as_ref().is_none_or(|current| {
                current.graph().revision() != snapshot.graph().revision()
                    || current.status().is_terminal() != snapshot.status().is_terminal()
            });
        self.snapshot = Some(Arc::clone(snapshot));
        if changed_source {
            self.quick.clear_recent();
            self.outline = None;
        }
        for root in snapshot.roots().iter().filter(|_| changed_source) {
            let Some(lsp) = self.lsp_for(root.id()) else {
                continue;
            };
            let Some(snapshot) = self.snapshot_for(root.id()) else {
                continue;
            };
            match self
                .runtime
                .spawn(async move { lsp.synchronize(&snapshot).await })
            {
                Ok(worker) => {
                    cx.spawn(async move |view, cx| {
                        let result = match worker.await {
                            Ok(result) => result,
                            Err(error) => Err(anyhow::Error::from(error)),
                        };
                        if let Err(error) = result
                            && let Err(update_error) = view.update(cx, |view, cx| {
                                view.symbol_error = Some(error.to_string().into());
                                cx.notify();
                            })
                        {
                            tracing::debug!(%update_error, "document sync error belongs to a closed view");
                        }
                    })
                    .detach();
                }
                Err(error) => self.symbol_error = Some(error.into()),
            }
        }
        let initializing = self.workspace_load.restore_view
            && snapshot.source().is_empty()
            && matches!(snapshot.status(), WorkspaceStatus::Loading(_));
        let revision = snapshot.root_revision();
        let prepare = !initializing
            && match self.prepared_revision {
                None => true,
                Some((source, graph)) => {
                    source != revision
                        || ((snapshot.status().is_terminal()
                            || matches!(snapshot.status(), WorkspaceStatus::Loading(progress) if progress.stage() == codeview_workspace::OperationStage::Inventory))
                            && graph != snapshot.graph().revision())
                }
            };
        if self.search_index.is_none() && matches!(snapshot.status(), WorkspaceStatus::Loading(_)) {
            self.canvas.update(cx, |canvas, cx| {
                canvas.set_status(CanvasStatus::Loading, cx);
            });
        }
        if self.search_index.is_none()
            && matches!(snapshot.status(), WorkspaceStatus::Failed { .. })
        {
            self.error = snapshot
                .failures()
                .first()
                .map(|failure| failure.message().into());
            self.canvas.update(cx, |canvas, cx| {
                canvas.set_error("Workspace scan failed", cx);
            });
        }
        if trace_changed {
            self.trace_workspace("accept", cx);
        }
        cx.notify();
        prepare
    }

    pub(super) fn apply_prepared(
        &mut self,
        prepared: anyhow::Result<PreparedSnapshot>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.history.comparison.is_some() {
            return;
        }
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                self.error = Some(error.to_string().into());
                self.canvas.update(cx, |canvas, cx| {
                    canvas.set_error(error.to_string(), cx);
                });
                cx.notify();
                return;
            }
        };
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.root_revision() != prepared.revision)
        {
            return;
        }
        self.publish_snapshot(prepared, cx);
    }

    pub(super) fn publish_snapshot(
        &mut self,
        prepared: PreparedSnapshot,
        cx: &mut Context<'_, Self>,
    ) {
        let same_source = self
            .prepared_revision
            .is_some_and(|(revision, _)| revision == prepared.revision);
        self.prepared_revision = Some((prepared.revision, prepared.graph_revision));
        let restore = std::mem::take(&mut self.workspace_load.restore_view);
        let settings = self.settings.clone();
        let trees = prepared.trees.into_iter().map(|(root, tree)| {
            let state = settings
                .as_ref()
                .and_then(|settings| settings.file_tree_for(root.id()))
                .cloned()
                .unwrap_or_default();
            (root, tree, state)
        });
        self.files.load_roots(trees);
        self.changes.replace(prepared.changes);
        if let Some(settings) = settings.as_ref().filter(|_| restore) {
            self.restore_file_display(settings.filters(), cx);
        }
        let visibility = self.root_visibility(Some(&prepared.search));
        self.refresh_tree(cx);
        let expansion = SnapshotExpansion::new(restore, self.last_persisted.as_ref());
        let saved_camera = self
            .last_persisted
            .as_ref()
            .map(codeview_persistence::WorkspaceSettings::camera);
        self.source_graph = Arc::clone(&prepared.graph);
        self.documents = prepared.documents;
        let new_roots = &mut self.roots.expand_new;
        let reset_diff = !self.changes.has_git();
        self.canvas.update(cx, |canvas, cx| {
            if reset_diff && canvas.diff_visible() {
                canvas.set_diff_visible(false, cx);
            }
            let previous = *canvas.state().camera();
            let keep_fit = canvas.is_fitted();
            if let Some(settings) = settings.as_ref().filter(|_| restore) {
                Self::restore_canvas_state(canvas, settings);
            }
            apply_snapshot_expansion(
                canvas.state_mut().expansion_mut(),
                prepared.graph.files().keys(),
                expansion,
            );
            if !new_roots.is_empty() {
                for file in prepared
                    .graph
                    .files()
                    .keys()
                    .filter(|file| new_roots.contains(&file.root()))
                {
                    super::view_state::expand_file(canvas.state_mut().expansion_mut(), file);
                }
                if self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.status().is_terminal())
                {
                    new_roots.clear();
                }
            }
            let content =
                CanvasContent::new(prepared.graph, prepared.sources, prepared.dirty_folders)
                    .with_revision(prepared.revision)
                    .with_removed(prepared.removed)
                    .with_inventory(prepared.inventory)
                    .with_visibility(visibility);
            // Обновление инвентаря не должно отменять запросы LSP из той же ревизии.
            let selection = same_source.then(|| std::mem::take(canvas.state_mut().selection_mut()));
            canvas.set_content(content, cx);
            if let Some(selection) = selection {
                *canvas.state_mut().selection_mut() = selection;
            }
            if restore {
                if let Some(settings) = &settings {
                    canvas.set_mode(Self::restored_mode(settings.mode()), cx);
                }
                if let Some(camera) = saved_camera {
                    let anchor = canvas.viewport_center();
                    let mut restored = *canvas.state().camera();
                    Self::restore_camera(&mut restored, camera, anchor);
                    canvas.restore_camera(restored);
                }
            } else if !keep_fit && !canvas.has_navigation_highlight() {
                canvas.restore_camera(previous);
            }
            let dependencies = canvas.state().filters().display().dependencies_visible();
            canvas.set_dependencies_visible(dependencies, cx);
        });
        self.search_index = Some(Arc::new(prepared.search));
        self.refresh_note_links(cx);
        self.refresh_search(cx);
        self.trace_workspace("apply", cx);
        cx.notify();
    }
}
