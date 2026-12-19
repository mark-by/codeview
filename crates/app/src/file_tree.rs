use std::sync::Arc;

use codeview_canvas::{CanvasVisibility, WorkspaceVisibility};
use codeview_model::{FileId, RelativePath, RootId};
use codeview_persistence::{FileTreeState, WorkspaceRoot};
use gpui_kit::{AppContext as _, Context, ScrollStrategy, Task, UniformListScrollHandle, Window};
use regex::Regex;

use crate::CodeView;

mod filters;
mod focus;
mod panel;
#[cfg(test)]
mod tests;
mod tree;
mod visibility;
mod workspace;

use tree::Node;
pub(super) use tree::Tree;

#[derive(Default)]
pub(super) struct FileTree {
    roots: Vec<RootFileTree>,
    filters: filters::Filters,
    rows: Vec<TreeRow>,
    search: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    focus: Option<FileId>,
    reveal: Option<(RootId, RelativePath)>,
}

struct RootFileTree {
    root: Option<WorkspaceRoot>,
    id: RootId,
    tree: Arc<Tree>,
    state: Arc<FileTreeState>,
    visibility: CanvasVisibility,
    counts: visibility::HiddenCounts,
}

impl RootFileTree {
    fn new(
        (root, id, tree, state): (Option<WorkspaceRoot>, RootId, Arc<Tree>, FileTreeState),
    ) -> Self {
        let visibility = canvas_visibility(&state);
        let counts = tree.count_hidden(&visibility);
        Self {
            root,
            id,
            tree,
            state: Arc::new(state),
            visibility,
            counts,
        }
    }

    fn install_visibility(&mut self, state: FileTreeState) {
        self.visibility = canvas_visibility(&state);
        self.counts = self.tree.count_hidden(&self.visibility);
        self.state = Arc::new(state);
    }
}

fn canvas_visibility(state: &FileTreeState) -> CanvasVisibility {
    CanvasVisibility::from_rules(state.hidden(), state.shown(), state.root_hidden())
}

#[derive(Clone, Copy)]
struct TreeRow {
    root: RootId,
    node: Option<usize>,
}

impl FileTree {
    pub(crate) const fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) const fn is_multi_root(&self) -> bool {
        self.roots.len() > 1
    }

    #[cfg(test)]
    pub(crate) fn load(&mut self, tree: Arc<Tree>, state: FileTreeState) -> CanvasVisibility {
        self.rows.clear();
        self.roots.clear();
        let root = RootFileTree::new((None, RootId::new(), tree, state));
        let visibility = root.visibility.clone();
        self.roots.push(root);
        visibility
    }

    pub(crate) fn load_roots(
        &mut self,
        roots: impl IntoIterator<Item = (WorkspaceRoot, Arc<Tree>, FileTreeState)>,
    ) -> WorkspaceVisibility {
        self.search = None;
        self.rows = Vec::new();
        self.roots = roots
            .into_iter()
            .map(|(root, tree, state)| {
                let id = root.id();
                RootFileTree::new((Some(root), id, tree, state))
            })
            .collect();
        self.workspace_visibility()
    }

    pub(crate) fn workspace_visibility(&self) -> WorkspaceVisibility {
        let mut visibility = WorkspaceVisibility::default();
        for root in &self.roots {
            visibility.insert(root.id, root.visibility.clone());
        }
        visibility
    }

    fn install_visibility(&mut self, state: FileTreeState) {
        if let Some(root) = self.roots.first_mut() {
            root.install_visibility(state);
        }
    }

    pub(crate) fn contains_folder(&self, id: RootId, path: &RelativePath) -> bool {
        self.roots
            .iter()
            .any(|root| root.id == id && root.tree.contains_folder(path))
    }

    pub(crate) fn install_root_visibility(&mut self, id: RootId, state: FileTreeState) {
        if let Some(root) = self.roots.iter_mut().find(|root| root.id == id) {
            root.install_visibility(state);
        }
    }

    pub(crate) fn state_for(&self, id: RootId) -> Option<&FileTreeState> {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .map(|root| root.state.as_ref())
    }

    pub(crate) fn toggle(&self, path: Option<&str>) -> FileTreeState {
        let show = self.check_state(path) != gpui_kit::base::CheckboxState::Checked;
        self.set_visible(path, show)
    }

    pub(crate) fn toggle_root(&self, id: RootId, path: Option<&str>) -> FileTreeState {
        let show = self.check_root_state(id, path) != gpui_kit::base::CheckboxState::Checked;
        self.set_root_visible((id, path, show))
    }

    #[cfg(test)]
    pub(crate) fn fold(&self, id: RootId, path: Option<&str>) -> FileTreeState {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .map_or_else(FileTreeState::default, |root| {
                root.tree.fold(&root.state, path)
            })
    }

    #[cfg(test)]
    pub(crate) fn rebuild_rows(&mut self, query: &str) {
        self.rows = build_rows(&self.row_sources(), self.filters, query);
    }

    fn row(&self, index: usize) -> Option<(RootId, Option<&Node>)> {
        let row = self.rows.get(index)?;
        let root = self.roots.iter().find(|root| root.id == row.root)?;
        let node = row.node.and_then(|id| root.tree.nodes.get(id));
        Some((row.root, node))
    }

    fn root_presentation(&self, id: RootId) -> Option<(&WorkspaceRoot, &FileTreeState)> {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .and_then(|root| Some((root.root.as_ref()?, root.state.as_ref())))
    }

    #[cfg(test)]
    pub(crate) fn row_keys(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| {
                let path = self
                    .row_key_node(*row)
                    .map_or("", |node| node.path.as_str());
                format!("{}:{path}", row.root.as_uuid())
            })
            .collect()
    }

    #[cfg(test)]
    fn row_key_node(&self, row: TreeRow) -> Option<&Node> {
        let root = self.roots.iter().find(|root| root.id == row.root)?;
        row.node.and_then(|id| root.tree.nodes.get(id))
    }
}

fn build_rows(roots: &[RowSource], filters: filters::Filters, query: &str) -> Vec<TreeRow> {
    let multi_root = roots.len() > 1;
    let expand = filters.expand_matches(query);
    let mut rows = Vec::new();
    for source in roots {
        let id = source.id;
        if multi_root {
            rows.push(TreeRow {
                root: id,
                node: None,
            });
        }
        if !source.disclosure.open(None) && !expand {
            continue;
        }
        rows.extend(
            source
                .tree
                .rows(&source.disclosure, (filters, query))
                .map(|node| TreeRow {
                    root: id,
                    node: Some(node),
                }),
        );
    }
    rows
}

struct RowSource {
    id: RootId,
    tree: Arc<Tree>,
    disclosure: focus::Disclosure,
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
        self.refresh_tree_rows(None, cx);
    }

    fn refresh_tree_rows(&mut self, focus: Option<FileId>, cx: &Context<'_, Self>) {
        let query = self.tree_query.read(cx).value().to_string();
        let roots = self.files.row_sources();
        let filters = self.files.filters;
        self.files.search = Some(cx.spawn(async move |view, cx| {
            let (rows, index) = cx
                .background_spawn(async move {
                    let rows = build_rows(&roots, filters, &query);
                    let index = focus.and_then(|file| focus::row_index(&roots, &rows, &file));
                    (rows, index)
                })
                .await;
            if let Err(error) = view.update(cx, |view, cx| {
                view.files.rows = rows;
                if let Some(index) = index {
                    view.files
                        .scroll
                        .scroll_to_item(index, ScrollStrategy::Nearest);
                }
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

    fn toggle_root_tree(&mut self, (id, path): (RootId, Option<&str>), cx: &mut Context<'_, Self>) {
        let state = self.files.toggle_root(id, path);
        self.apply_root_visibility((id, state), cx);
    }

    fn apply_visibility(&mut self, state: FileTreeState, cx: &mut Context<'_, Self>) {
        self.files.install_visibility(state);
        self.symbols.clear();
        self.symbol_error = None;
        self.apply_root_display(cx);
        self.save_tree(cx);
    }

    fn apply_root_visibility(
        &mut self,
        (id, state): (RootId, FileTreeState),
        cx: &mut Context<'_, Self>,
    ) {
        self.files.install_root_visibility(id, state);
        self.symbols.clear();
        self.symbol_error = None;
        self.apply_root_display(cx);
        self.save_root_tree(id, cx);
    }

    fn fold_root_tree(
        &mut self,
        (id, path): (RootId, Option<RelativePath>),
        cx: &mut Context<'_, Self>,
    ) {
        let filtering = self
            .files
            .filters
            .expand_matches(&self.tree_query.read(cx).value());
        self.files.toggle_disclosure((id, path), filtering);
        self.files.filters.fold_matches = true;
        self.refresh_tree(cx);
        self.save_root_tree(id, cx);
    }

    fn save_tree(&mut self, cx: &mut Context<'_, Self>) {
        if let (Some(settings), Some(root)) = (&mut self.settings, self.files.roots.first()) {
            settings.set_file_tree_for(root.id, root.state.as_ref().clone());
            self.view_state_changed(cx);
        }
        cx.notify();
    }

    fn save_root_tree(&mut self, id: RootId, cx: &mut Context<'_, Self>) {
        if let (Some(settings), Some(state)) = (&mut self.settings, self.files.state_for(id)) {
            settings.set_file_tree_for(id, state.clone());
            self.view_state_changed(cx);
        }
        cx.notify();
    }
}

impl Node {
    fn matches_path(&self, pattern: &Regex, with_slash: &mut String) -> bool {
        let path = self.path.as_str();
        if pattern.is_match(path) {
            return true;
        }
        if !self.is_directory() {
            return false;
        }
        with_slash.clear();
        with_slash.push_str(path);
        with_slash.push('/');
        pattern.is_match(with_slash)
    }
}

impl Tree {
    fn rows(
        &self,
        disclosure: &focus::Disclosure,
        (filters, query): (filters::Filters, &str),
    ) -> impl Iterator<Item = usize> {
        let matches =
            (!query.trim().is_empty() || filters.only_code).then(|| self.matches(query, filters));
        let expand = filters.expand_matches(query);
        let mut index = 0;
        std::iter::from_fn(move || {
            while let Some(node) = self.nodes.get(index) {
                let include = matches.as_ref().map_or_else(
                    || filters.accepts(node),
                    |flags| flags.get(index).copied().unwrap_or_default(),
                );
                let current = index;
                index = if !include
                    || (!expand && node.is_directory() && !disclosure.open(Some(&node.path)))
                {
                    node.end(index)
                } else {
                    index.saturating_add(1)
                };
                if include {
                    return Some(current);
                }
            }
            None
        })
    }

    fn matches(&self, query: &str, filters: filters::Filters) -> Vec<bool> {
        let Ok(pattern) = filter_pattern(query) else {
            return Vec::new();
        };
        let mut included = vec![false; self.nodes.len()];
        let mut with_slash = String::new();
        let mut end = 0;
        let mut skip = 0;
        for (index, node) in self.nodes.iter().enumerate() {
            if index < skip {
                continue;
            }
            if !filters.accepts(node) {
                skip = node.end(index);
                continue;
            }
            if index >= end && !node.matches_path(&pattern, &mut with_slash) {
                continue;
            }
            end = end.max(node.end(index));
            if node.is_directory() && filters.only_code {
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
            ancestor = self.nodes.get(id).and_then(Node::parent);
        }
    }

    #[cfg(test)]
    pub(crate) fn fold(&self, state: &FileTreeState, path: Option<&str>) -> FileTreeState {
        let disclosure = focus::Disclosure::new(Arc::new(state.clone()), None);
        let folder = path.and_then(|path| RelativePath::new(path).ok());
        let open = !disclosure.open(folder.as_ref());
        self.set_open(state, (folder, open))
    }

    fn set_open(
        &self,
        state: &FileTreeState,
        (path, open): (Option<RelativePath>, bool),
    ) -> FileTreeState {
        let mut expanded = state.expanded().clone();
        let mut root = state.root_collapsed();
        if let Some(path) = path {
            if open {
                // Вручную раскрытая ветка должна остаться доступной после смены фокуса.
                root = false;
                let mut next = self.node_index(path.as_str());
                while let Some(node) = next.and_then(|id| self.nodes.get(id)) {
                    expanded.insert(node.path.clone());
                    next = node.parent();
                }
            } else {
                expanded.remove(&path);
            }
        } else {
            root = !open;
        }
        state.with_disclosure(expanded, root)
    }
}

impl RootFileTree {
    fn set_visible(&self, path: Option<&str>, show: bool) -> FileTreeState {
        let path = path.map(|path| {
            self.tree
                .node(path)
                .map_or_else(|| RelativePath::new(path), |node| Ok(node.path.clone()))
        });
        let mut state = self.state.as_ref().clone();
        if let Ok(path) = path.transpose() {
            state.set_visible(path, show);
        }
        state
    }
}

impl FileTree {
    fn set_visible(&self, path: Option<&str>, show: bool) -> FileTreeState {
        self.roots
            .first()
            .map_or_else(FileTreeState::default, |root| root.set_visible(path, show))
    }

    fn set_root_visible(&self, (id, path, show): (RootId, Option<&str>, bool)) -> FileTreeState {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .map_or_else(FileTreeState::default, |root| root.set_visible(path, show))
    }
}

#[cfg(test)]
impl Tree {
    pub(crate) fn labels(&self, state: &FileTreeState, query: &str) -> Vec<&str> {
        let disclosure = focus::Disclosure::new(Arc::new(state.clone()), None);
        self.rows(&disclosure, (filters::Filters::default(), query))
            .filter_map(|i| self.nodes.get(i))
            .map(Node::label)
            .collect()
    }

    pub(crate) fn excluded(&self, state: &FileTreeState) -> Vec<&str> {
        let visibility = canvas_visibility(state);
        let mut paths: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| !n.is_directory() && visibility.hides(n.path.as_str()))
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
