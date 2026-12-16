use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, Div, ParentElement, Styled, div, uniform_list};

use super::SearchStatus;
use crate::app::shell::CodeView;

impl CodeView {
    pub(crate) fn render_code_search(&self, cx: &Context<'_, Self>) -> Div {
        let ready = self.search_index.is_some();
        let has_matches = self
            .code_search
            .results
            .as_ref()
            .is_some_and(|results| !results.hits().is_empty());
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                Input::new(&self.code_query)
                    .id("find-in-code")
                    .small()
                    .disabled(!ready)
                    .cleanable(true)
                    .suffix(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("search-code-case")
                                    .ghost()
                                    .xsmall()
                                    .selected(self.code_search.case_sensitive)
                                    .label("Aa")
                                    .tooltip("Match case")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.toggle_code_case(cx);
                                    })),
                            )
                            .child(
                                Button::new("search-code-regex")
                                    .ghost()
                                    .xsmall()
                                    .selected(self.code_search.regex)
                                    .label(".*")
                                    .tooltip("Use regular expressions")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.toggle_code_regex(cx);
                                    })),
                            ),
                    ),
            )
            .child(
                Input::new(&self.code_mask)
                    .id("search-code-mask")
                    .small()
                    .disabled(!ready)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::ListFilter).small()),
            )
            .child(self.render_code_summary(has_matches, cx))
            .child(self.render_code_results(cx))
    }

    fn render_code_summary(&self, has_matches: bool, cx: &Context<'_, Self>) -> Div {
        let search = &self.code_search;
        let summary = match &search.status {
            SearchStatus::Idle => String::new(),
            SearchStatus::Running(progress) => format!(
                "Searching {}/{} · {} matches",
                progress.scanned, progress.total, progress.matches
            ),
            SearchStatus::Complete => search.results.as_ref().map_or_else(String::new, |results| {
                let matches = results.hits().len();
                let files = results.groups().len();
                format!(
                    "{} {} in {} {}",
                    matches,
                    plural(matches, "match", "matches"),
                    files,
                    plural(files, "file", "files")
                )
            }),
            SearchStatus::Cancelled => "Search cancelled".to_owned(),
            SearchStatus::Failed(_) => "Search failed".to_owned(),
        };
        h_flex()
            .w_full()
            .min_h_8()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .when(matches!(search.status, SearchStatus::Running(_)), |row| {
                row.child(
                    Button::new("search-code-cancel")
                        .ghost()
                        .xsmall()
                        .label("Cancel")
                        .on_click(cx.listener(|view, _, _, cx| view.cancel_code_search(cx))),
                )
            })
            .child(
                Button::new("search-code-previous")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronUp)
                    .disabled(!has_matches)
                    .accessibility_label("Previous match")
                    .tooltip("Previous match")
                    .on_click(cx.listener(|view, _, _, cx| view.move_code_match(-1, cx))),
            )
            .child(
                Button::new("search-code-next")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronDown)
                    .disabled(!has_matches)
                    .accessibility_label("Next match")
                    .tooltip("Next match")
                    .on_click(cx.listener(|view, _, _, cx| view.move_code_match(1, cx))),
            )
    }

    fn render_code_results(&self, cx: &Context<'_, Self>) -> Div {
        let search = &self.code_search;
        let mut content = v_flex().flex_1().min_h_0();
        if let SearchStatus::Failed(error) = &search.status {
            return content.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        if matches!(search.status, SearchStatus::Complete)
            && search
                .results
                .as_ref()
                .is_some_and(|results| results.hits().is_empty())
        {
            return content.child(empty_code_message("No code matches", cx));
        }
        if search.rows.is_empty() {
            return content;
        }
        content = content.child(
            uniform_list(
                "search-code-results",
                search.rows.len(),
                cx.processor(|view, visible: std::ops::Range<usize>, _, cx| {
                    visible
                        .filter_map(|row| view.code_search.render_row(row, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&search.scroll)
            .flex_1()
            .min_h_0(),
        );
        content
    }
}

fn empty_code_message(message: &'static str, cx: &App) -> Div {
    div()
        .p_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(message)
}

const fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}
