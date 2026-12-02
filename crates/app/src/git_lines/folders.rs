use std::{collections::BTreeSet, path::Path};

use anyhow::Context;
use codeview_graph::FolderId;
use codeview_model::RootId;

use super::{git, git_stdout};

pub(crate) fn collect(root: &Path, id: RootId) -> BTreeSet<FolderId> {
    match collect_worktree(root, id) {
        Ok(folders) => folders,
        Err(error) => {
            tracing::debug!(%error, "не удалось прочитать статус папок Git");
            BTreeSet::new()
        }
    }
}

fn collect_worktree(root: &Path, id: RootId) -> anyhow::Result<BTreeSet<FolderId>> {
    // Porcelain v1 всегда даёт пути от корня репозитория, даже с pathspec `.`.
    let prefix = git_stdout(git(root).args(["rev-parse", "--show-prefix"]).output()?)?;
    let prefix = prefix.strip_suffix(b"\n").context("неполный префикс Git")?;
    let status = git_stdout(
        git(root)
            .args([
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
                "--ignore-submodules=none",
                "--",
                ".",
            ])
            .output()?,
    )?;
    let mut dirty = BTreeSet::new();
    for record in status
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let path = record
            .get(3..)
            .and_then(|path| path.strip_prefix(prefix))
            .context("запись Git вне корня workspace или без пути")?;
        // Даже имя файла вне UTF-8 не должно скрывать изменение в его папке.
        for (end, _) in path.iter().enumerate().filter(|(_, byte)| **byte == b'/') {
            let Some(folder) = path
                .get(..end)
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
            else {
                continue;
            };
            if let Ok(folder) = folder.parse() {
                dirty.insert(FolderId::new(id, folder));
            }
        }
    }
    Ok(dirty)
}
