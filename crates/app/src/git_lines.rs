use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    ops::Range,
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Output, Stdio},
    str::FromStr,
    sync::Arc,
};

use anyhow::{Context, ensure};
use codeview_canvas::LineChange;
use codeview_graph::FolderId;
use codeview_model::{FileId, RootId, RootRevision};
use codeview_workspace::RevisionSnapshot;
use similar::{Algorithm, DiffOp, capture_diff_slices};

type Changes = BTreeMap<FileId, FileChange>;

#[derive(Default, Debug)]
pub(super) struct WorkingChanges {
    pub(crate) repositories: BTreeMap<RootId, Repository>,
    pub(crate) files: Changes,
    pub(crate) dirty_folders: BTreeSet<FolderId>,
    pub(crate) errors: BTreeMap<RootId, String>,
    revisions: BTreeMap<RootId, (DiffRevision, DiffRevision)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DiffRevision {
    Empty,
    Working(RootRevision),
    Commit(GitOid),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitOid(Arc<str>);

impl GitOid {
    fn checked_text(oid: &str) -> anyhow::Result<&str> {
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Git вернул неверный идентификатор объекта"
        );
        Ok(oid)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for GitOid {
    type Err = anyhow::Error;

    fn from_str(oid: &str) -> anyhow::Result<Self> {
        let oid = Self::checked_text(oid)?;
        let canonical = if oid.bytes().any(|byte| byte.is_ascii_uppercase()) {
            Arc::from(oid.to_ascii_lowercase())
        } else {
            Arc::from(oid)
        };
        Ok(Self(canonical))
    }
}

impl WorkingChanges {
    pub(crate) fn source_revision(
        &self,
        root: RootId,
        side: codeview_canvas::CodeSide,
    ) -> Option<&DiffRevision> {
        let (base, target) = self.revisions.get(&root)?;
        match side {
            codeview_canvas::CodeSide::Base => Some(base),
            codeview_canvas::CodeSide::Current => Some(target),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Repository {
    pub(crate) branch: String,
    pub(crate) head: Option<GitOid>,
}

#[derive(Debug)]
pub(super) struct FileChange {
    pub(crate) base: Option<Arc<str>>,
    pub(crate) current: Option<Arc<str>>,
    pub(crate) hunks: Vec<Hunk>,
    pub(crate) added: usize,
    pub(crate) removed: usize,
    pub(crate) binary: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Hunk {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
}

mod folders;
pub(super) mod history;
mod status;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn collect(snapshot: &RevisionSnapshot) -> WorkingChanges {
    collect_against(snapshot, None)
}

pub(super) fn collect_against(
    snapshot: &RevisionSnapshot,
    branch: Option<&history::picker::Branch>,
) -> WorkingChanges {
    let mut changes = WorkingChanges::default();
    for root in snapshot.roots() {
        let base = branch.filter(|branch| branch.root == root.id());
        if let Err(error) = collect_worktree(snapshot, (root, base), &mut changes) {
            changes.errors.insert(root.id(), error.to_string());
        }
    }
    changes
}

fn collect_worktree(
    snapshot: &RevisionSnapshot,
    (folder, branch): (
        &codeview_persistence::WorkspaceRoot,
        Option<&history::picker::Branch>,
    ),
    changes: &mut WorkingChanges,
) -> anyhow::Result<()> {
    let root = folder.path();
    let Some(status) = status::read(folder)? else {
        return Ok(());
    };
    if branch.is_none()
        && let Some(revision) = snapshot.root_revision_for(folder.id())
    {
        let base = status
            .repository
            .head
            .clone()
            .map_or(DiffRevision::Empty, DiffRevision::Commit);
        changes
            .revisions
            .insert(folder.id(), (base, DiffRevision::Working(revision)));
    }
    changes.repositories.insert(folder.id(), status.repository);
    if let Some(branch) = branch {
        let base = branch.resolve(folder)?;
        let sides = (&base, &history::Revision::Working);
        let diff = history::compare(folder, sides, snapshot)?.changes;
        changes.revisions.extend(diff.revisions);
        changes.dirty_folders.extend(diff.dirty_folders);
        changes.files.extend(diff.files);
        return Ok(());
    }
    changes.dirty_folders.extend(status.folders);
    if !status.files.is_empty() {
        let files = with_blob_reader(root, |reader| {
            compare_snapshot(snapshot, status.files, reader)
        })?;
        changes.files.extend(files);
    }
    Ok(())
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .arg("--no-optional-locks")
        .env("LC_ALL", "C")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn git_stdout(output: Output) -> anyhow::Result<Vec<u8>> {
    ensure!(
        output.status.success(),
        "Git {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn with_blob_reader<T>(
    root: &Path,
    read: impl FnOnce(&mut BlobReader) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let mut child = git(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = match (child.stdin.take(), child.stdout.take()) {
        (Some(input), Some(output)) => read(&mut BlobReader {
            input,
            output: BufReader::new(output),
            header: String::new(),
        }),
        _ => Err(anyhow::anyhow!("Git batch process has no pipes")),
    };
    let status = child.wait()?;
    let value = result?;
    ensure!(status.success(), "Git batch process {status}");
    Ok(value)
}

struct BlobReader {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    header: String,
}

impl BlobReader {
    fn read_blob(&mut self, oid: &str, blob: &mut Vec<u8>) -> anyhow::Result<()> {
        writeln!(self.input, "{oid}")?;
        self.header.clear();
        self.output.read_line(&mut self.header)?;
        let mut fields = self.header.split_ascii_whitespace();
        ensure!(fields.next() == Some(oid), "Unexpected Git object response");
        ensure!(fields.next() == Some("blob"), "Git object is not a blob");
        let len = fields.next().context("Git blob has no size")?.parse()?;
        blob.try_reserve(len)?;
        blob.resize(len, 0);
        self.output.read_exact(blob)?;
        let mut terminator = [0];
        self.output.read_exact(&mut terminator)?;
        ensure!(
            &terminator == b"\n",
            "Git не вернул разделитель после содержимого файла"
        );
        Ok(())
    }
}

fn compare_snapshot(
    snapshot: &RevisionSnapshot,
    files: BTreeMap<FileId, status::Entry>,
    reader: &mut BlobReader,
) -> anyhow::Result<Changes> {
    let mut changes = Changes::new();
    let mut blob = Vec::new();
    for (file, entry) in files {
        let current = snapshot
            .source()
            .get_file(&file)
            .map(codeview_source::SourceFile::content);
        if current.is_none() && snapshot.inventory().contains_key(&file) {
            changes.insert(file, FileChange::binary());
            continue;
        }
        // Маска сканера тоже может исключить файл из снимка.
        if current.is_none() && !entry.deleted {
            continue;
        }
        let base = if let Some(oid) = entry.oid {
            reader.read_blob(&oid, &mut blob)?;
            Some(blob.as_slice())
        } else {
            None
        };
        if base != current {
            changes.insert(file, FileChange::compare(base, current));
        }
    }
    Ok(changes)
}

impl FileChange {
    pub(crate) fn decorate(
        &self,
        source: codeview_canvas::SourceExcerpt,
    ) -> codeview_canvas::SourceExcerpt {
        let hunks = self
            .hunks
            .iter()
            .map(|hunk| codeview_canvas::DiffHunk::from_ranges(hunk.old.clone(), hunk.new.clone()))
            .collect();
        source
            .with_line_change_runs(self.rows())
            .with_change_counts((self.added, self.removed), self.base.is_none())
            .with_diff(self.base.clone(), hunks)
    }

    const fn binary() -> Self {
        Self {
            base: None,
            current: None,
            hunks: Vec::new(),
            added: 0,
            removed: 0,
            binary: true,
        }
    }

    fn compare(base: Option<&[u8]>, current: Option<&[u8]>) -> Self {
        let (Ok(base), Ok(current)) = (
            base.map(std::str::from_utf8).transpose(),
            current.map(std::str::from_utf8).transpose(),
        ) else {
            return Self::binary();
        };
        if base.into_iter().chain(current).any(|s| s.contains('\0')) {
            return Self::binary();
        }
        let base = base.map(Arc::<str>::from);
        let current = current.map(Arc::<str>::from);
        let old = base
            .as_deref()
            .unwrap_or_default()
            .split_inclusive('\n')
            .collect::<Vec<_>>();
        let new = current
            .as_deref()
            .unwrap_or_default()
            .split_inclusive('\n')
            .collect::<Vec<_>>();
        let hunks: Vec<_> = capture_diff_slices(Algorithm::Myers, &old, &new)
            .into_iter()
            .filter(|op| !matches!(op, DiffOp::Equal { .. }))
            .map(|op| Hunk {
                old: op.old_range(),
                new: op.new_range(),
            })
            .collect();
        let added = hunks.iter().map(|h| h.new.len()).sum();
        let removed = hunks.iter().map(|h| h.old.len()).sum();
        Self {
            base,
            current,
            hunks,
            added,
            removed,
            binary: false,
        }
    }

    pub(crate) fn rows(&self) -> Vec<(Range<usize>, LineChange)> {
        let mut changes = Vec::new();
        for hunk in &self.hunks {
            let range = &hunk.new;
            let split = range.start.saturating_add(hunk.old.len()).min(range.end);
            if range.start < split {
                changes.push((range.start..split, LineChange::Modified));
            }
            if split < range.end {
                changes.push((split..range.end, LineChange::Added));
            }
        }
        changes
    }
}
