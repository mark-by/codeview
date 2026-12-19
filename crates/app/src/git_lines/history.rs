use std::{collections::BTreeMap, fs, io::Write as _, path::Path};

use anyhow::{Context, ensure};
use codeview_model::RelativePath;
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::RevisionSnapshot;

use super::{WorkingChanges, git, git_stdout};

pub(in crate::app) const PAGE_SIZE: usize = 50;

pub(in crate::app) mod picker;
#[cfg(test)]
mod tests;
mod tree;

#[derive(Debug)]
pub(in crate::app) struct Page {
    pub commits: Vec<Commit>,
    pub branches: Vec<String>,
    pub more: bool,
}

#[derive(Clone, Debug)]
pub(in crate::app) struct Commit {
    pub oid: String,
    pub parent: Option<String>,
    pub subject: String,
    pub day: String,
    pub time: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) enum Revision {
    Working,
    Branch(String),
    Commit(String),
    Empty,
}

impl Revision {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Working => "Working tree".into(),
            Self::Branch(name) => name.clone(),
            Self::Commit(oid) => oid.chars().take(7).collect(),
            Self::Empty => "Empty tree".into(),
        }
    }
}

pub(in crate::app) struct Comparison {
    pub target: Option<BTreeMap<RelativePath, Vec<u8>>>,
    pub changes: WorkingChanges,
}

pub(in crate::app) fn page(
    root: &WorkspaceRoot,
    branch: Option<&str>,
    skip: usize,
) -> anyhow::Result<Page> {
    let refs = git_stdout(
        git(root.path())
            .args([
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname:strip=2)",
                "refs/heads/",
            ])
            .output()?,
    )?;
    let branches = std::str::from_utf8(&refs)?
        .lines()
        .map(str::to_owned)
        .collect();
    let mut commits = match tip(root, branch)? {
        Some(oid) => log(root, &oid, skip)?,
        None => Vec::new(),
    };
    let more = commits.len() > PAGE_SIZE;
    commits.truncate(PAGE_SIZE);
    Ok(Page {
        commits,
        branches,
        more,
    })
}

fn tip(root: &WorkspaceRoot, branch: Option<&str>) -> anyhow::Result<Option<String>> {
    let mut command = git(root.path());
    if let Some(name) = branch {
        command.args(["show-ref", "--verify", "--hash"]);
        command.arg(format!("refs/heads/{name}"));
    } else {
        command.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
    }
    let output = command.output()?;
    if branch.is_none() && output.status.code() == Some(1) {
        return Ok(None);
    }
    let bytes = git_stdout(output)?;
    let oid = std::str::from_utf8(&bytes)?.trim_end();
    Ok(Some(object_id(oid)?.to_owned()))
}

fn object_id(oid: &str) -> anyhow::Result<&str> {
    ensure!(
        matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
        "Git вернул неверный идентификатор объекта"
    );
    Ok(oid)
}

fn log_command(root: &WorkspaceRoot) -> std::process::Command {
    let mut command = git(root.path());
    command.args([
        "log",
        "-z",
        "--no-patch",
        "--no-show-signature",
        "--no-notes",
        "--no-decorate",
        "--no-color",
    ]);
    command
}

fn log(root: &WorkspaceRoot, oid: &str, skip: usize) -> anyhow::Result<Vec<Commit>> {
    let bytes = git_stdout(
        log_command(root)
            .arg("--format=%H%x09%P%x09%cI%x09%s")
            .arg(format!("--max-count={}", PAGE_SIZE + 1))
            .arg(format!("--skip={skip}"))
            .args([oid, "--"])
            .output()?,
    )?;
    String::from_utf8_lossy(&bytes)
        .split_terminator('\0')
        .map(parse_commit)
        .collect()
}

fn parse_commit(record: &str) -> anyhow::Result<Commit> {
    let mut fields = record.splitn(4, '\t');
    let oid = object_id(fields.next().context("Нет идентификатора коммита")?)?;
    let parents = fields.next().context("Нет поля родительских коммитов")?;
    let parent = parents
        .split_ascii_whitespace()
        .next()
        .map(object_id)
        .transpose()?;
    let timestamp = fields.next().context("Нет даты коммита")?;
    let (day, clock) = timestamp.split_once('T').context("Неверная дата коммита")?;
    let time = clock.get(..5).context("Неверное время коммита")?;
    let subject = fields.next().context("Нет поля темы коммита")?;
    Ok(Commit {
        oid: oid.to_owned(),
        parent: parent.map(str::to_owned),
        subject: subject.to_owned(),
        day: day.to_owned(),
        time: time.to_owned(),
    })
}

pub(in crate::app) fn compare(
    root: &WorkspaceRoot,
    sides: (&Revision, &Revision),
    live: &RevisionSnapshot,
) -> anyhow::Result<Comparison> {
    ensure!(
        live.roots().contains(root),
        "Снимок не содержит выбранный корень"
    );
    let (base, base_revision) = tree::read(root, sides.0, live)?;
    let (target, target_revision) = tree::read(root, sides.1, live)?;
    let mut result = Comparison {
        target: (sides.1 != &Revision::Working).then(BTreeMap::new),
        changes: WorkingChanges::default(),
    };
    result
        .changes
        .revisions
        .insert(root.id(), (base_revision, target_revision));
    let mut diff = tree::Diff {
        root: root.id(),
        result: &mut result,
    };
    super::with_blob_reader(root.path(), |reader| {
        diff.compare_files((base, target), reader)
    })?;
    Ok(result)
}

pub(in crate::app) fn materialize_commit(
    root: &WorkspaceRoot,
    oid: &str,
    destination: &Path,
) -> anyhow::Result<()> {
    let tree = tree::committed(root, object_id(oid)?)?;
    super::with_blob_reader(root.path(), |reader| {
        let mut bytes = Vec::new();
        for (path, content) in tree {
            let tree::Content::Blob(oid) = content else {
                anyhow::bail!("Дерево коммита содержит запись без Git blob");
            };
            let file = path.resolve(destination);
            let parent = file
                .parent()
                .context("У файла коммита нет родительской папки")?;
            fs::create_dir_all(parent)?;
            bytes.clear();
            reader.read_blob(&oid, &mut bytes)?;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&file)?
                .write_all(&bytes)?;
        }
        Ok(())
    })
}
