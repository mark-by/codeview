use std::ops::Range;

use codeview_model::{FileId, RootId};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, Hsla, IntoElement, ParentElement, SharedString, Styled, div, uniform_list,
};

use super::{ChangeAction, ChangePanelRow};
use crate::app::{CodeView, git_lines::FileChange};

mod bar;

impl CodeView {
    pub(crate) fn changes_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let data = &self.changes.data;
        let count = self.changes.panel_rows.len();

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .px_1()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(div().font_semibold().child("Changes"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{} files", data.files.len())),
                    ),
            )
            .when(count == 0, |panel| {
                panel.child(change_message(
                    "No Git changes to show",
                    cx.theme().muted_foreground,
                ))
            })
            .when(count > 0, |panel| {
                panel.child(
                    uniform_list(
                        "git-changes-list",
                        count,
                        cx.processor(|view, range: Range<usize>, _, cx| {
                            range
                                .filter_map(|index| view.change_list_row(index, cx))
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full(),
                )
            })
    }

    fn change_list_row(&self, index: usize, cx: &Context<'_, Self>) -> Option<Div> {
        let content = match self.changes.panel_rows.get(index)? {
            ChangePanelRow::Root(root) => self.change_repository(*root, cx).into_any_element(),
            ChangePanelRow::File(file) => {
                let change = self.changes.data.files.get(file)?;
                self.change_file_row((file, change), cx).into_any_element()
            }
        };
        Some(
            h_flex()
                .h_8()
                .w_full()
                .min_w_0()
                .items_center()
                .child(content),
        )
    }

    fn change_repository(&self, root: RootId, cx: &Context<'_, Self>) -> impl IntoElement {
        let data = &self.changes.data;
        let project = self
            .settings
            .as_ref()
            .and_then(|settings| settings.roots().iter().find(|project| project.id() == root))
            .and_then(|project| project.path().file_name())
            .map_or_else(
                || "Project".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        let branch = data
            .repositories
            .get(&root)
            .map(|repository| SharedString::from(repository.branch.clone()));
        let error = data.errors.get(&root);

        h_flex()
            .w_full()
            .min_w_0()
            .px_1()
            .gap_2()
            .text_xs()
            .child(div().font_semibold().min_w_0().truncate().child(project))
            .when_some(branch, |row, branch| {
                row.child(change_message(branch, cx.theme().muted_foreground).truncate())
            })
            .when_some(error, |row, error| {
                row.child(change_message(error.clone(), cx.theme().danger).truncate())
            })
    }

    fn change_file_row(
        &self,
        (file, change): (&FileId, &FileChange),
        cx: &Context<'_, Self>,
    ) -> Button {
        let path = file.path().as_str();
        let id = SharedString::from(format!("git-change:{}:{path}", file.root().as_uuid()));
        let status = match (&change.base, &change.current, change.binary) {
            (_, _, true) => Some("Binary"),
            (Some(_), None, false) => Some("Deleted"),
            (None, Some(_), false) => Some("Added"),
            _ => None,
        };
        let selected = self
            .changes
            .blocks
            .get(self.changes.active)
            .is_some_and(|(active, _)| active == file);
        let content = h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().child(path.to_owned()))
            .when_some(status, |row, status| {
                row.child(change_message(status, cx.theme().muted_foreground).flex_shrink_0())
            })
            .when(change.added > 0, |row| {
                row.child(change_message(
                    format!("+{}", change.added),
                    cx.theme().success,
                ))
            })
            .when(change.removed > 0, |row| {
                row.child(change_message(
                    format!("−{}", change.removed),
                    cx.theme().danger,
                ))
            });
        let navigable = self.documents.contains_key(file) || !change.hunks.is_empty();
        let file = file.clone();

        Button::new(id)
            .ghost()
            .small()
            .w_full()
            .disabled(!navigable)
            .selected(selected)
            .accessibility_label(
                status.map_or_else(|| path.to_owned(), |status| format!("{path}, {status}")),
            )
            .tooltip(path.to_owned())
            .child(content)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.change_action(ChangeAction::File(file.clone()), cx);
            }))
    }
}

fn change_message(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .min_w_0()
        .text_xs()
        .text_color(color)
        .child(text.into())
}
