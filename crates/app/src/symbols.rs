use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use codeview_canvas::CodeSide;
use codeview_lsp::{QueryKind, QueryOutcome};
use codeview_model::{QueryId, SymbolId};
use codeview_symbols::{
    AnswerReceipt, QueryRevisions, SelectedSymbol, SelectionChange, SelectionMode, SymbolsState,
};
use tokio_util::sync::CancellationToken;

use super::symbol_selection::AnswerScope;

pub(super) const QUERY_KINDS: [QueryKind; 8] = [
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
pub(super) enum SymbolClass {
    Function,
    Type,
    Variable,
}

#[derive(Debug)]
pub(super) struct PendingQuery {
    pub(crate) symbol: SymbolId,
    pub(crate) kind: QueryKind,
    cancellation: Arc<CancellationToken>,
}

#[derive(Debug)]
pub(super) struct StartedQuery {
    pub(crate) query: codeview_lsp::SymbolQuery,
    pub(crate) cancellation: Arc<CancellationToken>,
}

#[derive(Debug)]
struct ActiveSelection {
    class: SymbolClass,
    generation: u64,
    preparing: bool,
    side: CodeSide,
    scope: Option<AnswerScope>,
}

#[derive(Debug, Default)]
pub(super) struct SymbolController {
    state: SymbolsState,
    pending: BTreeMap<QueryId, PendingQuery>,
    active: HashMap<SymbolId, ActiveSelection>,
    generation: u64,
    card_dismissed: bool,
    focus: Option<(SymbolId, QueryKind)>,
}

impl SymbolController {
    pub(crate) fn select(
        &mut self,
        (symbol, class): (SelectedSymbol, SymbolClass),
        mode: SelectionMode,
    ) -> SelectionChange {
        self.card_dismissed = false;
        self.focus = None;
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
                        side: CodeSide::Current,
                        scope: None,
                    },
                );
            }
            SelectionChange::AlreadySelected => {}
            _ => tracing::warn!("unknown symbol selection change"),
        }
        change
    }

    pub(crate) fn set_side(&mut self, id: &SymbolId, side: CodeSide) {
        if let Some(selection) = self.active.get_mut(id) {
            selection.side = side;
        }
    }

    pub(crate) fn side(&self, id: &SymbolId) -> CodeSide {
        self.active
            .get(id)
            .map_or(CodeSide::Current, |selection| selection.side)
    }

    pub(crate) fn set_scope(&mut self, id: &SymbolId, scope: AnswerScope) {
        if let Some(selection) = self.active.get_mut(id) {
            selection.scope = Some(scope);
        }
    }

    pub(crate) fn scope(&self, id: &SymbolId) -> Option<&AnswerScope> {
        self.active.get(id)?.scope.as_ref()
    }

    pub(crate) fn is_base(&self, id: &SymbolId) -> bool {
        self.side(id) == CodeSide::Base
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
            .filter_map(|kind| self.begin_query((symbol, *kind), revisions))
            .collect()
    }

    pub(crate) fn begin_query(
        &mut self,
        (symbol, kind): (&SelectedSymbol, QueryKind),
        revisions: QueryRevisions,
    ) -> Option<StartedQuery> {
        if self.state.selection().get(symbol.id()) != Some(symbol) {
            return None;
        }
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
            if self
                .focus
                .as_ref()
                .is_some_and(|(focused, _)| focused == id)
            {
                self.focus = None;
            }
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
        self.focus = None;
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

    pub(crate) const fn dismiss_card(&mut self) {
        self.card_dismissed = true;
    }

    pub(crate) fn focus_answer(&mut self, symbol: &SymbolId, kind: QueryKind) {
        if self.state.selection().get(symbol).is_some() {
            self.focus = Some((symbol.clone(), kind));
            self.card_dismissed = false;
        }
    }

    pub(crate) fn current_symbol(&self) -> Option<&SelectedSymbol> {
        let selection = self.state.selection();
        self.focus
            .as_ref()
            .and_then(|(id, _)| selection.get(id))
            .or_else(|| selection.symbols().last())
    }

    pub(crate) fn answer_kinds(&self, id: &SymbolId) -> impl Iterator<Item = QueryKind> {
        let kinds = self
            .active
            .get(id)
            .map_or(&[][..], |s| query_kinds(s.class));
        let first = self
            .focus
            .as_ref()
            .filter(|(focused, _)| focused == id)
            .map(|(_, kind)| *kind);
        first.into_iter().chain(
            kinds
                .iter()
                .copied()
                .filter(move |kind| Some(*kind) != first),
        )
    }

    pub(crate) fn is_pending(&self, id: &SymbolId, kind: QueryKind) -> bool {
        self.active.get(id).is_some_and(|s| s.preparing)
            || self
                .pending()
                .any(|query| &query.symbol == id && query.kind == kind)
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

pub(super) const fn query_kinds(class: SymbolClass) -> &'static [QueryKind] {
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
