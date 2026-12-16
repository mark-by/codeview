use codeview_canvas::{CanvasContextRequested, CanvasContextTarget};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    Context, DismissEvent, Entity, Focusable, IntoElement, ParentElement, Pixels, Point,
    Subscription, WeakEntity, Window, anchored, deferred, px,
};

use crate::app::{CodeView, commands::ContextAction};

pub(super) struct CanvasMenu {
    position: Point<Pixels>,
    popup: Entity<PopupMenu>,
    _dismiss: Subscription,
}

impl CanvasMenu {
    pub(super) fn element(&self) -> impl IntoElement + use<> {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(8.))
                .child(self.popup.clone()),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
    }
}

impl CodeView {
    pub(super) fn open_canvas_menu(
        &mut self,
        event: &CanvasContextRequested,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let actions = self.context_actions(event.target(), cx);
        let owner = cx.weak_entity();
        let previous = window.focused(cx);
        let popup = PopupMenu::build(window, cx, move |menu, _, _| {
            append_actions(menu, &owner, actions)
        });
        let focus = popup.focus_handle(cx);
        let dismiss = cx.subscribe_in(
            &popup,
            window,
            move |view, _, _: &DismissEvent, window, cx| {
                if focus.contains_focused(window, cx)
                    && let Some(previous) = &previous
                {
                    previous.focus(window, cx);
                }
                view.canvas_menu = None;
                cx.notify();
            },
        );
        popup.focus_handle(cx).focus(window, cx);
        self.canvas_menu = Some(CanvasMenu {
            position: event.position(),
            popup,
            _dismiss: dismiss,
        });
        cx.notify();
    }
}

pub(super) fn tree_menu(
    menu: PopupMenu,
    (owner, target): (&WeakEntity<CodeView>, &CanvasContextTarget),
    cx: &Context<'_, PopupMenu>,
) -> PopupMenu {
    let Some(view) = owner.upgrade() else {
        return menu;
    };
    let actions = view.read(cx).context_actions(target, cx);
    append_actions(menu, owner, actions)
}

fn append_actions(
    menu: PopupMenu,
    owner: &WeakEntity<CodeView>,
    actions: Vec<ContextAction>,
) -> PopupMenu {
    actions.into_iter().fold(menu, |menu, action| {
        let owner = owner.clone();
        if let Some(reason) = action.disabled_reason() {
            let label = format!("{} · {reason}", action.title());
            return menu.item(PopupMenuItem::new(label).disabled(true));
        }
        menu.item(
            PopupMenuItem::new(action.title()).on_click(move |_, window, cx| {
                if let Some(view) = owner.upgrade() {
                    view.update(cx, |view, cx| action.dispatch(view, (window, cx)));
                }
            }),
        )
    })
}
