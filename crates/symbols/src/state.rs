use std::collections::BTreeSet;

use codeview_lsp::{QueryKind, QueryOutcome, SymbolQuery};
use codeview_model::{FileId, QueryId, SymbolId};

use crate::{
    AnswerOverlay, AnswerReceipt, AnswerRequest, SelectedSymbol, SelectionChange, SelectionMode,
    SymbolSelection,
};

/// Согласованное состояние выбора, LSP-ответов и их display filters.
#[derive(Debug, Default)]
pub struct SymbolsState {
    selection: SymbolSelection,
    overlay: AnswerOverlay,
}

impl SymbolsState {
    /// Создаёт пустое состояние без выбранных символов и ответов.
    pub fn new() -> Self {
        Self::default()
    }

    /// Изменяет выбор и очищает ответы только при replacement.
    pub fn select(&mut self, symbol: SelectedSymbol, mode: SelectionMode) -> SelectionChange {
        let change = self.selection.select(symbol, mode);
        if change == SelectionChange::Replaced {
            self.overlay.clear();
        }
        change
    }

    /// Удаляет символ вместе с его ответами и pending queries.
    pub fn remove(&mut self, id: &SymbolId) -> bool {
        let removed = self.selection.remove(id);
        if removed {
            self.overlay.remove_symbol(id);
        }
        removed
    }

    /// Очищает выбор и ответы, сохраняя настройки filters.
    pub fn clear(&mut self) {
        self.selection.clear();
        self.overlay.clear();
    }

    /// Регистрирует запрос только для символа, который всё ещё выбран.
    pub fn begin_query(&mut self, request: AnswerRequest) -> Option<SymbolQuery> {
        self.selection
            .get(request.symbol().id())
            .is_some()
            .then(|| self.overlay.begin_query(request))
    }

    /// Применяет ответ language server к независимому overlay.
    pub fn apply(&mut self, outcome: &QueryOutcome) -> AnswerReceipt {
        self.overlay.apply(outcome)
    }

    /// Снимает запрос, если фоновая задача завершилась без ответа LSP.
    pub fn abandon_query(&mut self, id: QueryId) {
        self.overlay.abandon_query(id);
    }

    #[cfg(test)]
    pub(crate) fn apply_parts(
        &mut self,
        context: crate::OutcomeContext,
        status: &codeview_lsp::QueryStatus,
    ) -> AnswerReceipt {
        self.overlay.apply_parts(context, status)
    }

    /// Возвращает текущий выбор без возможности нарушить связь с overlay.
    pub const fn selection(&self) -> &SymbolSelection {
        &self.selection
    }

    /// Возвращает ответы и навигацию для подготовки render snapshot.
    pub const fn overlay(&self) -> &AnswerOverlay {
        &self.overlay
    }

    /// Включает или выключает отдельный ответ.
    pub fn set_answer_enabled(&mut self, query_id: QueryId, enabled: bool) -> bool {
        self.overlay.set_answer_enabled(query_id, enabled)
    }

    /// Включает или выключает целый вид ответов.
    pub fn set_kind_enabled(&mut self, kind: QueryKind, enabled: bool) {
        self.overlay.set_kind_enabled(kind, enabled);
    }

    /// Возвращает выбранные файлы и включённые workspace destinations.
    pub fn connected_files(&self) -> BTreeSet<FileId> {
        let mut files = self.overlay.connected_files();
        files.extend(
            self.selection
                .symbols()
                .iter()
                .map(|symbol| symbol.id().file().clone()),
        );
        files
    }
}
