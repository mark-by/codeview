use codeview_canvas::CanvasMode;
use codeview_persistence::{Note, NoteId};
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    text::{TextView, TextViewState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, InteractiveElement, ParentElement, Result, SharedString, Styled,
    TestSupportExt, div,
};

use super::CodeView;
use crate::app::notes::Target;

#[path = "link_control.rs"]
mod link_control;

impl CodeView {
    pub(in crate::app::notes) fn follow_note_target(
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
        let collapsed = self.notes.collapsed.contains(&id);
        let links = self.note_links(id);
        if collapsed || links.is_empty() {
            let body = self.markdown((id, 0, note.body()), cx);
            return div()
                .w_full()
                .child(body.when(collapsed, |body| body.max_lines(2)));
        }

        let mut offset = 0;
        let mut body = h_flex().w_full().flex_wrap().items_center().gap_x_1();
        for (index, link) in links.iter().enumerate() {
            if let Some(text) = note
                .body()
                .get(offset..link.span.start)
                .filter(|text| !text.is_empty())
            {
                body = body.child(self.markdown((id, offset, text), cx));
            }
            offset = link.span.end;
            body = if link.target.is_some() {
                body.child(link_control::NoteLink {
                    owner: cx.weak_entity(),
                    key: (id, index),
                    start: link.span.start,
                    label: link.label.clone().into(),
                    bounds: self.link_measurement((id, index)),
                    pinned: self.notes.pinned.contains(&(id, index)),
                })
            } else {
                body.child(
                    div()
                        .max_w_full()
                        .min_w_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(SharedString::from(link.label.clone())),
                )
            };
        }
        let body = body.when_some(note.body().get(offset..), |body, text| {
            if text.is_empty() {
                body
            } else {
                body.child(self.markdown((id, offset, text), cx))
            }
        });
        div().w_full().child(
            body.id(SharedString::from(format!("note-body-{id}")))
                .test_support(),
        )
    }

    fn markdown(
        &self,
        (id, start, text): (NoteId, usize, &str),
        cx: &mut Context<'_, Self>,
    ) -> TextView {
        // GPUI Base 1.0 разбирает блоки длиннее 4 КиБ в фоне. При возврате в список
        // первый кадр должен измерять готовый документ, а не пустую заглушку.
        const SYNC_BYTES: usize = 4 * 1024;
        let view = if text.len() > SYNC_BYTES {
            let mut blocks = self.notes.markdown.borrow_mut();
            let state = blocks
                .entry(id)
                .or_default()
                .entry((start, text.len()))
                .or_insert_with(|| cx.new(|cx| TextViewState::markdown(text, cx)));
            TextView::new(state)
        } else {
            let key = SharedString::from(format!("note-markdown-{id}-{start}"));
            TextView::markdown(key, SharedString::from(text.to_owned()))
        };
        let block_boundary = text.starts_with("\n\n")
            || text.starts_with("\r\n\r\n")
            || text.ends_with('\n')
                && text
                    .lines()
                    .next_back()
                    .is_some_and(|line| line.trim().is_empty());
        view.when(block_boundary, Styled::w_full)
            .max_w_full()
            .min_w_0()
            .selectable(true)
            .link(|_, _| None)
            .text_sm()
    }
}
