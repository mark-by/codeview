use std::{fs, path::Path, time::Duration};

use codeview_canvas::LineChange::{Added, Modified};
use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use crate::app::{
    runtime::{PreparedSnapshot, prepare_snapshot},
    snapshot::prepare_live,
    workspace::prepare_snapshot_for_operation,
};

use crate::app::git_lines::Repository;

async fn workspace(root: &Path, storage: &Path) -> WorkspaceCoordinator {
    let directories = AppDirectories::from_roots(&storage.join("support"), &storage.join("cache"));
    WorkspaceCoordinator::open(root, &directories)
        .await
        .expect("open fixture workspace")
}

fn excerpt<'a>(prepared: &'a PreparedSnapshot, name: &str) -> &'a codeview_canvas::SourceExcerpt {
    prepared
        .sources
        .iter()
        .find_map(|(file, excerpt)| (file.path().as_str() == name).then_some(excerpt.as_ref()))
        .expect("fixture excerpt")
}

#[tokio::test]
async fn prepared_lines_compare_current_worktree_with_head_from_workspace_subfolder() {
    let repo = tempfile::tempdir().expect("create repository");
    let storage = tempfile::tempdir().expect("create storage");
    let root = repo.path().join("workspace folder");
    fs::create_dir(&root).expect("create subfolder");
    let file = root.join("with space.py");
    fs::write(&file, "# keep\n# old\n# middle\n# gone\n# end\n").expect("write baseline");
    fs::write(root.join("clean.py"), "# clean\n").expect("write clean file");
    fs::write(root.join("removed.py"), "# removed\n").expect("write deleted file baseline");
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "base"]);

    fs::write(&file, "# keep\n# staged\n# middle\n# gone\n# end\n").expect("write staged edit");
    Repository::run_fixture_command(&root, &["add", "--", "with space.py"]);
    fs::write(
        &file,
        "# keep\n# staged\n# extra\n# middle\n# end\n# append\n",
    )
    .expect("write unstaged edits and deletion");
    fs::write(root.join("new.py"), "# new\n\n").expect("write untracked file");
    fs::write(root.join("staged.py"), "# staged new\n").expect("write staged new file");
    Repository::run_fixture_command(&root, &["add", "--", "staged.py"]);
    fs::remove_file(root.join("removed.py")).expect("delete baseline file");

    let coordinator = workspace(&root, storage.path()).await;
    let snapshot = coordinator
        .wait_for_idle()
        .await
        .expect("finish initial scan");
    let prepared = prepare_snapshot(&snapshot).expect("prepare source excerpts");
    let edited = excerpt(&prepared, "with space.py");
    assert_eq!(
        (0..=6)
            .map(|row| edited.line_change(row))
            .collect::<Vec<_>>(),
        [
            None,
            Some(Modified),
            Some(Added),
            None,
            None,
            Some(Added),
            None
        ]
    );
    let untracked = excerpt(&prepared, "new.py");
    assert_eq!(untracked.line_change(0), Some(Added));
    assert_eq!(untracked.line_change(1), Some(Added));
    assert_eq!(untracked.line_change(2), None);
    assert_eq!(excerpt(&prepared, "staged.py").line_change(0), Some(Added));
    assert_eq!(excerpt(&prepared, "clean.py").line_change(0), None);
    assert!(
        !prepared
            .sources
            .keys()
            .any(|file| file.path().as_str() == "removed.py")
    );
    coordinator.shutdown().await.expect("shutdown coordinator");
}

#[tokio::test]
async fn source_without_a_baseline_is_added_only_inside_a_worktree() {
    for (has_git, expected) in [(false, None), (true, Some(Added))] {
        let root = tempfile::tempdir().expect("create workspace");
        let storage = tempfile::tempdir().expect("create storage");
        fs::create_dir(root.path().join("src")).expect("create source folder");
        fs::write(root.path().join("src/file.py"), "# first\n").expect("write source");
        if has_git {
            Repository::run_fixture_command(root.path(), &["init", "-q"]);
            Repository::run_fixture_command(root.path(), &["add", "--", "src/file.py"]);
        }
        let coordinator = workspace(root.path(), storage.path()).await;
        let snapshot = coordinator
            .wait_for_idle()
            .await
            .expect("finish initial scan");
        let prepared = prepare_snapshot(&snapshot).expect("prepare source excerpts");
        assert_eq!(excerpt(&prepared, "src/file.py").line_change(0), expected);
        assert_eq!(!prepared.dirty_folders.is_empty(), has_git);
        coordinator.shutdown().await.expect("shutdown coordinator");
    }
}

#[tokio::test]
async fn prepared_folders_include_git_changes_without_matching_current_rows() {
    let repo = tempfile::tempdir().expect("create repository");
    let storage = tempfile::tempdir().expect("create storage");
    let root = repo.path().join("workspace folder");
    for (name, contents) in [
        ("deleted/only.py", b"# will be deleted".as_slice()),
        ("binary/data.bin", b"\0\xff"),
        ("staged/file.py", b"# initially clean"),
        ("deep-clean/stays.py", b"# clean sibling"),
        ("../outside/stays.py", b"# outside workspace"),
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("fixture parent")).expect("create folder");
        fs::write(path, contents).expect("write baseline");
    }
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "base"]);

    fs::remove_file(root.join("deleted/only.py")).expect("delete the only file");
    fs::write(root.join("binary/data.bin"), b"\0\xfe").expect("change binary");
    fs::write(root.join("staged/file.py"), "# staged change").expect("change staged file");
    Repository::run_fixture_command(&root, &["add", "--", "staged/file.py"]);
    fs::write(root.join("staged/file.py"), "# initially clean").expect("working copy matches HEAD");
    fs::create_dir_all(root.join("new dir/child")).expect("create untracked directory");
    fs::write(root.join("new dir/child/file\nname.py"), "# untracked")
        .expect("write untracked file");
    fs::write(repo.path().join("outside/stays.py"), "# changed outside").expect("change outside");

    let coordinator = workspace(&root, storage.path()).await;
    let snapshot = coordinator
        .wait_for_idle()
        .await
        .expect("finish initial scan");
    let prepared = prepare_snapshot(&snapshot).expect("prepare folder status");
    let actual: Vec<_> = prepared
        .dirty_folders
        .iter()
        .map(|folder| folder.path().as_str())
        .collect();
    assert_eq!(
        actual,
        ["binary", "deleted", "new dir", "new dir/child", "staged"]
    );
    coordinator.shutdown().await.expect("shutdown coordinator");
}

#[tokio::test]
async fn package_lock_keeps_full_text_and_marks_changes_near_eof() {
    let repo = tempfile::tempdir().expect("create repository");
    let storage = tempfile::tempdir().expect("create storage");
    let path = repo.path().join("package-lock.json");
    let prefix = format!("{{\n{}\n", "\n".repeat(14_672));
    fs::write(&path, format!("{prefix}  \"name\": \"old\"\n}}\n")).unwrap();
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "base"]);

    let current = format!("{prefix}  \"name\": \"new\",\n  \"lockfileVersion\": 3\n}}\n");
    fs::write(&path, &current).unwrap();
    let coordinator = workspace(repo.path(), storage.path()).await;
    let snapshot = coordinator.wait_for_idle().await.unwrap();
    let prepared = prepare_snapshot(&snapshot).unwrap();
    let source = excerpt(&prepared, "package-lock.json");
    assert_eq!(source.lines().len(), 14_677);
    for (line, expected) in source.lines().iter().zip(current.lines()) {
        assert_eq!(
            line.spans()
                .iter()
                .map(codeview_canvas::SpanRef::text)
                .collect::<String>(),
            expected
        );
    }
    assert_eq!(source.line_change(14_674), Some(Modified));
    assert_eq!(source.line_change(14_675), Some(Added));
    assert_eq!(source.line_change(14_676), None);
    coordinator.shutdown().await.unwrap();
}

#[tokio::test]
async fn rescan_refreshes_line_status_after_commit_without_source_revision_change() {
    let repo = tempfile::tempdir().expect("create repository");
    let storage = tempfile::tempdir().expect("create storage");
    let root = repo.path().join("workspace");
    fs::create_dir_all(root.join("src")).expect("create workspace excluding Git metadata");
    let file = root.join("src/file.py");
    fs::write(&file, "# base\n").expect("write baseline");
    Repository::run_fixture_command(repo.path(), &["init", "-q"]);
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "base"]);
    fs::write(&file, "# changed\n").expect("write current source");
    Repository::run_fixture_command(repo.path(), &["add", "--all"]);

    let coordinator = workspace(&root, storage.path()).await;
    let before = coordinator
        .wait_for_idle()
        .await
        .expect("finish initial scan");
    let mut last_terminal = None;
    assert!(prepare_snapshot_for_operation(&mut last_terminal, &before));
    let mut cache = crate::app::runtime::SourceCache::new();
    let prepared = prepare_live(&before, None, Some(&mut cache)).expect("prepare initial excerpt");
    assert_eq!(
        excerpt(&prepared, "src/file.py").line_change(0),
        Some(Modified)
    );
    assert_eq!(prepared.dirty_folders.len(), 1);
    Repository::run_fixture_command(repo.path(), &["commit", "-qm", "changed"]);

    let mut snapshots = coordinator.subscribe();
    let operation = coordinator.rescan().await.expect("queue rescan");
    let after = tokio::time::timeout(
        Duration::from_secs(5),
        snapshots.wait_for(|snapshot| {
            snapshot.status().operation_id() == operation && snapshot.status().is_terminal()
        }),
    )
    .await
    .expect("rescan completes before timeout")
    .expect("receive terminal rescan snapshot")
    .clone();
    assert_eq!(after.root_revision(), before.root_revision());
    assert!(prepare_snapshot_for_operation(&mut last_terminal, &after));
    assert!(!prepare_snapshot_for_operation(&mut last_terminal, &after));
    let updated = prepare_live(&after, None, Some(&mut cache)).expect("prepare rescanned excerpt");
    let source = excerpt(&updated, "src/file.py");
    assert_eq!(source.line_change(0), None);
    assert!(updated.dirty_folders.is_empty());
    assert!(std::ptr::eq(
        excerpt(&prepared, "src/file.py").lines(),
        source.lines()
    ));
    coordinator.shutdown().await.expect("shutdown coordinator");
}
