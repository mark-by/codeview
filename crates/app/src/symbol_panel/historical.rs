use std::sync::Arc;

use codeview_canvas::CodeSide;
use codeview_model::{Location, QueryId};
use gpui_kit::Context;

use super::CodeView;
use crate::app::{
    lsp_workspace::HistoricalProject,
    symbol_selection::{AnswerOrigin, AnswerScope},
};

impl CodeView {
    pub(in crate::app) fn cancel_symbol_navigation(&mut self) {
        self.symbols.navigation_task = None;
    }

    fn has_current_location(&self, (query, location): (QueryId, &Location)) -> bool {
        self.symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .any(|answer| {
                answer.query_id() == query
                    && self.current_answer(answer)
                    && answer
                        .locations()
                        .iter()
                        .any(|entry| entry.location().workspace() == Ok(location))
            })
    }

    pub(super) fn navigate_scoped_answer(
        &mut self,
        (query, location): (QueryId, &Location),
        cx: &mut Context<'_, Self>,
    ) {
        let Some(answer) = self
            .symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .find(|answer| answer.query_id() == query)
        else {
            return;
        };
        let id = answer.symbol().id().clone();
        self.cancel_symbol_navigation();
        let side = crate::app::symbol_targets::code_side(&id);
        match self.symbols.scope(&id).map(AnswerScope::origin) {
            Some(AnswerOrigin::Working(_)) if side == CodeSide::Current => {
                self.navigate_code(|canvas, cx| canvas.reveal_answer_location(location, cx), cx);
            }
            Some(AnswerOrigin::Working(revision)) => {
                let live = self.working_snapshot(id.file().root(), *revision);
                let text = live
                    .as_ref()
                    .and_then(|snapshot| snapshot.source().get_file(location.file()))
                    .and_then(|source| source.text().ok());
                if let Some(text) = text {
                    self.show_scoped_answer((location, side, text), cx);
                } else {
                    self.fail_symbol("Исходник рабочего ответа недоступен".into(), cx);
                }
            }
            Some(AnswerOrigin::Commit(project)) => {
                let project = Arc::clone(project);
                self.navigate_commit_answer((query, location.clone(), side, project), cx);
            }
            None => {}
        }
    }

    fn navigate_commit_answer(
        &mut self,
        (query, location, side, project): (QueryId, Location, CodeSide, Arc<HistoricalProject>),
        cx: &mut Context<'_, Self>,
    ) {
        let file = location.file().clone();
        let worker = self.runtime.spawn(async move { project.read(&file).await });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                self.fail_symbol(error, cx);
                return;
            }
        };
        let read = async move {
            worker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|text| text)
        };
        self.await_commit_navigation((query, location, side, read), cx);
    }

    pub(in crate::app) fn await_commit_navigation(
        &mut self,
        (query, location, side, read): (
            QueryId,
            Location,
            CodeSide,
            impl Future<Output = anyhow::Result<String>> + 'static,
        ),
        cx: &Context<'_, Self>,
    ) {
        self.symbols.navigation_task = Some(cx.spawn(async move |owner, cx| {
            let result = read.await;
            if let Err(error) = owner.update(cx, |view, cx| {
                if view.has_current_location((query, &location)) {
                    match result {
                        Ok(text) => view.show_scoped_answer((&location, side, &text), cx),
                        Err(error) => view.fail_symbol(error.to_string(), cx),
                    }
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до открытия базового файла");
            }
        }));
    }

    fn show_scoped_answer(
        &mut self,
        (location, side, text): (&Location, CodeSide, &str),
        cx: &mut Context<'_, Self>,
    ) {
        let canvas = self.canvas.read(cx);
        let file = location.file();
        let excerpt = match side {
            CodeSide::Base => canvas.base_source_excerpt(file),
            CodeSide::Current => canvas.source_excerpt(file),
            _ => return,
        };
        let displayed = excerpt.and_then(|source| source.document());
        if self
            .side_text(file, side)
            .is_none_or(|expected| expected.as_ref() != text)
            || displayed.is_some_and(|displayed| displayed.as_ref() != text)
        {
            self.fail_symbol("Исходник ответа недоступен на этой стороне diff".into(), cx);
            return;
        }
        if side == CodeSide::Base {
            let mut shown = false;
            self.navigate_code(
                |canvas, cx| shown = canvas.reveal_base_answer_location(location, cx),
                cx,
            );
            if !shown {
                self.fail_symbol("Строка исходника недоступна на холсте".into(), cx);
            }
        } else {
            self.navigate_code(|canvas, cx| canvas.reveal_answer_location(location, cx), cx);
        }
    }
}
