use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    switch::Switch,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div};

use super::ChangeAction;
use crate::CodeView;

mod options;

impl CodeView {
    pub(crate) fn changes_bar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let visible = self.canvas.read(cx).diff_visible();
        let owner = cx.weak_entity();
        let toggle = Switch::new("git-diff")
            .accessibility_label("Diff")
            .checked(visible)
            .on_change(move |checked, _, cx| {
                if let Some(owner) = owner.upgrade() {
                    owner.update(cx, |view, cx| {
                        view.change_action(ChangeAction::Diff(*checked), cx);
                    });
                }
            });

        h_flex()
            .w_full()
            .min_h_12()
            .flex_shrink_0()
            .items_center()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .bg(cx.theme().title_bar)
            .text_sm()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_3()
                    .child(div().flex_shrink_0().child("Diff"))
                    .child(toggle)
                    .child(self.revision_menu(cx)),
            )
            .when(
                self.history.previewing() && self.history.snapshot_commit.is_none(),
                |bar| {
                    bar.child(
                        Button::new("git-compare-revisions")
                            .small()
                            .label("Compare…")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.compare_dialog(window, cx);
                            })),
                    )
                },
            )
            .when(
                self.history.previewing() || self.history.live_branch.is_some(),
                |bar| {
                    bar.child(
                        Button::new("git-exit-comparison")
                            .small()
                            .label("Back to live")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.history_action(crate::app::history::HistoryAction::Exit, cx);
                            })),
                    )
                },
            )
            .when(visible, |bar| {
                bar.child(self.diff_modes(cx)).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1()
                        .child(self.change_block_controls(cx))
                        .child(Self::diff_options_popover(cx)),
                )
            })
            .child(div().flex_1())
            .child(self.changed_files_menu(cx))
            .when_some(self.history.snapshot_commit.as_ref(), |bar, commit| {
                bar.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .text_xs()
                        .child(div().truncate().child(format!(
                            "Read-only snapshot   ·   {}   ·   {}",
                            &commit.oid[..7],
                            commit.subject
                        )))
                        .child(div().text_color(cx.theme().muted_foreground).child("Esc")),
                )
            })
    }

    fn change_block_controls(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let count = self.changes.blocks.len();
        let position = self.changes.active.saturating_add(1).min(count);

        h_flex()
            .flex_shrink_0()
            .gap_1()
            .child(
                Button::new("git-diff-previous")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .disabled(count == 0)
                    .accessibility_label("Previous change block")
                    .tooltip("Previous change block")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.change_action(ChangeAction::Previous, cx);
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{position} / {count}")),
            )
            .child(
                Button::new("git-diff-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .disabled(count == 0)
                    .accessibility_label("Next change block")
                    .tooltip("Next change block")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.change_action(ChangeAction::Next, cx);
                    })),
            )
    }

    fn changed_files_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let only_changed = self.changes.only_changed;
        let choices = [("All files", false), ("Only changed files", true)];

        Button::new("git-diff-file-filter")
            .ghost()
            .small()
            .flex_shrink_0()
            .icon(IconName::ListFilter)
            .label(if only_changed {
                choices[1].0
            } else {
                choices[0].0
            })
            .accessibility_label("Filter graph files")
            .tooltip("Filter graph files")
            .dropdown_menu(move |menu, _, _| {
                choices.into_iter().fold(
                    menu.accessibility_label("Filter graph files"),
                    |menu, (label, changed)| {
                        let owner = owner.clone();
                        menu.item(
                            PopupMenuItem::new(label)
                                .checked(changed == only_changed)
                                .on_click(move |_, _, cx| {
                                    if let Some(owner) = owner.upgrade() {
                                        owner.update(cx, |view, cx| {
                                            view.change_action(
                                                ChangeAction::OnlyChanged(changed),
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        )
                    },
                )
            })
    }
}
