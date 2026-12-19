use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use anyhow::{Context as _, ensure};
use codeview_lsp::{Language, LaunchProfile, LspClient, QueryOutcome};
use codeview_model::{FileId, RootId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use tokio::sync::Mutex;

use super::{LspWorkspace, PreparedDocument, language_for};
use crate::app::git_lines::history::materialize_commit;

const DIFF_SIDES: usize = 2;

#[derive(Debug)]
pub(in crate::app) struct HistoricalProject {
    root: RootId,
    commit: Arc<str>,
    servers: Mutex<BTreeMap<Language, HistoricalServer>>,
    scratch: Scratch,
}

#[derive(Debug)]
struct HistoricalServer {
    profile: LaunchProfile,
    workspace: LspWorkspace,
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
        (root, commit): (WorkspaceRoot, Arc<str>),
        (file, expected_text): (&FileId, &str),
    ) -> anyhow::Result<HistoricalDocument> {
        ensure!(
            root.id() == self.root && file.root() == self.root,
            "Файл принадлежит другому корню"
        );
        let language = language_for(file).context("Для файла нет языкового сервера")?;
        let profile = self.client.launch_profile(self.root, language).await?;
        let project = self.historical_project(root, commit).await?;
        let text = project.read(file).await?;
        ensure!(text == expected_text, "Текст diff не совпадает с коммитом");
        let document = project.prepare((file, &text), profile).await?;
        Ok(HistoricalDocument { document, project })
    }

    async fn historical_project(
        &self,
        root: WorkspaceRoot,
        commit: Arc<str>,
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
    pub(in crate::app) fn commit(&self) -> &str {
        &self.commit
    }

    fn load(root: &WorkspaceRoot, commit: Arc<str>) -> anyhow::Result<Self> {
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

    async fn prepare(
        &self,
        (file, text): (&FileId, &str),
        profile: LaunchProfile,
    ) -> anyhow::Result<PreparedDocument> {
        let language = profile.language();
        let mut servers = self.servers.lock().await;
        let replace = servers
            .get(&language)
            .is_none_or(|server| server.profile != profile);
        if replace {
            let client = LspClient::new()
                .with_cache_dir(self.scratch.path.clone())
                .with_profile(profile.clone());
            let workspace = LspWorkspace::with_client(self.root, self.tree(), client).await?;
            servers.insert(language, HistoricalServer { profile, workspace });
        }
        let server = servers.get(&language).context("Нет сессии коммита")?;
        let (document, _) = server
            .workspace
            .prepare((file, text), RootRevision::INITIAL)
            .await?;
        drop(servers);
        Ok(document)
    }
}
