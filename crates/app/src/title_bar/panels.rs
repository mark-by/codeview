use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::{Context, IntoElement};

use crate::app::shell::{
    CodeView, NavigationSection, ShowFindInCode, ShowLocalFiles, ShowSavedViews, ShowSymbols,
    ShowWorkspace,
};

pub(super) fn panels_menu(view: &CodeView, cx: &Context<'_, CodeView>) -> impl IntoElement {
    let view_notes = view.notes.open;
    let owner = cx.weak_entity();
    let focus = view.focus_handle.clone();
    let navigation = view.navigation;
    let left_visible = view.left_visible;

    Button::new("open-panel-switcher")
        .ghost()
        .small()
        .icon(IconName::PanelLeft)
        .selected(left_visible)
        .accessibility_label("Panels")
        .tooltip("Panels")
        .dropdown_menu(move |menu, _, _| {
            let sidebar_owner = owner.clone();
            let sidebar_label = if left_visible {
                "Hide sidebar"
            } else {
                "Show sidebar"
            };
            menu.action_context(focus.clone())
                .accessibility_label("Panels")
                .menu_with_check(
                    "Workspace",
                    navigation == NavigationSection::Workspace,
                    Box::new(ShowWorkspace),
                )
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
                .menu_with_check(
                    "Symbols",
                    navigation == NavigationSection::Symbols,
                    Box::new(ShowSymbols),
                )
                .menu_with_check(
                    "Changes",
                    navigation == NavigationSection::Changes,
                    Box::new(crate::app::shell::ShowChanges),
                )
                .menu_with_check(
                    "History",
                    navigation == NavigationSection::History,
                    Box::new(crate::app::shell::ShowHistory),
                )
                .menu_with_check("Notes", view_notes, Box::new(crate::app::shell::ShowNotes))
                .menu_with_check(
                    "Lenses",
                    navigation == NavigationSection::Lenses,
                    Box::new(crate::app::shell::ShowLenses),
                )
                .menu_with_check(
                    "Saved views",
                    navigation == NavigationSection::SavedViews,
                    Box::new(ShowSavedViews),
                )
                .separator()
                .item(
                    PopupMenuItem::new(sidebar_label)
                        .icon(IconName::PanelLeft)
                        .on_click(move |_, _, cx| {
                            if let Some(owner) = sidebar_owner.upgrade() {
                                owner.update(cx, |view, cx| {
                                    view.toggle_panels(cx);
                                });
                            }
                        }),
                )
        })
}
