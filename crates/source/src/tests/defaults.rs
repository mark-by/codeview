use std::sync::Arc;

use super::*;

#[test]
fn default_scan_keeps_sources_and_records_artifacts_only_in_inventory() {
    // Arrange: похожие имена встречаются и в исходниках, и в результатах сборки.
    let temp = TempDir::new().expect("временный каталог");
    let sources = [
        "Cargo.lock",
        "app/package-lock.json",
        "app/package.json",
        "bin/start",
        "build/main.rs",
        "dist/index.ts",
        "generated/types.d.ts",
        "lib.dll/source.cs",
        "obj/model.cs",
        "src/target/debug.rs",
        "target/Cargo.toml",
        "target/examples/debug/main.rs",
        "tools/my-build-tool/release/main.rs",
        "vendor/module.go",
    ];
    let artifacts = [
        "app/node_modules/pkg/index.js",
        "app/.pytest_cache/v/cache/nodeids",
        "app/.venv/lib/site-packages/pkg/module.py",
        "app/.gradle/caches/state",
        "app/.yarn/cache/lib.zip",
        "app/.dart_tool/package_config.json",
        "app/.terraform/providers/plugin",
        "app/obj/project.assets.json",
        "app/obj/Debug/net8.0/App.AssemblyInfo.cs",
        "app/vendor/composer/autoload_classmap.php",
        "crate/target/aarch64-apple-darwin/release/deps/app.d",
        "crate/target/.rustc_info.json",
        "crate/target/debug/deps/app.d",
        "dist/main.min.js",
        "dist/main.js.map",
        "out/module.pyc",
        "out/tool.exe",
    ];
    for name in sources.into_iter().chain(artifacts) {
        write(temp.path(), name, b"text");
    }
    let tracker = open(temp.path());

    // Act: обходим проект без .gitignore.
    scan(&tracker);
    let inventory = tracker
        .refresh_inventory(&Arc::default(), |_| {})
        .expect("инвентарь");

    // Assert: в инвентаре остаются размеры всех файлов.
    assert_eq!(paths(&tracker.snapshot()), sources);
    for name in sources.into_iter().chain(artifacts) {
        let id = codeview_model::FileId::new(tracker.root_id(), path(name));
        assert_eq!(inventory.get(&id), Some(&4), "{name}");
    }
}

#[test]
fn default_reconciliation_keeps_artifacts_out_of_code_but_updates_sizes() {
    // Arrange: после обхода появились файл зависимости и каталог с кэшем.
    let temp = TempDir::new().expect("временный каталог");
    let tracker = open(temp.path());
    scan(&tracker);
    let initial = tracker
        .refresh_inventory(&Arc::default(), |_| {})
        .expect("пустой инвентарь");
    let dependency = "node_modules/pkg/app.js";
    write(temp.path(), dependency, b"dep");
    write(temp.path(), "app/__pycache__/state", b"cache");
    write(temp.path(), "app/main.py", b"pass");

    // Act: сверяем отдельный файл и каталог.
    let changes = tracker
        .reconcile_paths(&[path(dependency), path("app")])
        .expect("сверка");
    let inventory = tracker
        .refresh_inventory(&initial, |_| {})
        .expect("новый инвентарь");

    // Assert: только исходник меняет граф.
    assert_eq!(paths(&tracker.snapshot()), ["app/main.py"]);
    assert_eq!(changes.len(), 1);
    assert_eq!(inventory.len(), 3);
    let id = codeview_model::FileId::new(tracker.root_id(), path(dependency));
    assert_eq!(inventory.get(&id), Some(&3));
}

#[test]
fn default_reindex_drops_previously_included_dependencies_even_when_cached() {
    // Arrange: пользователь включил зависимости и сохранил явную маску.
    let temp = TempDir::new().expect("временный каталог");
    let dependency = "node_modules/pkg/lib.js";
    write(temp.path(), dependency, b"export {}");
    write(temp.path(), "skip.js", b"skip");
    let mut tracker = open(temp.path());
    tracker.set_indexing(crate::IndexingRules::new(false, ["skip.js".into()]).expect("маска"));
    scan(&tracker);
    let previous = tracker.snapshot();
    assert_eq!(paths(&previous), [dependency]);

    // Act: возвращаем фильтрацию без изменения файлов.
    tracker.set_skip_gitignore(true);
    let generation = tracker.start_scan().expect("поколение");
    let changes = tracker.reindex(&generation, &previous).expect("обход");

    // Assert: обход не возвращает зависимость из кэша.
    assert!(tracker.snapshot().is_empty());
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes.first().map(crate::SourceChange::kind),
        Some(SourceChangeKind::Removed)
    );
}

#[cfg(unix)]
#[test]
fn default_scan_and_file_events_do_not_open_compiled_objects() {
    use std::os::unix::fs::PermissionsExt;

    // Arrange: метаданные доступны, но попытка чтения приведёт к ошибке.
    let temp = TempDir::new().expect("временный каталог");
    let object = "output/app.o";
    write(temp.path(), object, b"object");
    fs::set_permissions(temp.path().join(object), fs::Permissions::from_mode(0o000))
        .expect("запрет чтения");
    let tracker = open(temp.path());

    // Act: проверяем оба пути загрузки.
    scan(&tracker);
    let changes = tracker.reconcile_paths(&[path(object)]).expect("сверка");

    // Assert: объектный файл не создаёт документ.
    assert_eq!(changes, []);
    assert!(tracker.snapshot().is_empty());
}
