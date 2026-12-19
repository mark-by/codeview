use codeview_persistence::Note;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex, menu::ContextMenuExt as _, switch::Switch, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, div,
};

use super::{CodeView, NoteAction, dispatch_note, menu::note_context_menu};

impl CodeView {
    pub(super) fn note_card(&self, note: &Note, cx: &mut Context<'_, Self>) -> AnyElement {
        let id = note.id();
        let collapsed = self.notes.collapsed.contains(&id);
        let pinned = self.notes.pinned.range((id, 0)..=(id, usize::MAX)).count();
        let selected = pinned > 0
            && pinned
                == self
                    .note_links(id)
                    .iter()
                    .filter(|link| link.target.is_some())
                    .count();
        let highlighted = self.notes.highlighted == Some(id) || selected;
        let border = if highlighted {
            crate::app::notes::connector::note_ink(cx)
        } else if self.notes.active == Some(id) {
            cx.theme().primary
        } else {
            cx.theme().border
        };

        div()
            .id(SharedString::from(format!("note-{id}")))
            .aria_selected(highlighted)
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px_3()
            .py_2()
            .child(
                v_flex()
                    .id(SharedString::from(format!("note-card-{id}")))
                    .when(!collapsed && !note.trashed(), |card| {
                        card.on_click(cx.listener(move |view, _, _, cx| {
                            view.run_note_action(NoteAction::SelectLinks(id), cx);
                        }))
                    })
                    .w_full()
                    .min_w_0()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(border)
                    .bg(cx.theme().popover)
                    .when(highlighted, |card| card.bg(cx.theme().list_active))
                    .text_sm()
                    .when(!note.title().trim().is_empty() || pinned > 0, |card| {
                        card.child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(SharedString::from(note.title().to_owned())),
                                )
                                .when(pinned > 0, |row| {
                                    row.child(
                                        div()
                                            .text_xs()
                                            .text_color(crate::app::notes::connector::note_ink(cx))
                                            .child(format!("{pinned} pinned ·")),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("note-clear-{id}")))
                                            .ghost()
                                            .xsmall()
                                            .label("Clear")
                                            .tooltip("Clear pinned links (Esc)")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                cx.stop_propagation();
                                                view.run_note_action(
                                                    NoteAction::ClearLinks(id),
                                                    cx,
                                                );
                                            })),
                                    )
                                }),
                        )
                    })
                    .child(self.note_body(note, cx))
                    .when(!collapsed && has_switch(note), |card| {
                        card.child(self.note_focus(note, cx))
                    })
                    .context_menu(note_context_menu(note, collapsed, cx)),
            )
            .into_any_element()
    }

    fn note_focus(&self, note: &Note, cx: &Context<'_, Self>) -> impl IntoElement {
        let id = note.id();
        let owner = cx.weak_entity();
        let active = self.notes.active == Some(id);
        h_flex()
            .id(SharedString::from(format!("note-follow-{id}")))
            .on_click(|_, _, cx| cx.stop_propagation())
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .mt_2()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Icon::new(IconName::Focus)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().flex_1().text_sm().child("Only files in this note"))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(super::file_count(note)),
            )
            .child(
                Switch::new(SharedString::from(format!("note-focus-{id}")))
                    .accessibility_label("Only files in this note")
                    .checked(active)
                    .on_change(move |_, _, cx| {
                        dispatch_note(&owner, NoteAction::Focus(id), cx);
                    }),
            )
    }
}

fn has_switch(note: &Note) -> bool {
    !note.trashed() && !note.files().is_empty()
}
