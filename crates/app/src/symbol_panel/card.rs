use codeview_lsp::QueryKind;
use codeview_model::SourceLocation;
use codeview_symbols::AnswerState;
use gpui_kit::component::{
    ActiveTheme, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use super::Group;
use crate::shell::{CodeView, NavigationSection};

const CARD_LOCATION_LIMIT: usize = 3;

impl CodeView {
    pub(crate) fn render_symbol_card(&self, cx: &mut Context<'_, Self>) -> Option<AnyElement> {
        if self.symbols.is_card_dismissed() {
            return None;
        }
        let symbol = self.symbols.current_symbol()?;
        let name = symbol.id().path().join("::");
        let sections = self
            .answer_groups(symbol)
            .map(|group| self.render_card_answer(group, cx))
            .collect::<Vec<_>>();
        Some(
            v_flex()
                .id("symbol-card")
                .test_support()
                .absolute()
                .top_6()
                .right_6()
                .w(rems(19.))
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .shadow_md()
                .child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .p_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .px_2()
                                .text_sm()
                                .font_semibold()
                                .child(name),
                        )
                        .child(
                            Button::new("symbol-card-close")
                                .ghost()
                                .xsmall()
                                .flex_shrink_0()
                                .icon(IconName::Close)
                                .accessibility_label("Close symbol card")
                                .tooltip("Close symbol card")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.symbols.dismiss_card();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .max_h_64()
                        .overflow_y_scrollbar()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .children(sections)
                        .children(self.symbol_error.iter().map(|error| {
                            div()
                                .px_4()
                                .py_2()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(error.clone())
                        })),
                )
                .child(
                    Button::new("symbol-card-details")
                        .ghost()
                        .small()
                        .m_2()
                        .label("Open details")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.set_navigation(NavigationSection::Symbols, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_card_answer(&self, group: Group<'_>, cx: &mut Context<'_, Self>) -> AnyElement {
        let status = group.status();
        let kind = match group {
            Group::Loading(kind) => kind,
            Group::Answer(answer) => answer.kind(),
        };
        let label = if kind == QueryKind::Definition {
            "Definition"
        } else {
            super::kind_label(kind)
        };
        let mut section = v_flex().gap_1().px_4().py_3().child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .id(SharedString::from(format!("symbol-card-status:{kind:?}")))
                        .test_support()
                        .aria_label(status.clone())
                        .child(status),
                ),
        );
        let Group::Answer(answer) = group else {
            return section.into_any_element();
        };
        let query_id = answer.query_id();
        if let AnswerState::Failed { reason } = answer.state() {
            section = section.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(reason.clone()),
            );
        }
        let mut section = section.children(
            answer
                .locations()
                .iter()
                .take(CARD_LOCATION_LIMIT)
                .map(|location| {
                    let source = location.location().clone();
                    Button::new(card_location_id(answer.kind(), &source))
                        .ghost()
                        .xsmall()
                        .w_full()
                        .label(self.location_label(&source))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.navigate_answer_location((query_id, &source), cx);
                        }))
                        .into_any_element()
                }),
        );
        let remaining = answer.locations().len().saturating_sub(CARD_LOCATION_LIMIT);
        if remaining > 0 {
            section = section.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("+{remaining} more")),
            );
        }
        section.into_any_element()
    }
}

fn card_location_id(kind: QueryKind, location: &SourceLocation) -> SharedString {
    let (target, range) = match location {
        SourceLocation::Workspace(location) => {
            (location.file().path().as_str().to_owned(), location.range())
        }
        SourceLocation::External(location) => (location.url().to_string(), location.range()),
    };
    SharedString::from(format!(
        "symbol-card:{kind:?}:{target}:{}",
        range.start().get()
    ))
}
