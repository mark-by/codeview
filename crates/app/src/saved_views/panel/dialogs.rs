use codeview_persistence::SavedViewId;
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{DialogAction, DialogClose, DialogFooter},
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{AppContext, Context, Focusable, ParentElement, SharedString, Styled, Window};

use super::{CodeView, ViewAction};

pub(super) enum NamePrompt {
    Save,
    Rename(SavedViewId, SharedString),
}

impl CodeView {
    pub(crate) fn prompt_save_view(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.settings.is_none() {
            window.push_notification(
                gpui_kit::component::notification::Notification::error("Open a folder first"),
                cx,
            );
            return;
        }
        Self::prompt_view_name(NamePrompt::Save, (window, cx));
    }

    pub(super) fn prompt_view_name(
        prompt: NamePrompt,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let (title, submit, initial, id) = match prompt {
            NamePrompt::Save => ("Save current view", "Save", "".into(), None),
            NamePrompt::Rename(id, name) => ("Rename view", "Rename", name, Some(id)),
        };
        let owner = cx.weak_entity();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("View name")
                .default_value(initial)
        });
        let focus = input.read(cx).focus_handle(cx);
        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let input_for_submit = input.clone();
            dialog
                .title(title)
                .child(
                    v_flex()
                        .gap_2()
                        .child("Name")
                        .child(Input::new(&input).id("saved-view-name")),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new()
                                .child(Button::new("saved-view-cancel").outline().label("Cancel")),
                        )
                        .child(
                            DialogAction::new()
                                .child(Button::new("saved-view-submit").primary().label(submit)),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    let Some(owner) = owner.upgrade() else {
                        return true;
                    };
                    let name = input_for_submit.read(cx).value().to_string();
                    let action = match id {
                        None => ViewAction::Save(name),
                        Some(id) => ViewAction::Rename(id, name),
                    };
                    owner.update(cx, |view, cx| {
                        view.run_saved_view_action(action, (window, cx))
                    })
                })
        });
        window.on_next_frame(move |window, cx| {
            if window.has_active_dialog(cx) {
                focus.focus(window, cx);
            }
        });
    }

    pub(super) fn confirm_remove_view(
        (id, name): (SavedViewId, &str),
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let title = format!("Remove “{name}”?");
        let owner = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            dialog
                .title(title.clone())
                .description("This removes the saved view, not any project files.")
                .confirm()
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    owner.upgrade().is_none_or(|owner| {
                        owner.update(cx, |view, cx| {
                            view.run_saved_view_action(ViewAction::Remove(id), (window, cx))
                        })
                    })
                })
        });
    }
}
