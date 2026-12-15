use codeview_canvas::CanvasMode;
use codeview_persistence::{Note, NoteId};
use gpui_kit::component::{ActiveTheme as _, h_flex, text::TextView};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::CodeView;
use crate::notes::{Target, connector::capture_note_link_bounds};

#[path = "link_control.rs"]
mod link_control;

impl CodeView {
    pub(in crate::notes) fn follow_note_target(
        &mut self,
        (id, index, fit): (NoteId, usize, bool),
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        let target = self.note_target((id, index))?.clone();
        if target.location().is_some() && self.canvas.read(cx).mode() == CanvasMode::TreeMap {
            self.set_mode(CanvasMode::Graph, cx);
        }
        self.canvas.update(cx, |canvas, cx| match &target {
            Target::File(file) => canvas.reveal_note_file((file, fit), cx),
            Target::Line(location) => canvas.reveal_note_lines((location, fit), cx),
            Target::Symbol(location) => canvas.reveal_note_symbol((location, fit), cx),
        });
        self.view_state_changed(cx);
        Ok(())
    }

    pub(super) fn note_body(&self, note: &Note, cx: &mut Context<'_, Self>) -> Div {
        let id = note.id();
        if self.notes.collapsed.contains(&id) {
            return div().child(
                inert_markdown(SharedString::from(format!("note-body-{id}")), note.body())
                    .max_lines(2),
            );
        }
        let links = self.note_links(id);
        if links.is_empty() {
            return div().child(inert_markdown(
                SharedString::from(format!("note-body-{id}")),
                note.body(),
            ));
        }

        let mut offset = 0;
        let mut body = h_flex().w_full().flex_wrap().items_center().gap_x_1();
        for (index, link) in links.iter().enumerate() {
            if let Some(text) = note
                .body()
                .get(offset..link.span.start)
                .filter(|text| !text.is_empty())
            {
                body = body.child(markdown_fragment(id, index, text));
            }
            offset = link.span.end;
            body = if link.target.is_some() {
                body.child(link_control::NoteLink {
                    owner: cx.weak_entity(),
                    key: (id, index),
                    start: link.span.start,
                    label: link.label.clone().into(),
                    bounds: (self.notes.hovered == Some((id, index))).then(|| {
                        capture_note_link_bounds(std::rc::Rc::clone(&self.notes.bounds))
                            .into_any_element()
                    }),
                })
            } else {
                body.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(SharedString::from(link.label.clone())),
                )
            };
        }
        body.when_some(note.body().get(offset..), |body, text| {
            if text.is_empty() {
                body
            } else {
                body.child(markdown_fragment(id, links.len(), text))
            }
        })
    }
}

fn markdown_fragment(id: NoteId, index: usize, text: &str) -> impl IntoElement {
    inert_markdown(
        SharedString::from(format!("note-markdown-{id}-{index}")),
        text,
    )
}

fn inert_markdown(id: SharedString, text: &str) -> TextView {
    TextView::markdown(id, SharedString::from(text.to_owned()))
        .selectable(true)
        .link(|_, _| None)
        .text_sm()
}
