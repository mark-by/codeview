use super::{Fixture, WorkspaceSettings, project};
use crate::{Note, NoteId, NoteSource, WorkspaceStore};
use codeview_model::{FileId, RelativePath, RootId};
use serde_json::json;

const BODY_LIMIT: usize = 64 * 1024;

fn markdown(settings: &WorkspaceSettings) -> String {
    let id = settings.root().id();
    let root = id.as_uuid();
    format!("См. [файл](codeview://{root}/src/lib.rs) и [папку](codeview://{root}/src).")
}

#[test]
fn malformed_notes_are_not_silently_discarded() {
    // Arrange: меняем по одному полю в корректной записи.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    settings
        .add_note(
            NoteSource::Agent("A".into()),
            ("Тема".into(), "Текст".into()),
        )
        .unwrap();
    let valid = serde_json::to_value(settings.notes().first().unwrap()).unwrap();
    let mut oversized = valid.clone();
    oversized
        .as_object_mut()
        .unwrap()
        .insert("body".into(), json!("я".repeat(BODY_LIMIT)));

    for notes in [json!([{}]), json!([valid, valid]), json!([oversized])] {
        let mut json = serde_json::to_value(&settings).unwrap();
        json.as_object_mut().unwrap().insert("notes".into(), notes);

        // Act: читаем запись из локального формата.
        let loaded = serde_json::from_value::<WorkspaceSettings>(json);

        // Assert: повреждённый список нельзя заменить пустым.
        assert!(loaded.is_err());
    }
}

#[test]
fn legacy_settings_without_notes_retain_the_workspace() {
    // Arrange: в старом формате нет поля notes.
    let fixture = Fixture::new();
    let settings = WorkspaceSettings::new(project(&fixture, "app"));
    let mut json = serde_json::to_value(&settings).unwrap();
    json.as_object_mut().unwrap().remove("notes");

    // Act: восстанавливаем настройки без миграции базы.
    let loaded: WorkspaceSettings = serde_json::from_value(json).unwrap();

    // Assert: корень не меняется, список пуст.
    assert_eq!(loaded, settings);
    assert_eq!(loaded.notes(), &[]);
}

#[test]
fn legacy_markdown_links_do_not_become_explicit_files() {
    // Arrange: в старой заметке есть ссылки, но нет поля files.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let body = markdown(&settings);
    settings
        .add_note(NoteSource::Human, (String::new(), body.clone()))
        .unwrap();
    let mut data = serde_json::to_value(&settings).unwrap();
    data.pointer_mut("/notes/0")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("files");

    // Act: читаем старую запись.
    let restored: WorkspaceSettings = serde_json::from_value(data).unwrap();

    // Assert: текст сохранился, список файлов пуст.
    let note = restored.notes().first().unwrap();
    assert_eq!(note.body(), body);
    assert_eq!(note.files(), &[]);
}

#[test]
fn explicit_files_keep_distinct_roots_and_reject_foreign_replacements() {
    // Arrange: в двух проектах совпадают пути.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let other = project(&fixture, "other");
    let file = |root| FileId::new(root, RelativePath::new("src/lib.rs").unwrap());
    let first = file(settings.root().id());
    let second = file(other.id());
    settings.add_root(other).unwrap();
    let id = settings
        .add_note(NoteSource::Human, (String::new(), "Текст".into()))
        .unwrap();

    // Act: повторяем один файл, затем пробуем заменить список чужим файлом.
    settings
        .set_note_files(id, vec![first.clone(), second.clone(), first.clone()])
        .unwrap();
    assert!(
        settings
            .set_note_files(id, vec![file(RootId::new())])
            .is_err()
    );
    let restored: WorkspaceSettings =
        serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();

    // Assert: после ошибки оба исходных файла сохранились без повторов.
    let files = restored.notes().first().unwrap().files();
    assert_eq!(files.len(), 2);
    assert!(files.contains(&first));
    assert!(files.contains(&second));
}

#[test]
fn workspace_round_trip_keeps_versioned_note_fragments() {
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let file = FileId::new(
        settings.root().id(),
        RelativePath::new("src/lib.rs").unwrap(),
    );
    let id = settings
        .add_note(NoteSource::Human, (String::new(), "Текст".into()))
        .unwrap();
    settings.set_note_files(id, vec![file.clone()]).unwrap();
    let revision = codeview_model::DocumentRevision::from_content(b"example");
    let fragments = json!([{"file":file,"revision":revision,"ranges":[{"start":2,"end":4}]}]);
    let mut data = serde_json::to_value(settings).unwrap();
    data.pointer_mut("/notes/0")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .insert("fragments".into(), fragments.clone());

    let restored: WorkspaceSettings = serde_json::from_value(data).unwrap();

    let output = serde_json::to_value(restored).unwrap();
    assert_eq!(output.pointer("/notes/0/fragments"), Some(&fragments));
    assert_eq!(output.pointer("/notes/0/files"), Some(&json!([file])));
}

#[test]
fn notes_survive_restart_and_export_newest_first_including_trash() {
    // Arrange: одна заметка в корзине, другая содержит ссылки в Markdown.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let human = settings
        .add_note(NoteSource::Human, (String::new(), "Вопрос".into()))
        .unwrap();
    settings.trash_note(human).unwrap();
    let source = NoteSource::Agent("Agent A".into());
    let body = markdown(&settings);
    let agent = settings
        .add_note(source.clone(), ("Ответ".into(), body.clone()))
        .unwrap();
    let path = fixture.temporary.path().join("notes.codeview");

    // Act: после перезапуска переносим рабочую область в файл.
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&settings)
        .unwrap();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.load().unwrap().unwrap().save_file(&path).unwrap();
    let loaded = WorkspaceSettings::load_file(&path).unwrap();

    // Assert: обе записи сохранили идентификаторы, порядок и содержимое.
    assert_eq!(loaded.notes(), settings.notes());
    let [new, old] = loaded.notes() else {
        panic!("ожидались две заметки");
    };
    assert_eq!(new.id().to_string().parse::<NoteId>().unwrap(), agent);
    assert_eq!(new.source(), &source);
    assert_eq!(new.body(), body);
    assert!(!new.trashed());
    assert_eq!(old.id(), human);
    assert!(old.trashed());
}

#[test]
fn update_preserves_identity_author_and_creation_time() {
    // Arrange: редактируем копию настроек после создания заметки.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let source = NoteSource::Agent("Agent A".into());
    let id = settings
        .add_note(source.clone(), ("Тема".into(), "Текст".into()))
        .unwrap();
    let original = settings.clone();
    let body = markdown(&settings);

    // Act: меняем заголовок и текст.
    settings
        .update_note(id, ("Правка".into(), body.clone()))
        .unwrap();

    // Assert: автор и время прежние, исходный снимок не изменился.
    let old = original.notes().first().unwrap();
    let updated = settings.notes().first().unwrap();
    assert_eq!(old.body(), "Текст");
    assert_eq!(updated.id(), id);
    assert_eq!(updated.source(), &source);
    assert_eq!(updated.created_at(), old.created_at());
    assert_eq!(updated.title(), "Правка");
    assert_eq!(updated.body(), body);
}

#[test]
fn restore_after_bulk_trash_only_recovers_the_requested_note() {
    // Arrange: отправляем обе заметки в корзину.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let first = settings
        .add_note(NoteSource::Human, (String::new(), "А".into()))
        .unwrap();
    settings
        .add_note(NoteSource::Human, (String::new(), "Б".into()))
        .unwrap();
    settings.trash_all_notes();
    assert!(settings.notes().iter().all(Note::trashed));

    // Act: восстанавливаем раннюю запись.
    settings.restore_note(first).unwrap();

    // Assert: вторая запись осталась в корзине.
    assert_eq!(
        settings
            .notes()
            .iter()
            .map(Note::trashed)
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn invalid_edits_do_not_replace_a_body_at_the_utf8_limit() {
    // Arrange: текст занимает ровно 64 КиБ.
    let fixture = Fixture::new();
    let mut settings = WorkspaceSettings::new(project(&fixture, "app"));
    let body = "я".repeat(BODY_LIMIT / 2);
    let id = settings
        .add_note(NoteSource::Human, (String::new(), body.clone()))
        .unwrap();

    // Act: пробуем пустой текст и превышение на один байт.
    for invalid in [" \n".into(), format!("{body}!")] {
        let result = settings.update_note(id, (String::new(), invalid));

        // Assert: ошибка сохраняет прежний текст.
        assert!(result.is_err());
        assert_eq!(settings.notes().first().unwrap().body(), body);
    }
}
