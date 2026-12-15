use std::ops::Range;

use codeview_canvas::CanvasContextTarget;
use codeview_model::{FileId, RelativePath};
use codeview_search::PathId;
use gpui_kit::{
    assets::IconName,
    base::{Checkbox, CheckboxState},
    component::menu::ContextMenuExt as _,
    component::{ActiveTheme, Icon, Sizable as _, StyledExt as _, h_flex, input::Input, v_flex},
    prelude::FluentBuilder as _,
    *,
};

use super::Node;
use crate::CodeView;

impl CodeView {
    pub(crate) fn file_tree_panel(&self, cx: &mut Context<'_, Self>) -> Div {
        let query = self.tree_query.read(cx).value();
        let panel = v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.tree_query)
                                .id("tree-filter")
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .child(self.tree_filters(cx)),
            )
            .child(
                self.tree_row(None, cx)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .font_semibold(),
            );
        if self.files.state.root_collapsed() && !self.files.filters.expand_matches(&query) {
            return panel;
        }
        if self.files.rows.is_empty() && !self.files.tree.nodes.is_empty() {
            return panel.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No matching files or folders"),
            );
        }
        let rows = uniform_list(
            "workspace-file-tree",
            self.files.row_count(),
            cx.processor(|view, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| {
                        let id = *view.files.rows.get(index)?;
                        let node = view.files.tree.nodes.get(id)?;
                        Some(view.tree_row(Some(node), cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.files.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        panel.child(rows)
    }

    fn tree_checkbox(
        (path, label, state): (Option<RelativePath>, &str, CheckboxState),
        cx: &Context<'_, Self>,
    ) -> Checkbox {
        let key = path.as_ref().map_or("", RelativePath::as_str);
        let id = SharedString::from(format!("tree-check:{key}"));
        let toggle = cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.toggle_tree(path.as_ref().map(RelativePath::as_str), cx);
        });
        let icon = match state {
            CheckboxState::Checked => Some(IconName::Check),
            CheckboxState::Indeterminate => Some(IconName::Minus),
            CheckboxState::Unchecked => None,
        };
        Checkbox::new(id)
            .state(state)
            .accessibility_label(format!("Show {label} on canvas"))
            .size_4()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(cx.theme().input)
            .bg(cx.theme().sidebar_accent)
            .text_color(cx.theme().foreground.opacity(0.82))
            .cursor_pointer()
            .when_some(icon, |el, icon| el.child(Icon::new(icon).xsmall()))
            .on_change(move |_, event, window, cx| toggle(event, window, cx))
    }

    fn tree_disclosure(
        &self,
        (node, label): (Option<&Node>, &str),
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        if node.is_some_and(|node| !node.directory) {
            return div().w_4().flex_shrink_0().into_any_element();
        }
        let filtering = self
            .files
            .filters
            .expand_matches(&self.tree_query.read(cx).value());
        let expanded = filtering
            || node.map_or_else(
                || !self.files.state.root_collapsed(),
                |node| !self.files.state.collapsed().contains(&node.path),
            );
        let chevron = if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let key = node.map_or("", |node| node.path.as_str());
        let path = node.map(|node| node.path.clone());
        h_flex()
            .id(SharedString::from(format!("tree-fold:{key}")))
            .role(Role::Button)
            .aria_label(format!("Toggle {label}"))
            .test_support()
            .w_4()
            .h_full()
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(chevron).xsmall())
            .on_click(cx.listener(move |view, _, _, cx| {
                view.fold_tree(path.as_ref().map(RelativePath::as_str), cx);
            }))
            .into_any_element()
    }

    fn tree_row(&self, node: Option<&Node>, cx: &mut Context<'_, Self>) -> Div {
        let Some(snapshot) = &self.snapshot else {
            return div();
        };
        let root = snapshot.root();
        let key = node.map_or("", |node| node.path.as_str());
        let state = self.files.check_state(node.map(|node| node.path.as_str()));
        let hidden = state == CheckboxState::Unchecked;
        let directory = node.is_none_or(|node| node.directory);
        let depth = node.map_or(0, |node| node.depth.saturating_add(1));
        let label = node.map_or_else(
            || {
                root.path()
                    .file_name()
                    .unwrap_or_else(|| root.path().as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
            |node| node.label().to_owned(),
        );
        let path = node.map(|node| node.path.clone());
        let check = Self::tree_checkbox((path, &label, state), cx);
        let indent = u16::try_from(depth.min(12)).unwrap_or_default();
        let row = h_flex()
            .w_full()
            .h_6()
            .items_center()
            .overflow_hidden()
            .text_sm()
            .pl(px(f32::from(indent) * 12.))
            .hover(|style| style.bg(cx.theme().list_hover))
            .child(self.tree_disclosure((node, &label), cx));
        let target = match node {
            None => CanvasContextTarget::Background,
            Some(node) if node.directory => CanvasContextTarget::Folder(
                codeview_graph::FolderId::new(root.id(), node.path.clone()),
            ),
            Some(node) => CanvasContextTarget::File(FileId::new(root.id(), node.path.clone())),
        };
        let selection = target.clone();
        let name = h_flex()
            .id(SharedString::from(format!("tree-name:{key}")))
            .role(Role::Button)
            .aria_label(label.clone())
            .test_support()
            .pl_2()
            .gap_1()
            .min_w_0()
            .flex_1()
            .h_full()
            .when(!hidden, |el| el.cursor_pointer())
            .when(hidden, |el| el.text_color(cx.theme().muted_foreground))
            .when(!directory || node.is_none(), |el| {
                let icon = if directory {
                    IconName::FolderOpen
                } else {
                    IconName::FileText
                };
                el.child(
                    Icon::new(icon)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(div().truncate().child(label))
            .on_click(cx.listener(move |view, _, _, cx| {
                if !hidden {
                    view.select_tree_row(&selection, cx);
                }
            }));
        let owner = cx.weak_entity();
        let row = row
            .id(SharedString::from(format!("tree-row:{key}")))
            .child(check)
            .child(name)
            .context_menu(move |menu, _, cx| {
                crate::context_menu::tree_menu(menu, (&owner, &target), cx)
            });
        div().w_full().child(row)
    }

    fn select_tree_row(&mut self, target: &CanvasContextTarget, cx: &mut Context<'_, Self>) {
        match target {
            CanvasContextTarget::Background => {
                self.canvas.update(cx, |canvas, cx| canvas.fit_all(cx))
            }
            CanvasContextTarget::File(file) => self.navigate_path(&PathId::File(file.clone()), cx),
            CanvasContextTarget::Folder(folder) => {
                let path = codeview_search::FolderId::new(folder.root(), folder.path().clone());
                self.navigate_path(&PathId::Folder(path), cx);
            }
            CanvasContextTarget::Symbol { .. } => {}
        }
    }
}
