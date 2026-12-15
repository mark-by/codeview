use std::collections::HashMap;

use codeview_canvas::CanvasVisibility;
use codeview_persistence::FileTreeState;
use gpui_kit::{Context, base::CheckboxState};

use super::{CodeView, FileTree, Tree};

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

impl FileTree {
    pub(crate) fn has_hidden_paths(&self) -> bool {
        self.check_state(None) != CheckboxState::Checked
    }

    pub(crate) fn is_path_hidden(&self, path: &str) -> bool {
        self.check_state(Some(path)) == CheckboxState::Unchecked
    }

    pub(crate) fn check_state(&self, path: Option<&str>) -> CheckboxState {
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

impl CodeView {
    pub(crate) fn hide_tree_path(&mut self, path: &str, cx: &mut Context<'_, Self>) {
        if self.files.tree.by_path.contains_key(path) && !self.files.is_path_hidden(path) {
            let state = self.files.set_visible(Some(path), false);
            self.apply_visibility(state, cx);
        }
    }

    pub(crate) fn show_all_tree_paths(&mut self, cx: &mut Context<'_, Self>) {
        let state = self.files.set_visible(None, true);
        self.apply_visibility(state, cx);
    }
}
