use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_model::{FileId, RelativePath};

use super::{
    path::{FolderId, parent_paths},
    roots::RootNames,
};

#[derive(Debug)]
pub(super) enum Files {
    Owned(Box<[FileId]>),
    Shared(Arc<BTreeMap<FileId, u64>>),
}

impl Default for Files {
    fn default() -> Self {
        Self::Owned(Box::default())
    }
}

impl Files {
    fn ids(&self) -> impl Iterator<Item = &FileId> {
        let (owned, shared) = match self {
            Self::Owned(files) => (files.as_ref(), None),
            Self::Shared(files) => (&[][..], Some(files.keys())),
        };
        owned.iter().chain(shared.into_iter().flatten())
    }
}

#[derive(Debug, Default)]
pub(super) struct Inventory {
    files: Files,
    folders: Box<[FolderId]>,
    file_keys: Keys,
    folder_keys: Keys,
}

impl Inventory {
    pub(super) fn new(files: Files, roots: &RootNames) -> Self {
        let folders: Box<[_]> = inventory_folders(files.ids()).collect();
        let file_keys = Keys::new(files.ids().map(|id| roots.normalized(id.root(), id.path())));
        let folder_keys = Keys::new(
            folders
                .iter()
                .map(|id| roots.normalized(id.root(), id.path())),
        );
        Self {
            files,
            folders,
            file_keys,
            folder_keys,
        }
    }

    pub(super) fn files(&self) -> impl Iterator<Item = (&FileId, &str)> {
        self.file_keys.pairs(self.files.ids(), FileId::path)
    }

    pub(super) fn folders(&self) -> impl Iterator<Item = (&FolderId, &str)> {
        self.folder_keys.pairs(self.folders.iter(), FolderId::path)
    }
}

#[derive(Debug, Default)]
struct Keys {
    // Нулевая длина означает, что ключ совпадает с путём в идентификаторе.
    lengths: Box<[usize]>,
    keys: Box<str>,
}

impl Keys {
    fn new<'a>(paths: impl Iterator<Item = Cow<'a, str>>) -> Self {
        let mut keys = String::new();
        let lengths = paths
            .map(|path| match path {
                Cow::Borrowed(_) => 0,
                Cow::Owned(key) => {
                    keys.push_str(&key);
                    key.len()
                }
            })
            .collect();
        Self {
            lengths,
            keys: keys.into_boxed_str(),
        }
    }

    fn pairs<'a, Id: 'a>(
        &'a self,
        ids: impl Iterator<Item = &'a Id> + 'a,
        path: impl Fn(&Id) -> &RelativePath + 'a,
    ) -> impl Iterator<Item = (&'a Id, &'a str)> {
        ids.zip(&self.lengths)
            .scan(self.keys.as_ref(), move |keys, (id, len)| {
                if *len == 0 {
                    return Some((id, path(id).as_str()));
                }
                let (key, tail) = keys.split_at(*len);
                *keys = tail;
                Some((id, key))
            })
    }
}

// Оба потока отсортированы. При совпадении отдаём путь из индекса текста.
pub(super) fn merged<'a, Id: Ord + 'a, Entry: 'a>(
    indexed: &'a BTreeMap<Id, Entry>,
    normalized: impl Fn(&Entry) -> &str + 'a,
    inventory: impl Iterator<Item = (&'a Id, &'a str)> + 'a,
) -> impl Iterator<Item = (&'a Id, &'a str)> {
    let mut ids = indexed.keys().peekable();
    let extra = inventory.filter(move |(id, _)| {
        while let Some(previous) = ids.next_if(|next| next <= id) {
            if previous == *id {
                return false;
            }
        }
        true
    });
    indexed
        .iter()
        .map(move |(id, entry)| (id, normalized(entry)))
        .chain(extra)
}

fn inventory_folders<'a>(
    files: impl Iterator<Item = &'a FileId>,
) -> impl ExactSizeIterator<Item = FolderId> {
    let mut folders = BTreeSet::new();
    for file in files {
        for parent in parent_paths(file.path()) {
            if !folders.insert((file.root(), parent)) {
                // Предыдущий файл уже добавил этот каталог и всех его родителей.
                break;
            }
        }
    }
    folders
        .into_iter()
        .map(|(root, path)| FolderId::from_parent(root, path))
}
