#![forbid(unsafe_code)]
//! Долговременные настройки workspace и перестраиваемый derived cache `CodeView`.

mod cache_key;
mod camera;
mod database;
mod derived_cache;
mod directories;
mod error;
mod generation;
mod preferences;
mod recent;
mod server_preferences;
mod settings;
mod view_state;
mod workspace_store;

pub use cache_key::{AnalysisFingerprints, CacheKey};
pub use camera::Camera;
pub use database::StorageKind;
pub use derived_cache::{CacheWriter, DerivedCache};
pub use directories::AppDirectories;
pub use error::{CameraError, PersistenceError, RootPathError};
pub use generation::{CacheVerification, CachedGeneration, Generation};
pub use preferences::{AppPreferences, Appearance};
pub use recent::RecentWorkspace;
pub use server_preferences::ServerPreference;
pub use settings::{
    Note, NoteId, NoteSource, RootOptions, SavedView, SavedViewId, ViewSelection, WorkspaceMode,
    WorkspaceRoot, WorkspaceSettings,
};
pub use view_state::{
    ExpansionState, FileTreeState, FilterSet, Panel, PanelStates, WorkspaceFilters,
};
pub use workspace_store::WorkspaceStore;

#[cfg(test)]
mod tests;
