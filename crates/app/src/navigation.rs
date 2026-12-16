use codeview_commands::HumanOrigin;
use gpui_kit::assets::IconName;
use gpui_kit::base::{Tab, Tabs};
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Sizable as _, StyledExt as _, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, Div, InteractiveElement, ParentElement, Styled, div, rems};

use super::commands::AppCommand;
use super::shell::{CodeView, NavigationSection};

impl CodeView {
    pub(super) fn render_navigation(&self, cx: &Context<'_, Self>) -> Div {
        let sidebar = v_flex()
            .w_full()
            .h_full()
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .bg(cx.theme().sidebar);
        let sidebar = sidebar.when(
            !matches!(
                self.navigation,
                NavigationSection::SavedViews
                    | NavigationSection::Lenses
                    | NavigationSection::Changes
                    | NavigationSection::History
            ),
            |sidebar| {
                sidebar.child(
                    Tabs::new("navigation-tabs")
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .h_8()
                        .px_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().tab_bar_segmented)
                        .children(self.navigation_tabs(cx)),
                )
            },
        );
        let sidebar = match self.navigation {
            NavigationSection::SavedViews => sidebar.child(self.saved_views_panel(cx)),
            NavigationSection::Lenses => sidebar.child(self.lenses_panel(cx)),
            NavigationSection::Changes => sidebar.child(self.changes_panel(cx)),
            NavigationSection::History => sidebar.child(self.history_panel(cx)),
            NavigationSection::Workspace => sidebar.child(self.workspace_panel(cx)),
            NavigationSection::LocalFiles if self.outline.is_some() => {
                sidebar.children(self.outline.clone())
            }
            NavigationSection::LocalFiles => sidebar.child(self.local_files(cx)),
            NavigationSection::FindInCode => sidebar.child(self.find_controls(cx)),
            NavigationSection::Symbols => sidebar.child(self.render_selected_symbols(cx)),
        };
        sidebar.children(self.render_status(cx))
    }

    pub(crate) fn navigation_tabs(&self, cx: &Context<'_, Self>) -> [Tab; 2] {
        [
            (
                NavigationSection::LocalFiles,
                "navigation-local-files",
                "Files",
                IconName::Files,
                AppCommand::ShowLocalFiles,
            ),
            (
                NavigationSection::FindInCode,
                "navigation-find-in-code",
                "Search",
                IconName::Search,
                AppCommand::ShowFindInCode,
            ),
        ]
        .map(|(section, id, label, icon, command)| {
            let selected = self.navigation == section;
            Tab::new(id)
                .flex_1()
                .h(rems(1.625))
                .gap_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().transparent)
                .focus_visible(|style| style.border_color(cx.theme().ring))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .hover(|style| style.text_color(cx.theme().foreground))
                .when(selected, |tab| {
                    tab.bg(cx.theme().sidebar_border)
                        .text_color(cx.theme().foreground)
                })
                .accessibility_label(label)
                .selected(selected)
                .child(Icon::new(icon).small())
                .child(label)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.dispatch(command, (HumanOrigin::Panel, window, cx));
                }))
        })
    }

    fn local_files(&self, cx: &Context<'_, Self>) -> Div {
        let content = v_flex().flex_1().min_h_0().gap_2();
        if self.snapshot.is_some() {
            return content
                .child(self.file_tree_panel(cx))
                .child(self.gitignore_control(cx));
        }
        content.child(
            Button::new("navigation-open-folder")
                .small()
                .icon(IconName::FolderOpen)
                .label("Open folder…")
                .on_click(cx.listener(|view, _, window, cx| {
                    view.dispatch(AppCommand::OpenFolder, (HumanOrigin::Panel, window, cx));
                })),
        )
    }

    fn gitignore_control(&self, cx: &Context<'_, Self>) -> Checkbox {
        Checkbox::new("skip-project-gitignore")
            .label("Skip .gitignore paths in code")
            .checked(
                self.settings
                    .as_ref()
                    .is_none_or(codeview_persistence::WorkspaceSettings::skip_gitignore),
            )
            .disabled(self.search_index.is_none())
            .on_change(cx.listener(|view, _, window, cx| {
                view.dispatch(
                    AppCommand::ToggleGitignore,
                    (HumanOrigin::Panel, window, cx),
                );
            }))
    }

    fn find_controls(&self, cx: &Context<'_, Self>) -> Div {
        let ready = self.search_index.is_some();
        let file = self.selected_file(cx);
        let can_find_in_file = ready && file.is_some();
        let selected = file.map_or_else(
            || "No file selected".to_owned(),
            |file| {
                self.search_index.as_ref().map_or_else(
                    || file.path().as_str().to_owned(),
                    |index| index.display_path(&file).into_owned(),
                )
            },
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(self.render_code_search(cx))
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .font_semibold()
                    .child("Find in file"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(selected),
            )
            .child(
                Input::new(&self.file_query)
                    .id("find-in-file")
                    .small()
                    .disabled(!can_find_in_file),
            )
            .when_some(self.search_message.clone(), |element, message| {
                element.child(div().text_xs().text_color(cx.theme().danger).child(message))
            })
            .child(self.render_file_results(cx))
    }
}
