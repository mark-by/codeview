use std::sync::Arc;

use super::*;

#[test]
fn single_star_matches_only_files_in_the_named_directory() {
    // Одинаковые имена находятся на разной глубине.
    let temp = TempDir::new().expect("временный каталог");
    let nested = "src/deep/item.go";
    for name in ["src/item.go", nested] {
        write(temp.path(), name, b"package example");
    }
    let mut tracker = open(temp.path());
    tracker.set_indexing(crate::IndexingRules::new(true, ["src/*.go".into()]).expect("маска"));

    scan(&tracker);

    assert_eq!(paths(&tracker.snapshot()), [nested]);
}

#[test]
fn directory_pattern_removes_file_replaced_by_excluded_directory() {
    // Arrange: маска каталога не исключает одноимённый файл.
    let temp = TempDir::new().expect("временный каталог");
    let name = "mock";
    write(temp.path(), name, b"text file");
    let mut tracker = open(temp.path());
    tracker.set_indexing(crate::IndexingRules::new(true, ["/mock/".into()]).expect("маска"));
    scan(&tracker);
    let previous = tracker
        .refresh_inventory(&Arc::default(), |_| {})
        .expect("исходный инвентарь");
    let id = codeview_model::FileId::new(tracker.root_id(), path(name));
    assert!(previous.contains_key(&id));
    assert_eq!(paths(&tracker.snapshot()), [name]);
    fs::remove_file(temp.path().join(name)).expect("замена файла");
    write(temp.path(), "mock/deep/item.go", b"package mock");

    // Act: сверяем путь, который теперь указывает на каталог.
    let changes = tracker.reconcile_paths(&[path(name)]).expect("сверка");
    let inventory = tracker
        .refresh_inventory(&previous, |_| {})
        .expect("новый инвентарь");

    // Assert: старый файл удалён из снимка, содержимое каталога не вошло в индекс.
    assert_eq!(tracker.snapshot().len(), 0);
    assert!(inventory.is_empty());
    let [removed] = changes.as_slice() else {
        panic!("ожидается только удаление файла: {changes:?}");
    };
    assert_eq!(removed.file(), &id);
    assert_eq!(removed.kind(), SourceChangeKind::Removed);
}
