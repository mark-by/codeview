use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_canvas::CanvasVisibility;
use codeview_model::RelativePath;
use codeview_persistence::FileTreeState;
use gpui_kit::{AppContext as _, Context, ScrollStrategy, Task, UniformListScrollHandle, Window};
use regex::Regex;

use crate::CodeView;

mod panel;

#[derive(Default)]
pub(crate) struct FileTree {
    tree: Arc<Tree>,
    state: FileTreeState,
    visibility: CanvasVisibility,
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
        self.visibility = CanvasVisibility::new(state.hidden(), state.root_hidden());
        self.state = state;
        self.visibility.clone()
    }
}

impl CodeView {
    pub(crate) fn switch_project(
        &mut self,
        (root, window): (std::path::PathBuf, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        for field in [&self.tree_query, &self.search] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.open_root(Some(root), cx);
    }

    pub(crate) fn filter_tree(&mut self, cx: &Context<'_, Self>) {
        self.files.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh_tree(cx);
    }

    pub(crate) fn refresh_tree(&mut self, cx: &Context<'_, Self>) {
        let query = self.tree_query.read(cx).value().to_string();
        let tree = Arc::clone(&self.files.tree);
        let state = self.files.state.clone();
        self.files.search = Some(cx.spawn(async move |view, cx| {
            let rows = cx
                .background_spawn(async move { tree.rows(&state, &query) })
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
        let state = self.files.tree.toggle(&self.files.state, path);
        self.files.visibility = CanvasVisibility::new(state.hidden(), state.root_hidden());
        self.files.state = state;
        self.symbols.clear();
        self.symbol_error = None;
        self.canvas.update(cx, |canvas, cx| {
            canvas.set_visibility(self.files.visibility.clone(), cx);
        });
        self.save_tree(cx);
    }

    fn fold_tree(&mut self, path: Option<&str>, cx: &mut Context<'_, Self>) {
        if !self.tree_query.read(cx).value().trim().is_empty() {
            return;
        }
        self.files.state = Tree::fold(&self.files.state, path);
        self.refresh_tree(cx);
        self.save_tree(cx);
    }

    fn save_tree(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(settings) = &mut self.settings {
            settings.set_file_tree(self.files.state.clone());
            self.view_state_changed(cx);
        }
        cx.notify();
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
}

#[derive(Debug)]
struct Node {
    path: RelativePath,
    parent: Option<usize>,
    depth: usize,
    directory: bool,
    end: usize,
}

impl Node {
    fn label(&self) -> &str {
        self.path.as_str().rsplit('/').next().unwrap_or_default()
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
            self.nodes.push(Node {
                path,
                parent,
                depth,
                directory: true,
                end: index,
            });
            self.flatten(children, Some(index));
            let end = self.nodes.len();
            if let Some(node) = self.nodes.get_mut(index) {
                node.end = end;
            }
        }
        for path in directory.files.into_values() {
            self.nodes.push(Node {
                path,
                parent,
                depth,
                directory: false,
                end: self.nodes.len().saturating_add(1),
            });
        }
    }

    fn rows(&self, state: &FileTreeState, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            let mut rows = Vec::new();
            let mut index = 0;
            while let Some(node) = self.nodes.get(index) {
                rows.push(index);
                index = if node.directory && state.collapsed().contains(&node.path) {
                    node.end
                } else {
                    index.saturating_add(1)
                };
            }
            return rows;
        }
        self.matches(query)
    }

    fn matches(&self, query: &str) -> Vec<usize> {
        let Ok(pattern) = filter_pattern(query) else {
            return Vec::new();
        };
        let mut included = vec![false; self.nodes.len()];
        let mut end = 0;
        for (index, node) in self.nodes.iter().enumerate() {
            let path = node.path.as_str();
            let matched = index < end
                || pattern.is_match(path)
                || (node.directory && pattern.is_match(&format!("{path}/")));
            if !matched {
                continue;
            }
            end = end.max(node.end);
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
        included
            .into_iter()
            .enumerate()
            .filter_map(|(id, yes)| yes.then_some(id))
            .collect()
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

    pub(crate) fn toggle(&self, state: &FileTreeState, path: Option<&str>) -> FileTreeState {
        let Some(path) = path else {
            return FileTreeState::new(
                BTreeSet::new(),
                state.collapsed().clone(),
                (!state.root_hidden(), state.root_collapsed()),
            );
        };
        let mut hidden = state.hidden().clone();
        if hidden_by(state, path) {
            // При включении одного потомка раскрываем только его ветку.
            hidden.retain(|entry| !is_inside(path, entry.as_str()));
            self.hide_siblings((state, path), &mut hidden);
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

    fn hide_siblings(
        &self,
        (state, target): (&FileTreeState, &str),
        hidden: &mut BTreeSet<RelativePath>,
    ) {
        let mut next = 0;
        while let Some(node) = self.nodes.get(next) {
            if is_inside(target, node.path.as_str()) {
                next += 1;
                continue;
            }
            next = node.end;
            let parent = node.parent.and_then(|id| self.nodes.get(id));
            let restore = parent.map_or_else(
                || state.root_hidden(),
                |parent| {
                    let path = parent.path.as_str();
                    is_inside(target, path) && target != path && hidden_by(state, path)
                },
            );
            if restore {
                hidden.insert(node.path.clone());
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn labels(&self, state: &FileTreeState, query: &str) -> Vec<&str> {
        self.rows(state, query)
            .into_iter()
            .filter_map(|i| self.nodes.get(i))
            .map(Node::label)
            .collect()
    }

    #[cfg(test)]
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
