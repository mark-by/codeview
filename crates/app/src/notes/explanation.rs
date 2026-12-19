use std::collections::HashMap;

use codeview_canvas::CanvasRect;
use codeview_persistence::{Note, NoteId, WorkspaceSettings};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, div, px, rems,
};

use super::{CodeView, Link, Target};

type Key = (NoteId, usize);

pub(super) struct Explanation {
    key: Key,
    more: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hover {
    Symbol(Key),
    Excerpt(Key),
}

impl CodeView {
    pub(super) fn index_explanations(&self) -> Vec<Explanation> {
        let mut groups = HashMap::new();
        // Заметки уже отсортированы от новых к старым. Повторы внутри одной заметки не считаем.
        for note in self.settings.iter().flat_map(WorkspaceSettings::notes) {
            let id = note.id();
            for (index, link) in self.note_links(id).iter().enumerate() {
                let Some(Target::Symbol(location)) = &link.target else {
                    continue;
                };
                let (group, last) = groups.entry(location).or_insert_with(|| {
                    (
                        Explanation {
                            key: (id, index),
                            more: 0,
                        },
                        id,
                    )
                });
                if *last != id {
                    group.more = group.more.saturating_add(1);
                    *last = id;
                }
            }
        }
        groups.into_values().map(|(group, _)| group).collect()
    }

    pub(crate) fn note_explanations(&mut self, cx: &Context<'_, Self>) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        if !self.note_highlights() {
            return elements;
        }
        let canvas = self.canvas.read(cx);
        let viewport = canvas.visible_bounds();
        let mut popup = None;
        for group in &self.notes.explanations {
            let key = group.key;
            let Ok(Target::Symbol(location)) = self.note_target(key) else {
                continue;
            };
            let Some(rect) = canvas
                .note_symbol_anchor(location, cx)
                .filter(|area| viewport.intersects(*area))
            else {
                continue;
            };
            elements.push(marker(key, rect, cx));
            if matches!(self.notes.excerpt, Some(Hover::Symbol(k) | Hover::Excerpt(k)) if k == key)
            {
                popup = self.excerpt((group, rect), cx);
            }
        }
        if let Some(popup) = popup {
            elements.push(popup);
        } else {
            self.notes.excerpt = None;
        }
        elements
    }

    fn hover_explanation(&mut self, (region, inside): (Hover, bool), cx: &mut Context<'_, Self>) {
        if inside {
            self.notes.excerpt = Some(region);
            cx.notify();
        } else if self.notes.excerpt == Some(region) {
            self.dismiss_note_excerpt(cx);
        }
    }

    fn excerpt(
        &self,
        (group, rect): (&Explanation, CanvasRect),
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        let key = group.key;
        let id = key.0;
        let note = self
            .settings
            .as_ref()?
            .notes()
            .iter()
            .find(|note| note.id() == id)?;
        let viewport = self.canvas.read(cx).visible_bounds();
        let width = viewport.width().min(320.);
        let left = (rect.center().x() - width / 2.).clamp(0., viewport.width() - width);
        let mut popup = v_flex()
            .id("note-excerpt")
            .aria_label(note.title().to_owned())
            .test_support()
            .absolute()
            .left(px(left))
            .w(px(width))
            .occlude()
            .rounded(cx.theme().radius)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .p_3()
            .gap_2()
            .text_sm()
            .on_hover(cx.listener(move |view, inside, _, cx| {
                view.hover_explanation((Hover::Excerpt(key), *inside), cx);
            }));
        popup = if rect.center().y() < viewport.height() / 2. {
            popup.top(px(rect.bottom()))
        } else {
            popup.bottom(px(viewport.height() - rect.origin().y()))
        };
        Some(
            popup
                .when(!note.title().trim().is_empty(), |popup| {
                    popup.child(
                        div()
                            .font_semibold()
                            .truncate()
                            .child(note.title().to_owned()),
                    )
                })
                .child(
                    div()
                        .max_h(rems(5.))
                        .overflow_hidden()
                        .child(preview(note, self.note_links(id))),
                )
                .child(
                    h_flex()
                        .when(group.more > 0, |row| {
                            let label = format!("+{} more", group.more);
                            row.child(
                                div()
                                    .id("note-more")
                                    .aria_label(label.clone())
                                    .test_support()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(label),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            Button::new("note-open-linked")
                                .ghost()
                                .small()
                                .label("Open in Notes")
                                .on_click(
                                    cx.listener(move |view, _, _, cx| view.open_in_notes(id, cx)),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn marker((id, index): Key, rect: CanvasRect, cx: &Context<'_, CodeView>) -> AnyElement {
    let region = Hover::Symbol((id, index));
    let dot = rect.height().min(7.);
    div()
        .id(SharedString::from(format!("note-symbol-{id}-{index}")))
        .test_support()
        .absolute()
        .left(px(rect.origin().x()))
        .top(px(rect.origin().y()))
        .w(px(rect.width() + dot))
        .h(px(rect.height()))
        .border_b_1()
        .border_color(super::connector::note_ink(cx))
        .on_hover(cx.listener(move |view, inside, _, cx| {
            view.hover_explanation((region, *inside), cx);
        }))
        .child(
            div()
                .id(SharedString::from(format!("note-marker-{id}-{index}")))
                .test_support()
                .absolute()
                .right_0()
                .top_0()
                .size(px(dot))
                .rounded_full()
                .bg(super::connector::note_ink(cx)),
        )
        .into_any_element()
}

fn preview(note: &Note, links: &[Link]) -> String {
    let mut start = 0;
    let body = note.body();
    let fragments = links.iter().flat_map(|link| {
        let before = body.get(start..link.span.start).unwrap_or_default();
        start = link.span.end;
        [before, link.label.as_str()]
    });
    let tail = links.last().map_or(0, |link| link.span.end);
    fragments
        .chain(body.get(tail..))
        .flat_map(str::chars)
        .take(512)
        .collect()
}
