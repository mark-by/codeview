use std::io::{BufRead as _, BufReader};
use std::process::Stdio;

use anyhow::{Context as _, ensure};
use codeview_model::RootId;
use codeview_persistence::WorkspaceRoot;

use super::{
    Commit, GitOid, PAGE_SIZE, Revision, git, git_stdout, log, log_command, parse_commit, tip,
};

pub(in crate::app) fn commits(
    root: &WorkspaceRoot,
    query: &str,
    skip: usize,
) -> anyhow::Result<Vec<Commit>> {
    let Some(head) = tip(root, None)? else {
        return Ok(Vec::new());
    };
    if query.is_empty() {
        return log(root, &head, skip);
    }
    let mut child = log_command(root)
        .arg("--format=%H%x09%P%x09%cI%x09%s%n%B")
        .args([head.as_str(), "--"])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = child
        .stdout
        .take()
        .context("Git не открыл поток истории")
        .and_then(|stream| {
            let mut matches = Vec::new();
            let mut skipped = 0_usize;
            for record in BufReader::new(stream).split(0) {
                let record = record?;
                let text = String::from_utf8_lossy(&record);
                let (header, message) = text.split_once('\n').context("Нет сообщения коммита")?;
                let (oid, _) = header
                    .split_once('\t')
                    .context("Нет идентификатора коммита")?;
                if !oid.starts_with(query) && !message.to_lowercase().contains(query) {
                    continue;
                }
                if skipped < skip {
                    skipped = skipped.saturating_add(1);
                    continue;
                }
                matches.push(parse_commit(header)?);
                if matches.len() > PAGE_SIZE {
                    break;
                }
            }
            Ok::<_, anyhow::Error>(matches)
        });
    let status = child.wait()?;
    let commits = result?;
    ensure!(
        status.success() || commits.len() > PAGE_SIZE,
        "Git log: {status}"
    );
    Ok(commits)
}

#[derive(Clone, Debug)]
pub(in crate::app) struct Branch {
    pub(crate) root: RootId,
    reference: String,
}

impl Branch {
    pub(crate) fn reference(&self) -> &str {
        &self.reference
    }

    pub(crate) fn name(&self) -> &str {
        self.reference
            .splitn(3, '/')
            .nth(2)
            .unwrap_or(&self.reference)
    }

    pub(crate) fn resolve(&self, root: &WorkspaceRoot) -> anyhow::Result<Revision> {
        let output = git(root.path())
            .args(["show-ref", "--verify", "--hash", &self.reference])
            .output()?;
        let bytes = git_stdout(output)?;
        let oid = GitOid::checked_text(std::str::from_utf8(&bytes)?.trim_end())?;
        Ok(Revision::Commit(oid.to_owned()))
    }
}

pub(in crate::app) fn branches(root: &WorkspaceRoot) -> anyhow::Result<Vec<Branch>> {
    let bytes = git_stdout(
        git(root.path())
            .args([
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)%09%(symref)",
                "refs/heads/",
                "refs/remotes/",
            ])
            .output()?,
    )?;
    let mut branches = Vec::new();
    for record in std::str::from_utf8(&bytes)?.lines() {
        let (reference, symbolic) = record.split_once('\t').context("Нет поля symref")?;
        if symbolic.is_empty() {
            branches.push(Branch {
                root: root.id(),
                reference: reference.to_owned(),
            });
        }
    }
    Ok(branches)
}
