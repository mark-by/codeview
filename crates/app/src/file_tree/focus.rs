use std::sync::Arc;

use codeview_model::{FileId, RelativePath, RootId};
use codeview_persistence::FileTreeState;
use gpui_kit::Context;

use super::{CodeView, FileTree, RootFileTree, RowSource, TreeRow, is_inside};

pub(super) struct Disclosure {
    state: Arc<FileTreeState>,
    reveal: Option<RelativePath>,
}

impl Disclosure {
    pub(super) const fn new(state: Arc<FileTreeState>, reveal: Option<RelativePath>) -> Self {
        Self { state, reveal }
    }

    fn on_path(&self, folder: Option<&RelativePath>) -> bool {
        self.reveal.as_ref().is_some_and(|target| {
            folder.is_none_or(|path| path != target && is_inside(target.as_str(), path.as_str()))
        })
    }

    pub(super) fn open(&self, folder: Option<&RelativePath>) -> bool {
        self.on_path(folder)
            || folder.map_or_else(
                || !self.state.root_collapsed(),
                |path| self.state.expanded().contains(path),
            )
    }
}

impl RootFileTree {
    fn disclosure(&self, reveal: Option<&(RootId, RelativePath)>) -> Disclosure {
        let reveal = reveal
            .filter(|(id, _)| *id == self.id)
            .map(|(_, path)| path.clone());
        Disclosure::new(Arc::clone(&self.state), reveal)
    }
}

impl FileTree {
    pub(super) fn row_sources(&self) -> Vec<RowSource> {
        self.roots
            .iter()
            .map(|root| RowSource {
                id: root.id,
                tree: Arc::clone(&root.tree),
                disclosure: root.disclosure(self.reveal.as_ref()),
            })
            .collect()
    }

    pub(super) fn open(&self, id: RootId, folder: Option<&RelativePath>) -> bool {
        self.roots
            .iter()
            .find(|root| root.id == id)
            .is_some_and(|root| root.disclosure(self.reveal.as_ref()).open(folder))
    }

    pub(super) fn toggle_disclosure(
        &mut self,
        (id, folder): (RootId, Option<RelativePath>),
        filtering: bool,
    ) {
        let Some(root) = self.roots.iter_mut().find(|root| root.id == id) else {
            return;
        };
        let disclosure = root.disclosure(self.reveal.as_ref());
        let open = !filtering && !disclosure.open(folder.as_ref());
        if disclosure.on_path(folder.as_ref()) {
            // После ручного сворачивания оставляем открытым путь только до этой папки.
            self.reveal = folder.clone().map(|path| (id, path));
        }
        root.state = Arc::new(root.tree.set_open(&disclosure.state, (folder, open)));
    }
}

pub(super) fn row_index(roots: &[RowSource], rows: &[TreeRow], file: &FileId) -> Option<usize> {
    let root = roots.iter().find(|root| root.id == file.root())?;
    let index = *root.tree.by_path.get(file.path().as_str())?;
    rows.iter()
        .position(|row| row.root == root.id && row.node == Some(index))
}

impl CodeView {
    pub(crate) fn sync_tree_focus(&mut self, cx: &mut Context<'_, Self>) {
        let selection = self.canvas.read(cx).state().selection();
        let file = {
            let mut files = selection.selected_files().chain(
                selection
                    .selected_symbols()
                    .map(codeview_model::SymbolId::file),
            );
            files
                .next()
                .filter(|first| files.all(|next| next == *first))
        };
        if self.files.focus.as_ref() == file {
            return;
        }
        self.files.focus = file.cloned();
        self.files.reveal = file.map(|file| (file.root(), file.path().clone()));
        self.refresh_tree_rows(self.files.focus.clone(), cx);
        cx.notify();
    }
}
