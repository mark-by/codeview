use std::ops::Range;

use codeview_canvas::CanvasContextTarget;
use codeview_model::{FileId, RelativePath, RootId};
use codeview_search::PathId;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName,
    base::{Checkbox, CheckboxState},
    component::menu::ContextMenuExt as _,
    component::{ActiveTheme, Icon, Sizable as _, StyledExt as _, h_flex, input::Input, v_flex},
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use super::Node;
use crate::CodeView;

impl CodeView {
    pub(crate) fn file_tree_panel(&self, cx: &Context<'_, Self>) -> Div {
        self.tree_panel(false, cx)
    }

    pub(super) fn tree_panel(&self, workspace: bool, cx: &Context<'_, Self>) -> Div {
        let query = self.tree_query.read(cx).value();
        let multi_root = self.files.is_multi_root();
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
            .when_some(
                self.files.roots.first().filter(|_| !multi_root),
                |panel, root| {
                    panel.child(
                        self.tree_row((root.id, None, workspace), cx)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .font_semibold(),
                    )
                },
            );
        if !multi_root
            && self
                .files
                .roots
                .first()
                .is_some_and(|root| !self.files.open(root.id, None))
            && !self.files.filters.expand_matches(&query)
        {
            return panel;
        }
        let has_nodes = self
            .files
            .roots
            .iter()
            .any(|root| !root.tree.nodes.is_empty());
        if self.files.rows.is_empty() && has_nodes {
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
            cx.processor(move |view, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| {
                        let (root, node) = view.files.row(index)?;
                        Some(view.tree_row((root, node, workspace), cx))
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
        (root, path, label, state, multi_root): (
            RootId,
            Option<RelativePath>,
            &str,
            CheckboxState,
            bool,
        ),
        cx: &Context<'_, Self>,
    ) -> Checkbox {
        let key = tree_key(root, path.as_ref(), multi_root);
        let id = SharedString::from(format!("tree-check:{key}"));
        let toggle = cx.listener(move |view, _: &ClickEvent, _, cx| {
            if multi_root {
                view.toggle_root_tree((root, path.as_ref().map(RelativePath::as_str)), cx);
            } else {
                view.toggle_tree(path.as_ref().map(RelativePath::as_str), cx);
            }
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
        (root, node, label, multi_root): (RootId, Option<&Node>, &str, bool),
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        if node.is_some_and(|node| !node.is_directory()) {
            return div().w_4().flex_shrink_0().into_any_element();
        }
        let filtering = self
            .files
            .filters
            .expand_matches(&self.tree_query.read(cx).value());
        let expanded = filtering || self.files.open(root, node.map(|node| &node.path));
        let chevron = if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let key = tree_key(root, node.map(|node| &node.path), multi_root);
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
                view.fold_root_tree((root, path.clone()), cx);
            }))
            .into_any_element()
    }

    fn tree_row(
        &self,
        (root, node, workspace): (RootId, Option<&Node>, bool),
        cx: &Context<'_, Self>,
    ) -> Div {
        let Some(snapshot) = &self.snapshot else {
            return div();
        };
        let multi_root = self.files.is_multi_root();
        let key = tree_key(root, node.map(|node| &node.path), multi_root);
        let state = self
            .files
            .check_root_state(root, node.map(|node| node.path.as_str()));
        let hidden = state == CheckboxState::Unchecked;
        let directory = node.is_none_or(Node::is_directory);
        let depth = node.map_or(0, |node| node.depth.saturating_add(1));
        let (label, accessible_label) = self.tree_labels((root, node), snapshot);
        let path = node.map(|node| node.path.clone());
        let check = Self::tree_checkbox((root, path, &accessible_label, state, multi_root), cx);
        let indent = u16::try_from(depth.min(12)).unwrap_or_default();
        let row = h_flex()
            .w_full()
            .h_6()
            .items_center()
            .overflow_hidden()
            .text_sm()
            .pl(px(f32::from(indent) * 12.))
            .child(self.tree_disclosure((root, node, &accessible_label, multi_root), cx));
        let target = Self::tree_target(root, node);
        let selection = target.clone();
        let active = self.tree_target_active(&target, cx);
        let name = h_flex()
            .id(SharedString::from(format!("tree-name:{key}")))
            .role(Role::Button)
            .aria_label(accessible_label)
            .test_support()
            .pl_2()
            .gap_1()
            .min_w_0()
            .flex_1()
            .h_full()
            .when(!hidden, gpui_kit::Styled::cursor_pointer)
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
            .role(Role::ListBoxOption)
            .aria_selected(active)
            .test_support()
            .when(active, |row| row.bg(cx.theme().accent).font_semibold())
            .when(!active, |row| {
                row.hover(|style| style.bg(cx.theme().list_hover))
            })
            .child(check)
            .child(name)
            .when(workspace && node.is_none(), |row| {
                let repo = self.changes.data.repositories.get(&root);
                row.children(repo.map(|repo| {
                    let branch = if repo.branch == "(detached)" {
                        repo.head
                            .as_ref()
                            .and_then(|oid| oid.as_str().get(..8))
                            .unwrap_or("HEAD")
                    } else {
                        &repo.branch
                    };
                    div()
                        .text_xs()
                        .min_w_0()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(branch.to_owned())
                }))
                .child(self.workspace_root_menu(root, cx))
            })
            .context_menu(move |menu, _, cx| {
                crate::app::context_menu::tree_menu(menu, (&owner, &target), cx)
            });
        div().w_full().child(row)
    }

    fn tree_labels(
        &self,
        (root, node): (RootId, Option<&Node>),
        snapshot: &codeview_workspace::RevisionSnapshot,
    ) -> (String, String) {
        let root_name = if self.files.is_multi_root() {
            self.files.root_presentation(root).map(|(root, _)| {
                root.path()
                    .file_name()
                    .unwrap_or_else(|| root.path().as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
        } else {
            None
        };
        let label = node.map_or_else(
            || {
                root_name.clone().unwrap_or_else(|| {
                    let root = snapshot.root();
                    root.path()
                        .file_name()
                        .unwrap_or_else(|| root.path().as_os_str())
                        .to_string_lossy()
                        .into_owned()
                })
            },
            |node| node.label().to_owned(),
        );
        let accessible_label = match (&root_name, node) {
            (Some(root), Some(node)) => format!("{root}: {}", node.path.as_str()),
            _ => label.clone(),
        };
        (label, accessible_label)
    }
    fn tree_target(root: RootId, node: Option<&Node>) -> CanvasContextTarget {
        match node {
            None => CanvasContextTarget::Background,
            Some(node) if node.is_directory() => {
                CanvasContextTarget::Folder(codeview_graph::FolderId::new(root, node.path.clone()))
            }
            Some(node) => CanvasContextTarget::File(FileId::new(root, node.path.clone())),
        }
    }
    fn tree_target_active(&self, target: &CanvasContextTarget, cx: &Context<'_, Self>) -> bool {
        let selected = self.canvas.read(cx).state().selection();
        match target {
            CanvasContextTarget::File(file) => {
                self.files.focus.as_ref() == Some(file)
                    || selected.is_node_selected(&codeview_graph::NodeId::File(file.clone()))
            }
            CanvasContextTarget::Folder(folder) => {
                selected.is_node_selected(&codeview_graph::NodeId::Folder(folder.clone()))
            }
            CanvasContextTarget::Background
            | CanvasContextTarget::Symbol { .. }
            | CanvasContextTarget::BaseSymbol { .. } => false,
            unknown => {
                tracing::warn!(?unknown, "Неизвестная цель строки дерева");
                false
            }
        }
    }
    fn select_tree_row(&mut self, target: &CanvasContextTarget, cx: &mut Context<'_, Self>) {
        match target {
            CanvasContextTarget::Background => {
                self.canvas.update(cx, codeview_canvas::CanvasView::fit_all);
            }
            CanvasContextTarget::File(file) => self.navigate_path(&PathId::File(file.clone()), cx),
            CanvasContextTarget::Folder(folder) => {
                let path = codeview_search::FolderId::new(folder.root(), folder.path().clone());
                self.navigate_path(&PathId::Folder(path), cx);
            }
            CanvasContextTarget::Symbol { .. } | CanvasContextTarget::BaseSymbol { .. } => {}
            unknown => {
                self.error = Some(format!("Неизвестная цель строки дерева: {unknown:?}").into());
                cx.notify();
            }
        }
    }
}

fn tree_key(root: RootId, path: Option<&RelativePath>, multi_root: bool) -> String {
    let path = path.map_or("", RelativePath::as_str);
    if multi_root {
        format!("{}:{path}", root.as_uuid())
    } else {
        path.to_owned()
    }
}
