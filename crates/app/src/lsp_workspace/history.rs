use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Weak},
};

use anyhow::{Context as _, ensure};
use codeview_lsp::{Language, LaunchProfile, LspClient, LspError, QueryOutcome};
use codeview_model::{FileId, RootId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use tokio::sync::Mutex;

use super::{LspWorkspace, PreparedDocument, language_for};
use crate::app::git_lines::{GitOid, history::materialize_commit};

const DIFF_SIDES: usize = 2;

#[derive(Debug)]
pub(in crate::app) struct HistoricalProject {
    root: RootId,
    commit: GitOid,
    servers: Mutex<BTreeMap<Language, Arc<HistoricalServer>>>,
    scratch: Scratch,
}

#[derive(Debug)]
struct HistoricalServer {
    profile: LaunchProfile,
    workspace: LspWorkspace,
}

// Ответ LSP может удерживать сервер после вытеснения проекта из кэша снимков.
#[derive(Debug, Default)]
pub(super) struct HistoricalServers(Vec<Weak<HistoricalServer>>);

impl HistoricalServers {
    fn track(&mut self, server: &Arc<HistoricalServer>) {
        self.0.retain(|server| server.strong_count() != 0);
        self.0.push(Arc::downgrade(server));
    }

    pub(super) async fn stop(&self) -> Result<(), LspError> {
        let mut result = Ok(());
        for server in self.0.iter().filter_map(Weak::upgrade) {
            result = result.and(server.stop().await);
        }
        result
    }
}

impl HistoricalServer {
    async fn stop(&self) -> Result<(), LspError> {
        let language = self.profile.language();
        let mut bindings = self.workspace.bindings(language).await?;
        self.workspace
            .stop_client(language, &mut bindings.open)
            .await
    }
}

#[derive(Debug)]
struct Scratch {
    path: PathBuf,
    temporary_root: PathBuf,
    directory: Option<tempfile::TempDir>,
}

impl Drop for HistoricalProject {
    fn drop(&mut self) {
        if let Some(directory) = self.scratch.directory.take() {
            // При закрытии окна runtime может завершиться раньше языковых сессий.
            let path = directory.keep();
            let servers = std::mem::take(self.servers.get_mut());
            let result = std::thread::Builder::new()
                .name("codeview-history-cleanup".into())
                .spawn(move || {
                    // Сессии также могут владеть временными каталогами сборки.
                    drop(servers);
                    if let Err(error) = std::fs::remove_dir_all(&path) {
                        tracing::warn!(%error, "Не удалось очистить снимок Git для LSP");
                    }
                });
            if let Err(error) = result {
                tracing::warn!(%error, "Не удалось запустить очистку снимка Git для LSP");
            }
        }
    }
}

pub(in crate::app) struct HistoricalDocument {
    pub(crate) document: PreparedDocument,
    pub(crate) project: Arc<HistoricalProject>,
}

impl LspWorkspace {
    pub(in crate::app) async fn prepare_historical(
        &self,
        (root, commit): (WorkspaceRoot, GitOid),
        (file, expected_text): (&FileId, &str),
    ) -> anyhow::Result<HistoricalDocument> {
        ensure!(
            root.id() == self.root && file.root() == self.root,
            "Файл принадлежит другому корню"
        );
        let language = language_for(file).context("Для файла нет языкового сервера")?;
        let mut bindings = self.bindings(language).await?;
        let profile = self.client.launch_profile(self.root, language).await?;
        let project = self.historical_project(root, commit).await?;
        let text = project.read(file).await?;
        ensure!(text == expected_text, "Текст diff не совпадает с коммитом");
        let server = project.server(profile, &mut bindings.historical).await?;
        let (document, _) = server
            .workspace
            .prepare((file, &text), RootRevision::INITIAL)
            .await?;
        drop(bindings);
        Ok(HistoricalDocument { document, project })
    }

    async fn historical_project(
        &self,
        root: WorkspaceRoot,
        commit: GitOid,
    ) -> anyhow::Result<Arc<HistoricalProject>> {
        let mut history = self.history.lock().await;
        if let Some(index) = history.iter().position(|project| project.commit == commit)
            && let Some(project) = history.remove(index)
        {
            history.push_back(Arc::clone(&project));
            return Ok(project);
        }
        let project =
            tokio::task::spawn_blocking(move || HistoricalProject::load(&root, commit)).await??;
        let project = Arc::new(project);
        if history.len() == DIFF_SIDES {
            drop(history.pop_front());
        }
        history.push_back(Arc::clone(&project));
        drop(history);
        Ok(project)
    }
}

impl HistoricalProject {
    pub(in crate::app) const fn commit(&self) -> &GitOid {
        &self.commit
    }

    fn load(root: &WorkspaceRoot, commit: GitOid) -> anyhow::Result<Self> {
        let temporary_root = std::env::temp_dir();
        let temporary = temporary_root.canonicalize()?;
        ensure!(
            !temporary.starts_with(root.path()),
            "Временная папка находится внутри рабочего корня"
        );
        let directory = tempfile::tempdir_in(temporary)?;
        let path = directory.path().to_owned();
        let tree = path.join("tree");
        std::fs::create_dir(&tree)?;
        materialize_commit(root, &commit, &tree)?;
        let scratch = Scratch {
            path,
            temporary_root,
            directory: Some(directory),
        };
        Ok(Self {
            root: root.id(),
            commit,
            servers: Mutex::default(),
            scratch,
        })
    }

    pub(in crate::app) async fn read(&self, file: &FileId) -> anyhow::Result<String> {
        ensure!(file.root() == self.root, "Файл принадлежит другому корню");
        let path = file.path().resolve(&self.tree());
        Ok(tokio::fs::read_to_string(path).await?)
    }

    fn tree(&self) -> PathBuf {
        self.scratch.path.join("tree")
    }

    pub(crate) fn clean_locations(&self, outcome: &mut QueryOutcome) {
        if let Some(physical_parent) = self.scratch.path.parent() {
            outcome.omit_external_files_in(physical_parent);
            if physical_parent != self.scratch.temporary_root {
                outcome.omit_external_files_in(&self.scratch.temporary_root);
            }
        }
    }

    async fn server(
        &self,
        profile: LaunchProfile,
        historical: &mut HistoricalServers,
    ) -> anyhow::Result<Arc<HistoricalServer>> {
        let language = profile.language();
        let mut servers = self.servers.lock().await;
        let previous = servers.get(&language);
        if let Some(server) = previous.filter(|server| server.profile == profile) {
            return Ok(Arc::clone(server));
        }
        let client = LspClient::new()
            .with_cache_dir(self.scratch.path.clone())
            .with_profile(profile.clone());
        let workspace = LspWorkspace::with_client(self.root, self.tree(), client).await?;
        if let Some(previous) = previous {
            previous.stop().await?;
        }
        let server = Arc::new(HistoricalServer { profile, workspace });
        historical.track(&server);
        servers.insert(language, Arc::clone(&server));
        drop(servers);
        Ok(server)
    }
}
