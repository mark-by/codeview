use codeview_persistence::{Note, NoteId};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, ClickEvent, Context, SharedString, WeakEntity, Window};

use super::{CodeView, NoteAction, dialog::NoteDraft, dispatch_note};

pub(super) fn note_context_menu(
    note: &Note,
    collapsed: bool,
    cx: &Context<'_, CodeView>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static {
    let owner = cx.weak_entity();
    let id = note.id();
    let title = note.title().to_owned();
    let body = note.body().to_owned();
    let trashed = note.trashed();
    move |menu, _, _| {
        note_menu(
            menu,
            &owner,
            MenuNote {
                id,
                title: &title,
                body: &body,
                trashed,
                collapsed,
            },
        )
    }
}

#[derive(Clone, Copy)]
struct MenuNote<'a> {
    id: NoteId,
    title: &'a str,
    body: &'a str,
    trashed: bool,
    collapsed: bool,
}

fn note_menu(menu: PopupMenu, owner: &WeakEntity<CodeView>, note: MenuNote<'_>) -> PopupMenu {
    let id = note.id;
    let menu = menu.label(note_menu_title(note.title)).separator();
    if note.trashed {
        return menu.item(
            PopupMenuItem::new("Restore")
                .on_click(note_menu_action(owner, NoteAction::Restore(id))),
        );
    }
    let collapse = collapse_label(note.collapsed);
    let title = note.title.to_owned();
    let body = note.body.to_owned();
    let edit_owner = owner.clone();
    menu.item(PopupMenuItem::new("Edit…").on_click(move |_, window, cx| {
        if let Some(owner) = edit_owner.upgrade() {
            owner.update(cx, |_, cx| {
                CodeView::edit_note_dialog(
                    NoteDraft::edit(id, title.clone(), body.clone()),
                    (window, cx),
                );
            });
        }
    }))
    .item(PopupMenuItem::new(collapse).on_click(note_menu_action(owner, NoteAction::Collapse(id))))
    .separator()
    .item(
        PopupMenuItem::new("Move to Trash")
            .on_click(note_menu_action(owner, NoteAction::Trash(id))),
    )
}

pub(super) fn note_menu_title(title: &str) -> SharedString {
    if title.trim().is_empty() {
        SharedString::from("Note")
    } else {
        SharedString::from(title.to_owned())
    }
}

const fn collapse_label(collapsed: bool) -> &'static str {
    if collapsed { "Expand" } else { "Collapse" }
}

pub(super) fn note_menu_action(
    owner: &WeakEntity<CodeView>,
    action: NoteAction,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let owner = owner.clone();
    move |_, _, cx| dispatch_note(&owner, action.clone(), cx)
}
