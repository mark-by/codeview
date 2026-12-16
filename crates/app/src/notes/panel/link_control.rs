use codeview_persistence::NoteId;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt, WeakEntity, Window, div,
};

use crate::app::notes::{CodeView, NoteAction, panel::dispatch_note};

#[derive(IntoElement)]
pub(super) struct NoteLink {
    pub(super) owner: WeakEntity<CodeView>,
    pub(super) key: (NoteId, usize),
    pub(super) start: usize,
    pub(super) label: SharedString,
    pub(super) bounds: Option<AnyElement>,
    pub(super) pinned: bool,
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
