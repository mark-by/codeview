use std::{collections::BTreeMap, fs, path::Path};

use crate::{SourceChangeKind, SourceError, SourceSnapshot, SourceTracker};
use codeview_model::{RelativePath, RootId};
use tempfile::TempDir;

mod defaults;
mod exclusions;

fn path(value: &str) -> RelativePath {
    RelativePath::new(value).expect("тестовый относительный путь должен быть валидным")
}

fn write(root: &Path, relative: &str, content: &[u8]) {
    let absolute = root.join(relative);
    if let Some(parent) = absolute.parent() {
        fs::create_dir_all(parent).expect("тестовый каталог должен создаваться");
    }
    fs::write(absolute, content).expect("тестовый файл должен записываться");
}

fn open(root: &Path) -> SourceTracker {
    SourceTracker::new(RootId::new(), root).expect("watcher должен запускаться до сканирования")
}

fn scan(tracker: &SourceTracker) {
    let generation = tracker.start_scan().expect("поколение должно создаваться");
    tracker
        .scan(&generation)
        .expect("сканирование тестового корня должно завершаться");
}

fn paths(snapshot: &SourceSnapshot) -> Vec<&str> {
    snapshot
        .files()
        .map(|file| file.metadata().id().path().as_str())
        .collect()
}

#[test]
fn exclusion_patterns_reject_empty_and_invalid_globs() {
    // Arrange: пустая строка и незакрытый класс не задают допустимые маски.
    for pattern in [" ", "/", "//", "[", "a\nb", "a\0b"] {
        // Act: проверяем весь набор до запуска обхода.
        let result = crate::validate_exclusion_patterns(&["src/**".into(), pattern.into()]);
        // Assert: корректная первая строка не скрывает ошибку.
        assert!(result.is_err(), "{pattern:?}");
    }
}

#[test]
fn fingerprint_uses_content_instead_of_file_identity() {
    // Given: одинаковое содержимое находится в разных файлах.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), "same-a.rs", b"same content");
    write(temp.path(), "nested/same-b.rs", b"same content");
    write(temp.path(), "different.rs", b"different content");
    let tracker = open(temp.path());

    // When: сканирование вычисляет ревизии документов.
    scan(&tracker);
    let snapshot = tracker.snapshot();

    // Then: fingerprint не зависит от identity пути, но различает содержимое.
    let first = snapshot
        .get(&path("same-a.rs"))
        .expect("первый файл найден");
    let second = snapshot
        .get(&path("nested/same-b.rs"))
        .expect("второй файл найден");
    let different = snapshot
        .get(&path("different.rs"))
        .expect("третий файл найден");
    assert_eq!(first.revision(), second.revision());
    assert_ne!(first.revision(), different.revision());
}

#[test]
fn scan_discovers_nested_files_and_applies_ignore_rules() {
    // Given: вложенные исходники и ignore-правила для файла и каталога.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), ".gitignore", b"src/ignored.rs\ntarget/\n");
    write(temp.path(), "Cargo.toml", b"[package]\n");
    write(temp.path(), "src/main.rs", b"fn main() {}\n");
    write(
        temp.path(),
        "src/domain/nested/helper.rs",
        b"pub fn helper() {}\n",
    );
    write(temp.path(), "src/ignored.rs", b"ignored\n");
    write(temp.path(), "target/generated.rs", b"generated\n");
    let tracker = open(temp.path());

    // When: выполняется readonly recursive scan.
    scan(&tracker);

    // Then: найдены все вложенные неигнорируемые файлы и только они.
    assert_eq!(
        paths(&tracker.snapshot()),
        [
            ".gitignore",
            "Cargo.toml",
            "src/domain/nested/helper.rs",
            "src/main.rs"
        ]
    );
}

#[test]
fn dirty_reconciliation_applies_added_updated_and_removed_files() {
    // Given: исходный snapshot и три накопленных изменения.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), ".gitignore", b"ignored.rs\n");
    write(temp.path(), "keep.rs", b"old");
    write(temp.path(), "remove.rs", b"remove");
    let tracker = open(temp.path());
    scan(&tracker);
    let old_revision = tracker
        .snapshot()
        .get(&path("keep.rs"))
        .expect("исходный файл найден")
        .revision();
    write(temp.path(), "keep.rs", b"new");
    write(temp.path(), "nested/added.rs", b"added");
    write(temp.path(), "ignored.rs", b"ignored");
    fs::remove_file(temp.path().join("remove.rs")).expect("файл должен удаляться");

    // When: watcher pipeline сверяет конкретные dirty paths.
    let changes = tracker
        .reconcile_paths(&[
            path("keep.rs"),
            path("nested"),
            path("ignored.rs"),
            path("remove.rs"),
        ])
        .expect("dirty paths должны сверяться");

    // Then: snapshot и delta отражают добавление, обновление и удаление.
    let snapshot = tracker.snapshot();
    assert_eq!(
        paths(&snapshot),
        [".gitignore", "keep.rs", "nested/added.rs"]
    );
    let kept = snapshot.get(&path("keep.rs")).expect("файл сохранён");
    assert_eq!(kept.content(), b"new");
    assert_ne!(kept.revision(), old_revision);
    let actual: BTreeMap<_, _> = changes
        .iter()
        .map(|change| (change.file().path().as_str(), change.kind()))
        .collect();
    let expected = BTreeMap::from([
        ("keep.rs", SourceChangeKind::Updated),
        ("nested/added.rs", SourceChangeKind::Added),
        ("remove.rs", SourceChangeKind::Removed),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn rescan_reports_updated_and_removed_files() {
    // Given: initial snapshot содержит два файла.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), "keep.rs", b"old");
    write(temp.path(), "remove.rs", b"remove");
    let tracker = open(temp.path());
    scan(&tracker);
    write(temp.path(), "keep.rs", b"new");
    fs::remove_file(temp.path().join("remove.rs")).expect("файл должен удаляться");

    // When: новое поколение выполняет полный rescan.
    let generation = tracker.start_scan().expect("поколение должно создаваться");
    let changes = tracker
        .scan(&generation)
        .expect("полный rescan должен завершаться");

    // Then: delta содержит обновление и удаление, а snapshot только актуальный файл.
    let actual: BTreeMap<_, _> = changes
        .iter()
        .map(|change| (change.file().path().as_str(), change.kind()))
        .collect();
    assert_eq!(
        actual,
        BTreeMap::from([
            ("keep.rs", SourceChangeKind::Updated),
            ("remove.rs", SourceChangeKind::Removed),
        ])
    );
    assert_eq!(paths(&tracker.snapshot()), ["keep.rs"]);
}

#[test]
fn scan_includes_hidden_text_and_applies_project_not_local_git_rules() {
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    let root = temp.path();
    write(root, ".git/info/exclude", b"local.md\n");
    write(root, ".git/objects/internal.txt", b"metadata");
    write(root, "sub/.git", b"gitdir: elsewhere\n");
    write(root, ".gitignore", b"!.git\n/.cache/\n");
    write(root, ".cache/deep/generated.rs", b"generated");
    write(root, "sub/.config/.gitignore", b"/private.md\n");
    write(root, "sub/.config/private.md", b"ignored");
    write(root, "sub/.config/.settings", b"setting=1");
    write(root, "local.md", b"local code");
    let tracker = open(root);

    scan(&tracker);

    assert_eq!(
        paths(&tracker.snapshot()),
        [
            ".gitignore",
            "local.md",
            "sub/.config/.gitignore",
            "sub/.config/.settings"
        ]
    );
}

#[test]
fn dirty_membership_keeps_hidden_text_and_drops_files_that_become_opaque() {
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    let root = temp.path();
    write(root, ".git/info/exclude", b"private.notes\n");
    write(root, ".gitignore", b"ignored/\n");
    let rewritten = ".options";
    write(root, rewritten, b"old text");
    let tracker = open(root);
    scan(&tracker);
    let initial = tracker.snapshot();
    write(root, rewritten, b"opaque\0data");
    write(root, ".nested/private.notes", b"new text");
    write(root, ".nested/deep/.profile", b"new profile");
    write(root, ".nested/deep/state", b"\xff");
    write(root, ".nested/ignored/deep/generated.txt", b"ignored");
    write(root, ".git/objects/metadata.txt", b"metadata");

    let changes = tracker
        .reconcile_paths(&[
            path(rewritten),
            path(".nested/private.notes"),
            path(".nested/deep"),
            path(".nested/ignored/deep/generated.txt"),
            path(".git/objects"),
        ])
        .expect("dirty paths должны сверяться");

    assert!(initial.get(&path(rewritten)).is_some());
    assert_eq!(
        paths(&tracker.snapshot()),
        [
            ".gitignore",
            ".nested/deep/.profile",
            ".nested/private.notes"
        ]
    );
    assert!(changes.iter().any(|change| {
        change.file().path().as_str() == rewritten && change.kind() == SourceChangeKind::Removed
    }));
}

#[test]
fn scan_keeps_visible_binary_asset_bytes_but_not_opaque_hidden_files() {
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    let root = temp.path();
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    write(root, "images/figure.png", png);
    write(root, ".local/opaque", b"some\0data");
    write(root, ".local/other", b"\xff");
    write(root, "opaque.txt", b"some\0data");
    let tracker = open(root);

    scan(&tracker);

    let snapshot = tracker.snapshot();
    assert_eq!(paths(&snapshot), ["images/figure.png"]);
    assert_eq!(
        snapshot
            .get(&path("images/figure.png"))
            .map(crate::SourceFile::content),
        Some(png.as_slice())
    );
}

#[test]
fn file_replacement_removes_stale_directory_descendants() {
    // Given: snapshot содержит файл внутри каталога `node`.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), "node/child.rs", b"child");
    write(
        temp.path(),
        "node.config",
        b"sibling sorted before node/child.rs",
    );
    let tracker = open(temp.path());
    scan(&tracker);
    fs::remove_dir_all(temp.path().join("node")).expect("каталог должен удаляться");
    write(temp.path(), "node", b"file replaces directory");

    // When: dirty path обозначает замену каталога regular file.
    tracker
        .reconcile_paths(&[path("node")])
        .expect("замена каталога должна сверяться");

    // Then: старый descendant исчезает, остаётся только новый файл.
    assert_eq!(paths(&tracker.snapshot()), ["node", "node.config"]);
}

#[cfg(unix)]
#[test]
fn dirty_reconciliation_does_not_follow_file_symlinks() {
    // Given: symlink указывает на regular file внутри корня.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), "target.rs", b"target");
    std::os::unix::fs::symlink("target.rs", temp.path().join("link.rs"))
        .expect("symlink должен создаваться");
    let tracker = open(temp.path());

    // When: incremental pipeline получает путь symlink.
    tracker
        .reconcile_paths(&[path("link.rs")])
        .expect("symlink должен обрабатываться без чтения target");

    // Then: symlink не становится source document.
    assert!(tracker.snapshot().is_empty());
}

#[test]
fn cancelled_scan_returns_typed_error_without_committing() {
    // Given: отменённое поколение сканирования.
    let temp = TempDir::new().expect("временный каталог должен создаваться");
    write(temp.path(), "main.rs", b"fn main() {}");
    let tracker = open(temp.path());
    let generation = tracker.start_scan().expect("поколение должно создаваться");
    generation.cancel();

    // When: сканирование замечает отмену до filesystem walk.
    let result = tracker.scan(&generation);

    // Then: возвращается typed cancellation, snapshot остаётся пустым.
    assert!(matches!(
        result,
        Err(SourceError::Cancelled { generation: 1 })
    ));
    assert!(tracker.snapshot().is_empty());
}

#[cfg(unix)]
#[test]
fn metadata_walk_does_not_open_ignored_leaves_and_can_cancel_between_batches() {
    use std::{os::unix::fs::PermissionsExt, sync::Arc};
    let temp = TempDir::new().unwrap();
    write(temp.path(), ".gitignore", b"archive/\n");
    for n in 0..520 {
        let name = format!("archive/deep/{n}.txt");
        write(temp.path(), &name, b"secret");
        fs::set_permissions(temp.path().join(name), fs::Permissions::from_mode(0o000)).unwrap();
    }
    let tracker = open(temp.path());
    let gen1 = tracker.start_scan().unwrap();
    tracker.scan(&gen1).unwrap();
    assert_eq!(tracker.snapshot().len(), 1);
    let empty = Arc::default();
    let cancelled = tracker.refresh_inventory(&empty, |count| {
        assert_eq!(count, 512);
        gen1.cancel();
    });
    assert!(matches!(cancelled, Err(SourceError::Cancelled { .. })));
    assert!(empty.is_empty());
    tracker.start_scan().unwrap();
    let result = tracker.refresh_inventory(&empty, |_| {}).unwrap();
    assert_eq!(result.len(), 521);
}
