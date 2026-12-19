use std::rc::Rc;

use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, dialog::DialogFooter, h_flex, kbd::Kbd, scroll::Scrollbar,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Render, ScrollStrategy, SharedString, Styled as _,
    Subscription, TestSupportExt as _, UniformListScrollHandle, WeakEntity, Window, div, px, rems,
    uniform_list,
};

use super::{CodeView, count_label};
use locations::{Locations, Row};

mod locations;
mod preview;

const KEY_CONTEXT: &str = "CodeViewSymbolDetails";

pub(in crate::app) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, Some(KEY_CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(KEY_CONTEXT)),
    ]);
}

struct Details {
    owner: WeakEntity<CodeView>,
    locations: Locations,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _observe_owner: Subscription,
}

impl CodeView {
    pub(super) fn open_symbol_details(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(symbol) = self
            .symbols
            .current_symbol()
            .filter(|_| !window.has_active_dialog(cx))
        else {
            return;
        };
        let name: SharedString = self.symbol_label(symbol.id()).into();
        let owner = cx.entity();
        let symbol = symbol.clone();
        let details = cx.new(|cx| Details {
            owner: owner.downgrade(),
            locations: Locations::new(self, symbol, cx),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _observe_owner: cx.observe(&owner, |details: &mut Details, owner, cx| {
                if details.locations.refresh(owner.read(cx), cx) {
                    if let Some(selected) = details.locations.selected() {
                        details
                            .scroll
                            .scroll_to_item(selected, ScrollStrategy::Nearest);
                    }
                    cx.notify();
                }
            }),
        });
        let focus = details.read(cx).focus.clone();
        window.open_dialog(cx, move |dialog, window, _| {
            let body = details.clone();
            let confirm = details.clone();
            let width = rems(45.).to_pixels(window.rem_size());
            dialog
                .w(width)
                .centered()
                .title(name.clone())
                .close_button(true)
                .content(move |content, _, _| content.child(body.clone()))
                .footer(footer())
                .on_ok(move |_, _, cx| {
                    confirm.update(cx, |details, cx| {
                        let rows = details.locations.rows();
                        let row = details
                            .locations
                            .selected()
                            .and_then(|index| rows.get(index));
                        row.is_some_and(|row| details.activate(row, cx))
                    })
                })
        });
        focus.focus(window, cx);
    }
}

impl Details {
    fn select_adjacent(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        if let Some(index) = self.locations.select_adjacent(forward) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn activate(&self, row: &Row, cx: &mut Context<'_, Self>) -> bool {
        self.owner
            .update(cx, |view, cx| {
                if !self.locations.can_navigate(row, (view, cx)) {
                    return false;
                }
                view.navigate_answer_location((row.query, &row.location), cx);
                true
            })
            .unwrap_or(false)
    }

    fn list(&self, modal: Entity<Self>) -> impl IntoElement {
        let rows = self.locations.rows();
        let count = rows.len();
        let owner = self.owner.clone();
        let selected = self.locations.selected();
        let render_items = move |range: std::ops::Range<usize>, _: &mut Window, cx: &mut App| {
            let Some(owner) = owner.upgrade() else {
                return Vec::new();
            };
            let canvas = owner.read(cx).canvas.read(cx);
            range
                .filter_map(|index| {
                    let row = rows.get(index)?;
                    let modal = modal.clone();
                    let rendered_rows = Rc::clone(&rows);
                    let activate = move |window: &mut Window, cx: &mut App| {
                        let Some(row) = rendered_rows.get(index) else {
                            return;
                        };
                        if modal.update(cx, |details, cx| details.activate(row, cx)) {
                            window.close_dialog(cx);
                        }
                    };
                    Some(preview::row(
                        (row, canvas),
                        (selected == Some(index), activate),
                        cx,
                    ))
                })
                .collect::<Vec<_>>()
        };
        let list = uniform_list("symbol-detail-locations", count, render_items)
            .track_scroll(&self.scroll)
            .size_full();
        div().relative().flex_1().min_h_0().child(list).child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(Scrollbar::width())
                .child(Scrollbar::vertical(&self.scroll)),
        )
    }
}

impl Render for Details {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let locations = self.locations.rows().len();
        let desired = preview::list_height(locations);
        let chrome = rems(10.).to_pixels(window.rem_size());
        let room = (f32::from(window.viewport_size().height) - f32::from(chrome)).max(1.);
        let height = desired.to_pixels(window.rem_size()).min(px(room));
        v_flex()
            .id("symbol-details-dialog")
            .test_support()
            .track_focus(&self.focus)
            .tab_index(0)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.select_adjacent(false, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.select_adjacent(true, cx)))
            .gap_3()
            .min_h_0()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count_label(locations, "location", "locations")),
            )
            .child(
                v_flex()
                    .h(height)
                    .min_h_0()
                    .overflow_hidden()
                    .child(if locations == 0 {
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.locations.empty_message())
                            .into_any_element()
                    } else {
                        self.list(cx.entity()).into_any_element()
                    }),
            )
    }
}

fn footer() -> DialogFooter {
    DialogFooter::new()
        .justify_start()
        .gap_4()
        .child(shortcut("↑ ↓", "Select location"))
        .child(shortcut("↵", "Show on canvas"))
        .child(shortcut("Esc", "Close"))
}

fn shortcut(key: &'static str, action: &'static str) -> Div {
    h_flex()
        .gap_1()
        .text_xs()
        .child(Kbd::label(key))
        .child(action)
}
