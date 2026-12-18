use super::*;
use crate::RecentWorkspace;
use std::fs;

mod indexing;
mod notes;
mod project_trees;
mod saved_views;

fn project(fixture: &Fixture, name: &str) -> WorkspaceRoot {
    let path = fixture.temporary.path().join(name);
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(path.join("src/lib.rs"), name).unwrap();
    WorkspaceRoot::new(RootId::new(), path.canonicalize().unwrap()).unwrap()
}

#[test]
fn removing_middle_root_keeps_last_project_and_its_preferences() {
    let fixture = Fixture::new();
    let first = project(&fixture, "first");
    let middle = project(&fixture, "middle");
    let last = project(&fixture, "last");
    let mut settings = WorkspaceSettings::new(first.clone());
    settings.add_root(middle.clone()).unwrap();
    settings.add_root(last.clone()).unwrap();
    settings
        .options_for_mut(last.id())
        .unwrap()
        .set_show_code(false);

    assert!(settings.remove_root(middle.id()));
    assert!(!settings.remove_root(middle.id()));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    let restored = store.load().unwrap().unwrap();
    assert!(!restored.options_for(last.id()).unwrap().show_code());
    assert_eq!(restored.roots(), &[first, last]);
    assert!(restored.options_for(middle.id()).is_none());
}

#[test]
fn promoted_root_keeps_graph_expansion_after_restart_and_file_export() {
    // У второго проекта раскрыта только src, у первого — другая папка.
    let fixture = Fixture::new();
    let first = project(&fixture, "first");
    let mut settings = WorkspaceSettings::new(first.clone());
    let second = project(&fixture, "second");
    settings.add_root(second.clone()).unwrap();
    let docs = RelativePath::new("docs").unwrap();
    let src = RelativePath::new("src").unwrap();
    settings.replace_expansions([(first.id(), &docs), (second.id(), &src)].into_iter());
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&settings)
        .unwrap();

    // После перезапуска переносим настройки через файл и отключаем первый проект.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let path = fixture.temporary.path().join("local.codeview");
    store.load().unwrap().unwrap().save_file(&path).unwrap();
    let mut loaded = WorkspaceSettings::load_file(&path).unwrap();
    assert!(loaded.remove_root(first.id()));

    // Основной проект получает своё раскрытие без путей отключённого проекта.
    assert!(loaded.expansion().paths().eq([&src]));
}

#[test]
fn removing_primary_after_restart_preserves_second_tree_and_switches() {
    // У обоих проектов есть src/lib.rs. Скрываем только второй файл.
    let fixture = Fixture::new();
    let first = project(&fixture, "z");
    let second = project(&fixture, "a");
    let mut settings = WorkspaceSettings::new(first.clone());
    settings.add_root(second.clone()).unwrap();
    let hidden = BTreeSet::from([RelativePath::new("src/lib.rs").unwrap()]);
    let tree = FileTreeState::new(hidden, BTreeSet::new(), (false, true));
    assert!(settings.set_file_tree_for(second.id(), tree.clone()));
    let flags = settings.options_for_mut(second.id()).unwrap();
    flags.set_show_code(false);
    flags.set_sync_changes(false);
    let flags = flags.clone();
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&settings)
        .unwrap();

    // Восстанавливаем порядок и отключаем первый проект.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let mut loaded = store.load().unwrap().unwrap();
    assert_eq!(loaded.roots(), &[first.clone(), second.clone()]);
    assert_eq!(loaded.file_tree(), &FileTreeState::default());
    assert!(loaded.remove_root(first.id()));

    // Второй проект стал основным без потери настроек.
    assert_eq!(loaded.root(), &second);
    assert_eq!(loaded.file_tree(), &tree);
    assert_eq!(loaded.options_for(second.id()), Some(&flags));
    assert!(flags.show_dependencies() && flags.symbol_outline());
    assert!(loaded.file_tree_for(first.id()).is_none());
    assert!(!loaded.remove_root(second.id()));
    assert!(first.path().join("src/lib.rs").exists());
}

#[test]
fn adding_duplicate_identity_or_alias_leaves_workspace_unchanged() {
    // Второй путь ведёт к первому каталогу через родительскую папку.
    let fixture = Fixture::new();
    let root = project(&fixture, "first");
    let other = project(&fixture, "other");
    let alias = root.path().join("src/..");
    let mut settings = WorkspaceSettings::new(root.clone());

    // Отклоняем каждую коллизию независимо.
    for (id, path) in [(root.id(), other.path().to_owned()), (other.id(), alias)] {
        assert!(
            settings
                .add_root(WorkspaceRoot::new(id, path).unwrap())
                .is_err()
        );
    }

    // Ни одна ошибка не добавляет корень.
    assert_eq!(settings.roots(), &[root]);
}

#[test]
fn workspace_file_moves_with_its_projects() {
    // Файл и обе папки лежат в одном каталоге.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "bundle/first"));
    let second = project(&fixture, "bundle/second");
    settings.add_root(second.clone()).unwrap();
    settings
        .options_for_mut(second.id())
        .unwrap()
        .set_symbol_outline(false);
    let bundle = fixture.temporary.path().join("bundle");
    settings.save_file(&bundle.join("local.codeview")).unwrap();

    // Загружаем файл после переноса всего каталога.
    let moved = fixture.temporary.path().join("moved");
    fs::rename(bundle, &moved).unwrap();
    let loaded = WorkspaceSettings::load_file(&moved.join("local.codeview")).unwrap();

    // Пути относятся к новому каталогу, а идентификаторы остались прежними.
    assert_eq!(
        loaded.root().path(),
        moved.join("first").canonicalize().unwrap()
    );
    assert_eq!(loaded.root().id(), settings.root().id());
    assert!(!loaded.options_for(second.id()).unwrap().symbol_outline());
}

#[test]
fn recent_reorders_updates_and_forgets_only_the_entry() {
    // Повторное открытие файла меняет число корней.
    let fixture = Fixture::new();
    let folder = RecentWorkspace::folder(project(&fixture, "first").path().to_owned());
    let path = fixture.temporary.path().join("local.codeview");
    fs::write(&path, "original").unwrap();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let updated = RecentWorkspace::workspace(path.clone(), 2);
    store
        .remember(&RecentWorkspace::workspace(path.clone(), 1))
        .unwrap();
    store.remember(&folder).unwrap();
    store.remember(&updated).unwrap();

    // После перезапуска убираем только файл из списка.
    let reopened = WorkspaceStore::open(&fixture.directories).unwrap();
    assert_eq!(
        reopened.load_recent().unwrap(),
        vec![updated, folder.clone()]
    );
    reopened.forget(&path).unwrap();

    // Содержимое файла не изменилось.
    assert_eq!(reopened.load_recent().unwrap(), vec![folder]);
    assert_eq!(fs::read_to_string(path).unwrap(), "original");
}

#[test]
fn rejects_duplicate_primary_in_saved_roots() {
    // Внешняя запись повторяет основной корень.
    let fixture = Fixture::new();
    let mut json = serde_json::to_value(sample_settings(&fixture)).unwrap();
    let duplicate = serde_json::json!([{"root": json.get("root").unwrap()}]);
    *json.get_mut("additional_roots").unwrap() = duplicate;

    // Проверяем запись до восстановления рабочего состояния.
    let result = serde_json::from_value::<WorkspaceSettings>(json);

    // Нельзя молча отбросить повторный корень.
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn legacy_single_root_keeps_tree_and_enables_all_options() {
    // У старой записи есть скрытые пути, но нет дополнительных проектов и переключателей.
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    let hidden = BTreeSet::from([RelativePath::new("src/lib.rs").unwrap()]);
    settings.set_file_tree(FileTreeState::new(hidden, BTreeSet::new(), (false, false)));
    let mut json = serde_json::to_value(&settings).unwrap();
    let fields = json.as_object_mut().unwrap();
    fields.remove("additional_roots");
    fields.remove("options");

    // Восстанавливаем старую запись.
    let loaded: WorkspaceSettings = serde_json::from_value(json).unwrap();

    // Первый проект сохранил своё дерево и получил начальные переключатели.
    assert_eq!(loaded, settings);
    let flags = loaded.options_for(loaded.root().id()).unwrap();
    assert!(flags.show_code() && flags.show_dependencies());
    assert!(flags.sync_changes() && flags.symbol_outline());
}

#[test]
fn invalid_recent_entries_do_not_replace_valid_records() {
    // Список содержит один корректный проект.
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let valid = RecentWorkspace::folder(fixture.temporary.path().to_owned());
    store.remember(&valid).unwrap();

    // Пробуем записать относительный путь и нулевое число корней.
    for entry in [
        RecentWorkspace::folder("relative".into()),
        RecentWorkspace::workspace(valid.path().to_owned(), 0),
    ] {
        assert!(store.remember(&entry).is_err());
    }

    // Ошибка не меняет список.
    assert_eq!(store.load_recent().unwrap(), vec![valid]);
}

#[test]
fn rejects_empty_unsupported_or_aliased_workspace_files() {
    // Создаём файл с двумя разными проектами.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "first"));
    settings.add_root(project(&fixture, "second")).unwrap();
    let path = fixture.temporary.path().join("local.codeview");
    settings.save_file(&path).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();

    // Подменяем по одному полю в корректном файле.
    for (pointer, value) in [
        ("/roots", serde_json::json!([])),
        ("/version", serde_json::json!(99)),
        ("/roots/1/path", serde_json::json!("first/src/..")),
        ("/roots/1/path", serde_json::json!("first/src/lib.rs")),
        ("/roots/1/id", serde_json::json!(settings.root().id())),
    ] {
        let mut damaged = file.clone();
        *damaged.pointer_mut(pointer).unwrap() = value;
        fs::write(&path, damaged.to_string()).unwrap();

        // Ни одна подмена не должна открыть часть проектов.
        assert!(WorkspaceSettings::load_file(&path).is_err(), "{pointer}");
    }
}
