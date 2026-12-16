use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    popover::Popover,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, Context, Div, Entity, ParentElement, SharedString, Styled, WeakEntity, div, rems,
};

use super::{Choice, CodeView, HistoryAction, Kind, Picker, PopoverState};

impl CodeView {
    pub(crate) fn revision_menu(&self, cx: &Context<'_, Self>) -> Popover {
        let owner = cx.weak_entity();
        let label = self.history.label();
        let close = owner.clone();
        Popover::new("git-revision-popup")
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new("git-diff-base")
                    .outline()
                    .small()
                    .disabled(self.changes.data.repositories.is_empty())
                    .accessibility_label(format!("Compare: {label}"))
                    .child(div().max_w(rems(18.)).truncate().child(label))
                    .icon(IconName::ChevronDown),
            )
            .on_open_change(move |open, window, cx| {
                if !open {
                    let close = close.clone();
                    window.defer(cx, move |_, cx| {
                        if let Some(view) = close.upgrade() {
                            view.update(cx, |view, cx| {
                                view.close_picker();
                                cx.notify();
                            });
                        }
                    });
                }
            })
            .content(move |_, _, cx| {
                let Some(owner) = owner.upgrade() else {
                    return div();
                };
                let view = owner.read(cx);
                let popup = cx.weak_entity();
                if let Some(picker) = &view.history.picker {
                    picker.content((&owner, popup), cx)
                } else {
                    view.source_menu(&owner, &popup)
                }
            })
    }

    fn source_menu(&self, owner: &Entity<Self>, popup: &WeakEntity<PopoverState>) -> Div {
        let live = !self.history.previewing() && self.history.live_branch.is_none();
        let view = owner.downgrade();
        let close = popup.clone();
        let options = [
            ("git-pick-branch", "Compare with branch…", Kind::Branch),
            ("git-pick-commit", "View commit…", Kind::Commit),
        ];
        v_flex()
            .w(rems(16.))
            .gap_1()
            .child(
                Button::new("git-pick-working")
                    .small()
                    .ghost()
                    .label("Working tree")
                    .selected(live)
                    .when(live, |button| button.icon(IconName::Check))
                    .on_click(move |_, window, cx| {
                        if let Some(popup) = close.upgrade() {
                            popup.update(cx, |state, cx| state.dismiss(window, cx));
                        }
                        if let Some(owner) = view.upgrade() {
                            owner.update(cx, |view, cx| {
                                view.history_action(HistoryAction::Exit, cx);
                            });
                        }
                    }),
            )
            .children(options.map(|(id, label, kind)| {
                let owner = owner.downgrade();
                let popup = popup.clone();
                Button::new(id)
                    .ghost()
                    .small()
                    .label(label)
                    .disabled(self.history.busy)
                    .on_click(move |_, window, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |view, cx| {
                                view.open_picker((kind, popup.clone()), (window, cx));
                            });
                        }
                    })
            }))
    }
}

impl Picker {
    fn content(
        &self,
        (owner, popup): (&Entity<CodeView>, WeakEntity<PopoverState>),
        cx: &App,
    ) -> Div {
        let view = owner.read(cx);
        let history = &view.history;
        let heading = match self.kind {
            Kind::Branch => "Compare working tree with".to_owned(),
            Kind::Commit => {
                let branch = history
                    .root
                    .and_then(|id| view.changes.data.repositories.get(&id))
                    .map_or("HEAD", |repo| repo.branch.as_str());
                format!("View commit on {branch}")
            }
        };
        let rows = self.choices.iter().map(|choice| {
            let (id, label) = match choice {
                Choice::Branch(branch) => (
                    format!("git-branch:{}", branch.reference()),
                    branch.name().to_owned(),
                ),
                Choice::Commit(commit) => (
                    format!("git-commit:{}", commit.oid),
                    format!("{}    {}", &commit.oid[..7], commit.subject),
                ),
            };
            let owner = owner.downgrade();
            let popup = popup.clone();
            let choice = choice.clone();
            Button::new(SharedString::from(id))
                .small()
                .ghost()
                .w_full()
                .justify_start()
                .accessibility_label(label.clone())
                .child(div().truncate().child(label))
                .on_click(move |_, window, cx| {
                    if let Some(owner) = owner.upgrade() {
                        owner.update(cx, |view, cx| {
                            view.pick_revision((choice.clone(), &popup), (window, cx));
                        });
                    }
                })
        });
        let more = owner.downgrade();
        v_flex()
            .w(rems(22.))
            .gap_2()
            .text_sm()
            .child(div().truncate().font_semibold().child(heading))
            .child(
                Input::new(&self.input)
                    .id("git-revision-search")
                    .small()
                    .cleanable(true),
            )
            .when_some(history.error.clone(), |list, error| {
                list.child(div().text_color(cx.theme().danger).child(error))
            })
            .when(history.busy, |list| list.child("Loading…"))
            .when(
                !history.busy && history.error.is_none() && self.choices.is_empty(),
                |list| list.child("No matches"),
            )
            .child(
                v_flex()
                    .max_h(rems(18.))
                    .overflow_y_scrollbar()
                    .children(rows)
                    .when(self.more && !history.busy, |list| {
                        list.child(
                            Button::new("git-search-more")
                                .ghost()
                                .small()
                                .label("Load more")
                                .on_click(move |_, _, cx| {
                                    if let Some(owner) = more.upgrade() {
                                        owner
                                            .update(cx, |view, cx| view.search_revisions(true, cx));
                                    }
                                }),
                        )
                    }),
            )
    }
}
