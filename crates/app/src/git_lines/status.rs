use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, ensure};
use codeview_graph::FolderId;
use codeview_model::{FileId, RootId};
use codeview_persistence::WorkspaceRoot;

use super::{Repository, git, git_stdout};

pub(super) struct Status {
    pub repository: Repository,
    pub folders: BTreeSet<FolderId>,
    pub files: BTreeMap<FileId, Entry>,
}

#[derive(Default)]
pub(super) struct Entry {
    pub oid: Option<String>,
    pub deleted: bool,
}

pub(super) fn read(folder: &WorkspaceRoot) -> anyhow::Result<Option<Status>> {
    let root = folder.path();
    let probe = git(root)
        .args(["rev-parse", "--is-inside-work-tree", "--show-prefix"])
        .output()?;
    if probe.stderr.starts_with(b"fatal: not a git repository (")
        || probe.stdout.starts_with(b"false\n")
    {
        return Ok(None);
    }
    let probe = git_stdout(probe)?;
    let prefix = probe
        .strip_prefix(b"true\n")
        .and_then(|bytes| bytes.strip_suffix(b"\n"))
        .context("Git не вернул префикс рабочего каталога")?;
    let output = git_stdout(
        git(root)
            .args([
                "status",
                "--porcelain=v2",
                "--branch",
                "--no-ahead-behind",
                "-z",
                "--untracked-files=all",
                "--no-renames",
                "--ignore-submodules=none",
                "--",
                ".",
            ])
            .output()?,
    )?;
    let (mut status, conflicts) = parse(&output, prefix, folder.id())?;
    status.resolve_conflicts(folder, &conflicts)?;
    Ok(Some(status))
}

impl Status {
    // Вторая стадия индекса не всегда совпадает с HEAD.
    fn resolve_conflicts(
        &mut self,
        folder: &WorkspaceRoot,
        conflicts: &[&str],
    ) -> anyhow::Result<()> {
        let Some(head) = &self.repository.head else {
            return Ok(());
        };
        for paths in conflicts.chunks(64) {
            let tree = git_stdout(
                git(folder.path())
                    .args(["--literal-pathspecs", "ls-tree", "-z", head, "--"])
                    .args(paths)
                    .output()?,
            )?;
            for record in tree.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
                let (header, path) = std::str::from_utf8(record)?
                    .split_once('\t')
                    .context("Git не вернул путь объекта HEAD")?;
                let file = FileId::new(folder.id(), path.parse()?);
                let entry = self
                    .files
                    .get_mut(&file)
                    .context("неизвестный путь конфликта Git")?;
                let oid = header
                    .strip_prefix("100644 blob ")
                    .or_else(|| header.strip_prefix("100755 blob "))
                    .context("конфликт Git затрагивает не обычный файл")?;
                entry.oid = Some(object_id(oid.as_bytes())?);
            }
        }
        Ok(())
    }
}

fn parse<'a>(
    output: &'a [u8],
    prefix: &[u8],
    id: RootId,
) -> anyhow::Result<(Status, Vec<&'a str>)> {
    let mut branch = None;
    let mut head = None;
    let mut folders = BTreeSet::new();
    let mut files = BTreeMap::<FileId, Entry>::new();
    let mut conflicts = Vec::new();
    for record in output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        if let Some(name) = record.strip_prefix(b"# branch.head ") {
            branch = Some(String::from_utf8_lossy(name).into_owned());
        } else if let Some(oid) = record.strip_prefix(b"# branch.oid ") {
            head = Some((oid != b"(initial)").then(|| object_id(oid)).transpose()?);
        } else if !record.starts_with(b"# ") {
            let (path, entry) = file_entry(record)?;
            let path = path
                .strip_prefix(prefix)
                .context("путь Git вне корня проекта")?;
            super::folders::add(&mut folders, id, path);
            let Ok(path) = std::str::from_utf8(path) else {
                continue;
            };
            let (Ok(relative), Some(entry)) = (path.parse(), entry) else {
                continue;
            };
            // После git rm --cached Git может вернуть два статуса одного пути.
            let file = FileId::new(id, relative);
            if record.starts_with(b"u ") {
                conflicts.push(path);
            }
            if record.starts_with(b"? ") {
                files.entry(file).or_default();
            } else {
                files.insert(file, entry);
            }
        }
    }
    let repository = Repository {
        branch: branch.context("Git не вернул имя ветки")?,
        head: head.context("Git не вернул состояние HEAD")?,
    };
    Ok((
        Status {
            repository,
            folders,
            files,
        },
        conflicts,
    ))
}

fn object_id(bytes: &[u8]) -> anyhow::Result<String> {
    ensure!(
        matches!(bytes.len(), 40 | 64) && bytes.iter().all(u8::is_ascii_hexdigit),
        "Git вернул неверный идентификатор объекта"
    );
    Ok(std::str::from_utf8(bytes)?.to_owned())
}

fn file_entry(record: &[u8]) -> anyhow::Result<(&[u8], Option<Entry>)> {
    if let Some(path) = record.strip_prefix(b"? ") {
        return Ok((path, Some(Entry::default())));
    }
    if let Some(fields) = record.strip_prefix(b"u ") {
        let mut fields = fields.splitn(10, |byte| *byte == b' ');
        let (Some(worktree), Some(path)) = (fields.nth(5), fields.nth(3)) else {
            anyhow::bail!("неполная запись конфликта Git");
        };
        return Ok((
            path,
            Some(Entry {
                oid: None,
                deleted: worktree == b"000000",
            }),
        ));
    }
    let fields = record
        .strip_prefix(b"1 ")
        .context("неизвестный статус Git")?;
    let mut fields = fields.splitn(8, |byte| *byte == b' ');
    let (Some(xy), Some(mode), Some(worktree), Some(oid), Some(path)) = (
        fields.next(),
        fields.nth(1),
        fields.nth(1),
        fields.next(),
        fields.nth(1),
    ) else {
        anyhow::bail!("неполная запись статуса Git");
    };
    let deleted = xy.contains(&b'D');
    if !matches!(mode, b"000000" | b"100644" | b"100755")
        || !matches!(worktree, b"000000" | b"100644" | b"100755")
    {
        return Ok((path, None));
    }
    let oid = (mode != b"000000").then(|| object_id(oid)).transpose()?;
    Ok((path, Some(Entry { oid, deleted })))
}
