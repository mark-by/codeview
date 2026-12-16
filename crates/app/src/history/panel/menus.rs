use codeview_model::RootId;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, WeakEntity, div};

use super::{CodeView, HistoryAction};

impl CodeView {
    pub(super) fn history_project_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let root = self.history.root;
        let owner = cx.weak_entity();
        let projects: Vec<_> = self
            .changes
            .data
            .repositories
            .keys()
            .map(|&id| (id, self.history_project_name(id)))
            .collect();
        let label = root.map_or_else(
            || "Choose repository".to_owned(),
            |id| self.history_project_name(id),
        );
        Button::new("history-project")
            .outline()
            .small()
            .label(label)
            .accessibility_label("Repository")
            .dropdown_menu(move |menu, _, _| {
                projects.iter().fold(menu, |menu, (id, label)| {
                    let id = *id;
                    let choice = PopupMenuItem::new(label.clone()).checked(root == Some(id));
                    menu.item(history_choice(choice, owner.clone(), move || {
                        HistoryAction::Project(id)
                    }))
                })
            })
    }

    fn history_project_name(&self, id: RootId) -> String {
        self.settings
            .as_ref()
            .and_then(|settings| settings.roots().iter().find(|root| root.id() == id))
            .map_or_else(
                || id.as_uuid().to_string(),
                |root| {
                    root.path()
                        .file_name()
                        .unwrap_or_else(|| root.path().as_os_str())
                        .to_string_lossy()
                        .into_owned()
                },
            )
    }

    pub(super) fn history_branch_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let current = self.history.branch.clone();
        let branches = self.history.branches.clone();
        let owner = cx.weak_entity();
        Button::new("history-branch")
            .ghost()
            .small()
            .w_full()
            .icon(IconName::ChevronDown)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .gap_2()
                    .child("Branch")
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(current.clone().unwrap_or_else(|| "—".to_owned())),
                    ),
            )
            .accessibility_label("History branch")
            .disabled(branches.is_empty())
            .dropdown_menu(move |menu, _, _| {
                branches.iter().fold(menu, |menu, branch| {
                    let branch = branch.clone();
                    let choice = PopupMenuItem::new(branch.clone())
                        .checked(current.as_ref() == Some(&branch));
                    menu.item(history_choice(choice, owner.clone(), move || {
                        HistoryAction::Branch(branch.clone())
                    }))
                })
            })
    }
}

fn history_choice(
    item: PopupMenuItem,
    owner: WeakEntity<CodeView>,
    action: impl Fn() -> HistoryAction + 'static,
) -> PopupMenuItem {
    item.on_click(move |_, _, cx| {
        if let Some(owner) = owner.upgrade() {
            owner.update(cx, |view, cx| view.history_action(action(), cx));
        }
    })
}
