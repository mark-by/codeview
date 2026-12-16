use codeview_persistence::{SavedView, SavedViewId, WorkspaceSettings};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Icon, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    notification::Notification,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div,
};

use super::ViewAction;
use crate::CodeView;

mod dialogs;
#[cfg(test)]
mod tests;

impl CodeView {
    pub(crate) fn saved_views_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let views = self
            .settings
            .as_ref()
            .map(WorkspaceSettings::saved_views)
            .unwrap_or_default();

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child("Saved views"),
            )
            .child(
                Button::new("saved-views-save")
                    .ghost()
                    .small()
                    .w_full()
                    .flex_shrink_0()
                    .accessibility_label("Save current view…")
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child("Save current view…")
                            .child(
                                Icon::new(IconName::Plus)
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.prompt_save_view(window, cx);
                    })),
            )
            .child(
                v_flex()
                    .id("saved-views-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(views.iter().map(|view| self.saved_view_row(view, cx))),
            )
    }

    fn saved_view_row(&self, view: &SavedView, cx: &Context<'_, Self>) -> impl IntoElement {
        let id = view.id();
        let name = SharedString::from(view.name().to_owned());
        let active = self.active_view == Some(id);
        let percent = view.camera().zoom() * 100.0;
        let zoom = if percent > 0.0 && percent < 1.0 {
            "<1%".to_owned()
        } else {
            format!("{percent:.0}%")
        };
        let zoom_color = if active {
            cx.theme().sidebar_primary
        } else {
            cx.theme().muted_foreground
        };
        let owner = cx.weak_entity();
        let row_id = SharedString::from(format!("saved-view:{id}"));

        div()
            .id(row_id.clone())
            .w_full()
            .flex_shrink_0()
            .child(
                Button::new(row_id)
                    .ghost()
                    .small()
                    .w_full()
                    .selected(active)
                    .when(active, |row| {
                        row.bg(cx.theme().sidebar_accent)
                            .text_color(cx.theme().sidebar_primary)
                    })
                    .accessibility_label(format!("{name}, {zoom}"))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .justify_between()
                            .child(div().min_w_0().truncate().child(name.clone()))
                            .child(div().flex_shrink_0().text_color(zoom_color).child(zoom)),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.run_saved_view_action(ViewAction::Open(id), (window, cx));
                    })),
            )
            .context_menu(move |menu, _, _| view_menu(menu, &owner, (id, &name)))
    }

    fn run_saved_view_action(
        &mut self,
        action: ViewAction,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) -> bool {
        match self.view_action(action, cx) {
            Ok(()) => true,
            Err(error) => {
                window.push_notification(Notification::error(error), cx);
                false
            }
        }
    }
}

fn view_menu(
    menu: PopupMenu,
    owner: &WeakEntity<CodeView>,
    (id, name): (SavedViewId, &SharedString),
) -> PopupMenu {
    menu.label(name.clone())
        .separator()
        .item(view_menu_item(
            owner,
            "Open view",
            move |view, window, cx| {
                view.run_saved_view_action(ViewAction::Open(id), (window, cx));
            },
        ))
        .item(view_menu_item(
            owner,
            "Update from canvas",
            move |view, window, cx| {
                view.run_saved_view_action(ViewAction::Update(id), (window, cx));
            },
        ))
        .item({
            let name = name.clone();
            view_menu_item(owner, "Rename…", move |_, window, cx| {
                CodeView::prompt_view_name(
                    dialogs::NamePrompt::Rename(id, name.clone()),
                    (window, cx),
                );
            })
        })
        .item(view_menu_item(
            owner,
            "Duplicate",
            move |view, window, cx| {
                view.run_saved_view_action(ViewAction::Duplicate(id), (window, cx));
            },
        ))
        .item({
            let name = name.clone();
            view_menu_item(owner, "Remove…", move |_, window, cx| {
                CodeView::confirm_remove_view((id, &name), (window, cx));
            })
        })
}

fn view_menu_item(
    owner: &WeakEntity<CodeView>,
    label: &'static str,
    run: impl Fn(&mut CodeView, &mut Window, &mut Context<'_, CodeView>) + 'static,
) -> PopupMenuItem {
    let owner = owner.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        if let Some(owner) = owner.upgrade() {
            owner.update(cx, |view, cx| run(view, window, cx));
        }
    })
}
