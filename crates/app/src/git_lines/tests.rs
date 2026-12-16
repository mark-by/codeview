use std::{fs, path::Path, time::Duration};

use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use super::{Hunk, WorkingChanges, collect};
use crate::app::git_lines::Repository;

const SCAN_TIMEOUT: Duration = Duration::from_secs(10);

async fn changes_in(root: &Path) -> WorkingChanges {
    let storage = tempfile::tempdir().unwrap();
    let storage = storage.path();
    let directories = AppDirectories::from_roots(&storage.join("support"), &storage.join("cache"));
    let coordinator = WorkspaceCoordinator::open(root, &directories)
        .await
        .unwrap();
    let snapshot = tokio::time::timeout(SCAN_TIMEOUT, coordinator.wait_for_idle())
        .await
        .unwrap()
        .unwrap();
    let changes = collect(&snapshot);
    coordinator.shutdown().await.unwrap();
    changes
}

#[tokio::test]
async fn deletion_survives_empty_source_snapshot() {
    // Arrange: в открытой подпапке удалили единственный файл.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().join("shared folder");
    fs::create_dir(&root).unwrap();
    let file = root.join("gone.py");
    fs::write(&file, "first\nsecond").unwrap();
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "base"]);
    fs::remove_file(file).unwrap();

    // Act: сравниваем пустой снимок с HEAD.
    let changes = changes_in(&root).await;

    // Assert: удаление не требует строки в рабочей версии.
    assert_eq!(changes.files.len(), 1);
    let (file, change) = changes.files.first_key_value().unwrap();
    assert_eq!(file.path().as_str(), "gone.py");
    assert_eq!(change.base.as_deref(), Some("first\nsecond"));
    assert_eq!(change.current, None);
    assert_eq!((change.added, change.removed), (0, 2));
    assert_eq!(
        change.hunks,
        [Hunk {
            old: 0..2,
            new: 0..0
        }]
    );
    assert_eq!(change.rows(), []);
}

#[tokio::test]
async fn detached_head_compares_working_copy_not_index() {
    // Arrange: в индексе нет ни одной строки рабочей версии.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let path = root.join("file.py");
    fs::write(&path, "a\nb\nc\nd\n").unwrap();
    Repository::run_fixture_command(root, &["init", "-q"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    Repository::run_fixture_command(root, &["checkout", "--detach", "-q"]);
    fs::write(&path, "staged\n").unwrap();
    Repository::run_fixture_command(root, &["add", "--all"]);
    fs::write(&path, "a\nB\nextra\nc\n").unwrap();

    // Act: читаем изменения без активной ветки.
    let changes = changes_in(root).await;

    // Assert: равная строка разделяет замену и удаление.
    let (file, change) = changes.files.first_key_value().unwrap();
    let repository = changes.repositories.get(&file.root()).unwrap();
    assert_eq!(repository.branch, "(detached)");
    assert!(repository.head.is_some());
    assert_eq!(change.base.as_deref(), Some("a\nb\nc\nd\n"));
    assert_eq!(change.current.as_deref(), Some("a\nB\nextra\nc\n"));
    assert_eq!((change.added, change.removed), (2, 2));
    assert_eq!(
        change.hunks,
        [
            Hunk {
                old: 1..2,
                new: 1..3
            },
            Hunk {
                old: 3..4,
                new: 4..4
            }
        ]
    );
}

#[tokio::test]
async fn unborn_branch_keeps_untracked_binary_without_text() {
    // Arrange: файл с нулевым байтом формально содержит допустимый UTF-8.
    let repo = tempfile::tempdir().unwrap();
    Repository::run_fixture_command(repo.path(), &["init", "-q", "-b", "topic"]);
    fs::write(repo.path().join("data.bin"), b"a\0b").unwrap();

    // Act: читаем ветку до первого коммита.
    let changes = changes_in(repo.path()).await;

    // Assert: ветка известна, но сравнивать строки нельзя.
    let (file, change) = changes.files.first_key_value().unwrap();
    let repository = changes.repositories.get(&file.root()).unwrap();
    assert_eq!(repository.branch, "topic");
    assert_eq!(repository.head, None);
    assert!(change.binary);
    assert!(change.base.is_none() && change.current.is_none());
    assert_eq!(change.hunks, []);
}

#[tokio::test]
async fn conflict_compares_with_head_even_when_stage_two_differs() {
    // Arrange: вторая стадия индекса содержит предыдущий коммит, а не HEAD.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let file = root.join("file.py");
    Repository::run_fixture_command(root, &["init", "-q"]);
    for version in ["base", "ours", "head"] {
        fs::write(&file, version).unwrap();
        Repository::run_fixture_command(root, &["add", "--all"]);
        Repository::run_fixture_command(root, &["commit", "-qm", version]);
    }
    Repository::run_fixture_command(root, &["read-tree", "HEAD~1"]);
    Repository::run_fixture_command(root, &["read-tree", "-i", "-m", "HEAD~2", "HEAD~1", "HEAD"]);
    fs::write(file, "working").unwrap();

    // Act: сравниваем файл до разрешения конфликта.
    let changes = changes_in(root).await;

    // Assert: в левой колонке остаётся HEAD.
    let (_, change) = changes.files.first_key_value().unwrap();
    assert_eq!(change.base.as_deref(), Some("head"));
    assert_eq!(change.current.as_deref(), Some("working"));
}

#[tokio::test]
async fn folder_outside_git_has_no_repository_or_error() {
    // Arrange: локальная папка содержит исходник без истории Git.
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("local.py"), "local").unwrap();

    // Act: запрашиваем изменения так же, как для репозитория.
    let changes = changes_in(root.path()).await;

    // Assert: отсутствие репозитория не приводит к предупреждению.
    assert!(changes.repositories.is_empty());
    assert!(changes.errors.is_empty());
    assert!(changes.files.is_empty());
}

#[tokio::test]
async fn ignored_tracked_file_is_not_a_deletion() {
    // Arrange: файл есть в HEAD и на диске, но сканер исключает его по маске.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    Repository::run_fixture_command(root, &["init", "-q"]);
    fs::write(root.join(".gitignore"), "masked.py\n").unwrap();
    fs::write(root.join("masked.py"), "masked").unwrap();
    Repository::run_fixture_command(root, &["add", "--force", ".gitignore", "masked.py"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    fs::write(root.join("visible.py"), "new\n").unwrap();

    // Act: собираем изменения по статусу Git.
    let changes = changes_in(root).await;

    // Assert: есть только новый файл, а не удаление скрытого.
    assert_eq!(changes.files.len(), 1);
    let (file, change) = changes.files.first_key_value().unwrap();
    assert_eq!(file.path().as_str(), "visible.py");
    assert_eq!(change.base, None);
    assert_eq!(change.current.as_deref(), Some("new\n"));
    assert_eq!(
        change.hunks,
        [Hunk {
            old: 0..0,
            new: 0..1
        }]
    );
}

#[tokio::test]
async fn damaged_index_is_an_error_not_a_clean_worktree() {
    // Arrange: Git обнаружит репозиторий, но не сможет прочитать индекс.
    let repo = tempfile::tempdir().unwrap();
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    fs::write(repo.path().join(".git/index"), "corrupt").unwrap();

    // Act: читаем статус корня.
    let changes = changes_in(repo.path()).await;

    // Assert: ошибка доступна независимо от списка изменений.
    assert_eq!(changes.errors.len(), 1);
    assert!(changes.files.is_empty());
}
