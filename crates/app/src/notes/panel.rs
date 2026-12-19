use codeview_persistence::{Note, NoteId, NoteSource, WorkspaceSettings};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Empty, InteractiveElement, IntoElement, ListOffset, ParentElement, Styled,
    TestSupportExt, WeakEntity, div, list, px,
};

use super::{NoteAction, NoteFilter};
use crate::CodeView;

mod body;
mod card;
mod chrome;
mod dialog;
mod menu;

impl CodeView {
    pub(super) fn open_in_notes(&mut self, id: NoteId, cx: &mut Context<'_, Self>) {
        let mut visible = self
            .settings
            .iter()
            .flat_map(WorkspaceSettings::notes)
            .filter(|note| note_visible(note, NoteFilter::All));
        let Some(index) = visible.position(|note| note.id() == id) else {
            return;
        };
        let count = index.saturating_add(1).saturating_add(visible.count());
        self.notes.reset_panel_selection();
        self.notes.open = true;
        self.notes.set_filter(NoteFilter::All);
        self.notes.excerpt = None;
        self.notes.collapsed.remove(&id);
        self.notes.highlighted = Some(id);
        self.sync_note_list(count);
        self.notes.scroll.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    pub(crate) fn notes_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let notes = self
            .settings
            .as_ref()
            .map_or(&[][..], WorkspaceSettings::notes);
        let visible = notes
            .iter()
            .enumerate()
            .filter(|(_, note)| note_visible(note, self.notes.filter))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        self.sync_note_list(visible.len());
        let count = notes.iter().filter(|note| !note.trashed()).count();
        let has_visible = !visible.is_empty();

        v_flex()
            .id("notes-panel")
            .test_support()
            .w_full()
            .h_full()
            .flex_shrink_0()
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
                    list(self.notes.scroll.clone(), move |index, _, cx| {
                        entity.update(cx, |view, cx| {
                            let note = visible
                                .get(index)
                                .zip(view.settings.as_ref())
                                .and_then(|(index, settings)| settings.notes().get(*index));
                            note.map_or_else(
                                || Empty.into_any_element(),
                                |note| view.note_card(note, cx),
                            )
                        })
                    })
                    .flex_1()
                    .min_h_0()
                    .w_full(),
                )
            })
    }

    fn sync_note_list(&self, count: usize) {
        if self.notes.scroll.item_count() != count {
            self.notes.scroll.reset(count);
        }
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
