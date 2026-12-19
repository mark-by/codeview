use std::sync::Arc;

use codeview_persistence::WorkspaceFilters;
use gpui_kit::{
    Context, IntoElement, Window,
    assets::IconName,
    component::{
        Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};

use super::{CodeView, Node};

const ONLY_CODE: &str = "tree-only-code";
const HIDE_DOTFILES: &str = "tree-hide-dotfiles";

#[derive(Clone, Copy, Default)]
pub(super) struct Filters {
    pub(super) only_code: bool,
    hide_dotfiles: bool,
    pub(super) fold_matches: bool,
}

impl Filters {
    pub(super) fn expand_matches(self, query: &str) -> bool {
        !self.fold_matches && !query.trim().is_empty()
    }

    pub(super) fn accepts(self, node: &Node) -> bool {
        if self.hide_dotfiles && node.label().starts_with('.') {
            return false;
        }
        !self.only_code || node.is_directory() || is_code(node.label())
    }
}

fn is_code(name: &str) -> bool {
    codeview_lsp::Language::ecma(name).is_some()
        || matches!(
            name.rsplit_once('.'),
            Some((_, "cs" | "rs" | "go" | "py" | "sh" | "bash" | "html"))
        )
}

#[derive(Clone, Copy)]
enum FilterAction {
    Exclusions,
    OnlyCode,
    ShowHidden,
    Expand,
    Collapse,
    Reset,
}

impl CodeView {
    pub(crate) fn restore_tree_filters(&mut self, filters: &WorkspaceFilters) {
        self.files.filters = Filters {
            only_code: filters.display().is_active(ONLY_CODE),
            hide_dotfiles: filters.display().is_active(HIDE_DOTFILES),
            fold_matches: false,
        };
    }

    pub(crate) fn save_tree_filters(&self, filters: &mut WorkspaceFilters) {
        for (flag, active) in [
            (ONLY_CODE, self.files.filters.only_code),
            (HIDE_DOTFILES, self.files.filters.hide_dotfiles),
        ] {
            if active {
                filters.display_mut().activate(flag);
            } else {
                filters.display_mut().deactivate(flag);
            }
        }
    }

    pub(super) fn tree_filters(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let filters = self.files.filters;
        Button::new("tree-filters")
            .ghost()
            .small()
            .icon(IconName::ListFilter)
            .accessibility_label("File filters")
            .tooltip("File filters")
            .selected(filters.only_code || filters.hide_dotfiles)
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, action| {
                    let owner = owner.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        if let Some(view) = owner.upgrade() {
                            view.update(cx, |view, cx| view.apply_filter((action, window), cx));
                        }
                    })
                };
                menu.accessibility_label("File filters")
                    .item(item("Only code", FilterAction::OnlyCode).checked(filters.only_code))
                    .item(
                        item("Show hidden files", FilterAction::ShowHidden)
                            .checked(!filters.hide_dotfiles),
                    )
                    .separator()
                    .item(item(
                        "Excluded files and folders…",
                        FilterAction::Exclusions,
                    ))
                    .item(item("Expand all", FilterAction::Expand))
                    .item(item("Collapse all", FilterAction::Collapse))
                    .separator()
                    .item(item("Reset filters", FilterAction::Reset))
            })
    }

    fn apply_filter(
        &mut self,
        (action, window): (FilterAction, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        let filters = &mut self.files.filters;
        match action {
            FilterAction::Exclusions => return self.open_indexing(window, cx),
            FilterAction::OnlyCode => filters.only_code = !filters.only_code,
            FilterAction::ShowHidden => filters.hide_dotfiles = !filters.hide_dotfiles,
            FilterAction::Expand | FilterAction::Collapse => {
                let collapse = matches!(action, FilterAction::Collapse);
                self.files.reveal = None;
                filters.fold_matches = collapse;
                for root in &mut self.files.roots {
                    let state = &root.state;
                    let expanded = if collapse {
                        state
                            .expanded()
                            .iter()
                            .filter(|path| !root.tree.contains_folder(path))
                            .cloned()
                            .collect()
                    } else {
                        state
                            .expanded()
                            .iter()
                            .chain(root.tree.folders())
                            .cloned()
                            .collect()
                    };
                    root.state = Arc::new(state.with_disclosure(expanded, false));
                }
                self.refresh_tree(cx);
                let ids: Vec<_> = self.files.roots.iter().map(|root| root.id).collect();
                for id in ids {
                    self.save_root_tree(id, cx);
                }
                return;
            }
            FilterAction::Reset => {
                *filters = Filters::default();
                self.tree_query
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        self.filter_tree(cx);
        self.view_state_changed(cx);
    }
}
