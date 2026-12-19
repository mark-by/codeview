use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use codeview_graph::StaticGraph;
use codeview_lsp::{ChangeDocument, Language, LspClient, OpenDocument, ServerSession};
use codeview_model::{DocumentRevision, FileId, RootId, RootRevision};
use codeview_workspace::RevisionSnapshot;
use tokio::sync::{Mutex, MutexGuard};

mod history;
mod lifecycle;
pub(super) use history::HistoricalProject;
#[cfg(all(test, unix))]
mod tests;

struct DocumentInput<'a> {
    file: &'a FileId,
    bytes: &'a [u8],
    revision: DocumentRevision,
    root: RootRevision,
}

#[derive(Debug, Clone)]
pub(super) struct PreparedDocument {
    session: ServerSession,
    revision: DocumentRevision,
}

impl PreparedDocument {
    pub(crate) const fn session(&self) -> &ServerSession {
        &self.session
    }

    pub(crate) const fn revision(&self) -> DocumentRevision {
        self.revision
    }
}

type Documents = BTreeMap<FileId, PreparedDocument>;

/// Связывает live workspace revisions с ленивыми per-root LSP-сессиями.
#[derive(Debug)]
pub(super) struct LspWorkspace {
    root: RootId,
    client: LspClient,
    // Одна блокировка на язык охватывает запуск, привязку файла и его импортёров.
    documents: BTreeMap<Language, Mutex<Documents>>,
    history: Mutex<VecDeque<Arc<HistoricalProject>>>,
}

impl LspWorkspace {
    async fn bindings(
        &self,
        language: Language,
    ) -> Result<MutexGuard<'_, Documents>, codeview_lsp::LspError> {
        let documents = self
            .documents
            .get(&language)
            .ok_or(codeview_lsp::LspError::NotInstalled(language))?;
        Ok(documents.lock().await)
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
        (snapshot, graph): (&RevisionSnapshot, Option<&StaticGraph>),
    ) -> anyhow::Result<(PreparedDocument, RootRevision)> {
        let revision = self.revision_for(snapshot)?;
        let (prepared, mut documents) = self.prepare((file, &text), revision).await?;
        if matches!(
            prepared.session.language(),
            Language::Python | Language::JavaScript | Language::TypeScript
        ) {
            let owned_graph;
            let graph = if let Some(graph) = graph {
                graph
            } else {
                owned_graph = snapshot.graph().static_graph()?;
                &owned_graph
            };
            Self::open_importers(
                &mut documents,
                (&prepared.session, file),
                (snapshot, graph, revision),
            )
            .await?;
        }
        Ok((prepared, revision))
    }

    // До первого запроса сервер должен видеть файлы, которые импортируют модуль.
    // Места вызовов определяет только LSP.
    async fn open_importers(
        documents: &mut Documents,
        (session, file): (&ServerSession, &FileId),
        (snapshot, graph, revision): (&RevisionSnapshot, &StaticGraph, RootRevision),
    ) -> anyhow::Result<()> {
        for edge in graph.dependents(file) {
            let caller = edge.source();
            let compatible = match session.language() {
                Language::Python => language_for(caller) == Some(Language::Python),
                _ => Language::ecma(caller.path().as_str()).is_some(),
            };
            if caller.root() != session.root_id() || !compatible {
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
            Self::bind(documents, session, input).await?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) async fn prepare_document(
        &self,
        (file, text): (FileId, Arc<str>),
        root_revision: RootRevision,
    ) -> anyhow::Result<PreparedDocument> {
        Ok(self.prepare((&file, &text), root_revision).await?.0)
    }

    async fn prepare(
        &self,
        (file, text): (&FileId, &str),
        root_revision: RootRevision,
    ) -> anyhow::Result<(PreparedDocument, MutexGuard<'_, Documents>)> {
        anyhow::ensure!(file.root() == self.root, "Файл принадлежит другому корню");
        let language = language_for(file)
            .ok_or_else(|| anyhow::anyhow!("No language server for {}", file.path().as_str()))?;
        let mut documents = self.bindings(language).await?;
        self.update_revision(root_revision)?;
        let session = self.client.connect(self.root, language).await?;
        let revision = DocumentRevision::from_content(text.as_bytes());
        let input = DocumentInput {
            file,
            bytes: text.as_bytes(),
            revision,
            root: root_revision,
        };
        Self::bind(&mut documents, &session, input).await?;
        Ok((PreparedDocument { session, revision }, documents))
    }

    async fn bind(
        documents: &mut Documents,
        session: &ServerSession,
        input: DocumentInput<'_>,
    ) -> anyhow::Result<()> {
        let DocumentInput {
            file,
            bytes,
            revision,
            root,
        } = input;
        let current = documents.get(file);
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
            file.clone(),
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
        for bindings in self.documents.values() {
            let mut documents = bindings.lock().await;
            Self::sync_documents(&mut documents, snapshot, revision).await?;
        }
        Ok(())
    }

    async fn sync_documents(
        documents: &mut Documents,
        snapshot: &RevisionSnapshot,
        revision: RootRevision,
    ) -> anyhow::Result<()> {
        let open_files: Vec<_> = documents.keys().cloned().collect();
        for file in &open_files {
            let Some(binding) = documents.get_mut(file) else {
                continue;
            };
            let Some(source) = snapshot.source().get_file(file) else {
                binding.session.close(file).await?;
                documents.remove(file);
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
}

pub(super) fn language_for(file: &FileId) -> Option<Language> {
    let path = file.path().as_str();
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("cs") => Some(Language::CSharp),
        Some("rs") => Some(Language::Rust),
        Some("go") => Some(Language::Go),
        Some("py") => Some(Language::Python),
        _ => Language::ecma(path),
    }
}
