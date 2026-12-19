#![forbid(unsafe_code)]
//! Single-writer координация source, analysis, graph, layouts и persistence `CodeView`.

use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::AnalysisDelta;
use codeview_model::FileId;

pub use codeview_source::validate_exclusion_patterns;
pub use engine::*;

#[path = "."]
mod engine {
    use super::AnalysisSnapshot;
    mod analysis;
    mod cache;
    mod coordinator;
    mod error;
    mod graph;
    mod live;
    mod operation;
    mod pipeline;
    mod snapshot;

    pub use analysis::language as analysis_language;
    pub use coordinator::WorkspaceCoordinator;
    pub use error::WorkspaceError;
    pub use live::LiveWorkspace;
    pub use operation::{
        OperationProgress, OperationStage, WorkspaceFailure, WorkspaceFailureKind,
    };
    pub use snapshot::{
        CacheReport, GraphSnapshot, RevisionSnapshot, WorkspaceStatus, combine_snapshots,
        revision_snapshot,
    };

    use operation::{
        CurrentOperation, OperationControl, PipelineKind, PipelineRequest, ProgressCount,
        SnapshotPublisher,
    };
    use snapshot::{SnapshotParts, SnapshotState};
}

/// Карта результатов, общая для снимков одного пакета анализа.
type AnalysisSnapshot = Arc<BTreeMap<FileId, Arc<AnalysisDelta>>>;

const TREE_EXTENT: codeview_layout::Extent = codeview_layout::Extent::new(1_200, 800);
