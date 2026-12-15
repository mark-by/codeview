use std::{collections::BTreeMap, fs, path::Path};

use super::Fixture;
use crate::{ServerPreference, WorkspaceSettings, WorkspaceStore};

#[test]
fn server_preferences_replace_one_language_and_survive_reopening() {
    let fixture = Fixture::new();
    let project = fixture.root();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let rust = ServerPreference {
        executable: Some(fixture.temporary.path().join("bin/rust-analyzer")),
        auto_start: false,
        managed: Some("stable".into()),
    };
    let python = ServerPreference {
        auto_start: false,
        ..ServerPreference::default()
    };
    store
        .save_server(project.path(), ("rust", &ServerPreference::default()))
        .unwrap();
    store
        .save_server(project.path(), ("python", &python))
        .unwrap();

    // Заменяем настройки Rust и открываем новое соединение.
    store.save_server(project.path(), ("rust", &rust)).unwrap();
    drop(store);
    let reopened = WorkspaceStore::open(&fixture.directories).unwrap();

    assert_eq!(
        reopened.load_servers(project.path()).unwrap(),
        BTreeMap::from([("python".into(), python), ("rust".into(), rust)])
    );
}

#[test]
fn portable_workspace_cannot_transfer_server_settings_using_the_same_root_id() {
    let fixture = Fixture::new();
    let project = fixture.root();
    fs::create_dir(project.path()).unwrap();
    let other_project = fixture.temporary.path().join("other");
    fs::create_dir(&other_project).unwrap();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let preference = ServerPreference {
        executable: Some(fixture.temporary.path().join("bin/rust-analyzer")),
        auto_start: false,
        managed: Some("stable".into()),
    };
    store
        .save_server(project.path(), ("rust", &preference))
        .unwrap();
    let file = fixture.temporary.path().join("workspace.codeview");
    let settings = WorkspaceSettings::new(project);
    settings.save_file(&file).unwrap();
    let mut portable: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let first_root = portable
        .get_mut("roots")
        .and_then(serde_json::Value::as_array_mut)
        .and_then(|roots| roots.first_mut())
        .and_then(serde_json::Value::as_object_mut)
        .unwrap();
    first_root.insert("path".into(), serde_json::json!("other"));
    fs::write(&file, serde_json::to_vec(&portable).unwrap()).unwrap();

    // Импортируем рабочую область с тем же ID, но с другим локальным путём.
    let imported = WorkspaceSettings::load_file(&file).unwrap();
    assert_eq!(imported.root().id(), settings.root().id());
    assert_eq!(
        imported.root().path(),
        other_project.canonicalize().unwrap()
    );
    assert!(
        store
            .load_servers(imported.root().path())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn server_preferences_reject_relative_project_path() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let relative = Path::new("project");

    assert!(store.load_servers(relative).is_err());
    assert!(
        store
            .save_server(relative, ("rust", &ServerPreference::default()))
            .is_err()
    );
}

#[test]
fn server_preferences_reject_relative_executable_path() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let project = fixture.root();
    let preference = ServerPreference {
        executable: Some("bin/rust-analyzer".into()),
        ..ServerPreference::default()
    };

    assert!(
        store
            .save_server(project.path(), ("rust", &preference))
            .is_err()
    );
    assert!(store.load_servers(project.path()).unwrap().is_empty());
}
