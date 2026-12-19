use std::sync::Arc;

use codeview_lsp::{Language, QueryOutcome, ServerState};
use codeview_model::{QueryId, RootId};
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionChange, SelectionMode};
use gpui_kit::{Context, SharedString};

use super::{
    lsp_workspace::{LspWorkspace, PreparedDocument, language_for},
    shell::CodeView,
    symbol_targets::SymbolTarget,
    symbols::StartedQuery,
};

mod source;
pub(super) use source::{AnswerOrigin, AnswerScope};

struct SelectionPreparation {
    server_generation: u64,
    generation: u64,
    target: SymbolTarget,
    language: Language,
    lsp: Arc<LspWorkspace>,
    prepared: anyhow::Result<PreparedSelection>,
    server: Option<Result<ServerState, codeview_lsp::LspError>>,
}

#[derive(Clone)]
struct PreparedSelection {
    document: PreparedDocument,
    scope: AnswerScope,
}

impl CodeView {
    pub(super) fn select_symbol(
        &mut self,
        (target, additive): (SymbolTarget, bool),
        cx: &mut Context<'_, Self>,
    ) {
        let selected = SelectedSymbol::new(target.id().clone(), target.offset());
        let mode = if additive {
            SelectionMode::Additive
        } else {
            SelectionMode::Replace
        };
        let change = self.symbols.select((selected, target.class()), mode);
        if change == SelectionChange::AlreadySelected {
            cx.notify();
            return;
        }
        self.symbols.set_side(target.id(), target.side());
        self.canvas.update(cx, |canvas, cx| {
            canvas.update_selection(
                |selection| {
                    if change == SelectionChange::Replaced {
                        selection.clear();
                        selection.replace_symbol(target.id().clone());
                    } else {
                        selection.toggle_symbol(target.id().clone());
                    }
                },
                cx,
            );
        });
        self.symbol_error = None;
        self.request_symbol_answers(target, cx);
    }

    fn request_symbol_answers(&mut self, target: SymbolTarget, cx: &mut Context<'_, Self>) {
        let generation = self.symbols.generation();
        let Some(language) = language_for(target.id().file()) else {
            self.symbol_error = Some("No language server for this file type".into());
            cx.notify();
            return;
        };
        let root = target.id().file().root();
        let key = (root, language);
        if let Some(reason) = self.selection_server_error(key) {
            self.fail_symbol(reason.into(), cx);
            return;
        }
        let server_generation = self.roots.controls.generation(key);
        let Some(lsp) = self.lsp_for(root) else {
            self.fail_symbol("Языковой сервер недоступен".into(), cx);
            return;
        };
        let input = match self.selection_input(&target, cx) {
            Ok(input) => input,
            Err(error) => {
                self.fail_symbol(error.to_string(), cx);
                return;
            }
        };
        let working = input.is_working();
        if working
            && let Some(servers) = self.servers_for_mut(root)
            && matches!(servers.get(&language), Some(ServerState::Ready { .. }))
        {
            servers.insert(language, ServerState::Starting);
        }
        let worker = self.runtime.spawn(async move {
            let prepared = input
                .prepare(&lsp, target.id().file())
                .await
                .map(|(document, scope)| PreparedSelection { document, scope });
            let server = if working {
                Some(lsp.state(language).await)
            } else {
                None
            };
            SelectionPreparation {
                server_generation,
                generation,
                target,
                language,
                lsp,
                prepared,
                server,
            }
        });
        match worker {
            Ok(worker) => self.await_preparation((generation, worker), cx),
            Err(error) => self.fail_symbol(error, cx),
        }
        cx.notify();
    }

    fn await_preparation(
        &mut self,
        (generation, worker): (u64, tokio::task::JoinHandle<SelectionPreparation>),
        cx: &Context<'_, Self>,
    ) {
        self.symbols.set_preparing(generation, true);
        cx.spawn(async move |view, cx| {
            match worker.await {
                Ok(preparation) => {
                    if let Err(error) = view.update(cx, |view, cx| {
                        view.start_prepared_queries(preparation, cx);
                    }) {
                        tracing::debug!(%error, "symbol preparation belongs to a closed view");
                    }
                }
                Err(error) => {
                    if let Err(update_error) = view.update(cx, |view, cx| {
                        if view.symbols.set_preparing(generation, false) {
                            view.fail_symbol(error.to_string(), cx);
                        }
                    }) {
                        tracing::debug!(%update_error, "symbol preparation error belongs to a closed view");
                    }
                }
            }
        })
        .detach();
    }

    fn start_prepared_queries(
        &mut self,
        preparation: SelectionPreparation,
        cx: &mut Context<'_, Self>,
    ) {
        let root = preparation.target.id().file().root();
        self.symbols.set_preparing(preparation.generation, false);
        if self.roots.controls.generation((root, preparation.language))
            != preparation.server_generation
        {
            cx.notify();
            return;
        }
        if !self
            .lsp_for(root)
            .is_some_and(|lsp| Arc::ptr_eq(&lsp, &preparation.lsp))
        {
            cx.notify();
            return;
        }
        let current = self
            .symbols
            .is_current(preparation.target.id(), preparation.generation);
        match preparation.server {
            Some(Ok(state)) => {
                if let Some(servers) = self.servers_for_mut(root) {
                    servers.insert(preparation.language, state);
                }
            }
            Some(Err(error)) if current => self.symbol_error = Some(error.to_string().into()),
            Some(Err(error)) => tracing::debug!(%error, "выбор символа уже изменился"),
            None => {}
        }
        if !current {
            cx.notify();
            return;
        }
        let prepared = match preparation.prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                self.fail_symbol(error.to_string(), cx);
                return;
            }
        };
        if !prepared.scope.is_current(self, root) {
            cx.notify();
            return;
        }
        let selected =
            SelectedSymbol::new(preparation.target.id().clone(), preparation.target.offset());
        self.symbols
            .set_scope(selected.id(), prepared.scope.clone());
        let revisions = QueryRevisions::new(
            prepared.scope.query_revision(),
            prepared.document.revision(),
        );
        let started = self.symbols.begin_queries(&selected, revisions);
        for query in started {
            self.start_query((prepared.clone(), query), cx);
        }
        cx.notify();
    }

    fn start_query(
        &mut self,
        (prepared, started): (PreparedSelection, StartedQuery),
        cx: &mut Context<'_, Self>,
    ) {
        let StartedQuery {
            query,
            cancellation,
        } = started;
        let id = query.query_id();
        let root = query.target().file().root();
        let worker = self.runtime.spawn(async move {
            let mut outcome = prepared
                .document
                .session()
                .query(query, cancellation.as_ref())
                .await;
            prepared.scope.clean_locations(&mut outcome);
            (outcome, prepared.scope)
        });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                self.symbols.abandon_query(id);
                self.fail_symbol(error, cx);
                return;
            }
        };
        Self::await_query((root, id, worker), cx);
    }

    fn await_query(
        (root, id, worker): (
            RootId,
            QueryId,
            tokio::task::JoinHandle<(QueryOutcome, AnswerScope)>,
        ),
        cx: &Context<'_, Self>,
    ) {
        cx.spawn(async move |view, cx| match worker.await {
            Ok((outcome, scope)) => {
                if let Err(error) = view.update(cx, |view, cx| {
                    if !scope.is_current(view, root) {
                        view.symbols.abandon_query(id);
                    } else if let codeview_symbols::AnswerReceipt::Rejected(reason) =
                        view.symbols.complete(&outcome)
                    {
                        tracing::debug!(?reason, "ответ LSP отклонён");
                    }
                    cx.notify();
                }) {
                    tracing::debug!(%error, "symbol answer belongs to a closed view");
                }
            }
            Err(error) => {
                if let Err(update_error) = view.update(cx, |view, cx| {
                    if view.symbols.abandon_query(id) {
                        view.fail_symbol(error.to_string(), cx);
                    }
                }) {
                    tracing::debug!(%update_error, "query error belongs to a closed view");
                }
            }
        })
        .detach();
    }

    pub(super) fn synchronize_symbol_selection(&mut self, cx: &mut Context<'_, Self>) {
        let canvas_has_symbols = self
            .canvas
            .read(cx)
            .state()
            .selection()
            .selected_symbols()
            .next()
            .is_some();
        if !canvas_has_symbols && !self.symbols.state().selection().symbols().is_empty() {
            self.symbols.clear();
            self.symbol_error = None;
            cx.notify();
        }
    }

    pub(super) fn clear_symbols(&mut self, cx: &mut Context<'_, Self>) {
        self.symbols.clear();
        self.symbol_error = None;
        self.canvas.update(cx, |canvas, cx| {
            canvas.clear_navigation_highlight(cx);
            canvas.update_selection(codeview_canvas::Selection::clear, cx);
        });
        cx.notify();
    }

    pub(super) fn remove_symbol(
        &mut self,
        id: &codeview_model::SymbolId,
        cx: &mut Context<'_, Self>,
    ) {
        if self.symbols.remove(id) {
            self.canvas.update(cx, |canvas, cx| {
                canvas.state_mut().selection_mut().toggle_symbol(id.clone());
                cx.notify();
            });
            cx.notify();
        }
    }

    pub(super) fn fail_symbol(&mut self, error: String, cx: &mut Context<'_, Self>) {
        self.symbol_error = Some(SharedString::from(error));
        cx.notify();
    }
}
