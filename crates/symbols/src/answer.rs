use codeview_lsp::{Capability, QueryKind};
use codeview_model::{DocumentRevision, QueryId, RootRevision, SourceLocation};

use crate::SelectedSymbol;

/// Ревизии входов, при которых запрос может попасть в overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryRevisions {
    root: RootRevision,
    document: DocumentRevision,
}

impl QueryRevisions {
    /// Фиксирует согласованные ревизии корня и открытого документа.
    pub const fn new(root: RootRevision, document: DocumentRevision) -> Self {
        Self { root, document }
    }

    /// Возвращает ревизию корня для `SymbolQuery`.
    pub const fn root(self) -> RootRevision {
        self.root
    }

    /// Возвращает ожидаемую ревизию документа.
    pub const fn document(self) -> DocumentRevision {
        self.document
    }
}

/// Данные, необходимые для регистрации одного LSP-запроса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerRequest(SelectedSymbol, QueryKind, QueryRevisions);

impl AnswerRequest {
    /// Связывает выбранный символ, вид запроса и ревизии его входов.
    pub const fn new(symbol: SelectedSymbol, kind: QueryKind, revisions: QueryRevisions) -> Self {
        Self(symbol, kind, revisions)
    }

    /// Возвращает исходный символ ответа.
    pub const fn symbol(&self) -> &SelectedSymbol {
        &self.0
    }

    /// Возвращает вид LSP-запроса.
    pub const fn kind(&self) -> QueryKind {
        self.1
    }

    /// Возвращает зафиксированные ревизии запроса.
    pub const fn revisions(&self) -> QueryRevisions {
        self.2
    }
}

/// Граница workspace для одной location ответа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LocationCategory {
    /// Файл принадлежит одному из открытых корней.
    Workspace,
    /// Документ адресуется внешним URI.
    External,
}

/// Location с классификацией, вычисленной один раз на границе overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerLocation {
    location: SourceLocation,
    call_sites: Vec<SourceLocation>,
}

impl AnswerLocation {
    pub(crate) const fn new(location: SourceLocation, call_sites: Vec<SourceLocation>) -> Self {
        Self {
            location,
            call_sites,
        }
    }

    /// Различает workspace и external locations без разбора URI представлением.
    pub const fn category(&self) -> LocationCategory {
        match self.location {
            SourceLocation::Workspace(_) => LocationCategory::Workspace,
            SourceLocation::External(_) => LocationCategory::External,
        }
    }

    /// Возвращает исходную типизированную location для навигации.
    pub const fn location(&self) -> &SourceLocation {
        &self.location
    }

    /// Возвращает места вызова в документе вызывающей функции в порядке ответа сервера.
    /// Если сервер не указал места вызова, срез пуст.
    pub fn call_sites(&self) -> &[SourceLocation] {
        &self.call_sites
    }
}

/// Наблюдаемый исход запроса, включая неуспешные терминальные состояния.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnswerState {
    /// Запрос выполнен; список locations может быть пустым.
    Success,
    /// Сервер не объявил необходимую capability.
    Unsupported(Capability),
    /// Запрос завершился ошибкой с диагностикой для панели.
    Failed {
        /// Сообщение исходной `LspError`.
        reason: String,
    },
    /// Запрос отменён клиентом или language server.
    Cancelled,
}

/// Один завершённый запрос выбранного символа и все его locations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolAnswer {
    query_id: QueryId,
    request: AnswerRequest,
    state: AnswerState,
    locations: Vec<AnswerLocation>,
    enabled: bool,
}

impl SymbolAnswer {
    pub(crate) const fn new(query_id: QueryId, request: AnswerRequest, state: AnswerState) -> Self {
        Self {
            query_id,
            request,
            state,
            locations: Vec::new(),
            enabled: true,
        }
    }

    pub(crate) fn with_locations(mut self, locations: Vec<AnswerLocation>) -> Self {
        self.locations = locations;
        self
    }

    /// Возвращает identity запроса, необходимую для отклонения повторных ответов.
    pub const fn query_id(&self) -> QueryId {
        self.query_id
    }

    /// Возвращает символ, от которого получен ответ.
    pub const fn symbol(&self) -> &SelectedSymbol {
        self.request.symbol()
    }

    /// Возвращает вид ответа для группировки и фильтров.
    pub const fn kind(&self) -> QueryKind {
        self.request.kind()
    }

    /// Возвращает ревизии, на которых получен ответ.
    pub const fn revisions(&self) -> QueryRevisions {
        self.request.revisions()
    }

    /// Возвращает успешный, unsupported, failed или cancelled статус.
    pub const fn state(&self) -> &AnswerState {
        &self.state
    }

    /// Возвращает классифицированные locations в порядке language server.
    pub fn locations(&self) -> &[AnswerLocation] {
        &self.locations
    }

    /// Показывает, разрешён ли отдельный ответ его checkbox.
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) const fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
}
