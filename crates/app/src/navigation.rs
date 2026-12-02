use codeview_commands::HumanOrigin;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::Input,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use super::{
    commands::AppCommand,
    shell::{CodeView, NavigationSection},
};

impl CodeView {
    pub(super) fn render_navigation(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        v_flex()
            .w_72()
            .h_full()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .p_2()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().sidebar_foreground)
                    .child("Explore"),
            )
            .child(self.navigation_button(
                "navigation-local-files",
                "Local files",
                IconName::Folder,
                NavigationSection::LocalFiles,
                cx,
            ))
            .child(self.navigation_button(
                "navigation-tree-map",
                "Tree map",
                IconName::Map,
                NavigationSection::TreeMap,
                cx,
            ))
            .child(self.navigation_button(
                "navigation-find-in-code",
                "Find in code",
                IconName::Code,
                NavigationSection::FindInCode,
                cx,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .mt_3()
                    .p_2()
                    .pt_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(match self.navigation {
                        NavigationSection::LocalFiles => self.local_files(cx).into_any_element(),
                        NavigationSection::TreeMap => self.tree_map_controls(cx).into_any_element(),
                        NavigationSection::FindInCode => self.find_controls(cx).into_any_element(),
                    }),
            )
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Local analysis · no cloud account"),
            )
    }

    fn navigation_button(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        section: NavigationSection,
        cx: &mut Context<'_, Self>,
    ) -> Button {
        let command = match section {
            NavigationSection::LocalFiles => AppCommand::ShowLocalFiles,
            NavigationSection::TreeMap => AppCommand::ShowTreeMap,
            NavigationSection::FindInCode => AppCommand::ShowFindInCode,
        };
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .label(label)
            .selected(self.navigation == section)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.dispatch(command, HumanOrigin::Panel, window, cx);
            }))
    }

    fn local_files(&self, cx: &mut Context<'_, Self>) -> Div {
        let mut content = v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("Local files"));
        if let Some(snapshot) = &self.snapshot {
            content = content
                .child(
                    div()
                        .text_xs()
                        .child(snapshot.root().path().display().to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} files", snapshot.source().len())),
                );
        } else {
            content = content.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Open a folder to build the graph and tree map."),
            );
        }
        content
            .child(
                Button::new("navigation-open-folder")
                    .small()
                    .icon(IconName::FolderOpen)
                    .label("Open folder…")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.dispatch(AppCommand::OpenFolder, HumanOrigin::Panel, window, cx);
                    })),
            )
            .child(self.render_path_results(cx))
    }

    fn tree_map_controls(&self, cx: &mut Context<'_, Self>) -> Div {
        let ready = self.search_index.is_some();
        let mode = self.canvas.read(cx).mode();
        v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("Tree map"))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Nested block areas represent file sizes on disk."),
            )
            .child(
                Button::new("navigation-mode-graph")
                    .outline()
                    .small()
                    .label("See as code")
                    .selected(mode == codeview_canvas::CanvasMode::Graph)
                    .disabled(!ready)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.dispatch(AppCommand::GraphMode, HumanOrigin::Panel, window, cx);
                    })),
            )
            .child(
                Button::new("navigation-mode-tree-map")
                    .outline()
                    .small()
                    .label("See as tree map")
                    .selected(mode == codeview_canvas::CanvasMode::TreeMap)
                    .disabled(!ready)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.dispatch(AppCommand::TreeMapMode, HumanOrigin::Panel, window, cx);
                    })),
            )
            .child(
                div()
                    .mt_3()
                    .text_sm()
                    .font_semibold()
                    .child("Skipped as code"),
            )
            .child(
                Checkbox::new("skip-project-gitignore")
                    .label("What .gitignore files name")
                    .checked(
                        self.settings
                            .as_ref()
                            .is_none_or(|settings| settings.skip_gitignore()),
                    )
                    .disabled(!ready)
                    .on_change(cx.listener(|view, _, window, cx| {
                        view.dispatch(AppCommand::ToggleGitignore, HumanOrigin::Panel, window, cx);
                    })),
            )
    }

    fn find_controls(&self, cx: &mut Context<'_, Self>) -> Div {
        let ready = self.search_index.is_some();
        let selected = self.selected_file(cx).map_or_else(
            || "No file selected".to_owned(),
            |file| file.path().as_str().to_owned(),
        );
        v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("Find in code"))
            .child(
                Input::new(&self.code_query)
                    .id("find-in-code")
                    .small()
                    .disabled(!ready),
            )
            .child(self.render_code_results(cx))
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
                    .disabled(!ready),
            )
            .when_some(self.search_message.clone(), |element, message| {
                element.child(div().text_xs().text_color(cx.theme().danger).child(message))
            })
            .child(self.render_file_results(cx))
    }
}
