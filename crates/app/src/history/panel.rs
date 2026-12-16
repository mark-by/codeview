use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div,
    uniform_list,
};

use super::HistoryAction;
use crate::app::{CodeView, git_lines::history::Commit};

mod compare;
mod menus;

impl CodeView {
    pub(crate) fn history_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let history = &self.history;
        let comparison = history.comparison.as_ref();
        let repositories = &self.changes.data.repositories;

        v_flex()
            .id("history-panel")
            .flex_1()
            .min_h_0()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .font_semibold()
                    .child(if comparison.is_some() {
                        "Comparison"
                    } else {
                        "History"
                    }),
            )
            .when(repositories.len() > 1, |panel| {
                panel.child(self.history_project_menu(cx))
            })
            .when_some(history.error.clone(), |panel, error| {
                panel.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .when(history.busy, |panel| {
                panel.child(history_hint("Loading…", cx))
            })
            .when_some(comparison, |panel, (base, target)| {
                panel
                    .child(history_hint(format!("Base: {}", base.label()), cx))
                    .child(history_hint(format!("Target: {}", target.label()), cx))
                    .child(self.changes_panel(cx))
            })
            .when(comparison.is_none(), |panel| {
                panel
                    .child(self.history_branch_menu(cx))
                    .child(self.history_working_tree(cx))
                    .child(self.history_commit_list(cx))
                    .child(self.history_selection_actions(cx))
            })
            .child(
                Button::new("history-exit")
                    .ghost()
                    .small()
                    .flex_shrink_0()
                    .label(if comparison.is_some() {
                        "Exit comparison"
                    } else {
                        "Return to working tree"
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.history_action(HistoryAction::Exit, cx);
                    })),
            )
    }

    fn history_working_tree(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let count = self.history.root.map(|root| {
            self.changes
                .data
                .files
                .keys()
                .filter(|file| file.root() == root)
                .count()
        });
        h_flex()
            .id("history-working-tree")
            .flex_shrink_0()
            .justify_between()
            .px_1()
            .child("Working tree")
            .when_some(count, |row, count| {
                row.child(history_hint(count.to_string(), cx))
            })
    }

    fn history_commit_list(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let history = &self.history;
        let list = v_flex().flex_1().min_h_0().when(
            history.commits.is_empty() && !history.busy && history.error.is_none(),
            |list| {
                let label = if self.changes.data.repositories.is_empty() {
                    "No Git repositories"
                } else {
                    "No commits to show"
                };
                list.child(history_hint(label, cx))
            },
        );
        let list = list.child(
            uniform_list(
                "history-commits",
                history.commits.len(),
                cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| {
                            let commit = view.history.commits.get(index)?;
                            let first = index
                                .checked_sub(1)
                                .and_then(|i| view.history.commits.get(i))
                                .is_none_or(|previous| previous.day != commit.day);
                            let day = if first { commit.day.as_str() } else { "" };
                            Some(
                                h_flex()
                                    .h_8()
                                    .min_w_0()
                                    .child(history_hint(day.to_owned(), cx).w_20().flex_shrink_0())
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(view.history_commit_row(commit, cx)),
                                    ),
                            )
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0(),
        );
        list.when(history.more, |list| {
            list.child(
                Button::new("history-more")
                    .ghost()
                    .small()
                    .flex_shrink_0()
                    .label("Load more…")
                    .disabled(history.busy)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.history_action(HistoryAction::More, cx);
                    })),
            )
        })
    }

    fn history_commit_row(&self, commit: &Commit, cx: &Context<'_, Self>) -> Button {
        let selected = self.history.selected.contains(&commit.oid);
        let oid = commit.oid.clone();
        Button::new(SharedString::from(format!("history-commit:{oid}")))
            .ghost()
            .small()
            .w_full()
            .flex_shrink_0()
            .selected(selected)
            .accessibility_label(format!(
                "{}, {} {}",
                commit.subject, commit.day, commit.time
            ))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .when(selected, |row| row.child("✓"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(commit.subject.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(commit.time.clone()),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.history_action(HistoryAction::Select(oid.clone()), cx);
            }))
    }

    fn history_selection_actions(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let count = self.history.selected.len();
        v_flex()
            .gap_1()
            .flex_shrink_0()
            .when(count > 0, |actions| {
                actions
                    .child(history_hint(
                        if count == 1 {
                            "1 commit".to_owned()
                        } else {
                            format!("{count} commits")
                        },
                        cx,
                    ))
                    .child(
                        Button::new("history-snapshot")
                            .ghost()
                            .small()
                            .label("View snapshot")
                            .disabled(self.history.busy)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.history_action(HistoryAction::Snapshot, cx);
                            })),
                    )
            })
            .child(
                Button::new("history-compare")
                    .outline()
                    .small()
                    .label(if count > 0 {
                        "Compare selection…"
                    } else {
                        "Compare revisions…"
                    })
                    .disabled(self.history.root.is_none() || self.history.busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.compare_dialog(window, cx);
                    })),
            )
    }
}

fn history_hint(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .px_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(label.into())
}
