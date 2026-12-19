use super::*;

fn only_database(fixture: &Fixture) -> std::path::PathBuf {
    let projects = fixture
        .directories
        .application_support_dir()
        .join("projects");
    let mut entries = fs::read_dir(projects).unwrap();
    let path = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none());
    path
}

#[test]
fn unrelated_save_skips_broken_database_but_tree_changes_report_error() {
    // После перезапуска SQLite не сможет открыть базу проекта.
    let fixture = Fixture::new();
    let mut settings = with_hidden_file(project(&fixture, "a"));
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&settings)
        .unwrap();
    fs::write(only_database(&fixture), b"broken").unwrap();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();

    // Изменение режима холста не требует доступа к базе дерева.
    settings.set_mode(WorkspaceMode::TreeMap);
    store.save(&settings).unwrap();

    // Операции над самим деревом возвращают ошибку.
    assert!(store.load().is_err());
    let b = project(&fixture, "b");
    assert_eq!(store.load_for_folder(b.path()).unwrap(), None);
    assert!(store.load_for_folder(settings.root().path()).is_err());
    settings.set_file_tree(FileTreeState::default());
    assert!(store.save(&settings).is_err());
}

#[test]
fn forgetting_non_folder_or_missing_entry_preserves_project_database() {
    // Имя каталога не определяет вид записи Recent.
    let fixture = Fixture::new();
    let settings = with_hidden_file(project(&fixture, "local.codeview"));
    let path = settings.root().path();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    let file = only_database(&fixture);
    store
        .remember(&RecentWorkspace::workspace(path.into(), 1))
        .unwrap();

    // Первый вызов удаляет запись файла, второй не находит записи.
    store.forget(path).unwrap();
    store.forget(path).unwrap();

    // Удаление файла из Recent не затрагивает базу папки.
    assert!(file.is_file());
    assert_eq!(store.load().unwrap(), Some(settings));
}

#[test]
#[cfg(unix)]
fn forgetting_retargeted_alias_does_not_remove_the_new_target() {
    // В Recent записана ссылка на A.
    let fixture = Fixture::new();
    let a = with_hidden_file(project(&fixture, "a"));
    let b = with_hidden_file(project(&fixture, "b"));
    let alias = fixture.temporary.path().join("alias");
    std::os::unix::fs::symlink(a.root().path(), &alias).unwrap();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&a).unwrap();
    store.save(&b).unwrap();
    store
        .remember(&RecentWorkspace::folder(alias.clone()))
        .unwrap();

    // На момент удаления ссылка уже ведёт к B.
    fs::rename(&alias, fixture.temporary.path().join("old")).unwrap();
    std::os::unix::fs::symlink(b.root().path(), &alias).unwrap();
    store.forget(&alias).unwrap();

    // Запись принадлежала проекту A, а не B.
    assert_eq!(store.load_project_tree(a.root().path()).unwrap(), None);
    assert_eq!(store.load().unwrap(), Some(b));
}

#[test]
fn failed_removal_keeps_recent_entry_for_retry() {
    // Вместо файла базы находится каталог, удалять его нельзя.
    let fixture = Fixture::new();
    let settings = with_hidden_file(project(&fixture, "a"));
    let folder = RecentWorkspace::folder(settings.root().path().into());
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    store.remember(&folder).unwrap();
    let file = only_database(&fixture);
    fs::rename(&file, file.with_extension("backup")).unwrap();
    fs::create_dir(&file).unwrap();

    let result = store.forget(folder.path());

    assert!(matches!(
        result,
        Err(crate::PersistenceError::WorkspaceIo(_))
    ));
    assert!(file.is_dir());
    assert_eq!(store.load_recent().unwrap(), vec![folder]);
}

#[test]
fn failure_on_second_project_preserves_first_tree_and_snapshot() {
    // База B повреждена, последним открывали A.
    let fixture = Fixture::new();
    let a = with_hidden_file(project(&fixture, "a"));
    let b = with_hidden_file(project(&fixture, "b"));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&b).unwrap();
    fs::write(only_database(&fixture), b"broken").unwrap();
    store.save(&a).unwrap();

    // Оба дерева изменились, запись второго должна завершиться ошибкой.
    let mut next = WorkspaceSettings::new(a.root().clone());
    next.add_root(b.root().clone()).unwrap();
    assert!(store.save(&next).is_err());

    // Незавершённое сохранение не влияет на загруженный снимок.
    assert_eq!(store.load().unwrap(), Some(a));
}

#[test]
fn forgetting_recent_folder_removes_its_database() {
    let fixture = Fixture::new();
    let settings = with_hidden_file(project(&fixture, "a"));
    let path = settings.root().path();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    let file = only_database(&fixture);
    store
        .remember(&RecentWorkspace::folder(path.into()))
        .unwrap();

    store.forget(path).unwrap();

    assert!(!file.exists());
    assert_eq!(store.load_project_tree(path).unwrap(), None);
}

fn with_hidden_file(root: WorkspaceRoot) -> WorkspaceSettings {
    let mut settings = WorkspaceSettings::new(root);
    let hidden = BTreeSet::from([RelativePath::new("src/lib.rs").unwrap()]);
    settings.set_file_tree(FileTreeState::new(hidden, BTreeSet::new(), (false, true)));
    settings
}

#[test]
fn project_options_and_filters_survive_switching_primary_folders() {
    // У проекта A свои правила индексации и отображения графа.
    let fixture = Fixture::new();
    let mut a = WorkspaceSettings::new(project(&fixture, "a"));
    let id = a.root().id();
    a.set_indexing(id, (false, vec!["*_gen.go".into()]))
        .unwrap();
    a.filters_mut().set_ordinary_edge_limit(Some(64));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&a).unwrap();

    // В другом проекте A подключён как дополнительный корень.
    let mut b = WorkspaceSettings::new(project(&fixture, "b"));
    b.add_root(a.root().clone()).unwrap();
    store.restore_project_trees(&mut b).unwrap();
    assert_eq!(b.options_for(id), a.options_for(id));
    assert_eq!(b.filters().ordinary_edge_limit(), None);
    b.filters_mut().set_ordinary_edge_limit(Some(256));
    store.save(&b).unwrap();
    drop(store);

    // При повторном открытии A получает новый идентификатор, но сохраняет свои настройки.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let root = WorkspaceRoot::new(RootId::new(), a.root().path().into()).unwrap();
    let mut reopened = WorkspaceSettings::new(root);
    store.restore_project_trees(&mut reopened).unwrap();
    assert_eq!(
        reopened.options_for(reopened.root().id()),
        a.options_for(id)
    );
    assert_eq!(reopened.filters(), a.filters());
}

#[test]
fn recreating_secondary_database_does_not_restore_missing_filters() {
    // У основной папки были собственные фильтры, но её база стала недоступна.
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let mut a = with_hidden_file(project(&fixture, "a"));
    a.filters_mut().set_ordinary_edge_limit(Some(64));
    store.save(&a).unwrap();
    let file = only_database(&fixture);
    fs::rename(&file, file.with_extension("backup")).unwrap();

    // Восстанавливаем базу A из дерева дополнительного корня, без фильтров A.
    let mut b = WorkspaceSettings::new(project(&fixture, "b"));
    b.add_root(a.root().clone()).unwrap();
    b.set_file_tree_for(a.root().id(), a.file_tree().clone());
    b.filters_mut().set_ordinary_edge_limit(Some(256));
    store.save(&b).unwrap();

    // Снова открываем A как основную папку. Фильтры B к ней не относятся.
    let mut reopened = WorkspaceSettings::new(a.root().clone());
    store.restore_project_trees(&mut reopened).unwrap();
    assert_eq!(reopened.file_tree(), a.file_tree());
    assert_eq!(reopened.filters().ordinary_edge_limit(), None);
}

#[test]
fn returning_to_a_after_b_restores_tree_by_canonical_path() {
    // У проектов разные состояния дерева.
    let fixture = Fixture::new();
    let a = with_hidden_file(project(&fixture, "a"));
    let b = WorkspaceSettings::new(project(&fixture, "b"));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&a).unwrap();
    store.save(&b).unwrap();
    drop(store);

    // Открываем A по другому пути с новым идентификатором.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let alias = a.root().path().join("src/..");
    let mut reopened = WorkspaceSettings::new(WorkspaceRoot::new(RootId::new(), alias).unwrap());
    store.restore_project_trees(&mut reopened).unwrap();

    // При смене проекта состояние не переходит к соседу.
    assert_eq!(reopened.file_tree(), a.file_tree());
    assert_eq!(store.load().unwrap(), Some(b));
}

#[test]
fn upgrading_tree_only_databases_before_opening_another_folder_keeps_options() {
    let fixture = Fixture::new();
    let mut a = with_hidden_file(project(&fixture, "a"));
    a.set_skip_gitignore(false);
    a.filters_mut().set_ordinary_edge_limit(Some(32));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let mut snapshot = a.clone();
    snapshot.set_file_tree(FileTreeState::default());
    let db = store.connection.lock();
    db.execute_batch(
        "CREATE TABLE project_trees (project TEXT PRIMARY KEY, revision BLOB NOT NULL);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO workspace VALUES (1, ?1)",
        [serde_json::to_string(&snapshot).unwrap()],
    )
    .unwrap();
    drop(db);

    // Первой после обновления открыли другую папку.
    store
        .save(&WorkspaceSettings::new(project(&fixture, "b")))
        .unwrap();
    let mut reopened = WorkspaceSettings::new(a.root().clone());
    store.restore_project_trees(&mut reopened).unwrap();

    assert!(!reopened.skip_gitignore());
    assert_eq!(reopened.filters().ordinary_edge_limit(), Some(32));
}

#[test]
fn migrating_old_snapshot_preserves_tree_after_switching_projects() {
    // В прежней схеме дерево хранится только в общем снимке.
    let fixture = Fixture::new();
    let a = with_hidden_file(project(&fixture, "a"));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let json = serde_json::to_string(&a).unwrap();
    store
        .connection
        .lock()
        .execute(
            "INSERT INTO workspace (singleton, settings) VALUES (1, ?1)",
            [json],
        )
        .unwrap();

    // После чтения заменяем общий снимок.
    assert_eq!(store.load().unwrap().as_ref(), Some(&a));
    store
        .save(&WorkspaceSettings::new(project(&fixture, "b")))
        .unwrap();

    // Данные A доступны без общего снимка.
    let restored = store.load_project_tree(a.root().path()).unwrap();
    assert_eq!(restored.as_ref(), Some(a.file_tree()));
}

#[test]
fn external_snapshot_keeps_trees_without_local_data() {
    // В локальной базе есть только второй проект.
    let fixture = Fixture::new();
    let mut settings = with_hidden_file(project(&fixture, "a"));
    let b = with_hidden_file(project(&fixture, "b"));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&b).unwrap();
    settings.add_root(b.root().clone()).unwrap();

    // Загружаем настройки из файла.
    store.restore_project_trees(&mut settings).unwrap();

    // Сохраняем дерево A из файла и подставляем локальное дерево B.
    assert_eq!(settings.file_tree(), b.file_tree());
    assert_eq!(settings.file_tree_for(b.root().id()), Some(b.file_tree()));
}

#[test]
fn forgetting_folder_does_not_restore_tree_from_last_snapshot() {
    // В последнем снимке два корня с одинаковыми относительными путями.
    let fixture = Fixture::new();
    let mut settings = with_hidden_file(project(&fixture, "a"));
    let other = project(&fixture, "b");
    settings.add_root(other.clone()).unwrap();
    let tree = settings.file_tree().clone();
    assert!(settings.set_file_tree_for(other.id(), tree));
    let path = settings.root().path();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    store
        .remember(&RecentWorkspace::folder(path.into()))
        .unwrap();

    // Удаляем запись первого проекта и перезапускаем приложение.
    store.forget(path).unwrap();
    drop(store);
    let reopened = WorkspaceStore::open(&fixture.directories).unwrap();
    let loaded = reopened.load().unwrap().unwrap();

    // Остаются дерево второго проекта, остальные настройки и файлы пользователя.
    assert!(path.join("src/lib.rs").is_file());
    settings.set_file_tree(FileTreeState::default());
    assert_eq!(loaded, settings);
    assert_eq!(reopened.load_recent().unwrap(), Vec::new());
}
