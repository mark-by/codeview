use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap},
    num::NonZeroUsize,
    ops::Range,
};

use codeview_model::RelativePath;

#[derive(Debug, Default)]
pub(in crate::app) struct Tree {
    pub(super) nodes: Vec<Node>,
    folders: HashMap<PathKey, Folder>,
    root_files: Range<usize>,
    file_count: usize,
}

#[derive(Debug)]
struct Folder {
    index: usize,
    direct_files: Range<usize>,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct PathKey(RelativePath);

impl Borrow<str> for PathKey {
    fn borrow(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Debug)]
pub(super) struct Node {
    pub(super) path: RelativePath,
    parent: Option<NonZeroUsize>,
    pub(super) depth: usize,
    folder_end: Option<NonZeroUsize>,
    pub(super) files: usize,
}

impl Node {
    pub(super) fn label(&self) -> &str {
        self.path.as_str().rsplit('/').next().unwrap_or_default()
    }

    pub(super) const fn is_directory(&self) -> bool {
        self.folder_end.is_some()
    }

    pub(super) fn end(&self, index: usize) -> usize {
        self.folder_end
            .map_or_else(|| index.saturating_add(1), NonZeroUsize::get)
    }

    pub(super) fn parent(&self) -> Option<usize> {
        self.parent.map(|id| id.get().saturating_sub(1))
    }
}

#[derive(Default)]
struct Directory<'a> {
    folders: BTreeMap<&'a str, Self>,
    files: Vec<&'a RelativePath>,
}

impl<'a> Directory<'a> {
    fn from_paths(paths: &'a [RelativePath]) -> Self {
        let mut root = Self::default();
        for path in paths {
            let mut directory = &mut root;
            let name = path.as_str();
            for (end, _) in name.match_indices('/') {
                if let Some(prefix) = name.get(..end) {
                    directory = directory.folders.entry(prefix).or_default();
                }
            }
            directory.files.push(path);
        }
        root
    }

    fn prepare(&mut self) -> (usize, usize) {
        self.files.sort_unstable();
        self.files.dedup();
        let mut files = self.files.len();
        let mut folders = self.folders.len();
        for child in self.folders.values_mut() {
            let (child_files, child_folders) = child.prepare();
            files = files.saturating_add(child_files);
            folders = folders.saturating_add(child_folders);
        }
        (files, folders)
    }

    fn flatten(self, tree: &mut Tree, parent: Option<NonZeroUsize>) -> (Range<usize>, usize) {
        let depth = parent
            .and_then(|id| tree.nodes.get(id.get().saturating_sub(1)))
            .map_or(0, |node| node.depth.saturating_add(1));
        let mut files = self.files.len();
        for (name, children) in self.folders {
            let Ok(path) = RelativePath::new(name) else {
                continue;
            };
            let index = tree.nodes.len();
            tree.nodes.push(Node {
                path: path.clone(),
                parent,
                depth,
                folder_end: None,
                files: 0,
            });
            let child_parent = NonZeroUsize::new(tree.nodes.len());
            let (direct_files, children_files) = children.flatten(tree, child_parent);
            files = files.saturating_add(children_files);
            if let Some(node) = tree.nodes.get_mut(index) {
                node.folder_end = NonZeroUsize::new(direct_files.end);
                node.files = children_files;
            }
            tree.folders.insert(
                PathKey(path),
                Folder {
                    index,
                    direct_files,
                },
            );
        }
        let start = tree.nodes.len();
        for path in self.files {
            tree.nodes.push(Node {
                path: path.clone(),
                parent,
                depth,
                folder_end: None,
                files: 1,
            });
        }
        (start..tree.nodes.len(), files)
    }
}

impl Tree {
    pub(crate) fn new(paths: impl IntoIterator<Item = RelativePath>) -> Self {
        let paths: Vec<_> = paths.into_iter().collect();
        let mut root = Directory::from_paths(&paths);
        let (files, folders) = root.prepare();
        let mut tree = Self {
            nodes: Vec::with_capacity(files.saturating_add(folders)),
            folders: HashMap::with_capacity(folders),
            ..Self::default()
        };
        (tree.root_files, tree.file_count) = root.flatten(&mut tree, None);
        tree
    }

    pub(super) fn node_index(&self, path: &str) -> Option<usize> {
        // При совпадении путей файла и папки сохраняем приоритет файла.
        self.file_index(path)
            .or_else(|| self.folders.get(path).map(|folder| folder.index))
    }

    fn file_index(&self, path: &str) -> Option<usize> {
        let (range, offset, name) = match path.rsplit_once('/') {
            Some((parent, name)) => (
                &self.folders.get(parent)?.direct_files,
                parent.len().saturating_add(1),
                name,
            ),
            None => (&self.root_files, 0, path),
        };
        let files = self.nodes.get(range.clone())?;
        let local = files
            .binary_search_by_key(&Some(name), |node| node.path.as_str().get(offset..))
            .ok()?;
        Some(range.start.saturating_add(local))
    }

    pub(super) fn node(&self, path: &str) -> Option<&Node> {
        self.node_index(path).and_then(|id| self.nodes.get(id))
    }

    pub(super) const fn file_count(&self) -> usize {
        self.file_count
    }

    pub(super) fn contains_folder(&self, path: &RelativePath) -> bool {
        self.folders.contains_key(path.as_str())
    }

    pub(super) fn folders(&self) -> impl Iterator<Item = &RelativePath> {
        self.folders.keys().map(|key| &key.0)
    }
}
