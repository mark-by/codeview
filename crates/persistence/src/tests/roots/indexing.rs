use super::*;
use serde_json::{Value, json};

#[test]
fn primary_gitignore_switch_does_not_follow_promotion() {
    // У основного проекта отключаем .gitignore, у второго оставляем начальные настройки.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "first"));
    settings.add_root(project(&fixture, "second")).unwrap();
    settings.set_skip_gitignore(false);
    assert!(!settings.skip_gitignore());

    // Отключаем первый проект.
    assert!(settings.remove_root(settings.root().id()));

    // Второй проект не наследует переключатель первого.
    assert!(settings.skip_gitignore());
}

#[test]
fn indexing_survives_database_restart_and_file_export() {
    // У каждого проекта свой список исключений.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "first"));
    let first = settings.root().id();
    let other = project(&fixture, "second");
    let second = other.id();
    settings.add_root(other).unwrap();
    settings
        .set_indexing(first, (false, vec!["out/**".into()]))
        .unwrap();
    settings
        .set_indexing(second, (false, vec!["*.tmp".into(), "build/**".into()]))
        .unwrap();
    settings.set_skip_gitignore(true);
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&settings)
        .unwrap();

    // Переносим восстановленные настройки через файл.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let path = fixture.temporary.path().join("local.codeview");
    store.load().unwrap().unwrap().save_file(&path).unwrap();
    let loaded = WorkspaceSettings::load_file(&path).unwrap();

    // Старый переключатель меняет только флаг первого проекта.
    assert!(loaded.respect_gitignore(first));
    assert_eq!(loaded.excluded_patterns(first), ["out/**"]);
    assert!(!loaded.respect_gitignore(second));
    assert_eq!(loaded.excluded_patterns(second), ["*.tmp", "build/**"]);
}

#[test]
fn legacy_database_flag_applies_to_existing_roots_only() {
    // В старой базе один флаг для двух проектов.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "first"));
    settings.add_root(project(&fixture, "second")).unwrap();
    let mut data = serde_json::to_value(&settings).unwrap();
    for key in ["/options", "/additional_roots/0/options"] {
        *data.pointer_mut(key).unwrap() = json!({"sync_changes": false});
    }
    data.as_object_mut()
        .unwrap()
        .insert("skip_gitignore".into(), json!(false));

    // После миграции добавляем третий проект.
    let mut loaded: WorkspaceSettings = serde_json::from_value(data).unwrap();
    let new_root = project(&fixture, "new");
    loaded.add_root(new_root.clone()).unwrap();

    // Только новый проект учитывает .gitignore. Исключений нет ни у одного.
    for root in loaded.roots() {
        assert_eq!(loaded.respect_gitignore(root.id()), root == &new_root);
        assert_eq!(loaded.excluded_patterns(root.id()), Vec::<String>::new());
    }
}

#[test]
fn legacy_file_reads_gitignore_from_view() {
    // В файле первой версии настройки индексации хранились в view.
    let fixture = Fixture::new();
    let settings = WorkspaceSettings::new(project(&fixture, "first"));
    let path = fixture.temporary.path().join("local.codeview");
    settings.save_file(&path).unwrap();
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data.pointer_mut("/roots/0")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("options");
    data.get_mut("view")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .insert("skip_gitignore".into(), json!(false));
    fs::write(&path, data.to_string()).unwrap();

    // Читаем старый файл.
    let loaded = WorkspaceSettings::load_file(&path).unwrap();

    // Отключённый флаг не заменяется начальным значением.
    assert!(!loaded.skip_gitignore());
    assert_eq!(
        loaded.excluded_patterns(settings.root().id()),
        Vec::<String>::new()
    );
}

#[test]
fn invalid_indexing_update_keeps_previous_settings() {
    // Ошибка в последнем шаблоне не должна менять даже флаг.
    let fixture = Fixture::new();
    let expected = sample_settings(&fixture);
    let mut settings = expected.clone();
    let id = settings.root().id();

    // Проверяем неверный шаблон и неизвестный корень.
    for (root, patterns) in [
        (id, vec!["*.tmp".into(), "[".into()]),
        (RootId::new(), vec![]),
    ] {
        assert!(settings.set_indexing(root, (false, patterns)).is_err());
        assert_eq!(settings, expected);
    }
}

#[test]
fn malformed_saved_exclusions_are_rejected() {
    // Подменяем шаблон в сохранённых настройках.
    let fixture = Fixture::new();
    let mut data = serde_json::to_value(sample_settings(&fixture)).unwrap();
    *data.pointer_mut("/options/excluded_patterns").unwrap() = json!(["["]);

    // Проверка при загрузке должна отклонить всю запись.
    assert!(serde_json::from_value::<WorkspaceSettings>(data).is_err());
}
