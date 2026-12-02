use codeview_graph::NodeId;
use codeview_lsp::QueryKind;
use codeview_model::{QueryId, SourceLocation};
use codeview_symbols::{AnswerState, SymbolAnswer};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use super::{shell::CodeView, symbols::QUERY_KINDS};

impl CodeView {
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
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{file_count} files | {} symbols", symbols.len())),
            )
            .child(
                Button::new("clear-canvas-selection")
                    .ghost()
                    .small()
                    .label("Clear selection")
                    .disabled(file_count == 0 && symbols.is_empty())
                    .on_click(cx.listener(|view, _, _, cx| view.clear_symbols(cx))),
            )
            .children(symbols.iter().map(|symbol| {
                let id = symbol.id().clone();
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .child(symbol.id().path().join("::")),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "remove-symbol:{}:{}",
                            id.file().path().as_str(),
                            id.path().join("::")
                        )))
                        .ghost()
                        .xsmall()
                        .label("Remove")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.remove_symbol(&id, cx);
                        })),
                    )
                    .into_any_element()
            }))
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
            }))
            .children(self.symbols.pending().rev().map(|pending| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "{} · {} · Loading",
                        pending.symbol.path().join("::"),
                        kind_label(pending.kind)
                    ))
                    .into_any_element()
            }))
            .children(
                answers
                    .iter()
                    .map(|answer| render_answer(answer, cx))
                    .collect::<Vec<_>>(),
            );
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

    fn navigate_answer_location(&mut self, location: &SourceLocation, cx: &mut Context<'_, Self>) {
        match location {
            SourceLocation::Workspace(location) => {
                self.navigate_node(NodeId::File(location.file().clone()), cx);
            }
            SourceLocation::External(location) => cx.open_url(location.url().as_str()),
        }
    }
}

fn render_answer(answer: &SymbolAnswer, cx: &mut Context<'_, CodeView>) -> AnyElement {
    let query_id = answer.query_id();
    let status = answer_status(answer);
    let mut row = v_flex().gap_1().child(
        Checkbox::new(answer_filter_id(query_id))
            .small()
            .checked(answer.enabled())
            .label(format!(
                "{} · {} · {status}",
                answer.symbol().id().path().join("::"),
                kind_label(answer.kind())
            ))
            .on_click(cx.listener(move |view, checked, _, cx| {
                view.symbols.set_answer_enabled(query_id, *checked);
                cx.notify();
            })),
    );
    if let AnswerState::Failed { reason } = answer.state() {
        row = row.child(
            div()
                .pl_6()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(reason.clone()),
        );
    }
    row.children(answer.locations().iter().map(|location| {
        let source = location.location().clone();
        Button::new(location_button_id(query_id, &source))
            .ghost()
            .xsmall()
            .label(location_label(&source))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.navigate_answer_location(&source, cx);
            }))
            .into_any_element()
    }))
    .into_any_element()
}

fn answer_status(answer: &SymbolAnswer) -> String {
    match answer.state() {
        AnswerState::Success => format!("{} locations", answer.locations().len()),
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

fn location_label(location: &SourceLocation) -> String {
    let (target, range) = match location {
        SourceLocation::Workspace(location) => {
            (location.file().path().as_str().to_owned(), location.range())
        }
        SourceLocation::External(location) => (location.url().to_string(), location.range()),
    };
    format!("{target}:{}-{}", range.start().get(), range.end().get())
}
