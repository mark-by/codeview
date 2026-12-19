use codeview_model::{SymbolId, SymbolSide};
use codeview_symbols::{AnswerState, SelectedSymbol};
use gpui_kit::component::{
    ActiveTheme, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex, v_flex,
};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};

use super::{Group, answer_filter_id, kind_label};
use crate::app::shell::CodeView;

impl CodeView {
    pub(super) fn render_symbol_answers(
        &self,
        symbol: &SelectedSymbol,
        cx: &Context<'_, Self>,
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
                            .child(self.symbol_label(symbol.id())),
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

    fn render_answer(&self, group: Group<'_>, cx: &Context<'_, Self>) -> AnyElement {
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
                let (id, label) = self.answer_location_button(
                    (answer, &source),
                    (format_args!("symbol-location:{}", query_id.as_uuid()), cx),
                );
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.navigate_answer_location((query_id, &source), cx);
                    }))
                    .into_any_element()
            }))
            .into_any_element()
    }
}

fn remove_button_id(id: &SymbolId) -> SharedString {
    let side = match id.side() {
        SymbolSide::Base => ":base",
        _ => "",
    };
    SharedString::from(format!(
        "remove-symbol:{}:{}:{}{side}",
        id.file().root().as_uuid(),
        id.file().path().as_str(),
        id.path().join("::")
    ))
}

#[cfg(test)]
mod tests {
    use super::remove_button_id;
    use codeview_model::{FileId, RootId, SymbolId};

    #[test]
    fn remove_buttons_distinguish_identical_symbols_in_different_roots() {
        // Arrange: оба проекта объявляют run в одном и том же относительном пути.
        let symbol = |root| {
            let file = FileId::new(root, "src/lib.rs".parse().unwrap());
            SymbolId::new(file, vec!["run".to_owned()]).unwrap()
        };
        let first = symbol(RootId::new());
        let second = symbol(RootId::new());

        // Act: панель создаёт кнопку для каждого символа.
        let first_button = remove_button_id(&first);
        let second_button = remove_button_id(&second);

        // Assert: пользователь может удалить любой из двух символов отдельно.
        assert_ne!(first_button, second_button);
    }
}
