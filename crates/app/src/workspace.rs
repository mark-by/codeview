use std::{path::PathBuf, sync::Arc};

use codeview_canvas::{CanvasMode, CanvasStatus};
use gpui_kit::{AppContext, AsyncApp, Context, PathPromptOptions, WeakEntity};

use super::{
    runtime::{OpenedWorkspace, prepare_snapshot},
    shell::CodeView,
};

impl CodeView {
    pub(super) fn pick_root(&mut self, window: &gpui_kit::Window, cx: &mut Context<'_, Self>) {
        let window = window.window_handle();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open a local project".into()),
        });
        self._open_task = Some(cx.spawn(async move |view, cx| {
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
        }));
    }

    pub(super) fn open_root(&mut self, root: Option<PathBuf>, cx: &mut Context<'_, Self>) {
        self._snapshot_task = None;
        if let Some(coordinator) = self.coordinator.take() {
            coordinator.cancel_current();
            if let Ok(coordinator) = Arc::try_unwrap(coordinator) {
                let worker = self.runtime.spawn(async move {
                    if let Err(error) = coordinator.shutdown().await {
                        tracing::warn!(%error, "previous workspace shutdown failed");
                    }
                });
                if let Err(error) = worker {
                    self.error = Some(error.into());
                }
            }
        }
        self.opening = true;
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
        self.quick = Default::default();
        self.outline = None;
        self.code_search.reset();
        self.searched_file = None;
        self.search_message = None;
        self.file_results.clear();
        self.error = None;
        self.canvas.update(cx, |canvas, cx| {
            canvas.set_status(CanvasStatus::Loading, cx)
        });
        let receiver = match self.runtime.open(root) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.fail_open(error, cx);
                return;
            }
        };
        self._open_task = Some(cx.spawn(async move |view, cx| match receiver.await {
            Ok(Ok(Some(opened))) => {
                if let Err(error) = view.update(cx, |view, cx| view.attach(opened, cx)) {
                    tracing::debug!(%error, "opened workspace belongs to a closed view");
                }
            }
            Ok(Ok(None)) => {
                if let Err(error) = view.update(cx, |view, cx| {
                    view.opening = false;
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

    fn attach(&mut self, opened: OpenedWorkspace, cx: &mut Context<'_, Self>) {
        let OpenedWorkspace {
            coordinator,
            settings,
            previously_saved,
            servers,
            lsp,
        } = opened;
        self.snapshot = Some(coordinator.snapshot());
        self.settings = Some(settings.clone());
        self.last_persisted = previously_saved.then(|| settings.clone());
        self.servers = servers;
        self.lsp = Some(lsp);
        self.restore_view = true;
        self.opening = false;
        self.restore_panels(&settings);
        let mut snapshots = coordinator.subscribe();
        self.coordinator = Some(coordinator);
        self._snapshot_task = Some(cx.spawn(async move |view, cx| {
            let mut last_terminal = None;
            loop {
                let snapshot = snapshots.borrow_and_update().clone();
                let prepare = match view.update(cx, |view, cx| view.accept_snapshot(&snapshot, cx))
                {
                    Ok(prepare) => prepare,
                    Err(error) => {
                        tracing::debug!(%error, "snapshot subscription belongs to a closed view");
                        break;
                    }
                };
                if prepare_snapshot_for_operation(&mut last_terminal, &snapshot) || prepare {
                    let pending = snapshot.clone();
                    let prepared = cx
                        .background_spawn(async move { prepare_snapshot(&pending) })
                        .await;
                    if {
                        let latest = snapshots.borrow();
                        latest.root_revision() != snapshot.root_revision()
                            || !Arc::ptr_eq(latest.inventory(), snapshot.inventory())
                                && !snapshot.inventory().is_empty()
                    } {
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
        let Some(coordinator) = self.coordinator.clone() else {
            self.error = Some("Open a folder before rescanning".into());
            cx.notify();
            return;
        };
        let worker = match self
            .runtime
            .spawn(async move { coordinator.rescan().await })
        {
            Ok(worker) => worker,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        self._open_task = Some(cx.spawn(async move |view, cx| {
            let error = match worker.await {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => Some(error.to_string()),
                Err(error) => Some(error.to_string()),
            };
            if let Some(error) = error {
                update_open_error(&view, cx, error);
            }
        }));
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(coordinator) = &self.coordinator {
            coordinator.cancel_current();
        }
        cx.notify();
    }

    pub(super) fn set_mode(&mut self, mode: CanvasMode, cx: &mut Context<'_, Self>) {
        self.canvas
            .update(cx, |canvas, cx| canvas.set_mode(mode, cx));
    }

    fn fail_open(&mut self, error: String, cx: &mut Context<'_, Self>) {
        self.opening = false;
        self.error = Some(error.clone().into());
        self.canvas
            .update(cx, |canvas, cx| canvas.set_error(error, cx));
        cx.notify();
    }
}

pub(crate) fn prepare_snapshot_for_operation(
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
