use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use codeview_model::FileId;
use codeview_search::{CodeQuery, CodeResults, SearchProgress};
use gpui_kit::{AppContext, Context};
use tokio::sync::mpsc;

use super::{Progress, SearchStatus, SourceIdentity};
use crate::app::shell::CodeView;

enum SearchEvent {
    Progress(SearchProgress),
    Finished(Option<CodeResults>),
}

impl CodeView {
    pub(crate) fn refresh_code(&mut self, cx: &mut Context<'_, Self>) {
        let pattern = self.code_query.read(cx).value();
        let mask = self.code_mask.read(cx).value();
        let case_sensitive = self.code_search.case_sensitive;
        let regex = self.code_search.regex;
        let request = self.code_search.reset();
        let Some(index) = self.search_index.clone() else {
            cx.notify();
            return;
        };
        if pattern.is_empty() {
            cx.notify();
            return;
        }
        let query = match CodeQuery::compile(&pattern, (case_sensitive, regex), &mask) {
            Ok(query) => query,
            Err(error) => {
                self.code_search.status = SearchStatus::Failed(error.to_string().into());
                cx.notify();
                return;
            }
        };
        self.code_search.status = SearchStatus::Running(Progress::default());
        let cancelled = Arc::new(AtomicBool::new(false));
        self.code_search.cancelled = Some(Arc::clone(&cancelled));
        let (sender, mut receiver) = mpsc::channel(1);
        let source = Arc::clone(&index);
        cx.background_spawn(async move {
            let results = index.search_code(&query, |progress| {
                if cancelled.load(Ordering::Relaxed) {
                    return false;
                }
                match sender.try_send(SearchEvent::Progress(progress)) {
                    Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => true,
                    Err(mpsc::error::TrySendError::Closed(_)) => false,
                }
            });
            if sender.send(SearchEvent::Finished(results)).await.is_err() {
                tracing::debug!("Окно закрыто до завершения поиска");
            }
        })
        .detach();
        self.code_search.receiving = Some(cx.spawn(async move |view, cx| {
            while let Some(event) = receiver.recv().await {
                let finished = matches!(event, SearchEvent::Finished(_));
                let updated = view.update(cx, |view, cx| {
                    let sources = SourceIdentity {
                        source: &source,
                        current: view.search_index.as_ref(),
                    };
                    if !view.code_search.accepts(request, sources) {
                        return;
                    }
                    match event {
                        SearchEvent::Progress(progress) => {
                            view.code_search.status = SearchStatus::Running(Progress {
                                scanned: progress.scanned(),
                                total: progress.total(),
                                matches: progress.matches(),
                            });
                            cx.notify();
                        }
                        SearchEvent::Finished(results) => {
                            view.code_search.finish(results, Arc::clone(&source));
                            cx.notify();
                        }
                    }
                });
                if let Err(error) = updated {
                    tracing::debug!(%error, "Окно закрыто во время поиска");
                    break;
                }
                if finished {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn cancel_code_search(&mut self, cx: &mut Context<'_, Self>) {
        self.code_search.reset();
        self.code_search.status = SearchStatus::Cancelled;
        cx.notify();
    }

    pub(super) fn toggle_code_case(&mut self, cx: &mut Context<'_, Self>) {
        self.code_search.case_sensitive = !self.code_search.case_sensitive;
        self.refresh_code(cx);
    }

    pub(super) fn toggle_code_regex(&mut self, cx: &mut Context<'_, Self>) {
        self.code_search.regex = !self.code_search.regex;
        self.refresh_code(cx);
    }

    pub(super) fn toggle_code_group(&mut self, file: &FileId, cx: &mut Context<'_, Self>) {
        if !self.code_search.collapsed.remove(file) {
            self.code_search.collapsed.insert(file.clone());
        }
        self.code_search.rebuild_rows();
        cx.notify();
    }

    pub(super) fn select_code_match(&mut self, hit: usize, cx: &mut Context<'_, Self>) {
        self.code_search.select(hit);
        let found = self
            .code_search
            .results
            .as_ref()
            .and_then(|results| results.hits().get(hit).cloned());
        if let Some(found) = found {
            self.navigate_match(&found, cx);
        }
        cx.notify();
    }

    pub(super) fn move_code_match(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if let Some(found) = self.code_search.move_selection(delta) {
            self.navigate_match(&found, cx);
        }
        cx.notify();
    }
}
