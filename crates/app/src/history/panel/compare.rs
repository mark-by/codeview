use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::{DialogAction, DialogClose, DialogFooter},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, rems,
};

use super::{CodeView, HistoryAction};
use crate::app::git_lines::history::Revision;

struct CompareDraft {
    base: Revision,
    target: Revision,
    choices: Rc<[(Revision, SharedString)]>,
}

#[derive(Clone, Copy)]
enum Side {
    Base,
    Target,
}

impl Side {
    const fn controls(self) -> (&'static str, &'static str) {
        match self {
            Self::Base => ("history-compare-base", "Base"),
            Self::Target => ("history-compare-target", "Target"),
        }
    }

    fn pick(self, draft: &mut CompareDraft, revision: Revision) {
        match self {
            Self::Base => draft.base = revision,
            Self::Target => draft.target = revision,
        }
    }
}

impl CodeView {
    pub(crate) fn compare_dialog(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(root) = self.history.root else {
            return;
        };
        if self.history.busy || window.has_active_dialog(cx) {
            return;
        }
        let (base, target) = self.history.sides();
        let mut choices = vec![(Revision::Working, "Working tree".into())];
        choices.extend(self.history.branches.iter().map(|branch| {
            (
                Revision::Branch(branch.clone()),
                format!("Branch: {branch}").into(),
            )
        }));
        choices.extend(self.history.commits.iter().map(|commit| {
            let revision = Revision::Commit(commit.oid.clone());
            let label = format!("{} · {}", revision.label(), commit.subject).into();
            (revision, label)
        }));
        for revision in [&base, &target] {
            if !choices.iter().any(|(choice, _)| choice == revision) {
                choices.push((revision.clone(), revision.label().into()));
            }
        }
        let draft = cx.new(|_| CompareDraft {
            base,
            target,
            choices: choices.into(),
        });
        let owner = cx.weak_entity();
        let width = rems(32.)
            .to_pixels(window.rem_size())
            .min(window.viewport_size().width);

        window.open_dialog(cx, move |dialog, _, cx| {
            let owner = owner.clone();
            let submit = draft.clone();
            let state = draft.read(cx);
            dialog
                .title("Compare revisions")
                .w(width)
                .child(
                    v_flex()
                        .id("history-compare-dialog")
                        .gap_2()
                        .child(revision_menu(Side::Base, &draft, cx))
                        .child(revision_menu(Side::Target, &draft, cx))
                        .child(swap_button(&draft)),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new().child(
                                Button::new("history-compare-cancel")
                                    .outline()
                                    .label("Cancel"),
                            ),
                        )
                        .child(
                            DialogAction::new().child(
                                Button::new("history-compare-submit")
                                    .primary()
                                    .label("Compare")
                                    .disabled(state.base == state.target),
                            ),
                        ),
                )
                .on_ok(move |_, _, cx| {
                    let state = submit.read(cx);
                    if state.base == state.target {
                        return false;
                    }
                    let action = HistoryAction::Compare(state.base.clone(), state.target.clone());
                    if let Some(owner) = owner.upgrade() {
                        owner.update(cx, |view, cx| {
                            if view.history.root == Some(root) && !view.history.busy {
                                view.history_action(action, cx);
                            }
                        });
                    }
                    true
                })
        });
    }
}

fn revision_menu(side: Side, draft: &Entity<CompareDraft>, cx: &App) -> impl IntoElement {
    let (id, label) = side.controls();
    let state = draft.read(cx);
    let current = match side {
        Side::Base => &state.base,
        Side::Target => &state.target,
    };
    let current = current.clone();
    let choices = Rc::clone(&state.choices);
    let draft = draft.downgrade();
    let selected = match &current {
        Revision::Commit(_) => choices
            .iter()
            .find(|(revision, _)| revision == &current)
            .map_or_else(|| current.label().into(), |(_, label)| label.clone()),
        Revision::Branch(_) | Revision::Working | Revision::Empty => current.label().into(),
    };

    h_flex()
        .gap_3()
        .child(
            div()
                .w_16()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            Button::new(id)
                .outline()
                .small()
                .flex_1()
                .min_w_0()
                .accessibility_label(format!("{label}: {selected}"))
                .child(div().min_w_0().truncate().child(selected))
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |menu, _, _| {
                    choices.iter().fold(menu, |menu, (revision, title)| {
                        let revision = revision.clone();
                        let draft = draft.clone();
                        menu.item(
                            PopupMenuItem::new(title.clone())
                                .checked(current == revision)
                                .on_click(move |_, window, cx| {
                                    if let Some(draft) = draft.upgrade() {
                                        draft.update(cx, |state, cx| {
                                            side.pick(state, revision.clone());
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }
                                }),
                        )
                    })
                }),
        )
}

fn swap_button(draft: &Entity<CompareDraft>) -> Button {
    let draft = draft.downgrade();
    Button::new("history-compare-swap")
        .ghost()
        .small()
        .label("Swap revisions")
        .on_click(move |_, window, cx| {
            if let Some(draft) = draft.upgrade() {
                draft.update(cx, |state, cx| {
                    std::mem::swap(&mut state.base, &mut state.target);
                    cx.notify();
                });
                window.refresh();
            }
        })
}
