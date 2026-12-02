use codeview_model::{ContentHash, RelativePath, RootId};
use rusqlite::Connection;
use tempfile::TempDir;

use crate::{
    AnalysisFingerprints, AppDirectories, CacheKey, CacheVerification, Camera, DerivedCache, Panel,
    WorkspaceMode, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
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
