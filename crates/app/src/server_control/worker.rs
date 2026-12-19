use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use codeview_lsp::{Language, LaunchProfile, LspClient, ServerState};
use codeview_model::RootId;
use codeview_persistence::{AppDirectories, ServerPreference, WorkspaceStore};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::{PreferenceChange, ServerAction, Stage};
use crate::app::{lsp_workspace::LspWorkspace, managed_server};

pub(super) struct Operation {
    pub(super) lsp: Option<Arc<LspWorkspace>>,
    pub(super) project: Option<PathBuf>,
    pub(super) peers: Vec<(RootId, PathBuf, Arc<LspWorkspace>)>,
    pub(super) directories: AppDirectories,
    pub(super) language: Language,
    pub(super) profile: ServerPreference,
    pub(super) cancel: CancellationToken,
    pub(super) progress: watch::Sender<Stage>,
}

pub(super) struct Report {
    pub(super) state: ServerState,
    pub(super) status: Result<(), String>,
    pub(super) profile: ServerPreference,
    pub(super) cancelled: bool,
    pub(super) updated_peers: BTreeMap<RootId, (Arc<LspWorkspace>, ServerState)>,
}

impl Operation {
    pub(super) async fn run(mut self, action: ServerAction) -> Report {
        let change = action.preference_change();
        let result = if self.cancel.is_cancelled() {
            Err(anyhow::anyhow!("Language server operation cancelled"))
        } else {
            self.execute(action).await
        };
        let cancelled = result.is_err() && self.cancel.is_cancelled();
        let updated_peers =
            if result.is_ok() && matches!(change, Some(PreferenceChange::Executable)) {
                self.update_peers().await
            } else {
                BTreeMap::new()
            };
        let state =
            match &self.lsp {
                Some(lsp) => {
                    lsp.state(self.language)
                        .await
                        .unwrap_or_else(|error| ServerState::Failed {
                            reason: error.to_string(),
                        })
                }
                None => self.profile.executable.as_ref().map_or(
                    ServerState::NotInstalled,
                    |executable| ServerState::Ready {
                        executable: executable.clone(),
                    },
                ),
            };
        Report {
            state,
            status: result.map_err(|error| format!("{error:#}")),
            profile: self.profile,
            cancelled,
            updated_peers,
        }
    }

    async fn execute(&mut self, action: ServerAction) -> anyhow::Result<()> {
        let language = self.language;
        match action {
            ServerAction::Start => self.workspace()?.start(language).await?,
            ServerAction::Restart => self.workspace()?.restart(language).await?,
            ServerAction::Stop => self.workspace()?.shutdown(language).await?,
            ServerAction::AutoStart(enabled) => {
                WorkspaceStore::open(&self.directories)?
                    .save_server_auto_start(language.lsp_id(), enabled)?;
                self.profile.auto_start = enabled;
            }
            ServerAction::Verify(program) => {
                self.configure(program, None).await?;
            }
            ServerAction::Install(package) => {
                anyhow::ensure!(
                    managed_server::Package::choices(language).contains(&package),
                    "Unsupported server package"
                );
                let dotnet = if language == Language::CSharp {
                    self.dotnet_path()?
                } else {
                    None
                };
                let target = (
                    package,
                    self.directories.application_support_dir().to_owned(),
                    dotnet.as_deref(),
                );
                let cancel = self.cancel.clone();
                let progress = self.progress.clone();
                let program = managed_server::install(target, cancel, progress).await?;
                self.configure(program, Some(package.name().to_owned()))
                    .await?;
            }
            ServerAction::ResetExecutable => self.reset_executable().await?,
            ServerAction::Cancel => anyhow::bail!("No installation in progress"),
        }
        Ok(())
    }

    fn workspace(&self) -> anyhow::Result<&LspWorkspace> {
        self.lsp
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Open a project to control its server process."))
    }

    fn dotnet_path(&self) -> anyhow::Result<Option<PathBuf>> {
        let store = WorkspaceStore::open(&self.directories)?;
        dotnet_path(&store, self.project.as_deref())
    }

    async fn configure(&mut self, program: PathBuf, managed: Option<String>) -> anyhow::Result<()> {
        let executable = LspWorkspace::verify(self.language, program).await?;
        let dotnet = if self.language == Language::CSharp && executable.ends_with("csharp-ls") {
            Some(
                managed_server::Dotnet::detect(self.dotnet_path()?.as_deref())
                    .await?
                    .path,
            )
        } else {
            None
        };
        let profile = LaunchProfile::local(self.language, executable.clone())?.with_dotnet(dotnet);
        let running = match &self.lsp {
            Some(lsp) => lsp.state(self.language).await? == ServerState::Running,
            None => false,
        };
        if !running {
            tokio::select! {
                () = self.cancel.cancelled() => anyhow::bail!("Installation cancelled"),
                result = probe(profile.clone()) => result?,
            }
        }
        anyhow::ensure!(!self.cancel.is_cancelled(), "Installation cancelled");
        if let Some(lsp) = &self.lsp {
            lsp.replace_profile(profile).await?;
        }
        let store = WorkspaceStore::open(&self.directories)?;
        let entry = Some((executable.as_path(), managed.as_deref()));
        store.save_server_executable(self.language.lsp_id(), entry)?;
        self.profile.executable = Some(executable);
        self.profile.managed = managed;
        Ok(())
    }

    async fn reset_executable(&mut self) -> anyhow::Result<()> {
        let store = WorkspaceStore::open(&self.directories)?;
        let profile = launch_profile(&store, (self.language, None), self.project.as_deref())?;
        store.save_server_executable(self.language.lsp_id(), None)?;
        if let Some(lsp) = &self.lsp {
            lsp.set_next_profile(profile).await?;
        }
        self.profile.executable = None;
        self.profile.managed = None;
        Ok(())
    }

    async fn update_peers(&self) -> BTreeMap<RootId, (Arc<LspWorkspace>, ServerState)> {
        let mut states = BTreeMap::new();
        for (root, path, lsp) in &self.peers {
            let result = async {
                let store = WorkspaceStore::open(&self.directories)?;
                let executable = self.profile.executable.clone();
                let profile = launch_profile(&store, (self.language, executable), Some(path))?;
                drop(store);
                lsp.set_next_profile(profile).await?;
                Ok::<_, anyhow::Error>(lsp.state(self.language).await?)
            }
            .await;
            match result {
                Ok(state) => {
                    states.insert(*root, (Arc::clone(lsp), state));
                }
                Err(error) => tracing::warn!(%error, "Не удалось обновить профиль LSP проекта"),
            }
        }
        states
    }
}

fn dotnet_path(
    store: &WorkspaceStore,
    project: Option<&std::path::Path>,
) -> anyhow::Result<Option<PathBuf>> {
    let mut saved = match project {
        Some(path) => store.load_servers(path)?,
        None => store.load_global_servers()?,
    };
    Ok(saved
        .remove(managed_server::Dotnet::PREFERENCE)
        .and_then(|profile| profile.executable))
}

fn launch_profile(
    store: &WorkspaceStore,
    (language, executable): (Language, Option<PathBuf>),
    project: Option<&std::path::Path>,
) -> anyhow::Result<LaunchProfile> {
    let profile = match executable {
        Some(program) => LaunchProfile::local(language, program)?,
        None => LaunchProfile::standard(language),
    };
    if language == Language::CSharp {
        return Ok(profile.with_dotnet(dotnet_path(store, project)?));
    }
    Ok(profile)
}

#[cfg(all(test, unix))]
mod tests;

// Проверяем initialize вне проекта, не запуская анализ пользовательских исходников.
async fn probe(profile: LaunchProfile) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let language = profile.language();
    let name = profile.program().display().to_string();
    let storage = tempfile::tempdir()?;
    let workspace = storage.path().join("workspace");
    let cache = storage.path().join("cache");
    tokio::fs::create_dir(&workspace).await?;
    tokio::fs::create_dir(&cache).await?;
    if language == Language::Rust {
        // rust-analyzer требует проект, а sandbox запрещает создание Cargo.lock.
        tokio::fs::create_dir(workspace.join("src")).await?;
        tokio::fs::write(workspace.join("src/lib.rs"), "").await?;
        tokio::fs::write(
            workspace.join("Cargo.toml"),
            "[package]\nname = \"codeview_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .await?;
        // Cargo 1.95 пытается дописать заголовок даже при совпадении зависимостей.
        tokio::fs::write(
            workspace.join("Cargo.lock"),
            concat!(
                "# This file is automatically @generated by Cargo.\n",
                "# It is not intended for manual editing.\n",
                "version = 4\n\n[[package]]\nname = \"codeview_probe\"\nversion = \"0.1.0\"\n",
            ),
        )
        .await?;
    }
    let client = LspClient::new().with_cache_dir(cache).with_profile(profile);
    let root = RootId::new();
    client.register_root(root, workspace).await?;
    client
        .connect(root, language)
        .await
        .with_context(|| format!("{name} could not start. Check its runtime and LSP support."))?;
    client.shutdown(root, language).await?;
    Ok(())
}
