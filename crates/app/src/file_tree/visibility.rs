use std::collections::HashMap;

use codeview_canvas::CanvasVisibility;
use gpui_kit::{Context, base::CheckboxState};

use super::{CodeView, FileTree, RootFileTree, Tree};

#[derive(Default)]
pub(super) struct HiddenCounts(HashMap<Option<usize>, usize>);

impl Tree {
    pub(super) fn count_hidden(&self, visibility: &CanvasVisibility) -> HiddenCounts {
        let mut counts = HiddenCounts::default();
        for (path, hidden) in visibility.path_rules() {
            let Some(node) = self.node(path) else {
                continue;
            };
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            if visibility.hides(parent) == hidden {
                continue;
            }
            // Сначала обрабатываем родителей. До первого исключения вся ветка
            // наследует одно правило, противоположное новому.
            let mut ancestor = node.parent();
            loop {
                let folder = ancestor.and_then(|id| self.nodes.get(id));
                let total = folder.map_or_else(|| self.file_count(), |folder| folder.files);
                let count = counts
                    .0
                    .entry(ancestor)
                    .or_insert(if hidden { 0 } else { total });
                *count = if hidden {
                    count.saturating_add(node.files)
                } else {
                    count.saturating_sub(node.files)
                };
                let Some(folder) = folder else { break };
                ancestor = folder.parent();
            }
        }
        counts
    }
}

impl RootFileTree {
    fn check_state(&self, path: Option<&str>) -> CheckboxState {
        let id = path
            .filter(|_| !self.counts.0.is_empty())
            .and_then(|path| self.tree.node_index(path));
        let Some(&hidden) = self
            .counts
            .0
            .get(&id)
            .filter(|_| path.is_none() || id.is_some())
        else {
            return if self.visibility.hides(path.unwrap_or_default()) {
                CheckboxState::Unchecked
            } else {
                CheckboxState::Checked
            };
        };
        let total = id
            .and_then(|id| self.tree.nodes.get(id))
            .map_or_else(|| self.tree.file_count(), |node| node.files);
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
            .any(|root| root.state.root_hidden() || !root.state.hidden().is_empty())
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
                root.tree.node_index(path).is_some() && !self.files.is_root_path_hidden(id, path)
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
