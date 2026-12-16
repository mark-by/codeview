use codeview_commands::HumanOrigin;
use codeview_model::RootId;
use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled,
    assets::IconName,
    component::{
        Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};

use crate::app::{CodeView, commands::AppCommand, roots::RootAction};

impl CodeView {
    pub(crate) fn workspace_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(div().flex_1().font_semibold().child("Workspace"))
                    .child(workspace_command_button(
                        ("workspace-add-folder", "Add folder…", AppCommand::AddFolder),
                        cx,
                    ))
                    .child(workspace_command_button(
                        (
                            "workspace-save",
                            "Save workspace…",
                            AppCommand::SaveWorkspace,
                        ),
                        cx,
                    )),
            )
            .child(self.tree_panel(true, cx))
    }

    pub(super) fn workspace_root_menu(
        &self,
        root: RootId,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let options = self
            .settings
            .as_ref()
            .and_then(|settings| settings.options_for(root))
            .cloned()
            .unwrap_or_default();
        let owner = cx.weak_entity();
        let multi_root = self.files.is_multi_root();
        Button::new(SharedString::from(format!(
            "workspace-root-menu:{}",
            root.as_uuid()
        )))
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .accessibility_label("Workspace root actions")
        .tooltip("Workspace root actions")
        .dropdown_menu(move |menu, _, _| {
            let servers_owner = owner.clone();
            let remove_owner = owner.clone();
            let item = |label, action, checked| {
                let owner = owner.clone();
                PopupMenuItem::new(label)
                    .checked(checked)
                    .on_click(move |_, _, cx| {
                        if let Some(view) = owner.upgrade() {
                            view.update(cx, |view, cx| view.root_action((root, action), cx));
                        }
                    })
            };
            let menu = menu
                .accessibility_label("Workspace root actions")
                .item(item("Show code", RootAction::Code, options.show_code()))
                .item(item(
                    "Show dependencies",
                    RootAction::Dependencies,
                    options.show_dependencies(),
                ))
                .item(item(
                    "Sync changes",
                    RootAction::Sync,
                    options.sync_changes(),
                ))
                .item(item(
                    "Symbol outline",
                    RootAction::Outline,
                    options.symbol_outline(),
                ))
                .separator()
                .item(
                    PopupMenuItem::new("Language servers…").on_click(move |_, window, cx| {
                        if let Some(view) = servers_owner.upgrade() {
                            view.update(cx, |view, cx| {
                                view.open_root_servers((root, window), cx);
                            });
                        }
                    }),
                );
            if multi_root {
                menu.item(
                    PopupMenuItem::new("Remove from workspace…").on_click(move |_, _, cx| {
                        if let Some(view) = remove_owner.upgrade() {
                            view.update(cx, |view, cx| {
                                view.root_action((root, RootAction::Remove), cx);
                            });
                        }
                    }),
                )
            } else {
                menu
            }
        })
    }
}

fn workspace_command_button(
    (id, label, command): (&'static str, &'static str, AppCommand),
    cx: &Context<'_, CodeView>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .on_click(cx.listener(move |view, _, window, cx| {
            view.dispatch(command, (HumanOrigin::Panel, window, cx));
        }))
}
