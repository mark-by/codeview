use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use codeview_graph::StaticGraph;
use codeview_lsp::{ChangeDocument, Language, LspClient, OpenDocument, ServerSession, ServerState};
use codeview_model::{DocumentRevision, FileId, RootId, RootRevision};
use codeview_workspace::RevisionSnapshot;
use tokio::sync::Mutex;

struct DocumentInput<'a> {
    file: &'a FileId,
    bytes: &'a [u8],
    revision: DocumentRevision,
    root: RootRevision,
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
    documents: Mutex<BTreeMap<(Language, FileId), PreparedDocument>>,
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

    fn revision_for(&self, snapshot: &RevisionSnapshot) -> anyhow::Result<RootRevision> {
        snapshot
            .root_revision_for(self.root)
            .ok_or_else(|| anyhow::anyhow!("Снимок не содержит корень языкового сервера"))
    }

    pub(crate) async fn prepare_selection(
        &self,
        (file, text): (&FileId, Arc<str>),
        (snapshot, graph): (&RevisionSnapshot, &StaticGraph),
    ) -> anyhow::Result<(PreparedDocument, RootRevision)> {
        let revision = self.revision_for(snapshot)?;
        let prepared = self.prepare_document(file.clone(), text, revision).await?;
        if matches!(
            prepared.session.language(),
            Language::Python | Language::JavaScript | Language::TypeScript
        ) {
            self.open_importers((&prepared.session, file), (snapshot, graph, revision))
                .await?;
        }
        Ok((prepared, revision))
    }

    // До первого запроса сервер должен видеть файлы, которые импортируют модуль.
    // Места вызовов определяет только LSP.
    async fn open_importers(
        &self,
        (session, file): (&ServerSession, &FileId),
        (snapshot, graph, revision): (&RevisionSnapshot, &StaticGraph, RootRevision),
    ) -> anyhow::Result<()> {
        for edge in graph.dependents(file) {
            let caller = edge.source();
            let compatible = match session.language() {
                Language::Python => language_for(caller) == Some(Language::Python),
                _ => Language::ecma(caller.path().as_str()).is_some(),
            };
            if caller.root() != self.root || !compatible {
                continue;
            }
            let Some(source) = snapshot.source().get_file(caller) else {
                continue;
            };
            let input = DocumentInput {
                file: caller,
                bytes: source.content(),
                revision: source.revision(),
                root: revision,
            };
            self.bind(session, input).await?;
        }
        Ok(())
    }

    pub(crate) async fn prepare_document(
        &self,
        file: FileId,
        text: Arc<str>,
        root_revision: RootRevision,
    ) -> anyhow::Result<PreparedDocument> {
        anyhow::ensure!(file.root() == self.root, "Файл принадлежит другому корню");
        let language = language_for(&file)
            .ok_or_else(|| anyhow::anyhow!("No language server for {}", file.path().as_str()))?;
        self.update_revision(root_revision)?;
        let session = self.client.connect(self.root, language).await?;
        let revision = DocumentRevision::from_content(text.as_bytes());
        let input = DocumentInput {
            file: &file,
            bytes: text.as_bytes(),
            revision,
            root: root_revision,
        };
        self.bind(&session, input).await?;
        Ok(PreparedDocument { session, revision })
    }

    async fn bind(&self, session: &ServerSession, input: DocumentInput<'_>) -> anyhow::Result<()> {
        let DocumentInput {
            file,
            bytes,
            revision,
            root,
        } = input;
        let mut documents = self.documents.lock().await;
        let key = (session.language(), file.clone());
        let current = documents.get(&key);
        if current.is_some_and(|binding| binding.revision == revision) {
            return Ok(());
        }
        let text = std::str::from_utf8(bytes)?.to_owned();
        let confirmed = if current.is_some() {
            session
                .change(ChangeDocument::new(file.clone(), text, root))
                .await?
        } else {
            session
                .open(OpenDocument::new(file.clone(), text, root))
                .await?
        };
        debug_assert_eq!(confirmed.revision(), revision);
        documents.insert(
            key,
            PreparedDocument {
                session: session.clone(),
                revision,
            },
        );
        Ok(())
    }

    pub(crate) async fn synchronize(&self, snapshot: &RevisionSnapshot) -> anyhow::Result<()> {
        let revision = self.revision_for(snapshot)?;
        self.update_revision(revision)?;
        let mut documents = self.documents.lock().await;
        let open_files: Vec<_> = documents.keys().cloned().collect();
        for key in open_files {
            let file = &key.1;
            let Some(binding) = documents.get_mut(&key) else {
                continue;
            };
            let Some(source) = snapshot.source().get_file(file) else {
                binding.session.close(file).await?;
                documents.remove(&key);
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
                .change(ChangeDocument::new(file.clone(), text.to_owned(), revision))
                .await?;
            binding.revision = confirmed.revision();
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
    } else {
        Language::ecma(path)
    }
}
