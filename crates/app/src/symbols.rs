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
    pub(crate) generation: u64,
}

#[derive(Debug, Default)]
pub(crate) struct SymbolController {
    state: SymbolsState,
    pending: BTreeMap<QueryId, PendingQuery>,
    classes: HashMap<SymbolId, SymbolClass>,
    generation: u64,
}

impl SymbolController {
    pub(crate) fn select(
        &mut self,
        symbol: SelectedSymbol,
        class: SymbolClass,
        mode: SelectionMode,
    ) -> SelectionChange {
        let change = self.state.select(symbol.clone(), mode);
        match change {
            SelectionChange::Replaced => {
                self.cancel_all();
                self.generation = self.generation.wrapping_add(1);
                self.classes.clear();
                self.classes.insert(symbol.id().clone(), class);
            }
            SelectionChange::Added => {
                self.classes.insert(symbol.id().clone(), class);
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
        let Some(class) = self.classes.get(symbol.id()).copied() else {
            return Vec::new();
        };
        query_kinds(class)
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
        let generation = self.generation;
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
            generation,
        })
    }

    pub(crate) fn complete(&mut self, outcome: &QueryOutcome) -> AnswerReceipt {
        self.pending.remove(&outcome.context().query_id());
        self.state.apply(outcome)
    }

    pub(crate) fn remove(&mut self, id: &SymbolId) -> bool {
        let removed = self.state.remove(id);
        if removed {
            self.generation = self.generation.wrapping_add(1);
            self.classes.remove(id);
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
        self.generation = self.generation.wrapping_add(1);
        self.cancel_all();
        self.classes.clear();
        self.state.clear();
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }

    pub(crate) const fn state(&self) -> &SymbolsState {
        &self.state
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
            QueryKind::Implementation,
            QueryKind::Ancestors,
            QueryKind::Descendants,
        ],
        SymbolClass::Variable => &[QueryKind::TypeDefinition, QueryKind::References],
    }
}
