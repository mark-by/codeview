use std::path::{Path, PathBuf};

use codeview_persistence::{RecentWorkspace, WorkspaceSettings, WorkspaceStore};
use gpui_kit::{AppContext as _, Context, PathPromptOptions};

use crate::app::{runtime::start_workspace, shell::CodeView, welcome::RecentProject};

enum RecentChange {
    Read,
    Remember(RecentWorkspace),
    Forget(PathBuf),
}

impl CodeView {
    pub(crate) fn refresh_recent(&mut self, cx: &mut Context<'_, Self>) {
        self.update_recent(RecentChange::Read, cx);
    }

    pub(super) fn remember_folder(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        self.update_recent(RecentChange::Remember(RecentWorkspace::folder(path)), cx);
    }

    pub(crate) fn is_root_open(&self, path: &Path) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.roots().iter().any(|root| root.path() == path))
    }

    pub(crate) fn forget_recent(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        self.update_recent(RecentChange::Forget(path), cx);
    }

    fn update_recent(&mut self, change: RecentChange, cx: &mut Context<'_, Self>) {
        let directories = self.runtime.directories();
        let written = if matches!(&change, RecentChange::Forget(_)) {
            match self.runtime.write_barrier() {
                Ok(written) => Some(written),
                Err(error) => {
                    self.root_error(&error, cx);
                    return;
                }
            }
        } else {
            None
        };
        let previous = self.roots.recent.take();
        self.roots.recent = Some(cx.spawn(async move |owner, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let result = async {
                if let Some(written) = written {
                    written.await?;
                }
                let entries = cx
                    .background_spawn(async move {
                        let store = WorkspaceStore::open(&directories)?;
                        match change {
                            RecentChange::Read => {}
                            RecentChange::Remember(entry) => store.remember(&entry)?,
                            RecentChange::Forget(path) => store.forget(&path)?,
                        }
                        store.load_recent()
                    })
                    .await?;
                Ok::<_, anyhow::Error>(entries)
            }
            .await;
            if let Err(error) = owner.update(cx, |view, cx| {
                match result {
                    Ok(entries) => {
                        view.recent_projects = entries.iter().map(recent_project).collect();
                    }
                    Err(error) => view.root_error(&error, cx),
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до обновления истории");
            }
        }));
    }

    pub(crate) fn open_recent(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        let workspace = self
            .recent_projects
            .iter()
            .any(|entry| entry.path == path && entry.folder_count.is_some());
        if workspace {
            self.open_workspace_file(path, cx);
        } else {
            self.open_root(Some(path), cx);
        }
    }

    pub(crate) fn choose_workspace_path(folder: bool, cx: &Context<'_, Self>) {
        let prompt = if folder {
            "Add folder"
        } else {
            "Open workspace"
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            directories: folder,
            files: !folder,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |owner, cx| {
            let result = paths
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if let Err(error) = owner.update(cx, |view, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        if folder {
                            view.add_folder(path, cx);
                        } else {
                            view.open_workspace_file(path, cx);
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => view.root_error(&error, cx),
            }) {
                tracing::debug!(%error, "Окно закрыто до выбора пути");
            }
        })
        .detach();
    }

    pub(crate) fn choose_save_path(&self, cx: &Context<'_, Self>) {
        let Some(settings) = &self.settings else {
            return;
        };
        let root = settings.root().path();
        let path =
            cx.prompt_for_new_path(root.parent().unwrap_or(root), Some("Workspace.codeview"));
        cx.spawn(async move |owner, cx| {
            let result = path
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if let Err(error) = owner.update(cx, |view, cx| match result {
                Ok(Some(path)) => view.save_workspace_file(path, cx),
                Ok(None) => {}
                Err(error) => view.root_error(&error, cx),
            }) {
                tracing::debug!(%error, "Окно закрыто до выбора файла");
            }
        })
        .detach();
    }

    pub(crate) fn save_workspace_file(&self, path: PathBuf, cx: &Context<'_, Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_spawn(async move {
                    settings.save_file(&path)?;
                    Ok::<_, anyhow::Error>(RecentWorkspace::workspace(path, settings.roots().len()))
                })
                .await;
            if let Err(error) = owner.update(cx, |view, cx| match result {
                Ok(entry) => view.update_recent(RecentChange::Remember(entry), cx),
                Err(error) => view.root_error(&error, cx),
            }) {
                tracing::debug!(%error, "Окно закрыто до сохранения рабочей области");
            }
        })
        .detach();
    }

    pub(crate) fn open_workspace_file(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        let directories = self.runtime.directories();
        let written = match self.runtime.write_barrier() {
            Ok(written) => written,
            Err(error) => return self.root_error(&error, cx),
        };
        let worker = self.runtime.spawn(async move {
            written.await?;
            let mut settings = WorkspaceSettings::load_file(&path)?;
            WorkspaceStore::open(&directories)?.restore_project_trees(&mut settings)?;
            let entry = RecentWorkspace::workspace(path, settings.roots().len());
            let session = start_workspace(settings, &directories, true).await?;
            Ok::<_, anyhow::Error>((session, entry))
        });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => return self.root_error(&error, cx),
        };
        self.workspace_load.opening = true;
        let preferences_applied = self.workspace_load.wait_for_preferences();
        self.open_task = Some(cx.spawn(async move |owner, cx| {
            let result = worker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if !preferences_applied.await {
                return;
            }
            if let Err(error) = owner.update(cx, |view, cx| {
                view.workspace_load.opening = false;
                match result {
                    Ok((session, entry)) => {
                        view.prepared_revision = None;
                        view.symbols.clear();
                        view.quick = crate::app::searching::quick::QuickOpen::default();
                        view.outline = None;
                        if let Err(error) = view.runtime.persist(session.settings.clone()) {
                            view.root_error(&error, cx);
                        }
                        view.attach(session, cx);
                        view.update_recent(RecentChange::Remember(entry), cx);
                    }
                    Err(error) => view.root_error(&error, cx),
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до открытия рабочей области");
            }
        }));
        cx.notify();
    }
}

fn recent_project(entry: &RecentWorkspace) -> RecentProject {
    let path = entry.path();
    let title = if entry.root_count().is_some() {
        path.file_stem()
    } else {
        path.file_name()
    }
    .unwrap_or(path.as_os_str())
    .to_string_lossy()
    .into_owned();
    RecentProject {
        path: path.to_owned(),
        title,
        folder_count: entry.root_count(),
    }
}
