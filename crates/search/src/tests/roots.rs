use std::{collections::BTreeMap, path::Path};

use super::{Fixture, PathId, SearchError, SearchIndex, SearchOutcome, SourceSnapshot, write};
use crate::CodeQuery;

#[test]
fn single_root_keeps_relative_labels_and_search_keys() {
    // Arrange: приложение передаёт имя и для единственного корня.
    let path = "src/Main.rs";
    let project = Fixture::new(&[(path, "fn main() {}")]);
    let roots = [(project.root, Path::new("/Alpha"))];

    // Act: строим индекс без второго проекта.
    let index = SearchIndex::from_roots(&project.snapshot(), roots);

    // Assert: в подписи и ключе поиска нет дополнительного префикса.
    assert_eq!(index.display_path(&project.file(path)), path);
    assert_eq!(index.find_paths("Alpha/src"), SearchOutcome::NoMatches);
    assert_eq!(index.root_name(project.root), Some("Alpha"));
}

#[test]
fn qualified_paths_distinguish_code_and_inventory_with_the_same_path() {
    // Arrange: один путь есть в коде первого корня и в дереве второго.
    let path = "src/main.rs";
    let first = Fixture::new(&[(path, "alpha")]);
    let second = Fixture::new(&[]);
    let roots = [
        (first.root, Path::new("/Alpha")),
        (second.root, Path::new("/Beta")),
    ];
    let inventory = BTreeMap::from([(second.file(path), 10)]);

    // Act: создаём общий индекс с именами корней.
    let index = SearchIndex::from_roots(&first.snapshot(), roots).with_inventory(&inventory);

    // Assert: префикс ограничивает поиск файлов и родительских папок.
    assert_eq!(
        index.find_paths("alpha/src/main"),
        SearchOutcome::Matches(vec![PathId::File(first.file(path))])
    );
    assert_eq!(
        index.find_paths("beta/src"),
        SearchOutcome::Matches(vec![second.folder("src"), PathId::File(second.file(path))])
    );
}

#[test]
fn qualified_mask_selects_only_the_requested_code_root() {
    // Arrange: оба файла содержат искомый текст.
    let path = "src/main.rs";
    let first = Fixture::new(&[(path, "fn alpha() {}")]);
    let second = Fixture::new(&[]);
    let roots = [
        (first.root, Path::new("/Alpha")),
        (second.root, Path::new("/Beta")),
    ];
    let mut index = SearchIndex::from_roots(&first.snapshot(), roots);
    write(second.tracker.root_path(), path, "fn beta() {}");
    let changes = second.reconcile(&[path]);
    let combined =
        SourceSnapshot::combine([&first.snapshot(), &second.snapshot()]).expect("разные корни");
    index
        .apply_changes(&combined, &changes)
        .expect("добавление файла");
    let query = CodeQuery::compile("fn", (true, false), "Beta/src/*.rs").expect("маска");

    // Act: ограничиваем поиск вторым корнем.
    let results = index.search_code(&query, |_| true).expect("поиск завершён");

    // Assert: фрагмент и переход относятся к одному файлу.
    let hits: Vec<_> = results
        .hits()
        .iter()
        .map(|hit| (hit.location().file(), index.snippet(hit)))
        .collect();
    assert_eq!(hits, [(&second.file(path), Some("fn beta() {}"))]);
}

#[test]
fn identical_root_names_show_distinct_directories() {
    // Arrange: в двух каталогах проекта лежат одноимённые файлы.
    let path = "main.rs";
    let first = Fixture::new(&[(path, "alpha")]);
    let second = Fixture::new(&[(path, "beta")]);
    let combined =
        SourceSnapshot::combine([&first.snapshot(), &second.snapshot()]).expect("разные корни");
    let roots = [
        (first.root, Path::new("/a/app")),
        (second.root, Path::new("/b/app")),
    ];

    // Act: индексируем общий снимок.
    let index = SearchIndex::from_roots(&combined, roots);

    // Assert: подпись каждого результата указывает на его каталог.
    assert_eq!(index.display_path(&first.file(path)), "/a/app/main.rs");
    assert_eq!(index.display_path(&second.file(path)), "/b/app/main.rs");
}

#[test]
fn another_root_cannot_supply_a_missing_changed_file() {
    // Arrange: в снимке остался только одноимённый файл другого корня.
    let path = "src/main.rs";
    let first = Fixture::new(&[(path, "alpha")]);
    let second = Fixture::new(&[(path, "beta")]);
    let snapshot = first.snapshot();
    let mut index = SearchIndex::from_snapshot(&snapshot);
    write(second.tracker.root_path(), path, "updated");
    let changes = second.reconcile(&[path]);

    // Act: применяем изменение второго корня к неполному снимку.
    let result = index.apply_changes(&snapshot, &changes);

    // Assert: в снимке нет нужного FileId.
    assert_eq!(
        result,
        Err(SearchError::MissingChangedFile(second.file(path)))
    );
}
