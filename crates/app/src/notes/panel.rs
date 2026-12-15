use std::rc::Rc;

use codeview_persistence::{Note, NoteId, NoteSource, WorkspaceSettings};
use gpui_kit::component::{ActiveTheme as _, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{NoteAction, NoteFilter};
use crate::CodeView;

mod body;
mod card;
mod chrome;
mod dialog;
mod menu;

use card::card_height;
pub(super) use card::visible_rows;

impl CodeView {
    pub(super) fn open_in_notes(&mut self, id: NoteId, cx: &mut Context<'_, Self>) {
        let Some(index) = self
            .settings
            .iter()
            .flat_map(WorkspaceSettings::notes)
            .filter(|note| note_visible(note, NoteFilter::All))
            .position(|note| note.id() == id)
        else {
            return;
        };
        self.notes.reset_panel_selection();
        self.notes.open = true;
        self.notes.filter = NoteFilter::All;
        self.notes.excerpt = None;
        self.notes.collapsed.remove(&id);
        self.notes.highlighted = Some(id);
        self.notes.scroll.scroll_to_item(index, ScrollStrategy::Top);
        cx.notify();
    }

    pub(crate) fn notes_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let notes = self
            .settings
            .as_ref()
            .map(WorkspaceSettings::notes)
            .unwrap_or_default();
        let visible = notes
            .iter()
            .enumerate()
            .filter(|(_, note)| note_visible(note, self.notes.filter))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let item_sizes = Rc::new(
            visible
                .iter()
                .filter_map(|index| notes.get(*index))
                .map(|note| {
                    let height = card_height(
                        note,
                        self.notes.collapsed.contains(&note.id()),
                        self.notes
                            .content
                            .get(&note.id())
                            .map_or(1, |content| content.rows),
                    );
                    size(px(0.), px(height))
                })
                .collect::<Vec<_>>(),
        );
        let count = notes.iter().filter(|note| !note.trashed()).count();
        let has_visible = !visible.is_empty();
        let list_indexes = visible;

        v_flex()
            .id("notes-panel")
            .test_support()
            .w(rems(25.))
            .max_w_full()
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .child(self.notes_header(count, cx))
            .child(self.notes_toolbar(has_visible, cx))
            .when(!has_visible, |panel| {
                panel.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .p_4()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(if self.notes.filter == NoteFilter::Trash {
                            "Trash is empty"
                        } else {
                            "No notes to show"
                        }),
                )
            })
            .when(has_visible, |panel| {
                let entity = cx.entity();
                panel.child(
                    v_virtual_list(
                        entity,
                        "notes-list",
                        item_sizes,
                        move |view, range, _, cx| {
                            range
                                .filter_map(|index| {
                                    let note_index = *list_indexes.get(index)?;
                                    let note = view.settings.as_ref()?.notes().get(note_index)?;
                                    Some(view.note_card(note, cx))
                                })
                                .collect()
                        },
                    )
                    .track_scroll(&self.notes.scroll)
                    .flex_1()
                    .min_h_0()
                    .w_full(),
                )
            })
    }

    fn run_note_action(&mut self, action: NoteAction, cx: &mut Context<'_, Self>) {
        if let Err(error) = self.note_action(action, cx) {
            self.error = Some(error.into());
            cx.notify();
        }
    }
}

pub(super) fn dispatch_note(owner: &WeakEntity<CodeView>, action: NoteAction, cx: &mut App) {
    if let Some(owner) = owner.upgrade() {
        owner.update(cx, |view, cx| view.run_note_action(action, cx));
    }
}

fn file_count(note: &Note) -> String {
    match note.files().len() {
        1 => "1 file".into(),
        count => format!("{count} files"),
    }
}

fn note_visible(note: &Note, filter: NoteFilter) -> bool {
    if note.trashed() {
        return filter == NoteFilter::Trash;
    }
    match filter {
        NoteFilter::All => true,
        NoteFilter::Human => matches!(note.source(), NoteSource::Human),
        NoteFilter::Agent => matches!(note.source(), NoteSource::Agent(_)),
        NoteFilter::Trash => false,
    }
}
