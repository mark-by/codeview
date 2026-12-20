use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Map, Value};

use super::{Fixture, sample_settings};
use crate::{AppPreferences, Appearance, CodeZoomLimit, PersistenceError, WorkspaceStore};

fn custom_preferences() -> AppPreferences {
    AppPreferences {
        mcp_enabled: true,
        mcp_port: 31415,
        navigation_width: Some(352),
        notes_width: Some(472),
        automatic_updates: Some(false),
        updates_checked_at: Some(1_797_414_932),
        appearance: Appearance {
            light: true,
            interface_font: Some("SF Pro".into()),
            code_font: Some("JetBrains Mono".into()),
            text_size: 16,
            maximum_code_zoom: CodeZoomLimit::from_tenths(25).unwrap(),
            compact: false,
        },
        shortcuts: BTreeMap::from([
            ("palette.open".into(), "cmd-shift-k".into()),
            ("canvas.fit".into(), String::new()),
        ]),
    }
}

fn appearance_fields(preferences: &mut Value) -> &mut Map<String, Value> {
    preferences
        .get_mut("appearance")
        .and_then(Value::as_object_mut)
        .expect("настройки содержат объект appearance")
}

#[test]
fn legacy_database_keeps_workspace_and_starts_with_default_preferences() {
    // В версии 1 есть только снимок проекта.
    let fixture = Fixture::new();
    fixture.directories.create_application_support().unwrap();
    let workspace = sample_settings(&fixture);
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE workspace (singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                                     settings TEXT NOT NULL);
             PRAGMA user_version = 1;",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO workspace VALUES (1, ?1)",
            [serde_json::to_string(&workspace).unwrap()],
        )
        .unwrap();

    // Открываем старую базу новой версией приложения.
    let store = WorkspaceStore::open(&fixture.directories).unwrap();

    // Приложение использует исходное оформление и сохраняет старый снимок.
    assert_eq!(
        store.load_preferences().unwrap(),
        AppPreferences {
            mcp_enabled: false,
            mcp_port: 0,
            navigation_width: None,
            notes_width: None,
            automatic_updates: None,
            updates_checked_at: None,
            appearance: Appearance {
                light: false,
                interface_font: None,
                code_font: None,
                text_size: 14,
                maximum_code_zoom: CodeZoomLimit::MAX,
                compact: true,
            },
            shortcuts: BTreeMap::new(),
        }
    );
    store.save_preferences(&custom_preferences()).unwrap();
    assert_eq!(store.load().unwrap(), Some(workspace));
}

#[test]
fn preferences_survive_restart_and_workspace_changes() {
    // Настройки можно сохранить до открытия первого проекта.
    let fixture = Fixture::new();
    let expected = custom_preferences();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save_preferences(&expected).unwrap();
    assert_eq!(store.load().unwrap(), None);

    // Сменяем проект и перезапускаем приложение.
    store.save(&sample_settings(&fixture)).unwrap();
    store.save(&sample_settings(&fixture)).unwrap();
    drop(store);
    let reopened = WorkspaceStore::open(&fixture.directories).unwrap();

    // Сохранились и назначенное сочетание, и явное отключение.
    assert_eq!(reopened.load_preferences().unwrap(), expected);
}

#[test]
fn legacy_preferences_without_a_maximum_code_zoom_use_the_old_default_size() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    let mut legacy = serde_json::to_value(custom_preferences()).unwrap();
    let text_size = 24_u16;
    let appearance = appearance_fields(&mut legacy);
    appearance.remove("maximum_code_zoom_tenths");
    appearance.insert("text_size".into(), serde_json::json!(text_size));
    connection
        .execute(
            "INSERT INTO preferences (singleton, settings) VALUES (1, ?1)",
            [legacy.to_string()],
        )
        .unwrap();

    let loaded = store.load_preferences().unwrap();

    assert_eq!(
        Some(loaded.appearance.maximum_code_zoom),
        CodeZoomLimit::from_tenths(20)
    );
    assert_eq!(loaded.appearance.text_size, text_size);
}

#[test]
fn legacy_maximum_code_zoom_is_rounded_and_clamped() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();

    for (legacy_px, expected_tenths) in [(1, 1), (32, 23), (224, 30)] {
        let mut legacy = serde_json::to_value(custom_preferences()).unwrap();
        let appearance = appearance_fields(&mut legacy);
        appearance.remove("maximum_code_zoom_tenths");
        appearance.insert("text_size".into(), serde_json::json!(14));
        appearance.insert(
            "maximum_code_text_size".into(),
            serde_json::json!(legacy_px),
        );
        connection
            .execute(
                "INSERT OR REPLACE INTO preferences (singleton, settings) VALUES (1, ?1)",
                [legacy.to_string()],
            )
            .unwrap();

        let loaded = store.load_preferences().unwrap();
        store.save_preferences(&loaded).unwrap();

        let json = serde_json::to_value(store.load_preferences().unwrap()).unwrap();
        assert_eq!(
            json.pointer("/appearance/maximum_code_zoom_tenths"),
            Some(&serde_json::json!(expected_tenths)),
            "старый предел {legacy_px} px"
        );
        assert!(json.pointer("/appearance/maximum_code_text_size").is_none());
    }
}

#[test]
fn current_maximum_code_zoom_takes_precedence_over_the_legacy_field() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    let preferences = custom_preferences();
    let mut json = serde_json::to_value(&preferences).unwrap();
    appearance_fields(&mut json).insert("maximum_code_text_size".into(), serde_json::json!(224));
    connection
        .execute(
            "INSERT INTO preferences (singleton, settings) VALUES (1, ?1)",
            [json.to_string()],
        )
        .unwrap();

    assert_eq!(store.load_preferences().unwrap(), preferences);
}

#[test]
fn invalid_maximum_code_zoom_does_not_reset_preferences() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    for (field, value) in [
        ("maximum_code_zoom_tenths", 0),
        ("maximum_code_zoom_tenths", 31),
        ("maximum_code_text_size", 0),
    ] {
        let mut json = serde_json::to_value(custom_preferences()).unwrap();
        let appearance = appearance_fields(&mut json);
        appearance.remove("maximum_code_zoom_tenths");
        appearance.insert(field.into(), serde_json::json!(value));
        connection
            .execute(
                "INSERT OR REPLACE INTO preferences (singleton, settings) VALUES (1, ?1)",
                [json.to_string()],
            )
            .unwrap();

        assert!(matches!(
            store.load_preferences(),
            Err(PersistenceError::DecodePreferences(_))
        ));
    }
}

#[test]
fn resetting_appearance_preserves_shortcuts() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let mut preferences = custom_preferences();
    store.save_preferences(&preferences).unwrap();

    // Заменяем только оформление.
    preferences.appearance = Appearance::default();
    store.save_preferences(&preferences).unwrap();

    assert_eq!(store.load_preferences().unwrap(), preferences);
}

#[test]
fn load_rejects_invalid_preferences_instead_of_resetting_them() {
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    for (section, field, value) in [
        ("appearance", "text_size", serde_json::json!(0)),
        ("appearance", "interface_font", serde_json::json!(" ")),
        ("appearance", "code_font", serde_json::json!("Mono\n")),
        ("shortcuts", "", serde_json::json!("cmd-k")),
        ("shortcuts", "palette.open", serde_json::json!(" ")),
    ] {
        // Меняем одно поле в записи вне приложения.
        let mut json = serde_json::to_value(custom_preferences()).unwrap();
        json.get_mut(section)
            .and_then(serde_json::Value::as_object_mut)
            .unwrap()
            .insert(field.into(), value);
        connection
            .execute(
                "INSERT OR REPLACE INTO preferences (singleton, settings) VALUES (1, ?1)",
                [json.to_string()],
            )
            .unwrap();

        let result = store.load_preferences();

        assert!(
            matches!(result, Err(PersistenceError::InvalidPreferences(_))),
            "{section}.{field}: {result:?}"
        );
    }
}
