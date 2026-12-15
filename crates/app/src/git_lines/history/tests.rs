use std::{fs, path::Path, sync::Arc, time::Duration};

use codeview_persistence::AppDirectories;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};

use super::{Revision, compare, page};
use crate::tests::git_lines::git;

const SCAN_TIMEOUT: Duration = Duration::from_secs(10);

async fn snapshot(path: &Path) -> Arc<RevisionSnapshot> {
    let storage = tempfile::tempdir().unwrap();
    let storage = storage.path();
    let directories = AppDirectories::from_roots(&storage.join("support"), &storage.join("cache"));
    let coordinator = WorkspaceCoordinator::open(path, &directories)
        .await
        .unwrap();
    let live = tokio::time::timeout(SCAN_TIMEOUT, coordinator.wait_for_idle())
        .await
        .unwrap()
        .unwrap();
    coordinator.shutdown().await.unwrap();
    live
}

fn commit(root: &Path, subject: &str) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "--allow-empty", "-qm", subject]);
}

fn status(root: &Path) -> Vec<u8> {
    let output = super::super::git(root)
        .args(["status", "--porcelain=v2", "--branch", "-z"])
        .output()
        .unwrap();
    super::super::git_stdout(output).unwrap()
}

#[tokio::test]
async fn page_follows_selected_branch_and_skips_newer_commits() {
    // Arrange: текущая ветка опережает выбранную на один коммит.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    git(path, &["init", "-q", "-b", "main"]);
    commit(path, "начало");
    commit(path, "тема\tс табуляцией");
    git(path, &["branch", "feature/test"]);
    commit(path, "tip");
    let live = snapshot(path).await;

    // Act: пропускаем вершину выбранной ветки.
    let result = page(live.root(), Some("feature/test"), 1).unwrap();

    // Assert: в конце истории нет родительского коммита и следующей страницы.
    assert_eq!(result.branches, ["feature/test", "main"]);
    assert_eq!(result.commits.len(), 1);
    let first = result.commits.first().unwrap();
    assert_eq!(first.subject, "начало");
    assert_eq!(first.parent, None);
    assert!(!result.more);
}

#[tokio::test]
async fn historical_target_contains_only_regular_files_in_open_folder() {
    // Arrange: имя файла содержит разделители записей и полей.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    let folder = path.join("sub [x]");
    fs::create_dir(&folder).unwrap();
    git(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("outside.py"), "outside").unwrap();
    let odd = "-name\twith\nspaces.py";
    fs::write(folder.join(odd), "original").unwrap();
    fs::write(folder.join("data.bin"), b"a\0b").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../outside.py", folder.join("link")).unwrap();
    commit(path, "base");
    git(path, &["branch", "old"]);
    fs::rename(folder.join(odd), folder.join("new.py")).unwrap();
    commit(path, "rename");
    fs::write(folder.join("new.py"), "dirty").unwrap();
    let live = snapshot(&folder).await;
    let before = status(path);
    let sides = (
        &Revision::Branch("main".into()),
        &Revision::Branch("old".into()),
    );

    // Act: сравниваем ветки в обратном порядке.
    let result = compare(live.root(), sides, &live).unwrap();

    // Assert: снимок содержит и неизменённый файл, а переименование даёт два изменения.
    assert_eq!(status(path), before);
    let files = result.target.unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files.get(&odd.parse().unwrap()).unwrap(), b"original");
    assert_eq!(files.get(&"data.bin".parse().unwrap()).unwrap(), b"a\0b");
    let changes = result.changes.files;
    assert_eq!(changes.len(), 2);
    for (file, change) in changes {
        assert_eq!(file.root(), live.root().id());
        assert_eq!(
            change.base.as_deref(),
            (file.path().as_str() == "new.py").then_some("original")
        );
        assert_eq!(
            change.current.as_deref(),
            (file.path().as_str() == odd).then_some("original")
        );
    }
}

#[tokio::test]
async fn identical_binary_with_nul_is_not_a_text_change_in_either_direction() {
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    git(path, &["init", "-q"]);
    fs::write(path.join("data.bin"), b"A\0B").unwrap();
    commit(path, "binary");
    let live = snapshot(path).await;
    let root = live.root();
    let branch = page(root, None, 0).unwrap();
    let head = Revision::Commit(branch.commits.first().unwrap().oid.clone());
    for pair in [(&head, &Revision::Working), (&Revision::Working, &head)] {
        let comparison = compare(root, pair, &live).unwrap();
        assert!(comparison.changes.files.is_empty());
    }
}

#[tokio::test]
async fn working_target_uses_snapshot_not_index_or_disk() {
    // Arrange: коммит, индекс, снимок и файл на диске различаются.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let file = root.join("source.py");
    git(root, &["init", "-q"]);
    fs::write(&file, "base").unwrap();
    commit(root, "first");
    fs::write(&file, "staged").unwrap();
    git(root, &["add", "--all"]);
    fs::write(&file, "snapshot").unwrap();
    fs::write(root.join("data.bin"), b"\0").unwrap();
    let live = snapshot(root).await;
    fs::write(&file, "later").unwrap();
    let before = status(root);
    let head = page(live.root(), None, 0).unwrap().commits.remove(0);

    // Act: сравниваем коммит с сохранённым снимком.
    let sides = (&Revision::Commit(head.oid), &Revision::Working);
    let result = compare(live.root(), sides, &live).unwrap();

    // Assert: рабочая версия не требует подмены файлов.
    assert_eq!(status(root), before);
    assert!(result.target.is_none());
    let files = result.changes.files;
    assert_eq!(files.len(), 2);
    let binary = files.first_key_value().unwrap().1;
    assert!(binary.binary && binary.base.is_none() && binary.current.is_none());
    let text = files.last_key_value().unwrap().1;
    assert_eq!(text.base.as_deref(), Some("base"));
    assert_eq!(text.current.as_deref(), Some("snapshot"));
}
