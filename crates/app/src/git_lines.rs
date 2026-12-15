use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, BufReader, Read, Write},
    ops::Range,
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Output, Stdio},
};

use anyhow::{Context, ensure};
use codeview_canvas::LineChange;
use codeview_model::FileId;
use codeview_workspace::RevisionSnapshot;
use similar::{Algorithm, DiffOp, capture_diff_slices};

type ChangedRows = Vec<(Range<usize>, LineChange)>;
type Changes = BTreeMap<FileId, ChangedRows>;

pub(super) mod folders;

pub(super) fn collect(snapshot: &RevisionSnapshot) -> Changes {
    if snapshot.source().is_empty() {
        return Changes::new();
    }
    let mut changes = Changes::new();
    for root in snapshot.roots() {
        match collect_worktree(snapshot, root) {
            Ok(rows) => changes.extend(rows),
            Err(error) => tracing::debug!(%error, "не удалось прочитать изменения Git"),
        }
    }
    changes
}

fn collect_worktree(
    snapshot: &RevisionSnapshot,
    folder: &codeview_persistence::WorkspaceRoot,
) -> anyhow::Result<Changes> {
    let root = folder.path();
    let worktree = git(root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()?;
    if !worktree.status.success() || worktree.stdout != b"true\n" {
        return Ok(Changes::new());
    }
    let tree = head_tree(root)?;
    let files = tree_entries(&tree)?;
    if files.is_empty() {
        return compare_snapshot(snapshot, folder.id(), |_, _| Ok(()));
    }
    with_blob_reader(root, |reader| {
        compare_snapshot(snapshot, folder.id(), |path, blob| {
            if let Some(oid) = files.get(path) {
                reader.read_blob(oid, blob)?;
            }
            Ok(())
        })
    })
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .arg("--no-optional-locks")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn head_tree(root: &Path) -> anyhow::Result<Vec<u8>> {
    // ls-tree применяет префикс текущего каталога и возвращает пути относительно него.
    let tree = git(root).args(["ls-tree", "-rz", "HEAD"]).output()?;
    if !tree.status.success() {
        let head = git(root)
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()?;
        if head.status.code() == Some(1) {
            return Ok(Vec::new());
        }
    }
    git_stdout(tree)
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

fn tree_entries(tree: &[u8]) -> anyhow::Result<HashMap<&[u8], &str>> {
    let mut files = HashMap::new();
    for record in tree
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("Git tree entry has no path separator")?;
        let (header, suffix) = record.split_at(separator);
        let path = suffix
            .strip_prefix(b"\t")
            .context("Git tree entry has no path")?;
        let header = std::str::from_utf8(header)?;
        let mut fields = header.split(' ');
        let mode = fields.next();
        let kind = fields.next();
        let oid = fields.next().context("Git tree entry has no object ID")?;
        if matches!(mode, Some("100644" | "100755")) && kind == Some("blob") {
            files.insert(path, oid);
        }
    }
    Ok(files)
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
        ensure!(terminator == [b'\n'], "Git blob has no terminator");
        Ok(())
    }
}

fn compare_snapshot(
    snapshot: &RevisionSnapshot,
    root: codeview_model::RootId,
    mut load: impl FnMut(&[u8], &mut Vec<u8>) -> anyhow::Result<()>,
) -> anyhow::Result<Changes> {
    let mut changes = Changes::new();
    let mut blob = Vec::new();
    for source in snapshot.source().files() {
        if source.metadata().id().root() != root {
            continue;
        }
        let Ok(current) = std::str::from_utf8(source.content()) else {
            continue;
        };
        let file = source.metadata().id();
        blob.clear();
        load(file.path().as_str().as_bytes(), &mut blob)?;
        if blob != current.as_bytes() {
            let rows = changed_rows(&blob, current);
            if !rows.is_empty() {
                changes.insert(file.clone(), rows);
            }
        }
    }
    Ok(changes)
}

fn changed_rows(base: &[u8], current: &str) -> ChangedRows {
    let base = base
        .split_inclusive(|byte| *byte == b'\n')
        .collect::<Vec<_>>();
    let current = current
        .split_inclusive('\n')
        .map(str::as_bytes)
        .collect::<Vec<_>>();
    let mut changes = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &base, &current) {
        let range = op.new_range();
        let replaced = match op {
            DiffOp::Replace { old_len, .. } => old_len,
            DiffOp::Insert { .. } => 0,
            DiffOp::Delete { .. } | DiffOp::Equal { .. } => continue,
        };
        let split = range.start + replaced.min(range.len());
        if range.start < split {
            changes.push((range.start..split, LineChange::Modified));
        }
        if split < range.end {
            changes.push((split..range.end, LineChange::Added));
        }
    }
    changes
}
