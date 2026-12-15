use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::{Context, IntoElement};

use crate::shell::{CodeView, NavigationSection, PanelSide, ShowFindInCode, ShowLocalFiles};

pub(super) fn panels_menu(view: &CodeView, cx: &mut Context<'_, CodeView>) -> impl IntoElement {
    let owner = cx.weak_entity();
    let focus = view.focus_handle.clone();
    let navigation = view.navigation;
    let left_visible = view.left_visible;
    let right_visible = view.right_visible;

    Button::new("open-panel-switcher")
        .ghost()
        .small()
        .icon(IconName::PanelLeft)
        .selected(left_visible)
        .accessibility_label("Panels")
        .tooltip("Panels")
        .dropdown_menu(move |menu, _, _| {
            let sidebar_owner = owner.clone();
            let inspector_owner = owner.clone();
            let sidebar_label = if left_visible {
                "Hide sidebar"
            } else {
                "Show sidebar"
            };
            let inspector_label = if right_visible {
                "Hide inspector"
            } else {
                "Show inspector"
            };
            menu.action_context(focus.clone())
                .accessibility_label("Panels")
                .menu_with_check(
                    "Files",
                    navigation == NavigationSection::LocalFiles,
                    Box::new(ShowLocalFiles),
                )
                .menu_with_check(
                    "Search",
                    navigation == NavigationSection::FindInCode,
                    Box::new(ShowFindInCode),
                )
                .separator()
                .item(
                    PopupMenuItem::new(sidebar_label)
                        .icon(IconName::PanelLeft)
                        .on_click(move |_, _, cx| {
                            if let Some(owner) = sidebar_owner.upgrade() {
                                owner.update(cx, |view, cx| {
                                    view.toggle_panel(PanelSide::Left, cx);
                                });
                            }
                        }),
                )
                .item(
                    PopupMenuItem::new(inspector_label)
                        .icon(IconName::PanelRight)
                        .on_click(move |_, _, cx| {
                            if let Some(owner) = inspector_owner.upgrade() {
                                owner.update(cx, |view, cx| {
                                    view.toggle_panel(PanelSide::Right, cx);
                                });
                            }
                        }),
                )
        })
}
