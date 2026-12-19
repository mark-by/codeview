use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use codeview_lsp::{Language, LaunchProfile, LspClient, LspError, ServerState};
use codeview_model::RootId;
use tokio::sync::{Mutex, MutexGuard};

use super::{Documents, LanguageBindings, LspWorkspace};

impl LspWorkspace {
    #[cfg(test)]
    pub(crate) async fn open(
        root: RootId,
        path: PathBuf,
        cache_dir: &Path,
    ) -> anyhow::Result<Self> {
        Self::open_configured((root, path), cache_dir, BTreeMap::new()).await
    }

    #[cfg(test)]
    pub(crate) async fn open_configured(
        project: (RootId, PathBuf),
        cache_dir: &Path,
        executables: BTreeMap<Language, PathBuf>,
    ) -> anyhow::Result<Self> {
        Self::open_profiles(project, cache_dir, (executables, None)).await
    }

    pub(crate) async fn open_profiles(
        (root, path): (RootId, PathBuf),
        cache_dir: &Path,
        (executables, dotnet): (BTreeMap<Language, PathBuf>, Option<PathBuf>),
    ) -> anyhow::Result<Self> {
        let mut client = LspClient::new().with_cache_dir(cache_dir.to_owned());
        if dotnet.is_some() && !executables.contains_key(&Language::CSharp) {
            client = client.with_profile(
                LaunchProfile::standard(Language::CSharp).with_dotnet(dotnet.clone()),
            );
        }
        for (language, program) in executables {
            anyhow::ensure!(
                program.is_absolute(),
                "Сохранённый путь к серверу должен быть абсолютным"
            );
            let profile = LaunchProfile::local(language, program)?.with_dotnet(dotnet.clone());
            client = client.with_profile(profile);
        }
        Self::with_client(root, path, client).await
    }

    pub(crate) async fn with_client(
        root: RootId,
        path: PathBuf,
        client: LspClient,
    ) -> anyhow::Result<Self> {
        client.register_root(root, path).await?;
        let languages = client
            .languages()
            .map(|language| (language, Mutex::default()))
            .collect();
        Ok(Self {
            root,
            client,
            languages,
            history: Mutex::default(),
        })
    }

    pub(crate) async fn verify(language: Language, program: PathBuf) -> anyhow::Result<PathBuf> {
        let program = match (program.strip_prefix("~"), std::env::var_os("HOME")) {
            (Ok(relative), Some(home)) => PathBuf::from(home).join(relative),
            _ => program,
        };
        let profile = LaunchProfile::local(language, program)?;
        profile.verify().await.map_err(|error| {
            anyhow::anyhow!(
                "Cannot run {}. Check the path and execute permission. ({error})",
                profile.program().display()
            )
        })
    }

    pub(crate) async fn state(&self, language: Language) -> Result<ServerState, LspError> {
        self.client.state(self.root, language).await
    }

    pub(crate) async fn start(&self, language: Language) -> anyhow::Result<()> {
        let _bindings = self.bindings(language).await?;
        self.client.connect(self.root, language).await?;
        Ok(())
    }

    pub(crate) async fn restart(&self, language: Language) -> anyhow::Result<()> {
        let _bindings = self.stop(language).await?;
        self.client.connect(self.root, language).await?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) async fn replace(
        &self,
        language: Language,
        executable: PathBuf,
    ) -> anyhow::Result<()> {
        self.replace_profile(LaunchProfile::local(language, executable)?)
            .await
    }

    pub(crate) async fn replace_profile(&self, profile: LaunchProfile) -> anyhow::Result<()> {
        let mut bindings = self.bindings(profile.language()).await?;
        self.client.replace_profile(self.root, profile).await?;
        bindings.open.clear();
        drop(bindings);
        Ok(())
    }

    pub(crate) async fn set_next_profile(&self, profile: LaunchProfile) -> Result<(), LspError> {
        self.client.set_next_profile(self.root, profile).await
    }

    pub(crate) async fn set_next_dotnet(&self, dotnet: Option<PathBuf>) -> Result<(), LspError> {
        self.client.set_next_dotnet(self.root, dotnet).await
    }

    pub(crate) async fn shutdown(&self, language: Language) -> Result<(), LspError> {
        drop(self.stop(language).await?);
        Ok(())
    }

    // При перезапуске не отдаём блокировку до завершения нового initialize.
    async fn stop(&self, language: Language) -> Result<MutexGuard<'_, LanguageBindings>, LspError> {
        let mut bindings = self.bindings(language).await?;
        let live = self.stop_client(language, &mut bindings.open).await;
        let historical = bindings.historical.stop().await;
        live.and(historical)?;
        Ok(bindings)
    }

    pub(super) async fn stop_client(
        &self,
        language: Language,
        documents: &mut Documents,
    ) -> Result<(), LspError> {
        documents.clear();
        self.client.shutdown(self.root, language).await
    }
}
