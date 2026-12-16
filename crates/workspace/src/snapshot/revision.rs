use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::{AnalyzerRegistry, ProjectIndex, Resolution};
use codeview_model::{OperationId, RelativePath, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_source::SourceSnapshot;

use super::super::{WorkspaceError, analysis, graph::file_graph};
use super::aggregate::PreparedGraph;
use super::{CacheReport, RevisionSnapshot, SnapshotParts, SnapshotState, WorkspaceStatus};

/// Строит в фоне снимок одного корня только из переданных файлов ревизии.
/// Не запускает наблюдение за каталогом и не использует кэш рабочей копии.
///
/// # Errors
/// Возвращает ошибку инициализации анализатора, графа или раскладки.
/// Ошибки разбора отдельных файлов сохраняет в частичном снимке.
pub fn revision_snapshot(
    root: WorkspaceRoot,
    files: BTreeMap<RelativePath, Vec<u8>>,
    revision: RootRevision,
) -> Result<RevisionSnapshot, WorkspaceError> {
    let (source, inventory) = SourceSnapshot::from_blobs(root.id(), files);
    let mut analyzer = AnalyzerRegistry::new()?;
    let mut failures = Vec::new();
    let fresh: Vec<_> = source
        .files()
        .filter_map(|file| analysis::analyze_supported(&mut analyzer, file, &mut failures))
        .collect();
    let index = ProjectIndex::from_snapshot(&source, &fresh);
    let deltas: BTreeMap<_, _> = fresh
        .into_iter()
        .map(|delta| (delta.file().clone(), Arc::new(delta)))
        .collect();
    let graphs = source
        .files()
        .map(|file| {
            let id = file.metadata().id();
            let resolution = deltas.get(id).and_then(|delta| index.resolve(delta));
            let dependencies = resolution
                .as_ref()
                .map_or(&[][..], Resolution::dependencies);
            (id.clone(), Arc::new(file_graph(file, dependencies)))
        })
        .collect();
    let prepared = PreparedGraph::build(graphs, &inventory)?;
    let operation = OperationId::new();
    let status = if failures.is_empty() {
        WorkspaceStatus::Ready { operation }
    } else {
        WorkspaceStatus::Partial { operation }
    };
    let parts = SnapshotParts {
        root,
        root_revision: revision,
        source: Arc::new(source),
        deltas: Arc::new(deltas),
        inventory: Arc::new(inventory),
        graph: prepared.graph,
        code_layout: prepared.code_layout,
        tree_map: prepared.tree_map,
    };
    let state = SnapshotState {
        status,
        failures: &failures,
        cache_report: CacheReport::default(),
    };
    Ok(RevisionSnapshot::new(parts, state))
}
