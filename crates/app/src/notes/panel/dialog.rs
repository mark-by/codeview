use codeview_persistence::NoteId;
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{DialogAction, DialogClose, DialogFooter},
    input::{Input, InputState, Textarea, TextareaState},
    notification::Notification,
    v_flex,
};
use gpui_kit::{
    AppContext, Context, Focusable, InteractiveElement, ParentElement, Styled, TestSupportExt,
    Window,
};

use super::{CodeView, NoteAction};

pub(super) struct NoteDraft {
    id: Option<NoteId>,
    title: String,
    body: String,
}

impl NoteDraft {
    pub(super) const fn edit(id: NoteId, title: String, body: String) -> Self {
        Self {
            id: Some(id),
            title,
            body,
        }
    }

    const fn new(body: String) -> Self {
        Self {
            id: None,
            title: String::new(),
            body,
        }
    }
}

impl CodeView {
    pub(crate) fn new_note_dialog(
        body: String,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        Self::note_dialog(NoteDraft::new(body), (window, cx));
    }

    pub(super) fn edit_note_dialog(draft: NoteDraft, ui: (&mut Window, &mut Context<'_, Self>)) {
        Self::note_dialog(draft, ui);
    }

    fn note_dialog(draft: NoteDraft, (window, cx): (&mut Window, &mut Context<'_, Self>)) {
        let NoteDraft { id, title, body } = draft;
        if window.has_active_dialog(cx) {
            return;
        }
        let owner = cx.weak_entity();
        let title_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Title (optional)")
                .default_value(title)
        });
        let body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Write a Markdown note…")
                .default_value(body)
        });
        let focus = body_input.read(cx).focus_handle(cx);
        let heading = if id.is_some() {
            "Edit note"
        } else {
            "Add note"
        };
        let submit = if id.is_some() { "Save" } else { "Add" };

        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let title_for_submit = title_input.clone();
            let body_for_submit = body_input.clone();
            dialog
                .title(heading)
                .child(
                    v_flex()
                        .id("note-dialog")
                        .test_support()
                        .gap_3()
                        .child(
                            v_flex().gap_1().child("Title").child(
                                Input::new(&title_input)
                                    .id("note-title-input")
                                    .aria_label("Note title"),
                            ),
                        )
                        .child(
                            v_flex().gap_1().child("Markdown").child(
                                Textarea::new(&body_input)
                                    .accessibility_id("note-body-input")
                                    .aria_label("Note Markdown")
                                    .h_40(),
                            ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new()
                                .child(Button::new("note-cancel").outline().label("Cancel")),
                        )
                        .child(
                            DialogAction::new()
                                .child(Button::new("note-save").primary().label(submit)),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    let title = title_for_submit.read(cx).value().to_string();
                    let body = body_for_submit.read(cx).value().to_string();
                    if body.trim().is_empty() {
                        window.push_notification(
                            Notification::error("Write the note text before saving"),
                            cx,
                        );
                        return false;
                    }
                    let action = match id {
                        Some(id) => NoteAction::Update(id, title, body),
                        None => NoteAction::Add(title, body),
                    };
                    let Some(owner) = owner.upgrade() else {
                        return true;
                    };
                    owner.update(cx, |view, cx| match view.note_action(action, cx) {
                        Ok(()) => true,
                        Err(error) => {
                            window.push_notification(Notification::error(error), cx);
                            false
                        }
                    })
                })
        });
        window.on_next_frame(move |window, cx| {
            if window.has_active_dialog(cx) {
                focus.focus(window, cx);
            }
        });
    }

    pub(super) fn confirm_trash_all((window, cx): (&mut Window, &mut Context<'_, Self>)) {
        let owner = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            dialog
                .title("Move all notes to Trash?")
                .description("You can restore the notes from the Trash filter.")
                .confirm()
                .ok_text("Move to Trash")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    owner.upgrade().is_none_or(|owner| {
                        owner.update(cx, |view, cx| {
                            match view.note_action(NoteAction::TrashAll, cx) {
                                Ok(()) => true,
                                Err(error) => {
                                    window.push_notification(Notification::error(error), cx);
                                    false
                                }
                            }
                        })
                    })
                })
        });
    }
}
