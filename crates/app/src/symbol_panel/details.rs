use codeview_model::SymbolId;
use codeview_symbols::{AnswerState, SelectedSymbol};
use gpui_kit::component::{
    ActiveTheme, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex, v_flex,
};
use gpui_kit::*;

use super::{Group, answer_filter_id, kind_label, location_button_id};
use crate::shell::CodeView;

impl CodeView {
    pub(super) fn render_symbol_answers(
        &self,
        symbol: &SelectedSymbol,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let id = symbol.id().clone();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .child(symbol.id().path().join("::")),
                    )
                    .child(
                        Button::new(remove_button_id(symbol.id()))
                            .ghost()
                            .xsmall()
                            .label("Remove")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.remove_symbol(&id, cx);
                            })),
                    ),
            )
            .children(
                self.answer_groups(symbol)
                    .map(|group| self.render_answer(group, cx)),
            )
            .into_any_element()
    }

    fn render_answer(&self, group: Group<'_>, cx: &mut Context<'_, Self>) -> AnyElement {
        let status = group.status();
        let answer = match group {
            Group::Loading(kind) => {
                return div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} · {status}", kind_label(kind)))
                    .into_any_element();
            }
            Group::Answer(answer) => answer,
        };
        let query_id = answer.query_id();
        let mut section = v_flex().gap_1().child(
            Checkbox::new(answer_filter_id(query_id))
                .small()
                .checked(answer.enabled())
                .label(format!("{} · {status}", kind_label(answer.kind())))
                .on_click(cx.listener(move |view, checked, _, cx| {
                    view.symbols.set_answer_enabled(query_id, *checked);
                    cx.notify();
                })),
        );
        if let AnswerState::Failed { reason } = answer.state() {
            section = section.child(
                div()
                    .pl_6()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(reason.clone()),
            );
        }
        section
            .children(answer.locations().iter().map(|location| {
                let source = location.location().clone();
                Button::new(location_button_id(query_id, &source))
                    .ghost()
                    .xsmall()
                    .label(self.location_label(&source))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.navigate_answer_location((query_id, &source), cx);
                    }))
                    .into_any_element()
            }))
            .into_any_element()
    }
}

fn remove_button_id(id: &SymbolId) -> SharedString {
    SharedString::from(format!(
        "remove-symbol:{}:{}",
        id.file().path().as_str(),
        id.path().join("::")
    ))
}
