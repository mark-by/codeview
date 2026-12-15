#![forbid(unsafe_code)]
//! Single-writer координация source, analysis, graph, layouts и persistence `CodeView`.

use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::AnalysisDelta;
use codeview_model::FileId;

pub(crate) mod analysis;
pub(crate) mod cache;
mod coordinator;
mod error;
pub(crate) mod graph;
pub(crate) mod live;
pub(crate) mod operation;
pub(crate) mod pipeline;
pub(crate) mod snapshot;

pub use codeview_source::validate_exclusion_patterns;
pub use coordinator::WorkspaceCoordinator;
pub use error::WorkspaceError;
pub use live::LiveWorkspace;
pub use operation::{OperationProgress, OperationStage, WorkspaceFailure, WorkspaceFailureKind};
pub use snapshot::{
    CacheReport, GraphSnapshot, RevisionSnapshot, WorkspaceStatus, combine_snapshots,
    revision_snapshot,
};

pub(crate) use operation::{
    CurrentOperation, OperationControl, PipelineKind, PipelineRequest, ProgressCount,
    SnapshotPublisher,
};
pub(crate) use snapshot::{SnapshotParts, SnapshotState};

/// Карта результатов, общая для снимков одного пакета анализа.
type AnalysisSnapshot = Arc<BTreeMap<FileId, Arc<AnalysisDelta>>>;

const TREE_EXTENT: codeview_layout::Extent = codeview_layout::Extent::new(1_200, 800);
