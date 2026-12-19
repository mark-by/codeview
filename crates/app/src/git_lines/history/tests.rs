use std::{fs, path::Path, sync::Arc, time::Duration};

use codeview_canvas::CodeSide;
use codeview_persistence::AppDirectories;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};

use super::{Revision, compare, page};
use crate::app::git_lines::DiffRevision;
use crate::app::git_lines::Repository;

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
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "--allow-empty", "-qm", subject]);
}

fn status(root: &Path) -> Vec<u8> {
    let output = super::super::git(root)
        .args(["status", "--porcelain=v2", "--branch", "-z"])
        .output()
        .unwrap();
    super::super::git_stdout(output).unwrap()
}

#[tokio::test]
async fn materializes_the_same_base_after_the_branch_moves() {
    // Исходный файл удалён, а импорт изменён после создания базы.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("removed.py"), "from dependency import name\n").unwrap();
    fs::write(path.join("dependency.py"), "name = 'old'\n").unwrap();
    commit(path, "base");
    Repository::run_fixture_command(path, &["branch", "base"]);
    fs::remove_file(path.join("removed.py")).unwrap();
    fs::write(path.join("dependency.py"), "different_name = 'new'\n").unwrap();
    commit(path, "target");
    let live = snapshot(path).await;
    let root = live.root();
    let result = compare(
        root,
        (&Revision::Branch("base".into()), &Revision::Working),
        &live,
    )
    .unwrap();
    Repository::run_fixture_command(path, &["branch", "-f", "base", "HEAD"]);
    let before = status(path);
    let historical = tempfile::tempdir().unwrap();

    // Выгружаем зафиксированную базу, не читая текущую вершину ветки.
    let Some(DiffRevision::Commit(base)) =
        result.changes.source_revision(root.id(), CodeSide::Base)
    else {
        panic!("сравнение должно сохранить базовый коммит");
    };
    super::materialize_commit(root, base, historical.path()).unwrap();

    // Языковой сервер получит и удалённый файл, и прежний импорт.
    assert_eq!(
        fs::read_to_string(historical.path().join("removed.py")).unwrap(),
        "from dependency import name\n"
    );
    assert_eq!(
        fs::read_to_string(historical.path().join("dependency.py")).unwrap(),
        "name = 'old'\n"
    );
    assert_eq!(status(path), before);
}

#[tokio::test]
async fn comparison_preserves_working_left_and_committed_right() {
    // Рабочий исходник расходится с вершиной правой ветки.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("source.py"), "name = 'commit'").unwrap();
    commit(path, "target");
    fs::write(path.join("source.py"), "name = 'working'").unwrap();
    let live = snapshot(path).await;
    let root = live.root();
    let expected_commit = page(root, None, 0).unwrap().commits.remove(0).oid;

    // Сравниваем Working слева и ветку справа.
    let result = compare(
        root,
        (&Revision::Working, &Revision::Branch("main".into())),
        &live,
    )
    .unwrap();

    // LSP должен получить координаты рабочего снимка слева и точный коммит справа.
    assert_eq!(
        result.changes.source_revision(root.id(), CodeSide::Base),
        Some(&DiffRevision::Working(live.root_revision()))
    );
    assert_eq!(
        result.changes.source_revision(root.id(), CodeSide::Current),
        Some(&DiffRevision::Commit(expected_commit.parse().unwrap()))
    );
}

#[tokio::test]
async fn historical_diff_keeps_one_identity_for_both_oid_spellings() {
    // Arrange: ветка и явный OID с прописными буквами указывают на один коммит.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    commit(path, "base");
    let live = snapshot(path).await;
    let root = live.root();
    let oid = page(root, None, 0).unwrap().commits.remove(0).oid;
    let explicit = Revision::Commit(oid.to_ascii_uppercase());
    let branch = Revision::Branch("main".into());

    // Act: сравниваем две записи одного коммита.
    let result = compare(root, (&explicit, &branch), &live).unwrap();

    // Assert: обе стороны хранят один идентификатор исторического проекта.
    let base = result.changes.source_revision(root.id(), CodeSide::Base);
    assert!(matches!(base, Some(DiffRevision::Commit(_))));
    assert_eq!(
        base,
        result.changes.source_revision(root.id(), CodeSide::Current)
    );
}

#[tokio::test]
async fn commit_search_finds_hash_and_message_body_beyond_first_page() {
    // Arrange: искомый коммит находится за пределами начальной страницы.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    commit(path, "first\n\nDetails about thermal model");
    let live = snapshot(path).await;
    let root = live.root();
    let first = page(root, None, 0).unwrap().commits.remove(0);
    for _ in 0..super::PAGE_SIZE {
        commit(path, "next");
    }

    // Act: ищем по началу хеша и по тексту сообщения.
    for query in [&first.oid[..12], "thermal model"] {
        let found = super::picker::commits(root, query, 0).unwrap();

        // Assert: в обоих случаях список содержит только первый коммит.
        assert_eq!(found.len(), 1);
        let matched = found.first().unwrap();
        assert_eq!(matched.oid, first.oid);
        assert_eq!(matched.subject, "first");
    }
}

#[tokio::test]
async fn page_follows_selected_branch_and_skips_newer_commits() {
    // Arrange: текущая ветка опережает выбранную на один коммит.
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    commit(path, "начало");
    commit(path, "тема\tс табуляцией");
    Repository::run_fixture_command(path, &["branch", "feature/test"]);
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
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("outside.py"), "outside").unwrap();
    let odd = "-name\twith\nspaces.py";
    fs::write(folder.join(odd), "original").unwrap();
    fs::write(folder.join("data.bin"), b"a\0b").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../outside.py", folder.join("link")).unwrap();
    commit(path, "base");
    Repository::run_fixture_command(path, &["branch", "old"]);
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
    Repository::run_fixture_command(path, &["init", "-q"]);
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
async fn sparse_comparison_keeps_skipped_files_unchanged() {
    let repo = comparison_repo();
    let path = repo.path();
    Repository::run_fixture_command(path, &["sparse-checkout", "init", "--no-cone"]);
    Repository::run_fixture_command(
        path,
        &["sparse-checkout", "set", "--no-cone", "/crates/model/"],
    );
    assert!(!path.join("docs/readme.md").exists());
    check_working_changes(path).await;
}

#[tokio::test]
async fn full_comparison_keeps_ignored_tracked_files_unchanged() {
    let repo = comparison_repo();
    check_working_changes(repo.path()).await;
}

fn comparison_repo() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q", "-b", "main"]);
    fs::create_dir_all(path.join("crates/model")).unwrap();
    fs::create_dir(path.join("docs")).unwrap();
    fs::write(path.join("docs/readme.md"), "tracked").unwrap();
    fs::write(path.join("crates/model/lib.rs"), "old").unwrap();
    commit(path, "base");
    fs::write(path.join(".gitignore"), "/docs/\n").unwrap();
    commit(path, "ignore docs");
    repo
}

async fn check_working_changes(path: &Path) {
    // Arrange: Git видит только правку и новый файл.
    fs::write(path.join("crates/model/lib.rs"), "new").unwrap();
    fs::write(path.join("crates/model/new.rs"), "extra").unwrap();
    let live = snapshot(path).await;
    let output = super::super::git(path)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert_eq!(
        super::super::git_stdout(output).unwrap(),
        b" M crates/model/lib.rs\n?? crates/model/new.rs\n"
    );

    // Act: меняем стороны сравнения, не меняя снимок.
    let main = Revision::Branch("main".into());
    let working = Revision::Working;
    for sides in [(&working, &main), (&main, &working)] {
        let changes = compare(live.root(), sides, &live).unwrap().changes.files;

        // Assert: направление меняет содержимое сторон, но не список файлов.
        let actual: Vec<_> = changes
            .iter()
            .map(|(id, change)| {
                let pair = (change.base.as_deref(), change.current.as_deref());
                let pair = if sides.0 == &working {
                    (pair.1, pair.0)
                } else {
                    pair
                };
                (id.path().as_str(), pair)
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("crates/model/lib.rs", (Some("old"), Some("new"))),
                ("crates/model/new.rs", (None, Some("extra"))),
            ]
        );
    }
}

#[tokio::test]
async fn working_comparison_keeps_same_size_edits_to_ignored_tracked_files() {
    let repo = comparison_repo();
    let path = repo.path();
    fs::write(path.join("docs/readme.md"), "changed").unwrap();
    let live = snapshot(path).await;
    let sides = (&Revision::Branch("main".into()), &Revision::Working);
    let changes = compare(live.root(), sides, &live).unwrap().changes.files;
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes.first_key_value().unwrap().0.path().as_str(),
        "docs/readme.md"
    );
}

#[tokio::test]
async fn working_comparison_preserves_real_deletions() {
    let repo = comparison_repo();
    let path = repo.path();
    fs::remove_file(path.join("crates/model/lib.rs")).unwrap();
    let live = snapshot(path).await;
    let sides = (&Revision::Branch("main".into()), &Revision::Working);
    let changes = compare(live.root(), sides, &live).unwrap().changes.files;
    let (id, change) = changes.first_key_value().unwrap();
    assert_eq!(id.path().as_str(), "crates/model/lib.rs");
    assert_eq!(change.base.as_deref(), Some("old"));
    assert_eq!(change.current, None);
    assert_eq!(changes.len(), 1);
}

#[tokio::test]
async fn working_target_uses_snapshot_not_index_or_disk() {
    // Arrange: коммит, индекс, снимок и файл на диске различаются.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let file = root.join("source.py");
    Repository::run_fixture_command(root, &["init", "-q"]);
    fs::write(&file, "base").unwrap();
    commit(root, "first");
    fs::write(&file, "staged").unwrap();
    Repository::run_fixture_command(root, &["add", "--all"]);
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
