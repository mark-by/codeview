use std::{collections::HashMap, fmt, path::Path, sync::Arc, time::Duration};

use codeview_model::{FileId, RootId};
use lsp_types::{ClientInfo, InitializeParams, WorkspaceFolder};
use serde_json::{Value, json};
use tokio::{process::Command, sync::Mutex};
use tokio_util::sync::CancellationToken;

use super::{
    ChangeDocument, DocumentSnapshot, Language, LaunchProfile, LspError, NegotiatedCapabilities,
    OpenDocument, RequestError,
    capabilities::{client_capabilities, negotiated},
    document::Document,
    root::RootEntry,
    rpc::RpcRequest,
    rust_sandbox,
    server_io::WorkspaceReady,
    transport::Transport,
};

const WORKSPACE_READY_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(super) struct Session {
    pub(crate) root: Arc<RootEntry>,
    pub(crate) language: Language,
    pub(crate) transport: Transport,
    pub(crate) capabilities: NegotiatedCapabilities,
    pub(crate) documents: Mutex<HashMap<FileId, Document>>,
}

impl Session {
    pub(crate) async fn launch(
        root: Arc<RootEntry>,
        profile: &LaunchProfile,
        cache_dir: Option<&Path>,
    ) -> Result<Self, LspError> {
        let language = profile.language();
        let (transport, workspace_ready, params) = Self::spawn(&root, profile, cache_dir).await?;
        let capabilities =
            Self::initialize(&transport, (params, language), workspace_ready).await?;
        Ok(Self {
            root,
            language,
            transport,
            capabilities,
            documents: Mutex::new(HashMap::new()),
        })
    }

    async fn spawn(
        root: &RootEntry,
        profile: &LaunchProfile,
        cache_dir: Option<&Path>,
    ) -> Result<(Transport, WorkspaceReady, InitializeParams), LspError> {
        let mut params = Self::initialize_params(root, profile.language());
        let protected = profile.language() == Language::Rust;
        let (path, dotnet) = profile.environment().await?;
        let (mut command, scratch) = if protected {
            let launch = rust_sandbox::command(profile, (root, cache_dir), &path).await?;
            if !launch.manifests.is_empty() {
                params.initialization_options = Some(json!({"linkedProjects": launch.manifests}));
            }
            (launch.command, Some(launch.scratch))
        } else {
            (Command::new(profile.program()), None)
        };
        command.env("PATH", path);
        if let Some(dir) = dotnet {
            command.env("DOTNET_ROOT", dir);
        }
        command.args(profile.arguments());
        let (transport, ready) =
            Transport::spawn(command, root.path(), scratch).map_err(|error| {
                if protected {
                    rust_sandbox::unavailable(error)
                } else {
                    error.into()
                }
            })?;
        Ok((transport, ready, params))
    }

    fn initialize_params(root: &RootEntry, language: Language) -> InitializeParams {
        let mut client = client_capabilities();
        if language == Language::Rust {
            client.experimental = Some(json!({"serverStatusNotification": true}));
        }
        InitializeParams {
            process_id: Some(std::process::id()),
            capabilities: client,
            // При загрузке проекта partialSemantic возвращает ссылки только из текущего файла.
            initialization_options: matches!(language, Language::JavaScript | Language::TypeScript)
                .then(|| json!({"tsserver": {"useSyntaxServer": "never"}})),
            workspace_folders: Some(vec![WorkspaceFolder {
                uri: root.uri().clone(),
                name: root.path().file_name().map_or_else(
                    || "workspace".into(),
                    |name| name.to_string_lossy().into_owned(),
                ),
            }]),
            client_info: Some(ClientInfo {
                name: "CodeView".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
            ..InitializeParams::default()
        }
    }

    async fn initialize(
        transport: &Transport,
        (params, language): (InitializeParams, Language),
        workspace_ready: WorkspaceReady,
    ) -> Result<NegotiatedCapabilities, LspError> {
        let protected = language == Language::Rust;
        let cancellation = CancellationToken::new();
        let result: Value = transport
            .request(RpcRequest::new("initialize", params, &cancellation))
            .await
            .map_err(|error| {
                if protected && matches!(error, RequestError::Closed) {
                    rust_sandbox::unavailable("sandboxed process exited before initialize")
                } else {
                    error.into()
                }
            })?;
        let server_name = result.pointer("/serverInfo/name").and_then(Value::as_str);
        let wait_for_workspace = protected && server_name == Some("rust-analyzer");
        let capabilities = negotiated(result)?;
        transport.notify("initialized", json!({})).await?;
        if wait_for_workspace {
            Self::wait_for_rust_workspace(workspace_ready).await?;
        }
        Ok(capabilities)
    }

    // rust-analyzer сообщает о готовности отдельно от ответа initialize.
    async fn wait_for_rust_workspace(ready: WorkspaceReady) -> Result<(), LspError> {
        tokio::time::timeout(WORKSPACE_READY_TIMEOUT, ready)
            .await
            .map_err(|_| LspError::WorkspaceReadyTimeout)?
            .map_err(|_| RequestError::Closed)?
    }

    async fn open(&self, input: OpenDocument) -> Result<DocumentSnapshot, LspError> {
        let file = input.file.clone();
        let root_revision = input.root_revision;
        let mut documents = self.documents.lock().await;
        if documents.contains_key(&file) {
            return Err(LspError::DocumentAlreadyOpen(file));
        }
        let (document, params) = Document::open(input, self.language, &self.root)?;
        self.root.update_revision(root_revision)?;
        let snapshot = document.snapshot();
        self.transport
            .notify("textDocument/didOpen", params)
            .await?;
        documents.insert(file, document);
        drop(documents);
        Ok(snapshot)
    }

    async fn change(&self, input: ChangeDocument) -> Result<DocumentSnapshot, LspError> {
        let file = input.file.clone();
        let root_revision = input.root_revision;
        let mut documents = self.documents.lock().await;
        let current = documents
            .get(&file)
            .ok_or_else(|| LspError::DocumentNotOpen(file.clone()))?;
        let (document, params) = current.change(input, &self.root)?;
        self.root.update_revision(root_revision)?;
        let snapshot = document.snapshot();
        self.transport
            .notify("textDocument/didChange", params)
            .await?;
        documents.insert(file, document);
        drop(documents);
        Ok(snapshot)
    }

    async fn close(&self, file: &FileId) -> Result<(), LspError> {
        if file.root() != self.root.id() {
            return Err(LspError::WrongRoot(file.clone()));
        }
        let mut documents = self.documents.lock().await;
        let document = documents
            .get(file)
            .ok_or_else(|| LspError::DocumentNotOpen(file.clone()))?;
        let params = document.close();
        self.transport
            .notify("textDocument/didClose", params)
            .await?;
        documents.remove(file);
        drop(documents);
        Ok(())
    }

    pub(crate) async fn shutdown(&self) -> Result<(), LspError> {
        let mut documents = self.documents.lock().await;
        for (_, document) in documents.drain() {
            if let Err(error) = self
                .transport
                .notify("textDocument/didClose", document.close())
                .await
            {
                tracing::warn!(%error, "Не удалось закрыть документ перед остановкой сервера");
                break;
            }
        }
        self.transport.shutdown().await?;
        drop(documents);
        Ok(())
    }
}

/// Запущенная per-root сессия с versioned documents и symbol queries.
#[derive(Clone)]
pub struct ServerSession {
    pub(super) inner: Arc<Session>,
}

impl ServerSession {
    pub(super) const fn new(inner: Arc<Session>) -> Self {
        Self { inner }
    }

    /// Возвращает capabilities, подтверждённые initialize handshake.
    pub fn capabilities(&self) -> &NegotiatedCapabilities {
        &self.inner.capabilities
    }

    /// Отправляет `didOpen` с версией 1.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для другого корня, повторного open или сбоя transport.
    pub async fn open(&self, document: OpenDocument) -> Result<DocumentSnapshot, LspError> {
        self.inner.open(document).await
    }

    /// Отправляет полный `didChange` со следующей версией документа.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для закрытого документа, regression revision или сбоя transport.
    pub async fn change(&self, document: ChangeDocument) -> Result<DocumentSnapshot, LspError> {
        self.inner.change(document).await
    }

    /// Отправляет `didClose` и удаляет локальную версию документа.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если документ не открыт или transport недоступен.
    pub async fn close(&self, file: &FileId) -> Result<(), LspError> {
        self.inner.close(file).await
    }

    /// Возвращает корень, изолированный этой сессией.
    pub fn root_id(&self) -> RootId {
        self.inner.root.id()
    }

    /// Возвращает язык сессии.
    pub fn language(&self) -> Language {
        self.inner.language
    }
}

impl fmt::Debug for ServerSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServerSession")
            .field("root", &self.root_id())
            .field("language", &self.language())
            .finish_non_exhaustive()
    }
}
