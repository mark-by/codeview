use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use codeview_lsp::{QueryKind, QueryOutcome};
use codeview_model::{QueryId, SymbolId};
use codeview_symbols::{
    AnswerReceipt, QueryRevisions, SelectedSymbol, SelectionChange, SelectionMode, SymbolsState,
};
use tokio_util::sync::CancellationToken;

pub(crate) const QUERY_KINDS: [QueryKind; 8] = [
    QueryKind::Definition,
    QueryKind::References,
    QueryKind::Implementation,
    QueryKind::TypeDefinition,
    QueryKind::Callers,
    QueryKind::Callees,
    QueryKind::Ancestors,
    QueryKind::Descendants,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolClass {
    Function,
    Type,
    Variable,
}

#[derive(Debug)]
pub(crate) struct PendingQuery {
    pub(crate) symbol: SymbolId,
    pub(crate) kind: QueryKind,
    cancellation: Arc<CancellationToken>,
}

#[derive(Debug)]
pub(crate) struct StartedQuery {
    pub(crate) query: codeview_lsp::SymbolQuery,
    pub(crate) cancellation: Arc<CancellationToken>,
}

#[derive(Debug)]
struct ActiveSelection {
    class: SymbolClass,
    generation: u64,
    preparing: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SymbolController {
    state: SymbolsState,
    pending: BTreeMap<QueryId, PendingQuery>,
    active: HashMap<SymbolId, ActiveSelection>,
    generation: u64,
    card_dismissed: bool,
}

impl SymbolController {
    pub(crate) fn select(
        &mut self,
        symbol: SelectedSymbol,
        class: SymbolClass,
        mode: SelectionMode,
    ) -> SelectionChange {
        self.card_dismissed = false;
        let change = self.state.select(symbol.clone(), mode);
        match change {
            SelectionChange::Replaced | SelectionChange::Added => {
                if change == SelectionChange::Replaced {
                    self.cancel_all();
                    self.active.clear();
                }
                self.generation = self.generation.wrapping_add(1);
                self.active.insert(
                    symbol.id().clone(),
                    ActiveSelection {
                        class,
                        generation: self.generation,
                        preparing: false,
                    },
                );
            }
            SelectionChange::AlreadySelected => {}
            _ => tracing::warn!("unknown symbol selection change"),
        }
        change
    }

    pub(crate) fn begin_queries(
        &mut self,
        symbol: &SelectedSymbol,
        revisions: QueryRevisions,
    ) -> Vec<StartedQuery> {
        let Some(selection) = self.active.get(symbol.id()) else {
            return Vec::new();
        };
        query_kinds(selection.class)
            .iter()
            .filter_map(|kind| self.begin_query(symbol, *kind, revisions))
            .collect()
    }

    pub(crate) fn begin_query(
        &mut self,
        symbol: &SelectedSymbol,
        kind: QueryKind,
        revisions: QueryRevisions,
    ) -> Option<StartedQuery> {
        let request = codeview_symbols::AnswerRequest::new(symbol.clone(), kind, revisions);
        let query = self.state.begin_query(request)?;
        let cancellation = Arc::new(CancellationToken::new());
        self.pending.insert(
            query.query_id(),
            PendingQuery {
                symbol: symbol.id().clone(),
                kind,
                cancellation: Arc::clone(&cancellation),
            },
        );
        Some(StartedQuery {
            query,
            cancellation,
        })
    }

    pub(crate) fn complete(&mut self, outcome: &QueryOutcome) -> AnswerReceipt {
        self.pending.remove(&outcome.context().query_id());
        self.state.apply(outcome)
    }

    pub(crate) fn abandon_query(&mut self, id: QueryId) -> bool {
        if self.pending.remove(&id).is_none() {
            return false;
        }
        self.state.abandon_query(id);
        true
    }

    pub(crate) fn set_preparing(&mut self, generation: u64, preparing: bool) -> bool {
        let Some(selection) = self
            .active
            .values_mut()
            .find(|s| s.generation == generation)
        else {
            return false;
        };
        selection.preparing = preparing;
        true
    }

    pub(crate) fn is_loading(&self) -> bool {
        !self.pending.is_empty() || self.active.values().any(|s| s.preparing)
    }

    pub(crate) fn remove(&mut self, id: &SymbolId) -> bool {
        let removed = self.state.remove(id);
        if removed {
            self.active.remove(id);
            let ids: Vec<_> = self
                .pending
                .iter()
                .filter(|(_, pending)| &pending.symbol == id)
                .map(|(query, _)| *query)
                .collect();
            for query in ids {
                if let Some(pending) = self.pending.remove(&query) {
                    pending.cancellation.cancel();
                }
            }
        }
        removed
    }

    pub(crate) fn clear(&mut self) {
        self.cancel_all();
        self.active.clear();
        self.state.clear();
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn is_current(&self, id: &SymbolId, generation: u64) -> bool {
        self.active
            .get(id)
            .is_some_and(|selection| selection.generation == generation)
    }

    pub(crate) const fn state(&self) -> &SymbolsState {
        &self.state
    }

    pub(crate) const fn is_card_dismissed(&self) -> bool {
        self.card_dismissed
    }

    pub(crate) fn dismiss_card(&mut self) {
        self.card_dismissed = true;
    }

    pub(crate) fn pending(&self) -> impl DoubleEndedIterator<Item = &PendingQuery> {
        self.pending.values()
    }

    pub(crate) fn set_answer_enabled(&mut self, id: QueryId, enabled: bool) -> bool {
        self.state.set_answer_enabled(id, enabled)
    }

    pub(crate) fn set_kind_enabled(&mut self, kind: QueryKind, enabled: bool) {
        self.state.set_kind_enabled(kind, enabled);
    }

    fn cancel_all(&mut self) {
        for (_, pending) in std::mem::take(&mut self.pending) {
            pending.cancellation.cancel();
        }
    }
}

pub(crate) const fn query_kinds(class: SymbolClass) -> &'static [QueryKind] {
    match class {
        SymbolClass::Function => &[
            QueryKind::Definition,
            QueryKind::References,
            QueryKind::Callers,
            QueryKind::Callees,
        ],
        SymbolClass::Type => &[
            QueryKind::Definition,
            QueryKind::References,
            QueryKind::Implementation,
            QueryKind::Ancestors,
            QueryKind::Descendants,
        ],
        SymbolClass::Variable => &[
            QueryKind::Definition,
            QueryKind::TypeDefinition,
            QueryKind::References,
        ],
    }
}
