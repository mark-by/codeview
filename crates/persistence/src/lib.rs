#![forbid(unsafe_code)]
//! Долговременные настройки workspace и перестраиваемый derived cache `CodeView`.

mod cache_key;
mod camera;
mod directories;
mod error;
mod generation;
mod preferences;
mod recent;
mod server_preferences;
mod settings;
mod view_state;

#[path = "."]
mod storage {
    mod database;
    mod derived_cache;
    mod project_trees;
    mod workspace_store;

    pub use database::StorageKind;
    pub use derived_cache::{CacheWriter, DerivedCache};
    pub use workspace_store::WorkspaceStore;
}

pub use cache_key::{AnalysisFingerprints, CacheKey};
pub use camera::Camera;
pub use directories::AppDirectories;
pub use error::{CameraError, PersistenceError, RootPathError};
pub use generation::{CacheVerification, CachedGeneration, Generation};
pub use preferences::{AppPreferences, Appearance, CodeZoomLimit};
pub use recent::RecentWorkspace;
pub use server_preferences::ServerPreference;
pub use settings::{
    Note, NoteFragments, NoteId, NoteSource, RootOptions, SavedView, SavedViewId, ViewSelection,
    WorkspaceMode, WorkspaceRoot, WorkspaceSettings,
};
pub use storage::{CacheWriter, DerivedCache, StorageKind, WorkspaceStore};
pub use view_state::{
    ComparisonSettings, DiffStyle, ExpansionState, FileTreeState, FilterSet, Panel, PanelStates,
    WorkspaceFilters,
};

#[cfg(test)]
mod tests;
