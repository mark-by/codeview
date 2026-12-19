use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Weak, mpsc},
    thread,
};

use codeview_analysis::SymbolBlock;
use codeview_canvas::SourceExcerpt;
use codeview_graph::{FolderId, StaticGraph};
use codeview_lsp::{Language, ServerState};
use codeview_model::{DocumentRevision, FileId, GraphRevision, RootRevision, TextRange};
use codeview_persistence::{
    AppDirectories, AppPreferences, ServerPreference, WorkspaceSettings, WorkspaceStore,
};
use codeview_search::SearchIndex;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};
use tokio::sync::oneshot;

use super::{git_lines, lsp_workspace::LspWorkspace};

pub(super) const LANGUAGES: [Language; 6] = [
    Language::CSharp,
    Language::Rust,
    Language::Go,
    Language::Python,
    Language::TypeScript,
    Language::JavaScript,
];

pub(super) struct OpenedWorkspace {
    pub(crate) profiles: BTreeMap<Language, ServerPreference>,
    pub(crate) additional: Vec<RootSession>,
    pub(crate) coordinator: Arc<WorkspaceCoordinator>,
    pub(crate) settings: WorkspaceSettings,
    pub(crate) previously_saved: bool,
    pub(crate) servers: BTreeMap<Language, ServerState>,
    pub(crate) lsp: Arc<LspWorkspace>,
}

pub(super) struct RootSession {
    pub(crate) profiles: BTreeMap<Language, ServerPreference>,
    pub(crate) coordinator: Arc<WorkspaceCoordinator>,
    pub(crate) servers: BTreeMap<Language, ServerState>,
    pub(crate) lsp: Arc<LspWorkspace>,
}

pub(super) struct PreparedSnapshot {
    pub(crate) removed: BTreeMap<FileId, Arc<SourceExcerpt>>,
    pub(crate) changes: crate::app::changes::Changes,
    pub(crate) trees: Vec<(
        codeview_persistence::WorkspaceRoot,
        Arc<super::file_tree::Tree>,
    )>,
    pub(crate) inventory: Arc<BTreeMap<FileId, u64>>,
    pub(crate) revision: RootRevision,
    pub(crate) graph_revision: GraphRevision,
    pub(crate) graph: Arc<StaticGraph>,
    pub(crate) sources: BTreeMap<FileId, Arc<SourceExcerpt>>,
    pub(crate) dirty_folders: BTreeSet<FolderId>,
    pub(crate) documents: BTreeMap<FileId, Arc<str>>,
    pub(crate) search: SearchIndex,
}

#[derive(Debug)]
pub(super) struct WorkspaceRuntime {
    runtime: Result<tokio::runtime::Runtime, String>,
    directories: AppDirectories,
    settings_writer: Result<SettingsWriter, String>,
}

#[derive(Debug)]
struct SettingsWriter {
    requests: Option<mpsc::Sender<SettingsWrite>>,
    worker: Option<thread::JoinHandle<()>>,
}

enum SettingsWrite {
    Save(Box<WorkspaceSettings>),
    LoadPreferences(oneshot::Sender<anyhow::Result<AppPreferences>>),
    Preferences(AppPreferences),
    Barrier(oneshot::Sender<()>),
}

impl SettingsWriter {
    fn new(directories: AppDirectories) -> std::io::Result<Self> {
        let (requests, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("codeview-settings".into())
            .spawn(move || {
                for request in receiver {
                    match request {
                        SettingsWrite::LoadPreferences(reply) => {
                            let loaded = WorkspaceStore::open(&directories)
                                .and_then(|store| store.load_preferences())
                                .map_err(anyhow::Error::from);
                            if reply.send(loaded).is_err() {
                                tracing::debug!("Окно закрыто до чтения настроек");
                            }
                        }
                        SettingsWrite::Save(settings) => {
                            let result = WorkspaceStore::open(&directories)
                                .and_then(|store| store.save(&settings));
                            if let Err(error) = result {
                                tracing::warn!(%error, "workspace settings were not saved");
                            }
                        }
                        SettingsWrite::Preferences(preferences) => {
                            let result = WorkspaceStore::open(&directories)
                                .and_then(|store| store.save_preferences(&preferences));
                            if let Err(error) = result {
                                tracing::warn!(%error, "Не удалось сохранить настройки приложения");
                            }
                        }
                        SettingsWrite::Barrier(sender) => {
                            if sender.send(()).is_err() {
                                tracing::debug!("workspace open no longer needs its write barrier");
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            requests: Some(requests),
            worker: Some(worker),
        })
    }

    fn send(&self, request: SettingsWrite) -> Result<(), String> {
        self.requests
            .as_ref()
            .ok_or_else(|| "Workspace settings writer is closed".to_owned())?
            .send(request)
            .map_err(|error| error.to_string())
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        drop(self.requests.take());
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("workspace settings writer panicked");
        }
    }
}

impl WorkspaceRuntime {
    pub(crate) fn directories(&self) -> AppDirectories {
        self.directories.clone()
    }
    pub(crate) fn new(directories: AppDirectories) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("codeview-workspace")
            .build()
            .map_err(|error| error.to_string());
        let settings_writer =
            SettingsWriter::new(directories.clone()).map_err(|error| error.to_string());
        Self {
            runtime,
            directories,
            settings_writer,
        }
    }

    pub(crate) fn write_barrier(&self) -> Result<oneshot::Receiver<()>, String> {
        let (barrier, written) = oneshot::channel();
        self.settings_writer
            .as_ref()
            .map_err(Clone::clone)?
            .send(SettingsWrite::Barrier(barrier))?;
        Ok(written)
    }

    pub(crate) fn open(
        &self,
        root: Option<PathBuf>,
    ) -> Result<oneshot::Receiver<anyhow::Result<Option<OpenedWorkspace>>>, String> {
        let runtime = self.runtime.as_ref().map_err(Clone::clone)?;
        let directories = self.directories.clone();
        let (sender, receiver) = oneshot::channel();
        let written = self.write_barrier()?;
        runtime.spawn(async move {
            let result = match written.await {
                Ok(()) => open_workspace(root, directories).await,
                Err(error) => Err(error.into()),
            };
            if sender.send(result).is_err() {
                tracing::debug!("workspace open result dropped with its closed view");
            }
        });
        Ok(receiver)
    }

    pub(crate) fn spawn<F>(&self, future: F) -> Result<tokio::task::JoinHandle<F::Output>, String>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.runtime
            .as_ref()
            .map_err(Clone::clone)
            .map(|runtime| runtime.spawn(future))
    }

    pub(crate) fn persist(&self, settings: WorkspaceSettings) -> Result<(), String> {
        self.settings_writer
            .as_ref()
            .map_err(Clone::clone)?
            .send(SettingsWrite::Save(Box::new(settings)))
    }

    pub(crate) fn load_preferences(
        &self,
    ) -> Result<oneshot::Receiver<anyhow::Result<AppPreferences>>, String> {
        let (reply, loaded) = oneshot::channel();
        self.settings_writer
            .as_ref()
            .map_err(Clone::clone)?
            .send(SettingsWrite::LoadPreferences(reply))?;
        Ok(loaded)
    }

    pub(crate) fn persist_preferences(&self, preferences: AppPreferences) -> Result<(), String> {
        self.settings_writer
            .as_ref()
            .map_err(Clone::clone)?
            .send(SettingsWrite::Preferences(preferences))
    }
}

pub(super) async fn open_workspace(
    root: Option<PathBuf>,
    directories: AppDirectories,
) -> anyhow::Result<Option<OpenedWorkspace>> {
    let store = WorkspaceStore::open(&directories)?;
    let (settings, previously_saved) = match root {
        Some(path) => {
            let path = path.canonicalize()?;
            if let Some(settings) = store.load_for_folder(&path)? {
                (settings, true)
            } else {
                let id = codeview_model::RootId::new();
                let root = codeview_persistence::WorkspaceRoot::new(id, path)?;
                let mut settings = WorkspaceSettings::new(root);
                store.restore_project_trees(&mut settings)?;
                (settings, false)
            }
        }
        None => match store.load()? {
            Some(settings) => (settings, true),
            None => return Ok(None),
        },
    };
    let opened = start_workspace(settings, &directories, previously_saved).await?;
    if !previously_saved {
        store.save(&opened.settings)?;
    }
    Ok(Some(opened))
}

pub(super) async fn start_workspace(
    settings: WorkspaceSettings,
    directories: &AppDirectories,
    previously_saved: bool,
) -> anyhow::Result<OpenedWorkspace> {
    let primary = start_root(settings.root(), directories, &settings).await?;
    let mut additional = Vec::new();
    for root in settings.roots().iter().skip(1) {
        additional.push(start_root(root, directories, &settings).await?);
    }
    Ok(OpenedWorkspace {
        profiles: primary.profiles,
        coordinator: primary.coordinator,
        settings,
        previously_saved,
        servers: primary.servers,
        lsp: primary.lsp,
        additional,
    })
}

pub(super) async fn start_root(
    root: &codeview_persistence::WorkspaceRoot,
    directories: &AppDirectories,
    settings: &WorkspaceSettings,
) -> anyhow::Result<RootSession> {
    let rules = crate::app::indexing::Rules::from_settings(settings, root.id());
    let indexing = (rules.respect_gitignore, rules.patterns);
    let coordinator =
        WorkspaceCoordinator::open_root_with_indexing(root, directories, indexing).await?;
    let path = coordinator.root().path().to_owned();
    let saved = WorkspaceStore::open(directories)?.load_servers(&path)?;
    let profiles: BTreeMap<_, _> = LANGUAGES
        .into_iter()
        .map(|language| {
            let profile = saved.get(language.lsp_id()).cloned().unwrap_or_default();
            (language, profile)
        })
        .collect();
    let executables = profiles
        .iter()
        .filter_map(|(&language, profile)| Some((language, profile.executable.clone()?)))
        .collect();
    let project = (coordinator.root().id(), path);
    let scratch_parent = std::env::temp_dir();
    let dotnet = saved
        .get(crate::app::managed_server::Dotnet::PREFERENCE)
        .and_then(|profile| profile.executable.clone());
    let lsp = Arc::new(
        LspWorkspace::open_profiles(project, &scratch_parent, (executables, dotnet)).await?,
    );
    let servers = discover_servers(&lsp).await?;
    Ok(RootSession {
        profiles,
        coordinator: Arc::new(coordinator),
        servers,
        lsp,
    })
}

async fn discover_servers(lsp: &LspWorkspace) -> anyhow::Result<BTreeMap<Language, ServerState>> {
    let mut servers = BTreeMap::new();
    for language in LANGUAGES {
        servers.insert(language, lsp.state(language).await?);
    }
    Ok(servers)
}

/// Подписка не продлевает жизнь строк после удаления документа из сцены.
pub(super) type SourceCache = BTreeMap<FileId, (DocumentRevision, Weak<SourceExcerpt>)>;

#[cfg(test)]
pub(super) fn prepare_snapshot(snapshot: &RevisionSnapshot) -> anyhow::Result<PreparedSnapshot> {
    super::snapshot::prepare_live(snapshot, None, None)
}

pub(super) const fn source_declaration(
    block: &SymbolBlock,
) -> (TextRange, TextRange, bool, Option<TextRange>) {
    (
        block.range(),
        block.name_range(),
        block.kind().is_callable(),
        block.body_range(),
    )
}

pub(super) fn prepare_comparison(
    snapshot: &RevisionSnapshot,
    mut data: git_lines::WorkingChanges,
    mut cache: Option<&mut SourceCache>,
) -> anyhow::Result<PreparedSnapshot> {
    let graph = snapshot.graph().static_graph()?;
    let dirty_folders = std::mem::take(&mut data.dirty_folders);
    let changes = crate::app::changes::Changes::new(data);
    let removed = changes
        .data
        .files
        .iter()
        .filter(|(_, change)| change.base.is_some() && change.current.is_none())
        .map(|(file, change)| {
            let source = change.decorate(SourceExcerpt::new(""));
            (file.clone(), Arc::new(source))
        })
        .collect();
    let search = crate::app::searching::prepare_index(snapshot);
    let mut documents = BTreeMap::new();
    let previous = cache.as_deref_mut().map_or_default(std::mem::take);
    let sources = snapshot
        .source()
        .files()
        .filter_map(|source| {
            let text = source.text().ok()?;
            let file = source.metadata().id().clone();
            let blocks = snapshot.symbol_blocks(&file).iter().map(source_declaration);
            let revision = source.revision();
            let mut source = previous
                .get(&file)
                .filter(|(old, _)| *old == revision)
                .and_then(|(_, excerpt)| excerpt.upgrade())
                .map_or_else(
                    || SourceExcerpt::from_document(Arc::clone(text), file.path().as_str()),
                    |excerpt| excerpt.without_annotations(),
                )
                .with_bodies(blocks);
            documents.insert(file.clone(), Arc::clone(text));
            if let Some(change) = changes.data.files.get(&file) {
                source = change.decorate(source);
            }
            let source = Arc::new(source);
            if let Some(cache) = &mut cache {
                cache.insert(file.clone(), (revision, Arc::downgrade(&source)));
            }
            Some((file, source))
        })
        .collect();
    let inventory = snapshot.inventory();
    let available = graph
        .files()
        .keys()
        .filter(|file| !inventory.contains_key(*file));
    let mut paths = BTreeMap::<_, Vec<_>>::new();
    for file in inventory.keys().chain(available) {
        paths
            .entry(file.root())
            .or_default()
            .push(file.path().clone());
    }
    let trees = snapshot
        .roots()
        .iter()
        .map(|root| {
            let paths = paths.remove(&root.id()).unwrap_or_default();
            (root.clone(), Arc::new(super::file_tree::Tree::new(paths)))
        })
        .collect();
    Ok(PreparedSnapshot {
        removed,
        changes,
        trees,
        inventory: Arc::clone(snapshot.inventory()),
        revision: snapshot.root_revision(),
        graph_revision: snapshot.graph().revision(),
        graph,
        sources,
        dirty_folders,
        documents,
        search,
    })
}
