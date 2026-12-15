use std::{borrow::Cow, collections::BTreeMap};

use anyhow::{Context, ensure};
use codeview_model::{FileId, RelativePath, RootId};
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::RevisionSnapshot;

use super::{Comparison, Revision, git, git_stdout, object_id, tip};
use crate::git_lines::{BlobReader, FileChange, folders};

pub(super) type Tree<'a> = BTreeMap<RelativePath, Content<'a>>;

#[derive(PartialEq, Eq)]
pub(super) enum Content<'a> {
    Source(&'a [u8]),
    Blob(String),
    Inventory(u64),
}

enum Loaded<'a> {
    Bytes(Cow<'a, [u8]>),
    Inventory(u64),
}

impl Loaded<'_> {
    fn change(base: Option<&Self>, current: Option<&Self>) -> Option<FileChange> {
        match (base, current) {
            (Some(Self::Inventory(size)), Some(Self::Bytes(bytes)))
            | (Some(Self::Bytes(bytes)), Some(Self::Inventory(size))) => {
                // Снимок хранит только размер. Изменение без смены размера не доказано.
                let same_size = u64::try_from(bytes.len()) == Ok(*size);
                let binary = bytes.contains(&0) || std::str::from_utf8(bytes).is_err();
                (!(same_size && binary)).then(FileChange::binary)
            }
            (Some(Self::Inventory(_)), _) | (_, Some(Self::Inventory(_))) => {
                Some(FileChange::binary())
            }
            (Some(Self::Bytes(old)), Some(Self::Bytes(new))) => {
                (old != new).then(|| FileChange::compare(Some(old), Some(new)))
            }
            (Some(Self::Bytes(old)), None) => Some(FileChange::compare(Some(old), None)),
            (None, Some(Self::Bytes(new))) => Some(FileChange::compare(None, Some(new))),
            (None, None) => None,
        }
    }
}

impl<'a> Content<'a> {
    fn load(self, reader: &mut BlobReader) -> anyhow::Result<Loaded<'a>> {
        match self {
            Self::Source(bytes) => Ok(Loaded::Bytes(Cow::Borrowed(bytes))),
            Self::Inventory(size) => Ok(Loaded::Inventory(size)),
            Self::Blob(oid) => {
                let mut bytes = Vec::new();
                reader.read_blob(&oid, &mut bytes)?;
                Ok(Loaded::Bytes(Cow::Owned(bytes)))
            }
        }
    }
}

pub(super) fn read<'a>(
    root: &WorkspaceRoot,
    revision: &Revision,
    live: &'a RevisionSnapshot,
) -> anyhow::Result<Tree<'a>> {
    match revision {
        Revision::Empty => Ok(Tree::new()),
        Revision::Working => Ok(working(root.id(), live)),
        Revision::Branch(name) => {
            let oid = tip(root, Some(name))?.context("Ветка не содержит коммитов")?;
            committed(root, &oid)
        }
        Revision::Commit(oid) => {
            let oid = object_id(oid)?;
            let kind = git_stdout(git(root.path()).args(["cat-file", "-t", oid]).output()?)?;
            ensure!(kind == b"commit\n", "Объект Git не является коммитом");
            committed(root, oid)
        }
    }
}

fn working(root: RootId, live: &RevisionSnapshot) -> Tree<'_> {
    let mut files = Tree::new();
    for file in live.source().files() {
        let id = file.metadata().id();
        if id.root() == root {
            files.insert(id.path().clone(), Content::Source(file.content()));
        }
    }
    for (id, &size) in live.inventory().iter() {
        if id.root() == root && !files.contains_key(id.path()) {
            files.insert(id.path().clone(), Content::Inventory(size));
        }
    }
    files
}

fn committed(root: &WorkspaceRoot, oid: &str) -> anyhow::Result<Tree<'static>> {
    let bytes = git_stdout(
        git(root.path())
            .args(["ls-tree", "-rz", oid, "--"])
            .output()?,
    )?;
    let mut files = Tree::new();
    for record in std::str::from_utf8(&bytes)?.split_terminator('\0') {
        let (header, name) = record
            .split_once('\t')
            .context("Git не вернул путь файла")?;
        let (mode, oid) = header
            .rsplit_once(' ')
            .context("Нет идентификатора объекта Git")?;
        let oid = object_id(oid)?;
        match mode {
            "100644 blob" | "100755 blob" => {}
            "120000 blob" | "160000 commit" => continue,
            _ => anyhow::bail!("Неизвестный режим объекта Git: {mode}"),
        }
        let path = RelativePath::new(name)?;
        ensure!(
            path.as_str() == name,
            "Неоднозначный путь объекта Git: {name}"
        );
        let previous = files.insert(path, Content::Blob(oid.to_owned()));
        ensure!(previous.is_none(), "Путь Git повторяется: {name}");
    }
    Ok(files)
}

pub(super) struct Diff<'a> {
    pub root: RootId,
    pub result: &'a mut Comparison,
}

impl Diff<'_> {
    pub(super) fn compare_files(
        &mut self,
        (mut base, target): (Tree<'_>, Tree<'_>),
        reader: &mut BlobReader,
    ) -> anyhow::Result<()> {
        for (path, current) in target {
            let previous = base.remove(&path);
            let same = previous.as_ref() == Some(&current);
            let bytes = current.load(reader)?;
            if !same {
                let old = previous.map(|file| file.load(reader)).transpose()?;
                self.record(&path, Loaded::change(old.as_ref(), Some(&bytes)));
            }
            if let (Some(files), Loaded::Bytes(Cow::Owned(blob))) = (&mut self.result.target, bytes)
            {
                files.insert(path, blob);
            }
        }
        for (path, deleted) in base {
            let old = deleted.load(reader)?;
            self.record(&path, Loaded::change(Some(&old), None));
        }
        Ok(())
    }

    fn record(&mut self, path: &RelativePath, change: Option<FileChange>) {
        if let Some(change) = change {
            folders::add(
                &mut self.result.changes.dirty_folders,
                self.root,
                path.as_str().as_bytes(),
            );
            let file = FileId::new(self.root, path.clone());
            self.result.changes.files.insert(file, change);
        }
    }
}
