use std::collections::{BTreeSet, HashMap};

use codeview_lsp::{QueryKind, QueryOutcome, QueryStatus, QueryTarget, SymbolQuery};
use codeview_model::{FileId, QueryId, SourceLocation, SymbolId};

use crate::{AnswerLocation, AnswerRequest, AnswerState, OutcomeContext, SymbolAnswer};

/// Причина, по которой ответ не изменил overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RejectReason {
    /// `QueryId` не зарегистрирован или уже завершён.
    UnknownQuery,
    /// Ответ относится к другой ревизии корня.
    RootRevision,
    /// Ответ относится к другому содержимому документа.
    DocumentRevision,
    /// LSP явно пометил ответ устаревшим.
    Stale,
}

/// Результат применения revision-tagged ответа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnswerReceipt {
    /// Новый ответ добавлен в начало overlay.
    Applied,
    /// Overlay оставлен без изменений по указанной причине.
    Rejected(RejectReason),
}

/// Типизированная цель перехода из включённого ответа.
#[derive(Debug, Clone, Copy)]
pub struct NavigationTarget<'a> {
    answer: &'a SymbolAnswer,
    location: &'a AnswerLocation,
}

impl<'a> NavigationTarget<'a> {
    /// Возвращает identity запроса, породившего цель.
    pub const fn query_id(self) -> QueryId {
        self.answer.query_id()
    }

    /// Возвращает исходный символ связи.
    pub const fn symbol(self) -> &'a SymbolId {
        self.answer.symbol().id()
    }

    /// Возвращает вид связи для цвета и группировки представления.
    pub const fn kind(self) -> QueryKind {
        self.answer.kind()
    }

    /// Возвращает workspace или external destination.
    pub const fn location(self) -> &'a AnswerLocation {
        self.location
    }
}

/// Ответы LSP, pending queries и display filters, отделённые от source graph.
#[derive(Debug, Default)]
pub struct AnswerOverlay {
    answers: Vec<SymbolAnswer>,
    pending: HashMap<QueryId, AnswerRequest>,
    disabled_kinds: Vec<QueryKind>,
}

impl AnswerOverlay {
    /// Создаёт пустой overlay с включёнными видами ответов.
    pub fn new() -> Self {
        Self::default()
    }

    /// Регистрирует запрос и связывает его `QueryId` с символом и ревизиями.
    pub fn begin_query(&mut self, request: AnswerRequest) -> SymbolQuery {
        let id = QueryId::new();
        let target = QueryTarget::new(
            request.symbol().id().file().clone(),
            request.symbol().offset(),
            request.kind(),
        );
        let query = SymbolQuery::new(id, target, request.revisions().root());
        self.pending.entry(id).or_insert(request);
        query
    }

    /// Применяет реальный ответ `codeview-lsp` после проверки его lineage.
    pub fn apply(&mut self, outcome: &QueryOutcome) -> AnswerReceipt {
        self.apply_with_sites(
            outcome.context().into(),
            (outcome.status(), outcome.call_sites()),
        )
    }

    pub(crate) fn abandon_query(&mut self, id: QueryId) {
        self.pending.remove(&id);
    }

    #[cfg(test)]
    pub(crate) fn apply_parts(
        &mut self,
        context: OutcomeContext,
        status: &QueryStatus,
    ) -> AnswerReceipt {
        self.apply_with_sites(context, (status, &[]))
    }

    pub(crate) fn apply_with_sites(
        &mut self,
        context: OutcomeContext,
        (status, call_sites): (&QueryStatus, &[Vec<SourceLocation>]),
    ) -> AnswerReceipt {
        let Some(request) = self.pending.remove(&context.query_id) else {
            return AnswerReceipt::Rejected(RejectReason::UnknownQuery);
        };
        if context.root_revision != request.revisions().root() {
            return AnswerReceipt::Rejected(RejectReason::RootRevision);
        }
        if matches!(status, QueryStatus::Stale) {
            return AnswerReceipt::Rejected(RejectReason::Stale);
        }
        let document_matches = context
            .document_revision
            .map_or(matches!(status, QueryStatus::Failed(_)), |actual| {
                actual == request.revisions().document()
            });
        if !document_matches {
            return AnswerReceipt::Rejected(RejectReason::DocumentRevision);
        }
        let Some(answer) = make_answer(context, request, (status, call_sites)) else {
            return AnswerReceipt::Rejected(RejectReason::Stale);
        };
        self.answers.insert(0, answer);
        AnswerReceipt::Applied
    }

    /// Возвращает все завершённые ответы, самый новый первым.
    pub fn answers(&self) -> &[SymbolAnswer] {
        &self.answers
    }

    /// Возвращает только ответы, включённые видом и индивидуальным checkbox.
    pub fn visible_answers(&self) -> impl Iterator<Item = &SymbolAnswer> {
        self.answers
            .iter()
            .filter(move |answer| self.kind_enabled(answer.kind()) && answer.enabled())
    }

    /// Включает или выключает один ответ без удаления его данных.
    pub fn set_answer_enabled(&mut self, query_id: QueryId, enabled: bool) -> bool {
        self.answers
            .iter_mut()
            .find(|answer| answer.query_id() == query_id)
            .is_some_and(|answer| {
                answer.set_enabled(enabled);
                true
            })
    }

    /// Управляет видом ответов, сохраняя их для последующего включения.
    pub fn set_kind_enabled(&mut self, kind: QueryKind, enabled: bool) {
        if enabled {
            self.disabled_kinds.retain(|disabled| *disabled != kind);
        } else if !self.disabled_kinds.contains(&kind) {
            self.disabled_kinds.push(kind);
        }
    }

    /// Проверяет filter конкретного вида ответов.
    pub fn kind_enabled(&self, kind: QueryKind) -> bool {
        !self.disabled_kinds.contains(&kind)
    }

    /// Перечисляет destinations только включённых ответов.
    pub fn navigation_targets(&self) -> impl Iterator<Item = NavigationTarget<'_>> {
        self.visible_answers().flat_map(|answer| {
            answer
                .locations()
                .iter()
                .map(move |location| NavigationTarget { answer, location })
        })
    }

    /// Собирает файлы origins и workspace destinations для connected projection.
    pub fn connected_files(&self) -> BTreeSet<FileId> {
        let mut files = BTreeSet::new();
        for answer in self.visible_answers() {
            files.insert(answer.symbol().id().file().clone());
            for location in answer.locations() {
                if let SourceLocation::Workspace(workspace) = location.location() {
                    files.insert(workspace.file().clone());
                }
            }
        }
        files
    }

    /// Удаляет ответы и pending queries удалённого символа.
    pub fn remove_symbol(&mut self, id: &SymbolId) {
        self.pending
            .retain(|_, request| request.symbol().id() != id);
        self.answers.retain(|answer| answer.symbol().id() != id);
    }

    /// Очищает ответы и pending queries, сохраняя пользовательские filters.
    pub fn clear(&mut self) {
        self.answers.clear();
        self.pending.clear();
    }
}

fn make_answer(
    context: OutcomeContext,
    request: AnswerRequest,
    (status, call_sites): (&QueryStatus, &[Vec<SourceLocation>]),
) -> Option<SymbolAnswer> {
    let answer = match status {
        QueryStatus::Success(locations) => {
            SymbolAnswer::new(context.query_id, request, AnswerState::Success).with_locations(
                locations
                    .iter()
                    .enumerate()
                    .map(|(index, location)| {
                        let sites = call_sites.get(index).cloned().unwrap_or_default();
                        AnswerLocation::new(location.clone(), sites)
                    })
                    .collect(),
            )
        }
        QueryStatus::Unsupported(capability) => SymbolAnswer::new(
            context.query_id,
            request,
            AnswerState::Unsupported(*capability),
        ),
        QueryStatus::Failed(error) => SymbolAnswer::new(
            context.query_id,
            request,
            AnswerState::Failed {
                reason: error.to_string(),
            },
        ),
        QueryStatus::Cancelled => {
            SymbolAnswer::new(context.query_id, request, AnswerState::Cancelled)
        }
        QueryStatus::Stale => return None,
        other => {
            tracing::warn!(?other, "unknown LSP query status");
            SymbolAnswer::new(
                context.query_id,
                request,
                AnswerState::Failed {
                    reason: "unknown LSP query status".to_owned(),
                },
            )
        }
    };
    Some(answer)
}
