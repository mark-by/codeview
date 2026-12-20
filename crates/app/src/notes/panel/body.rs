use std::{ops::Range, sync::Arc};

use codeview_canvas::CanvasMode;
use codeview_persistence::{Note, NoteId, WorkspaceSettings};
use gpui_kit::base::text::editor_host::{BlockNode, parse_markdown};
use gpui_kit::component::{
    text::{MarkdownExtensions, TextView, TextViewState, TextViewStyle},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, InteractiveElement, IntoElement, ParentElement, Result, SharedString,
    Styled, TestSupportExt,
};

use super::CodeView;
use crate::app::notes::Target;

#[path = "link_control.rs"]
mod link_control;

const SYNC_MARKDOWN_BYTES: usize = 4 * 1024;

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

    pub(in crate::app::notes) fn prepare_note_markdown(&mut self, cx: &mut Context<'_, Self>) {
        let links = &self.notes.links;
        self.notes.markdown.retain(|id, _| links.contains_key(id));
        for note in self.settings.iter().flat_map(WorkspaceSettings::notes) {
            if note.trashed() || note.body().len() <= SYNC_MARKDOWN_BYTES {
                continue;
            }
            self.notes.markdown.entry(note.id()).or_insert_with(|| {
                let source = note.body();
                markdown_parts(source)
                    .into_iter()
                    .filter_map(|range| {
                        let text = source.get(range.clone())?;
                        Some((range.start, cx.new(|cx| TextViewState::markdown(text, cx))))
                    })
                    .collect()
            });
        }
    }

    pub(super) fn note_body(&self, note: &Note, cx: &Context<'_, Self>) -> impl IntoElement {
        let id = note.id();
        let collapsed = self.notes.collapsed.contains(&id);
        let part = |body: TextView, start| {
            body.w_full()
                .min_w_0()
                .selectable(true)
                .link(|_, _| None)
                .text_sm()
                .when(!self.note_links(id).is_empty(), |body| {
                    let links =
                        link_control::NoteLinks::new(cx.weak_entity(), (id, start), !collapsed);
                    body.markdown_extensions(MarkdownExtensions::default().plugin(links))
                })
                .when(collapsed, |body| body.max_lines(2))
        };
        let body = v_flex()
            .id(SharedString::from(format!("note-body-{id}")))
            .test_support()
            .w_full();
        match self.notes.markdown.get(&id) {
            None => {
                let key = SharedString::from(format!("note-markdown-{id}"));
                let text = SharedString::from(note.body().to_owned());
                body.child(part(TextView::markdown(key, text), 0))
            }
            Some(parts) => {
                let count = if collapsed { 1 } else { parts.len() };
                body.gap(TextViewStyle::default().paragraph_gap).children(
                    parts
                        .iter()
                        .take(count)
                        .map(|(start, state)| part(TextView::new(state), *start)),
                )
            }
        }
    }
}

fn markdown_parts(source: &str) -> Vec<Range<usize>> {
    // Определения ссылок и сносок действуют во всём документе.
    // Если безопасных границ нет, TextView разберёт документ целиком в фоне.
    let whole = || std::iter::once(0..source.len()).collect();
    if source.contains("]:") {
        return whole();
    }
    let Ok(blocks) = parse_markdown(source, Arc::default()) else {
        return whole();
    };
    let cuts = blocks
        .windows(2)
        .filter_map(|pair| safe_paragraph_boundary(source, pair));

    // GPUI разбирает части до 4 КиБ синхронно. Не режем внутри блока:
    // иначе сломаются перенос строки, форматирование и выделение.
    let mut parts = Vec::new();
    let mut start = 0_usize;
    let mut previous = 0_usize;
    for boundary in cuts.chain(std::iter::once(source.len())) {
        if boundary > start.saturating_add(SYNC_MARKDOWN_BYTES) {
            if previous == start || boundary > previous.saturating_add(SYNC_MARKDOWN_BYTES) {
                return whole();
            }
            parts.push(start..previous);
            start = previous;
        }
        previous = boundary;
    }
    parts.push(start..source.len());
    parts
}

fn safe_paragraph_boundary(source: &str, pair: &[BlockNode]) -> Option<usize> {
    let [
        before @ BlockNode::Paragraph(_),
        after @ BlockNode::Paragraph(_),
    ] = pair
    else {
        return None;
    };
    let before = before.span()?;
    let after = after.span()?;
    let gap = source.get(before.end..after.start)?;
    (gap.lines().count() > 1 && gap.trim().is_empty()).then_some(after.start)
}
