use std::collections::HashMap;

use codeview_canvas::CanvasVisibility;
use codeview_persistence::FileTreeState;
use gpui_kit::{Context, base::CheckboxState};

use super::{CodeView, FileTree, RootFileTree, Tree};

#[derive(Default)]
pub(super) struct HiddenCounts(HashMap<Option<usize>, usize>);

impl Tree {
    pub(super) fn count_hidden(
        &self,
        state: &FileTreeState,
        visibility: &CanvasVisibility,
    ) -> HiddenCounts {
        let mut counts = HiddenCounts::default();
        if state.root_hidden() || state.hidden().is_empty() {
            return counts;
        }
        for path in state.hidden() {
            let Some(&id) = self.by_path.get(path.as_str()) else {
                continue;
            };
            if path
                .as_str()
                .rsplit_once('/')
                .is_some_and(|(parent, _)| visibility.hides(parent))
            {
                continue;
            }
            counts.add_branch(self, id);
        }
        counts
    }
}

impl HiddenCounts {
    fn add_branch(&mut self, tree: &Tree, id: usize) {
        let Some(node) = tree.nodes.get(id) else {
            return;
        };
        let mut parent = node.parent;
        loop {
            let count = self.0.entry(parent).or_default();
            *count = count.saturating_add(node.files);
            let Some(ancestor) = parent.and_then(|id| tree.nodes.get(id)) else {
                break;
            };
            parent = ancestor.parent;
        }
    }
}

impl RootFileTree {
    fn check_state(&self, path: Option<&str>) -> CheckboxState {
        if self.visibility.hides(path.unwrap_or_default()) {
            return CheckboxState::Unchecked;
        }
        let id = path.and_then(|p| self.tree.by_path.get(p).copied());
        if path.is_some() && id.is_none() {
            return CheckboxState::Checked;
        }
        let hidden = self.counts.0.get(&id).copied().unwrap_or_default();
        let total = id
            .and_then(|id| self.tree.nodes.get(id))
            .map_or(self.tree.files, |node| node.files);
        match hidden {
            0 => CheckboxState::Checked,
            n if n == total => CheckboxState::Unchecked,
            _ => CheckboxState::Indeterminate,
        }
    }
}

impl FileTree {
    pub(crate) fn has_hidden_paths(&self) -> bool {
        self.roots
            .iter()
            .any(|root| root.check_state(None) != CheckboxState::Checked)
    }

    #[cfg(test)]
    pub(crate) fn is_path_hidden(&self, path: &str) -> bool {
        self.roots
            .first()
            .is_some_and(|root| root.check_state(Some(path)) == CheckboxState::Unchecked)
    }

    pub(crate) fn is_root_path_hidden(&self, id: codeview_model::RootId, path: &str) -> bool {
        self.check_root_state(id, Some(path)) == CheckboxState::Unchecked
    }

    pub(crate) fn check_state(&self, path: Option<&str>) -> CheckboxState {
        self.roots
            .first()
            .map_or(CheckboxState::Checked, |root| root.check_state(path))
    }

    pub(crate) fn check_root_state(
        &self,
        id: codeview_model::RootId,
        path: Option<&str>,
    ) -> CheckboxState {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .map_or(CheckboxState::Checked, |root| root.check_state(path))
    }
}

impl CodeView {
    #[cfg(test)]
    pub(crate) fn hide_tree_path(&mut self, path: &str, cx: &mut Context<'_, Self>) {
        let Some(id) = self.files.roots.first().map(|root| root.id) else {
            return;
        };
        self.hide_root_tree_path((id, path), cx);
    }

    pub(crate) fn hide_root_tree_path(
        &mut self,
        (id, path): (codeview_model::RootId, &str),
        cx: &mut Context<'_, Self>,
    ) {
        let should_hide = self
            .files
            .roots
            .iter()
            .find(|root| root.id == id)
            .is_some_and(|root| {
                root.tree.by_path.contains_key(path) && !self.files.is_root_path_hidden(id, path)
            });
        if should_hide {
            let state = self.files.set_root_visible((id, Some(path), false));
            self.apply_root_visibility((id, state), cx);
        }
    }

    pub(crate) fn show_all_tree_paths(&mut self, cx: &mut Context<'_, Self>) {
        let states: Vec<_> = self
            .files
            .roots
            .iter()
            .map(|root| (root.id, root.set_visible(None, true)))
            .collect();
        for (id, state) in states {
            self.apply_root_visibility((id, state), cx);
        }
    }
}
