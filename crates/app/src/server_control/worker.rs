use std::{path::PathBuf, sync::Arc};

use codeview_lsp::{Language, LaunchProfile, LspClient, ServerState};
use codeview_model::RootId;
use codeview_persistence::{AppDirectories, ServerPreference, WorkspaceStore};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::{ServerAction, Stage};
use crate::app::{lsp_workspace::LspWorkspace, managed_server};

pub(super) struct Operation {
    pub(super) dotnet: Option<PathBuf>,
    pub(super) lsp: Arc<LspWorkspace>,
    pub(super) project: PathBuf,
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
}

impl Operation {
    pub(super) async fn run(mut self, action: ServerAction) -> Report {
        let result = self.execute(action).await;
        let cancelled = result.is_err() && self.cancel.is_cancelled();
        let state =
            self.lsp
                .state(self.language)
                .await
                .unwrap_or_else(|error| ServerState::Failed {
                    reason: error.to_string(),
                });
        Report {
            state,
            status: result.map_err(|error| format!("{error:#}")),
            profile: self.profile,
            cancelled,
        }
    }

    async fn execute(&mut self, action: ServerAction) -> anyhow::Result<()> {
        let language = self.language;
        match action {
            ServerAction::Start => self.lsp.start(language).await?,
            ServerAction::Restart => self.lsp.restart(language).await?,
            ServerAction::Stop => self.lsp.shutdown(language).await?,
            ServerAction::AutoStart(enabled) => {
                let mut next = self.profile.clone();
                next.auto_start = enabled;
                self.save(&next)?;
                self.profile = next;
            }
            ServerAction::Verify(program) => {
                self.configure(program, None).await?;
            }
            ServerAction::Install(package) => {
                anyhow::ensure!(
                    managed_server::Package::choices(language).contains(&package),
                    "Unsupported server package"
                );
                let target = (
                    package,
                    self.directories.application_support_dir().to_owned(),
                    self.dotnet.as_deref(),
                );
                let cancel = self.cancel.clone();
                let progress = self.progress.clone();
                let program = managed_server::install(target, cancel, progress).await?;
                self.configure(program, Some(package.name().to_owned()))
                    .await?;
            }
            ServerAction::Cancel => anyhow::bail!("No installation in progress"),
        }
        Ok(())
    }

    async fn configure(&mut self, program: PathBuf, managed: Option<String>) -> anyhow::Result<()> {
        let executable = LspWorkspace::verify(self.language, program).await?;
        let dotnet = if self.language == Language::CSharp && executable.ends_with("csharp-ls") {
            Some(
                managed_server::Dotnet::detect(self.dotnet.as_deref())
                    .await?
                    .path,
            )
        } else {
            None
        };
        let profile =
            LaunchProfile::local(self.language, executable.clone())?.with_dotnet(dotnet.clone());
        if self.lsp.state(self.language).await? != ServerState::Running {
            tokio::select! {
                () = self.cancel.cancelled() => anyhow::bail!("Installation cancelled"),
                result = probe(profile.clone()) => result?,
            }
        }
        anyhow::ensure!(!self.cancel.is_cancelled(), "Installation cancelled");
        self.lsp.replace_profile(profile).await?;
        if let Some(path) = self.dotnet.clone().filter(|_| dotnet.is_some()) {
            let sdk = ServerPreference::with_executable(path);
            WorkspaceStore::open(&self.directories)?
                .save_server(&self.project, (managed_server::Dotnet::PREFERENCE, &sdk))?;
        }
        self.profile.executable = Some(executable);
        self.profile.managed = managed;
        self.save(&self.profile)
    }

    fn save(&self, profile: &ServerPreference) -> anyhow::Result<()> {
        let store = WorkspaceStore::open(&self.directories)?;
        store.save_server(&self.project, (self.language.lsp_id(), profile))?;
        Ok(())
    }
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
