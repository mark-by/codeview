use codeview_model::{FileId, SymbolId, SymbolSide};

use super::*;
use crate::ViewSelection;

fn selection(root: RootId) -> ViewSelection {
    let file = FileId::new(root, RelativePath::new("src/lib.rs").unwrap());
    let symbol = SymbolId::new(file.clone(), vec!["run".into()]).unwrap();
    ViewSelection {
        files: vec![file],
        folders: vec![(root, RelativePath::new("src").unwrap())],
        symbols: vec![symbol],
    }
}

#[test]
fn saved_view_survives_pan_restart_and_export_without_reverting_project_settings() {
    // Сохраняем вид, затем меняем камеру и параметры проекта.
    let fixture = Fixture::new();
    let root = project(&fixture, "app");
    let id = root.id();
    let mut settings = WorkspaceSettings::new(root);
    let camera = Camera::new(12.0, -4.0, 2.0).unwrap();
    settings.set_camera(camera);
    settings.set_mode(WorkspaceMode::TreeMap);
    settings.filters_mut().layout_mut().activate("connected");
    let selected = selection(id);
    let snapshot = ViewSelection::new(selected.files, selected.folders, selected.symbols);
    let view = settings.save_view("Обзор".into(), snapshot).unwrap();
    settings.set_camera(Camera::default());
    settings.set_mode(WorkspaceMode::CodeGraph);
    settings.filters_mut().layout_mut().deactivate("connected");
    settings.panels_mut().set_visible(Panel::Layout, true);
    settings
        .options_for_mut(id)
        .unwrap()
        .set_sync_changes(false);
    settings
        .set_indexing(id, (false, vec!["target".into()]))
        .unwrap();

    // Загружаем настройки из базы и переносим их через файл.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    let path = fixture.temporary.path().join("workspace.codeview");
    store.load().unwrap().unwrap().save_file(&path).unwrap();
    let mut loaded = WorkspaceSettings::load_file(&path).unwrap();
    assert_eq!(loaded, settings);
    let restored = loaded.restore_view(view).unwrap();

    // Восстановление меняет только вид и возвращает выделение.
    assert_eq!(restored, selection(id));
    assert_eq!(loaded.mode(), WorkspaceMode::TreeMap);
    assert_eq!(loaded.camera(), camera);
    assert!(loaded.filters().layout().is_active("connected"));
    assert_eq!(loaded.options_for(id), settings.options_for(id));
    assert_eq!(loaded.panels(), settings.panels());
}

#[test]
fn restore_matches_roots_by_id_after_primary_replacement() {
    // У двух проектов одинаковые пути. Только второй скрывает файл и связи.
    let fixture = Fixture::new();
    let first = project(&fixture, "first");
    let second = project(&fixture, "second");
    let third = project(&fixture, "third");
    let mut settings = WorkspaceSettings::new(first.clone());
    settings.add_root(second.clone()).unwrap();
    let id = second.id();
    let src = RelativePath::new("src").unwrap();
    settings.replace_expansions(std::iter::once((id, &src)));
    let hidden = BTreeSet::from([RelativePath::new("src/lib.rs").unwrap()]);
    let tree = FileTreeState::new(hidden, BTreeSet::new(), (false, true));
    settings.set_file_tree_for(id, tree.clone());
    let options = settings.options_for_mut(id).unwrap();
    options.set_show_code(false);
    options.set_show_dependencies(false);
    options.set_symbol_outline(false);
    let mut both = selection(first.id());
    let keep = selection(id);
    both.files.extend(keep.files.clone());
    both.folders.extend(keep.folders.clone());
    both.symbols.extend(keep.symbols.clone());
    let view = settings.save_view("Проекты".into(), both).unwrap();

    // Заменяем первый корень и сбрасываем отображение второго.
    assert!(settings.remove_root(first.id()));
    settings.add_root(third.clone()).unwrap();
    settings.expansion_mut().collapse(&src);
    settings.set_file_tree(FileTreeState::default());
    *settings.options_for_mut(id).unwrap() = crate::RootOptions::default();
    settings
        .options_for_mut(third.id())
        .unwrap()
        .set_show_code(false);
    let restored = settings.restore_view(view).unwrap();

    // Новый проект сохраняет свои параметры, а отключённый не попадает в выбор.
    assert_eq!(restored, keep);
    assert_eq!(settings.roots(), &[second, third.clone()]);
    assert_eq!(settings.file_tree(), &tree);
    assert!(settings.expansion().is_expanded(&src));
    let options = settings.options_for(id).unwrap();
    assert!(!options.show_code());
    assert!(!options.show_dependencies());
    assert!(!options.symbol_outline());
    assert!(!settings.options_for(third.id()).unwrap().show_code());
    assert_eq!(settings.expansions().last(), Some((third.id(), None)));
}

#[test]
fn explicit_update_and_removal_leave_duplicate_independent() {
    // Дубликат должен сохранить исходную камеру и выделение.
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    let camera = settings.camera();
    let root = settings.root().id();
    let view = settings.save_view("Вид".into(), selection(root)).unwrap();
    let copy = settings.duplicate_view(view).unwrap();
    assert_ne!(copy, view);
    assert_eq!(settings.saved_views().last().unwrap().name(), "Вид (copy)");
    settings.rename_view(copy, "Другой".into()).unwrap();

    // Обновляем и удаляем только исходный вид.
    settings.set_camera(Camera::default());
    settings
        .update_view(view, ViewSelection::default())
        .unwrap();
    settings.set_camera(camera);
    assert_eq!(
        settings.restore_view(view).unwrap(),
        ViewSelection::default()
    );
    assert_eq!(settings.camera(), Camera::default());
    settings.remove_view(view).unwrap();

    // Удалённый идентификатор не открывает дубликат.
    assert!(settings.restore_view(view).is_err());
    let saved = settings.saved_views().first().unwrap();
    assert_eq!(saved.id(), copy);
    assert_eq!(saved.name(), "Другой");
    assert_eq!(saved.camera(), camera);
    assert_eq!(settings.restore_view(copy).unwrap(), selection(root));
}

#[test]
fn old_settings_open_without_saved_views() {
    // Старые настройки не содержат списка видов.
    let fixture = Fixture::new();
    let mut json = serde_json::to_value(sample_settings(&fixture)).unwrap();
    json.as_object_mut().unwrap().remove("saved_views");
    let settings: WorkspaceSettings = serde_json::from_value(json).unwrap();
    assert_eq!(settings.saved_views(), &[]);
}

#[test]
fn saved_view_reads_legacy_base_and_round_trips_both_symbol_sides() {
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    let mut selected = selection(settings.root().id());
    let current = selected.symbols.first().unwrap().clone();
    let base = current.clone().with_side(SymbolSide::Base);
    let legacy = SymbolId::new(
        current.file().clone(),
        vec!["Git base".into(), "run".into()],
    )
    .unwrap();
    selected.symbols.push(legacy);
    let view = settings.save_view("Сравнение".into(), selected).unwrap();
    let mut loaded: WorkspaceSettings =
        serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();

    let restored = loaded.restore_view(view).unwrap();
    assert_eq!(restored.symbols, [current, base]);
    loaded.update_view(view, restored.clone()).unwrap();
    let mut reloaded: WorkspaceSettings =
        serde_json::from_value(serde_json::to_value(loaded).unwrap()).unwrap();
    assert_eq!(reloaded.restore_view(view).unwrap(), restored);
}

#[test]
fn blank_names_do_not_change_saved_views() {
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    // Отклоняем пустые имена при создании и переименовании.
    assert!(
        settings
            .save_view(" ".into(), ViewSelection::default())
            .is_err()
    );
    assert_eq!(settings.saved_views(), &[]);
    let id = settings
        .save_view("Вид".into(), ViewSelection::default())
        .unwrap();
    assert!(settings.rename_view(id, String::new()).is_err());
    assert_eq!(settings.saved_views().first().unwrap().name(), "Вид");
}

#[test]
fn duplicate_view_ids_are_rejected_on_load() {
    // Повтор идентификатора на диске делает выбор вида неоднозначным.
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    settings
        .save_view("Вид".into(), ViewSelection::default())
        .unwrap();
    let mut json = serde_json::to_value(settings).unwrap();
    let views = json.get_mut("saved_views").unwrap().as_array_mut().unwrap();
    views.push(views.first().unwrap().clone());
    assert!(serde_json::from_value::<WorkspaceSettings>(json).is_err());
}
