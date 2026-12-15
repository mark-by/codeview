use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use codeview_canvas::CanvasVisibility;
use codeview_model::RelativePath;
use codeview_persistence::FileTreeState;
use gpui_kit::{AppContext as _, Context, ScrollStrategy, Task, UniformListScrollHandle, Window};
use regex::Regex;

use crate::CodeView;

mod filters;
mod panel;
mod visibility;

#[derive(Default)]
pub(crate) struct FileTree {
    tree: Arc<Tree>,
    state: Arc<FileTreeState>,
    visibility: CanvasVisibility,
    counts: visibility::HiddenCounts,
    filters: filters::Filters,
    rows: Vec<usize>,
    search: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

impl FileTree {
    pub(crate) fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn load(&mut self, tree: Arc<Tree>, state: FileTreeState) -> CanvasVisibility {
        self.rows.clear();
        self.tree = tree;
        self.install_visibility(state);
        self.visibility.clone()
    }

    fn install_visibility(&mut self, state: FileTreeState) {
        self.visibility = CanvasVisibility::new(state.hidden(), state.root_hidden());
        self.counts = self.tree.count_hidden(&state, &self.visibility);
        self.state = Arc::new(state);
    }

    pub(crate) fn toggle(&self, path: Option<&str>) -> FileTreeState {
        let show = self.check_state(path) != gpui_kit::base::CheckboxState::Checked;
        self.set_visible(path, show)
    }
}

impl CodeView {
    pub(crate) fn switch_project(
        &mut self,
        (root, window): (std::path::PathBuf, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        self.files.filters = filters::Filters::default();
        for field in [&self.tree_query, &self.search] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.open_root(Some(root), cx);
    }

    pub(crate) fn filter_tree(&mut self, cx: &Context<'_, Self>) {
        self.files.filters.fold_matches = false;
        self.files.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh_tree(cx);
    }

    pub(crate) fn refresh_tree(&mut self, cx: &Context<'_, Self>) {
        let query = self.tree_query.read(cx).value().to_string();
        let tree = Arc::clone(&self.files.tree);
        let state = Arc::clone(&self.files.state);
        let filters = self.files.filters;
        self.files.search = Some(cx.spawn(async move |view, cx| {
            let rows = cx
                .background_spawn(async move { tree.rows(state.collapsed(), (filters, &query)) })
                .await;
            if let Err(error) = view.update(cx, |view, cx| {
                view.files.rows = rows;
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до обновления дерева");
            }
        }));
    }

    fn toggle_tree(&mut self, path: Option<&str>, cx: &mut Context<'_, Self>) {
        let state = self.files.toggle(path);
        self.apply_visibility(state, cx);
    }

    fn apply_visibility(&mut self, state: FileTreeState, cx: &mut Context<'_, Self>) {
        self.files.install_visibility(state);
        self.symbols.clear();
        self.symbol_error = None;
        self.canvas.update(cx, |canvas, cx| {
            canvas.set_visibility(self.files.visibility.clone(), cx);
        });
        self.save_tree(cx);
    }

    fn fold_tree(&mut self, path: Option<&str>, cx: &mut Context<'_, Self>) {
        let state = &self.files.state;
        let fold = if self
            .files
            .filters
            .expand_matches(&self.tree_query.read(cx).value())
        {
            let expanded = FileTreeState::new(
                state.hidden().clone(),
                BTreeSet::new(),
                (state.root_hidden(), false),
            );
            Tree::fold(&expanded, path)
        } else {
            Tree::fold(state, path)
        };
        self.files.filters.fold_matches = true;
        self.files.state = Arc::new(fold);
        self.refresh_tree(cx);
        self.save_tree(cx);
    }

    fn save_tree(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(settings) = &mut self.settings {
            settings.set_file_tree(self.files.state.as_ref().clone());
            self.view_state_changed(cx);
        }
        cx.notify();
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
    by_path: HashMap<String, usize>,
    files: usize,
    folders: BTreeSet<RelativePath>,
}

#[derive(Debug)]
struct Node {
    path: RelativePath,
    parent: Option<usize>,
    depth: usize,
    directory: bool,
    end: usize,
    files: usize,
}

impl Node {
    fn label(&self) -> &str {
        self.path.as_str().rsplit('/').next().unwrap_or_default()
    }

    fn matches_path(&self, pattern: &Regex) -> bool {
        let path = self.path.as_str();
        pattern.is_match(path) || (self.directory && pattern.is_match(&format!("{path}/")))
    }
}

#[derive(Default)]
struct Directory {
    folders: BTreeMap<String, Self>,
    files: BTreeMap<String, RelativePath>,
}

impl Tree {
    pub(crate) fn new(paths: impl IntoIterator<Item = RelativePath>) -> Self {
        let mut root = Directory::default();
        for path in paths {
            let mut directory = &mut root;
            let mut components = path.as_str().split('/');
            let Some(name) = components.next_back() else {
                continue;
            };
            for component in components {
                directory = directory.folders.entry(component.to_owned()).or_default();
            }
            directory.files.insert(name.to_owned(), path);
        }
        let mut tree = Self::default();
        tree.flatten(root, None);
        tree.by_path = tree
            .nodes
            .iter()
            .enumerate()
            .map(|(id, node)| (node.path.as_str().to_owned(), id))
            .collect();
        tree
    }

    fn flatten(&mut self, directory: Directory, parent: Option<usize>) {
        let ancestor = parent.and_then(|id| self.nodes.get(id));
        let depth = ancestor.map_or(0, |node| node.depth.saturating_add(1));
        let prefix = ancestor.map_or_else(String::new, |node| format!("{}/", node.path.as_str()));
        for (name, children) in directory.folders {
            let Ok(path) = RelativePath::new(&format!("{prefix}{name}")) else {
                continue;
            };
            let index = self.nodes.len();
            self.folders.insert(path.clone());
            self.nodes.push(Node {
                path,
                parent,
                depth,
                directory: true,
                end: index,
                files: 0,
            });
            let before = self.files;
            self.flatten(children, Some(index));
            let end = self.nodes.len();
            if let Some(node) = self.nodes.get_mut(index) {
                node.end = end;
                node.files = self.files.saturating_sub(before);
            }
        }
        for path in directory.files.into_values() {
            self.files = self.files.saturating_add(1);
            self.nodes.push(Node {
                path,
                parent,
                depth,
                directory: false,
                end: self.nodes.len().saturating_add(1),
                files: 1,
            });
        }
    }

    fn rows(
        &self,
        collapsed: &BTreeSet<RelativePath>,
        (filters, query): (filters::Filters, &str),
    ) -> Vec<usize> {
        let matches =
            (!query.trim().is_empty() || filters.only_code).then(|| self.matches(query, filters));
        let expand = filters.expand_matches(query);
        let mut rows = Vec::new();
        let mut index = 0;
        while let Some(node) = self.nodes.get(index) {
            let include = matches.as_ref().map_or_else(
                || filters.accepts(node),
                |flags| flags.get(index).copied().unwrap_or_default(),
            );
            if include {
                rows.push(index);
            }
            index = if !include || (!expand && node.directory && collapsed.contains(&node.path)) {
                node.end
            } else {
                index.saturating_add(1)
            };
        }
        rows
    }

    fn matches(&self, query: &str, filters: filters::Filters) -> Vec<bool> {
        let Ok(pattern) = filter_pattern(query) else {
            return Vec::new();
        };
        let mut included = vec![false; self.nodes.len()];
        let mut end = 0;
        let mut skip = 0;
        for (index, node) in self.nodes.iter().enumerate() {
            if index < skip {
                continue;
            }
            if !filters.accepts(node) {
                skip = node.end;
                continue;
            }
            if index >= end && !node.matches_path(&pattern) {
                continue;
            }
            end = end.max(node.end);
            if node.directory && filters.only_code {
                continue;
            }
            self.include_branch(index, &mut included);
        }
        included
    }

    fn include_branch(&self, index: usize, included: &mut [bool]) {
        let mut ancestor = Some(index);
        while let Some(id) = ancestor {
            let Some(flag) = included.get_mut(id) else {
                break;
            };
            if *flag {
                break;
            }
            *flag = true;
            ancestor = self.nodes.get(id).and_then(|n| n.parent);
        }
    }

    pub(crate) fn fold(state: &FileTreeState, path: Option<&str>) -> FileTreeState {
        let mut collapsed = state.collapsed().clone();
        let mut root = state.root_collapsed();
        if let Some(path) = path {
            if let Ok(path) = RelativePath::new(path)
                && !collapsed.remove(&path)
            {
                collapsed.insert(path);
            }
        } else {
            root = !root;
        }
        FileTreeState::new(
            state.hidden().clone(),
            collapsed,
            (state.root_hidden(), root),
        )
    }
}

impl FileTree {
    fn set_visible(&self, path: Option<&str>, show: bool) -> FileTreeState {
        let state = &self.state;
        let Some(path) = path else {
            return FileTreeState::new(
                BTreeSet::new(),
                state.collapsed().clone(),
                (!show, state.root_collapsed()),
            );
        };
        let mut hidden = state.hidden().clone();
        if show {
            // При включении одного потомка раскрываем только его ветку.
            hidden.retain(|entry| !is_inside(path, entry.as_str()));
            if self.visibility.hides(path) {
                self.hide_siblings(path, &mut hidden);
            }
        } else if let Ok(path) = RelativePath::new(path) {
            hidden.insert(path);
        }
        hidden.retain(|entry| entry.as_str() == path || !is_inside(entry.as_str(), path));
        FileTreeState::new(
            hidden,
            state.collapsed().clone(),
            (false, state.root_collapsed()),
        )
    }

    fn hide_siblings(&self, target: &str, hidden: &mut BTreeSet<RelativePath>) {
        let mut next = 0;
        while let Some(node) = self.tree.nodes.get(next) {
            if is_inside(target, node.path.as_str()) {
                next = next.saturating_add(1);
                continue;
            }
            next = node.end;
            let parent = node.parent.and_then(|id| self.tree.nodes.get(id));
            let restore = parent.map_or_else(
                || self.state.root_hidden(),
                |parent| {
                    let path = parent.path.as_str();
                    is_inside(target, path) && target != path && self.visibility.hides(path)
                },
            );
            if restore {
                hidden.insert(node.path.clone());
            }
        }
    }
}

#[cfg(test)]
impl Tree {
    pub(crate) fn labels(&self, state: &FileTreeState, query: &str) -> Vec<&str> {
        self.rows(state.collapsed(), (filters::Filters::default(), query))
            .into_iter()
            .filter_map(|i| self.nodes.get(i))
            .map(Node::label)
            .collect()
    }

    pub(crate) fn excluded(&self, state: &FileTreeState) -> Vec<&str> {
        let mut paths: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| !n.directory && hidden_by(state, n.path.as_str()))
            .map(|n| n.path.as_str())
            .collect();
        paths.sort_unstable();
        paths
    }
}

fn is_inside(path: &str, directory: &str) -> bool {
    path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|tail| tail.starts_with('/'))
}

#[cfg(test)]
fn hidden_by(state: &FileTreeState, path: &str) -> bool {
    state.root_hidden()
        || state
            .hidden()
            .iter()
            .any(|entry| is_inside(path, entry.as_str()))
}

fn filter_pattern(query: &str) -> Result<Regex, regex::Error> {
    let alternatives = query
        .split([',', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|term| {
            let escaped = regex::escape(term).replace(r"\*", ".*").replace(r"\?", ".");
            if term.ends_with('/') {
                format!("(?:^|/){escaped}")
            } else if term.contains(['*', '?']) {
                format!(r"(?:^|/){escaped}$")
            } else {
                escaped
            }
        })
        .collect::<Vec<_>>()
        .join("|");
    Regex::new(&format!("(?i){alternatives}"))
}
