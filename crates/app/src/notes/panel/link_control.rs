use codeview_persistence::NoteId;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    text::{
        InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast,
    },
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, WeakEntity, Window, div,
};

use crate::app::notes::{CodeView, NoteAction, panel::dispatch_note};

pub(super) struct NoteLinks {
    owner: WeakEntity<CodeView>,
    document: (NoteId, usize),
    expanded: bool,
}

impl NoteLinks {
    pub(super) const fn new(
        owner: WeakEntity<CodeView>,
        document: (NoteId, usize),
        expanded: bool,
    ) -> Self {
        Self {
            owner,
            document,
            expanded,
        }
    }

    fn control(&self, (node, height): (&MarkdownNode, Pixels), cx: &App) -> Option<NoteLink> {
        let span = node.source_range()?;
        let (id, offset) = self.document;
        let span = span.start.checked_add(offset)?..span.end.checked_add(offset)?;
        let owner = self.owner.upgrade()?;
        let view = owner.read(cx);
        let links = view.note_links(id);
        let index = links
            .binary_search_by_key(&span.start, |link| link.span.start)
            .ok()?;
        let link = links.get(index)?;
        if link.span != span || link.target.is_none() {
            return None;
        }
        let key = (id, index);
        Some(NoteLink {
            owner: self.owner.clone(),
            key,
            start: span.start,
            label: node.as_text().to_owned().into(),
            height,
            bounds: view.link_measurement(key),
            pinned: view.notes.pinned.contains(&key),
        })
    }
}

impl MarkdownPlugin for NoteLinks {
    fn name(&self) -> &'static str {
        "codeview-note-link"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        if !link.url.starts_with("codeview://") || !cx.node_source(node)?.starts_with('[') {
            return None;
        }
        let label = node.to_string();
        Some(MarkdownNode::new(self.name().to_owned(), ()).text(label))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        if !self.expanded {
            return None;
        }
        Some(self.control((node, context.line_height()), cx).map_or_else(
            || {
                InlineElement::new(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(node.as_text().to_owned()),
                )
            },
            InlineElement::new,
        ))
    }
}

#[derive(IntoElement)]
struct NoteLink {
    owner: WeakEntity<CodeView>,
    key: (NoteId, usize),
    start: usize,
    label: SharedString,
    height: Pixels,
    bounds: Option<AnyElement>,
    pinned: bool,
}

struct LinkFocus {
    handle: FocusHandle,
    hovered: bool,
    _subscriptions: [Subscription; 2],
}

impl NoteLink {
    fn focus(&self, window: &mut Window, cx: &mut Context<'_, LinkFocus>) -> LinkFocus {
        let handle = cx.focus_handle().tab_stop(true);
        let (id, index) = self.key;
        let owner = self.owner.clone();
        let focus = cx.on_focus(&handle, window, move |_, _, cx| {
            if let Some(view) = owner.upgrade() {
                view.update(cx, |view, cx| {
                    view.notes.link_focus = Some((id, index));
                    view.run_note_action(NoteAction::Hover(id, index, true), cx);
                });
            }
        });
        let owner = self.owner.clone();
        let blur = cx.on_blur(&handle, window, move |state, _, cx| {
            if let Some(view) = owner.upgrade() {
                view.update(cx, |view, cx| {
                    if view.notes.link_focus == Some((id, index)) {
                        view.notes.link_focus = None;
                    }
                    if !state.hovered {
                        view.run_note_action(NoteAction::Hover(id, index, false), cx);
                    }
                });
            }
        });
        LinkFocus {
            handle,
            hovered: false,
            _subscriptions: [focus, blur],
        }
    }
}

impl RenderOnce for NoteLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, index) = self.key;
        let state_id = SharedString::from(format!("note-link-focus-{id}-{}", self.start));
        let state = window.use_keyed_state(state_id, cx, |window, cx| self.focus(window, cx));
        let button = Button::new(SharedString::from(format!("note-link-button-{id}-{index}")))
            .track_focus(&state.read(cx).handle)
            .ghost()
            .xsmall()
            .h(self.height)
            .px_0()
            .accessibility_label(format!("Go to {}", self.label))
            .label(self.label)
            .text_color(crate::app::notes::connector::note_ink(cx));
        let owner = self.owner;
        let hover_owner = owner.clone();
        div()
            .id(SharedString::from(format!("note-link-{id}-{index}")))
            .aria_selected(self.pinned)
            .rounded_sm()
            .bg(
                crate::app::notes::connector::note_ink(cx).opacity(if self.bounds.is_some() {
                    0.3
                } else {
                    0.
                }),
            )
            .relative()
            .children(self.bounds)
            .on_hover(move |enabled, _, cx| {
                state.update(cx, |state, _| state.hovered = *enabled);
                dispatch_note(&hover_owner, NoteAction::Hover(id, index, *enabled), cx);
            })
            .child(button.on_click(move |event, _, cx| {
                cx.stop_propagation();
                let action = if event.click_count() == 2 {
                    NoteAction::Fit(id, index)
                } else if matches!(event, ClickEvent::Keyboard(_)) {
                    NoteAction::Follow(id, index)
                } else {
                    NoteAction::FollowAndPin((id, index))
                };
                dispatch_note(&owner, action, cx);
            }))
            .test_support()
    }
}
