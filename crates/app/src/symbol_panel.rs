use codeview_lsp::QueryKind;
use codeview_model::{QueryId, SourceLocation};
use codeview_symbols::{AnswerState, SelectedSymbol, SymbolAnswer};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use super::{shell::CodeView, symbols::QUERY_KINDS};

mod card;
mod details;
#[cfg(test)]
mod tests;

enum Group<'a> {
    Loading(QueryKind),
    Answer(&'a SymbolAnswer),
}

impl Group<'_> {
    fn status(&self) -> String {
        match self {
            Self::Loading(_) => "Loading".to_owned(),
            Self::Answer(answer) => answer_status(answer.state(), answer.locations().len()),
        }
    }
}

impl CodeView {
    fn answer_groups<'a>(&'a self, symbol: &'a SelectedSymbol) -> impl Iterator<Item = Group<'a>> {
        let answers = self.symbols.state().overlay().answers();
        self.symbols
            .answer_kinds(symbol.id())
            .filter_map(move |kind| {
                if self.symbols.is_pending(symbol.id(), kind) {
                    return Some(Group::Loading(kind));
                }
                answers
                    .iter()
                    .find(|answer| answer.symbol() == symbol && answer.kind() == kind)
                    .map(Group::Answer)
            })
    }

    pub(super) fn render_selected_symbols(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let file_count = self
            .canvas
            .read(cx)
            .state()
            .selection()
            .selected_files()
            .count();
        let symbols = self.symbols.state().selection().symbols();
        let answers = self.symbols.state().overlay().answers();
        let summary = format!(
            "{} | {}",
            count_label(file_count, "file", "files"),
            count_label(symbols.len(), "symbol", "symbols")
        );
        let mut panel = v_flex()
            .gap_3()
            .p_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(div().text_sm().font_semibold().child("Selected symbols"))
            .child(
                div()
                    .id("symbol-selection-summary")
                    .test_support()
                    .aria_label(summary.clone())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .child(
                Button::new("clear-canvas-selection")
                    .ghost()
                    .small()
                    .label("Clear selection")
                    .disabled(file_count == 0 && symbols.is_empty())
                    .on_click(cx.listener(|view, _, _, cx| view.clear_symbols(cx))),
            )
            .children(
                symbols
                    .iter()
                    .map(|symbol| self.render_symbol_answers(symbol, cx)),
            )
            .child(
                div()
                    .pt_2()
                    .text_xs()
                    .font_semibold()
                    .child("Answer filters"),
            )
            .children(QUERY_KINDS.into_iter().map(|kind| {
                let count = answers
                    .iter()
                    .filter(|answer| answer.kind() == kind)
                    .count();
                Checkbox::new(kind_filter_id(kind))
                    .small()
                    .checked(self.symbols.state().overlay().kind_enabled(kind))
                    .label(format!("{} ({count})", kind_label(kind)))
                    .on_click(cx.listener(move |view, checked, _, cx| {
                        view.symbols.set_kind_enabled(kind, *checked);
                        cx.notify();
                    }))
                    .into_any_element()
            }));
        if let Some(error) = &self.symbol_error {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        if symbols.is_empty() && answers.is_empty() {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Click a symbol in a code card. Shift-click adds another symbol."),
            );
        }
        panel
    }

    fn navigate_answer_location(
        &mut self,
        (query, location): (QueryId, &SourceLocation),
        cx: &mut Context<'_, Self>,
    ) {
        if !self
            .symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .any(|answer| answer.query_id() == query)
        {
            return;
        }
        match location {
            SourceLocation::Workspace(location) => {
                self.navigate_location(location, cx);
                // reveal_location заменяет выбор узлом файла. Сохраняем также символы,
                // пока наблюдатель холста не снял их ответы.
                let symbols = self.symbols.state().selection().symbols();
                self.canvas.update(cx, |canvas, cx| {
                    if canvas
                        .state()
                        .selection()
                        .selected_symbols()
                        .next()
                        .is_none()
                    {
                        canvas.update_selection(
                            |selection| {
                                for symbol in symbols {
                                    selection.toggle_symbol(symbol.id().clone());
                                }
                            },
                            cx,
                        );
                    }
                });
            }
            SourceLocation::External(location) => cx.open_url(location.url().as_str()),
        }
    }

    fn location_label(&self, location: &SourceLocation) -> String {
        match location {
            SourceLocation::Workspace(location) => {
                let path = location.file().path().as_str();
                let Some(line) = self
                    .search_index
                    .as_ref()
                    .and_then(|index| index.line_number(location))
                else {
                    return path.to_owned();
                };
                format!("{path}:{}", line.get())
            }
            SourceLocation::External(location) => location.url().to_string(),
        }
    }
}

fn count_label(count: usize, singular: &str, plural: &str) -> String {
    let noun = if count == 1 { singular } else { plural };
    format!("{count} {noun}")
}

fn answer_status(state: &AnswerState, count: usize) -> String {
    match state {
        AnswerState::Success => count_label(count, "location", "locations"),
        AnswerState::Unsupported(capability) => format!("Unsupported · {capability:?}"),
        AnswerState::Failed { .. } => "Failed".to_owned(),
        AnswerState::Cancelled => "Cancelled".to_owned(),
        _ => {
            tracing::warn!("unknown answer state");
            "Unavailable".to_owned()
        }
    }
}

fn kind_label(kind: QueryKind) -> &'static str {
    match kind {
        QueryKind::Definition => "Definitions",
        QueryKind::References => "References",
        QueryKind::Implementation => "Implementations",
        QueryKind::TypeDefinition => "Type definitions",
        QueryKind::Callers => "Callers",
        QueryKind::Callees => "Callees",
        QueryKind::Ancestors => "Ancestors",
        QueryKind::Descendants => "Descendants",
        _ => {
            tracing::warn!("unknown query kind");
            "Unknown"
        }
    }
}

fn kind_filter_id(kind: QueryKind) -> SharedString {
    SharedString::from(format!("symbol-kind-filter:{kind:?}"))
}

fn answer_filter_id(id: QueryId) -> SharedString {
    SharedString::from(format!("symbol-answer-filter:{}", id.as_uuid()))
}

fn location_button_id(id: QueryId, location: &SourceLocation) -> SharedString {
    let (target, range) = match location {
        SourceLocation::Workspace(location) => {
            (location.file().path().as_str().to_owned(), location.range())
        }
        SourceLocation::External(location) => (location.url().to_string(), location.range()),
    };
    SharedString::from(format!(
        "symbol-location:{}:{target}:{}",
        id.as_uuid(),
        range.start().get()
    ))
}
