use std::path::{Path, PathBuf};

use codeview_commands::HumanOrigin;
use gpui_kit::assets::IconName;
use gpui_kit::base::Tabs;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
};

use super::commands::AppCommand;
use super::shell::CodeView;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RecentProject {
    pub path: PathBuf,
    pub title: String,
    pub folder_count: Option<usize>,
}

impl CodeView {
    pub(crate) fn render_welcome(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let recent_projects = self
            .recent_projects
            .iter()
            .map(|project| Self::render_recent_project(project, cx).into_any_element())
            .collect::<Vec<_>>();
        h_flex()
            .items_stretch()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_welcome_navigation(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .p_8()
                    .gap_6()
                    .child(div().text_lg().font_semibold().child("Recent projects"))
                    .child(
                        v_flex()
                            .id("welcome-recent-projects")
                            .test_support()
                            .flex_1()
                            .min_h_0()
                            .gap_2()
                            .overflow_y_scrollbar()
                            .when(self.recent_projects.is_empty(), |list| {
                                list.child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("No recent projects"),
                                )
                            })
                            .children(recent_projects),
                    ),
            )
    }

    fn render_welcome_navigation(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        v_flex()
            .w_64()
            .h_full()
            .flex_shrink_0()
            .gap_6()
            .p_7()
            .bg(cx.theme().sidebar)
            .child(
                Tabs::new("navigation-tabs")
                    .flex()
                    .children(self.navigation_tabs(cx)),
            )
            .child(Icon::new(IconName::FolderOpen).large())
            .child(div().text_2xl().child("CodeView"))
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        Button::new("navigation-open-folder")
                            .primary()
                            .w_full()
                            .label("Open folder…")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dispatch(
                                    AppCommand::OpenFolder,
                                    (HumanOrigin::Panel, window, cx),
                                );
                            })),
                    )
                    .child(
                        Button::new("navigation-open-workspace")
                            .ghost()
                            .w_full()
                            .label("Open workspace…")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dispatch(
                                    AppCommand::OpenWorkspace,
                                    (HumanOrigin::Panel, window, cx),
                                );
                            })),
                    ),
            )
            .child(
                Button::new("navigation-settings")
                    .ghost()
                    .small()
                    .mt_auto()
                    .icon(IconName::Settings)
                    .label("Settings…")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.dispatch(AppCommand::Settings, (HumanOrigin::Panel, window, cx));
                    })),
            )
    }

    fn request_recent_removal(
        &mut self,
        project: &RecentProject,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let path = project.path.clone();
        if project.folder_count.is_some() {
            self.forget_recent(path, cx);
            return;
        }
        if self.is_root_open(&path) {
            return;
        }
        let owner = cx.weak_entity();
        let title = format!("Remove “{}” from recent projects?", project.title);
        let warning = format!(
            "This deletes local File Explorer settings for {}. Source files are not changed.",
            path.display()
        );
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let path = path.clone();
            dialog
                .title(title.clone())
                .description(warning.clone())
                .confirm()
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    owner.upgrade().is_none_or(|owner| {
                        owner.update(cx, |view, cx| {
                            if !view.is_root_open(&path) {
                                view.forget_recent(path.clone(), cx);
                            }
                            true
                        })
                    })
                })
        });
    }

    fn render_recent_project(project: &RecentProject, cx: &Context<'_, Self>) -> impl IntoElement {
        let key = project.path.to_string_lossy().into_owned();
        let open_path = project.path.clone();
        let menu_project = project.clone();
        let owner = cx.weak_entity();
        let title = project.title.clone();
        let subtitle = recent_subtitle(project);
        let subtitle_id = SharedString::from(format!("welcome-recent-subtitle:{key}"));

        h_flex()
            .w_full()
            .gap_1()
            .rounded(cx.theme().radius)
            .child(
                Button::new(SharedString::from(format!("welcome-recent-open:{key}")))
                    .ghost()
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .px_3()
                    .min_h_12()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_3()
                            .child(
                                Icon::new(IconName::Folder)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_1()
                                    .child(div().truncate().child(title.clone()))
                                    .child(
                                        div()
                                            .id(subtitle_id)
                                            .test_support()
                                            .aria_label(subtitle.clone())
                                            .truncate()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_recent(open_path.clone(), cx);
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("welcome-recent-menu:{key}")))
                    .ghost()
                    .small()
                    .icon(IconName::Ellipsis)
                    .accessibility_label(format!("Actions for {title}"))
                    .dropdown_menu(move |menu, _, _| {
                        let owner = owner.clone();
                        let project = menu_project.clone();
                        menu.item(
                            PopupMenuItem::new("Remove from recent projects")
                                .icon(IconName::X)
                                .on_click(move |_, window, cx| {
                                    if let Some(owner) = owner.upgrade() {
                                        owner.update(cx, |view, cx| {
                                            view.request_recent_removal(&project, (window, cx));
                                        });
                                    }
                                }),
                        )
                    }),
            )
    }
}

fn recent_subtitle(project: &RecentProject) -> String {
    if let Some(folder_count) = project.folder_count {
        let suffix = if folder_count == 1 {
            "folder"
        } else {
            "folders"
        };
        return format!("Workspace · {folder_count} {suffix}");
    }
    short_path(&project.path)
}

fn short_path(path: &Path) -> String {
    match (path.parent().and_then(Path::file_name), path.file_name()) {
        (Some(parent), Some(folder)) => {
            format!(
                "{} / {}",
                parent.to_string_lossy(),
                folder.to_string_lossy()
            )
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
mod tests;
