use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use anyhow::{Context, ensure};
use codeview_model::{FileId, RelativePath, RootId};
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::RevisionSnapshot;

use super::{Comparison, GitOid, Revision, git, git_stdout, tip};
use crate::app::git_lines::{BlobReader, DiffRevision, FileChange, folders};

pub(super) type Tree<'a> = BTreeMap<RelativePath, Content<'a>>;

#[derive(PartialEq, Eq)]
pub(super) enum Content<'a> {
    Source(&'a [u8]),
    Blob(String),
    Inventory,
}

enum Loaded<'a> {
    Bytes(Cow<'a, [u8]>),
    Inventory,
}

impl Loaded<'_> {
    fn change(base: Option<&Self>, current: Option<&Self>) -> Option<FileChange> {
        match (base, current) {
            (Some(Self::Inventory), _) | (_, Some(Self::Inventory)) => Some(FileChange::binary()),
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
            Self::Inventory => Ok(Loaded::Inventory),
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
) -> anyhow::Result<(Tree<'a>, DiffRevision)> {
    match revision {
        Revision::Empty => Ok((Tree::new(), DiffRevision::Empty)),
        Revision::Working => {
            let revision = live
                .root_revision_for(root.id())
                .context("В снимке нет рабочего корня")?;
            Ok((working(root, live)?, DiffRevision::Working(revision)))
        }
        Revision::Branch(name) => {
            let oid = tip(root, Some(name))?.context("Ветка не содержит коммитов")?;
            Ok((committed(root, &oid)?, DiffRevision::Commit(oid)))
        }
        Revision::Commit(oid) => {
            let oid: GitOid = oid.parse()?;
            let kind = git_stdout(
                git(root.path())
                    .args(["cat-file", "-t", oid.as_str()])
                    .output()?,
            )?;
            ensure!(kind == b"commit\n", "Объект Git не является коммитом");
            Ok((committed(root, &oid)?, DiffRevision::Commit(oid)))
        }
    }
}

fn working<'a>(root: &WorkspaceRoot, live: &'a RevisionSnapshot) -> anyhow::Result<Tree<'a>> {
    let mut files = Tree::new();
    for file in live.source().files() {
        let id = file.metadata().id();
        if id.root() == root.id() {
            files.insert(id.path().clone(), Content::Source(file.content()));
        }
    }
    for id in live.inventory().keys() {
        if id.root() == root.id() && !files.contains_key(id.path()) {
            files.insert(id.path().clone(), Content::Inventory);
        }
    }
    complete_from_index(root, &mut files)?;
    Ok(files)
}

fn complete_from_index(root: &WorkspaceRoot, files: &mut Tree<'_>) -> anyhow::Result<()> {
    let changes = git_stdout(
        git(root.path())
            .args([
                "diff",
                "--relative",
                "--name-only",
                "--no-renames",
                "-z",
                "--",
                ".",
            ])
            .output()?,
    )?;
    let dirty: BTreeSet<_> = std::str::from_utf8(&changes)?
        .split_terminator('\0')
        .collect();
    let index = git_stdout(
        git(root.path())
            .args(["ls-files", "-stz", "--", "."])
            .output()?,
    )?;
    for record in std::str::from_utf8(&index)?.split_terminator('\0') {
        let Some((tag, name, oid)) = indexed_blob(record)? else {
            continue;
        };
        if dirty.contains(name) {
            continue;
        }
        let path = git_path(name)?;
        // Индекс дополняет снимок, но не заменяет текст и не восстанавливает удалённые файлы.
        match files.get(&path) {
            Some(Content::Source(_) | Content::Blob(_)) => continue,
            None if tag != "S" => continue,
            Some(Content::Inventory) | None => {}
        }
        files.insert(path, Content::Blob(oid.to_owned()));
    }
    Ok(())
}

fn indexed_blob(record: &str) -> anyhow::Result<Option<(&str, &str, &str)>> {
    let (header, name) = record
        .split_once('\t')
        .context("Git не вернул путь в индексе")?;
    let mut fields = header.split_ascii_whitespace();
    let [Some(tag), Some(mode), Some(oid), Some(stage), None] =
        std::array::from_fn(|_| fields.next())
    else {
        anyhow::bail!("Неверная запись индекса Git");
    };
    if stage != "0" || !matches!(mode, "100644" | "100755") {
        return Ok(None);
    }
    Ok(Some((tag, name, GitOid::checked_text(oid)?)))
}

fn git_path(name: &str) -> anyhow::Result<RelativePath> {
    let path = RelativePath::new(name)?;
    ensure!(
        path.as_str() == name,
        "Неоднозначный путь объекта Git: {name}"
    );
    Ok(path)
}

pub(super) fn committed(root: &WorkspaceRoot, oid: &GitOid) -> anyhow::Result<Tree<'static>> {
    let bytes = git_stdout(
        git(root.path())
            .args(["ls-tree", "-rz", oid.as_str(), "--"])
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
        let oid = GitOid::checked_text(oid)?;
        match mode {
            "100644 blob" | "100755 blob" => {}
            "120000 blob" | "160000 commit" => continue,
            _ => anyhow::bail!("Неизвестный режим объекта Git: {mode}"),
        }
        let path = git_path(name)?;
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
            if same && self.result.target.is_none() {
                continue;
            }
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
