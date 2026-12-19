use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, WeakEntity, Window, div,
};

use super::ChangeAction;
use crate::CodeView;
use crate::app::history::HistoryAction;

mod options;

impl CodeView {
    pub(crate) fn git_controls(
        owner: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyView {
        cx.new(|cx| GitControls::new(owner, window, cx)).into()
    }

    pub(crate) fn change_block_controls(&self, cx: &Context<'_, Self>) -> impl IntoElement {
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
}

struct GitControls {
    owner: WeakEntity<CodeView>,
    context_lines: options::ContextLines,
    _subscriptions: [Subscription; 2],
}

impl GitControls {
    fn new(owner: &Entity<CodeView>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let canvas = owner.read(cx).canvas.clone();
        let context_lines = options::ContextLines::new(owner, window, cx);
        let owner_subscription = cx.observe(owner, |_, _, cx| cx.notify());
        let canvas_subscription = cx.observe_in(&canvas, window, |controls, canvas, window, cx| {
            controls
                .context_lines
                .sync(canvas.read(cx).diff_options().context, (window, cx));
            cx.notify();
        });
        Self {
            owner: owner.downgrade(),
            context_lines,
            _subscriptions: [owner_subscription, canvas_subscription],
        }
    }

    fn change(&self, action: ChangeAction, cx: &mut App) {
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |view, cx| view.change_action(action, cx));
        }
    }

    fn switch(
        (id, label, action): (&'static str, &'static str, fn(bool) -> ChangeAction),
        (checked, disabled): (bool, bool),
        cx: &Context<'_, Self>,
    ) -> Switch {
        Switch::new(id)
            .small()
            .checked(checked)
            .disabled(disabled)
            .accessibility_label(label)
            .on_change(cx.listener(move |controls, checked, _, cx| {
                controls.change(action(*checked), cx);
            }))
    }

    fn comparison(&self, view: &CodeView, cx: &Context<'_, Self>) -> Div {
        let diff_visible = view.canvas.read(cx).diff_visible();
        let diff = "Diff";
        let only_changed = "Only changed files";
        let diff_switch = Self::switch(
            ("git-diff", diff, ChangeAction::Diff),
            (diff_visible, false),
            cx,
        );
        let changed_switch = Self::switch(
            ("git-only-changed", only_changed, ChangeAction::OnlyChanged),
            (view.changes.only_changed, !view.changes.has_git()),
            cx,
        );
        v_flex()
            .gap_2()
            .child(section_title("Comparison", cx))
            .child(row(diff, diff_switch))
            .child(row("Compare", view.revision_menu(&self.owner)))
            .child(row(only_changed, changed_switch))
            .when(
                view.history.previewing()
                    || view.history.live_branch.is_some()
                    || view.history.snapshot_commit.is_some(),
                |section| section.child(Self::history_actions(view, cx)),
            )
    }

    fn history_actions(view: &CodeView, cx: &Context<'_, Self>) -> Div {
        let previewing = view.history.previewing();
        v_flex()
            .when(
                previewing || view.history.live_branch.is_some(),
                |section| {
                    section.child(
                        h_flex()
                            .gap_2()
                            .when(
                                previewing && view.history.snapshot_commit.is_none(),
                                |row| {
                                    row.child(
                                        Button::new("git-compare-revisions")
                                            .small()
                                            .label("Compare…")
                                            .on_click(cx.listener(|controls, _, window, cx| {
                                                if let Some(owner) = controls.owner.upgrade() {
                                                    owner.update(cx, |view, cx| {
                                                        view.compare_dialog(window, cx);
                                                    });
                                                }
                                            })),
                                    )
                                },
                            )
                            .child(
                                Button::new("git-exit-comparison")
                                    .small()
                                    .label("Back to live")
                                    .on_click(cx.listener(|controls, _, _, cx| {
                                        if let Some(owner) = controls.owner.upgrade() {
                                            owner.update(cx, |view, cx| {
                                                view.history_action(HistoryAction::Exit, cx);
                                            });
                                        }
                                    })),
                            ),
                    )
                },
            )
            .when_some(view.history.snapshot_commit.as_ref(), |section, commit| {
                section.child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "Read-only snapshot · {} · {}",
                            &commit.oid[..7],
                            commit.subject
                        )),
                )
            })
    }
}

impl Render for GitControls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return v_flex();
        };
        let view = owner.read(cx);
        v_flex()
            .w_full()
            .gap_3()
            .text_sm()
            .child(self.comparison(view, cx))
            .child(
                self.diff_view(view, cx)
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border),
            )
    }
}

fn section_title(label: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

fn row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .min_w_0()
        .justify_between()
        .gap_3()
        .child(div().flex_shrink_0().child(label))
        .child(control)
}
