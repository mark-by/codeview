use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use codeview_lsp::{Language, LaunchProfile, LspClient, LspError, ServerState};
use codeview_model::RootId;
use tokio::sync::{Mutex, MutexGuard};

use super::{Documents, LspWorkspace};

impl LspWorkspace {
    #[cfg(test)]
    pub(crate) async fn open(
        root: RootId,
        path: PathBuf,
        cache_dir: &Path,
    ) -> anyhow::Result<Self> {
        Self::open_configured((root, path), cache_dir, BTreeMap::new()).await
    }

    pub(crate) async fn open_configured(
        (root, path): (RootId, PathBuf),
        cache_dir: &Path,
        executables: BTreeMap<Language, PathBuf>,
    ) -> anyhow::Result<Self> {
        let mut client = LspClient::new().with_cache_dir(cache_dir.to_owned());
        for (language, program) in executables {
            anyhow::ensure!(
                program.is_absolute(),
                "Сохранённый путь к серверу должен быть абсолютным"
            );
            client = client.with_profile(LaunchProfile::local(language, program)?);
        }
        Self::with_client(root, path, client).await
    }

    pub(crate) async fn with_client(
        root: RootId,
        path: PathBuf,
        client: LspClient,
    ) -> anyhow::Result<Self> {
        client.register_root(root, path).await?;
        let documents = client
            .languages()
            .map(|language| (language, Mutex::default()))
            .collect();
        Ok(Self {
            root,
            client,
            documents,
        })
    }

    pub(crate) async fn verify(language: Language, program: PathBuf) -> anyhow::Result<PathBuf> {
        Ok(LaunchProfile::local(language, program)?.verify().await?)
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

    pub(crate) async fn replace(
        &self,
        language: Language,
        executable: PathBuf,
    ) -> anyhow::Result<()> {
        let mut documents = self.bindings(language).await?;
        self.client
            .replace((self.root, language), executable)
            .await?;
        documents.clear();
        drop(documents);
        Ok(())
    }

    pub(crate) async fn shutdown(&self, language: Language) -> Result<(), LspError> {
        drop(self.stop(language).await?);
        Ok(())
    }

    // При перезапуске не отдаём блокировку до завершения нового initialize.
    async fn stop(&self, language: Language) -> Result<MutexGuard<'_, Documents>, LspError> {
        let mut documents = self.bindings(language).await?;
        documents.clear();
        self.client.shutdown(self.root, language).await?;
        Ok(documents)
    }
}
