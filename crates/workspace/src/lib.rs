#![forbid(unsafe_code)]
//! Single-writer координация source, analysis, graph, layouts и persistence `CodeView`.

pub(crate) mod analysis;
pub(crate) mod cache;
mod coordinator;
mod error;
pub(crate) mod graph;
pub(crate) mod live;
pub(crate) mod operation;
pub(crate) mod pipeline;
pub(crate) mod snapshot;

pub use coordinator::WorkspaceCoordinator;
pub use error::WorkspaceError;
pub use live::LiveWorkspace;
pub use operation::{OperationProgress, OperationStage, WorkspaceFailure, WorkspaceFailureKind};
pub use snapshot::{CacheReport, GraphSnapshot, RevisionSnapshot, WorkspaceStatus};

pub(crate) use operation::{
    CurrentOperation, OperationControl, PipelineKind, PipelineRequest, ProgressCount,
    SnapshotPublisher,
};
pub(crate) use snapshot::{SnapshotParts, SnapshotState};
