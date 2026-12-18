use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use codeview_lsp::{Language, ServerState};
use codeview_model::{RootId, RootRevision};
use codeview_persistence::{WorkspaceRoot, WorkspaceStore};
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};
use gpui_kit::{Context, Task};

use crate::app::{
    lsp_workspace::LspWorkspace,
    runtime::{RootSession, start_root},
    shell::{CodeView, NavigationSection},
};

mod files;
mod updates;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RootAction {
    Code,
    Dependencies,
    Sync,
    Outline,
    Servers,
    Remove,
}

#[derive(Default)]
pub(super) struct RootSessions {
    pub(crate) controls: crate::app::server_control::ServerControls,
    pub(crate) pending_rules:
        BTreeMap<RootId, (codeview_model::OperationId, crate::app::indexing::Rules)>,
    additional: BTreeMap<RootId, RootSession>,
    subscriptions: Vec<Task<()>>,
    snapshots: BTreeMap<RootId, Arc<RevisionSnapshot>>,
    revision: Option<RootRevision>,
    pub(crate) expand_new: std::collections::BTreeSet<RootId>,
    recent: Option<Task<()>>,
}

impl CodeView {
    pub(crate) fn coordinator_for(&self, id: RootId) -> Option<&Arc<WorkspaceCoordinator>> {
        if self.primary_id() == Some(id) {
            self.coordinator.as_ref()
        } else {
            self.roots.additional.get(&id).map(|root| &root.coordinator)
        }
    }

    fn primary_id(&self) -> Option<RootId> {
        self.settings.as_ref().map(|settings| settings.root().id())
    }

    pub(crate) fn server_root(&self) -> Option<RootId> {
        self.server_selection.or_else(|| self.primary_id())
    }

    pub(crate) fn servers_for(&self, id: RootId) -> Option<&BTreeMap<Language, ServerState>> {
        if self.primary_id() == Some(id) {
            Some(&self.servers)
        } else {
            self.roots.additional.get(&id).map(|root| &root.servers)
        }
    }

    pub(crate) fn servers_for_mut(
        &mut self,
        id: RootId,
    ) -> Option<&mut BTreeMap<Language, ServerState>> {
        if self.primary_id() == Some(id) {
            Some(&mut self.servers)
        } else {
            self.roots
                .additional
                .get_mut(&id)
                .map(|root| &mut root.servers)
        }
    }

    pub(super) fn lsp_for(&self, id: RootId) -> Option<Arc<LspWorkspace>> {
        if self.primary_id() == Some(id) {
            self.lsp.clone()
        } else {
            self.roots
                .additional
                .get(&id)
                .map(|root| Arc::clone(&root.lsp))
        }
    }

    pub(crate) fn snapshot_for(&self, id: RootId) -> Option<Arc<RevisionSnapshot>> {
        self.roots.snapshots.get(&id).cloned().or_else(|| {
            self.snapshot
                .as_ref()
                .filter(|snapshot| snapshot.root().id() == id)
                .cloned()
        })
    }

    pub(crate) fn add_folder(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        let Some(mut settings) = self.settings.clone() else {
            self.open_root(Some(path), cx);
            return;
        };
        let directories = self.runtime.directories();
        let written = match self.runtime.write_barrier() {
            Ok(written) => written,
            Err(error) => return self.root_error(&error, cx),
        };
        let worker = self.runtime.spawn(async move {
            written.await?;
            let root = WorkspaceRoot::new(RootId::new(), path.canonicalize()?)?;
            settings.add_root(root.clone())?;
            if let Some(tree) =
                WorkspaceStore::open(&directories)?.load_project_tree(root.path())?
            {
                settings.set_file_tree_for(root.id(), tree);
            }
            let session = start_root(&root, &directories, &settings).await?;
            Ok::<_, anyhow::Error>((settings, session))
        });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => return self.root_error(&error, cx),
        };
        self.workspace_load.opening = true;
        self.open_task = Some(cx.spawn(async move |owner, cx| {
            let result = worker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if let Err(error) = owner.update(cx, |view, cx| {
                view.workspace_load.opening = false;
                match result {
                    Ok((settings, mut session)) => {
                        let id = session.coordinator.root().id();
                        view.roots.controls.attach(&mut session);
                        view.roots.additional.insert(id, session);
                        view.roots.expand_new.insert(id);
                        view.settings = Some(settings);
                        view.set_navigation(NavigationSection::Workspace, cx);
                        view.roots_changed(cx);
                    }
                    Err(error) => view.root_error(&error, cx),
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до добавления папки");
            }
        }));
        cx.notify();
    }

    pub(super) fn root_action(
        &mut self,
        (id, action): (RootId, RootAction),
        cx: &mut Context<'_, Self>,
    ) {
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        let Some(options) = settings.options_for_mut(id) else {
            return;
        };
        match action {
            RootAction::Code => options.set_show_code(!options.show_code()),
            RootAction::Dependencies => options.set_show_dependencies(!options.show_dependencies()),
            RootAction::Sync => {
                let enabled = !options.sync_changes();
                let Some(coordinator) = self.coordinator_for(id) else {
                    return;
                };
                if let Err(error) = coordinator.set_sync_changes(enabled) {
                    return self.root_error(&error, cx);
                }
                if let Some(options) = self
                    .settings
                    .as_mut()
                    .and_then(|settings| settings.options_for_mut(id))
                {
                    options.set_sync_changes(enabled);
                }
                self.view_state_changed(cx);
                cx.notify();
                return;
            }
            RootAction::Outline => {
                options.set_symbol_outline(!options.symbol_outline());
                if !options.symbol_outline() {
                    self.outline = None;
                }
                self.view_state_changed(cx);
                cx.notify();
                return;
            }
            RootAction::Servers => {
                self.server_selection = Some(id);
                cx.notify();
                return;
            }
            RootAction::Remove => return self.remove_root(id, cx),
        }
        self.apply_root_display(cx);
        self.view_state_changed(cx);
    }

    fn remove_root(&mut self, id: RootId, cx: &mut Context<'_, Self>) {
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        if !settings.remove_root(id) {
            return;
        }
        if self.server_selection == Some(id) {
            self.server_selection = None;
        }
        self.roots.snapshots.remove(&id);
        self.roots.controls.remove(id);
        self.roots.pending_rules.remove(&id);
        let old = if let Some(session) = self.roots.additional.remove(&id) {
            Some(session.coordinator)
        } else if let Some(next) = self.roots.additional.remove(&settings.root().id()) {
            self.lsp = Some(next.lsp);
            self.servers = next.servers;
            self.coordinator.replace(next.coordinator)
        } else {
            None
        };
        if let Some(old) = old {
            self.stop_root(old);
        }
        self.symbols.clear();
        self.roots_changed(cx);
    }

    pub(crate) fn root_visibility(
        &self,
        index: Option<&codeview_search::SearchIndex>,
    ) -> codeview_canvas::CanvasVisibility {
        let mut visibility =
            codeview_canvas::CanvasVisibility::from(self.files.workspace_visibility());
        if self.changes.only_changed {
            visibility.only_changed(Arc::clone(&self.changes.changed_files));
        }
        if let Some(settings) = &self.settings {
            for root in settings.roots() {
                if let Some(name) = index
                    .filter(|index| index.has_multiple_roots())
                    .and_then(|index| index.root_name(root.id()))
                {
                    visibility.set_root_name(root.id(), name);
                }
                if let Some(options) = settings.options_for(root.id()) {
                    if !options.show_code() {
                        visibility.hide_code(root.id());
                    }
                    if !options.show_dependencies() {
                        visibility.hide_dependencies(root.id());
                    }
                }
            }
        }
        visibility
    }

    pub(crate) fn apply_root_display(&self, cx: &mut Context<'_, Self>) {
        let visibility = self.root_visibility(self.search_index.as_deref());
        self.canvas
            .update(cx, |canvas, cx| canvas.set_visibility(visibility, cx));
    }

    fn roots_changed(&mut self, cx: &mut Context<'_, Self>) {
        self.history = crate::app::history::History::default();
        if let Some(settings) = self.settings.clone()
            && let Err(error) = self.runtime.persist(settings)
        {
            self.root_error(&error, cx);
        }
        self.prepared_revision = None;
        self.subscribe_roots(cx);
        cx.notify();
    }

    pub(crate) fn stop_root(&mut self, root: Arc<WorkspaceCoordinator>) {
        root.cancel_current();
        if let Ok(root) = Arc::try_unwrap(root)
            && let Err(error) = self.runtime.spawn(async move {
                if let Err(error) = root.shutdown().await {
                    tracing::warn!(%error, "Не удалось остановить наблюдение за папкой");
                }
            })
        {
            self.error = Some(error.into());
        }
    }

    pub(crate) fn clear_roots(&mut self) {
        self.notes = crate::app::notes::Notes::default();
        self.mcp.reset_authors();
        self.history = crate::app::history::History::default();
        self.snapshot_task = None;
        self.roots.subscriptions.clear();
        self.roots.snapshots.clear();
        self.roots.controls = crate::app::server_control::ServerControls::default();
        self.roots.pending_rules.clear();
        self.roots.revision = None;
        self.roots.expand_new.clear();
        self.server_selection = None;
        self.active_view = None;
        for (_, session) in std::mem::take(&mut self.roots.additional) {
            self.stop_root(session.coordinator);
        }
        if let Some(primary) = self.coordinator.take() {
            self.stop_root(primary);
        }
    }

    fn root_error(&mut self, error: &(impl ToString + ?Sized), cx: &mut Context<'_, Self>) {
        self.error = Some(error.to_string().into());
        cx.notify();
    }
}
