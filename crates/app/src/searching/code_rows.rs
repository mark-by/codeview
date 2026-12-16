use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable as _, h_flex};
use gpui_kit::{Context, ParentElement, SharedString, Styled, div};

use super::{CodeSearch, GroupRow, SearchRow};
use crate::app::searching::result_key;
use crate::app::shell::CodeView;

impl CodeSearch {
    pub(super) fn render_row(&self, row: usize, cx: &Context<'_, CodeView>) -> Option<Button> {
        let row = self.rows.get(row)?;
        match row {
            SearchRow::Group(group) => self.render_group(group, cx),
            SearchRow::Match(hit) => self.render_match(*hit, cx),
        }
    }

    fn render_group(&self, group: &GroupRow, cx: &Context<'_, CodeView>) -> Option<Button> {
        let GroupRow { file, matches } = group;
        let index = self.source.as_ref()?;
        let path = index.display_path(file);
        let key = result_key(index, file.root(), file.path());
        let (directory, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let collapsed = self.collapsed.contains(file);
        let file = file.clone();
        Some(
            Button::new(SharedString::from(format!("search-code-group:{key}")))
                .ghost()
                .xsmall()
                .w_full()
                .h_8()
                .aria_expanded(!collapsed)
                .accessibility_label(format!("{path}, {matches} matches"))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        }))
                        .child(Icon::new(IconName::FileCode).text_color(cx.theme().info))
                        .child(div().text_sm().child(name.to_owned()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(directory.to_owned()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(matches.to_string()),
                        ),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.toggle_code_group(&file, cx);
                })),
        )
    }

    fn render_match(&self, hit: usize, cx: &Context<'_, CodeView>) -> Option<Button> {
        let found = self.results.as_ref()?.hits().get(hit)?;
        let location = found.location();
        let index = self.source.as_ref()?;
        let file = location.file();
        let key = result_key(index, file.root(), file.path());
        let offset = location.range().start().get();
        let snippet = index.snippet(found).map(str::trim).unwrap_or_default();
        let label = format!("{}:{}", index.display_path(file), found.line().get());
        Some(
            Button::new(SharedString::from(format!("search-code:{key}:{offset}")))
                .ghost()
                .xsmall()
                .selected(self.selected == Some(hit))
                .w_full()
                .h_8()
                .accessibility_label(format!("{label} {snippet}"))
                .tooltip(label)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div()
                                .w_8()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(found.line().get().to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .child(snippet.to_owned()),
                        ),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.select_code_match(hit, cx);
                })),
        )
    }
}
