use codeview_model::{FileId, SourceLocation};
use lsp_types::{
    GotoDefinitionParams, GotoDefinitionResponse, Location, PartialResultParams, Position,
    ReferenceContext, ReferenceParams, TextDocumentIdentifier, TextDocumentPositionParams, Uri,
    WorkDoneProgressParams,
};
use serde::{Serialize, de::DeserializeOwned};
use tokio_util::sync::CancellationToken;

use crate::{
    DocumentVersion, LspError, QueryContext, QueryKind, QueryOutcome, QueryStatus, RequestError,
    ServerSession, SymbolQuery,
    document::Document,
    failure::{Failure, failure_status},
    hierarchy::{CallDirection, HierarchyDirection, TypeDirection},
    mapper::LocationMapper,
    position::offset_to_position,
    rpc::RpcRequest,
    session::Session,
};

#[derive(Debug)]
pub(crate) struct PreparedQuery {
    pub(crate) file: FileId,
    pub(crate) uri: Uri,
    pub(crate) position: Position,
    pub(crate) kind: QueryKind,
    pub(crate) version: DocumentVersion,
    pub(crate) context: QueryContext,
}

pub(crate) struct QueryExecution<'a> {
    pub(crate) session: &'a Session,
    pub(crate) prepared: &'a PreparedQuery,
    pub(crate) cancellation: &'a CancellationToken,
}

pub(crate) struct QueryLocations {
    pub(crate) destinations: Vec<SourceLocation>,
    pub(crate) call_sites: Vec<Vec<SourceLocation>>,
}

impl From<Vec<SourceLocation>> for QueryLocations {
    fn from(destinations: Vec<SourceLocation>) -> Self {
        Self {
            destinations,
            call_sites: Vec::new(),
        }
    }
}

impl ServerSession {
    /// Выполняет capability-aware запрос и сохраняет query/revision lineage.
    pub async fn query(
        &self,
        query: SymbolQuery,
        cancellation: &CancellationToken,
    ) -> QueryOutcome {
        let prepared = match prepare(&self.inner, &query).await {
            Ok(prepared) => prepared,
            Err(error) => {
                return outcome(
                    QueryContext {
                        query_id: query.query_id(),
                        root_revision: query.root_revision(),
                        document_revision: None,
                    },
                    QueryStatus::Failed(error),
                );
            }
        };
        let context = prepared.context;
        let execution = QueryExecution {
            session: &self.inner,
            prepared: &prepared,
            cancellation,
        };
        if cancellation.is_cancelled() {
            return outcome(context, QueryStatus::Cancelled);
        }
        if execution.is_stale().await {
            return outcome(context, QueryStatus::Stale);
        }
        let capability = prepared.kind.capability();
        if !self.capabilities().supports(capability) {
            return outcome(context, QueryStatus::Unsupported(capability));
        }
        match execution.execute().await {
            Ok(_) if execution.is_stale().await => outcome(context, QueryStatus::Stale),
            Ok(locations) => QueryOutcome {
                context,
                status: QueryStatus::Success(locations.destinations),
                call_sites: locations.call_sites,
            },
            Err(error) => outcome(context, failure_status(error)),
        }
    }
}

impl QueryExecution<'_> {
    async fn execute(&self) -> Result<QueryLocations, Failure> {
        match self.prepared.kind {
            QueryKind::Definition => self.goto("textDocument/definition").await.map(Into::into),
            QueryKind::References => self.references().await.map(Into::into),
            QueryKind::Implementation => self
                .goto("textDocument/implementation")
                .await
                .map(Into::into),
            QueryKind::TypeDefinition => self
                .goto("textDocument/typeDefinition")
                .await
                .map(Into::into),
            QueryKind::Callers => {
                self.hierarchy(HierarchyDirection::Calls(CallDirection::Incoming))
                    .await
            }
            QueryKind::Callees => {
                self.hierarchy(HierarchyDirection::Calls(CallDirection::Outgoing))
                    .await
            }
            QueryKind::Ancestors => {
                self.hierarchy(HierarchyDirection::Types(TypeDirection::Supertypes))
                    .await
            }
            QueryKind::Descendants => {
                self.hierarchy(HierarchyDirection::Types(TypeDirection::Subtypes))
                    .await
            }
        }
    }

    async fn goto(&self, method: &str) -> Result<Vec<SourceLocation>, Failure> {
        let response: Option<GotoDefinitionResponse> = self
            .rpc(
                method,
                GotoDefinitionParams {
                    text_document_position_params: self.position_params(),
                    work_done_progress_params: WorkDoneProgressParams::default(),
                    partial_result_params: PartialResultParams::default(),
                },
            )
            .await?;
        let mut mapper = LocationMapper::new(self.session);
        match response {
            None => Ok(Vec::new()),
            Some(GotoDefinitionResponse::Scalar(location)) => {
                Ok(vec![mapper.convert(location.uri, location.range).await?])
            }
            Some(GotoDefinitionResponse::Array(locations)) => {
                map_locations(&mut mapper, locations).await
            }
            Some(GotoDefinitionResponse::Link(links)) => {
                let mut locations = Vec::with_capacity(links.len());
                for link in links {
                    locations.push(
                        mapper
                            .convert(link.target_uri, link.target_selection_range)
                            .await?,
                    );
                }
                Ok(locations)
            }
        }
    }

    async fn references(&self) -> Result<Vec<SourceLocation>, Failure> {
        let response: Option<Vec<Location>> = self
            .rpc(
                "textDocument/references",
                ReferenceParams {
                    text_document_position: self.position_params(),
                    work_done_progress_params: WorkDoneProgressParams::default(),
                    partial_result_params: PartialResultParams::default(),
                    context: ReferenceContext {
                        include_declaration: true,
                    },
                },
            )
            .await?;
        let mut mapper = LocationMapper::new(self.session);
        map_locations(&mut mapper, response.unwrap_or_default()).await
    }

    pub(crate) async fn rpc<P, R>(&self, method: &str, params: P) -> Result<R, RequestError>
    where
        P: Serialize,
        R: DeserializeOwned,
    {
        self.session
            .transport
            .request(RpcRequest::new(method, params, self.cancellation))
            .await
    }

    pub(crate) fn position_params(&self) -> TextDocumentPositionParams {
        TextDocumentPositionParams::new(
            TextDocumentIdentifier::new(self.prepared.uri.clone()),
            self.prepared.position,
        )
    }

    async fn is_stale(&self) -> bool {
        if self.session.root.revision() != self.prepared.context.root_revision {
            return true;
        }
        let documents = self.session.documents.lock().await;
        match documents.get(&self.prepared.file) {
            Some(document) => {
                document.version != self.prepared.version
                    || Some(document.revision) != self.prepared.context.document_revision
            }
            None => true,
        }
    }
}

async fn prepare(session: &Session, query: &SymbolQuery) -> Result<PreparedQuery, LspError> {
    if query.target.file.root() != session.root.id() {
        return Err(LspError::WrongRoot(query.target.file.clone()));
    }
    let documents = session.documents.lock().await;
    let document = documents
        .get(&query.target.file)
        .ok_or_else(|| LspError::DocumentNotOpen(query.target.file.clone()))?;
    let position = offset_to_position(
        &document.text,
        query.target.offset,
        session.capabilities.encoding,
    )?;
    Ok(prepared_document(query, document, position))
}

fn prepared_document(
    query: &SymbolQuery,
    document: &Document,
    position: Position,
) -> PreparedQuery {
    PreparedQuery {
        file: query.target.file.clone(),
        uri: document.uri.clone(),
        position,
        kind: query.target.kind,
        version: document.version,
        context: QueryContext {
            query_id: query.id,
            root_revision: query.root_revision,
            document_revision: Some(document.revision),
        },
    }
}

async fn map_locations(
    mapper: &mut LocationMapper<'_>,
    locations: Vec<Location>,
) -> Result<Vec<SourceLocation>, Failure> {
    let mut mapped = Vec::with_capacity(locations.len());
    for location in locations {
        mapped.push(mapper.convert(location.uri, location.range).await?);
    }
    Ok(mapped)
}

const fn outcome(context: QueryContext, status: QueryStatus) -> QueryOutcome {
    QueryOutcome {
        context,
        status,
        call_sites: Vec::new(),
    }
}
