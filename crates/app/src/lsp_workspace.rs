use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use codeview_lsp::{ChangeDocument, Language, LspClient, OpenDocument, ServerSession, ServerState};
use codeview_model::{DocumentRevision, FileId, RootId, RootRevision};
use codeview_workspace::RevisionSnapshot;
use tokio::sync::Mutex;

#[derive(Debug)]
struct DocumentBinding {
    session: ServerSession,
    revision: DocumentRevision,
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedDocument {
    session: ServerSession,
    revision: DocumentRevision,
}

impl PreparedDocument {
    pub(crate) fn session(&self) -> &ServerSession {
        &self.session
    }

    pub(crate) const fn revision(&self) -> DocumentRevision {
        self.revision
    }
}

/// Связывает live workspace revisions с ленивыми per-root LSP-сессиями.
#[derive(Debug)]
pub(crate) struct LspWorkspace {
    root: RootId,
    client: Arc<LspClient>,
    documents: Mutex<BTreeMap<FileId, DocumentBinding>>,
}

impl LspWorkspace {
    pub(crate) async fn open(
        root: RootId,
        path: PathBuf,
        cache_dir: &Path,
    ) -> anyhow::Result<Self> {
        Self::with_client(
            root,
            path,
            LspClient::new().with_cache_dir(cache_dir.to_owned()),
        )
        .await
    }

    pub(crate) async fn with_client(
        root: RootId,
        path: PathBuf,
        client: LspClient,
    ) -> anyhow::Result<Self> {
        client.register_root(root, path).await?;
        Ok(Self {
            root,
            client: Arc::new(client),
            documents: Mutex::new(BTreeMap::new()),
        })
    }

    pub(crate) async fn state(
        &self,
        language: Language,
    ) -> Result<ServerState, codeview_lsp::LspError> {
        self.client.state(self.root, language).await
    }

    pub(crate) fn update_revision(&self, revision: RootRevision) -> anyhow::Result<()> {
        self.client.update_root_revision(self.root, revision)?;
        Ok(())
    }

    pub(crate) async fn prepare_document(
        &self,
        file: FileId,
        text: Arc<str>,
        root_revision: RootRevision,
    ) -> anyhow::Result<PreparedDocument> {
        let language = language_for(&file)
            .ok_or_else(|| anyhow::anyhow!("No language server for {}", file.path().as_str()))?;
        self.update_revision(root_revision)?;
        let session = self.client.connect(self.root, language).await?;
        let mut documents = self.documents.lock().await;
        let revision = DocumentRevision::from_content(text.as_bytes());
        match documents.get(&file) {
            Some(binding) if binding.revision == revision => {}
            Some(_) => {
                let snapshot = session
                    .change(ChangeDocument::new(
                        file.clone(),
                        text.to_string(),
                        root_revision,
                    ))
                    .await?;
                debug_assert_eq!(snapshot.revision(), revision);
            }
            None => {
                let snapshot = session
                    .open(OpenDocument::new(
                        file.clone(),
                        text.to_string(),
                        root_revision,
                    ))
                    .await?;
                debug_assert_eq!(snapshot.revision(), revision);
            }
        }
        documents.insert(
            file,
            DocumentBinding {
                session: session.clone(),
                revision,
            },
        );
        Ok(PreparedDocument { session, revision })
    }

    pub(crate) async fn synchronize(&self, snapshot: &RevisionSnapshot) -> anyhow::Result<()> {
        self.update_revision(snapshot.root_revision())?;
        let mut documents = self.documents.lock().await;
        let open_files: Vec<FileId> = documents.keys().cloned().collect();
        for file in open_files {
            let Some(binding) = documents.get(&file) else {
                continue;
            };
            let Some(source) = snapshot.source().get(file.path()) else {
                binding.session.close(&file).await?;
                documents.remove(&file);
                continue;
            };
            if source.revision() == binding.revision {
                continue;
            }
            let text = std::str::from_utf8(source.content()).map_err(|error| {
                anyhow::anyhow!("{} is not UTF-8: {error}", file.path().as_str())
            })?;
            let confirmed = binding
                .session
                .change(ChangeDocument::new(
                    file.clone(),
                    text.to_owned(),
                    snapshot.root_revision(),
                ))
                .await?;
            if let Some(binding) = documents.get_mut(&file) {
                binding.revision = confirmed.revision();
            }
        }
        Ok(())
    }
    pub(crate) async fn shutdown(&self, language: Language) -> Result<(), codeview_lsp::LspError> {
        self.client.shutdown(self.root, language).await
    }
}

pub(crate) fn language_for(file: &FileId) -> Option<Language> {
    let path = file.path().as_str();
    if path.ends_with(".cs") {
        Some(Language::CSharp)
    } else if path.ends_with(".rs") {
        Some(Language::Rust)
    } else if path.ends_with(".go") {
        Some(Language::Go)
    } else if path.ends_with(".py") {
        Some(Language::Python)
    } else if path.ends_with(".ts") || path.ends_with(".tsx") {
        Some(Language::TypeScript)
    } else if path.ends_with(".js") || path.ends_with(".jsx") {
        Some(Language::JavaScript)
    } else {
        None
    }
}
