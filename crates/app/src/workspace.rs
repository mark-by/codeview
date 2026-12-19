use std::{path::PathBuf, sync::Arc};

use codeview_canvas::{CanvasMode, CanvasStatus};
use gpui_kit::{AppContext, AsyncApp, Context, PathPromptOptions, WeakEntity};

use super::{runtime::OpenedWorkspace, shell::CodeView, snapshot::prepare_live};

impl CodeView {
    pub(super) fn pick_root(window: &gpui_kit::Window, cx: &Context<'_, Self>) {
        let window = window.window_handle();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open a local project".into()),
        });
        cx.spawn(async move |view, cx| {
            let root = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    update_open_error(&view, cx, error.to_string());
                    return;
                }
                Err(error) => {
                    update_open_error(&view, cx, error.to_string());
                    return;
                }
            };
            if let Some(root) = root {
                let result = cx
                    .update_window(window, |_, window, cx| {
                        view.update(cx, |view, cx| view.switch_project((root, window), cx))
                    })
                    .and_then(|result| result);
                if let Err(error) = result {
                    tracing::debug!(%error, "selected root belongs to a closed view");
                }
            }
        })
        .detach();
    }

    pub(super) fn open_root(&mut self, root: Option<PathBuf>, cx: &mut Context<'_, Self>) {
        self.leave_note_focus(cx);
        self.clear_roots();
        self.changes = crate::app::changes::Changes::default();
        self.workspace_load.opening = true;
        self.lsp = None;
        self.symbols.clear();
        self.symbol_error = None;
        self.source_graph = Arc::default();
        self.documents.clear();
        self.files = super::file_tree::FileTree::default();
        self.snapshot = None;
        self.search_index = None;
        self.prepared_revision = None;
        self.settings = None;
        self.quick = crate::app::searching::quick::QuickOpen::default();
        self.outline = None;
        self.code_search.reset();
        self.searched_file = None;
        self.search_message = None;
        self.file_results.clear();
        self.error = None;
        self.canvas.update(cx, |canvas, cx| {
            canvas.set_status(CanvasStatus::Loading, cx);
        });
        let receiver = match self.runtime.open(root) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.fail_open(error, cx);
                return;
            }
        };
        let preferences_applied = self.workspace_load.wait_for_preferences();
        self.open_task = Some(cx.spawn(async move |view, cx| match receiver.await {
            Ok(Ok(Some(opened))) => {
                if preferences_applied.await
                    && let Err(error) = view.update(cx, |view, cx| view.attach(opened, cx))
                {
                    tracing::debug!(%error, "opened workspace belongs to a closed view");
                }
            }
            Ok(Ok(None)) => {
                if let Err(error) = view.update(cx, |view, cx| {
                    view.workspace_load.opening = false;
                    view.canvas.update(cx, |canvas, cx| {
                        canvas.set_status(CanvasStatus::Empty, cx);
                    });
                    cx.notify();
                }) {
                    tracing::debug!(%error, "empty startup belongs to a closed view");
                }
            }
            Ok(Err(error)) => update_open_error(&view, cx, error.to_string()),
            Err(error) => update_open_error(&view, cx, error.to_string()),
        }));
        cx.notify();
    }

    pub(super) fn attach(&mut self, opened: OpenedWorkspace, cx: &mut Context<'_, Self>) {
        self.leave_note_focus(cx);
        self.clear_roots();
        self.changes = crate::app::changes::Changes::default();
        let OpenedWorkspace {
            profiles,
            additional,
            coordinator,
            settings,
            previously_saved,
            servers,
            lsp,
        } = opened;
        self.snapshot = Some(coordinator.snapshot());
        self.roots
            .controls
            .load((coordinator.root().id(), profiles), &servers);
        self.settings = Some(settings.clone());
        self.last_persisted = previously_saved.then(|| settings.clone());
        self.servers = servers;
        self.lsp = Some(lsp);
        self.workspace_load.restore_view = true;
        self.workspace_load.opening = false;
        self.restore_panels(&settings);
        self.coordinator = Some(coordinator);
        self.attach_roots(additional, cx);
    }

    pub(crate) fn subscribe_primary(&mut self, cx: &mut Context<'_, Self>) {
        let Some(coordinator) = &self.coordinator else {
            return;
        };
        let mut snapshots = coordinator.subscribe();
        let branch = self.history.live_branch.clone();
        self.snapshot_task = Some(cx.spawn(async move |view, cx| {
            let mut last_terminal = None;
            let mut cache = super::runtime::SourceCache::new();
            loop {
                let snapshot = snapshots.borrow_and_update().clone();
                let prepare = match view.update(cx, |view, cx| {
                    view.indexing_completed(&snapshot, cx);
                    view.accept_snapshot(&snapshot, cx)
                }) {
                    Ok(prepare) => prepare,
                    Err(error) => {
                        tracing::debug!(%error, "snapshot subscription belongs to a closed view");
                        break;
                    }
                };
                if prepare_snapshot_for_operation(&mut last_terminal, &snapshot) || prepare {
                    let pending = Arc::clone(&snapshot);
                    let base = branch.clone();
                    let (prepared, next_cache) = cx
                        .background_spawn(async move {
                            let result = prepare_live(&pending, base.as_ref(), Some(&mut cache));
                            (result, cache)
                        })
                        .await;
                    cache = next_cache;
                    let stale = {
                        let latest = snapshots.borrow();
                        latest.root_revision() != snapshot.root_revision()
                            || !Arc::ptr_eq(latest.inventory(), snapshot.inventory())
                                && !snapshot.inventory().is_empty()
                    };
                    if stale {
                        continue;
                    }
                    match view.update(cx, |view, cx| view.apply_prepared(prepared, cx)) {
                        Ok(()) => {}
                        Err(error) => {
                            tracing::debug!(%error, "prepared snapshot belongs to a closed view");
                            break;
                        }
                    }
                }
                if snapshots.changed().await.is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn rescan(&mut self, cx: &mut Context<'_, Self>) {
        let Some(settings) = self.settings.as_ref() else {
            self.error = Some("Open a folder before rescanning".into());
            cx.notify();
            return;
        };
        let ids: Vec<_> = settings
            .roots()
            .iter()
            .map(codeview_persistence::WorkspaceRoot::id)
            .collect();
        for id in ids {
            self.retry_root(id, cx);
        }
    }

    pub(super) fn cancel(&self, cx: &mut Context<'_, Self>) {
        if let Some(settings) = &self.settings {
            for root in settings.roots() {
                self.cancel_root(root.id(), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn set_mode(&self, mode: CanvasMode, cx: &mut Context<'_, Self>) {
        self.canvas
            .update(cx, |canvas, cx| canvas.set_mode(mode, cx));
    }

    fn fail_open(&mut self, error: String, cx: &mut Context<'_, Self>) {
        self.workspace_load.opening = false;
        self.error = Some(error.clone().into());
        self.canvas
            .update(cx, |canvas, cx| canvas.set_error(error, cx));
        cx.notify();
    }
}

pub(super) fn prepare_snapshot_for_operation(
    last_terminal: &mut Option<codeview_model::OperationId>,
    snapshot: &codeview_workspace::RevisionSnapshot,
) -> bool {
    let status = snapshot.status();
    if matches!(
        status,
        codeview_workspace::WorkspaceStatus::Ready { .. }
            | codeview_workspace::WorkspaceStatus::Partial { .. }
    ) && *last_terminal != Some(status.operation_id())
    {
        // HEAD может измениться, даже если Rescan не изменил ревизию исходников.
        *last_terminal = Some(status.operation_id());
        return true;
    }
    false
}

fn update_open_error(view: &WeakEntity<CodeView>, cx: &mut AsyncApp, error: String) {
    if let Err(update_error) = view.update(cx, |view, cx| view.fail_open(error, cx)) {
        tracing::debug!(%update_error, "open error belongs to a closed view");
    }
}
