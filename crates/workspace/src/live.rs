use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::{AnalysisDelta, AnalyzerRegistry, ProjectIndex, ResolutionInputs};
use codeview_graph::{ProjectionOptions, StaticGraph};
use codeview_layout::{CodeLayout, CodeMeasurements, Extent, LayoutSnapshot, TreeMap};
use codeview_model::{FileId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_source::{SourceChange, SourceSnapshot, SourceTracker};

use super::graph::WorkspaceDelta;
use super::{
    AnalysisSnapshot, GraphSnapshot, RevisionSnapshot, SnapshotParts, SnapshotState, WorkspaceError,
};

/// Единственное изменяемое состояние корня, доступное только writer actor.
#[derive(Debug)]
pub struct LiveWorkspace {
    pub(crate) root: WorkspaceRoot,
    pub(crate) tracker: SourceTracker,
    pub(crate) analyzer: AnalyzerRegistry,
    pub(crate) source: Arc<SourceSnapshot>,
    pub(crate) inventory: Arc<BTreeMap<FileId, u64>>,
    pub(crate) root_revision: RootRevision,
    pub(crate) pending: BTreeMap<FileId, SourceChange>,
    pub(crate) deltas: AnalysisSnapshot,
    pub(crate) resolution_inputs: BTreeMap<FileId, ResolutionInputs>,
    pub(crate) index: ProjectIndex,
    pub(crate) graph: StaticGraph,
    pub(crate) snapshot_files: BTreeMap<FileId, Arc<codeview_graph::FileGraph>>,
    pub(crate) graph_snapshot: Arc<GraphSnapshot>,
    pub(crate) code: CodeLayout,
    pub(crate) code_snapshot: Arc<LayoutSnapshot>,
    pub(crate) tree: TreeMap,
    pub(crate) tree_snapshot: Arc<LayoutSnapshot>,
    pub(crate) projection: ProjectionOptions,
    pub(crate) measurements: CodeMeasurements,
    pub(crate) tree_extent: Extent,
}

impl LiveWorkspace {
    pub(crate) fn new(
        root: WorkspaceRoot,
        tracker: SourceTracker,
        analyzer: AnalyzerRegistry,
    ) -> Self {
        let graph = StaticGraph::default();
        let code = CodeLayout::default();
        let tree = TreeMap::default();
        Self {
            root,
            tracker,
            analyzer,
            source: Arc::new(SourceSnapshot::default()),
            inventory: Arc::default(),
            root_revision: RootRevision::INITIAL,
            pending: BTreeMap::new(),
            deltas: Arc::default(),
            resolution_inputs: BTreeMap::new(),
            index: ProjectIndex::default(),
            graph_snapshot: Arc::new(GraphSnapshot::new(graph.revision(), BTreeMap::new())),
            snapshot_files: BTreeMap::new(),
            graph,
            code_snapshot: Arc::new(code.snapshot().clone()),
            code,
            tree_snapshot: Arc::new(tree.snapshot().clone()),
            tree,
            projection: ProjectionOptions::default(),
            measurements: CodeMeasurements::default(),
            tree_extent: crate::TREE_EXTENT,
        }
    }

    /// Возвращает durable identity корня без предоставления mutable access readers.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    /// Возвращает последнюю применённую ревизию корня.
    pub const fn root_revision(&self) -> RootRevision {
        self.root_revision
    }

    pub(crate) fn apply_source(&mut self, changes: &[SourceChange]) -> Result<(), WorkspaceError> {
        if !changes.is_empty() {
            self.root_revision = self
                .root_revision
                .checked_next()
                .ok_or(WorkspaceError::RootRevisionExhausted)?;
        }
        self.source = Arc::new(self.tracker.snapshot());
        for change in changes {
            self.pending.insert(change.file().clone(), change.clone());
        }
        Ok(())
    }

    pub(crate) fn pending_changes(&self) -> Vec<SourceChange> {
        self.pending.values().cloned().collect()
    }

    pub(crate) fn complete_operation(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn apply_analysis(&mut self, changes: &[SourceChange], fresh: Vec<AnalysisDelta>) {
        if changes.is_empty() {
            return;
        }
        // Обновляем карту один раз на пакет, а не при каждой публикации прогресса.
        let deltas = Arc::make_mut(&mut self.deltas);
        for change in changes {
            deltas.remove(change.file());
        }
        for delta in fresh {
            deltas.insert(delta.file().clone(), Arc::new(delta));
        }
    }

    pub(super) fn commit(&mut self, delta: WorkspaceDelta) -> Result<Vec<FileId>, WorkspaceError> {
        let base = self.graph.revision();
        self.graph.apply(base, delta.graph)?;
        // При совпадении с кэшем граф оставляет прежнюю карту рёбер.
        for file in &delta.files {
            match self.graph.files().get(file) {
                Some(content) => {
                    self.snapshot_files
                        .insert(file.clone(), Arc::new(content.clone()));
                }
                None => {
                    self.snapshot_files.remove(file);
                }
            }
        }
        let projection = self.graph.project(&self.projection);
        self.code.update(&projection, &self.measurements)?;
        self.graph_snapshot = Arc::new(GraphSnapshot::new(
            self.graph.revision(),
            self.snapshot_files.clone(),
        ));
        self.code_snapshot = Arc::new(self.code.snapshot().clone());
        Ok(delta.files)
    }

    pub(crate) fn apply_inventory(
        &mut self,
        inventory: Arc<BTreeMap<FileId, u64>>,
    ) -> Result<(), WorkspaceError> {
        if !Arc::ptr_eq(&self.inventory, &inventory) {
            let projection = self
                .graph
                .project_with_inventory(&self.projection, &inventory);
            self.tree.update(&projection, self.tree_extent)?;
            self.tree_snapshot = Arc::new(self.tree.snapshot().clone());
            self.inventory = inventory;
        }
        Ok(())
    }

    pub(super) fn snapshot(&self, state: SnapshotState<'_>) -> RevisionSnapshot {
        RevisionSnapshot::new(
            SnapshotParts {
                root: self.root.clone(),
                root_revision: self.root_revision,
                source: Arc::clone(&self.source),
                deltas: Arc::clone(&self.deltas),
                inventory: Arc::clone(&self.inventory),
                graph: Arc::clone(&self.graph_snapshot),
                code_layout: Arc::clone(&self.code_snapshot),
                tree_map: Arc::clone(&self.tree_snapshot),
            },
            state,
        )
    }
}

#[cfg(test)]
mod tests {
    use codeview_model::{OperationId, RootId};
    use tempfile::TempDir;

    use super::super::{
        CacheReport, OperationProgress, OperationStage, ProgressCount, WorkspaceStatus,
    };
    use super::*;

    fn scanned_workspace(temp: &TempDir, content: &str) -> LiveWorkspace {
        std::fs::write(temp.path().join("main.js"), content).expect("fixture должен писаться");
        let root = WorkspaceRoot::new(RootId::new(), temp.path().to_path_buf())
            .expect("абсолютный root должен быть валидным");
        let tracker =
            SourceTracker::new(root.id(), root.path()).expect("tracker должен создаваться");
        let analyzer = AnalyzerRegistry::new().expect("анализаторы должны загружаться");
        let mut live = LiveWorkspace::new(root, tracker, analyzer);
        let generation = live
            .tracker
            .start_scan()
            .expect("первый scan должен запускаться");
        let changes = live
            .tracker
            .scan(&generation)
            .expect("первый scan должен работать");
        live.apply_source(&changes)
            .expect("changes должны применяться");
        live
    }

    #[test]
    fn loading_snapshot_hides_blocks_from_previous_revision() {
        // Arrange: сохраняем результат разбора первой ревизии.
        let temp = TempDir::new().expect("временный каталог");
        let mut live = scanned_workspace(&temp, "function first() {}");
        let source = live.source.files().next().expect("файл main.js");
        let file = source.metadata().id().clone();
        let delta =
            super::super::analysis::analyze(&mut live.analyzer, source).expect("разбор main.js");
        assert_eq!(delta.symbol_blocks().len(), 1);
        live.apply_analysis(&live.pending_changes(), vec![delta]);
        live.complete_operation();

        // Act: публикуем новый текст до повторного анализа.
        std::fs::write(temp.path().join("main.js"), "let x = 1;").expect("правка main.js");
        let changes = live
            .tracker
            .reconcile_paths(std::slice::from_ref(file.path()))
            .expect("обновление main.js");
        live.apply_source(&changes).expect("новая ревизия");
        let progress = OperationProgress::new(
            OperationId::new(),
            OperationStage::Analyzing,
            ProgressCount::new(0, 1),
        );
        let loading = live.snapshot(SnapshotState {
            status: WorkspaceStatus::Loading(progress),
            failures: &[],
            cache_report: CacheReport::default(),
        });

        // Assert: диапазон first не принадлежит новой ревизии.
        assert_eq!(loading.symbol_blocks(&file), &[]);
    }

    #[test]
    fn no_changes_preserve_root_revision() {
        let temp = TempDir::new().expect("временный каталог должен создаваться");
        let mut live = scanned_workspace(&temp, "export {};");
        let revision = live.root_revision();

        let generation = live
            .tracker
            .start_scan()
            .expect("второй scan должен запускаться");
        let unchanged = live
            .tracker
            .scan(&generation)
            .expect("второй scan должен работать");
        live.apply_source(&unchanged)
            .expect("пустые changes должны применяться");

        assert_eq!(unchanged, []);
        assert_eq!(live.root_revision(), revision);
    }
}
