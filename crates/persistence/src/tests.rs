use std::collections::BTreeSet;

use codeview_model::{ContentHash, RelativePath, RootId};
use rusqlite::Connection;
use tempfile::TempDir;

mod preferences;
mod roots;
mod server_preferences;

use crate::{
    AnalysisFingerprints, AppDirectories, CacheKey, CacheVerification, Camera, DerivedCache,
    FileTreeState, Panel, WorkspaceMode, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};

struct Fixture {
    temporary: TempDir,
    directories: AppDirectories,
}

impl Fixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let directories = AppDirectories::from_roots(
            &temporary.path().join("Application Support"),
            &temporary.path().join("Caches"),
        );
        Self {
            temporary,
            directories,
        }
    }

    fn root(&self) -> WorkspaceRoot {
        WorkspaceRoot::new(RootId::new(), self.temporary.path().join("project")).unwrap()
    }
}

fn sample_settings(fixture: &Fixture) -> WorkspaceSettings {
    let root = fixture.root();
    let mut settings = WorkspaceSettings::new(root);
    settings.set_mode(WorkspaceMode::TreeMap);
    settings.set_camera(Camera::new(-12.5, 44.0, 1.75).unwrap());
    settings
        .expansion_mut()
        .expand(RelativePath::new("src/domain").unwrap());
    settings.panels_mut().set_visible(Panel::Layout, true);
    settings.filters_mut().display_mut().activate("rust");
    settings.filters_mut().layout_mut().activate("connected");
    settings
}

fn cache_key(settings: &WorkspaceSettings) -> CacheKey {
    CacheKey::new(
        settings.root().id(),
        AnalysisFingerprints::new(7, 11)
            .with_extraction(13)
            .with_resolver(17),
        ContentHash::from_bytes([5; 32]),
    )
    .with_project_configuration(ContentHash::from_bytes([3; 32]))
}

#[test]
fn connection_depth_defaults_for_old_settings_and_rejects_zero() {
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    let mut json = serde_json::to_value(&settings).unwrap();
    let filters = json
        .get_mut("filters")
        .and_then(serde_json::Value::as_object_mut)
        .unwrap();
    assert!(!filters.contains_key("connection_depth"));
    filters.insert("connection_depth".into(), serde_json::json!(0));
    assert!(serde_json::from_value::<WorkspaceSettings>(json).is_err());

    settings
        .filters_mut()
        .set_connection_depth(std::num::NonZeroUsize::new(3));
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    store.save(&settings).unwrap();
    assert_eq!(store.load().unwrap(), Some(settings));
}

#[test]
fn workspace_settings_round_trip_preserves_durable_state() {
    // Given
    let fixture = Fixture::new();
    let expected = sample_settings(&fixture);
    let store = WorkspaceStore::open(&fixture.directories).unwrap();

    // When
    store.save(&expected).unwrap();
    let actual = WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .load()
        .unwrap();

    // Then
    assert_eq!(actual, Some(expected));
}

#[test]
fn file_tree_survives_restart_with_independent_root_flags() {
    // Раскрытие в дереве не зависит от состояния холста.
    let fixture = Fixture::new();
    let mut settings = sample_settings(&fixture);
    settings.set_skip_gitignore(false);
    let hidden = BTreeSet::from([
        RelativePath::new("src/main.rs").unwrap(),
        RelativePath::new("vendor").unwrap(),
    ]);
    let expanded = BTreeSet::from([RelativePath::new("src/domain").unwrap()]);
    for root in [(true, false), (false, true)] {
        settings.set_file_tree(FileTreeState::new(hidden.clone(), expanded.clone(), root));

        // Закрываем соединение после записи и открываем базу заново.
        WorkspaceStore::open(&fixture.directories)
            .unwrap()
            .save(&settings)
            .unwrap();
        let loaded = WorkspaceStore::open(&fixture.directories)
            .unwrap()
            .load()
            .unwrap()
            .unwrap();

        // Состояния корня и дочерних путей не зависят друг от друга.
        let tree = loaded.file_tree();
        assert_eq!(tree.hidden(), &hidden);
        assert_eq!(tree.expanded(), &expanded);
        assert_eq!((tree.root_hidden(), tree.root_collapsed()), root);
        assert_eq!(loaded, settings);
    }
}

#[test]
fn legacy_workspace_defaults_only_the_file_tree() {
    // В старых настройках нет поля дерева.
    let fixture = Fixture::new();
    let expected = sample_settings(&fixture);
    let mut legacy = serde_json::to_value(&expected).unwrap();
    legacy.as_object_mut().unwrap().remove("file_tree");

    // Читаем настройки в старом формате.
    let loaded: WorkspaceSettings = serde_json::from_value(legacy).unwrap();

    // Все пути видны на холсте. В дереве раскрыт только корень.
    assert_eq!(loaded, expected);
    let tree = loaded.file_tree();
    assert!(tree.hidden().is_empty());
    assert!(tree.expanded().is_empty());
    assert!(!tree.root_hidden());
    assert!(!tree.root_collapsed());
}

#[test]
fn legacy_collapsed_paths_do_not_become_explicit_expansions() {
    let tree: FileTreeState = serde_json::from_value(serde_json::json!({
        "hidden": ["src/private.rs"],
        "collapsed": ["src"],
        "root_hidden": false,
        "root_collapsed": true
    }))
    .expect("старые настройки дерева");

    assert!(tree.expanded().is_empty());
    assert!(tree.root_collapsed());
    assert!(!tree.root_hidden());
    assert_eq!(
        tree.hidden(),
        &BTreeSet::from([RelativePath::new("src/private.rs").unwrap()])
    );
}

#[test]
fn file_tree_rejects_invalid_paths_in_workspace() {
    // Внешняя запись содержит недопустимый путь только в одном из наборов.
    let fixture = Fixture::new();
    let store = WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    let mut json = serde_json::to_value(sample_settings(&fixture)).unwrap();
    for (field, path) in [
        ("hidden", "../outside.rs"),
        ("collapsed", "/absolute"),
        ("expanded", "/absolute"),
    ] {
        let mut tree = serde_json::json!({
            "hidden": [], "collapsed": [], "expanded": [], "root_hidden": false, "root_collapsed": false
        });
        *tree.get_mut(field).unwrap() = serde_json::json!([path]);
        *json.get_mut("file_tree").unwrap() = tree;
        connection
            .execute(
                "INSERT OR REPLACE INTO workspace (singleton, settings) VALUES (1, ?1)",
                [json.to_string()],
            )
            .unwrap();

        // Читаем запись через обычное хранилище.
        let result = store.load();

        // Хранилище должно отклонить снимок, а не отбросить путь.
        assert!(
            matches!(result, Err(crate::PersistenceError::InvalidWorkspace(_))),
            "{field}: {result:?}"
        );
    }
}

#[test]
fn derived_generation_round_trip_returns_latest_unverified_value() {
    // Given
    let fixture = Fixture::new();
    let settings = sample_settings(&fixture);
    let key = cache_key(&settings);
    let cache = DerivedCache::open(&fixture.directories).unwrap();
    let writer = cache.begin_writer().unwrap();

    // When
    writer.write_generation(&key, &"old").unwrap();
    let written = writer.write_generation(&key, &"current").unwrap();
    let loaded = cache.load_generation::<String>(&key).unwrap().unwrap();

    // Then
    assert_eq!(loaded.generation(), written);
    assert_eq!(loaded.value(), "current");
    assert_eq!(loaded.verification(), CacheVerification::Unverified);
}

#[test]
fn malformed_derived_payload_falls_back_to_cache_miss() {
    // Given
    let fixture = Fixture::new();
    let settings = sample_settings(&fixture);
    let key = cache_key(&settings);
    let cache = DerivedCache::open(&fixture.directories).unwrap();
    let writer = cache.begin_writer().unwrap();
    writer.write_generation(&key, &"not a number").unwrap();

    // When
    let loaded = cache.load_generation::<u64>(&key).unwrap();

    // Then
    assert!(loaded.is_none());
    assert!(cache.load_generation::<String>(&key).unwrap().is_none());
}

#[test]
fn malformed_derived_database_is_rebuilt_without_losing_workspace() {
    // Given
    let fixture = Fixture::new();
    let expected = sample_settings(&fixture);
    WorkspaceStore::open(&fixture.directories)
        .unwrap()
        .save(&expected)
        .unwrap();
    std::fs::create_dir_all(fixture.directories.cache_dir()).unwrap();
    std::fs::write(fixture.directories.derived_database_path(), b"not sqlite").unwrap();

    // When
    let cache = DerivedCache::open(&fixture.directories).unwrap();

    // Then
    assert!(
        cache
            .load_generation::<String>(&cache_key(&expected))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        WorkspaceStore::open(&fixture.directories)
            .unwrap()
            .load()
            .unwrap(),
        Some(expected)
    );
}

#[test]
fn new_writer_fences_previous_writer() {
    // Given
    let fixture = Fixture::new();
    let settings = sample_settings(&fixture);
    let key = cache_key(&settings);
    let cache = DerivedCache::open(&fixture.directories).unwrap();
    let stale = cache.begin_writer().unwrap();
    let current = cache.begin_writer().unwrap();

    // When
    let stale_result = stale.write_generation(&key, &"stale");
    current.write_generation(&key, &"current").unwrap();

    // Then
    assert!(stale_result.is_err());
    assert_eq!(
        cache
            .load_generation::<String>(&key)
            .unwrap()
            .unwrap()
            .value(),
        "current"
    );
}

#[test]
fn workspace_rejects_unsupported_schema_version() {
    // Given
    let fixture = Fixture::new();
    WorkspaceStore::open(&fixture.directories).unwrap();
    let connection = Connection::open(fixture.directories.workspace_database_path()).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();

    // When
    let result = WorkspaceStore::open(&fixture.directories);

    // Then
    assert!(result.is_err());
}
