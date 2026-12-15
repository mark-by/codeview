use std::{path::PathBuf, sync::Arc};

use codeview_lsp::{Language, ServerState};
use codeview_persistence::{AppDirectories, ServerPreference, WorkspaceStore};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::{ServerAction, Stage};
use crate::{lsp_workspace::LspWorkspace, managed_server};

pub(super) struct Operation {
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
                anyhow::ensure!(language == Language::Python, "Unsupported server package");
                let target = (
                    package,
                    self.directories.application_support_dir().to_owned(),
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
        anyhow::ensure!(!self.cancel.is_cancelled(), "Installation cancelled");
        self.lsp.replace(self.language, executable.clone()).await?;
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
